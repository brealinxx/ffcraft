use std::{
    path::Path,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use ffmpeg_next::{self as av, Rational, codec, format, frame, media};

/// Compute a single shared timeline origin (in seconds) across all video/audio streams of the
/// container so video and audio PTS values always live on the exact same clock — even when
/// B-frame edit lists or AAC priming offsets give video and audio different stream `start_time`s.
fn container_origin(source: &format::context::Input) -> f64 {
    let mut min_start: Option<f64> = None;
    for s in source.streams() {
        let medium = s.parameters().medium();
        let is_video = medium == media::Type::Video
            && !s
                .disposition()
                .contains(format::stream::Disposition::ATTACHED_PIC);
        let is_audio = medium == media::Type::Audio;
        if (is_video || is_audio) && s.start_time() != av::ffi::AV_NOPTS_VALUE {
            let t = s.start_time() as f64 * f64::from(s.time_base());
            min_start = Some(min_start.map_or(t, |cur| cur.min(t)));
        }
    }
    min_start.unwrap_or(0.0)
}

use super::{
    AspectRatio, AudioMixdown, AudioMode, AudioPreviewChunk, AudioWaveformSummary,
    CancellationToken, CropMargins, DeinterlaceMode, DenoiseMode, OutputFormat, PreviewFrame,
    PreviewPair, SharpenMode, SilenceInterval, SilenceReport, StreamPreviewOptions, SubtitleMode,
    TranscodeOptions, VideoRotation, mux,
    track::{
        BuiltVideoGraph, build_full_video_graph, compute_target_dimensions, filters,
        push_audio_effects, ready,
    },
};

fn pack_bgra(frame: &frame::Video) -> Vec<u8> {
    let w = frame.width() as usize;
    let h = frame.height() as usize;
    let stride = frame.stride(0);
    let data = frame.data(0);
    let row_bytes = w * 4;
    let mut out = vec![0u8; row_bytes * h];
    for y in 0..h {
        let src_start = y * stride;
        let dst_start = y * row_bytes;
        if src_start + row_bytes <= data.len() {
            out[dst_start..dst_start + row_bytes]
                .copy_from_slice(&data[src_start..src_start + row_bytes]);
        }
    }
    out
}

fn fit_bounds(w: u32, h: u32, max_dim: u32) -> (u32, u32) {
    let max_dim = max_dim.max(64);
    if w <= max_dim && h <= max_dim {
        return (w.max(2), h.max(2));
    }
    let scale = (max_dim as f64 / w as f64).min(max_dim as f64 / h as f64);
    let out_w = ((w as f64 * scale).round() as u32 & !1).max(2);
    let out_h = ((h as f64 * scale).round() as u32 & !1).max(2);
    (out_w, out_h)
}

fn has_visual_edits(opts: &TranscodeOptions) -> bool {
    !opts.crop.is_empty()
        || opts.rotation != VideoRotation::None
        || opts.flip_horizontal
        || opts.flip_vertical
        || opts.aspect_ratio != AspectRatio::Original
        || opts.deinterlace != DeinterlaceMode::Off
        || opts.denoise != DenoiseMode::Off
        || opts.sharpen != SharpenMode::Off
        || opts.deband
        || opts.grayscale
        || (opts.brightness.is_finite() && opts.brightness.abs() > 0.005)
        || (opts.contrast.is_finite() && (opts.contrast - 1.).abs() > 0.005)
        || (opts.saturation.is_finite() && (opts.saturation - 1.).abs() > 0.005)
        || opts.blur_region.is_some_and(|r| r.is_active())
        || opts.subtitle_mode == SubtitleMode::BurnFirst
        || opts
            .subtitle_burn_in
            .as_ref()
            .is_some_and(|s| !s.path.as_os_str().is_empty())
        || opts
            .text_watermark
            .as_ref()
            .is_some_and(|w| !w.text.trim().is_empty())
        || opts.alpha_split.is_active()
        || opts.hdr_tonemap.is_active()
        || opts.builtin_look.is_active()
        || opts
            .lut_path
            .as_deref()
            .is_some_and(|p| !p.as_os_str().is_empty())
        || opts
            .watermark
            .as_ref()
            .is_some_and(|w| !w.image_path.as_os_str().is_empty())
}

fn decode_target_frame(
    source: &mut format::context::Input,
    video_index: usize,
    time_base: Rational,
    origin: f64,
    target_seconds: f64,
    decoder: &mut av::decoder::Video,
    cancel: &CancellationToken,
) -> Result<(frame::Video, f64), av::Error> {
    let duration_seconds = if source.duration() > 0 && source.duration() != av::ffi::AV_NOPTS_VALUE
    {
        source.duration() as f64 / av::ffi::AV_TIME_BASE as f64
    } else {
        0.
    };
    let clamped_target = if duration_seconds > 0.1 {
        target_seconds.clamp(0., (duration_seconds - 0.04).max(0.))
    } else {
        0.
    };
    if clamped_target > 0.05 && duration_seconds > 0.5 {
        let seek_ts = ((origin + clamped_target) * av::ffi::AV_TIME_BASE as f64) as i64;
        let _ = source.seek(seek_ts, ..seek_ts);
        decoder.flush();
    }

    let mut latest: Option<(frame::Video, f64)> = None;
    let mut decoded_count = 0usize;
    let max_decode_frames = 120usize;
    let mut reached = false;

    for (stream, packet) in source.packets() {
        if cancel.is_cancelled() {
            return Err(av::Error::Exit);
        }
        if stream.index() != video_index {
            continue;
        }
        if decoder.send_packet(&packet).is_err() {
            continue;
        }
        let mut frame = frame::Video::empty();
        while ready(decoder.receive_frame(&mut frame))? {
            decoded_count += 1;
            let pts_secs = frame
                .timestamp()
                .map(|ts| ts as f64 * f64::from(time_base) - origin)
                .unwrap_or(clamped_target)
                .max(0.);
            let found = clamped_target <= 0.05
                || pts_secs >= clamped_target - 0.03
                || decoded_count >= max_decode_frames;
            latest = Some((frame, pts_secs));
            if found {
                reached = true;
                break;
            }
            frame = frame::Video::empty();
        }
        if reached {
            break;
        }
    }

    if !reached {
        let _ = decoder.send_eof();
        let mut frame = frame::Video::empty();
        while ready(decoder.receive_frame(&mut frame))? {
            let pts_secs = frame
                .timestamp()
                .map(|ts| ts as f64 * f64::from(time_base) - origin)
                .unwrap_or(clamped_target)
                .max(0.);
            let found = clamped_target <= 0.05 || pts_secs >= clamped_target - 0.03;
            latest = Some((frame, pts_secs));
            if found {
                break;
            }
            frame = frame::Video::empty();
        }
    }

    latest.ok_or(av::Error::Eof)
}

fn run_single_frame_graph(
    input_frame: &frame::Video,
    time_base: Rational,
    sar: Rational,
    chain: &str,
) -> Result<frame::Video, av::Error> {
    let src_fmt = input_frame
        .format()
        .descriptor()
        .ok_or(av::Error::InvalidData)?
        .name();
    let args = format!(
        "video_size={}x{}:pix_fmt={src_fmt}:time_base={time_base}:pixel_aspect={sar}",
        input_frame.width(),
        input_frame.height(),
    );
    let mut graph = filters("buffer", &args, "buffersink", chain)?;
    graph
        .get("in")
        .ok_or(av::Error::Bug)?
        .source()
        .add(input_frame)?;
    let _ = graph.get("in").ok_or(av::Error::Bug)?.source().flush();
    let mut out = frame::Video::empty();
    let mut out_ctx = graph.get("out").ok_or(av::Error::Bug)?;
    if ready(out_ctx.sink().frame(&mut out))? {
        return Ok(out);
    }
    Err(av::Error::Eof)
}

pub(super) fn render_pair(
    input: &Path,
    timestamp_seconds: f64,
    opts: &TranscodeOptions,
    max_dimension: u32,
    cancel: &CancellationToken,
) -> Result<PreviewPair, av::Error> {
    let started = Instant::now();
    let token = cancel.clone();
    let mut source = format::input_with_interrupt(input, move || {
        token.is_cancelled() || started.elapsed() >= Duration::from_secs(15)
    })?;
    let video_stream = source
        .streams()
        .find(|s| {
            s.parameters().medium() == media::Type::Video
                && !s
                    .disposition()
                    .contains(format::stream::Disposition::ATTACHED_PIC)
        })
        .ok_or(av::Error::StreamNotFound)?;
    let video_index = video_stream.index();
    let time_base = video_stream.time_base();
    let origin = container_origin(&source);
    let mut ctx = codec::Context::from_parameters(video_stream.parameters())?.decoder();
    ctx.set_packet_time_base(time_base);
    let mut decoder = ctx.video()?;

    let (decoded, actual_ts) = decode_target_frame(
        &mut source,
        video_index,
        time_base,
        origin,
        timestamp_seconds,
        &mut decoder,
        cancel,
    )?;
    if cancel.is_cancelled() {
        return Err(av::Error::Exit);
    }

    let src_w = decoded.width();
    let src_h = decoded.height();
    let sar = decoder.aspect_ratio();
    let sar = if sar.0 > 0 && sar.1 > 0 {
        sar
    } else {
        Rational(1, 1)
    };

    let (raw_w, raw_h) = fit_bounds(src_w, src_h, max_dimension);
    let raw_chain = format!("scale={raw_w}:{raw_h},format=bgra");
    let raw_video = run_single_frame_graph(&decoded, time_base, sar, &raw_chain)?;
    let raw = PreviewFrame {
        width: raw_video.width(),
        height: raw_video.height(),
        bgra: pack_bgra(&raw_video),
        timestamp_seconds: actual_ts,
        source_width: src_w,
        source_height: src_h,
    };

    if cancel.is_cancelled() {
        return Err(av::Error::Exit);
    }

    let is_image_output = matches!(
        opts.output_format,
        OutputFormat::Jpeg | OutputFormat::Png | OutputFormat::Webp
    );
    let source_bytes = if is_image_output {
        std::fs::metadata(input).ok().map(|m| m.len())
    } else {
        None
    };

    if is_image_output
        && !opts.stream_copy
        && let Some((encoded_frame, encoded_len)) =
            render_encoded_image_preview(input, opts, max_dimension, cancel)
    {
        return Ok(PreviewPair {
            raw,
            filtered: encoded_frame,
            source_bytes,
            encoded_bytes: Some(encoded_len),
        });
    }

    let filtered = if opts.stream_copy || !has_visual_edits(opts) {
        raw.clone()
    } else {
        let crop = opts.crop;
        let cropped_w = src_w.saturating_sub(crop.left + crop.right);
        let cropped_h = src_h.saturating_sub(crop.top + crop.bottom);
        if cropped_w < 2 || cropped_h < 2 {
            return Err(av::Error::InvalidData);
        }
        let (eff_w, eff_h) = match opts.rotation {
            VideoRotation::Rotate90 | VideoRotation::Rotate270 => (cropped_h, cropped_w),
            VideoRotation::None | VideoRotation::Rotate180 => (cropped_w, cropped_h),
        };
        let (target_w, target_h) = compute_target_dimensions(eff_w, eff_h, opts, true);
        let (flt_w, flt_h) = fit_bounds(target_w, target_h, max_dimension);
        let coord_scale = (
            f64::from(flt_w) / f64::from(target_w.max(1)),
            f64::from(flt_h) / f64::from(target_h.max(1)),
        );

        let src_fmt = decoded
            .format()
            .descriptor()
            .ok_or(av::Error::InvalidData)?
            .name();
        let buf_args = format!(
            "video_size={}x{}:pix_fmt={src_fmt}:time_base={time_base}:pixel_aspect={sar}",
            decoded.width(),
            decoded.height(),
        );
        let mut built = build_full_video_graph(
            &buf_args,
            &[],
            opts,
            Some(input),
            cropped_w,
            cropped_h,
            flt_w,
            flt_h,
            coord_scale,
            None,
            &[],
            None,
            "bgra",
        )?;
        built
            .graph
            .get("in")
            .ok_or(av::Error::Bug)?
            .source()
            .add(&decoded)?;
        let _ = built
            .graph
            .get("in")
            .ok_or(av::Error::Bug)?
            .source()
            .flush();
        let mut flt_video = frame::Video::empty();
        if !ready(
            built
                .graph
                .get("out")
                .ok_or(av::Error::Bug)?
                .sink()
                .frame(&mut flt_video),
        )? {
            return Err(av::Error::Eof);
        }
        let mut out_w = flt_video.width();
        let mut out_h = flt_video.height();
        let mut out_bgra = pack_bgra(&flt_video);
        let has_grade = opts.hdr_tonemap.is_active()
            || opts.builtin_look.is_active()
            || opts
                .lut_path
                .as_deref()
                .is_some_and(|p| !p.as_os_str().is_empty());
        if opts.alpha_split.requires_rgba_transform() || has_grade {
            // Convert BGRA -> RGBA, apply HDR tonemap / Look / 3D LUT / Alpha Split, convert back to BGRA.
            let mut rgba = out_bgra;
            for px in rgba.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
            if has_grade {
                let lut = opts
                    .lut_path
                    .as_deref()
                    .filter(|p| !p.as_os_str().is_empty())
                    .and_then(|p| crate::cinema_audio::CubeLut3D::from_file(p).ok());
                crate::cinema_audio::apply_color_grade_rgba(
                    &mut rgba,
                    opts.hdr_tonemap,
                    opts.builtin_look,
                    lut.as_ref(),
                    opts.lut_intensity,
                );
            }
            let (mut tr, tw, th) = if opts.alpha_split.requires_rgba_transform() {
                crate::pro_pipeline::transform_alpha_split_rgba(
                    &rgba,
                    out_w,
                    out_h,
                    opts.alpha_split,
                )
            } else {
                (rgba, out_w, out_h)
            };
            for px in tr.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
            out_w = tw;
            out_h = th;
            out_bgra = tr;
        }
        PreviewFrame {
            width: out_w,
            height: out_h,
            bgra: out_bgra,
            timestamp_seconds: actual_ts,
            source_width: src_w,
            source_height: src_h,
        }
    };

    Ok(PreviewPair {
        raw,
        filtered,
        source_bytes,
        encoded_bytes: None,
    })
}

/// Encode the image using the exact active export settings (format, quality, PNG level, crop,
/// rotation, resize) into a private temporary file, measure the true encoded byte size, and decode
/// it back to BGRA so the Before/After split reveals real compression artifacts and size savings.
fn render_encoded_image_preview(
    input: &Path,
    opts: &TranscodeOptions,
    max_dimension: u32,
    cancel: &CancellationToken,
) -> Option<(PreviewFrame, u64)> {
    let ext = match opts.output_format {
        OutputFormat::Jpeg => ".jpg",
        OutputFormat::Png => ".png",
        OutputFormat::Webp => ".webp",
        _ => return None,
    };
    let tmp = tempfile::Builder::new()
        .prefix(".ffcraft-imgprev-")
        .suffix(ext)
        .tempfile()
        .ok()?;
    let tmp_path = tmp.path().to_path_buf();
    let mut enc_opts = opts.clone();
    enc_opts.overwrite = true;
    enc_opts.two_pass = false;
    mux::run(input, &tmp_path, &enc_opts, cancel, &|_| {}, None, 2).ok()?;
    if cancel.is_cancelled() {
        return None;
    }
    let encoded_bytes = std::fs::metadata(&tmp_path).ok()?.len();
    if encoded_bytes == 0 {
        return None;
    }

    let token = cancel.clone();
    let mut source = format::input_with_interrupt(&tmp_path, move || token.is_cancelled()).ok()?;
    let video_stream = source
        .streams()
        .find(|s| s.parameters().medium() == media::Type::Video)?;
    let video_index = video_stream.index();
    let time_base = video_stream.time_base();
    let mut ctx = codec::Context::from_parameters(video_stream.parameters())
        .ok()?
        .decoder();
    ctx.set_packet_time_base(time_base);
    let mut decoder = ctx.video().ok()?;
    let (decoded, _) = decode_target_frame(
        &mut source,
        video_index,
        time_base,
        0.,
        0.,
        &mut decoder,
        cancel,
    )
    .ok()?;
    let enc_w = decoded.width();
    let enc_h = decoded.height();
    let sar = decoder.aspect_ratio();
    let sar = if sar.0 > 0 && sar.1 > 0 {
        sar
    } else {
        Rational(1, 1)
    };
    let (disp_w, disp_h) = fit_bounds(enc_w, enc_h, max_dimension);
    let chain = format!("scale={disp_w}:{disp_h},format=bgra");
    let bgra_frame = run_single_frame_graph(&decoded, time_base, sar, &chain).ok()?;
    let frame = PreviewFrame {
        width: bgra_frame.width(),
        height: bgra_frame.height(),
        bgra: pack_bgra(&bgra_frame),
        timestamp_seconds: 0.,
        source_width: enc_w,
        source_height: enc_h,
    };
    drop(tmp);
    Some((frame, encoded_bytes))
}

struct PersistentGraphs {
    src_w: u32,
    src_h: u32,
    src_fmt: format::Pixel,
    raw_graph: av::filter::Graph,
    filtered_graph: Option<BuiltVideoGraph>,
}

impl PersistentGraphs {
    fn build(
        source_path: &Path,
        frame: &frame::Video,
        time_base: Rational,
        sar: Rational,
        opts: &TranscodeOptions,
        max_dimension: u32,
    ) -> Result<Self, av::Error> {
        let src_w = frame.width();
        let src_h = frame.height();
        let src_fmt_name = frame
            .format()
            .descriptor()
            .ok_or(av::Error::InvalidData)?
            .name();
        let args = format!(
            "video_size={}x{}:pix_fmt={src_fmt_name}:time_base={time_base}:pixel_aspect={sar}",
            src_w, src_h
        );
        let (raw_w, raw_h) = fit_bounds(src_w, src_h, max_dimension);
        let raw_chain = format!("scale={raw_w}:{raw_h},format=bgra");
        let raw_graph = filters("buffer", &args, "buffersink", &raw_chain)?;

        let filtered_graph = if opts.stream_copy || !has_visual_edits(opts) {
            None
        } else {
            let crop = opts.crop;
            let cropped_w = src_w.saturating_sub(crop.left + crop.right);
            let cropped_h = src_h.saturating_sub(crop.top + crop.bottom);
            if cropped_w < 2 || cropped_h < 2 {
                return Err(av::Error::InvalidData);
            }
            let (eff_w, eff_h) = match opts.rotation {
                VideoRotation::Rotate90 | VideoRotation::Rotate270 => (cropped_h, cropped_w),
                VideoRotation::None | VideoRotation::Rotate180 => (cropped_w, cropped_h),
            };
            let (target_w, target_h) = compute_target_dimensions(eff_w, eff_h, opts, true);
            let (flt_w, flt_h) = fit_bounds(target_w, target_h, max_dimension);
            let coord_scale = (
                f64::from(flt_w) / f64::from(target_w.max(1)),
                f64::from(flt_h) / f64::from(target_h.max(1)),
            );
            Some(build_full_video_graph(
                &args,
                &[],
                opts,
                Some(source_path),
                cropped_w,
                cropped_h,
                flt_w,
                flt_h,
                coord_scale,
                None,
                &[],
                None,
                "bgra",
            )?)
        };
        Ok(Self {
            src_w,
            src_h,
            src_fmt: frame.format(),
            raw_graph,
            filtered_graph,
        })
    }

    fn process(
        &mut self,
        frame: &frame::Video,
        pts_secs: f64,
    ) -> Result<Option<PreviewPair>, av::Error> {
        self.raw_graph
            .get("in")
            .ok_or(av::Error::Bug)?
            .source()
            .add(frame)?;
        let mut raw_out: Option<frame::Video> = None;
        {
            let mut sink_ctx = self.raw_graph.get("out").ok_or(av::Error::Bug)?;
            let mut candidate = frame::Video::empty();
            while ready(sink_ctx.sink().frame(&mut candidate))? {
                raw_out = Some(candidate);
                candidate = frame::Video::empty();
            }
        }
        let Some(raw_out) = raw_out else {
            return Ok(None);
        };
        let raw = PreviewFrame {
            width: raw_out.width(),
            height: raw_out.height(),
            bgra: pack_bgra(&raw_out),
            timestamp_seconds: pts_secs,
            source_width: self.src_w,
            source_height: self.src_h,
        };
        let filtered = if let Some(built) = self.filtered_graph.as_mut() {
            built
                .graph
                .get("in")
                .ok_or(av::Error::Bug)?
                .source()
                .add(frame)?;
            let mut flt_out: Option<frame::Video> = None;
            {
                let mut sink_ctx = built.graph.get("out").ok_or(av::Error::Bug)?;
                let mut candidate = frame::Video::empty();
                while ready(sink_ctx.sink().frame(&mut candidate))? {
                    flt_out = Some(candidate);
                    candidate = frame::Video::empty();
                }
            }
            let Some(flt_out) = flt_out else {
                return Ok(None);
            };
            PreviewFrame {
                width: flt_out.width(),
                height: flt_out.height(),
                bgra: pack_bgra(&flt_out),
                timestamp_seconds: pts_secs,
                source_width: self.src_w,
                source_height: self.src_h,
            }
        } else {
            // Empty `bgra` signals "identical to raw" so UI reuses the raw texture with zero clone/memcmp.
            PreviewFrame {
                width: raw.width,
                height: raw.height,
                bgra: Vec::new(),
                timestamp_seconds: raw.timestamp_seconds,
                source_width: raw.source_width,
                source_height: raw.source_height,
            }
        };
        Ok(Some(PreviewPair {
            raw,
            filtered,
            source_bytes: None,
            encoded_bytes: None,
        }))
    }
}

/// Zero-filter direct `libswscale` BGRA converter for silky 60fps raw source playback.
struct FastRawScaler {
    src_w: u32,
    src_h: u32,
    src_fmt: av::format::Pixel,
    dst_w: u32,
    dst_h: u32,
    scaler: av::software::scaling::Context,
    out_frame: frame::Video,
}

impl FastRawScaler {
    fn build(frame: &frame::Video, sar: Rational, max_dimension: u32) -> Result<Self, av::Error> {
        let src_w = frame.width().max(2);
        let src_h = frame.height().max(2);
        let sar_ratio = if sar.0 > 0 && sar.1 > 0 {
            f64::from(sar.0) / f64::from(sar.1)
        } else {
            1.0
        };
        let disp_w = ((f64::from(src_w) * sar_ratio).round() as u32).max(2);
        let disp_h = src_h;
        let cap = max_dimension.max(64);
        let (dst_w, dst_h) = if disp_w.max(disp_h) > cap {
            let scale = f64::from(cap) / f64::from(disp_w.max(disp_h));
            let w = (((f64::from(disp_w) * scale) / 2.0).round() as u32 * 2).max(2);
            let h = (((f64::from(disp_h) * scale) / 2.0).round() as u32 * 2).max(2);
            (w, h)
        } else {
            ((disp_w / 2 * 2).max(2), (disp_h / 2 * 2).max(2))
        };
        let scaler = av::software::scaling::Context::get(
            frame.format(),
            src_w,
            src_h,
            av::format::Pixel::BGRA,
            dst_w,
            dst_h,
            av::software::scaling::Flags::BILINEAR,
        )?;
        Ok(Self {
            src_w,
            src_h,
            src_fmt: frame.format(),
            dst_w,
            dst_h,
            scaler,
            out_frame: frame::Video::empty(),
        })
    }

    fn process(&mut self, frame: &frame::Video, pts_secs: f64) -> Result<PreviewPair, av::Error> {
        self.scaler.run(frame, &mut self.out_frame)?;
        let raw = PreviewFrame {
            width: self.dst_w,
            height: self.dst_h,
            bgra: pack_bgra(&self.out_frame),
            timestamp_seconds: pts_secs,
            source_width: self.src_w,
            source_height: self.src_h,
        };
        let filtered = PreviewFrame {
            width: self.dst_w,
            height: self.dst_h,
            bgra: Vec::new(),
            timestamp_seconds: pts_secs,
            source_width: self.src_w,
            source_height: self.src_h,
        };
        Ok(PreviewPair {
            raw,
            filtered,
            source_bytes: None,
            encoded_bytes: None,
        })
    }
}

fn sleep_cancellable(duration: Duration, cancel: &CancellationToken) -> bool {
    let deadline = Instant::now() + duration;
    while !cancel.is_cancelled() {
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        let step = (deadline - now).min(Duration::from_millis(6));
        std::thread::sleep(step);
    }
    false
}

/// Continuously decode & filter video frames in-process without reopening the file or
/// rebuilding filter graphs per frame. Loops smoothly inside `[start_seconds, end_seconds]`.
#[allow(clippy::too_many_arguments)]
pub(super) fn stream_preview(
    input: &Path,
    start_seconds: f64,
    end_seconds: Option<f64>,
    opts: &TranscodeOptions,
    max_dimension: u32,
    stream_opts: &StreamPreviewOptions,
    cancel: &CancellationToken,
    on_frame: &mut dyn FnMut(PreviewPair) -> bool,
) -> Result<(), av::Error> {
    let token = cancel.clone();
    let mut source = format::input_with_interrupt(input, move || token.is_cancelled())?;
    let duration_seconds = if source.duration() > 0 && source.duration() != av::ffi::AV_NOPTS_VALUE
    {
        source.duration() as f64 / av::ffi::AV_TIME_BASE as f64
    } else {
        0.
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
    let video_index = video_stream.index();
    let time_base = video_stream.time_base();
    let origin = container_origin(&source);
    let mut ctx = codec::Context::from_parameters(video_stream.parameters())?.decoder();
    ctx.set_packet_time_base(time_base);
    // Multi-threaded frame decoding prevents 1080p60 / 4K H.264/HEVC/AV1 software decode
    // from falling behind the live audio clock on multi-core CPUs.
    ctx.set_threading(av::threading::Config::kind(av::threading::Type::Frame));
    let mut decoder = ctx.video()?;
    let sar = decoder.aspect_ratio();
    let sar = if sar.0 > 0 && sar.1 > 0 {
        sar
    } else {
        Rational(1, 1)
    };

    let loop_start = start_seconds.clamp(0., (duration_seconds - 0.1).max(0.));
    let loop_end = end_seconds
        .unwrap_or(duration_seconds)
        .clamp(loop_start + 0.1, duration_seconds.max(loop_start + 0.1));
    let effective_speed = if !stream_opts.raw_only && !opts.stream_copy && opts.speed.is_finite() {
        opts.speed.clamp(0.25, 4.0)
    } else {
        1.0
    };
    // Raw-only direct playback supports up to ~60fps; dual-filter comparison caps around ~35fps.
    let min_pts_step = if stream_opts.raw_only {
        0.015_f64
    } else {
        0.028_f64
    };
    let sync_bridge = stream_opts.sync_bridge.clone();
    struct VideoEndedGuard(Option<std::sync::Arc<crate::PreviewSyncBridge>>);
    impl Drop for VideoEndedGuard {
        fn drop(&mut self) {
            if let Some(ref b) = self.0 {
                b.video_ended.store(true, Ordering::Release);
            }
        }
    }
    let _video_ended_guard = VideoEndedGuard(sync_bridge.clone());

    let sample_audio = |epoch: u64| -> Option<(u64, f64)> {
        if let Some(ref bridge) = sync_bridge {
            if bridge.audio_ended.load(Ordering::Acquire) {
                return None;
            }
            if let Some(sample) = bridge.sample_audio_clock() {
                return Some((sample.loop_epoch, sample.audible_seconds));
            }
            return None;
        }
        stream_opts
            .audio_clock
            .as_ref()
            .and_then(|c| c.lock().ok().and_then(|g| *g))
            .map(|ts| (epoch, ts))
    };

    let mut loop_iter = 0usize;
    while !cancel.is_cancelled() {
        if loop_iter > 0 || loop_start > 0.05 {
            let seek_ts = ((origin + loop_start) * av::ffi::AV_TIME_BASE as f64) as i64;
            let _ = source.seek(seek_ts, ..seek_ts);
            decoder.flush();
        }
        loop_iter += 1;
        let epoch = loop_iter as u64;
        let mut graphs: Option<PersistentGraphs> = None;
        let mut raw_scaler: Option<FastRawScaler> = None;

        #[derive(Clone, Copy, PartialEq, Eq)]
        enum FrameAction {
            Continue,
            LoopEnd,
            Stop,
        }

        let mut base_pts: Option<f64> = None;
        let mut base_wall = Instant::now();
        let mut last_present_wall = Instant::now();
        let mut last_emitted_pts: Option<f64> = None;
        let mut emitted_any = false;

        let mut handle_frame = |frame: &frame::Video| -> Result<FrameAction, av::Error> {
            if cancel.is_cancelled() {
                return Ok(FrameAction::Stop);
            }
            let pts_secs = frame
                .timestamp()
                .map(|ts| ts as f64 * f64::from(time_base) - origin)
                .unwrap_or_else(|| {
                    last_emitted_pts.map_or(loop_start, |p| p + min_pts_step.max(0.016))
                })
                .max(0.);
            if pts_secs < loop_start - 0.03 {
                return Ok(FrameAction::Continue);
            }
            if pts_secs >= loop_end {
                return Ok(FrameAction::LoopEnd);
            }
            if let Some(prev_pts) = last_emitted_pts
                && pts_secs >= prev_pts
                && pts_secs - prev_pts < min_pts_step
            {
                return Ok(FrameAction::Continue);
            }
            let start_pts = *base_pts.get_or_insert_with(|| {
                base_wall = Instant::now();
                pts_secs
            });
            let media_elapsed = (pts_secs - start_pts).max(0.) / effective_speed;
            let wall_elapsed = base_wall.elapsed().as_secs_f64();

            // Drop late frames *before* scaling/filtering so heavy 4K or filtered streams
            // catch back up to the true audible WASAPI master clock immediately.
            if emitted_any {
                if let Some((a_epoch, a_ts)) = sample_audio(epoch) {
                    if a_epoch > epoch {
                        return Ok(FrameAction::LoopEnd);
                    }
                    if a_epoch == epoch
                        && a_ts - pts_secs > 0.045
                        && last_present_wall.elapsed() < Duration::from_millis(400)
                    {
                        return Ok(FrameAction::Continue);
                    }
                } else if wall_elapsed > media_elapsed + 0.08
                    && last_present_wall.elapsed() < Duration::from_millis(400)
                {
                    return Ok(FrameAction::Continue);
                }
            }

            let pair_opt = if stream_opts.raw_only {
                let needs_rebuild = raw_scaler.as_ref().is_none_or(|s| {
                    s.src_w != frame.width()
                        || s.src_h != frame.height()
                        || s.src_fmt != frame.format()
                });
                if needs_rebuild {
                    raw_scaler = Some(FastRawScaler::build(frame, sar, max_dimension)?);
                }
                Some(raw_scaler.as_mut().unwrap().process(frame, pts_secs)?)
            } else {
                let needs_rebuild = graphs.as_ref().is_none_or(|g| {
                    g.src_w != frame.width()
                        || g.src_h != frame.height()
                        || g.src_fmt != frame.format()
                });
                if needs_rebuild {
                    graphs = Some(PersistentGraphs::build(
                        input,
                        frame,
                        time_base,
                        sar,
                        opts,
                        max_dimension,
                    )?);
                }
                graphs.as_mut().unwrap().process(frame, pts_secs)?
            };

            if let Some(pair) = pair_opt {
                if !emitted_any {
                    // Present the first frame of this epoch right away for instant visual feedback,
                    // then synchronize launch with the WASAPI audio thread so frame #2+ and audio
                    // advance in lockstep from the exact same millisecond.
                    last_emitted_pts = Some(pts_secs);
                    emitted_any = true;
                    last_present_wall = Instant::now();
                    if !on_frame(pair) {
                        return Ok(FrameAction::Stop);
                    }
                    if let Some(ref bridge) = sync_bridge {
                        bridge.video_ready_epoch.store(epoch, Ordering::Release);
                        let barrier_start = Instant::now();
                        while !cancel.is_cancelled()
                            && !bridge.audio_ended.load(Ordering::Acquire)
                            && bridge.audio_ready_epoch.load(Ordering::Acquire) < epoch
                            && barrier_start.elapsed() < Duration::from_millis(1800)
                        {
                            if !sleep_cancellable(Duration::from_millis(4), cancel) {
                                return Ok(FrameAction::Stop);
                            }
                        }
                    }
                    base_pts = Some(pts_secs);
                    base_wall = Instant::now();
                    return Ok(FrameAction::Continue);
                }

                // Pace presentation strictly against the live audible WASAPI master clock.
                // Re-sample in short increments so pauses, seeks, speed changes, or loop wraps
                // are reflected within a few milliseconds without any 0.6s drift-abandonment cliff.
                let mut synced_via_audio = false;
                let pace_started = Instant::now();
                loop {
                    if cancel.is_cancelled() {
                        return Ok(FrameAction::Stop);
                    }
                    match sample_audio(epoch) {
                        Some((a_epoch, a_ts)) => {
                            if a_epoch > epoch {
                                return Ok(FrameAction::LoopEnd);
                            }
                            if a_epoch < epoch {
                                // Audio is still draining the tail of the previous loop iteration.
                                if pace_started.elapsed() > Duration::from_millis(1200) {
                                    break;
                                }
                                if !sleep_cancellable(Duration::from_millis(5), cancel) {
                                    return Ok(FrameAction::Stop);
                                }
                                continue;
                            }
                            synced_via_audio = true;
                            let lead = (pts_secs - a_ts) / effective_speed;
                            if lead <= 0.004 || pace_started.elapsed() > Duration::from_secs(3) {
                                break;
                            }
                            let step = Duration::from_secs_f64((lead - 0.002).clamp(0.002, 0.012));
                            if !sleep_cancellable(step, cancel) {
                                return Ok(FrameAction::Stop);
                            }
                        }
                        None => break,
                    }
                }
                if synced_via_audio {
                    // Keep wall anchor gently aligned in case audio ends before video.
                    base_pts = Some(pts_secs);
                    base_wall = Instant::now();
                } else {
                    let target_wall = Duration::from_secs_f64(media_elapsed);
                    let elapsed = base_wall.elapsed();
                    if target_wall > elapsed && !sleep_cancellable(target_wall - elapsed, cancel) {
                        return Ok(FrameAction::Stop);
                    }
                }
                last_emitted_pts = Some(pts_secs);
                last_present_wall = Instant::now();
                if !on_frame(pair) {
                    return Ok(FrameAction::Stop);
                }
            }
            Ok(FrameAction::Continue)
        };

        let mut hit_end = false;
        for (stream, packet) in source.packets() {
            if cancel.is_cancelled() {
                return Ok(());
            }
            if stream.index() != video_index {
                continue;
            }
            if decoder.send_packet(&packet).is_err() {
                continue;
            }
            let mut frame = frame::Video::empty();
            while ready(decoder.receive_frame(&mut frame))? {
                match handle_frame(&frame)? {
                    FrameAction::Continue => {}
                    FrameAction::LoopEnd => {
                        hit_end = true;
                        break;
                    }
                    FrameAction::Stop => return Ok(()),
                }
            }
            if hit_end {
                break;
            }
        }
        if !hit_end && !cancel.is_cancelled() {
            let _ = decoder.send_eof();
            let mut frame = frame::Video::empty();
            while ready(decoder.receive_frame(&mut frame))? {
                match handle_frame(&frame)? {
                    FrameAction::Continue => {}
                    FrameAction::LoopEnd => break,
                    FrameAction::Stop => return Ok(()),
                }
            }
        }
        if !emitted_any {
            // Avoid tight spin on single-frame or unplayable media
            break;
        }
    }
    Ok(())
}

pub(super) fn detect_crop(
    input: &Path,
    sample_seconds: f64,
    cancel: &CancellationToken,
) -> Result<CropMargins, av::Error> {
    let started = Instant::now();
    let token = cancel.clone();
    let mut source = format::input_with_interrupt(input, move || {
        token.is_cancelled() || started.elapsed() >= Duration::from_secs(15)
    })?;
    let duration_seconds = if source.duration() > 0 && source.duration() != av::ffi::AV_NOPTS_VALUE
    {
        source.duration() as f64 / av::ffi::AV_TIME_BASE as f64
    } else {
        0.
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
    let video_index = video_stream.index();
    let time_base = video_stream.time_base();
    let origin = if video_stream.start_time() != av::ffi::AV_NOPTS_VALUE {
        video_stream.start_time() as f64 * f64::from(time_base)
    } else {
        0.
    };
    let mut ctx = codec::Context::from_parameters(video_stream.parameters())?.decoder();
    ctx.set_packet_time_base(time_base);
    let mut decoder = ctx.video()?;
    let src_w = decoder.width();
    let src_h = decoder.height();
    if src_w < 16 || src_h < 16 {
        return Ok(CropMargins::default());
    }
    let sar = decoder.aspect_ratio();
    let sar = if sar.0 > 0 && sar.1 > 0 {
        sar
    } else {
        Rational(1, 1)
    };
    let seek_secs = if sample_seconds > 0.05 {
        sample_seconds
    } else if duration_seconds > 2.0 {
        duration_seconds * 0.25
    } else {
        0.
    };
    if seek_secs > 0.05 && duration_seconds > 0.5 {
        let seek_ts = ((origin + seek_secs) * av::ffi::AV_TIME_BASE as f64) as i64;
        let _ = source.seek(seek_ts, ..seek_ts);
        decoder.flush();
    }

    let mut graph: Option<av::filter::Graph> = None;
    let mut min_x1 = src_w;
    let mut max_x2 = 0u32;
    let mut min_y1 = src_h;
    let mut max_y2 = 0u32;
    let mut observed = false;
    let mut sampled = 0usize;
    let max_samples = 12usize;

    let mut inspect_frame = |frame: &frame::Video| -> Result<(), av::Error> {
        if graph.is_none() {
            let src_fmt = frame
                .format()
                .descriptor()
                .ok_or(av::Error::InvalidData)?
                .name();
            let args = format!(
                "video_size={}x{}:pix_fmt={src_fmt}:time_base={time_base}:pixel_aspect={sar}",
                frame.width(),
                frame.height()
            );
            graph = Some(filters(
                "buffer",
                &args,
                "buffersink",
                "cropdetect=limit=24:round=2:reset=0",
            )?);
        }
        if let Some(g) = graph.as_mut() {
            g.get("in").ok_or(av::Error::Bug)?.source().add(frame)?;
            let mut out = frame::Video::empty();
            while ready(g.get("out").ok_or(av::Error::Bug)?.sink().frame(&mut out))? {
                let meta = out.metadata();
                let x1 = meta
                    .get("lavfi.cropdetect.x1")
                    .and_then(|v| v.parse::<i32>().ok());
                let x2 = meta
                    .get("lavfi.cropdetect.x2")
                    .and_then(|v| v.parse::<i32>().ok());
                let y1 = meta
                    .get("lavfi.cropdetect.y1")
                    .and_then(|v| v.parse::<i32>().ok());
                let y2 = meta
                    .get("lavfi.cropdetect.y2")
                    .and_then(|v| v.parse::<i32>().ok());
                if let (Some(x1), Some(x2), Some(y1), Some(y2)) = (x1, x2, y1, y2)
                    && x1 >= 0
                    && y1 >= 0
                    && x2 > x1
                    && y2 > y1
                {
                    min_x1 = min_x1.min(x1 as u32);
                    max_x2 = max_x2.max(x2 as u32);
                    min_y1 = min_y1.min(y1 as u32);
                    max_y2 = max_y2.max(y2 as u32);
                    observed = true;
                }
            }
        }
        Ok(())
    };

    for (stream, packet) in source.packets() {
        if cancel.is_cancelled() {
            return Err(av::Error::Exit);
        }
        if stream.index() != video_index {
            continue;
        }
        if decoder.send_packet(&packet).is_err() {
            continue;
        }
        let mut frame = frame::Video::empty();
        while ready(decoder.receive_frame(&mut frame))? {
            inspect_frame(&frame)?;
            sampled += 1;
            if sampled >= max_samples {
                break;
            }
        }
        if sampled >= max_samples {
            break;
        }
    }
    if sampled == 0 {
        let _ = decoder.send_eof();
        let mut frame = frame::Video::empty();
        while ready(decoder.receive_frame(&mut frame))? {
            inspect_frame(&frame)?;
            sampled += 1;
            if sampled >= max_samples {
                break;
            }
        }
    }

    if !observed || max_x2 <= min_x1 || max_y2 <= min_y1 {
        return Ok(CropMargins::default());
    }
    let left = min_x1 & !1;
    let right = src_w.saturating_sub(max_x2 + 1) & !1;
    let top = min_y1 & !1;
    let bottom = src_h.saturating_sub(max_y2 + 1) & !1;
    if left + right + 16 >= src_w || top + bottom + 16 >= src_h {
        return Ok(CropMargins::default());
    }
    Ok(CropMargins {
        top,
        bottom,
        left,
        right,
    })
}

const PREVIEW_AUDIO_RATE: u32 = 48_000;
const PREVIEW_AUDIO_CHANNELS: u16 = 2;

fn has_audio_edits(opts: &TranscodeOptions) -> bool {
    if opts.stream_copy || opts.audio_mode != AudioMode::Transcode {
        return false;
    }
    (opts.audio_gain_db.is_finite() && opts.audio_gain_db.abs() > 0.05)
        || opts.audio_normalize
        || opts.audio_compress
        || opts.audio_remove_vocals
        || opts.audio_delay_ms != 0
        || opts.audio_mixdown != AudioMixdown::Original
        || opts.audio_sample_rate.is_some()
        || (opts.speed.is_finite() && (opts.speed - 1.0).abs() > 0.005)
        || opts.audio_fade_in_seconds > 0.01
        || opts.audio_fade_out_seconds > 0.01
        || opts.audio_trim_silence
}

fn build_audio_filter_chain(
    opts: &TranscodeOptions,
    include_edits: bool,
    expected_duration: f64,
) -> String {
    let mut parts = Vec::new();
    if include_edits {
        push_audio_effects(&mut parts, opts, expected_duration);
        // Apply target mixdown / sample-rate first so the listener hears true mono/downsampled character.
        let target_layout = match opts.audio_mixdown {
            AudioMixdown::Mono => Some("mono"),
            AudioMixdown::Stereo => Some("stereo"),
            AudioMixdown::Surround51 => Some("5.1"),
            AudioMixdown::Original => None,
        };
        if opts.audio_sample_rate.is_some() || target_layout.is_some() {
            let mut fmt_spec = Vec::new();
            if let Some(sr) = opts.audio_sample_rate {
                fmt_spec.push(format!("sample_rates={sr}"));
            }
            if let Some(layout) = target_layout {
                fmt_spec.push(format!("channel_layouts={layout}"));
            }
            parts.push(format!("aformat={}", fmt_spec.join(":")));
        }
    }
    parts.push(format!(
        "aformat=sample_fmts=flt:sample_rates={PREVIEW_AUDIO_RATE}:channel_layouts=stereo"
    ));
    parts.join(",")
}

fn extract_interleaved_f32(frame: &frame::Audio) -> Vec<f32> {
    let channels = usize::from(frame.channels().max(1));
    let sample_count = frame.samples().saturating_mul(channels);
    let byte_len = sample_count.saturating_mul(4);
    let raw = frame.data(0);
    let usable = byte_len.min(raw.len()) & !3;
    let mut out = Vec::with_capacity(usable / 4);
    for &chunk in raw[..usable].as_chunks::<4>().0 {
        out.push(f32::from_le_bytes(chunk));
    }
    out
}

fn drain_audio_graph(graph: &mut av::filter::Graph) -> Result<Vec<f32>, av::Error> {
    let mut out = Vec::new();
    let mut sink_ctx = graph.get("out").ok_or(av::Error::Bug)?;
    let mut candidate = frame::Audio::empty();
    while ready(sink_ctx.sink().frame(&mut candidate))? {
        out.extend(extract_interleaved_f32(&candidate));
        candidate = frame::Audio::empty();
    }
    Ok(out)
}

fn build_audio_preview_graphs(
    decoder: &av::decoder::Audio,
    time_base: Rational,
    opts: &TranscodeOptions,
    expected_duration: f64,
) -> Result<(av::filter::Graph, Option<av::filter::Graph>), av::Error> {
    let layout = if decoder.channel_layout().is_empty() {
        av::ChannelLayout::default(decoder.channels() as i32)
    } else {
        decoder.channel_layout()
    };
    let args = format!(
        "time_base={time_base}:sample_rate={}:sample_fmt={}:channel_layout=0x{:x}",
        decoder.rate(),
        decoder.format().name(),
        layout.bits()
    );
    let raw_chain = build_audio_filter_chain(opts, false, expected_duration);
    let raw_graph = filters("abuffer", &args, "abuffersink", &raw_chain)?;
    let flt_graph = if has_audio_edits(opts) {
        let flt_chain = build_audio_filter_chain(opts, true, expected_duration);
        Some(filters("abuffer", &args, "abuffersink", &flt_chain)?)
    } else {
        None
    };
    Ok((raw_graph, flt_graph))
}

/// Continuously decode and filter audio chunks into 48kHz stereo `f32` PCM for live WASAPI playback.
/// Loops smoothly inside `[start_seconds, end_seconds]` and delivers both raw and processed PCM
/// when audio edits are active for instant A/B listening comparison.
pub(super) fn stream_audio_preview(
    input: &Path,
    start_seconds: f64,
    end_seconds: Option<f64>,
    opts: &TranscodeOptions,
    cancel: &CancellationToken,
    on_chunk: &mut dyn FnMut(AudioPreviewChunk) -> bool,
) -> Result<(), av::Error> {
    if opts.audio_mode == AudioMode::Remove {
        return Ok(());
    }
    let token = cancel.clone();
    let mut source = format::input_with_interrupt(input, move || token.is_cancelled())?;
    let duration_seconds = if source.duration() > 0 && source.duration() != av::ffi::AV_NOPTS_VALUE
    {
        source.duration() as f64 / av::ffi::AV_TIME_BASE as f64
    } else {
        0.
    };
    let audio_stream = source
        .streams()
        .find(|s| s.parameters().medium() == media::Type::Audio)
        .ok_or(av::Error::StreamNotFound)?;
    let audio_index = audio_stream.index();
    let time_base = audio_stream.time_base();
    let origin = container_origin(&source);
    let mut ctx = codec::Context::from_parameters(audio_stream.parameters())?.decoder();
    ctx.set_packet_time_base(time_base);
    let mut decoder = ctx.audio()?;

    let loop_start = start_seconds.clamp(0., (duration_seconds - 0.1).max(0.));
    let loop_end = end_seconds
        .unwrap_or(duration_seconds)
        .clamp(loop_start + 0.1, duration_seconds.max(loop_start + 0.1));

    let dec_rate = decoder.rate().max(1) as f64;
    let mut loop_iter = 0usize;
    while !cancel.is_cancelled() {
        if loop_iter > 0 || loop_start > 0.05 {
            let seek_ts = ((origin + loop_start) * av::ffi::AV_TIME_BASE as f64) as i64;
            let _ = source.seek(seek_ts, ..seek_ts);
            decoder.flush();
        }
        loop_iter += 1;
        let (mut raw_graph, mut flt_graph) =
            build_audio_preview_graphs(&decoder, time_base, opts, duration_seconds)?;
        let mut emitted_any = false;
        let mut hit_end = false;
        let mut cursor_ts = loop_start;

        let mut push_frame = |frame: &frame::Audio| -> Result<i8, av::Error> {
            if cancel.is_cancelled() {
                return Ok(-1);
            }
            let pts_secs = frame
                .timestamp()
                .map(|ts| ts as f64 * f64::from(time_base) - origin)
                .unwrap_or(cursor_ts)
                .max(0.);
            let frame_dur = frame.samples() as f64 / dec_rate;
            cursor_ts = pts_secs + frame_dur;
            if pts_secs + frame_dur < loop_start {
                return Ok(0);
            }
            if pts_secs >= loop_end {
                return Ok(1);
            }
            raw_graph
                .get("in")
                .ok_or(av::Error::Bug)?
                .source()
                .add(frame)?;
            let raw_f32 = drain_audio_graph(&mut raw_graph)?;
            let filtered_f32 = if let Some(g) = flt_graph.as_mut() {
                g.get("in").ok_or(av::Error::Bug)?.source().add(frame)?;
                drain_audio_graph(g)?
            } else {
                Vec::new()
            };
            if !raw_f32.is_empty() {
                emitted_any = true;
                let chunk = AudioPreviewChunk {
                    loop_epoch: loop_iter as u64,
                    timestamp_seconds: pts_secs,
                    sample_rate: PREVIEW_AUDIO_RATE,
                    channels: PREVIEW_AUDIO_CHANNELS,
                    raw_f32,
                    filtered_f32,
                };
                if !on_chunk(chunk) {
                    return Ok(-1);
                }
            }
            Ok(0)
        };

        for (stream, packet) in source.packets() {
            if cancel.is_cancelled() {
                return Ok(());
            }
            if stream.index() != audio_index {
                continue;
            }
            if decoder.send_packet(&packet).is_err() {
                continue;
            }
            let mut frame = frame::Audio::empty();
            while ready(decoder.receive_frame(&mut frame))? {
                match push_frame(&frame)? {
                    0 => {}
                    1 => {
                        hit_end = true;
                        break;
                    }
                    _ => return Ok(()),
                }
            }
            if hit_end {
                break;
            }
        }
        if !hit_end && !cancel.is_cancelled() {
            let _ = decoder.send_eof();
            let mut frame = frame::Audio::empty();
            while ready(decoder.receive_frame(&mut frame))? {
                match push_frame(&frame)? {
                    0 => {}
                    1 => break,
                    _ => return Ok(()),
                }
            }
        }
        if !emitted_any {
            break;
        }
    }
    Ok(())
}

fn linear_to_dbfs(amp: f32) -> f32 {
    if amp <= 1e-6 {
        -96.0
    } else {
        (20.0 * amp.log10()).clamp(-96.0, 24.0)
    }
}

/// Analyze an audio file/stream to generate a dual-layer (raw vs processed) waveform & loudness summary.
pub(super) fn analyze_audio_preview(
    input: &Path,
    opts: &TranscodeOptions,
    bins: usize,
    cancel: &CancellationToken,
) -> Result<AudioWaveformSummary, av::Error> {
    let bins = bins.clamp(32, 240);
    let token = cancel.clone();
    let mut source = format::input_with_interrupt(input, move || token.is_cancelled())?;
    let duration_seconds = if source.duration() > 0 && source.duration() != av::ffi::AV_NOPTS_VALUE
    {
        source.duration() as f64 / av::ffi::AV_TIME_BASE as f64
    } else {
        0.
    };
    let audio_stream = source
        .streams()
        .find(|s| s.parameters().medium() == media::Type::Audio)
        .ok_or(av::Error::StreamNotFound)?;
    let audio_index = audio_stream.index();
    let time_base = audio_stream.time_base();
    let origin = container_origin(&source);
    let mut ctx = codec::Context::from_parameters(audio_stream.parameters())?.decoder();
    ctx.set_packet_time_base(time_base);
    let mut decoder = ctx.audio()?;
    let src_rate = decoder.rate();
    let src_channels = decoder.channels();

    let edits = has_audio_edits(opts);
    let (mut raw_graph, mut flt_graph) =
        build_audio_preview_graphs(&decoder, time_base, opts, duration_seconds)?;

    let mut raw_peaks = vec![0.0_f32; bins];
    let mut flt_peaks = vec![0.0_f32; bins];
    let mut raw_max = 0.0_f32;
    let mut flt_max = 0.0_f32;
    let mut raw_sq_sum = 0.0_f64;
    let mut raw_count = 0_u64;
    let mut flt_sq_sum = 0.0_f64;
    let mut flt_count = 0_u64;
    let mut observed_dur = duration_seconds.max(0.1);
    let mut cursor_ts = 0.0_f64;

    // Cap decoded analysis at ~180s of audio to keep UI responsiveness instantaneous on multi-hour podcasts.
    let max_analysis_samples = (PREVIEW_AUDIO_RATE as u64) * 2 * 180;
    let accum_samples = |pts: f64,
                         dur_est: f64,
                         samples: &[f32],
                         peaks: &mut [f32],
                         max_v: &mut f32,
                         sq: &mut f64,
                         cnt: &mut u64| {
        if samples.is_empty() {
            return;
        }
        let bin = ((pts / dur_est.max(0.1)).clamp(0., 0.9999) * bins as f64) as usize;
        let mut local_peak = 0.0_f32;
        for &s in samples {
            let a = s.abs();
            if a > local_peak {
                local_peak = a;
            }
            *sq += (s as f64) * (s as f64);
        }
        *cnt += samples.len() as u64;
        if local_peak > *max_v {
            *max_v = local_peak;
        }
        if local_peak > peaks[bin] {
            peaks[bin] = local_peak;
        }
    };

    let mut reached_cap = false;
    {
        let mut process = |frame: &frame::Audio| -> Result<bool, av::Error> {
            if cancel.is_cancelled() {
                return Err(av::Error::Exit);
            }
            let pts = frame
                .timestamp()
                .map(|ts| ts as f64 * f64::from(time_base) - origin)
                .unwrap_or(cursor_ts)
                .max(0.);
            let dur = frame.samples() as f64 / src_rate.max(1) as f64;
            cursor_ts = pts + dur;
            if cursor_ts > observed_dur {
                observed_dur = cursor_ts;
            }
            raw_graph
                .get("in")
                .ok_or(av::Error::Bug)?
                .source()
                .add(frame)?;
            let raw_s = drain_audio_graph(&mut raw_graph)?;
            accum_samples(
                pts,
                observed_dur,
                &raw_s,
                &mut raw_peaks,
                &mut raw_max,
                &mut raw_sq_sum,
                &mut raw_count,
            );
            if let Some(g) = flt_graph.as_mut() {
                g.get("in").ok_or(av::Error::Bug)?.source().add(frame)?;
                let flt_s = drain_audio_graph(g)?;
                accum_samples(
                    pts,
                    observed_dur,
                    &flt_s,
                    &mut flt_peaks,
                    &mut flt_max,
                    &mut flt_sq_sum,
                    &mut flt_count,
                );
            }
            Ok(raw_count < max_analysis_samples)
        };

        for (stream, packet) in source.packets() {
            if cancel.is_cancelled() {
                return Err(av::Error::Exit);
            }
            if stream.index() != audio_index {
                continue;
            }
            if decoder.send_packet(&packet).is_err() {
                continue;
            }
            let mut frame = frame::Audio::empty();
            while ready(decoder.receive_frame(&mut frame))? {
                if !process(&frame)? {
                    reached_cap = true;
                    break;
                }
            }
            if reached_cap {
                break;
            }
        }
        if !reached_cap {
            let _ = decoder.send_eof();
            let mut frame = frame::Audio::empty();
            while ready(decoder.receive_frame(&mut frame))? {
                if !process(&frame)? {
                    break;
                }
            }
        }
    }

    if !edits {
        flt_peaks.clone_from(&raw_peaks);
        flt_max = raw_max;
        flt_sq_sum = raw_sq_sum;
        flt_count = raw_count;
    }

    let raw_rms = if raw_count > 0 {
        (raw_sq_sum / raw_count as f64).sqrt() as f32
    } else {
        0.0
    };
    let flt_rms = if flt_count > 0 {
        (flt_sq_sum / flt_count as f64).sqrt() as f32
    } else {
        0.0
    };

    Ok(AudioWaveformSummary {
        duration_seconds: observed_dur,
        source_sample_rate: src_rate,
        source_channels: src_channels,
        raw_peaks,
        filtered_peaks: flt_peaks,
        raw_peak_db: linear_to_dbfs(raw_max),
        raw_rms_db: linear_to_dbfs(raw_rms),
        filtered_peak_db: linear_to_dbfs(flt_max),
        filtered_rms_db: linear_to_dbfs(flt_rms),
        clipped: flt_max > 0.995,
        has_audio_edits: edits,
    })
}

/// Detect silent intervals using pure-Rust sliding-window RMS analysis on decoded mono PCM.
/// Also computes the complementary non-silent `speech_segments` ready for jump-cut editing.
pub(super) fn detect_silence(
    input: &Path,
    threshold_db: f32,
    min_silence_seconds: f64,
    cancel: &CancellationToken,
) -> Result<SilenceReport, av::Error> {
    let thresh_db = threshold_db.clamp(-80.0, -5.0);
    let thresh_amp = 10.0_f32.powf(thresh_db / 20.0);
    let min_dur = min_silence_seconds.clamp(0.1, 60.0);

    let started = Instant::now();
    let token = cancel.clone();
    let mut source = format::input_with_interrupt(input, move || {
        token.is_cancelled() || started.elapsed() >= Duration::from_secs(60)
    })?;
    let origin = source
        .streams()
        .filter_map(|s| {
            (s.start_time() != av::ffi::AV_NOPTS_VALUE)
                .then(|| s.start_time() as f64 * f64::from(s.time_base()))
        })
        .reduce(f64::min)
        .unwrap_or(0.);
    let audio_stream = source
        .streams()
        .find(|s| s.parameters().medium() == media::Type::Audio)
        .ok_or(av::Error::StreamNotFound)?;
    let audio_index = audio_stream.index();
    let time_base = audio_stream.time_base();
    let mut ctx = codec::Context::from_parameters(audio_stream.parameters())?.decoder();
    ctx.set_packet_time_base(time_base);
    let mut decoder = ctx.audio()?;
    let src_rate = decoder.rate();
    let mut layout = decoder.channel_layout();
    if layout.bits() == 0 {
        layout = av::ChannelLayout::default(decoder.channels().into());
    }
    let abuf_args = format!(
        "time_base={time_base}:sample_rate={src_rate}:sample_fmt={}:channel_layout=0x{:x}",
        decoder.format().name(),
        layout.bits()
    );
    // Downsample to 8 kHz mono f32 for fast, accurate energy-envelope detection.
    let detect_rate: u32 = 8_000;
    let mut graph = filters(
        "abuffer",
        &abuf_args,
        "abuffersink",
        "aformat=sample_fmts=flt:sample_rates=8000:channel_layouts=mono",
    )?;

    // 20 ms analysis windows -> 160 samples at 8 kHz.
    let win_samples: usize = 160;
    let win_sec = win_samples as f64 / detect_rate as f64;
    let mut pending: Vec<f32> = Vec::with_capacity(win_samples * 2);
    let mut total_samples: u64 = 0;
    let mut silences: Vec<SilenceInterval> = Vec::new();
    let mut current_silence_start: Option<f64> = None;
    let mut window_idx: u64 = 0;

    let mut feed_samples = |samples: &[f32]| {
        total_samples += samples.len() as u64;
        pending.extend_from_slice(samples);
        let mut pos = 0;
        while pos + win_samples <= pending.len() {
            let slice = &pending[pos..pos + win_samples];
            let sq: f64 = slice.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
            let rms = (sq / win_samples as f64).sqrt() as f32;
            let t_start = window_idx as f64 * win_sec;
            if rms < thresh_amp {
                if current_silence_start.is_none() {
                    current_silence_start = Some(t_start);
                }
            } else if let Some(s_start) = current_silence_start.take() {
                let dur = t_start - s_start;
                if dur >= min_dur {
                    silences.push(SilenceInterval {
                        start_seconds: (s_start * 1000.0).round() / 1000.0,
                        end_seconds: (t_start * 1000.0).round() / 1000.0,
                        duration_seconds: (dur * 1000.0).round() / 1000.0,
                    });
                }
            }
            window_idx += 1;
            pos += win_samples;
        }
        if pos > 0 {
            pending.drain(..pos);
        }
    };

    for (stream, packet) in source.packets() {
        if cancel.is_cancelled() {
            return Err(av::Error::Exit);
        }
        if stream.index() != audio_index {
            continue;
        }
        if decoder.send_packet(&packet).is_err() {
            continue;
        }
        let mut frame = frame::Audio::empty();
        while ready(decoder.receive_frame(&mut frame))? {
            graph
                .get("in")
                .ok_or(av::Error::Bug)?
                .source()
                .add(&frame)?;
            let drained = drain_audio_graph(&mut graph)?;
            feed_samples(&drained);
        }
    }
    let _ = decoder.send_eof();
    let mut frame = frame::Audio::empty();
    while ready(decoder.receive_frame(&mut frame))? {
        graph
            .get("in")
            .ok_or(av::Error::Bug)?
            .source()
            .add(&frame)?;
        let drained = drain_audio_graph(&mut graph)?;
        feed_samples(&drained);
    }
    let _ = graph.get("in").ok_or(av::Error::Bug)?.source().flush();
    let drained = drain_audio_graph(&mut graph)?;
    feed_samples(&drained);

    let total_dur = total_samples as f64 / detect_rate as f64;
    let _ = origin;
    if let Some(s_start) = current_silence_start.take() {
        let dur = total_dur - s_start;
        if dur >= min_dur {
            silences.push(SilenceInterval {
                start_seconds: (s_start * 1000.0).round() / 1000.0,
                end_seconds: (total_dur * 1000.0).round() / 1000.0,
                duration_seconds: (dur * 1000.0).round() / 1000.0,
            });
        }
    }

    // Build complementary speech segments (padded by 50 ms around transitions for natural breathing).
    let mut speech_segments = Vec::new();
    let mut cursor = 0.0_f64;
    for s in &silences {
        let seg_end = (s.start_seconds + 0.05).min(total_dur);
        if seg_end > cursor + 0.05 {
            speech_segments.push((
                (cursor * 1000.0).round() / 1000.0,
                (seg_end * 1000.0).round() / 1000.0,
            ));
        }
        cursor = (s.end_seconds - 0.05).max(cursor);
    }
    if total_dur > cursor + 0.05 {
        speech_segments.push((
            (cursor * 1000.0).round() / 1000.0,
            (total_dur * 1000.0).round() / 1000.0,
        ));
    }

    Ok(SilenceReport {
        duration_seconds: (total_dur * 1000.0).round() / 1000.0,
        threshold_db: thresh_db,
        min_silence_seconds: min_dur,
        silences,
        speech_segments,
    })
}
