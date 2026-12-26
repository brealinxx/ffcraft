use super::{Failure, Result};
use ffcraft_core::{Format, Mode, OutputOptions, Request, Settings};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Job {
    version: u32,
    files: Vec<Input>,
    #[serde(default)]
    output: Output,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Output {
    directory: Option<PathBuf>,
    pattern: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    input: PathBuf,
    #[serde(default)]
    settings: Map<String, Value>,
}

fn settings_with_base(mut fields: Map<String, Value>, preset_id: Option<&str>) -> Result<Settings> {
    let base = if let Some(pid) = preset_id {
        crate::engine_ops::find_preset_by_id(pid)
            .ok_or_else(|| Failure::job(format!("Preset not found: {pid}")))?
            .settings
    } else {
        let format: Format = serde_json::from_value(
            fields
                .remove("format")
                .unwrap_or_else(|| Value::from("mp4")),
        )
        .map_err(Failure::job)?;
        let mode = if format.audio_only() {
            Mode::Audio
        } else {
            format.mode()
        };
        let mut defaults = Settings {
            format,
            ..Settings::new(mode)
        };
        if format == Format::Webm {
            defaults.codec = ffcraft_core::VideoCodec::Vp9;
        }
        if format == Format::Gif || mode == Mode::Image {
            defaults.audio = ffcraft_core::Audio::Remove;
        }
        defaults
    };
    let mut effective = serde_json::to_value(base).map_err(Failure::job)?;
    let obj = effective
        .as_object_mut()
        .expect("Settings serialize as an object");
    if let Some(fmt_val) = fields.get("format")
        && let Ok(fmt) = serde_json::from_value::<Format>(fmt_val.clone())
    {
        if fmt.audio_only() {
            let fresh_audio = serde_json::to_value(Settings {
                format: fmt,
                ..Settings::new(Mode::Audio)
            })
            .map_err(Failure::job)?;
            if let Some(audio_obj) = fresh_audio.as_object() {
                for k in [
                    "max_width",
                    "max_height",
                    "fps",
                    "crop",
                    "auto_crop",
                    "aspect_ratio",
                    "rotation",
                    "flip_h",
                    "flip_v",
                    "deinterlace",
                    "denoise",
                    "sharpen",
                    "deband",
                    "grayscale",
                    "brightness",
                    "contrast",
                    "saturation",
                    "blur_region",
                    "video_fade_in",
                    "video_fade_out",
                    "subtitles",
                    "subtitle_burn_in",
                    "subtitle_embed_path",
                    "watermark_path",
                    "text_watermark",
                    "stream_copy",
                    "two_pass",
                    "image_target_kib",
                ] {
                    if !fields.contains_key(k)
                        && let Some(v) = audio_obj.get(k)
                    {
                        obj.insert(k.to_owned(), v.clone());
                    }
                }
            }
            if !fields.contains_key("goal") {
                obj.insert("goal".into(), Value::from("audio_bitrate"));
            }
            if !fields.contains_key("audio") {
                obj.insert("audio".into(), Value::from("transcode"));
            }
        } else if fmt == Format::Gif {
            obj.insert("stream_copy".into(), Value::Bool(false));
            obj.insert("two_pass".into(), Value::Bool(false));
            obj.insert("image_target_kib".into(), serde_json::json!(0.0));
            if !fields.contains_key("audio") {
                obj.insert("audio".into(), Value::from("remove"));
            }
            if !fields.contains_key("goal") {
                obj.insert("goal".into(), serde_json::json!({ "quality": 23 }));
            }
        } else if fmt.mode() == Mode::Image {
            obj.insert("stream_copy".into(), Value::Bool(false));
            obj.insert("two_pass".into(), Value::Bool(false));
            if !fields.contains_key("fps") {
                obj.insert("fps".into(), serde_json::json!(0));
            }
            if !fields.contains_key("audio") {
                obj.insert("audio".into(), Value::from("remove"));
            }
            if !fields.contains_key("goal") {
                obj.insert("goal".into(), serde_json::json!({ "quality": 82 }));
            }
        } else {
            obj.insert("image_target_kib".into(), serde_json::json!(0.0));
            if !fields.contains_key("goal")
                && obj.get("goal").and_then(Value::as_str) == Some("audio_bitrate")
            {
                obj.insert("goal".into(), serde_json::json!({ "quality": 23 }));
            }
            if fmt == Format::Webm && !fields.contains_key("codec") {
                obj.insert("codec".into(), Value::from("vp9"));
            }
        }
    }
    obj.extend(fields);
    let settings: Settings = serde_json::from_value(effective).map_err(Failure::job)?;
    let format = settings.format;
    if format == Format::Webm
        && !settings.stream_copy
        && settings.codec != ffcraft_core::VideoCodec::Vp9
    {
        return Err(Failure::job("WebM video encoding requires codec vp9"));
    }
    if format.audio_only() && settings.audio != ffcraft_core::Audio::Transcode {
        return Err(Failure::job("Audio-only outputs require audio transcode"));
    }
    if (format == Format::Gif || format.mode() == Mode::Image)
        && settings.audio != ffcraft_core::Audio::Remove
    {
        return Err(Failure::job("GIF and image outputs cannot include audio"));
    }
    Ok(settings)
}

fn settings(fields: Map<String, Value>) -> Result<Settings> {
    settings_with_base(fields, None)
}

pub(crate) fn is_boolean_convert_flag(name: &str) -> bool {
    matches!(
        name,
        "--jsonl"
            | "--mute"
            | "--flip-h"
            | "--flip-v"
            | "--auto-crop"
            | "--normalize"
            | "--compress-audio"
            | "--remove-vocals"
            | "--trim-silence"
            | "--stream-copy"
            | "--two-pass"
            | "--clear-metadata"
            | "--grayscale"
            | "--ten-bit"
            | "--allow-image-resize"
            | "--no-chapters"
            | "--bt709"
            | "--webp-lossless"
            | "--vfr-cfr"
            | "--deband"
            | "--no-cover-art"
            | "--flip-normal-y"
            | "--renormalize-normal"
            | "--premultiply-alpha"
            | "--no-mipmaps"
    )
}

pub fn parse_convert_flags(
    args: &[std::ffi::OsString],
    cwd: &Path,
) -> Result<(Settings, OutputOptions)> {
    let invalid = |message: String| Failure::new("invalid_arguments", message, 2);
    let mut fields = Map::new();
    let mut output = OutputOptions::default();
    let mut preset_id: Option<String> = None;
    let mut options = args.iter();
    while let Some(flag) = options.next() {
        let name = flag.to_str().unwrap_or_default();
        // Boolean switch flags (no value argument).
        match name {
            "--jsonl" => continue,
            "--mute" => {
                fields.insert("audio".into(), Value::from("remove"));
                continue;
            }
            "--flip-h" => {
                fields.insert("flip_h".into(), Value::Bool(true));
                continue;
            }
            "--flip-v" => {
                fields.insert("flip_v".into(), Value::Bool(true));
                continue;
            }
            "--auto-crop" => {
                fields.insert("auto_crop".into(), Value::Bool(true));
                continue;
            }
            "--normalize" => {
                fields.insert("audio_normalize".into(), Value::Bool(true));
                continue;
            }
            "--compress-audio" => {
                fields.insert("audio_compress".into(), Value::Bool(true));
                continue;
            }
            "--remove-vocals" => {
                fields.insert("audio_remove_vocals".into(), Value::Bool(true));
                continue;
            }
            "--trim-silence" => {
                fields.insert("audio_trim_silence".into(), Value::Bool(true));
                continue;
            }
            "--stream-copy" => {
                fields.insert("stream_copy".into(), Value::Bool(true));
                continue;
            }
            "--two-pass" => {
                fields.insert("two_pass".into(), Value::Bool(true));
                continue;
            }
            "--clear-metadata" => {
                fields.insert("clear_metadata".into(), Value::Bool(true));
                continue;
            }
            "--grayscale" => {
                fields.insert("grayscale".into(), Value::Bool(true));
                continue;
            }
            "--ten-bit" => {
                fields.insert("ten_bit".into(), Value::Bool(true));
                continue;
            }
            "--allow-image-resize" => {
                fields.insert("allow_image_resize".into(), Value::Bool(true));
                continue;
            }
            "--no-chapters" => {
                fields.insert("keep_chapters".into(), Value::Bool(false));
                continue;
            }
            "--bt709" => {
                fields.insert("colorspace_bt709".into(), Value::Bool(true));
                continue;
            }
            "--webp-lossless" => {
                fields.insert("webp_lossless".into(), Value::Bool(true));
                continue;
            }
            "--vfr-cfr" => {
                fields.insert("vfr_to_cfr".into(), Value::Bool(true));
                continue;
            }
            "--deband" => {
                fields.insert("deband".into(), Value::Bool(true));
                continue;
            }
            "--no-cover-art" => {
                fields.insert("preserve_cover_art".into(), Value::Bool(false));
                continue;
            }
            "--flip-normal-y" | "--renormalize-normal" | "--premultiply-alpha" => {
                let tex_obj = fields
                    .entry("texture")
                    .or_insert_with(|| serde_json::json!({}));
                let Some(map) = tex_obj.as_object_mut() else {
                    return Err(invalid("Invalid texture options object".into()));
                };
                let key = match name {
                    "--flip-normal-y" => "flip_normal_y",
                    "--renormalize-normal" => "renormalize_normal",
                    "--premultiply-alpha" => "premultiply_alpha",
                    _ => unreachable!(),
                };
                map.insert(key.into(), Value::Bool(true));
                continue;
            }
            "--no-mipmaps" => {
                let gpu_obj = fields
                    .entry("gpu_texture")
                    .or_insert_with(|| serde_json::json!({}));
                let Some(map) = gpu_obj.as_object_mut() else {
                    return Err(invalid("Invalid gpu_texture options object".into()));
                };
                map.insert("generate_mipmaps".into(), Value::Bool(false));
                continue;
            }
            _ => {}
        }
        let value = options
            .next()
            .filter(|v| {
                !v.is_empty()
                    && (name == "--audio-delay-ms"
                        || name == "--gain-db"
                        || name == "--brightness"
                        || !v.to_string_lossy().starts_with("--"))
            })
            .ok_or_else(|| invalid(format!("Missing value for {}", flag.to_string_lossy())))?;
        if name == "--out-dir" {
            if output.directory.replace(cwd.join(value)).is_some() {
                return Err(invalid("Repeated --out-dir".into()));
            }
            continue;
        }
        let text = value
            .to_str()
            .ok_or_else(|| invalid(format!("Invalid value for {name}")))?;
        if name == "--pattern" {
            output.pattern = text.to_owned();
            continue;
        }
        if name == "--preset" {
            preset_id = Some(text.to_owned());
            continue;
        }
        let (field, setting) = match name {
            "--format" => ("format", Value::from(text)),
            "--codec" => ("codec", Value::from(text)),
            "--hw" | "--hw-accel" => {
                let mapped = match text {
                    "mf" => "media_foundation",
                    other => other,
                };
                ("hw_accel", Value::from(mapped))
            }
            "--audio" => ("audio", Value::from(text)),
            "--aspect" => ("aspect_ratio", Value::from(text)),
            "--aspect-mode" => ("aspect_fit_mode", Value::from(text)),
            "--alpha-split" => ("alpha_split", Value::from(text)),
            "--hdr-tonemap" => ("hdr_tonemap", Value::from(text)),
            "--look" => ("builtin_look", Value::from(text)),
            "--lut" => (
                "lut_path",
                Value::from(cwd.join(text).to_string_lossy().into_owned()),
            ),
            "--deinterlace" => ("deinterlace", Value::from(text)),
            "--denoise" => ("denoise", Value::from(text)),
            "--sharpen" => ("sharpen", Value::from(text)),
            "--crop" => {
                let parts: std::result::Result<Vec<u32>, _> =
                    text.split(',').map(|s| s.trim().parse::<u32>()).collect();
                let Ok(vals) = parts else {
                    return Err(invalid(
                        "Invalid --crop (expected top,bottom,left,right)".into(),
                    ));
                };
                if vals.len() != 4 {
                    return Err(invalid(
                        "Invalid --crop (expected top,bottom,left,right)".into(),
                    ));
                }
                (
                    "crop",
                    serde_json::json!({
                        "top": vals[0],
                        "bottom": vals[1],
                        "left": vals[2],
                        "right": vals[3],
                    }),
                )
            }
            "--pot-align" | "--alpha-bleed" => {
                let tex_obj = fields
                    .entry("texture")
                    .or_insert_with(|| serde_json::json!({}));
                let Some(map) = tex_obj.as_object_mut() else {
                    return Err(invalid("Invalid texture options object".into()));
                };
                if name == "--pot-align" {
                    map.insert("pot_align".into(), Value::from(text));
                } else {
                    let px = text
                        .parse::<u8>()
                        .map_err(|_| invalid("Invalid --alpha-bleed".into()))?;
                    map.insert("alpha_dilation_px".into(), serde_json::json!(px));
                }
                continue;
            }
            "--gpu-compression" => {
                let gpu_obj = fields
                    .entry("gpu_texture")
                    .or_insert_with(|| serde_json::json!({}));
                let Some(map) = gpu_obj.as_object_mut() else {
                    return Err(invalid("Invalid gpu_texture options object".into()));
                };
                map.insert("compression".into(), Value::from(text));
                continue;
            }
            "--rotate" => {
                let mapped = match text {
                    "90" => "rotate90",
                    "180" => "rotate180",
                    "270" => "rotate270",
                    "0" | "none" => "none",
                    other => other,
                };
                ("rotation", Value::from(mapped))
            }
            "--subtitle" => (
                "subtitle_burn_in",
                Value::from(cwd.join(text).to_string_lossy().into_owned()),
            ),
            "--embed-subtitle" => (
                "subtitle_embed_path",
                Value::from(cwd.join(text).to_string_lossy().into_owned()),
            ),
            "--watermark" => (
                "watermark_path",
                Value::from(cwd.join(text).to_string_lossy().into_owned()),
            ),
            "--text-watermark" => ("text_watermark", Value::from(text)),
            "--text-watermark-pos" => ("text_watermark_position", Value::from(text)),
            "--gif-palette" => ("gif_palette", Value::from(text)),
            "--encoder-preset" => ("encoder_preset", Value::from(text)),
            "--bg-color" => ("image_bg_color", Value::from(text)),
            "--audio-bit-depth" => {
                let mapped = match text {
                    "16" | "bit16" => "bit16",
                    "24" | "bit24" => "bit24",
                    "32" | "32f" | "float32" => "float32",
                    _ => "auto",
                };
                ("audio_bit_depth", Value::from(mapped))
            }
            "--icon-sizes" | "--icon-fit" | "--icon-radius" | "--icon-padding" => {
                let icon_obj = fields
                    .entry("icon")
                    .or_insert_with(|| serde_json::json!({}));
                let Some(map) = icon_obj.as_object_mut() else {
                    return Err(invalid("Invalid icon options object".into()));
                };
                match name {
                    "--icon-sizes" => {
                        let sizes: std::result::Result<Vec<u32>, _> = text
                            .split(',')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::parse::<u32>)
                            .collect();
                        let sizes =
                            sizes.map_err(|_| invalid("Invalid --icon-sizes list".into()))?;
                        map.insert("sizes".into(), serde_json::json!(sizes));
                    }
                    "--icon-fit" => {
                        map.insert("fit".into(), Value::from(text));
                    }
                    "--icon-radius" => {
                        let v = text
                            .parse::<u8>()
                            .map_err(|_| invalid("Invalid --icon-radius".into()))?;
                        map.insert("corner_radius_percent".into(), serde_json::json!(v));
                    }
                    "--icon-padding" => {
                        let v = text
                            .parse::<u8>()
                            .map_err(|_| invalid("Invalid --icon-padding".into()))?;
                        map.insert("padding_percent".into(), serde_json::json!(v));
                    }
                    _ => unreachable!(),
                }
                continue;
            }
            "--start" => {
                let secs = ffcraft_core::parse_timestamp(text).map_err(invalid)?;
                ("trim_start", serde_json::json!(secs))
            }
            "--end" => {
                let secs = ffcraft_core::parse_timestamp(text).map_err(invalid)?;
                ("trim_end", serde_json::json!(secs))
            }
            "--audio-kbps" | "--quality" | "--bitrate" | "--target-mib" | "--source-percent"
            | "--png-level" | "--image-target-kib" | "--max-width" | "--max-height" | "--fps"
            | "--speed" | "--fade-in" | "--fade-out" | "--audio-fade-in" | "--audio-fade-out"
            | "--gain-db" | "--audio-delay-ms" | "--highpass" | "--brightness" | "--contrast"
            | "--saturation" => {
                let number = text
                    .parse::<serde_json::Number>()
                    .map_err(|_| invalid(format!("Invalid number for {name}")))?;
                match name {
                    "--quality" => ("goal", serde_json::json!({"quality":number})),
                    "--bitrate" => ("goal", serde_json::json!({"bitrate":number})),
                    "--target-mib" => ("goal", serde_json::json!({"target_mib":number})),
                    "--source-percent" => ("goal", serde_json::json!({"source_percent":number})),
                    "--png-level" => ("png_level", Value::Number(number)),
                    "--image-target-kib" => ("image_target_kib", Value::Number(number)),
                    "--audio-kbps" => ("audio_kbps", Value::Number(number)),
                    "--max-width" => ("max_width", Value::Number(number)),
                    "--max-height" => ("max_height", Value::Number(number)),
                    "--fps" => ("fps", Value::Number(number)),
                    "--speed" => ("speed", Value::Number(number)),
                    "--fade-in" => ("video_fade_in", Value::Number(number)),
                    "--fade-out" => ("video_fade_out", Value::Number(number)),
                    "--audio-fade-in" => ("audio_fade_in", Value::Number(number)),
                    "--audio-fade-out" => ("audio_fade_out", Value::Number(number)),
                    "--gain-db" => ("audio_gain_db", Value::Number(number)),
                    "--audio-delay-ms" => ("audio_delay_ms", Value::Number(number)),
                    "--highpass" => ("audio_highpass_hz", Value::Number(number)),
                    "--brightness" => ("brightness", Value::Number(number)),
                    "--contrast" => ("contrast", Value::Number(number)),
                    "--saturation" => ("saturation", Value::Number(number)),
                    _ => unreachable!(),
                }
            }
            _ => {
                return Err(invalid(format!(
                    "Unknown option {}",
                    flag.to_string_lossy()
                )));
            }
        };
        if fields.insert(field.into(), setting).is_some() {
            return Err(invalid(format!("Multiple values for {field}")));
        }
    }
    let settings =
        settings_with_base(fields, preset_id.as_deref()).map_err(|error| invalid(error.message))?;
    settings.validate().map_err(invalid)?;
    Ok((settings, output))
}

