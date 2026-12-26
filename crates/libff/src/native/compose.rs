use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use ffmpeg_next::{self as av, Packet, Rational, codec, format, frame, media};

use super::{
    AudioCodecChoice, AudioMode, CancellationToken, ConcatOptions, ExtractFramesOptions,
    ExtractFramesResult, OutputFormat, Progress, ProgressPhase, TranscodeOptions, VideoEncoder,
    track::{decode_watermark_frame, filters, ready},
};
use crate::{Error, ExtractedFrame, Result, pipeline::TranscodeResult};

pub(super) fn ffmpeg_err(context: &str, err: av::Error) -> Error {
    Error::ffmpeg(format!("{context}: {err}"))
}

pub(super) fn ensure_distinct_from_inputs(output: &Path, inputs: &[&Path]) -> Result<()> {
    let out_norm = output.canonicalize().ok().or_else(|| {
        let parent = output.parent()?.canonicalize().ok()?;
        Some(parent.join(output.file_name()?))
    });
    for input in inputs {
        if *input == output {
            return Err(Error::invalid_input(
                "输出路径不能与输入文件相同 / Output path must not match an input file",
            )
            .with_path(output));
        }
        if let (Some(out_p), Ok(in_p)) = (&out_norm, input.canonicalize())
            && out_p
                .to_string_lossy()
                .eq_ignore_ascii_case(&in_p.to_string_lossy())
        {
            return Err(Error::invalid_input(
                "输出路径不能与输入文件相同 / Output path aliases an input file",
            )
            .with_path(output));
        }
    }
    Ok(())
}

fn sanitize_frame_prefix(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok("frame".to_owned());
    }
    if trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed
            .chars()
            .any(|c| c.is_control() || "<>\"|?*".contains(c))
    {
        return Err(Error::invalid_input(
            "抽帧前缀包含非法路径字符 / Frame prefix contains invalid path characters",
        ));
    }
    let clean = trimmed.trim_matches([' ', '.']);
    if clean.is_empty() || clean.chars().count() > 120 {
        return Err(Error::invalid_input(
            "抽帧前缀无效 / Invalid frame filename prefix",
        ));
    }
    Ok(clean.to_owned())
}

fn pick_video_encoder(opts: &TranscodeOptions) -> &'static str {
    match opts.output_format {
        OutputFormat::Webm => "libvpx-vp9",
        _ => match opts.video_codec {
            VideoEncoder::H264 => "libx264",
            VideoEncoder::H265 => "libx265",
            VideoEncoder::Vp9 => "libvpx-vp9",
            VideoEncoder::Av1 => "libaom-av1",
        },
    }
}

fn pick_audio_encoder(opts: &TranscodeOptions) -> &'static str {
    match opts.audio_codec {
        AudioCodecChoice::Auto => match opts.output_format {
            OutputFormat::Mp3 => "libmp3lame",
            OutputFormat::Ogg => "libvorbis",
            OutputFormat::Wav => "pcm_s16le",
            OutputFormat::Flac => "flac",
            OutputFormat::Webm => "libopus",
            _ => "aac",
        },
        AudioCodecChoice::Aac => "aac",
        AudioCodecChoice::Opus => "libopus",
        AudioCodecChoice::Mp3 => "libmp3lame",
        AudioCodecChoice::Ac3 => "ac3",
        AudioCodecChoice::Eac3 => "eac3",
        AudioCodecChoice::Flac => "flac",
        AudioCodecChoice::Vorbis => "libvorbis",
        AudioCodecChoice::Pcm => "pcm_s16le",
    }
}

pub(super) fn open_video_encoder(
    dest: &mut format::context::Output,
    opts: &TranscodeOptions,
    width: u32,
    height: u32,
    fps: i32,
    encoder_threads: usize,
) -> std::result::Result<(av::encoder::Video, usize, Rational), av::Error> {
    let name = pick_video_encoder(opts);
    let codec = av::encoder::find_by_name(name).ok_or(av::Error::EncoderNotFound)?;
    let mut enc = codec::Context::new_with_codec(codec).encoder().video()?;
    enc.set_threading(codec::threading::Config::count(encoder_threads));
    enc.set_format(format::Pixel::YUV420P);
    enc.set_width(width);
    enc.set_height(height);
    enc.set_aspect_ratio(Rational(1, 1));
    enc.set_frame_rate(Some(Rational(fps, 1)));
    let time_base = Rational(1, fps);
    enc.set_time_base(time_base);
    if dest.format().flags().contains(format::Flags::GLOBAL_HEADER) {
        enc.set_flags(codec::Flags::GLOBAL_HEADER);
    }
    let mut dict = av::Dictionary::new();
    if matches!(name, "libx264" | "libx265") {
        dict.set("preset", &opts.preset);
    } else if name == "libvpx-vp9" {
        dict.set("cpu-used", "2");
        dict.set("row-mt", "1");
    } else if name == "libaom-av1" {
        dict.set("cpu-used", "6");
        dict.set("row-mt", "1");
    }
    if let Some(rate) = opts.video_bitrate_kbps {
        enc.set_bit_rate(rate as usize * 1000);
    } else {
        enc.set_bit_rate(0);
        dict.set("crf", &opts.crf.to_string());
    }
    let opened = enc.open_with(dict)?;
    let mut stream = dest.add_stream(codec)?;
    stream.set_parameters(&opened);
    stream.set_time_base(time_base);
    stream.set_rate(Rational(fps, 1));
    stream.set_avg_frame_rate(Rational(fps, 1));
    Ok((opened, stream.index(), time_base))
}

