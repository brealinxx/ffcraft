use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use ffmpeg_next::{self as av, Packet, Rational, codec, format, frame, media, software::scaling};

use super::{
    AspectFitMode, CancellationToken, ContactSheetOptions, ExtractSubtitleFormat,
    ExtractSubtitleOptions, ImagesToVideoOptions, OutputFormat, Progress, ProgressPhase,
    ReverseOptions, StackAudioSource, StackDirection, StackVideosOptions, TrimSegmentsOptions,
    compose::{
        ensure_distinct_from_inputs, ffmpeg_err, mux_packets, open_audio_encoder,
        open_video_encoder,
    },
    track::{decode_watermark_frame, filters, ready},
};
use crate::{Error, Result, pipeline::TranscodeResult};

const REVERSE_MAX_VIDEO_BYTES: usize = 900 * 1024 * 1024;

fn output_parent_dir(output: &Path) -> Result<&Path> {
    let parent = output
        .parent()
        .ok_or_else(|| Error::invalid_input("输出目录不可用 / Output directory is unavailable"))?;
    if parent.as_os_str().is_empty() {
        Ok(Path::new("."))
    } else {
        Ok(parent)
    }
}

fn checked_rgba_len(w: u32, h: u32) -> std::result::Result<usize, av::Error> {
    (w as usize)
        .checked_mul(h as usize)
        .and_then(|px| px.checked_mul(4))
        .filter(|&bytes| bytes <= 512 * 1024 * 1024)
        .ok_or(av::Error::InvalidData)
}

fn is_primary_video(stream: &format::stream::Stream) -> bool {
    stream.parameters().medium() == media::Type::Video
        && !stream
            .disposition()
            .contains(format::stream::Disposition::ATTACHED_PIC)
}

fn prepare_temp_output(
    output: &Path,
    inputs: &[&Path],
    overwrite: bool,
    prefix: &str,
    default_ext: &str,
) -> Result<tempfile::TempPath> {
    ensure_distinct_from_inputs(output, inputs)?;
    if output.exists() && !overwrite {
        return Err(
            Error::invalid_input("输出文件已存在 / Output already exists").with_path(output),
        );
    }
    let parent = output_parent_dir(output)?;
    fs::create_dir_all(parent).map_err(Error::from)?;
    let suffix = output
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy()))
        .unwrap_or_else(|| format!(".{default_ext}"));
    Ok(tempfile::Builder::new()
        .prefix(prefix)
        .suffix(&suffix)
        .tempfile_in(parent)
        .map_err(Error::from)?
        .into_temp_path())
}

fn finish_temp_output(
    temporary: tempfile::TempPath,
    output: &Path,
    overwrite: bool,
) -> Result<TranscodeResult> {
    let bytes = fs::metadata(&temporary).map_err(Error::from)?.len();
    if bytes == 0 {
        return Err(Error::ffmpeg("输出文件为空 / Output file is empty"));
    }
    fs::File::options()
        .write(true)
        .open(&temporary)
        .and_then(|f| f.sync_all())
        .map_err(Error::from)?;
    if overwrite {
        temporary.persist(output)
    } else {
        temporary.persist_noclobber(output)
    }
    .map_err(|e| Error::from(e.error))?;
    Ok(TranscodeResult {
        output: output.to_path_buf(),
        bytes,
    })
}

fn pack_rgba(frame: &frame::Video) -> Vec<u8> {
    let w = frame.width() as usize;
    let h = frame.height() as usize;
    let stride = frame.stride(0);
    let data = frame.data(0);
    let row = w * 4;
    let mut out = vec![0u8; row * h];
    for y in 0..h {
        let src = y * stride;
        let dst = y * row;
        if src + row <= data.len() {
            out[dst..dst + row].copy_from_slice(&data[src..src + row]);
        }
    }
    out
}

fn rgba_to_video_frame(rgba: &[u8], w: u32, h: u32) -> frame::Video {
    let mut frame = frame::Video::new(format::Pixel::RGBA, w, h);
    let stride = frame.stride(0);
    let row = w as usize * 4;
    let dst = frame.data_mut(0);
    for y in 0..h as usize {
        let s = y * row;
        let d = y * stride;
        if s + row <= rgba.len() && d + row <= dst.len() {
            dst[d..d + row].copy_from_slice(&rgba[s..s + row]);
        }
    }
    frame
}

fn encode_rgba_still_image(
    rgba: &[u8],
    w: u32,
    h: u32,
    out_format: OutputFormat,
    quality: u8,
    dest_path: &Path,
) -> std::result::Result<(), av::Error> {
    let (enc_name, pix_fmt, pix_name) = match out_format {
        OutputFormat::Png => ("png", format::Pixel::RGBA, "rgba"),
        OutputFormat::Webp => ("libwebp", format::Pixel::BGRA, "bgra"),
        _ => ("mjpeg", format::Pixel::YUVJ420P, "yuvj420p"),
    };
    let codec = av::encoder::find_by_name(enc_name).ok_or(av::Error::EncoderNotFound)?;
    let mut dest = format::output(dest_path)?;
    let mut enc = codec::Context::new_with_codec(codec).encoder().video()?;
    enc.set_width(w);
    enc.set_height(h);
    enc.set_format(pix_fmt);
    enc.set_time_base(Rational(1, 25));
    enc.set_frame_rate(Some(Rational(25, 1)));
    let mut dict = av::Dictionary::new();
    match out_format {
        OutputFormat::Png => enc.set_compression(Some(6)),
        OutputFormat::Webp => dict.set("quality", &quality.clamp(1, 100).to_string()),
        _ => {
            let q = 2 + i32::from(100u8.saturating_sub(quality.clamp(1, 100))) * 29 / 100;
            enc.set_qmin(q);
            enc.set_qmax(q);
        }
    }
    let mut opened = enc.open_with(dict)?;
    let mut stream = dest.add_stream(codec)?;
    stream.set_parameters(&opened);
    stream.set_time_base(Rational(1, 25));
    let stream_idx = stream.index();

    let mut mux_dict = av::Dictionary::new();
    if matches!(out_format, OutputFormat::Png | OutputFormat::Jpeg) {
        mux_dict.set("update", "1");
    }
    dest.write_header_with(mux_dict)?;

    let mut src_frame = rgba_to_video_frame(rgba, w, h);
    src_frame.set_pts(Some(0));
    let mut converted = frame::Video::empty();
    let mut scaler = scaling::Context::get(
        format::Pixel::RGBA,
        w,
        h,
        pix_fmt,
        w,
        h,
        scaling::Flags::BILINEAR,
    )?;
    scaler.run(&src_frame, &mut converted)?;
    converted.set_pts(Some(0));
    let _ = pix_name;

    opened.send_frame(&converted)?;
    mux_packets(&mut opened.0.0, Rational(1, 25), stream_idx, &mut dest)?;
    opened.send_eof()?;
    mux_packets(&mut opened.0.0, Rational(1, 25), stream_idx, &mut dest)?;
    dest.write_trailer()
}

fn decode_image_fit_rgba(
    path: &Path,
    dst_w: u32,
    dst_h: u32,
    fit_mode: AspectFitMode,
) -> std::result::Result<Vec<u8>, av::Error> {
    let mut frame = decode_watermark_frame(path)?;
    frame.set_pts(Some(0));
    let fmt = frame
        .format()
        .descriptor()
        .ok_or(av::Error::InvalidData)?
        .name();
    let buf_args = format!(
        "video_size={}x{}:pix_fmt={fmt}:time_base=1/25:pixel_aspect=1/1",
        frame.width(),
        frame.height()
    );
    let spec = match fit_mode {
        AspectFitMode::CropCenter => format!(
            "[in]scale={dst_w}:{dst_h}:force_original_aspect_ratio=increase,crop={dst_w}:{dst_h},setsar=1,format=rgba[out]"
        ),
        AspectFitMode::PadBlack => format!(
            "[in]scale={dst_w}:{dst_h}:force_original_aspect_ratio=decrease,pad={dst_w}:{dst_h}:(ow-iw)/2:(oh-ih)/2:color=black,setsar=1,format=rgba[out]"
        ),
        AspectFitMode::PadWhite => format!(
            "[in]scale={dst_w}:{dst_h}:force_original_aspect_ratio=decrease,pad={dst_w}:{dst_h}:(ow-iw)/2:(oh-ih)/2:color=white,setsar=1,format=rgba[out]"
        ),
        AspectFitMode::PadBlur => {
            let bw = ((dst_w / 18).clamp(8, 96) & !1).max(4);
            let bh = ((dst_h / 18).clamp(8, 96) & !1).max(4);
            format!(
                "[in]split[abg][afg];\
                 [abg]scale={dst_w}:{dst_h}:force_original_aspect_ratio=increase,crop={dst_w}:{dst_h},scale={bw}:{bh},scale={dst_w}:{dst_h}:flags=bicubic,eq=brightness=-0.06[ablur];\
                 [afg]scale={dst_w}:{dst_h}:force_original_aspect_ratio=decrease[amain];\
                 [ablur][amain]overlay=(W-w)/2:(H-h)/2,setsar=1,format=rgba[out]"
            )
        }
    };
    let mut graph = filters("buffer", &buf_args, "buffersink", &spec)?;
    graph
        .get("in")
        .ok_or(av::Error::Bug)?
        .source()
        .add(&frame)?;
    let _ = graph.get("in").ok_or(av::Error::Bug)?.source().flush();
    let mut out = frame::Video::empty();
    if !ready(
        graph
            .get("out")
            .ok_or(av::Error::Bug)?
            .sink()
            .frame(&mut out),
    )? {
        return Err(av::Error::Eof);
    }
    Ok(pack_rgba(&out))
}

