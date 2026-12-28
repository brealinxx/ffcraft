use crate::{
    Audio, AudioCodec, AudioMixdown, AudioTracks, Deinterlace, Denoise, Format, FrameRateMode,
    Goal, HardwareAccel, MediaInfo, Mode, Result, Rotation, Settings, Sharpen, Subtitles,
    VideoCodec,
};
use std::{ffi::OsString, path::Path};
pub fn target_bitrate(mib: f64, duration: f64, audio: u32) -> Result<u32> {
    if !duration.is_finite() || duration <= 0. || !mib.is_finite() || mib <= 0. {
        return Err("缺少有效时长/目标 / Invalid duration or target".into());
    }
    let rate = mib * 1024. * 1024. * 8. * 0.97 / duration / 1000. - audio as f64;
    if !(16.0..=200_000.).contains(&rate) {
        return Err("目标体积不可达 / Target bitrate outside supported range".into());
    }
    Ok(rate.floor() as u32)
}
pub(crate) fn reserved_file_name(name: &str) -> bool {
    let first = name.split('.').next().unwrap_or("").to_uppercase();
    [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ]
    .contains(&first.as_str())
}
pub fn output_name(input: &Path, pattern: &str, settings: &Settings) -> Result<String> {
    let stem = input
        .file_stem()
        .ok_or("Missing file name")?
        .to_string_lossy();
    let label = match settings.goal {
        _ if settings.format == Format::Pdf => match settings.pdf.action {
            crate::PdfAction::Compress => "compressed".into(),
            crate::PdfAction::Merge => "merged".into(),
            crate::PdfAction::Split => "split".into(),
            crate::PdfAction::ToImages => format!("{}dpi", settings.pdf.dpi),
            crate::PdfAction::FromImages => "from_images".into(),
            crate::PdfAction::Rotate => format!("rot{}", settings.pdf.rotation.degrees()),
            crate::PdfAction::DeletePages => "edited".into(),
            crate::PdfAction::ExtractImages => "images".into(),
            crate::PdfAction::Watermark => "watermarked".into(),
        },
        _ if settings.image_target_kib > 0. => format!("{}KiB", settings.image_target_kib),
        _ if settings.stream_copy => "remux".into(),
        _ if settings.format == Format::Gif => "gif".into(),
        _ if settings.format == Format::Png => format!("level{}", settings.png_level),
        Goal::AudioBitrate if matches!(settings.format, Format::Wav | Format::Flac) => {
            "lossless".into()
        }
        Goal::AudioBitrate => format!("{}k", settings.audio_kbps),
        Goal::Quality(q) => format!("q{q}"),
        Goal::Bitrate(k) => format!("{k}k"),
        Goal::TargetMiB(m) => format!("{m}MiB"),
        Goal::SourcePercent(p) => format!("{p}pct"),
    };
    if !pattern.contains("{name}") {
        return Err("命名必须包含 {name} / Naming must contain {name}".into());
    }
    let expanded = pattern.replace("{name}", &stem).replace("{label}", &label);
    if expanded.contains(['{', '}']) {
        return Err("未知命名字段 / Unknown naming token".into());
    }
    let mut name: String = expanded
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    name = name.trim_matches([' ', '.']).to_owned();
    if name.is_empty() || name.chars().count() > 180 {
        return Err("输出文件名为空或过长 / Invalid output name".into());
    }
    if reserved_file_name(&name) {
        name.insert(0, '_');
    }
    Ok(format!("{name}.{}", settings.format.extension()))
}
pub(crate) fn validate_streams(s: &Settings, info: &MediaInfo) -> Result<()> {
    s.validate()?;
    if s.format.audio_only() && !info.has_audio {
        return Err("输入没有音频 / Input has no audio".into());
    }
    if !s.format.audio_only() && !info.has_video {
        return Err(
            "输入没有视频/图片流，请选择音频输出 / Select audio output for audio-only input".into(),
        );
    }
    if s.format == Format::Webm {
        if s.stream_copy && !matches!(info.video_codec.as_str(), "vp8" | "vp9" | "av1") {
            return Err("WebM 不兼容源视频编码 / Incompatible video codec for WebM".into());
        }
        if s.audio == Audio::Copy
            && info.has_audio
            && !matches!(info.audio_codec.as_str(), "opus" | "vorbis")
        {
            return Err("WebM 仅支持 Opus/Vorbis 音轨 / Incompatible audio codec for WebM".into());
        }
    }
    Ok(())
}
fn audio_encoder_arg(s: &Settings) -> &'static str {
    match s.audio_codec {
        AudioCodec::Auto => match s.format {
            Format::Mp3 => "libmp3lame",
            Format::Wav => "pcm_s16le",
            Format::Flac => "flac",
            Format::Ogg => "libvorbis",
            Format::Webm | Format::Opus => "libopus",
            _ => "aac",
        },
        AudioCodec::Aac => "aac",
        AudioCodec::Opus => "libopus",
        AudioCodec::Mp3 => "libmp3lame",
        AudioCodec::Ac3 => "ac3",
        AudioCodec::Eac3 => "eac3",
        AudioCodec::Flac => "flac",
        AudioCodec::Vorbis => "libvorbis",
        AudioCodec::Pcm => "pcm_s16le",
    }
}