pub(super) fn open_audio_encoder(
    dest: &mut format::context::Output,
    opts: &TranscodeOptions,
) -> std::result::Result<
    (
        av::encoder::Audio,
        usize,
        i32,
        format::Sample,
        av::ChannelLayout,
    ),
    av::Error,
> {
    let name = pick_audio_encoder(opts);
    let codec = av::encoder::find_by_name(name)
        .ok_or(av::Error::EncoderNotFound)?
        .audio()?;
    let mut enc = codec::Context::new_with_codec(*codec).encoder().audio()?;
    let target_rate = opts.audio_sample_rate.unwrap_or(48_000) as i32;
    let rate = codec
        .rates()
        .and_then(|rs| rs.min_by_key(|r| r.abs_diff(target_rate)))
        .unwrap_or(target_rate);
    let out_layout = codec
        .channel_layouts()
        .map(|ls| ls.best(2))
        .unwrap_or(av::ChannelLayout::STEREO);
    let fmt = codec
        .formats()
        .and_then(|mut fs| fs.next())
        .ok_or(av::Error::InvalidData)?;
    enc.set_rate(rate);
    enc.set_format(fmt);
    enc.set_channel_layout(out_layout);
    enc.set_time_base((1, rate));
    if !matches!(name, "pcm_s16le" | "flac") {
        enc.set_bit_rate(opts.audio_bitrate_kbps as usize * 1000);
    }
    if dest.format().flags().contains(format::Flags::GLOBAL_HEADER) {
        enc.set_flags(codec::Flags::GLOBAL_HEADER);
    }
    let opened = enc.open_as(codec)?;
    let mut stream = dest.add_stream(codec)?;
    stream.set_parameters(&opened);
    stream.set_time_base((1, rate));
    Ok((opened, stream.index(), rate, fmt, out_layout))
}

pub(super) fn mux_packets(
    encoder: &mut av::encoder::Encoder,
    enc_tb: Rational,
    stream_idx: usize,
    dest: &mut format::context::Output,
) -> std::result::Result<(), av::Error> {
    let mut pkt = Packet::empty();
    let dst_tb = dest.stream(stream_idx).ok_or(av::Error::Bug)?.time_base();
    while ready(encoder.receive_packet(&mut pkt))? {
        pkt.rescale_ts(enc_tb, dst_tb);
        pkt.set_stream(stream_idx);
        pkt.write_interleaved(dest)?;
    }
    Ok(())
}

/// Concatenate multiple video or audio files sequentially into a single output file.
/// Automatically normalizes resolution/aspect/fps/sample-rate across heterogeneous inputs.
pub(super) fn concat(
    inputs: &[PathBuf],
    output: &Path,
    options: &ConcatOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
    encoder_threads: usize,
) -> Result<TranscodeResult> {
    if inputs.len() < 2 {
        return Err(Error::invalid_input(
            "拼接至少需要 2 个输入文件 / Concat requires at least 2 input files",
        ));
    }
    for path in inputs {
        if !path.is_file() {
            return Err(
                Error::invalid_input("输入文件不存在 / Input file does not exist").with_path(path),
            );
        }
    }
    let input_refs: Vec<&Path> = inputs.iter().map(PathBuf::as_path).collect();
    ensure_distinct_from_inputs(output, &input_refs)?;
    if output.exists() && !options.transcode.overwrite {
        return Err(
            Error::invalid_input("输出文件已存在 / Output already exists").with_path(output),
        );
    }
    let parent = output
        .parent()
        .ok_or_else(|| Error::invalid_input("输出目录不可用 / Output directory is unavailable"))?;
    fs::create_dir_all(parent).map_err(Error::from)?;
    let suffix = output
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy()))
        .unwrap_or_else(|| ".mp4".into());
    let temporary = tempfile::Builder::new()
        .prefix(".libff-concat-")
        .suffix(&suffix)
        .tempfile_in(parent)
        .map_err(Error::from)?
        .into_temp_path();
    let temp_path = temporary.to_path_buf();

    let res =
        concat_inner(inputs, &temp_path, options, cancel, report, encoder_threads).map_err(|e| {
            if cancel.is_cancelled() {
                Error::cancelled()
            } else {
                ffmpeg_err("多文件拼接失败 / Concat pipeline failed", e)
            }
        });

    match res {
        Ok(()) => {
            cancel.check()?;
            let bytes = fs::metadata(&temp_path).map_err(Error::from)?.len();
            if bytes == 0 {
                return Err(Error::ffmpeg("拼接输出为空 / Empty concat output"));
            }
            if options.transcode.overwrite {
                temporary.persist(output)
            } else {
                temporary.persist_noclobber(output)
            }
            .map_err(|e| Error::from(e.error))?;
            Ok(TranscodeResult {
                output: output.to_owned(),
                bytes,
            })
        }
        Err(err) => {
            drop(temporary);
            Err(err)
        }
    }
}