/// Generate a thumbnail contact sheet grid (e.g. 3x3 or 4x4 preview wall) from a video.
pub(super) fn contact_sheet(
    input: &Path,
    output: &Path,
    options: &ContactSheetOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
) -> Result<TranscodeResult> {
    if !input.is_file() {
        return Err(
            Error::invalid_input("输入文件不存在 / Input file does not exist").with_path(input),
        );
    }
    let cols = options.columns.clamp(1, 12);
    let rows = options.rows.clamp(1, 12);
    let tile_w = (options.tile_width.clamp(64, 1280) & !1).max(64);
    let pad = options.padding.min(48);
    let total_tiles = (cols * rows) as usize;
    let default_ext = match options.format {
        OutputFormat::Png => "png",
        OutputFormat::Webp => "webp",
        _ => "jpg",
    };
    let temporary = prepare_temp_output(
        output,
        &[input],
        options.overwrite,
        ".libff-sheet-",
        default_ext,
    )?;

    let res = (|| -> std::result::Result<(), av::Error> {
        let started = Instant::now();
        let tok = cancel.clone();
        let mut source = format::input_with_interrupt(input, move || {
            tok.is_cancelled() || started.elapsed() >= Duration::from_secs(300)
        })?;
        let duration = if source.duration() > 0 && source.duration() != av::ffi::AV_NOPTS_VALUE {
            source.duration() as f64 / av::ffi::AV_TIME_BASE as f64
        } else {
            0.0
        };
        let video_stream = source
            .streams()
            .find(|s| {
                s.parameters().medium() == media::Type::Video
                    && !s
                        .disposition()
                        .contains(format::stream::Disposition::ATTACHED_PIC)
            })
            .ok_or(av::Error::StreamNotFound)?;
        let video_idx = video_stream.index();
        let time_base = video_stream.time_base();
        let origin = if video_stream.start_time() != av::ffi::AV_NOPTS_VALUE {
            video_stream.start_time() as f64 * f64::from(time_base)
        } else {
            0.0
        };
        let mut ctx = codec::Context::from_parameters(video_stream.parameters())?.decoder();
        ctx.set_packet_time_base(time_base);
        let mut decoder = ctx.video()?;
        let src_w = decoder.width().max(2);
        let src_h = decoder.height().max(2);
        let tile_h = (((f64::from(tile_w) * f64::from(src_h) / f64::from(src_w)).round() as u32)
            & !1)
            .clamp(32, 2160);

        let canvas_w = cols
            .saturating_mul(tile_w)
            .saturating_add((cols + 1).saturating_mul(pad));
        let canvas_h = rows
            .saturating_mul(tile_h)
            .saturating_add((rows + 1).saturating_mul(pad));
        let canvas_len = checked_rgba_len(canvas_w, canvas_h)?;
        let mut canvas = vec![0u8; canvas_len];
        for px in canvas.as_chunks_mut::<4>().0 {
            px[0] = 22;
            px[1] = 24;
            px[2] = 28;
            px[3] = 255;
        }

        let mut scaler: Option<(format::Pixel, scaling::Context)> = None;
        for tile_idx in 0..total_tiles {
            if cancel.is_cancelled() {
                return Err(av::Error::Exit);
            }
            let target_t = if duration > 0.2 {
                duration * (tile_idx as f64 + 0.5) / total_tiles as f64
            } else {
                0.0
            };
            if target_t > 0.05 && duration > 0.3 {
                let ts = ((origin + target_t) * av::ffi::AV_TIME_BASE as f64) as i64;
                let _ = source.seek(ts, ..ts);
                decoder.flush();
            }
            let mut chosen: Option<frame::Video> = None;
            let mut decoded_n = 0usize;
            for (st, pkt) in source.packets() {
                if cancel.is_cancelled() {
                    return Err(av::Error::Exit);
                }
                if st.index() != video_idx {
                    continue;
                }
                if decoder.send_packet(&pkt).is_err() {
                    continue;
                }
                let mut f = frame::Video::empty();
                while ready(decoder.receive_frame(&mut f))? {
                    decoded_n += 1;
                    let pts_s = f
                        .timestamp()
                        .map(|t| t as f64 * f64::from(time_base) - origin)
                        .unwrap_or(target_t);
                    chosen = Some(f);
                    if target_t <= 0.05 || pts_s >= target_t - 0.05 || decoded_n >= 90 {
                        break;
                    }
                    f = frame::Video::empty();
                }
                if chosen.is_some()
                    && (target_t <= 0.05
                        || decoded_n >= 90
                        || chosen
                            .as_ref()
                            .and_then(|cf| cf.timestamp())
                            .map(|t| t as f64 * f64::from(time_base) - origin)
                            .unwrap_or(target_t)
                            >= target_t - 0.05)
                {
                    break;
                }
            }
            if chosen.is_none() {
                let _ = decoder.send_eof();
                let mut f = frame::Video::empty();
                if ready(decoder.receive_frame(&mut f))? {
                    chosen = Some(f);
                }
            }
            if let Some(frame_v) = chosen {
                let fmt = frame_v.format();
                let sc = match scaler.as_mut() {
                    Some((f_old, ctx_sc)) if *f_old == fmt => ctx_sc,
                    _ => {
                        let ctx_sc = scaling::Context::get(
                            fmt,
                            frame_v.width(),
                            frame_v.height(),
                            format::Pixel::RGBA,
                            tile_w,
                            tile_h,
                            scaling::Flags::BILINEAR,
                        )?;
                        scaler = Some((fmt, ctx_sc));
                        &mut scaler.as_mut().unwrap().1
                    }
                };
                let mut rgba_frame = frame::Video::empty();
                sc.run(&frame_v, &mut rgba_frame)?;
                let tile_bytes = pack_rgba(&rgba_frame);

                let col = (tile_idx as u32) % cols;
                let row = (tile_idx as u32) / cols;
                let ox = pad + col * (tile_w + pad);
                let oy = pad + row * (tile_h + pad);
                let row_len = tile_w as usize * 4;
                for y in 0..tile_h {
                    let src_off = y as usize * row_len;
                    let dst_off = (((oy + y) * canvas_w + ox) * 4) as usize;
                    if dst_off + row_len <= canvas.len() && src_off + row_len <= tile_bytes.len() {
                        canvas[dst_off..dst_off + row_len]
                            .copy_from_slice(&tile_bytes[src_off..src_off + row_len]);
                    }
                }
            }
            report(Progress {
                phase: ProgressPhase::Encoding,
                fraction: Some((tile_idx + 1) as f64 / total_tiles as f64 * 0.9),
                processed_seconds: None,
                total_seconds: None,
                speed: None,
                message: None,
            });
        }
        encode_rgba_still_image(
            &canvas,
            canvas_w,
            canvas_h,
            options.format,
            options.quality,
            &temporary,
        )
    })();

    match res {
        Ok(()) => {
            cancel.check()?;
            finish_temp_output(temporary, output, options.overwrite)
        }
        Err(av::Error::Exit) => Err(Error::cancelled()),
        Err(e) => Err(ffmpeg_err("缩略图拼图生成失败 / Contact sheet failed", e)),
    }
}

/// Build a slideshow video from multiple images with smooth crossfades and optional background audio.
pub(super) fn images_to_video(
    images: &[PathBuf],
    output: &Path,
    options: &ImagesToVideoOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
    encoder_threads: usize,
) -> Result<TranscodeResult> {
    if images.is_empty() {
        return Err(Error::invalid_input(
            "幻灯片至少需要 1 张图片 / Slideshow requires at least 1 image",
        ));
    }
    for img in images {
        if !img.is_file() {
            return Err(
                Error::invalid_input("图片文件不存在 / Image file does not exist").with_path(img),
            );
        }
    }
    if let Some(audio) = options.audio_path.as_deref()
        && !audio.is_file()
    {
        return Err(
            Error::invalid_input("配乐音频文件不存在 / Audio file does not exist").with_path(audio),
        );
    }
    let mut input_refs: Vec<&Path> = images.iter().map(PathBuf::as_path).collect();
    if let Some(a) = options.audio_path.as_deref() {
        input_refs.push(a);
    }
    let temporary = prepare_temp_output(
        output,
        &input_refs,
        options.transcode.overwrite,
        ".libff-slide-",
        "mp4",
    )?;
    let fps = options.fps.clamp(1, 60) as i32;
    let sec_per_img = options.seconds_per_image.clamp(0.2, 60.0);
    let fade_sec = options.fade_seconds.clamp(0.0, sec_per_img * 0.45);

    let res = (|| -> std::result::Result<(), av::Error> {
        let first_frame = decode_watermark_frame(&images[0])?;
        let (out_w, out_h) = match (options.width, options.height) {
            (Some(w), Some(h)) => (
                (w.clamp(2, 7680) & !1).max(2),
                (h.clamp(2, 4320) & !1).max(2),
            ),
            (Some(w), None) => {
                let w = (w.clamp(2, 7680) & !1).max(2);
                let h = (f64::from(w) * f64::from(first_frame.height())
                    / f64::from(first_frame.width().max(1)))
                .round() as u32;
                (w, (h.clamp(2, 4320) & !1).max(2))
            }
            (None, Some(h)) => {
                let h = (h.clamp(2, 4320) & !1).max(2);
                let w = (f64::from(h) * f64::from(first_frame.width())
                    / f64::from(first_frame.height().max(1)))
                .round() as u32;
                ((w.clamp(2, 7680) & !1).max(2), h)
            }
            (None, None) => {
                if let Some((ar_w, ar_h)) = options.transcode.aspect_ratio.ratio() {
                    let scale = if ar_h > ar_w {
                        1080.0 / f64::from(ar_w)
                    } else {
                        1920.0 / f64::from(ar_w)
                    };
                    (
                        ((f64::from(ar_w) * scale).round() as u32 & !1).max(2),
                        ((f64::from(ar_h) * scale).round() as u32 & !1).max(2),
                    )
                } else {
                    let w = first_frame.width().min(1920);
                    let h = ((f64::from(w) * f64::from(first_frame.height())
                        / f64::from(first_frame.width().max(1)))
                    .round() as u32)
                        .min(1080);
                    ((w & !1).max(2), (h & !1).max(2))
                }
            }
        };
        drop(first_frame);

        let mut slides: Vec<Vec<u8>> = Vec::with_capacity(images.len());
        for img in images {
            if cancel.is_cancelled() {
                return Err(av::Error::Exit);
            }
            slides.push(decode_image_fit_rgba(img, out_w, out_h, options.fit_mode)?);
        }

        let mut dest = format::output(&temporary)?;
        let (mut v_enc, v_idx, v_tb) = open_video_encoder(
            &mut dest,
            &options.transcode,
            out_w,
            out_h,
            fps,
            encoder_threads,
        )?;
        let audio_state = if options.audio_path.is_some() {
            Some(open_audio_encoder(&mut dest, &options.transcode)?)
        } else {
            None
        };
        let mut dict = av::Dictionary::new();
        if options.transcode.web_optimize
            && matches!(
                options.transcode.output_format,
                OutputFormat::Mp4 | OutputFormat::Mov
            )
        {
            dict.set("movflags", "+faststart");
        }
        dest.write_header_with(dict)?;

        let frames_per_img = ((sec_per_img * f64::from(fps)).round() as usize).max(1);
        let fade_frames = if slides.len() > 1 {
            ((fade_sec * f64::from(fps)).round() as usize).min(frames_per_img / 2)
        } else {
            0
        };
        let total_frames = slides.len() * frames_per_img;
        let total_seconds = total_frames as f64 / f64::from(fps);

        let mut scaler = scaling::Context::get(
            format::Pixel::RGBA,
            out_w,
            out_h,
            format::Pixel::YUV420P,
            out_w,
            out_h,
            scaling::Flags::BILINEAR,
        )?;
        let blend_len = checked_rgba_len(out_w, out_h)?;
        let mut blend_buf = vec![0u8; blend_len];
        let mut pts: i64 = 0;

        for idx in 0..slides.len() {
            let cur = &slides[idx];
            let next = slides.get(idx + 1);
            let steady_frames = if next.is_some() {
                frames_per_img.saturating_sub(fade_frames)
            } else {
                frames_per_img
            };
            // Pre-convert steady slide once to YUV420P for huge speed gain.
            let steady_rgba = rgba_to_video_frame(cur, out_w, out_h);
            let mut steady_yuv = frame::Video::empty();
            scaler.run(&steady_rgba, &mut steady_yuv)?;
            for _ in 0..steady_frames {
                if cancel.is_cancelled() {
                    return Err(av::Error::Exit);
                }
                steady_yuv.set_pts(Some(pts));
                v_enc.send_frame(&steady_yuv)?;
                mux_packets(&mut v_enc.0.0, v_tb, v_idx, &mut dest)?;
                pts += 1;
            }
            if let Some(next_slide) = next {
                for f in 0..fade_frames {
                    if cancel.is_cancelled() {
                        return Err(av::Error::Exit);
                    }
                    let alpha = (f as f32 + 1.0) / (fade_frames as f32 + 1.0);
                    let inv = 1.0 - alpha;
                    for ((o, &a), &b) in blend_buf.iter_mut().zip(cur.iter()).zip(next_slide.iter())
                    {
                        *o = (f32::from(a) * inv + f32::from(b) * alpha)
                            .round()
                            .clamp(0.0, 255.0) as u8;
                    }
                    let rgba_f = rgba_to_video_frame(&blend_buf, out_w, out_h);
                    let mut yuv_f = frame::Video::empty();
                    scaler.run(&rgba_f, &mut yuv_f)?;
                    yuv_f.set_pts(Some(pts));
                    v_enc.send_frame(&yuv_f)?;
                    mux_packets(&mut v_enc.0.0, v_tb, v_idx, &mut dest)?;
                    pts += 1;
                }
            }
            report(Progress {
                phase: ProgressPhase::Encoding,
                fraction: Some((pts as f64 / total_frames.max(1) as f64) * 0.85),
                processed_seconds: Some(pts as f64 / f64::from(fps)),
                total_seconds: Some(total_seconds),
                speed: None,
                message: None,
            });
        }
        v_enc.send_eof()?;
        mux_packets(&mut v_enc.0.0, v_tb, v_idx, &mut dest)?;

        // Mux optional background audio aligned to exact slideshow duration.
        if let (Some(audio_path), Some((mut a_enc, a_idx, a_rate, a_fmt, a_layout))) =
            (options.audio_path.as_deref(), audio_state)
        {
            encode_looped_audio(
                audio_path,
                &mut a_enc,
                a_idx,
                a_rate,
                a_fmt,
                a_layout,
                total_seconds,
                options.audio_volume_db,
                options.loop_audio,
                &mut dest,
                cancel,
            )?;
        }
        dest.write_trailer()
    })();

    match res {
        Ok(()) => {
            cancel.check()?;
            finish_temp_output(temporary, output, options.transcode.overwrite)
        }
        Err(av::Error::Exit) => Err(Error::cancelled()),
        Err(e) => Err(ffmpeg_err("幻灯片视频合成失败 / Slideshow video failed", e)),
    }
}