fn push_audio_filters(s: &Settings, duration: f64, add: &mut impl FnMut(&str, &str)) {
    let mut af = Vec::new();
    if s.speed.is_finite() && (s.speed - 1.0).abs() > 0.005 {
        let mut rem = s.speed.clamp(0.25, 4.0);
        while rem > 2.0 + 1e-6 {
            af.push("atempo=2.0".to_owned());
            rem /= 2.0;
        }
        while rem < 0.5 - 1e-6 {
            af.push("atempo=0.5".to_owned());
            rem /= 0.5;
        }
        if (rem - 1.0).abs() > 0.005 {
            af.push(format!("atempo={rem:.4}"));
        }
    }
    if s.audio_remove_vocals {
        af.push("pan=stereo|c0=c0-c1|c1=c1-c0".to_owned());
    }
    if s.audio_trim_silence {
        af.push(format!(
            "silenceremove=start_periods=1:start_duration=0.1:start_threshold={:.1}dB:stop_periods=-1:stop_duration=0.5:stop_threshold={:.1}dB",
            s.audio_silence_threshold_db.clamp(-80.0, -5.0),
            s.audio_silence_threshold_db.clamp(-80.0, -5.0)
        ));
    }
    if s.audio_fade_in > 0.01 {
        af.push(format!("afade=t=in:st=0:d={:.2}", s.audio_fade_in));
    }
    if s.audio_fade_out > 0.01 && duration > s.audio_fade_out + 0.05 {
        af.push(format!(
            "afade=t=out:st={:.2}:d={:.2}",
            (duration - s.audio_fade_out).max(0.0),
            s.audio_fade_out
        ));
    }
    if s.audio_compress {
        af.push("acompressor=threshold=-20dB:ratio=4:attack=5:release=100:makeup=2".to_owned());
    }
    if s.audio_gain_db.abs() > 0.05 {
        af.push(format!("volume={:.2}dB", s.audio_gain_db));
    }
    if s.audio_normalize {
        af.push("loudnorm=I=-16:TP=-1.5:LRA=11".to_owned());
    }
    if s.audio_delay_ms != 0 {
        let sec = f64::from(s.audio_delay_ms.clamp(-10_000, 10_000)) / 1000.0;
        if sec > 0.001 {
            af.push(format!("asetpts=PTS+({sec:.3})/TB"));
        } else if sec < -0.001 {
            af.push(format!("atrim=start={:.3},asetpts=PTS-STARTPTS", -sec));
        }
    }
    if !af.is_empty() {
        add("-af", &af.join(","));
    }
    match s.audio_mixdown {
        AudioMixdown::Original => {}
        AudioMixdown::Mono => add("-ac", "1"),
        AudioMixdown::Stereo => add("-ac", "2"),
        AudioMixdown::Surround51 => add("-ac", "6"),
    }
    if s.audio_sample_rate > 0 {
        add("-ar", &s.audio_sample_rate.to_string());
    }
}

fn escape_sub_path(raw: &str) -> String {
    let norm = raw.replace('\\', "/");
    let mut out = String::with_capacity(norm.len() + 8);
    for ch in norm.chars() {
        match ch {
            ':' => out.push_str("\\:"),
            '\'' => out.push_str("'\\\\\\''"),
            _ => out.push(ch),
        }
    }
    out
}

fn build_video_filters(
    s: &Settings,
    info: &MediaInfo,
    input: &Path,
    for_image: bool,
) -> Vec<String> {
    let mut vf = Vec::new();
    if !for_image && s.speed.is_finite() && (s.speed - 1.0).abs() > 0.005 {
        vf.push(format!("setpts=PTS/{:.4}", s.speed.clamp(0.25, 4.0)));
    }
    match s.deinterlace {
        Deinterlace::Off => {}
        Deinterlace::Fast => vf.push("yadif=mode=0".to_owned()),
        Deinterlace::Default => vf.push("bwdif=mode=0".to_owned()),
        Deinterlace::Bob => vf.push("bwdif=mode=1".to_owned()),
    }
    if !s.crop.is_empty() {
        vf.push(format!(
            "crop=iw-{}:ih-{}:{}:{}",
            s.crop.left + s.crop.right,
            s.crop.top + s.crop.bottom,
            s.crop.left,
            s.crop.top
        ));
    }
    match s.rotation {
        Rotation::None => {}
        Rotation::Rotate90 => vf.push("transpose=1".to_owned()),
        Rotation::Rotate180 => vf.push("transpose=1,transpose=1".to_owned()),
        Rotation::Rotate270 => vf.push("transpose=2".to_owned()),
    }
    if s.flip_h {
        vf.push("hflip".to_owned());
    }
    if s.flip_v {
        vf.push("vflip".to_owned());
    }
    if !for_image && s.fps > 0 {
        let apply = match s.fps_mode {
            FrameRateMode::Constant => true,
            FrameRateMode::Peak => info.fps <= 0. || info.fps > f64::from(s.fps) + 0.05,
        };
        if apply {
            vf.push(format!("fps={}", s.fps));
        }
    }
    if for_image || s.format == Format::Gif {
        if s.max_width > 0 && s.max_height > 0 {
            vf.push(format!(
                "scale='min(iw,{})':'min(ih,{})':force_original_aspect_ratio=decrease",
                s.max_width, s.max_height
            ));
        } else if s.max_height > 0 {
            vf.push(format!("scale=-1:min(ih\\,{})", s.max_height));
        } else if s.max_width > 0 {
            vf.push(format!("scale=min(iw\\,{}):-1", s.max_width));
        }
    } else if s.max_width > 0 && s.max_height > 0 {
        vf.push(format!(
            "scale='trunc(min(iw,{})/2)*2':'trunc(min(ih,{})/2)*2':force_original_aspect_ratio=decrease",
            s.max_width, s.max_height
        ));
    } else if s.max_height > 0 {
        vf.push(format!("scale=-2:trunc(min(ih\\,{})/2)*2", s.max_height));
    } else if s.max_width > 0 {
        vf.push(format!("scale=trunc(min(iw\\,{})/2)*2:-2", s.max_width));
    } else {
        vf.push("scale=trunc(iw/2)*2:trunc(ih/2)*2".into());
    }
    match s.denoise {
        Denoise::Off => {}
        Denoise::Light => vf.push("hqdn3d=2:1.5:3:2.25".to_owned()),
        Denoise::Medium => vf.push("hqdn3d=4:3:6:4.5".to_owned()),
        Denoise::Strong => vf.push("hqdn3d=8:6:12:9".to_owned()),
    }
    match s.sharpen {
        Sharpen::Off => {}
        Sharpen::Light => vf.push("unsharp=5:5:0.5:5:5:0.0".to_owned()),
        Sharpen::Medium => vf.push("unsharp=5:5:1.0:5:5:0.0".to_owned()),
        Sharpen::Strong => vf.push("unsharp=5:5:1.5:5:5:0.0".to_owned()),
        Sharpen::Adaptive => vf.push("cas=0.45".to_owned()),
    }
    if s.deband {
        vf.push("deband".to_owned());
    }
    let sat = if s.grayscale { 0. } else { s.saturation };
    if s.grayscale
        || s.brightness.abs() > 0.005
        || (s.contrast - 1.).abs() > 0.005
        || (sat - 1.).abs() > 0.005
    {
        vf.push(format!(
            "eq=brightness={:.3}:contrast={:.3}:saturation={:.3}",
            s.brightness, s.contrast, sat
        ));
    }
    if !for_image && !s.subtitle_burn_in.trim().is_empty() {
        let escaped = escape_sub_path(s.subtitle_burn_in.trim());
        let mut style_parts = Vec::new();
        if s.subtitle_font_size > 0 {
            style_parts.push(format!("FontSize={}", s.subtitle_font_size));
        }
        if s.subtitle_margin_v > 0 {
            style_parts.push(format!("MarginV={}", s.subtitle_margin_v));
        }
        if !s.subtitle_force_style.trim().is_empty() {
            style_parts.push(
                s.subtitle_force_style
                    .trim()
                    .replace('\'', "")
                    .replace(':', "\\:"),
            );
        }
        if style_parts.is_empty() {
            vf.push(format!("subtitles=filename='{escaped}'"));
        } else {
            vf.push(format!(
                "subtitles=filename='{escaped}':force_style='{}'",
                style_parts.join(",")
            ));
        }
    } else if !for_image && s.subtitles == Subtitles::BurnFirst {
        let escaped = escape_sub_path(&input.to_string_lossy());
        vf.push(format!("subtitles=filename='{escaped}':si=0"));
    }
    if !for_image && s.video_fade_in > 0.01 {
        vf.push(format!("fade=t=in:st=0:d={:.2}", s.video_fade_in));
    }
    if !for_image && s.video_fade_out > 0.01 {
        let dur = s.duration(info.duration).unwrap_or(info.duration);
        if dur > s.video_fade_out + 0.05 {
            vf.push(format!(
                "fade=t=out:st={:.2}:d={:.2}",
                (dur - s.video_fade_out).max(0.0),
                s.video_fade_out
            ));
        }
    }
    vf
}