fn concat_inner(
    inputs: &[PathBuf],
    output: &Path,
    options: &ConcatOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
    encoder_threads: usize,
) -> std::result::Result<(), av::Error> {
    let audio_only = options.audio_only
        || matches!(
            options.transcode.output_format,
            OutputFormat::M4a
                | OutputFormat::Mp3
                | OutputFormat::Aac
                | OutputFormat::Wav
                | OutputFormat::Flac
                | OutputFormat::Ogg
        );

    // Inspect first file for default video geometry and whether inputs carry audio.
    let first = format::input(&inputs[0])?;
    let mut target_w = options.target_width.unwrap_or(0);
    let mut target_h = options.target_height.unwrap_or(0);
    let mut target_fps = options.target_fps.unwrap_or(0) as i32;
    if !audio_only {
        let v_stream = first
            .streams()
            .find(|s| {
                s.parameters().medium() == media::Type::Video
                    && !s
                        .disposition()
                        .contains(format::stream::Disposition::ATTACHED_PIC)
            })
            .ok_or(av::Error::StreamNotFound)?;
        let v_dec = codec::Context::from_parameters(v_stream.parameters())?
            .decoder()
            .video()?;
        if target_w == 0 {
            target_w = v_dec.width();
        }
        if target_h == 0 {
            target_h = v_dec.height();
        }
        if target_fps <= 0 {
            let r = v_stream.avg_frame_rate();
            let fps = if r.0 > 0 && r.1 > 0 {
                (r.0 as f64 / r.1 as f64).round() as i32
            } else {
                30
            };
            target_fps = fps.clamp(1, 120);
        }
        target_w = (target_w & !1).max(2);
        target_h = (target_h & !1).max(2);
    }

    let mut include_audio = audio_only;
    if !audio_only && options.transcode.audio_mode != AudioMode::Remove {
        // Include audio if ANY input clip carries an audio stream.
        include_audio = first
            .streams()
            .any(|s| s.parameters().medium() == media::Type::Audio);
        if !include_audio {
            for extra in &inputs[1..] {
                if let Ok(src) = format::input(extra)
                    && src
                        .streams()
                        .any(|s| s.parameters().medium() == media::Type::Audio)
                {
                    include_audio = true;
                    break;
                }
            }
        }
    }
    drop(first);

    let mut dest = format::output(output)?;
    let mut video_enc = if !audio_only {
        Some(open_video_encoder(
            &mut dest,
            &options.transcode,
            target_w,
            target_h,
            target_fps,
            encoder_threads,
        )?)
    } else {
        None
    };
    let mut audio_enc = if include_audio {
        let (a_enc, dst_idx, rate, fmt, out_layout) =
            open_audio_encoder(&mut dest, &options.transcode)?;
        let fifo_args = format!(
            "time_base=1/{rate}:sample_rate={rate}:sample_fmt={}:channel_layout=0x{:x}",
            fmt.name(),
            out_layout.bits()
        );
        let mut fifo_graph = filters("abuffer", &fifo_args, "abuffersink", "anull")?;
        if a_enc.frame_size() > 0 {
            fifo_graph
                .get("out")
                .ok_or(av::Error::Bug)?
                .sink()
                .set_frame_size(a_enc.frame_size());
        }
        Some((a_enc, dst_idx, rate, fmt, out_layout, fifo_graph))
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

    let mut next_video_pts: i64 = 0;
    let mut next_audio_pts: i64 = 0;
    let total_files = inputs.len() as f64;
    let started = Instant::now();

    for (seg_idx, path) in inputs.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(av::Error::Exit);
        }
        report(Progress {
            phase: ProgressPhase::Encoding,
            fraction: Some(seg_idx as f64 / total_files),
            processed_seconds: Some(started.elapsed().as_secs_f64()),
            total_seconds: None,
            speed: None,
            message: Some(format!(
                "拼接片段 {}/{} / Concatenating clip {}/{}",
                seg_idx + 1,
                inputs.len(),
                seg_idx + 1,
                inputs.len()
            )),
        });

        let token = cancel.clone();
        let mut src = format::input_with_interrupt(path, move || token.is_cancelled())?;

        // Set up per-segment video decoder + normalizing graph.
        let mut seg_video = if video_enc.is_some() {
            if let Some(vs) = src.streams().find(|s| {
                s.parameters().medium() == media::Type::Video
                    && !s
                        .disposition()
                        .contains(format::stream::Disposition::ATTACHED_PIC)
            }) {
                let idx = vs.index();
                let tb = vs.time_base();
                let mut ctx = codec::Context::from_parameters(vs.parameters())?.decoder();
                ctx.set_packet_time_base(tb);
                let dec = ctx.video()?;
                let src_fmt = dec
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
                    "video_size={}x{}:pix_fmt={src_fmt}:time_base={tb}:pixel_aspect={sar}",
                    dec.width(),
                    dec.height()
                );
                let chain = format!(
                    "fps={target_fps},scale={target_w}:{target_h}:force_original_aspect_ratio=decrease,pad={target_w}:{target_h}:(ow-iw)/2:(oh-ih)/2,setsar=1,format=yuv420p"
                );
                let graph = filters("buffer", &args, "buffersink", &chain)?;
                Some((idx, dec, graph))
            } else {
                None
            }
        } else {
            None
        };

        // Set up per-segment audio decoder + normalizing graph (feeds persistent audio FIFO graph).
        let mut seg_audio = if let Some((_, _, rate, fmt, out_layout, _)) = audio_enc {
            if let Some(as_) = src
                .streams()
                .find(|s| s.parameters().medium() == media::Type::Audio)
            {
                let idx = as_.index();
                let tb = as_.time_base();
                let mut ctx = codec::Context::from_parameters(as_.parameters())?.decoder();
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
                    "aresample=async=1,aformat=sample_fmts={}:sample_rates={rate}:channel_layouts=0x{:x}",
                    fmt.name(),
                    out_layout.bits()
                );
                let graph = filters("abuffer", &args, "abuffersink", &chain)?;
                Some((idx, dec, graph))
            } else {
                None
            }
        } else {
            None
        };

        let mut pkt = Packet::empty();
        loop {
            if cancel.is_cancelled() {
                return Err(av::Error::Exit);
            }
            match pkt.read(&mut src) {
                Ok(()) => {}
                Err(av::Error::Eof) => break,
                Err(e) => return Err(e),
            }
            let st_idx = pkt.stream();
            if let Some((v_idx, ref mut v_dec, ref mut v_graph)) = seg_video
                && st_idx == v_idx
                && let Some((ref mut v_enc, dst_idx, v_tb)) = video_enc
            {
                if v_dec.send_packet(&pkt).is_ok() {
                    let mut raw = frame::Video::empty();
                    while ready(v_dec.receive_frame(&mut raw))? {
                        let pts = raw.timestamp().or_else(|| raw.pts());
                        raw.set_pts(pts);
                        v_graph
                            .get("in")
                            .ok_or(av::Error::Bug)?
                            .source()
                            .add(&raw)?;
                        let mut flt = frame::Video::empty();
                        while ready(
                            v_graph
                                .get("out")
                                .ok_or(av::Error::Bug)?
                                .sink()
                                .frame(&mut flt),
                        )? {
                            flt.set_pts(Some(next_video_pts));
                            next_video_pts += 1;
                            v_enc.send_frame(&flt)?;
                            mux_packets(&mut v_enc.0.0, v_tb, dst_idx, &mut dest)?;
                        }
                    }
                }
            } else if let Some((a_idx, ref mut a_dec, ref mut a_graph)) = seg_audio
                && st_idx == a_idx
                && let Some((ref mut a_enc, dst_idx, rate, _, _, ref mut fifo_graph)) = audio_enc
                && a_dec.send_packet(&pkt).is_ok()
            {
                let mut raw = frame::Audio::empty();
                while ready(a_dec.receive_frame(&mut raw))? {
                    let pts = raw.timestamp().or_else(|| raw.pts());
                    raw.set_pts(pts);
                    a_graph
                        .get("in")
                        .ok_or(av::Error::Bug)?
                        .source()
                        .add(&raw)?;
                    let mut norm = frame::Audio::empty();
                    while ready(
                        a_graph
                            .get("out")
                            .ok_or(av::Error::Bug)?
                            .sink()
                            .frame(&mut norm),
                    )? {
                        norm.set_pts(None);
                        fifo_graph
                            .get("in")
                            .ok_or(av::Error::Bug)?
                            .source()
                            .add(&norm)?;
                        let mut chunk = frame::Audio::empty();
                        while ready(
                            fifo_graph
                                .get("out")
                                .ok_or(av::Error::Bug)?
                                .sink()
                                .frame(&mut chunk),
                        )? {
                            let samples = chunk.samples() as i64;
                            chunk.set_pts(Some(next_audio_pts));
                            next_audio_pts += samples;
                            a_enc.send_frame(&chunk)?;
                            mux_packets(&mut a_enc.0.0, Rational(1, rate), dst_idx, &mut dest)?;
                        }
                    }
                }
            }
        }

        // Flush segment video & audio decoders/graphs.
        if let Some((_, ref mut v_dec, ref mut v_graph)) = seg_video
            && let Some((ref mut v_enc, dst_idx, v_tb)) = video_enc
        {
            let _ = v_dec.send_eof();
            let mut raw = frame::Video::empty();
            while ready(v_dec.receive_frame(&mut raw))? {
                let pts = raw.timestamp().or_else(|| raw.pts());
                raw.set_pts(pts);
                let _ = v_graph.get("in").ok_or(av::Error::Bug)?.source().add(&raw);
            }
            let _ = v_graph.get("in").ok_or(av::Error::Bug)?.source().flush();
            let mut flt = frame::Video::empty();
            while ready(
                v_graph
                    .get("out")
                    .ok_or(av::Error::Bug)?
                    .sink()
                    .frame(&mut flt),
            )? {
                flt.set_pts(Some(next_video_pts));
                next_video_pts += 1;
                v_enc.send_frame(&flt)?;
                mux_packets(&mut v_enc.0.0, v_tb, dst_idx, &mut dest)?;
            }
        }
        if let Some((_, ref mut a_dec, ref mut a_graph)) = seg_audio
            && let Some((ref mut a_enc, dst_idx, rate, _, _, ref mut fifo_graph)) = audio_enc
        {
            let _ = a_dec.send_eof();
            let mut raw = frame::Audio::empty();
            while ready(a_dec.receive_frame(&mut raw))? {
                let pts = raw.timestamp().or_else(|| raw.pts());
                raw.set_pts(pts);
                let _ = a_graph.get("in").ok_or(av::Error::Bug)?.source().add(&raw);
            }
            let _ = a_graph.get("in").ok_or(av::Error::Bug)?.source().flush();
            let mut norm = frame::Audio::empty();
            while ready(
                a_graph
                    .get("out")
                    .ok_or(av::Error::Bug)?
                    .sink()
                    .frame(&mut norm),
            )? {
                norm.set_pts(None);
                fifo_graph
                    .get("in")
                    .ok_or(av::Error::Bug)?
                    .source()
                    .add(&norm)?;
                let mut chunk = frame::Audio::empty();
                while ready(
                    fifo_graph
                        .get("out")
                        .ok_or(av::Error::Bug)?
                        .sink()
                        .frame(&mut chunk),
                )? {
                    let samples = chunk.samples() as i64;
                    chunk.set_pts(Some(next_audio_pts));
                    next_audio_pts += samples;
                    a_enc.send_frame(&chunk)?;
                    mux_packets(&mut a_enc.0.0, Rational(1, rate), dst_idx, &mut dest)?;
                }
            }
        }

        // Keep A/V clocks aligned if a clip lacked audio or had slight drift.
        if let (Some((_, _, v_tb)), Some((_, _, rate, _, _, _))) = (&video_enc, &audio_enc) {
            let video_secs = next_video_pts as f64 * f64::from(*v_tb);
            let audio_target = (video_secs * f64::from(*rate)).round() as i64;
            if seg_audio.is_none() && audio_target > next_audio_pts {
                next_audio_pts = audio_target;
            }
        }
    }

    if let Some((ref mut v_enc, dst_idx, v_tb)) = video_enc {
        v_enc.send_eof()?;
        mux_packets(&mut v_enc.0.0, v_tb, dst_idx, &mut dest)?;
    }
    if let Some((ref mut a_enc, dst_idx, rate, _, _, ref mut fifo_graph)) = audio_enc {
        let _ = fifo_graph.get("in").ok_or(av::Error::Bug)?.source().flush();
        let mut chunk = frame::Audio::empty();
        while ready(
            fifo_graph
                .get("out")
                .ok_or(av::Error::Bug)?
                .sink()
                .frame(&mut chunk),
        )? {
            let samples = chunk.samples() as i64;
            chunk.set_pts(Some(next_audio_pts));
            next_audio_pts += samples;
            a_enc.send_frame(&chunk)?;
            mux_packets(&mut a_enc.0.0, Rational(1, rate), dst_idx, &mut dest)?;
        }
        a_enc.send_eof()?;
        mux_packets(&mut a_enc.0.0, Rational(1, rate), dst_idx, &mut dest)?;
    }
    report(Progress {
        phase: ProgressPhase::Encoding,
        fraction: Some(1.0),
        processed_seconds: None,
        total_seconds: None,
        speed: None,
        message: Some("拼接完成 / Concat completed".into()),
    });
    dest.write_trailer()
}