#[allow(clippy::too_many_arguments)]
fn encode_looped_audio(
    audio_path: &Path,
    a_enc: &mut av::encoder::Audio,
    a_idx: usize,
    a_rate: i32,
    a_fmt: format::Sample,
    a_layout: av::ChannelLayout,
    target_seconds: f64,
    volume_db: f32,
    loop_audio: bool,
    dest: &mut format::context::Output,
    cancel: &CancellationToken,
) -> std::result::Result<(), av::Error> {
    let target_samples = (target_seconds * f64::from(a_rate)).round() as i64;
    let mut written_samples: i64 = 0;
    let mut loop_guard = 0usize;
    while written_samples < target_samples && loop_guard < 128 {
        loop_guard += 1;
        let mut src = format::input(audio_path)?;
        let st = src
            .streams()
            .find(|s| s.parameters().medium() == media::Type::Audio)
            .ok_or(av::Error::StreamNotFound)?;
        let st_idx = st.index();
        let tb = st.time_base();
        let mut ctx = codec::Context::from_parameters(st.parameters())?.decoder();
        ctx.set_packet_time_base(tb);
        let mut dec = ctx.audio()?;
        let mut layout = dec.channel_layout();
        if layout.bits() == 0 {
            layout = av::ChannelLayout::default(dec.channels().into());
        }
        let abuf = format!(
            "time_base={tb}:sample_rate={}:sample_fmt={}:channel_layout=0x{:x}",
            dec.rate(),
            dec.format().name(),
            layout.bits()
        );
        let mut chain = Vec::new();
        if volume_db.is_finite() && volume_db.abs() > 0.05 {
            chain.push(format!("volume={:.2}dB", volume_db.clamp(-40.0, 20.0)));
        }
        chain.push(format!(
            "aformat=sample_fmts={}:sample_rates={}:channel_layouts=0x{:x}",
            a_fmt.name(),
            a_rate,
            a_layout.bits()
        ));
        let mut graph = filters("abuffer", &abuf, "abuffersink", &chain.join(","))?;
        if a_enc.frame_size() > 0 {
            graph
                .get("out")
                .ok_or(av::Error::Bug)?
                .sink()
                .set_frame_size(a_enc.frame_size());
        }

        let mut produced_any = false;
        let mut drain = |g: &mut av::filter::Graph,
                         enc: &mut av::encoder::Audio,
                         d: &mut format::context::Output,
                         written: &mut i64|
         -> std::result::Result<bool, av::Error> {
            let mut af = frame::Audio::empty();
            while ready(g.get("out").ok_or(av::Error::Bug)?.sink().frame(&mut af))? {
                if cancel.is_cancelled() {
                    return Err(av::Error::Exit);
                }
                if *written >= target_samples {
                    return Ok(true);
                }
                af.set_pts(Some(*written));
                *written += af.samples() as i64;
                enc.send_frame(&af)?;
                mux_packets(&mut enc.0.0, Rational(1, a_rate), a_idx, d)?;
                produced_any = true;
            }
            Ok(*written >= target_samples)
        };

        let mut done = false;
        for (s, pkt) in src.packets() {
            if cancel.is_cancelled() {
                return Err(av::Error::Exit);
            }
            if s.index() != st_idx {
                continue;
            }
            if dec.send_packet(&pkt).is_err() {
                continue;
            }
            let mut f = frame::Audio::empty();
            while ready(dec.receive_frame(&mut f))? {
                graph.get("in").ok_or(av::Error::Bug)?.source().add(&f)?;
                if drain(&mut graph, a_enc, dest, &mut written_samples)? {
                    done = true;
                    break;
                }
            }
            if done {
                break;
            }
        }
        if !done {
            let _ = dec.send_eof();
            let mut f = frame::Audio::empty();
            while ready(dec.receive_frame(&mut f))? {
                graph.get("in").ok_or(av::Error::Bug)?.source().add(&f)?;
                if drain(&mut graph, a_enc, dest, &mut written_samples)? {
                    break;
                }
            }
            let _ = graph.get("in").ok_or(av::Error::Bug)?.source().flush();
            let _ = drain(&mut graph, a_enc, dest, &mut written_samples)?;
        }
        if !loop_audio || !produced_any {
            break;
        }
    }
    a_enc.send_eof()?;
    mux_packets(&mut a_enc.0.0, Rational(1, a_rate), a_idx, dest)
}