pub fn single(input: &Path, args: &[std::ffi::OsString]) -> Result<(Vec<Request>, OutputOptions)> {
    let invalid = |message: String| Failure::new("invalid_arguments", message, 2);
    if input.as_os_str().is_empty() {
        return Err(invalid("Missing input path".into()));
    }
    let cwd = std::env::current_dir().map_err(Failure::job)?;
    let (settings, output) = parse_convert_flags(args, &cwd)?;
    Ok((
        vec![Request {
            id: 1,
            input: cwd.join(input),
            settings,
        }],
        output,
    ))
}

pub fn load(path: &Path) -> Result<(Vec<Request>, OutputOptions)> {
    let bytes = fs::read(path).map_err(Failure::job)?;
    let job: Job =
        serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
            .map_err(Failure::job)?;
    if job.version != 1 || job.files.is_empty() {
        return Err(Failure::job(
            "Expected version 1 and a non-empty files array",
        ));
    }
    let absolute = std::path::absolute(path).map_err(Failure::job)?;
    let base = absolute
        .parent()
        .ok_or_else(|| Failure::job("Missing job directory"))?;
    let mut requests = Vec::with_capacity(job.files.len());
    for (index, item) in job.files.into_iter().enumerate() {
        if item.input.as_os_str().is_empty() {
            return Err(Failure::job("Empty input path"));
        }
        requests.push(Request {
            id: index as u64 + 1,
            input: base.join(item.input),
            settings: settings(item.settings)?,
        });
    }
    let options = OutputOptions {
        directory: job.output.directory.map(|p| base.join(p)),
        pattern: job
            .output
            .pattern
            .unwrap_or_else(|| OutputOptions::default().pattern),
    };
    Ok((requests, options))
}