/// Extract still frames from a video at explicit timestamps, fixed interval, or evenly spaced count.
pub(super) fn extract_frames(
    input: &Path,
    output_dir: &Path,
    options: &ExtractFramesOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
) -> Result<ExtractFramesResult> {
    if !input.is_file() {
        return Err(
            Error::invalid_input("输入文件不存在 / Input file does not exist").with_path(input),
        );
    }
    let ext = match options.format {
        OutputFormat::Png => "png",
        OutputFormat::Jpeg => "jpg",
        OutputFormat::Webp => "webp",
        _ => {
            return Err(Error::invalid_input(
                "抽帧仅支持 PNG / JPG / WebP 格式 / Frame extraction supports PNG, JPG, or WebP",
            ));
        }
    };
    fs::create_dir_all(output_dir).map_err(Error::from)?;

    let token = cancel.clone();
    let mut source = format::input_with_interrupt(input, move || token.is_cancelled())
        .map_err(|e| ffmpeg_err("打开视频失败 / Failed to open video", e))?;
    let duration = if source.duration() > 0 && source.duration() != av::ffi::AV_NOPTS_VALUE {
        source.duration() as f64 / av::ffi::AV_TIME_BASE as f64
    } else {
        0.0
    };
    let mut timestamps: Vec<f64> = if !options.timestamps_seconds.is_empty() {
        options
            .timestamps_seconds
            .iter()
            .copied()
            .filter(|t| t.is_finite() && *t >= 0.0)
            .collect()
    } else if let Some(interval) = options
        .interval_seconds
        .filter(|&i| i.is_finite() && i > 0.05)
    {
        let mut list = Vec::new();
        let mut t = 0.0;
        let max_t = duration.max(interval);
        while t < max_t && list.len() < 500 {
            list.push(t);
            t += interval;
        }
        list
    } else if let Some(count) = options.count.filter(|&c| c > 0) {
        let n = count.min(500);
        if n == 1 || duration <= 0.1 {
            vec![(duration * 0.25).max(0.0)]
        } else {
            (0..n)
                .map(|i| duration * (i as f64 + 0.5) / n as f64)
                .collect()
        }
    } else {
        vec![(duration * 0.25).max(0.0)]
    };
    timestamps.sort_by(|a, b| a.total_cmp(b));
    if timestamps.is_empty() {
        timestamps.push(0.0);
    }

    let video_stream = source
        .streams()
        .find(|s| {
            s.parameters().medium() == media::Type::Video
                && !s
                    .disposition()
                    .contains(format::stream::Disposition::ATTACHED_PIC)
        })
        .ok_or_else(|| Error::invalid_input("输入没有视频流 / Input has no video stream"))?;
    let video_index = video_stream.index();
    let time_base = video_stream.time_base();
    let origin = if video_stream.start_time() != av::ffi::AV_NOPTS_VALUE {
        video_stream.start_time() as f64 * f64::from(time_base)
    } else {
        0.0
    };
    let mut ctx = codec::Context::from_parameters(video_stream.parameters())
        .map_err(|e| ffmpeg_err("初始化解码器失败", e))?
        .decoder();
    ctx.set_packet_time_base(time_base);
    let mut decoder = ctx
        .video()
        .map_err(|e| ffmpeg_err("打开视频解码器失败", e))?;
    let sar = decoder.aspect_ratio();
    let sar = if sar.0 > 0 && sar.1 > 0 {
        sar
    } else {
        Rational(1, 1)
    };

    let prefix = sanitize_frame_prefix(&options.prefix)?;
    // Pre-check all final destinations before writing any frames so collisions leave zero partial files.
    let mut final_paths = Vec::with_capacity(timestamps.len());
    for idx in 0..timestamps.len() {
        let out_name = format!("{prefix}_{:04}.{ext}", idx + 1);
        let final_path = output_dir.join(&out_name);
        if final_path.parent() != Some(output_dir) {
            return Err(Error::invalid_input(
                "抽帧目标逃逸输出目录 / Frame destination escapes output directory",
            ));
        }
        ensure_distinct_from_inputs(&final_path, &[input])?;
        if final_path.exists() && !options.overwrite {
            return Err(
                Error::invalid_input("抽帧输出已存在 / Frame output already exists")
                    .with_path(&final_path),
            );
        }
        final_paths.push(final_path);
    }
    let mut staged: Vec<(tempfile::TempPath, PathBuf, f64, u64, u32, u32)> =
        Vec::with_capacity(timestamps.len());

    for (idx, &ts) in timestamps.iter().enumerate() {
        cancel.check()?;
        let clamped = if duration > 0.1 {
            ts.clamp(0.0, (duration - 0.04).max(0.0))
        } else {
            0.0
        };
        if clamped > 0.05 && duration > 0.5 {
            let seek_ts = ((origin + clamped) * av::ffi::AV_TIME_BASE as f64) as i64;
            let _ = source.seek(seek_ts, ..seek_ts);
            decoder.flush();
        } else if idx > 0 {
            let _ = source.seek(0, ..0);
            decoder.flush();
        }

        let mut latest: Option<(frame::Video, f64)> = None;
        let mut decoded_count = 0usize;
        let mut reached = false;
        for (stream, packet) in source.packets() {
            cancel.check()?;
            if stream.index() != video_index {
                continue;
            }
            if decoder.send_packet(&packet).is_err() {
                continue;
            }
            let mut frame = frame::Video::empty();
            while ready(decoder.receive_frame(&mut frame))
                .map_err(|e| ffmpeg_err("解码帧失败", e))?
            {
                decoded_count += 1;
                let pts_secs = frame
                    .timestamp()
                    .map(|t| t as f64 * f64::from(time_base) - origin)
                    .unwrap_or(clamped)
                    .max(0.0);
                let found = clamped <= 0.05 || pts_secs >= clamped - 0.03 || decoded_count >= 180;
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
            while ready(decoder.receive_frame(&mut frame))
                .map_err(|e| ffmpeg_err("刷新解码器失败", e))?
            {
                let pts_secs = frame
                    .timestamp()
                    .map(|t| t as f64 * f64::from(time_base) - origin)
                    .unwrap_or(clamped)
                    .max(0.0);
                latest = Some((frame, pts_secs));
                if pts_secs >= clamped - 0.03 {
                    break;
                }
                frame = frame::Video::empty();
            }
        }

        let Some((decoded, actual_ts)) = latest else {
            continue;
        };

        let final_path = final_paths[idx].clone();
        let temp = tempfile::Builder::new()
            .prefix(".libff-frame-")
            .suffix(&format!(".{ext}"))
            .tempfile_in(output_dir)
            .map_err(Error::from)?
            .into_temp_path();

        let (out_w, out_h) = encode_single_frame(&decoded, time_base, sar, temp.as_ref(), options)
            .map_err(|e| ffmpeg_err("写入抽帧图片失败 / Failed to encode frame", e))?;
        let bytes = fs::metadata(&temp).map_err(Error::from)?.len();
        staged.push((temp, final_path, actual_ts, bytes, out_w, out_h));
        report(Progress {
            phase: ProgressPhase::Encoding,
            fraction: Some((idx + 1) as f64 / timestamps.len() as f64),
            processed_seconds: Some(actual_ts),
            total_seconds: (duration > 0.0).then_some(duration),
            speed: None,
            message: None,
        });
    }

    if staged.is_empty() {
        return Err(Error::ffmpeg("未提取到任何视频帧 / No frames extracted"));
    }
    let mut extracted = Vec::with_capacity(staged.len());
    for (temp, final_path, actual_ts, bytes, out_w, out_h) in staged {
        cancel.check()?;
        if options.overwrite {
            temp.persist(&final_path)
        } else {
            temp.persist_noclobber(&final_path)
        }
        .map_err(|e| Error::from(e.error))?;
        extracted.push(ExtractedFrame {
            path: final_path,
            timestamp_seconds: actual_ts,
            bytes,
            width: out_w,
            height: out_h,
        });
    }
    Ok(ExtractFramesResult { frames: extracted })
}

fn encode_single_frame(
    decoded: &frame::Video,
    time_base: Rational,
    sar: Rational,
    output: &Path,
    options: &ExtractFramesOptions,
) -> std::result::Result<(u32, u32), av::Error> {
    let src_w = decoded.width();
    let src_h = decoded.height();
    let ratio = (options.max_height.unwrap_or(src_h) as f64 / src_h.max(1) as f64)
        .min(options.max_width.unwrap_or(src_w) as f64 / src_w.max(1) as f64)
        .min(1.0);
    let out_w = ((src_w as f64 * ratio).round() as u32).max(1);
    let out_h = ((src_h as f64 * ratio).round() as u32).max(1);

    let (enc_name, pix_fmt, pix_name) = match options.format {
        OutputFormat::Jpeg => ("mjpeg", format::Pixel::YUVJ420P, "yuvj420p"),
        OutputFormat::Png => ("png", format::Pixel::RGBA, "rgba"),
        OutputFormat::Webp => ("libwebp", format::Pixel::BGRA, "bgra"),
        _ => return Err(av::Error::InvalidData),
    };
    let src_fmt = decoded
        .format()
        .descriptor()
        .ok_or(av::Error::InvalidData)?
        .name();
    let args = format!(
        "video_size={src_w}x{src_h}:pix_fmt={src_fmt}:time_base={time_base}:pixel_aspect={sar}"
    );
    let chain = format!("scale={out_w}:{out_h},format={pix_name}");
    let mut graph = filters("buffer", &args, "buffersink", &chain)?;
    graph
        .get("in")
        .ok_or(av::Error::Bug)?
        .source()
        .add(decoded)?;
    let _ = graph.get("in").ok_or(av::Error::Bug)?.source().flush();
    let mut flt = frame::Video::empty();
    if !ready(
        graph
            .get("out")
            .ok_or(av::Error::Bug)?
            .sink()
            .frame(&mut flt),
    )? {
        return Err(av::Error::Eof);
    }
    flt.set_pts(Some(0));

    let mut dest = format::output(output)?;
    let codec = av::encoder::find_by_name(enc_name).ok_or(av::Error::EncoderNotFound)?;
    let mut enc = codec::Context::new_with_codec(codec).encoder().video()?;
    enc.set_format(pix_fmt);
    enc.set_width(out_w);
    enc.set_height(out_h);
    enc.set_time_base(Rational(1, 25));
    let mut dict = av::Dictionary::new();
    match options.format {
        OutputFormat::Jpeg => {
            let q = 2 + i32::from(100u8.saturating_sub(options.quality.clamp(1, 100))) * 29 / 100;
            enc.set_qmin(q);
            enc.set_qmax(q);
        }
        OutputFormat::Png => enc.set_compression(Some(options.png_level.min(9).into())),
        OutputFormat::Webp => dict.set("quality", &options.quality.clamp(1, 100).to_string()),
        _ => {}
    }
    let mut opened = enc.open_with(dict)?;
    let mut stream = dest.add_stream(codec)?;
    stream.set_parameters(&opened);
    stream.set_time_base(Rational(1, 25));
    let dst_idx = stream.index();
    let mut hdr_dict = av::Dictionary::new();
    if matches!(options.format, OutputFormat::Png | OutputFormat::Jpeg) {
        hdr_dict.set("update", "1");
    }
    dest.write_header_with(hdr_dict)?;
    opened.send_frame(&flt)?;
    opened.send_eof()?;
    mux_packets(&mut opened.0.0, Rational(1, 25), dst_idx, &mut dest)?;
    dest.write_trailer()?;
    Ok((out_w, out_h))
}

/// Combine a single cover image + an audio file into a video (MP4/MKV/MOV/WebM) matching audio duration.
pub(super) fn image_audio_to_video(
    image: &Path,
    audio: &Path,
    output: &Path,
    options: &TranscodeOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
    encoder_threads: usize,
) -> Result<TranscodeResult> {
    if !image.is_file() {
        return Err(
            Error::invalid_input("封面图片不存在 / Cover image does not exist").with_path(image),
        );
    }
    if !audio.is_file() {
        return Err(
            Error::invalid_input("音频文件不存在 / Audio file does not exist").with_path(audio),
        );
    }
    ensure_distinct_from_inputs(output, &[image, audio])?;
    if output.exists() && !options.overwrite {
        return Err(
            Error::invalid_input("输出文件已存在 / Output already exists").with_path(output),
        );
    }
    let parent = output
        .parent()
        .ok_or_else(|| Error::invalid_input("输出目录不可用 / Output directory is unavailable"))?;
    fs::create_dir_all(parent).map_err(Error::from)?;
    let suffix = output
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy()))
        .unwrap_or_else(|| ".mp4".into());
    let temporary = tempfile::Builder::new()
        .prefix(".libff-cover-")
        .suffix(&suffix)
        .tempfile_in(parent)
        .map_err(Error::from)?
        .into_temp_path();
    let temp_path = temporary.to_path_buf();

    let res = image_audio_inner(
        image,
        audio,
        &temp_path,
        options,
        cancel,
        report,
        encoder_threads,
    )
    .map_err(|e| {
        if cancel.is_cancelled() {
            Error::cancelled()
        } else {
            ffmpeg_err("图音合成视频失败 / Image+audio to video failed", e)
        }
    });

    match res {
        Ok(()) => {
            cancel.check()?;
            let bytes = fs::metadata(&temp_path).map_err(Error::from)?.len();
            if bytes == 0 {
                return Err(Error::ffmpeg("图音合成输出为空 / Empty video output"));
            }
            if options.overwrite {
                temporary.persist(output)
            } else {
                temporary.persist_noclobber(output)
            }
            .map_err(|e| Error::from(e.error))?;
            Ok(TranscodeResult {
                output: output.to_owned(),
                bytes,
            })
        }
        Err(err) => {
            drop(temporary);
            Err(err)
        }
    }
}