/// Keep multiple ordered `(start, end)` time segments from one input and stitch them seamlessly.
/// Ideal for removing middle sections (ads, pauses, mistakes) or assembling highlights in one pass.
pub(super) fn trim_segments(
    input: &Path,
    output: &Path,
    options: &TrimSegmentsOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
    encoder_threads: usize,
) -> Result<TranscodeResult> {
    if !input.is_file() {
        return Err(
            Error::invalid_input("输入文件不存在 / Input file does not exist").with_path(input),
        );
    }
    if options.segments.is_empty() {
        return Err(Error::invalid_input(
            "至少需要 1 个保留时间段 / At least one segment is required",
        ));
    }
    for &(s, e) in &options.segments {
        if !s.is_finite() || !e.is_finite() || s < 0.0 || e <= s + 0.05 {
            return Err(Error::invalid_input(format!(
                "无效时间段 [{s:.2}, {e:.2}] / Invalid segment [{s:.2}, {e:.2}]"
            )));
        }
    }
    let ext = output
        .extension()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| if options.audio_only { "m4a" } else { "mp4" }.into());
    let temporary = prepare_temp_output(
        output,
        &[input],
        options.transcode.overwrite,
        ".libff-cut-",
        &ext,
    )?;

    let res = (|| -> std::result::Result<(), av::Error> {
        let probe_src = format::input(input)?;
        let has_video = !options.audio_only && probe_src.streams().any(|s| is_primary_video(&s));
        let has_audio = probe_src
            .streams()
            .any(|s| s.parameters().medium() == media::Type::Audio);
        if !has_video && !has_audio {
            return Err(av::Error::StreamNotFound);
        }

        let (out_w, out_h, fps) = if has_video {
            let vst = probe_src
                .streams()
                .find(|s| is_primary_video(s))
                .ok_or(av::Error::StreamNotFound)?;
            let dec = codec::Context::from_parameters(vst.parameters())?
                .decoder()
                .video()?;
            let w = (options
                .transcode
                .max_width
                .unwrap_or(dec.width())
                .min(dec.width())
                & !1)
                .max(2);
            let h = (options
                .transcode
                .max_height
                .unwrap_or(dec.height())
                .min(dec.height())
                & !1)
                .max(2);
            let r = vst.avg_frame_rate();
            let src_fps = if r.0 > 0 && r.1 > 0 {
                (r.0 as f64 / r.1 as f64).round().clamp(1.0, 120.0) as i32
            } else {
                30
            };
            (
                w,
                h,
                options
                    .transcode
                    .frame_rate
                    .filter(|&f| f > 0)
                    .map(|f| f.clamp(1, 120) as i32)
                    .unwrap_or(src_fps),
            )
        } else {
            (0, 0, 30)
        };
        drop(probe_src);

        let mut dest = format::output(&temporary)?;
        let mut v_state = if has_video {
            Some(open_video_encoder(
                &mut dest,
                &options.transcode,
                out_w,
                out_h,
                fps,
                encoder_threads,
            )?)
        } else {
            None
        };
        let mut a_state = if has_audio && options.transcode.audio_mode != super::AudioMode::Remove {
            Some(open_audio_encoder(&mut dest, &options.transcode)?)
        } else {
            None
        };
        let mut dict = av::Dictionary::new();
        if options.transcode.web_optimize
            && matches!(
                options.transcode.output_format,
                OutputFormat::Mp4 | OutputFormat::Mov
            )
        {
            dict.set("movflags", "+faststart");
        }
        dest.write_header_with(dict)?;

        let mut a_repack = if let Some((a_enc, _, a_rate, a_fmt, a_lay)) = a_state.as_ref() {
            let abuf = format!(
                "time_base=1/48000:sample_rate=48000:sample_fmt=flt:channel_layout=0x{:x}",
                av::ChannelLayout::STEREO.bits()
            );
            let chain = format!(
                "aformat=sample_fmts={}:sample_rates={}:channel_layouts=0x{:x}",
                a_fmt.name(),
                a_rate,
                a_lay.bits()
            );
            let mut g = filters("abuffer", &abuf, "abuffersink", &chain)?;
            if a_enc.frame_size() > 0 {
                g.get("out")
                    .ok_or(av::Error::Bug)?
                    .sink()
                    .set_frame_size(a_enc.frame_size());
            }
            Some(g)
        } else {
            None
        };

        let total_keep_secs: f64 = options.segments.iter().map(|(s, e)| e - s).sum();
        let mut video_pts: i64 = 0;
        let mut audio_in_pts: i64 = 0;
        let mut audio_pts: i64 = 0;
        let mut done_secs: f64 = 0.0;

        for &(seg_start, seg_end) in &options.segments {
            if cancel.is_cancelled() {
                return Err(av::Error::Exit);
            }
            let mut src = format::input(input)?;
            let origin = src
                .streams()
                .filter_map(|s| {
                    (s.start_time() != av::ffi::AV_NOPTS_VALUE)
                        .then(|| s.start_time() as f64 * f64::from(s.time_base()))
                })
                .reduce(f64::min)
                .unwrap_or(0.0);

            let v_stream_info = if v_state.is_some() {
                src.streams()
                    .find(|s| is_primary_video(s))
                    .map(|s| (s.index(), s.time_base(), s.parameters()))
            } else {
                None
            };
            let a_stream_info = if a_state.is_some() {
                src.streams()
                    .find(|s| s.parameters().medium() == media::Type::Audio)
                    .map(|s| (s.index(), s.time_base(), s.parameters()))
            } else {
                None
            };

            let mut v_pipe = if let Some((idx, tb, params)) = v_stream_info {
                let mut ctx = codec::Context::from_parameters(params)?.decoder();
                ctx.set_packet_time_base(tb);
                let dec = ctx.video()?;
                let fmt = dec
                    .format()
                    .descriptor()
                    .ok_or(av::Error::InvalidData)?
                    .name();
                let sar = dec.aspect_ratio();
                let sar = if sar.0 > 0 && sar.1 > 0 {
                    sar
                } else {
                    Rational(1, 1)
                };
                let args = format!(
                    "video_size={}x{}:pix_fmt={fmt}:time_base={tb}:pixel_aspect={sar}",
                    dec.width(),
                    dec.height()
                );
                let chain = format!(
                    "trim=start={}:end={},setpts=PTS-STARTPTS,fps={fps},scale={out_w}:{out_h},format=yuv420p",
                    origin + seg_start,
                    origin + seg_end
                );
                let graph = filters("buffer", &args, "buffersink", &chain)?;
                Some((idx, dec, graph))
            } else {
                None
            };

            let mut a_pipe = if let (Some((idx, tb, params)), true) =
                (a_stream_info, a_state.is_some())
            {
                let mut ctx = codec::Context::from_parameters(params)?.decoder();
                ctx.set_packet_time_base(tb);
                let dec = ctx.audio()?;
                let mut layout = dec.channel_layout();
                if layout.bits() == 0 {
                    layout = av::ChannelLayout::default(dec.channels().into());
                }
                let args = format!(
                    "time_base={tb}:sample_rate={}:sample_fmt={}:channel_layout=0x{:x}",
                    dec.rate(),
                    dec.format().name(),
                    layout.bits()
                );
                let chain = format!(
                    "atrim=start={}:end={},asetpts=PTS-STARTPTS,aformat=sample_fmts=flt:sample_rates=48000:channel_layouts=stereo",
                    origin + seg_start,
                    origin + seg_end,
                );
                let graph = filters("abuffer", &args, "abuffersink", &chain)?;
                Some((idx, dec, graph))
            } else {
                None
            };

            if seg_start > 1.5 {
                let seek_pos =
                    ((origin + seg_start - 1.0).max(origin) * av::ffi::AV_TIME_BASE as f64) as i64;
                let _ = src.seek(seek_pos, ..seek_pos);
            }

            let mut v_eof = v_pipe.is_none();
            let mut a_eof = a_pipe.is_none();
            for (st, pkt) in src.packets() {
                if cancel.is_cancelled() {
                    return Err(av::Error::Exit);
                }
                if v_eof && a_eof {
                    break;
                }
                let s_idx = st.index();
                if let Some((v_idx_in, dec, graph)) = v_pipe.as_mut()
                    && s_idx == *v_idx_in
                    && !v_eof
                {
                    if dec.send_packet(&pkt).is_ok() {
                        let mut f = frame::Video::empty();
                        while ready(dec.receive_frame(&mut f))? {
                            let pts = f.timestamp().or_else(|| f.pts());
                            f.set_pts(pts);
                            match graph.get("in").ok_or(av::Error::Bug)?.source().add(&f) {
                                Ok(()) => {}
                                Err(av::Error::Eof) => {
                                    v_eof = true;
                                    break;
                                }
                                Err(e) => return Err(e),
                            }
                            if let Some((v_enc, v_out, v_tb)) = v_state.as_mut() {
                                let mut out_f = frame::Video::empty();
                                while ready(
                                    graph
                                        .get("out")
                                        .ok_or(av::Error::Bug)?
                                        .sink()
                                        .frame(&mut out_f),
                                )? {
                                    out_f.set_pts(Some(video_pts));
                                    video_pts += 1;
                                    v_enc.send_frame(&out_f)?;
                                    mux_packets(&mut v_enc.0.0, *v_tb, *v_out, &mut dest)?;
                                }
                            }
                        }
                    }
                } else if let Some((a_idx_in, dec, graph)) = a_pipe.as_mut()
                    && s_idx == *a_idx_in
                    && !a_eof
                    && dec.send_packet(&pkt).is_ok()
                {
                    let mut f = frame::Audio::empty();
                    while ready(dec.receive_frame(&mut f))? {
                        let pts = f.timestamp().or_else(|| f.pts());
                        f.set_pts(pts);
                        match graph.get("in").ok_or(av::Error::Bug)?.source().add(&f) {
                            Ok(()) => {}
                            Err(av::Error::Eof) => {
                                a_eof = true;
                                break;
                            }
                            Err(e) => return Err(e),
                        }
                        if let (Some((a_enc, a_out, a_rate, _, _)), Some(repack)) =
                            (a_state.as_mut(), a_repack.as_mut())
                        {
                            let mut seg_f = frame::Audio::empty();
                            while ready(
                                graph
                                    .get("out")
                                    .ok_or(av::Error::Bug)?
                                    .sink()
                                    .frame(&mut seg_f),
                            )? {
                                seg_f.set_pts(Some(audio_in_pts));
                                audio_in_pts += seg_f.samples() as i64;
                                repack
                                    .get("in")
                                    .ok_or(av::Error::Bug)?
                                    .source()
                                    .add(&seg_f)?;
                                let mut out_f = frame::Audio::empty();
                                while ready(
                                    repack
                                        .get("out")
                                        .ok_or(av::Error::Bug)?
                                        .sink()
                                        .frame(&mut out_f),
                                )? {
                                    out_f.set_pts(Some(audio_pts));
                                    audio_pts += out_f.samples() as i64;
                                    a_enc.send_frame(&out_f)?;
                                    mux_packets(
                                        &mut a_enc.0.0,
                                        Rational(1, *a_rate),
                                        *a_out,
                                        &mut dest,
                                    )?;
                                }
                            }
                        }
                    }
                }
            }
            if let Some((_, mut dec, mut graph)) = v_pipe {
                let _ = dec.send_eof();
                let mut f = frame::Video::empty();
                while ready(dec.receive_frame(&mut f))? {
                    let pts = f.timestamp().or_else(|| f.pts());
                    f.set_pts(pts);
                    if graph
                        .get("in")
                        .ok_or(av::Error::Bug)?
                        .source()
                        .add(&f)
                        .is_err()
                    {
                        break;
                    }
                }
                let _ = graph.get("in").ok_or(av::Error::Bug)?.source().flush();
                if let Some((v_enc, v_out, v_tb)) = v_state.as_mut() {
                    let mut out_f = frame::Video::empty();
                    while ready(
                        graph
                            .get("out")
                            .ok_or(av::Error::Bug)?
                            .sink()
                            .frame(&mut out_f),
                    )? {
                        out_f.set_pts(Some(video_pts));
                        video_pts += 1;
                        v_enc.send_frame(&out_f)?;
                        mux_packets(&mut v_enc.0.0, *v_tb, *v_out, &mut dest)?;
                    }
                }
            }
            if let Some((_, mut dec, mut graph)) = a_pipe {
                let _ = dec.send_eof();
                let mut f = frame::Audio::empty();
                while ready(dec.receive_frame(&mut f))? {
                    let pts = f.timestamp().or_else(|| f.pts());
                    f.set_pts(pts);
                    if graph
                        .get("in")
                        .ok_or(av::Error::Bug)?
                        .source()
                        .add(&f)
                        .is_err()
                    {
                        break;
                    }
                }
                let _ = graph.get("in").ok_or(av::Error::Bug)?.source().flush();
                if let (Some((a_enc, a_out, a_rate, _, _)), Some(repack)) =
                    (a_state.as_mut(), a_repack.as_mut())
                {
                    let mut seg_f = frame::Audio::empty();
                    while ready(
                        graph
                            .get("out")
                            .ok_or(av::Error::Bug)?
                            .sink()
                            .frame(&mut seg_f),
                    )? {
                        seg_f.set_pts(Some(audio_in_pts));
                        audio_in_pts += seg_f.samples() as i64;
                        repack
                            .get("in")
                            .ok_or(av::Error::Bug)?
                            .source()
                            .add(&seg_f)?;
                        let mut out_f = frame::Audio::empty();
                        while ready(
                            repack
                                .get("out")
                                .ok_or(av::Error::Bug)?
                                .sink()
                                .frame(&mut out_f),
                        )? {
                            out_f.set_pts(Some(audio_pts));
                            audio_pts += out_f.samples() as i64;
                            a_enc.send_frame(&out_f)?;
                            mux_packets(&mut a_enc.0.0, Rational(1, *a_rate), *a_out, &mut dest)?;
                        }
                    }
                }
            }
            done_secs += seg_end - seg_start;
            report(Progress {
                phase: ProgressPhase::Encoding,
                fraction: Some((done_secs / total_keep_secs.max(0.1)).clamp(0.0, 0.95)),
                processed_seconds: Some(done_secs),
                total_seconds: Some(total_keep_secs),
                speed: None,
                message: None,
            });
        }
        if let Some((mut v_enc, v_out, v_tb)) = v_state {
            v_enc.send_eof()?;
            mux_packets(&mut v_enc.0.0, v_tb, v_out, &mut dest)?;
        }
        if let Some((mut a_enc, a_out, a_rate, _, _)) = a_state {
            if let Some(mut repack) = a_repack {
                let _ = repack.get("in").ok_or(av::Error::Bug)?.source().flush();
                let mut out_f = frame::Audio::empty();
                while ready(
                    repack
                        .get("out")
                        .ok_or(av::Error::Bug)?
                        .sink()
                        .frame(&mut out_f),
                )? {
                    out_f.set_pts(Some(audio_pts));
                    audio_pts += out_f.samples() as i64;
                    a_enc.send_frame(&out_f)?;
                    mux_packets(&mut a_enc.0.0, Rational(1, a_rate), a_out, &mut dest)?;
                }
            }
            a_enc.send_eof()?;
            mux_packets(&mut a_enc.0.0, Rational(1, a_rate), a_out, &mut dest)?;
        }
        dest.write_trailer()
    })();

    match res {
        Ok(()) => {
            cancel.check()?;
            finish_temp_output(temporary, output, options.transcode.overwrite)
        }
        Err(av::Error::Exit) => Err(Error::cancelled()),
        Err(e) => Err(ffmpeg_err("多段剪辑拼接失败 / Segment trim failed", e)),
    }
}