pub fn arguments(
    input: &Path,
    output: &Path,
    s: &Settings,
    info: &MediaInfo,
) -> Result<Vec<OsString>> {
    validate_streams(s, info)?;
    let mut args: Vec<OsString> = [
        "-hide_banner",
        "-nostdin",
        "-loglevel",
        "error",
        "-progress",
        "pipe:1",
        "-nostats",
        "-y",
    ]
    .into_iter()
    .map(Into::into)
    .collect();
    let duration = s.duration(info.duration)?;
    if s.trim_start > 0. {
        args.extend(["-ss".into(), s.trim_start.to_string().into()]);
    }
    args.push("-i".into());
    args.push(input.as_os_str().to_owned());
    let mut add = |a: &str, b: &str| {
        args.push(a.into());
        args.push(b.into());
    };
    if s.trim_end.is_some() {
        add("-t", &duration.to_string());
    }
    if s.clear_metadata {
        add("-map_metadata", "-1");
        add("-map_chapters", "-1");
    }
    if s.format.audio_only() {
        match s.audio_tracks {
            AudioTracks::Index(idx) => add("-map", &format!("0:a:{idx}")),
            AudioTracks::First | AudioTracks::All => add("-map", "0:a:0"),
        }
        let acodec = audio_encoder_arg(s);
        add("-c:a", acodec);
        if !matches!(acodec, "flac" | "pcm_s16le") {
            add("-b:a", &format!("{}k", s.audio_kbps));
        }
        push_audio_filters(s, duration, &mut add);
    } else {
        add("-map", "0:V:0");
        if s.format.mode() == Mode::Image {
            add("-frames:v", "1");
            let quality = match s.goal {
                Goal::Quality(q) => q,
                _ => return Err("Invalid image goal".into()),
            };
            match s.format {
                Format::Jpeg => {
                    add("-c:v", "mjpeg");
                    add(
                        "-q:v",
                        &(2 + ((100 - quality as u32) * 29 / 100)).to_string(),
                    );
                    add("-pix_fmt", "yuvj420p");
                }
                Format::Png => {
                    add("-c:v", "png");
                    add("-compression_level", &s.png_level.to_string());
                }
                Format::Webp => {
                    add("-c:v", "libwebp");
                    add("-quality", &quality.to_string());
                }
                other => {
                    return Err(format!(
                        "Image format {} is handled natively by the built-in libff raster/texture pipeline",
                        other.extension()
                    ));
                }
            }
            let vf = build_video_filters(s, info, input, true);
            if !vf.is_empty() {
                add("-vf", &vf.join(","));
            }
        } else if s.format == Format::Gif {
            add("-c:v", "gif");
            let mut filters = build_video_filters(s, info, input, false);
            let mode = match s.gif_palette {
                crate::GifPalette::Diff => "diff",
                crate::GifPalette::Full => "full",
                crate::GifPalette::Single => "single",
            };
            filters.push(format!(
                "split[a][b];[a]palettegen=max_colors={}:stats_mode={mode}[p];[b][p]paletteuse=dither=sierra2_4a",
                s.gif_max_colors.clamp(16, 256)
            ));
            add("-vf", &filters.join(","));
            add("-loop", "0");
        } else {
            if s.stream_copy {
                add("-c:v", "copy");
            } else {
                let codec = if s.format == Format::Webm {
                    VideoCodec::Vp9
                } else {
                    s.codec
                };
                let encoder = match (s.hw_accel, codec) {
                    (HardwareAccel::Nvenc, VideoCodec::H264) => "h264_nvenc",
                    (HardwareAccel::Nvenc, VideoCodec::H265) => "hevc_nvenc",
                    (HardwareAccel::Nvenc, VideoCodec::Av1) => "av1_nvenc",
                    (HardwareAccel::Amf, VideoCodec::H264) => "h264_amf",
                    (HardwareAccel::Amf, VideoCodec::H265) => "hevc_amf",
                    (HardwareAccel::Amf, VideoCodec::Av1) => "av1_amf",
                    (HardwareAccel::MediaFoundation, VideoCodec::H264) => "h264_mf",
                    (HardwareAccel::MediaFoundation, VideoCodec::H265) => "hevc_mf",
                    (HardwareAccel::VideoToolbox, VideoCodec::H264) => "h264_videotoolbox",
                    (HardwareAccel::VideoToolbox, VideoCodec::H265) => "hevc_videotoolbox",
                    _ => codec.encoder(),
                };
                add("-c:v", encoder);
                if matches!(encoder, "libvpx-vp9" | "libaom-av1") {
                    if matches!(s.goal, Goal::Quality(_)) {
                        add("-b:v", "0");
                    }
                    add("-row-mt", "1");
                } else if matches!(encoder, "libx264" | "libx265") {
                    add("-preset", s.encoder_preset.as_str());
                    if let Some(tune) = s.encoder_tune.as_str() {
                        add("-tune", tune);
                    }
                    if !s.encoder_profile.trim().is_empty() {
                        add("-profile:v", s.encoder_profile.trim());
                    }
                }
                add(
                    "-pix_fmt",
                    if s.ten_bit
                        && matches!(encoder, "libx264" | "libx265" | "libvpx-vp9" | "libaom-av1")
                    {
                        "yuv420p10le"
                    } else {
                        "yuv420p"
                    },
                );
                match s.goal {
                    Goal::AudioBitrate => return Err("Audio-only goal for video".into()),
                    Goal::Quality(q) => {
                        if encoder.ends_with("_nvenc") {
                            add("-cq", &q.to_string());
                        } else {
                            add("-crf", &q.to_string());
                        }
                    }
                    Goal::Bitrate(k) => add("-b:v", &format!("{k}k")),
                    Goal::SourcePercent(_) | Goal::TargetMiB(_) => {
                        add("-b:v", &format!("{}k", budgeted_rate(s, info)?));
                    }
                }
                let vf = build_video_filters(s, info, input, false);
                if !vf.is_empty() {
                    add("-vf", &vf.join(","));
                }
            }
            if s.audio != Audio::Remove && info.has_audio {
                match s.audio_tracks {
                    AudioTracks::First => add("-map", "0:a:0"),
                    AudioTracks::All => add("-map", "0:a?"),
                    AudioTracks::Index(idx) => add("-map", &format!("0:a:{idx}")),
                }
                if s.audio == Audio::Copy {
                    add("-c:a", "copy");
                } else if s.audio == Audio::Transcode {
                    let acodec = audio_encoder_arg(s);
                    add("-c:a", acodec);
                    if !matches!(acodec, "flac" | "pcm_s16le") {
                        add("-b:a", &format!("{}k", s.audio_kbps));
                    }
                    push_audio_filters(s, duration, &mut add);
                }
            }
            match s.subtitles {
                Subtitles::None | Subtitles::BurnFirst => {}
                Subtitles::CopyFirst => {
                    add("-map", "0:s:0?");
                    add("-c:s", "copy");
                }
                Subtitles::CopyAll => {
                    add("-map", "0:s?");
                    add("-c:s", "copy");
                }
            }
            if s.web_optimize && matches!(s.format, Format::Mp4 | Format::Mov) {
                add("-movflags", "+faststart");
            }
        }
    }
    args.push(output.as_os_str().to_owned());
    Ok(args)
}
pub(crate) fn budgeted_rate(settings: &Settings, info: &MediaInfo) -> Result<u32> {
    let audio = match (info.has_audio, settings.audio) {
        (true, Audio::Transcode) => settings.audio_kbps,
        (true, Audio::Copy) if info.audio_kbps == 0 => 192,
        (true, Audio::Copy) => info.audio_kbps,
        _ => 0,
    };
    target_bitrate(
        settings.target_mib(info).ok_or("Missing size target")?,
        settings.duration(info.duration)?,
        audio,
    )
}
pub fn pass_arguments(args: &[OsString], pass: u8, log: &Path) -> Vec<OsString> {
    let mut result = args[..args.len() - 1].to_vec();
    result.extend([
        "-pass".into(),
        pass.to_string().into(),
        "-passlogfile".into(),
        log.as_os_str().to_owned(),
    ]);
    if pass == 1 {
        result.extend(["-an", "-f", "null", "-"].map(Into::into));
    } else {
        result.push(args[args.len() - 1].clone());
    }
    result
}
/// Display only. Execution always passes the original OsString vector to Command.
/// Preview names the final destination and uses -n; actual execution uses a private temp file.
pub fn command_preview(program: &Path, args: &[OsString]) -> String {
    let command = std::iter::once(program.as_os_str())
        .chain(args.iter().map(|s| s.as_os_str()))
        .map(|s| {
            let raw = s.to_string_lossy();
            let cleaned = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
                std::borrow::Cow::Owned(format!(r"\\{unc}"))
            } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
                std::borrow::Cow::Borrowed(stripped)
            } else {
                raw
            };
            let s = if cleaned == "-y" { "-n" } else { &cleaned };
            if cfg!(windows) {
                format!("'{}'", s.replace('\'', "''"))
            } else {
                format!("'{}'", s.replace('\'', "'\\''"))
            }
        })
        .collect::<Vec<String>>()
        .join(" ");
    if cfg!(windows) {
        format!("& {command}")
    } else {
        command
    }
}