fn image_audio_inner(
    image: &Path,
    audio: &Path,
    output: &Path,
    options: &TranscodeOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
    encoder_threads: usize,
) -> std::result::Result<(), av::Error> {
    let still = decode_watermark_frame(image)?;
    let src_w = still.width();
    let src_h = still.height();
    let ratio = (options.max_height.unwrap_or(src_h) as f64 / src_h.max(1) as f64)
        .min(options.max_width.unwrap_or(src_w) as f64 / src_w.max(1) as f64)
        .min(1.0);
    let out_w = ((src_w as f64 * ratio).round() as u32 & !1).max(2);
    let out_h = ((src_h as f64 * ratio).round() as u32 & !1).max(2);
    let fps = options.frame_rate.unwrap_or(10).clamp(1, 60) as i32;

    // Convert decoded still image once to yuv420p at target even dimensions.
    let src_fmt = still
        .format()
        .descriptor()
        .ok_or(av::Error::InvalidData)?
        .name();
    let args =
        format!("video_size={src_w}x{src_h}:pix_fmt={src_fmt}:time_base=1/1:pixel_aspect=1/1");
    let chain = format!("scale={out_w}:{out_h},setsar=1,format=yuv420p");
    let mut img_graph = filters("buffer", &args, "buffersink", &chain)?;
    img_graph
        .get("in")
        .ok_or(av::Error::Bug)?
        .source()
        .add(&still)?;
    let _ = img_graph.get("in").ok_or(av::Error::Bug)?.source().flush();
    let mut yuv_still = frame::Video::empty();
    if !ready(
        img_graph
            .get("out")
            .ok_or(av::Error::Bug)?
            .sink()
            .frame(&mut yuv_still),
    )? {
        return Err(av::Error::Eof);
    }

    let token = cancel.clone();
    let mut audio_src = format::input_with_interrupt(audio, move || token.is_cancelled())?;
    let duration = if audio_src.duration() > 0 && audio_src.duration() != av::ffi::AV_NOPTS_VALUE {
        audio_src.duration() as f64 / av::ffi::AV_TIME_BASE as f64
    } else {
        5.0
    };
    let audio_stream = audio_src
        .streams()
        .find(|s| s.parameters().medium() == media::Type::Audio)
        .ok_or(av::Error::StreamNotFound)?;
    let audio_idx = audio_stream.index();
    let audio_tb = audio_stream.time_base();
    let audio_origin = if audio_stream.start_time() != av::ffi::AV_NOPTS_VALUE {
        audio_stream.start_time() as f64 * f64::from(audio_tb)
    } else {
        0.0
    };

    let mut dest = format::output(output)?;
    let (mut v_enc, v_dst_idx, v_tb) =
        open_video_encoder(&mut dest, options, out_w, out_h, fps, encoder_threads)?;
    let mut a_enc =
        super::track::Encoder::audio(&audio_stream, &mut dest, options, audio_origin, duration)?;

    let mut dict = av::Dictionary::new();
    if options.web_optimize
        && matches!(options.output_format, OutputFormat::Mp4 | OutputFormat::Mov)
    {
        dict.set("movflags", "+faststart");
    }
    dest.write_header_with(dict)?;

    // Interleave video frames with audio packets so the muxer stays tightly interleaved.
    let mut max_audio_secs = 0.0_f64;
    let mut next_video_frame: i64 = 0;
    let mut pkt = Packet::empty();
    let mut last_report = Instant::now();
    loop {
        if cancel.is_cancelled() {
            return Err(av::Error::Exit);
        }
        match pkt.read(&mut audio_src) {
            Ok(()) => {}
            Err(av::Error::Eof) => break,
            Err(e) => return Err(e),
        }
        if pkt.stream() != audio_idx {
            continue;
        }
        if let Some(ts) = pkt.pts().or_else(|| pkt.dts()) {
            let secs = (ts as f64 * f64::from(audio_tb) - audio_origin).max(0.0);
            if secs > max_audio_secs {
                max_audio_secs = secs;
            }
        }
        a_enc.process(Some(&pkt), &mut dest, cancel)?;
        let target_v = (max_audio_secs * f64::from(fps)).floor() as i64;
        while next_video_frame <= target_v {
            yuv_still.set_pts(Some(next_video_frame));
            v_enc.send_frame(&yuv_still)?;
            mux_packets(&mut v_enc.0.0, v_tb, v_dst_idx, &mut dest)?;
            next_video_frame += 1;
        }
        if last_report.elapsed() >= Duration::from_millis(120) && duration > 0.1 {
            report(Progress {
                phase: ProgressPhase::Encoding,
                fraction: Some((max_audio_secs / duration).clamp(0.0, 0.98)),
                processed_seconds: Some(max_audio_secs),
                total_seconds: Some(duration),
                speed: None,
                message: None,
            });
            last_report = Instant::now();
        }
    }
    a_enc.process(None, &mut dest, cancel)?;

    let total_secs = max_audio_secs.max(duration).max(0.5);
    let total_frames = ((total_secs * f64::from(fps)).ceil() as i64).max(1);
    while next_video_frame < total_frames {
        if cancel.is_cancelled() {
            return Err(av::Error::Exit);
        }
        yuv_still.set_pts(Some(next_video_frame));
        v_enc.send_frame(&yuv_still)?;
        mux_packets(&mut v_enc.0.0, v_tb, v_dst_idx, &mut dest)?;
        next_video_frame += 1;
    }
    v_enc.send_eof()?;
    mux_packets(&mut v_enc.0.0, v_tb, v_dst_idx, &mut dest)?;
    dest.write_trailer()
}