/// Reverse a video and/or audio clip in-process (bounded by `max_duration_seconds` and a memory guard).
pub(super) fn reverse_media(
    input: &Path,
    output: &Path,
    options: &ReverseOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
    encoder_threads: usize,
) -> Result<TranscodeResult> {
    if !input.is_file() {
        return Err(
            Error::invalid_input("输入文件不存在 / Input file does not exist").with_path(input),
        );
    }
    let max_dur = options.max_duration_seconds.clamp(1.0, 600.0);
    let ext = output
        .extension()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| if options.audio_only { "m4a" } else { "mp4" }.into());
    let temporary = prepare_temp_output(
        output,
        &[input],
        options.transcode.overwrite,
        ".libff-rev-",
        &ext,
    )?;

    let started = Instant::now();
    let tok = cancel.clone();
    let mut source = format::input_with_interrupt(input, move || {
        tok.is_cancelled() || started.elapsed() >= Duration::from_secs(600)
    })
    .map_err(|e| ffmpeg_err("打开输入失败 / Failed to open input", e))?;

    let src_dur = if source.duration() > 0 && source.duration() != av::ffi::AV_NOPTS_VALUE {
        source.duration() as f64 / av::ffi::AV_TIME_BASE as f64
    } else {
        0.0
    };
    let trim_start = if options.transcode.trim_start_seconds.is_finite() {
        options.transcode.trim_start_seconds.max(0.0)
    } else {
        0.0
    };
    let trim_end = match options.transcode.trim_end_seconds {
        Some(e) if !e.is_finite() || e <= trim_start => {
            return Err(Error::invalid_input(
                "倒放裁剪区间无效 / Invalid trim interval for reverse",
            ));
        }
        Some(e) => Some(if src_dur > 0.0 { e.min(src_dur) } else { e }),
        None => None,
    };
    let eff_dur = trim_end.unwrap_or(src_dur) - trim_start;
    if eff_dur <= 0.0 && src_dur > 0.0 {
        return Err(Error::invalid_input(
            "倒放裁剪区间超出媒体时长 / Trim range exceeds source duration",
        ));
    }
    if eff_dur > max_dur {
        return Err(Error::invalid_input(format!(
            "倒放片段时长 ({eff_dur:.1}s) 超过安全上限 ({max_dur:.0}s)，请先裁剪时间段 / Clip duration ({eff_dur:.1}s) exceeds reverse limit ({max_dur:.0}s); trim a shorter range first"
        )));
    }

    let origin = source
        .streams()
        .filter_map(|s| {
            (s.start_time() != av::ffi::AV_NOPTS_VALUE)
                .then(|| s.start_time() as f64 * f64::from(s.time_base()))
        })
        .reduce(f64::min)
        .unwrap_or(0.0);

    let v_info = if !options.audio_only {
        source
            .streams()
            .find(|s| is_primary_video(s))
            .map(|s| (s.index(), s.time_base(), s.avg_frame_rate(), s.parameters()))
    } else {
        None
    };
    let a_info = if options.transcode.audio_mode != super::AudioMode::Remove {
        source
            .streams()
            .find(|s| s.parameters().medium() == media::Type::Audio)
            .map(|s| (s.index(), s.time_base(), s.parameters()))
    } else {
        None
    };
    if v_info.is_none() && a_info.is_none() {
        return Err(Error::invalid_input(
            "未找到可倒放的音视频流 / No video or audio stream to reverse",
        ));
    }

    let mut v_pipe = if let Some((idx, tb, rate, params)) = v_info {
        let mut ctx = codec::Context::from_parameters(params)
            .map_err(|e| ffmpeg_err("视频解码器初始化失败 / Video decoder init failed", e))?
            .decoder();
        ctx.set_packet_time_base(tb);
        let dec = ctx
            .video()
            .map_err(|e| ffmpeg_err("视频解码器打开失败 / Video decoder open failed", e))?;
        let w = (options
            .transcode
            .max_width
            .unwrap_or(dec.width())
            .min(dec.width())
            & !1)
            .max(2);
        let h = (options
            .transcode
            .max_height
            .unwrap_or(dec.height())
            .min(dec.height())
            & !1)
            .max(2);
        let src_fps = if rate.0 > 0 && rate.1 > 0 {
            (rate.0 as f64 / rate.1 as f64).round().clamp(1.0, 60.0) as i32
        } else {
            30
        };
        let fps = options
            .transcode
            .frame_rate
            .filter(|&f| f > 0)
            .map(|f| f.clamp(1, 60) as i32)
            .unwrap_or(src_fps);
        let fmt = dec
            .format()
            .descriptor()
            .ok_or_else(|| Error::ffmpeg("Unknown source pixel format"))?
            .name();
        let args = format!(
            "video_size={}x{}:pix_fmt={fmt}:time_base={tb}:pixel_aspect=1/1",
            dec.width(),
            dec.height()
        );
        let end_clause = trim_end
            .map(|e| format!(":end={}", origin + e))
            .unwrap_or_default();
        let chain = format!(
            "trim=start={}{end_clause},setpts=PTS-STARTPTS,fps={fps},scale={w}:{h},format=yuv420p",
            origin + trim_start
        );
        let graph = filters("buffer", &args, "buffersink", &chain)
            .map_err(|e| ffmpeg_err("倒放视频滤镜失败 / Reverse video filter failed", e))?;
        Some((idx, dec, graph, w, h, fps))
    } else {
        None
    };

    let mut a_pipe = if let Some((idx, tb, params)) = a_info {
        let mut ctx = codec::Context::from_parameters(params)
            .map_err(|e| ffmpeg_err("音频解码器初始化失败 / Audio decoder init failed", e))?
            .decoder();
        ctx.set_packet_time_base(tb);
        let dec = ctx
            .audio()
            .map_err(|e| ffmpeg_err("音频解码器打开失败 / Audio decoder open failed", e))?;
        let mut layout = dec.channel_layout();
        if layout.bits() == 0 {
            layout = av::ChannelLayout::default(dec.channels().into());
        }
        let args = format!(
            "time_base={tb}:sample_rate={}:sample_fmt={}:channel_layout=0x{:x}",
            dec.rate(),
            dec.format().name(),
            layout.bits()
        );
        let end_clause = trim_end
            .map(|e| format!(":end={}", origin + e))
            .unwrap_or_default();
        let chain = format!(
            "atrim=start={}{end_clause},asetpts=PTS-STARTPTS,aformat=sample_fmts=flt:sample_rates=48000:channel_layouts=stereo",
            origin + trim_start
        );
        let graph = filters("abuffer", &args, "abuffersink", &chain)
            .map_err(|e| ffmpeg_err("倒放音频滤镜失败 / Reverse audio filter failed", e))?;
        Some((idx, dec, graph))
    } else {
        None
    };

    // Decode & buffer video YUV420P planes + interleaved stereo f32 audio samples.
    let mut yuv_frames: Vec<(Vec<u8>, Vec<u8>, Vec<u8>)> = Vec::new();
    let mut video_bytes_used: usize = 0;
    let mut audio_stereo_samples: Vec<[f32; 2]> = Vec::new();

    let push_yuv = |f: &frame::Video,
                    list: &mut Vec<(Vec<u8>, Vec<u8>, Vec<u8>)>,
                    used: &mut usize|
     -> Result<()> {
        let w = f.width() as usize;
        let h = f.height() as usize;
        let cw = w / 2;
        let ch = h / 2;
        let frame_bytes = w * h + 2 * cw * ch;
        if *used + frame_bytes > REVERSE_MAX_VIDEO_BYTES {
            return Err(Error::invalid_input(
                "倒放缓存超出内存安全上限，请缩短片段或降低输出分辨率 / Reverse buffer exceeded memory guard; shorten clip or lower resolution",
            ));
        }
        let mut y = vec![0u8; w * h];
        let mut u = vec![0u8; cw * ch];
        let mut v = vec![0u8; cw * ch];
        for r in 0..h {
            y[r * w..(r + 1) * w].copy_from_slice(&f.data(0)[r * f.stride(0)..r * f.stride(0) + w]);
        }
        for r in 0..ch {
            u[r * cw..(r + 1) * cw]
                .copy_from_slice(&f.data(1)[r * f.stride(1)..r * f.stride(1) + cw]);
            v[r * cw..(r + 1) * cw]
                .copy_from_slice(&f.data(2)[r * f.stride(2)..r * f.stride(2) + cw]);
        }
        *used += frame_bytes;
        list.push((y, u, v));
        Ok(())
    };

    const REVERSE_MAX_AUDIO_FRAMES: usize = 180 * 48_000;
    let push_audio_f32 = |f: &frame::Audio, out: &mut Vec<[f32; 2]>| -> Result<()> {
        let raw = f.data(0);
        let n_frames = f.samples();
        let need = n_frames * 8;
        if raw.len() >= need {
            if out.len().saturating_add(n_frames) > REVERSE_MAX_AUDIO_FRAMES {
                return Err(Error::invalid_input(
                    "倒放音频缓存超出内存安全上限，请缩短片段区间 / Reverse audio buffer exceeded memory guard; shorten clip range",
                ));
            }
            out.reserve(n_frames);
            for chunk in raw[..need].as_chunks::<8>().0 {
                let l = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                let r = f32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
                out.push([l, r]);
            }
        }
        Ok(())
    };

    for (st, pkt) in source.packets() {
        cancel.check()?;
        let s_idx = st.index();
        if let Some((vi, dec, graph, _, _, _)) = v_pipe.as_mut()
            && s_idx == *vi
        {
            if dec.send_packet(&pkt).is_ok() {
                let mut f = frame::Video::empty();
                while ready(dec.receive_frame(&mut f))
                    .map_err(|e| ffmpeg_err("倒放解码失败 / Reverse decode failed", e))?
                {
                    let pts = f.timestamp().or_else(|| f.pts());
                    f.set_pts(pts);
                    if graph
                        .get("in")
                        .ok_or_else(|| Error::ffmpeg("Missing video filter input"))?
                        .source()
                        .add(&f)
                        .is_err()
                    {
                        break;
                    }
                    let mut out_f = frame::Video::empty();
                    while ready(
                        graph
                            .get("out")
                            .ok_or_else(|| Error::ffmpeg("Missing video filter output"))?
                            .sink()
                            .frame(&mut out_f),
                    )
                    .map_err(|e| ffmpeg_err("倒放滤镜读取失败 / Reverse filter read failed", e))?
                    {
                        push_yuv(&out_f, &mut yuv_frames, &mut video_bytes_used)?;
                    }
                }
            }
        } else if let Some((ai, dec, graph)) = a_pipe.as_mut()
            && s_idx == *ai
            && dec.send_packet(&pkt).is_ok()
        {
            let mut f = frame::Audio::empty();
            while ready(dec.receive_frame(&mut f))
                .map_err(|e| ffmpeg_err("倒放音频解码失败 / Reverse audio decode failed", e))?
            {
                let pts = f.timestamp().or_else(|| f.pts());
                f.set_pts(pts);
                if graph
                    .get("in")
                    .ok_or_else(|| Error::ffmpeg("Missing audio filter input"))?
                    .source()
                    .add(&f)
                    .is_err()
                {
                    break;
                }
                let mut out_f = frame::Audio::empty();
                while ready(
                    graph
                        .get("out")
                        .ok_or_else(|| Error::ffmpeg("Missing audio filter output"))?
                        .sink()
                        .frame(&mut out_f),
                )
                .map_err(|e| ffmpeg_err("倒放音频滤镜失败 / Reverse audio filter failed", e))?
                {
                    push_audio_f32(&out_f, &mut audio_stereo_samples)?;
                }
            }
        }
    }
    let v_dims = v_pipe.as_ref().map(|(_, _, _, w, h, fps)| (*w, *h, *fps));
    if let Some((_, mut dec, mut graph, _, _, _)) = v_pipe {
        let _ = dec.send_eof();
        let mut f = frame::Video::empty();
        while ready(dec.receive_frame(&mut f)).unwrap_or(false) {
            let pts = f.timestamp().or_else(|| f.pts());
            f.set_pts(pts);
            let _ = graph.get("in").map(|mut g| g.source().add(&f));
        }
        let _ = graph.get("in").map(|mut g| g.source().flush());
        let mut out_f = frame::Video::empty();
        while ready(
            graph
                .get("out")
                .ok_or_else(|| Error::ffmpeg("Missing video filter output"))?
                .sink()
                .frame(&mut out_f),
        )
        .unwrap_or(false)
        {
            push_yuv(&out_f, &mut yuv_frames, &mut video_bytes_used)?;
        }
    }
    if let Some((_, mut dec, mut graph)) = a_pipe {
        let _ = dec.send_eof();
        let mut f = frame::Audio::empty();
        while ready(dec.receive_frame(&mut f)).unwrap_or(false) {
            let pts = f.timestamp().or_else(|| f.pts());
            f.set_pts(pts);
            let _ = graph.get("in").map(|mut g| g.source().add(&f));
        }
        let _ = graph.get("in").map(|mut g| g.source().flush());
        let mut out_f = frame::Audio::empty();
        while ready(
            graph
                .get("out")
                .ok_or_else(|| Error::ffmpeg("Missing audio filter output"))?
                .sink()
                .frame(&mut out_f),
        )
        .unwrap_or(false)
        {
            push_audio_f32(&out_f, &mut audio_stereo_samples)?;
        }
    }

    // Reverse in-place!
    yuv_frames.reverse();
    audio_stereo_samples.reverse();
    if yuv_frames.is_empty() && audio_stereo_samples.is_empty() {
        return Err(Error::invalid_input(
            "指定区间内无可倒放的音视频帧 / No video or audio frames decoded in the selected range",
        ));
    }
    report(Progress {
        phase: ProgressPhase::Encoding,
        fraction: Some(0.5),
        processed_seconds: None,
        total_seconds: None,
        speed: None,
        message: None,
    });

    let enc_res = (|| -> std::result::Result<(), av::Error> {
        let mut dest = format::output(&temporary)?;
        let mut v_state = if let Some((w, h, fps)) = v_dims
            && !yuv_frames.is_empty()
        {
            Some((
                open_video_encoder(&mut dest, &options.transcode, w, h, fps, encoder_threads)?,
                w,
                h,
            ))
        } else {
            None
        };
        let mut a_state = if !audio_stereo_samples.is_empty() {
            Some(open_audio_encoder(&mut dest, &options.transcode)?)
        } else {
            None
        };
        let mut dict = av::Dictionary::new();
        if options.transcode.web_optimize
            && matches!(
                options.transcode.output_format,
                OutputFormat::Mp4 | OutputFormat::Mov
            )
        {
            dict.set("movflags", "+faststart");
        }
        dest.write_header_with(dict)?;

        if let Some(((mut v_enc, v_idx, v_tb), w, h)) = v_state.take() {
            let total_v = yuv_frames.len().max(1);
            let wu = w as usize;
            let hu = h as usize;
            let cw = wu / 2;
            let ch = hu / 2;
            for (i, (y, u, v)) in yuv_frames.into_iter().enumerate() {
                if cancel.is_cancelled() {
                    return Err(av::Error::Exit);
                }
                let mut f = frame::Video::new(format::Pixel::YUV420P, w, h);
                let ys = f.stride(0);
                for r in 0..hu {
                    f.data_mut(0)[r * ys..r * ys + wu].copy_from_slice(&y[r * wu..(r + 1) * wu]);
                }
                let us = f.stride(1);
                for r in 0..ch {
                    f.data_mut(1)[r * us..r * us + cw].copy_from_slice(&u[r * cw..(r + 1) * cw]);
                }
                let vs = f.stride(2);
                for r in 0..ch {
                    f.data_mut(2)[r * vs..r * vs + cw].copy_from_slice(&v[r * cw..(r + 1) * cw]);
                }
                f.set_pts(Some(i as i64));
                v_enc.send_frame(&f)?;
                mux_packets(&mut v_enc.0.0, v_tb, v_idx, &mut dest)?;
                if i % 30 == 0 {
                    report(Progress {
                        phase: ProgressPhase::Encoding,
                        fraction: Some(0.5 + 0.4 * (i as f64 / total_v as f64)),
                        processed_seconds: None,
                        total_seconds: None,
                        speed: None,
                        message: None,
                    });
                }
            }
            v_enc.send_eof()?;
            mux_packets(&mut v_enc.0.0, v_tb, v_idx, &mut dest)?;
        }

        if let Some((mut a_enc, a_idx, a_rate, a_fmt, a_lay)) = a_state.take() {
            encode_stereo_f32_buffer(
                &audio_stereo_samples,
                48_000,
                &mut a_enc,
                a_idx,
                a_rate,
                a_fmt,
                a_lay,
                &mut dest,
                cancel,
            )?;
        }
        dest.write_trailer()
    })();

    match enc_res {
        Ok(()) => {
            cancel.check()?;
            finish_temp_output(temporary, output, options.transcode.overwrite)
        }
        Err(av::Error::Exit) => Err(Error::cancelled()),
        Err(e) => Err(ffmpeg_err("倒放编码失败 / Reverse encode failed", e)),
    }
}