fn push_flag(args: &mut Vec<OsString>, k: &str, v: String) {
    args.push(k.into());
    args.push(v.into());
}

/// Build an executable `ffc` CLI argument vector mirroring the given `Settings` and output options.
pub fn fft_arguments(
    input: &Path,
    output_dir: Option<&Path>,
    output_pattern: &str,
    settings: &Settings,
) -> Result<Vec<OsString>> {
    settings.validate()?;
    let mut args: Vec<OsString> = Vec::new();

    if settings.format == Format::Pdf {
        let p = &settings.pdf;
        args.push("pdf".into());
        args.push(p.action.as_str().into());
        args.push(crate::display_path(input).into());
        if let Some(dir) = output_dir {
            push_flag(&mut args, "--out-dir", crate::display_path(dir));
        }
        match p.action {
            crate::PdfAction::Compress => {
                let level = match p.compression {
                    crate::libff::PdfCompressionLevel::Lossless => "lossless",
                    crate::libff::PdfCompressionLevel::Balanced => "balanced",
                    crate::libff::PdfCompressionLevel::Strong => "strong",
                };
                push_flag(&mut args, "--level", level.into());
                if p.compression != crate::libff::PdfCompressionLevel::Lossless {
                    push_flag(&mut args, "--quality", p.jpeg_quality.to_string());
                }
                if p.max_image_dim > 0 {
                    push_flag(&mut args, "--max-dim", p.max_image_dim.to_string());
                }
            }
            crate::PdfAction::Split => {
                if !p.page_range.trim().is_empty() {
                    push_flag(&mut args, "--pages", p.page_range.trim().to_owned());
                } else {
                    push_flag(
                        &mut args,
                        "--pages-per-file",
                        p.pages_per_file.max(1).to_string(),
                    );
                }
            }
            crate::PdfAction::ToImages => {
                push_flag(&mut args, "--format", p.image_format.extension().into());
                push_flag(&mut args, "--dpi", p.dpi.to_string());
                if p.image_format != crate::libff::PdfImageFormat::Png {
                    push_flag(&mut args, "--quality", p.jpeg_quality.to_string());
                }
                if !p.page_range.trim().is_empty() {
                    push_flag(&mut args, "--pages", p.page_range.trim().to_owned());
                }
            }
            crate::PdfAction::FromImages => {
                let sz = match p.page_size {
                    crate::libff::PdfPageSize::FitImage => "fit",
                    crate::libff::PdfPageSize::A4 => "a4",
                    crate::libff::PdfPageSize::Letter => "letter",
                };
                push_flag(&mut args, "--page-size", sz.into());
                let ori = match p.orientation {
                    crate::libff::PdfOrientation::Auto => "auto",
                    crate::libff::PdfOrientation::Portrait => "portrait",
                    crate::libff::PdfOrientation::Landscape => "landscape",
                };
                if ori != "auto" {
                    push_flag(&mut args, "--orientation", ori.into());
                }
                if p.margin_pt > 0.0 {
                    push_flag(&mut args, "--margin", format!("{:.0}", p.margin_pt));
                }
                push_flag(&mut args, "--quality", p.jpeg_quality.to_string());
            }
            crate::PdfAction::Rotate => {
                push_flag(&mut args, "--degrees", p.rotation.degrees().to_string());
                if !p.page_range.trim().is_empty() {
                    push_flag(&mut args, "--pages", p.page_range.trim().to_owned());
                }
            }
            crate::PdfAction::DeletePages => {
                push_flag(&mut args, "--pages", p.page_range.trim().to_owned());
            }
            crate::PdfAction::ExtractImages => {
                push_flag(&mut args, "--format", p.image_format.extension().into());
                if p.image_format != crate::libff::PdfImageFormat::Png {
                    push_flag(&mut args, "--quality", p.jpeg_quality.to_string());
                }
            }
            crate::PdfAction::Watermark => {
                if !p.watermark_text.trim().is_empty() {
                    push_flag(&mut args, "--text", p.watermark_text.trim().to_owned());
                }
                if p.page_numbers {
                    args.push("--page-numbers".into());
                }
                push_flag(
                    &mut args,
                    "--opacity",
                    format!("{:.2}", p.watermark_opacity),
                );
                push_flag(
                    &mut args,
                    "--font-size",
                    format!("{:.0}", p.watermark_font_size),
                );
                push_flag(&mut args, "--angle", format!("{:.0}", p.watermark_angle));
                if !p.page_range.trim().is_empty() {
                    push_flag(&mut args, "--pages", p.page_range.trim().to_owned());
                }
            }
            crate::PdfAction::Merge => {}
        }
        if settings.clear_metadata {
            args.push("--clear-metadata".into());
        }
        return Ok(args);
    }

    args.push("convert".into());
    args.push(crate::display_path(input).into());
    push_flag(&mut args, "--format", settings.format.extension().into());

    if let Some(dir) = output_dir {
        push_flag(&mut args, "--out-dir", crate::display_path(dir));
    }
    let default_pattern = crate::OutputOptions::default().pattern;
    if !output_pattern.trim().is_empty() && output_pattern != default_pattern {
        push_flag(&mut args, "--pattern", output_pattern.to_owned());
    }

    if settings.stream_copy {
        args.push("--stream-copy".into());
    } else if settings.video_encoding() {
        let codec_str = match settings.codec {
            VideoCodec::H264 => "h264",
            VideoCodec::H265 => "h265",
            VideoCodec::Vp9 => "vp9",
            VideoCodec::Av1 => "av1",
        };
        if settings.codec != VideoCodec::H264 {
            push_flag(&mut args, "--codec", codec_str.into());
        }
        if settings.hw_accel != HardwareAccel::Software {
            let hw = match settings.hw_accel {
                HardwareAccel::Auto => "auto",
                HardwareAccel::Nvenc => "nvenc",
                HardwareAccel::Amf => "amf",
                HardwareAccel::MediaFoundation => "mf",
                HardwareAccel::VideoToolbox => "videotoolbox",
                HardwareAccel::Software => "software",
            };
            push_flag(&mut args, "--hw", hw.into());
        }
        match settings.goal {
            Goal::Quality(q) => push_flag(&mut args, "--quality", q.to_string()),
            Goal::Bitrate(k) => push_flag(&mut args, "--bitrate", k.to_string()),
            Goal::TargetMiB(m) => push_flag(&mut args, "--target-mib", format!("{m}")),
            Goal::SourcePercent(p) => push_flag(&mut args, "--source-percent", p.to_string()),
            Goal::AudioBitrate => {}
        }
        if settings.two_pass {
            args.push("--two-pass".into());
        }
        if settings.encoder_preset != crate::EncoderPreset::Medium {
            push_flag(
                &mut args,
                "--encoder-preset",
                settings.encoder_preset.as_str().into(),
            );
        }
        if settings.ten_bit {
            args.push("--ten-bit".into());
        }
    } else if settings.format.mode() == Mode::Image {
        if settings.format == Format::Png {
            push_flag(&mut args, "--png-level", settings.png_level.to_string());
        } else if let Goal::Quality(q) = settings.goal {
            push_flag(&mut args, "--quality", q.to_string());
        }
        if settings.image_target_kib > 0.0 {
            push_flag(
                &mut args,
                "--image-target-kib",
                format!("{}", settings.image_target_kib),
            );
            if settings.allow_image_resize {
                args.push("--allow-image-resize".into());
            }
        }
    }

    if settings.format.audio_only() {
        if !matches!(settings.format, Format::Wav | Format::Flac) {
            push_flag(&mut args, "--audio-kbps", settings.audio_kbps.to_string());
        }
    } else if settings.format.mode() == Mode::Media && settings.format != Format::Gif {
        match settings.audio {
            Audio::Remove => args.push("--mute".into()),
            Audio::Copy => push_flag(&mut args, "--audio", "copy".into()),
            Audio::Transcode if settings.audio_kbps != 128 => {
                push_flag(&mut args, "--audio-kbps", settings.audio_kbps.to_string());
            }
            Audio::Transcode => {}
        }
    }

    if settings.max_width > 0 {
        push_flag(&mut args, "--max-width", settings.max_width.to_string());
    }
    if settings.max_height > 0 {
        push_flag(&mut args, "--max-height", settings.max_height.to_string());
    }
    if settings.fps > 0 {
        push_flag(&mut args, "--fps", settings.fps.to_string());
        if settings.vfr_to_cfr {
            args.push("--vfr-cfr".into());
        }
    }
    if settings.alpha_split.is_active() {
        let mode = match settings.alpha_split {
            libff::AlphaSplitMode::LeftColorRightAlpha => "left_color_right_alpha",
            libff::AlphaSplitMode::TopColorBottomAlpha => "top_color_bottom_alpha",
            libff::AlphaSplitMode::RestoreLeftColorRightAlpha => "restore_left_color_right_alpha",
            libff::AlphaSplitMode::RestoreTopColorBottomAlpha => "restore_top_color_bottom_alpha",
            libff::AlphaSplitMode::PreserveAlphaVp9 => "preserve_alpha_vp9",
            libff::AlphaSplitMode::None => "none",
        };
        push_flag(&mut args, "--alpha-split", mode.into());
    }
    if settings.hdr_tonemap.is_active() {
        let tm = match settings.hdr_tonemap {
            libff::HdrToneMap::AcesFilmic => "aces_filmic",
            libff::HdrToneMap::Hable => "hable",
            libff::HdrToneMap::Reinhard => "reinhard",
            libff::HdrToneMap::Off => "off",
        };
        push_flag(&mut args, "--hdr-tonemap", tm.into());
    }
    if settings.builtin_look != libff::BuiltinLook::None {
        let look = match settings.builtin_look {
            libff::BuiltinLook::CinemaWarm => "cinema_warm",
            libff::BuiltinLook::CoolTeal => "cool_teal",
            libff::BuiltinLook::LogToRec709 => "log_to_rec709",
            libff::BuiltinLook::MonochromeFilm => "monochrome_film",
            libff::BuiltinLook::None => "none",
        };
        push_flag(&mut args, "--look", look.into());
    }
    if !settings.lut_path.trim().is_empty() {
        push_flag(&mut args, "--lut", settings.lut_path.trim().to_owned());
        if (settings.lut_intensity - 1.0).abs() > 0.005 {
            push_flag(
                &mut args,
                "--lut-intensity",
                format!("{:.2}", settings.lut_intensity),
            );
        }
    }
    if !settings.crop.is_empty() {
        push_flag(
            &mut args,
            "--crop",
            format!(
                "{},{},{},{}",
                settings.crop.top, settings.crop.bottom, settings.crop.left, settings.crop.right
            ),
        );
    }
    if settings.deinterlace != crate::Deinterlace::Off {
        let mode = match settings.deinterlace {
            crate::Deinterlace::Fast => "fast",
            crate::Deinterlace::Default => "default",
            crate::Deinterlace::Bob => "bob",
            crate::Deinterlace::Off => "off",
        };
        push_flag(&mut args, "--deinterlace", mode.into());
    }
    if settings.denoise != crate::Denoise::Off {
        let mode = match settings.denoise {
            crate::Denoise::Light => "light",
            crate::Denoise::Medium => "medium",
            crate::Denoise::Strong => "strong",
            crate::Denoise::Off => "off",
        };
        push_flag(&mut args, "--denoise", mode.into());
    }
    if settings.sharpen != crate::Sharpen::Off {
        let mode = match settings.sharpen {
            crate::Sharpen::Light => "light",
            crate::Sharpen::Medium => "medium",
            crate::Sharpen::Strong => "strong",
            crate::Sharpen::Adaptive => "adaptive",
            crate::Sharpen::Off => "off",
        };
        push_flag(&mut args, "--sharpen", mode.into());
    }
    if settings.deband {
        args.push("--deband".into());
    }
    if settings.brightness.abs() > 0.005 {
        push_flag(
            &mut args,
            "--brightness",
            format!("{:.2}", settings.brightness),
        );
    }
    if (settings.contrast - 1.0).abs() > 0.005 {
        push_flag(&mut args, "--contrast", format!("{:.2}", settings.contrast));
    }
    if (settings.saturation - 1.0).abs() > 0.005 {
        push_flag(
            &mut args,
            "--saturation",
            format!("{:.2}", settings.saturation),
        );
    }
    if settings.trim_start > 0.005 {
        push_flag(&mut args, "--start", format!("{:.2}", settings.trim_start));
    }
    if let Some(end) = settings.trim_end {
        push_flag(&mut args, "--end", format!("{end:.2}"));
    }
    if (settings.speed - 1.0).abs() > 0.005 {
        push_flag(&mut args, "--speed", format!("{:.2}", settings.speed));
    }
    if settings.rotation != Rotation::None {
        let deg = match settings.rotation {
            Rotation::Rotate90 => "90",
            Rotation::Rotate180 => "180",
            Rotation::Rotate270 => "270",
            Rotation::None => "0",
        };
        push_flag(&mut args, "--rotate", deg.into());
    }
    if settings.flip_h {
        args.push("--flip-h".into());
    }
    if settings.flip_v {
        args.push("--flip-v".into());
    }
    if settings.auto_crop {
        args.push("--auto-crop".into());
    }
    if settings.grayscale {
        args.push("--grayscale".into());
    }
    if settings.audio_normalize {
        args.push("--normalize".into());
    }
    if settings.audio_compress {
        args.push("--compress-audio".into());
    }
    if settings.audio_remove_vocals {
        args.push("--remove-vocals".into());
    }
    if settings.audio_trim_silence {
        args.push("--trim-silence".into());
        if (settings.audio_silence_threshold_db - (-40.0)).abs() > 0.1 {
            push_flag(
                &mut args,
                "--silence-db",
                format!("{:.1}", settings.audio_silence_threshold_db),
            );
        }
    }
    if settings.audio_delay_ms != 0 {
        push_flag(
            &mut args,
            "--audio-delay-ms",
            settings.audio_delay_ms.to_string(),
        );
    }
    if settings.audio_fade_in > 0.01 {
        push_flag(
            &mut args,
            "--audio-fade-in",
            format!("{:.2}", settings.audio_fade_in),
        );
    }
    if settings.audio_fade_out > 0.01 {
        push_flag(
            &mut args,
            "--audio-fade-out",
            format!("{:.2}", settings.audio_fade_out),
        );
    }
    if settings.video_fade_in > 0.01 {
        push_flag(
            &mut args,
            "--video-fade-in",
            format!("{:.2}", settings.video_fade_in),
        );
    }
    if settings.video_fade_out > 0.01 {
        push_flag(
            &mut args,
            "--video-fade-out",
            format!("{:.2}", settings.video_fade_out),
        );
    }
    if !settings.external_audio_path.trim().is_empty() {
        push_flag(
            &mut args,
            "--external-audio",
            settings.external_audio_path.trim().to_owned(),
        );
        if settings.external_audio_mode == crate::ExternalAudioMode::Mix {
            push_flag(&mut args, "--external-audio-mode", "mix".into());
        }
        if settings.external_audio_volume_db.abs() > 0.05 {
            push_flag(
                &mut args,
                "--external-audio-db",
                format!("{:.1}", settings.external_audio_volume_db),
            );
        }
    }
    if settings.audio_gain_db.abs() > 0.05 {
        push_flag(
            &mut args,
            "--gain-db",
            format!("{:.1}", settings.audio_gain_db),
        );
    }
    if !settings.subtitle_burn_in.trim().is_empty() {
        push_flag(
            &mut args,
            "--subtitle",
            settings.subtitle_burn_in.trim().to_owned(),
        );
        if settings.subtitle_font_size > 0 {
            push_flag(
                &mut args,
                "--subtitle-font-size",
                settings.subtitle_font_size.to_string(),
            );
        }
        if settings.subtitle_margin_v > 0 {
            push_flag(
                &mut args,
                "--subtitle-margin-v",
                settings.subtitle_margin_v.to_string(),
            );
        }
    }
    if !settings.subtitle_embed_path.trim().is_empty() {
        push_flag(
            &mut args,
            "--embed-subtitle",
            settings.subtitle_embed_path.trim().to_owned(),
        );
    }
    if !settings.watermark_path.trim().is_empty() {
        push_flag(
            &mut args,
            "--watermark",
            settings.watermark_path.trim().to_owned(),
        );
        if settings.watermark_margin_px != 16 {
            push_flag(
                &mut args,
                "--watermark-margin",
                settings.watermark_margin_px.to_string(),
            );
        }
    }
    if !settings.text_watermark.trim().is_empty() {
        push_flag(
            &mut args,
            "--text-watermark",
            settings.text_watermark.trim().to_owned(),
        );
    }
    if settings.clear_metadata {
        args.push("--clear-metadata".into());
    }
    if !settings.keep_chapters {
        args.push("--no-chapters".into());
    }
    if settings.colorspace_bt709 {
        args.push("--bt709".into());
    }
    if settings.webp_lossless && settings.format == Format::Webp {
        args.push("--webp-lossless".into());
    }
    if !settings.image_bg_color.trim().is_empty() && settings.format.mode() == Mode::Image {
        push_flag(
            &mut args,
            "--bg-color",
            settings.image_bg_color.trim().to_owned(),
        );
    }
    if settings.format.is_icon_pack() {
        if !settings.icon.sizes.is_empty() {
            let joined = settings
                .icon
                .sizes
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(",");
            push_flag(&mut args, "--icon-sizes", joined);
        }
        if settings.icon.fit == libff::IconFitMode::Cover {
            push_flag(&mut args, "--icon-fit", "cover".into());
        }
        if settings.icon.corner_radius_percent > 0 {
            push_flag(
                &mut args,
                "--icon-radius",
                settings.icon.corner_radius_percent.to_string(),
            );
        }
        if settings.icon.padding_percent > 0 {
            push_flag(
                &mut args,
                "--icon-padding",
                settings.icon.padding_percent.to_string(),
            );
        }
    }
    if settings.audio_bit_depth != libff::AudioBitDepth::Auto {
        let depth = match settings.audio_bit_depth {
            libff::AudioBitDepth::Bit16 => "16",
            libff::AudioBitDepth::Bit24 => "24",
            libff::AudioBitDepth::Float32 => "32f",
            libff::AudioBitDepth::Auto => "auto",
        };
        push_flag(&mut args, "--audio-bit-depth", depth.into());
    }
    if settings.audio_highpass_hz > 0 {
        push_flag(
            &mut args,
            "--highpass",
            settings.audio_highpass_hz.to_string(),
        );
    }
    if !settings.preserve_cover_art {
        args.push("--no-cover-art".into());
    }
    if settings.format.mode() == Mode::Image {
        if settings.texture.pot_align != libff::PotAlignMode::None {
            let pot = match settings.texture.pot_align {
                libff::PotAlignMode::Nearest => "nearest",
                libff::PotAlignMode::Ceil => "ceil",
                libff::PotAlignMode::Floor => "floor",
                libff::PotAlignMode::None => "none",
            };
            push_flag(&mut args, "--pot-align", pot.into());
        }
        if settings.texture.flip_normal_y {
            args.push("--flip-normal-y".into());
        }
        if settings.texture.renormalize_normal {
            args.push("--renormalize-normal".into());
        }
        if settings.texture.premultiply_alpha {
            args.push("--premultiply-alpha".into());
        }
        if settings.texture.alpha_dilation_px > 0 {
            push_flag(
                &mut args,
                "--alpha-bleed",
                settings.texture.alpha_dilation_px.to_string(),
            );
        }
        if matches!(settings.format, Format::Dds | Format::Ktx2) {
            let comp = match settings.gpu_texture.compression {
                libff::GpuTextureCompression::Bc1 => "bc1",
                libff::GpuTextureCompression::Bc3 => "bc3",
                libff::GpuTextureCompression::Bc4 => "bc4",
                libff::GpuTextureCompression::Bc5 => "bc5",
                libff::GpuTextureCompression::Rgba8 => "rgba8",
            };
            push_flag(&mut args, "--gpu-compression", comp.into());
            if !settings.gpu_texture.generate_mipmaps {
                args.push("--no-mipmaps".into());
            }
        }
    }

    Ok(args)
}