#[allow(clippy::too_many_arguments)]
fn encode_stereo_f32_buffer(
    samples: &[[f32; 2]],
    src_rate: u32,
    a_enc: &mut av::encoder::Audio,
    a_idx: usize,
    a_rate: i32,
    a_fmt: format::Sample,
    a_lay: av::ChannelLayout,
    dest: &mut format::context::Output,
    cancel: &CancellationToken,
) -> std::result::Result<(), av::Error> {
    let abuf = format!(
        "time_base=1/{src_rate}:sample_rate={src_rate}:sample_fmt=flt:channel_layout=0x{:x}",
        av::ChannelLayout::STEREO.bits()
    );
    let chain = format!(
        "aformat=sample_fmts={}:sample_rates={}:channel_layouts=0x{:x}",
        a_fmt.name(),
        a_rate,
        a_lay.bits()
    );
    let mut graph = filters("abuffer", &abuf, "abuffersink", &chain)?;
    if a_enc.frame_size() > 0 {
        graph
            .get("out")
            .ok_or(av::Error::Bug)?
            .sink()
            .set_frame_size(a_enc.frame_size());
    }
    let chunk_size = 1024usize;
    let mut in_pts: i64 = 0;
    let mut out_pts: i64 = 0;
    for chunk in samples.chunks(chunk_size) {
        if cancel.is_cancelled() {
            return Err(av::Error::Exit);
        }
        let mut af = frame::Audio::new(
            format::Sample::F32(format::sample::Type::Packed),
            chunk.len(),
            av::ChannelLayout::STEREO,
        );
        af.set_rate(src_rate);
        af.set_pts(Some(in_pts));
        in_pts += chunk.len() as i64;
        let dst = af.data_mut(0);
        for (i, &[l, r]) in chunk.iter().enumerate() {
            dst[i * 8..i * 8 + 4].copy_from_slice(&l.to_le_bytes());
            dst[i * 8 + 4..i * 8 + 8].copy_from_slice(&r.to_le_bytes());
        }
        graph.get("in").ok_or(av::Error::Bug)?.source().add(&af)?;
        let mut out_f = frame::Audio::empty();
        while ready(
            graph
                .get("out")
                .ok_or(av::Error::Bug)?
                .sink()
                .frame(&mut out_f),
        )? {
            out_f.set_pts(Some(out_pts));
            out_pts += out_f.samples() as i64;
            a_enc.send_frame(&out_f)?;
            mux_packets(&mut a_enc.0.0, Rational(1, a_rate), a_idx, dest)?;
        }
    }
    let _ = graph.get("in").ok_or(av::Error::Bug)?.source().flush();
    let mut out_f = frame::Audio::empty();
    while ready(
        graph
            .get("out")
            .ok_or(av::Error::Bug)?
            .sink()
            .frame(&mut out_f),
    )? {
        out_f.set_pts(Some(out_pts));
        out_pts += out_f.samples() as i64;
        a_enc.send_frame(&out_f)?;
        mux_packets(&mut a_enc.0.0, Rational(1, a_rate), a_idx, dest)?;
    }
    a_enc.send_eof()?;
    mux_packets(&mut a_enc.0.0, Rational(1, a_rate), a_idx, dest)
}

/// Stack two videos side-by-side (`Horizontal`) or top-over-bottom (`Vertical`) for comparison.
pub(super) fn stack_videos(
    first: &Path,
    second: &Path,
    output: &Path,
    options: &StackVideosOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
    encoder_threads: usize,
) -> Result<TranscodeResult> {
    if !first.is_file() || !second.is_file() {
        return Err(Error::invalid_input(
            "分屏合成需要两个有效的视频文件 / Both input video files must exist",
        ));
    }
    let temporary = prepare_temp_output(
        output,
        &[first, second],
        options.transcode.overwrite,
        ".libff-stack-",
        "mp4",
    )?;

    struct VideoReader {
        src: format::context::Input,
        stream_idx: usize,
        dec: av::decoder::Video,
        graph: av::filter::Graph,
        eof: bool,
        last_rgba: Vec<u8>,
        w: u32,
        h: u32,
    }
    impl VideoReader {
        fn open(
            path: &Path,
            target_w: u32,
            target_h: u32,
            fps: i32,
        ) -> std::result::Result<Self, av::Error> {
            let src = format::input(path)?;
            let st = src
                .streams()
                .find(|s| is_primary_video(s))
                .ok_or(av::Error::StreamNotFound)?;
            let idx = st.index();
            let tb = st.time_base();
            let mut ctx = codec::Context::from_parameters(st.parameters())?.decoder();
            ctx.set_packet_time_base(tb);
            let dec = ctx.video()?;
            let fmt = dec
                .format()
                .descriptor()
                .ok_or(av::Error::InvalidData)?
                .name();
            let args = format!(
                "video_size={}x{}:pix_fmt={fmt}:time_base={tb}:pixel_aspect=1/1",
                dec.width(),
                dec.height()
            );
            let chain = format!("fps={fps},scale={target_w}:{target_h},format=rgba");
            let graph = filters("buffer", &args, "buffersink", &chain)?;
            let buf_len = checked_rgba_len(target_w, target_h)?;
            Ok(Self {
                src,
                stream_idx: idx,
                dec,
                graph,
                eof: false,
                last_rgba: vec![0u8; buf_len],
                w: target_w,
                h: target_h,
            })
        }
        fn drain_decoder_into_graph(&mut self) -> std::result::Result<bool, av::Error> {
            let mut f = frame::Video::empty();
            while ready(self.dec.receive_frame(&mut f))? {
                let pts = f.timestamp().or_else(|| f.pts());
                f.set_pts(pts);
                let _ = self.graph.get("in").ok_or(av::Error::Bug)?.source().add(&f);
                let mut out = frame::Video::empty();
                if ready(
                    self.graph
                        .get("out")
                        .ok_or(av::Error::Bug)?
                        .sink()
                        .frame(&mut out),
                )? {
                    self.last_rgba = pack_rgba(&out);
                    return Ok(true);
                }
            }
            Ok(false)
        }
        fn next_rgba(&mut self) -> std::result::Result<bool, av::Error> {
            if self.eof {
                return Ok(false);
            }
            let mut out = frame::Video::empty();
            if ready(
                self.graph
                    .get("out")
                    .ok_or(av::Error::Bug)?
                    .sink()
                    .frame(&mut out),
            )? {
                self.last_rgba = pack_rgba(&out);
                return Ok(true);
            }
            if self.drain_decoder_into_graph()? {
                return Ok(true);
            }
            let mut pkt = Packet::empty();
            loop {
                match pkt.read(&mut self.src) {
                    Ok(()) => {
                        if pkt.stream() != self.stream_idx {
                            continue;
                        }
                        match self.dec.send_packet(&pkt) {
                            Ok(()) => {}
                            Err(av::Error::Other {
                                errno: av::error::EAGAIN,
                            }) => {
                                let got = self.drain_decoder_into_graph()?;
                                let _ = self.dec.send_packet(&pkt);
                                if got {
                                    return Ok(true);
                                }
                            }
                            Err(_) => {}
                        }
                        if self.drain_decoder_into_graph()? {
                            return Ok(true);
                        }
                    }
                    Err(av::Error::Eof) => {
                        let _ = self.dec.send_eof();
                        if self.drain_decoder_into_graph()? {
                            return Ok(true);
                        }
                        let _ = self.graph.get("in").ok_or(av::Error::Bug)?.source().flush();
                        if ready(
                            self.graph
                                .get("out")
                                .ok_or(av::Error::Bug)?
                                .sink()
                                .frame(&mut out),
                        )? {
                            self.last_rgba = pack_rgba(&out);
                            return Ok(true);
                        }
                        self.eof = true;
                        return Ok(false);
                    }
                    Err(e) => return Err(e),
                }
            }
        }
    }

    let res = (|| -> std::result::Result<(), av::Error> {
        let probe_dims = |p: &Path| -> std::result::Result<(u32, u32, i32), av::Error> {
            let s = format::input(p)?;
            let st = s
                .streams()
                .find(|x| is_primary_video(x))
                .ok_or(av::Error::StreamNotFound)?;
            let dec = codec::Context::from_parameters(st.parameters())?
                .decoder()
                .video()?;
            let r = st.avg_frame_rate();
            let fps = if r.0 > 0 && r.1 > 0 {
                (r.0 as f64 / r.1 as f64).round().clamp(1.0, 60.0) as i32
            } else {
                30
            };
            Ok((dec.width().max(2), dec.height().max(2), fps))
        };
        let (w1, h1, fps1) = probe_dims(first)?;
        let (w2, h2, _) = probe_dims(second)?;
        let fps = options.fps.map(|f| f.clamp(1, 60) as i32).unwrap_or(fps1);

        let (tw1, th1, tw2, th2, out_w, out_h) = match options.direction {
            StackDirection::Horizontal => {
                let h = (options
                    .target_size
                    .unwrap_or_else(|| h1.min(h2).min(1080))
                    .clamp(64, 2160)
                    & !1)
                    .max(64);
                let rw1 = (((f64::from(w1) * f64::from(h) / f64::from(h1)).round() as u32) & !1)
                    .clamp(2, 3840);
                let rw2 = (((f64::from(w2) * f64::from(h) / f64::from(h2)).round() as u32) & !1)
                    .clamp(2, 3840);
                (rw1, h, rw2, h, rw1 + rw2, h)
            }
            StackDirection::Vertical => {
                let w = (options
                    .target_size
                    .unwrap_or_else(|| w1.min(w2).min(1920))
                    .clamp(64, 3840)
                    & !1)
                    .max(64);
                let rh1 = (((f64::from(h1) * f64::from(w) / f64::from(w1)).round() as u32) & !1)
                    .clamp(2, 2160);
                let rh2 = (((f64::from(h2) * f64::from(w) / f64::from(w2)).round() as u32) & !1)
                    .clamp(2, 2160);
                (w, rh1, w, rh2, w, rh1 + rh2)
            }
        };

        let mut r1 = VideoReader::open(first, tw1, th1, fps)?;
        let mut r2 = VideoReader::open(second, tw2, th2, fps)?;

        let mut dest = format::output(&temporary)?;
        let (mut v_enc, v_idx, v_tb) = open_video_encoder(
            &mut dest,
            &options.transcode,
            out_w,
            out_h,
            fps,
            encoder_threads,
        )?;
        let audio_src_path: Option<&Path> = match options.audio_source {
            StackAudioSource::First => Some(first),
            StackAudioSource::Second => Some(second),
            StackAudioSource::Mix => Some(first),
            StackAudioSource::Remove => None,
        };
        let has_audio_in = |p: &Path| {
            format::input(p).ok().is_some_and(|s| {
                s.streams()
                    .any(|x| x.parameters().medium() == media::Type::Audio)
            })
        };
        let audio_enabled = match options.audio_source {
            StackAudioSource::Remove => false,
            StackAudioSource::First => has_audio_in(first),
            StackAudioSource::Second => has_audio_in(second),
            StackAudioSource::Mix => has_audio_in(first) || has_audio_in(second),
        };
        let audio_state = if audio_enabled {
            Some(open_audio_encoder(&mut dest, &options.transcode)?)
        } else {
            None
        };
        let mut dict = av::Dictionary::new();
        if options.transcode.web_optimize
            && matches!(
                options.transcode.output_format,
                OutputFormat::Mp4 | OutputFormat::Mov
            )
        {
            dict.set("movflags", "+faststart");
        }
        dest.write_header_with(dict)?;

        let mut scaler = scaling::Context::get(
            format::Pixel::RGBA,
            out_w,
            out_h,
            format::Pixel::YUV420P,
            out_w,
            out_h,
            scaling::Flags::BILINEAR,
        )?;
        let canvas_len = checked_rgba_len(out_w, out_h)?;
        let mut canvas = vec![0u8; canvas_len];
        let mut pts: i64 = 0;

        loop {
            if cancel.is_cancelled() {
                return Err(av::Error::Exit);
            }
            let got1 = r1.next_rgba()?;
            let got2 = r2.next_rgba()?;
            if !got1 && !got2 {
                break;
            }
            match options.direction {
                StackDirection::Horizontal => {
                    let row1 = r1.w as usize * 4;
                    let row2 = r2.w as usize * 4;
                    let dst_row = out_w as usize * 4;
                    for y in 0..out_h as usize {
                        let d = y * dst_row;
                        canvas[d..d + row1]
                            .copy_from_slice(&r1.last_rgba[y * row1..(y + 1) * row1]);
                        canvas[d + row1..d + row1 + row2]
                            .copy_from_slice(&r2.last_rgba[y * row2..(y + 1) * row2]);
                    }
                }
                StackDirection::Vertical => {
                    let bytes1 = (r1.w * r1.h * 4) as usize;
                    let bytes2 = (r2.w * r2.h * 4) as usize;
                    canvas[..bytes1].copy_from_slice(&r1.last_rgba[..bytes1]);
                    canvas[bytes1..bytes1 + bytes2].copy_from_slice(&r2.last_rgba[..bytes2]);
                }
            }
            let rgba_f = rgba_to_video_frame(&canvas, out_w, out_h);
            let mut yuv_f = frame::Video::empty();
            scaler.run(&rgba_f, &mut yuv_f)?;
            yuv_f.set_pts(Some(pts));
            v_enc.send_frame(&yuv_f)?;
            mux_packets(&mut v_enc.0.0, v_tb, v_idx, &mut dest)?;
            pts += 1;
            if pts % 30 == 0 {
                report(Progress {
                    phase: ProgressPhase::Encoding,
                    fraction: None,
                    processed_seconds: Some(pts as f64 / f64::from(fps)),
                    total_seconds: None,
                    speed: None,
                    message: None,
                });
            }
        }
        v_enc.send_eof()?;
        mux_packets(&mut v_enc.0.0, v_tb, v_idx, &mut dest)?;

        if let Some((mut a_enc, a_idx, a_rate, a_fmt, a_lay)) = audio_state {
            let total_secs = pts as f64 / f64::from(fps);
            if options.audio_source == StackAudioSource::Mix
                && has_audio_in(first)
                && has_audio_in(second)
            {
                let s1 = decode_stereo_f32(first, total_secs, cancel)?;
                let s2 = decode_stereo_f32(second, total_secs, cancel)?;
                let len = s1.len().max(s2.len());
                let mut mixed = Vec::with_capacity(len);
                for i in 0..len {
                    let [l1, r1] = s1.get(i).copied().unwrap_or([0.0, 0.0]);
                    let [l2, r2] = s2.get(i).copied().unwrap_or([0.0, 0.0]);
                    mixed.push([
                        ((l1 + l2) * 0.707).clamp(-1.0, 1.0),
                        ((r1 + r2) * 0.707).clamp(-1.0, 1.0),
                    ]);
                }
                encode_stereo_f32_buffer(
                    &mixed, 48_000, &mut a_enc, a_idx, a_rate, a_fmt, a_lay, &mut dest, cancel,
                )?;
            } else if let Some(path) = audio_src_path.filter(|p| has_audio_in(p)) {
                encode_looped_audio(
                    path, &mut a_enc, a_idx, a_rate, a_fmt, a_lay, total_secs, 0.0, false,
                    &mut dest, cancel,
                )?;
            } else if has_audio_in(second) {
                encode_looped_audio(
                    second, &mut a_enc, a_idx, a_rate, a_fmt, a_lay, total_secs, 0.0, false,
                    &mut dest, cancel,
                )?;
            }
        }
        dest.write_trailer()
    })();

    match res {
        Ok(()) => {
            cancel.check()?;
            finish_temp_output(temporary, output, options.transcode.overwrite)
        }
        Err(av::Error::Exit) => Err(Error::cancelled()),
        Err(e) => Err(ffmpeg_err("分屏视频合成失败 / Stack videos failed", e)),
    }
}