/// Format a clean, shell-friendly `ffc` CLI preview string (replaces raw `ffmpeg` syntax in UI).
pub fn fft_command_preview(
    input: &Path,
    output_dir: Option<&Path>,
    output_pattern: &str,
    settings: &Settings,
) -> Result<String> {
    let args = fft_arguments(input, output_dir, output_pattern, settings)?;
    let mut parts = Vec::with_capacity(args.len() + 1);
    parts.push("ffc".to_owned());
    for arg in args {
        let s = arg.to_string_lossy();
        let needs_quote = s.is_empty()
            || s.chars()
                .any(|c| c.is_whitespace() || matches!(c, '\'' | '"' | ';' | '&' | '|' | '$'));
        if needs_quote {
            parts.push(format!("\"{}\"", s.replace('"', "\\\"")));
        } else {
            parts.push(s.into_owned());
        }
    }
    Ok(parts.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_returns_clean_error_instead_of_panicking_for_native_raster_formats() {
        let info = MediaInfo::default();
        for fmt in [
            Format::Avif,
            Format::Jxr,
            Format::Ico,
            Format::Icns,
            Format::Bmp,
            Format::Tiff,
            Format::Tga,
            Format::Qoi,
            Format::Dds,
            Format::Ktx2,
        ] {
            let mut s = Settings::new(Mode::Image);
            s.format = fmt;
            let res = arguments(Path::new("in.png"), Path::new("out.img"), &s, &info);
            assert!(res.is_err(), "expected clean Err for {fmt:?}");
        }
    }

    #[test]
    fn fft_command_preview_emits_pro_video_and_texture_flags() {
        let mut video = Settings::new(Mode::Media);
        video.fps = 60;
        video.vfr_to_cfr = true;
        video.hdr_tonemap = libff::HdrToneMap::AcesFilmic;
        video.builtin_look = libff::BuiltinLook::CinemaWarm;
        video.alpha_split = libff::AlphaSplitMode::LeftColorRightAlpha;
        video.preserve_cover_art = false;
        let cmd = fft_command_preview(Path::new("clip.mp4"), None, "", &video).unwrap();
        assert!(cmd.contains("--vfr-cfr"), "{cmd}");
        assert!(cmd.contains("--hdr-tonemap aces_filmic"), "{cmd}");
        assert!(cmd.contains("--look cinema_warm"), "{cmd}");
        assert!(
            cmd.contains("--alpha-split left_color_right_alpha"),
            "{cmd}"
        );
        assert!(cmd.contains("--no-cover-art"), "{cmd}");

        let mut tex = Settings::new(Mode::Image);
        tex.format = Format::Ktx2;
        tex.texture.pot_align = libff::PotAlignMode::Ceil;
        tex.texture.flip_normal_y = true;
        tex.gpu_texture.compression = libff::GpuTextureCompression::Bc5;
        tex.gpu_texture.generate_mipmaps = false;
        let tex_cmd = fft_command_preview(Path::new("normal.png"), None, "", &tex).unwrap();
        assert!(tex_cmd.contains("--pot-align ceil"), "{tex_cmd}");
        assert!(tex_cmd.contains("--flip-normal-y"), "{tex_cmd}");
        assert!(tex_cmd.contains("--gpu-compression bc5"), "{tex_cmd}");
        assert!(tex_cmd.contains("--no-mipmaps"), "{tex_cmd}");
    }
}