fn decode_stereo_f32(
    path: &Path,
    max_secs: f64,
    cancel: &CancellationToken,
) -> std::result::Result<Vec<[f32; 2]>, av::Error> {
    let mut src = format::input(path)?;
    let st = src
        .streams()
        .find(|s| s.parameters().medium() == media::Type::Audio)
        .ok_or(av::Error::StreamNotFound)?;
    let idx = st.index();
    let tb = st.time_base();
    let mut ctx = codec::Context::from_parameters(st.parameters())?.decoder();
    ctx.set_packet_time_base(tb);
    let mut dec = ctx.audio()?;
    let mut layout = dec.channel_layout();
    if layout.bits() == 0 {
        layout = av::ChannelLayout::default(dec.channels().into());
    }
    let args = format!(
        "time_base={tb}:sample_rate={}:sample_fmt={}:channel_layout=0x{:x}",
        dec.rate(),
        dec.format().name(),
        layout.bits()
    );
    let mut graph = filters(
        "abuffer",
        &args,
        "abuffersink",
        "aformat=sample_fmts=flt:sample_rates=48000:channel_layouts=stereo",
    )?;
    let max_samples = (max_secs * 48_000.0).round() as usize;
    let mut out = Vec::new();
    let drain = |g: &mut av::filter::Graph,
                 buf: &mut Vec<[f32; 2]>|
     -> std::result::Result<(), av::Error> {
        let mut af = frame::Audio::empty();
        while ready(g.get("out").ok_or(av::Error::Bug)?.sink().frame(&mut af))? {
            let raw = af.data(0);
            let n = af.samples();
            if raw.len() >= n * 8 {
                for ch in raw[..n * 8].as_chunks::<8>().0 {
                    if buf.len() >= max_samples {
                        return Ok(());
                    }
                    buf.push([
                        f32::from_le_bytes([ch[0], ch[1], ch[2], ch[3]]),
                        f32::from_le_bytes([ch[4], ch[5], ch[6], ch[7]]),
                    ]);
                }
            }
        }
        Ok(())
    };
    for (s, pkt) in src.packets() {
        if cancel.is_cancelled() {
            return Err(av::Error::Exit);
        }
        if s.index() != idx {
            continue;
        }
        if dec.send_packet(&pkt).is_err() {
            continue;
        }
        let mut f = frame::Audio::empty();
        while ready(dec.receive_frame(&mut f))? {
            let _ = graph.get("in").ok_or(av::Error::Bug)?.source().add(&f);
            drain(&mut graph, &mut out)?;
            if out.len() >= max_samples {
                return Ok(out);
            }
        }
    }
    let _ = dec.send_eof();
    let mut f = frame::Audio::empty();
    while ready(dec.receive_frame(&mut f))? {
        let _ = graph.get("in").ok_or(av::Error::Bug)?.source().add(&f);
        drain(&mut graph, &mut out)?;
    }
    let _ = graph.get("in").ok_or(av::Error::Bug)?.source().flush();
    drain(&mut graph, &mut out)?;
    Ok(out)
}

fn format_srt_ts(secs: f64) -> String {
    let ms = (secs.max(0.0) * 1000.0).round() as u64;
    let h = ms / 3_600_000;
    let m = (ms % 3_600_000) / 60_000;
    let s = (ms % 60_000) / 1000;
    let r = ms % 1000;
    format!("{h:02}:{m:02}:{s:02},{r:03}")
}

fn format_vtt_ts(secs: f64) -> String {
    format_srt_ts(secs).replace(',', ".")
}

fn format_ass_ts(secs: f64) -> String {
    let cs = (secs.max(0.0) * 100.0).round() as u64;
    let h = cs / 360_000;
    let m = (cs % 360_000) / 6_000;
    let s = (cs % 6_000) / 100;
    let r = cs % 100;
    format!("{h}:{m:02}:{s:02}.{r:02}")
}

fn strip_ass_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_brace = false;
    for ch in raw.chars() {
        match ch {
            '{' => in_brace = true,
            '}' => in_brace = false,
            _ if !in_brace => out.push(ch),
            _ => {}
        }
    }
    out.replace("\\N", "\n")
        .replace("\\n", "\n")
        .trim()
        .to_owned()
}

fn extract_plain_subtitle_text(codec_id: codec::Id, raw: &str) -> String {
    if matches!(codec_id, codec::Id::ASS | codec::Id::SSA) {
        // MKV ASS packet payload is: ReadOrder,Layer,Style,Name,MarginL,MarginR,MarginV,Effect,Text
        let text_part = raw.splitn(9, ',').nth(8).unwrap_or(raw);
        strip_ass_tags(text_part)
    } else {
        raw.trim().replace("\r\n", "\n")
    }
}

/// Extract an embedded text subtitle track (SubRip / ASS / SSA / WebVTT) into `.srt`, `.ass`, or `.vtt`.
pub(super) fn extract_subtitle(
    input: &Path,
    output: &Path,
    options: &ExtractSubtitleOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
) -> Result<TranscodeResult> {
    if !input.is_file() {
        return Err(
            Error::invalid_input("输入文件不存在 / Input file does not exist").with_path(input),
        );
    }
    let temporary = prepare_temp_output(
        output,
        &[input],
        options.overwrite,
        ".libff-sub-",
        options.format.extension(),
    )?;

    let mut source = format::input(input)
        .map_err(|e| ffmpeg_err("打开媒体文件失败 / Failed to open input", e))?;
    let sub_streams: Vec<(usize, av::Rational, codec::Id)> = source
        .streams()
        .filter(|s| s.parameters().medium() == media::Type::Subtitle)
        .map(|s| (s.index(), s.time_base(), s.parameters().id()))
        .collect();
    if sub_streams.is_empty() {
        return Err(Error::invalid_input(
            "视频中不包含内嵌字幕轨 / Input has no embedded subtitle tracks",
        ));
    }
    let &(sub_idx, sub_tb, sub_codec) = sub_streams.get(options.stream_index).ok_or_else(|| {
        Error::invalid_input(format!(
            "字幕轨索引 {} 超出范围（共 {} 条） / Subtitle track index {} out of range ({} available)",
            options.stream_index,
            sub_streams.len(),
            options.stream_index,
            sub_streams.len()
        ))
    })?;
    if !matches!(
        sub_codec,
        codec::Id::SUBRIP
            | codec::Id::SRT
            | codec::Id::ASS
            | codec::Id::SSA
            | codec::Id::WEBVTT
            | codec::Id::TEXT
            | codec::Id::MOV_TEXT
    ) {
        return Err(Error::unsupported(format!(
            "仅支持提取文本字幕（SRT/ASS/WebVTT/mov_text），当前为图形字幕 {:?} / Only text subtitles can be extracted (found {:?})",
            sub_codec, sub_codec
        )));
    }

    let mut cues: Vec<(f64, f64, String)> = Vec::new();
    let mut pkt = Packet::empty();
    loop {
        cancel.check()?;
        match pkt.read(&mut source) {
            Ok(()) => {}
            Err(av::Error::Eof) => break,
            Err(e) => {
                return Err(ffmpeg_err(
                    "读取字幕数据包失败 / Failed to read subtitle packet",
                    e,
                ));
            }
        }
        if pkt.stream() != sub_idx {
            continue;
        }
        let Some(data) = pkt.data() else {
            continue;
        };
        let payload = if sub_codec == codec::Id::MOV_TEXT && data.len() >= 2 {
            let len = u16::from_be_bytes([data[0], data[1]]) as usize;
            let end = (2 + len).min(data.len());
            String::from_utf8_lossy(&data[2..end]).into_owned()
        } else {
            String::from_utf8_lossy(data).into_owned()
        };
        let start = pkt
            .pts()
            .or_else(|| pkt.dts())
            .map(|t| t as f64 * f64::from(sub_tb))
            .unwrap_or(0.0)
            .max(0.0);
        let dur = if pkt.duration() > 0 {
            (pkt.duration() as f64 * f64::from(sub_tb)).max(0.05)
        } else {
            1.5
        };
        let text = extract_plain_subtitle_text(sub_codec, &payload);
        if !text.is_empty() {
            cues.push((start, start + dur, text));
        }
    }
    if cues.is_empty() {
        return Err(Error::invalid_input(
            "该字幕轨中没有可提取的文本条目 / Selected subtitle track contains no text entries",
        ));
    }

    let mut content = String::new();
    match options.format {
        ExtractSubtitleFormat::Srt => {
            for (i, (start, end, text)) in cues.iter().enumerate() {
                content.push_str(&format!(
                    "{}\n{} --> {}\n{}\n\n",
                    i + 1,
                    format_srt_ts(*start),
                    format_srt_ts(*end),
                    text
                ));
            }
        }
        ExtractSubtitleFormat::Webvtt => {
            content.push_str("WEBVTT\n\n");
            for (start, end, text) in &cues {
                content.push_str(&format!(
                    "{} --> {}\n{}\n\n",
                    format_vtt_ts(*start),
                    format_vtt_ts(*end),
                    text
                ));
            }
        }
        ExtractSubtitleFormat::Ass => {
            content.push_str(
                "[Script Info]\nScriptType: v4.00+\nPlayResX: 1920\nPlayResY: 1080\n\n\
                 [V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
                 Style: Default,Microsoft YaHei,48,&H00FFFFFF,&H000000FF,&H00000000,&H64000000,0,0,0,0,100,100,0,0,1,2,1,2,20,20,24,1\n\n\
                 [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
            );
            for (start, end, text) in &cues {
                let escaped = text.replace('\n', "\\N");
                content.push_str(&format!(
                    "Dialogue: 0,{},{},Default,,0,0,0,,{}\n",
                    format_ass_ts(*start),
                    format_ass_ts(*end),
                    escaped
                ));
            }
        }
    }

    {
        let mut file = fs::File::create(&temporary).map_err(Error::from)?;
        file.write_all(content.as_bytes()).map_err(Error::from)?;
        file.sync_all().map_err(Error::from)?;
    }
    report(Progress {
        phase: ProgressPhase::Finalizing,
        fraction: Some(1.0),
        processed_seconds: None,
        total_seconds: None,
        speed: None,
        message: None,
    });
    cancel.check()?;
    finish_temp_output(temporary, output, options.overwrite)
}
