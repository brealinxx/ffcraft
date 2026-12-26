use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use ffcraft_core::{self as core, Cancellation, Format, Mode, Settings, SplitMode, libff};
use serde_json::{Map, Value, json};

use crate::{Failure, Result, emit, engine_ops, job};

fn invalid(msg: impl Into<String>) -> Failure {
    Failure::new("invalid_arguments", msg.into(), 2)
}

fn processing_err(msg: impl Into<String>, cancel: &Cancellation) -> Failure {
    if cancel.is_cancelled() {
        Failure::new("cancelled", msg.into(), 130)
    } else {
        Failure::new("processing_failed", msg.into(), 1)
    }
}

fn parse_range_list(raw: &str) -> Result<Vec<(f64, f64)>> {
    let mut out = Vec::new();
    for part in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let (a, b) = part
            .split_once('-')
            .ok_or_else(|| invalid(format!("Expected start-end range, got: {part}")))?;
        let start = core::parse_timestamp(a).map_err(invalid)?;
        let end = core::parse_timestamp(b).map_err(invalid)?;
        out.push((start, end));
    }
    if out.is_empty() {
        return Err(invalid("Expected at least one start-end range"));
    }
    Ok(out)
}

fn resolve_path(cwd: &Path, raw: &OsString) -> PathBuf {
    let p = PathBuf::from(raw);
    if p.is_absolute() { p } else { cwd.join(p) }
}

fn infer_settings_for_path(path: &Path, explicit_format: Option<Format>) -> Settings {
    let format = explicit_format
        .or_else(|| {
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .map(str::to_ascii_lowercase)?;
            serde_json::from_value::<Format>(Value::from(ext)).ok()
        })
        .unwrap_or(Format::Mp4);
    let mode = if format.audio_only() {
        Mode::Audio
    } else {
        format.mode()
    };
    let mut s = Settings {
        format,
        ..Settings::new(mode)
    };
    if format == Format::Webm {
        s.codec = core::VideoCodec::Vp9;
    }
    if format == Format::Gif || mode == Mode::Image {
        s.audio = core::Audio::Remove;
    }
    s
}

pub fn run_subcommand(
    command: &str,
    rest: &[OsString],
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<u8> {
    let cwd = std::env::current_dir().map_err(Failure::job)?;
    match command {
        "presets" => cmd_presets(rest),
        "concat" => cmd_concat(rest, &cwd, engine, cancel),
        "split" => cmd_split(rest, &cwd, engine, cancel),
        "frames" => cmd_frames(rest, &cwd, engine, cancel),
        "cover-video" => cmd_cover_video(rest, &cwd, engine, cancel),
        "slideshow" => cmd_slideshow(rest, &cwd, engine, cancel),
        "contact-sheet" => cmd_contact_sheet(rest, &cwd, engine, cancel),
        "cut" => cmd_cut(rest, &cwd, engine, cancel),
        "reverse" => cmd_reverse(rest, &cwd, engine, cancel),
        "stack" => cmd_stack(rest, &cwd, engine, cancel),
        "extract-subtitle" => cmd_extract_subtitle(rest, &cwd, engine, cancel),
        "analyze" => cmd_analyze(rest, &cwd, engine, cancel),
        "handoff" => cmd_handoff(rest, &cwd),
        "pdf" => cmd_pdf(rest, &cwd, engine, cancel),
        "metadata" => cmd_metadata(rest, &cwd, engine, cancel),
        _ => Err(invalid(format!("Unknown command: {command}"))),
    }
}

fn cmd_presets(rest: &[OsString]) -> Result<u8> {
    let mut mode = None;
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].to_str().unwrap_or_default();
        match arg {
            "--json" => {}
            "--mode" => {
                i += 1;
                let v = rest
                    .get(i)
                    .and_then(|s| s.to_str())
                    .ok_or_else(|| invalid("Missing value for --mode"))?;
                mode = Some(match v {
                    "media" => Mode::Media,
                    "audio" => Mode::Audio,
                    "image" => Mode::Image,
                    "pdf" => Mode::Pdf,
                    _ => return Err(invalid(format!("Invalid --mode: {v}"))),
                });
            }
            _ => return Err(invalid(format!("Unknown option: {arg}"))),
        }
        i += 1;
    }
    let mut payload = engine_ops::all_presets_json(mode);
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("version".into(), json!(1));
    }
    emit(payload)?;
    Ok(0)
}

fn cmd_concat(
    rest: &[OsString],
    cwd: &Path,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<u8> {
    let mut inputs = Vec::new();
    let mut output: Option<PathBuf> = None;
    let mut width = None;
    let mut height = None;
    let mut fps = None;
    let mut format = Format::Mp4;
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].to_str().unwrap_or_default();
        match arg {
            "--output" | "-o" => {
                i += 1;
                output = Some(resolve_path(
                    cwd,
                    rest.get(i).ok_or_else(|| invalid("Missing --output"))?,
                ));
            }
            "--format" => {
                i += 1;
                let s = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .ok_or_else(|| invalid("Missing --format"))?;
                format = serde_json::from_value(Value::from(s)).map_err(Failure::job)?;
            }
            "--max-width" | "--width" => {
                i += 1;
                width = Some(
                    rest.get(i)
                        .and_then(|v| v.to_str())
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| invalid("Invalid width"))?,
                );
            }
            "--max-height" | "--height" => {
                i += 1;
                height = Some(
                    rest.get(i)
                        .and_then(|v| v.to_str())
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| invalid("Invalid height"))?,
                );
            }
            "--fps" => {
                i += 1;
                fps = Some(
                    rest.get(i)
                        .and_then(|v| v.to_str())
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| invalid("Invalid --fps"))?,
                );
            }
            _ if arg.starts_with("--") => return Err(invalid(format!("Unknown option: {arg}"))),
            _ => inputs.push(resolve_path(cwd, &rest[i])),
        }
        i += 1;
    }
    let output = output.ok_or_else(|| invalid("`concat` requires --output <path>"))?;
    let mode = if format.audio_only() {
        Mode::Audio
    } else {
        Mode::Media
    };
    let settings = Settings {
        format,
        ..Settings::new(mode)
    };
    let res = core::concat_files(
        engine, &inputs, &output, &settings, width, height, fps, cancel,
    )
    .map_err(|e| processing_err(e, cancel))?;
    emit(json!({"version": 1, "ok": true, "command": "concat", "result": res}))?;
    Ok(0)
}

fn cmd_split(
    rest: &[OsString],
    cwd: &Path,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<u8> {
    let input = resolve_path(cwd, rest.first().ok_or_else(|| invalid("Missing input"))?);
    let mut out_dir: Option<PathBuf> = None;
    let mut seg_sec: Option<f64> = None;
    let mut max_mib: Option<f64> = None;
    let mut prefix: Option<String> = None;
    let mut i = 1;
    while i < rest.len() {
        let arg = rest[i].to_str().unwrap_or_default();
        match arg {
            "--out-dir" => {
                i += 1;
                out_dir = Some(resolve_path(
                    cwd,
                    rest.get(i).ok_or_else(|| invalid("Missing --out-dir"))?,
                ));
            }
            "--segment-seconds" => {
                i += 1;
                seg_sec = Some(
                    rest.get(i)
                        .and_then(|v| v.to_str())
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| invalid("Invalid --segment-seconds"))?,
                );
            }
            "--max-mib" => {
                i += 1;
                max_mib = Some(
                    rest.get(i)
                        .and_then(|v| v.to_str())
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| invalid("Invalid --max-mib"))?,
                );
            }
            "--prefix" => {
                i += 1;
                prefix = Some(
                    rest.get(i)
                        .and_then(|v| v.to_str())
                        .ok_or_else(|| invalid("Missing --prefix"))?
                        .to_owned(),
                );
            }
            _ => return Err(invalid(format!("Unknown option: {arg}"))),
        }
        i += 1;
    }
    let mode = if let Some(s) = seg_sec {
        SplitMode::SegmentSeconds(s)
    } else if let Some(m) = max_mib {
        SplitMode::MaxMib(m)
    } else {
        return Err(invalid(
            "`split` requires --segment-seconds N or --max-mib N",
        ));
    };
    let out_dir = out_dir.unwrap_or_else(|| {
        input
            .parent()
            .unwrap_or(Path::new("."))
            .join("FFCraft-split")
    });
    let settings = infer_settings_for_path(&input, None);
    let parts = core::split_media(
        engine,
        &input,
        &out_dir,
        prefix.as_deref(),
        mode,
        &settings,
        cancel,
    )
    .map_err(|e| processing_err(e, cancel))?;
    emit(json!({"version": 1, "ok": true, "command": "split", "parts": parts}))?;
    Ok(0)
}

fn cmd_frames(
    rest: &[OsString],
    cwd: &Path,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<u8> {
    let input = resolve_path(cwd, rest.first().ok_or_else(|| invalid("Missing input"))?);
    let mut out_dir: Option<PathBuf> = None;
    let mut format = Format::Png;
    let mut quality: u8 = 90;
    let mut count: Option<u32> = None;
    let mut interval: Option<f64> = None;
    let mut timestamps: Vec<f64> = Vec::new();
    let mut prefix: Option<String> = None;
    let mut i = 1;
    while i < rest.len() {
        let arg = rest[i].to_str().unwrap_or_default();
        match arg {
            "--out-dir" => {
                i += 1;
                out_dir = Some(resolve_path(
                    cwd,
                    rest.get(i).ok_or_else(|| invalid("Missing --out-dir"))?,
                ));
            }
            "--format" => {
                i += 1;
                let s = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .ok_or_else(|| invalid("Missing --format"))?;
                format = match s {
                    "png" => Format::Png,
                    "jpg" | "jpeg" => Format::Jpeg,
                    "webp" => Format::Webp,
                    _ => return Err(invalid(format!("Invalid --format for frames: {s}"))),
                };
            }
            "--quality" => {
                i += 1;
                quality = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| invalid("Invalid --quality"))?;
            }
            "--count" => {
                i += 1;
                count = Some(
                    rest.get(i)
                        .and_then(|v| v.to_str())
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| invalid("Invalid --count"))?,
                );
            }
            "--interval" => {
                i += 1;
                interval = Some(
                    rest.get(i)
                        .and_then(|v| v.to_str())
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| invalid("Invalid --interval"))?,
                );
            }
            "--timestamps" => {
                i += 1;
                let raw = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .ok_or_else(|| invalid("Missing --timestamps"))?;
                for part in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    timestamps.push(core::parse_timestamp(part).map_err(invalid)?);
                }
            }
            "--prefix" => {
                i += 1;
                prefix = Some(
                    rest.get(i)
                        .and_then(|v| v.to_str())
                        .ok_or_else(|| invalid("Missing --prefix"))?
                        .to_owned(),
                );
            }
            _ => return Err(invalid(format!("Unknown option: {arg}"))),
        }
        i += 1;
    }
    let out_dir = out_dir.unwrap_or_else(|| {
        input
            .parent()
            .unwrap_or(Path::new("."))
            .join("FFCraft-frames")
    });
    let frames = core::extract_frames(
        engine, &input, &out_dir, format, quality, None, None, timestamps, interval, count, prefix,
        cancel,
    )
    .map_err(|e| processing_err(e, cancel))?;
    emit(json!({"version": 1, "ok": true, "command": "frames", "frames": frames}))?;
    Ok(0)
}

fn cmd_cover_video(
    rest: &[OsString],
    cwd: &Path,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<u8> {
    let mut image = None;
    let mut audio = None;
    let mut output = None;
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].to_str().unwrap_or_default();
        match arg {
            "--image" => {
                i += 1;
                image = Some(resolve_path(
                    cwd,
                    rest.get(i).ok_or_else(|| invalid("Missing --image"))?,
                ));
            }
            "--audio" => {
                i += 1;
                audio = Some(resolve_path(
                    cwd,
                    rest.get(i).ok_or_else(|| invalid("Missing --audio"))?,
                ));
            }
            "--output" | "-o" => {
                i += 1;
                output = Some(resolve_path(
                    cwd,
                    rest.get(i).ok_or_else(|| invalid("Missing --output"))?,
                ));
            }
            _ => return Err(invalid(format!("Unknown option: {arg}"))),
        }
        i += 1;
    }
    let image = image.ok_or_else(|| invalid("`cover-video` requires --image <path>"))?;
    let audio = audio.ok_or_else(|| invalid("`cover-video` requires --audio <path>"))?;
    let output = output.ok_or_else(|| invalid("`cover-video` requires --output <path>"))?;
    let settings = infer_settings_for_path(&output, None);
    let res = core::image_audio_to_video(engine, &image, &audio, &output, &settings, cancel)
        .map_err(|e| processing_err(e, cancel))?;
    emit(json!({"version": 1, "ok": true, "command": "cover-video", "result": res}))?;
    Ok(0)
}

fn cmd_slideshow(
    rest: &[OsString],
    cwd: &Path,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<u8> {
    let mut images = Vec::new();
    let mut output = None;
    let mut audio = None;
    let mut seconds = 3.0_f64;
    let mut fade = 0.4_f64;
    let mut fps = 30_u32;
    let mut fit = core::AspectFitMode::PadBlur;
    let mut settings = Settings::new(Mode::Media);
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].to_str().unwrap_or_default();
        match arg {
            "--output" | "-o" => {
                i += 1;
                output = Some(resolve_path(
                    cwd,
                    rest.get(i).ok_or_else(|| invalid("Missing --output"))?,
                ));
            }
            "--audio" => {
                i += 1;
                audio = Some(resolve_path(
                    cwd,
                    rest.get(i).ok_or_else(|| invalid("Missing --audio"))?,
                ));
            }
            "--seconds" => {
                i += 1;
                seconds = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| invalid("Invalid --seconds"))?;
            }
            "--fade" => {
                i += 1;
                fade = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| invalid("Invalid --fade"))?;
            }
            "--fps" => {
                i += 1;
                fps = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| invalid("Invalid --fps"))?;
            }
            "--aspect" => {
                i += 1;
                let s = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .ok_or_else(|| invalid("Missing --aspect"))?;
                settings.aspect_ratio =
                    serde_json::from_value(Value::from(s)).map_err(Failure::job)?;
            }
            "--fit" => {
                i += 1;
                let s = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .ok_or_else(|| invalid("Missing --fit"))?;
                fit = serde_json::from_value(Value::from(s)).map_err(Failure::job)?;
            }
            _ if arg.starts_with("--") => return Err(invalid(format!("Unknown option: {arg}"))),
            _ => images.push(resolve_path(cwd, &rest[i])),
        }
        i += 1;
    }
    let output = output.ok_or_else(|| invalid("`slideshow` requires --output <path>"))?;
    let res = core::images_to_video(
        engine, &images, &output, &settings, seconds, fade, None, None, fps, fit, audio, 0.0, true,
        cancel,
    )
    .map_err(|e| processing_err(e, cancel))?;
    emit(json!({"version": 1, "ok": true, "command": "slideshow", "result": res}))?;
    Ok(0)
}

fn cmd_contact_sheet(
    rest: &[OsString],
    cwd: &Path,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<u8> {
    let input = resolve_path(cwd, rest.first().ok_or_else(|| invalid("Missing input"))?);
    let mut output = None;
    let mut cols = 3_u32;
    let mut rows = 3_u32;
    let mut tile_width = 320_u32;
    let mut padding = 8_u32;
    let mut format = Format::Jpeg;
    let mut quality = 88_u8;
    let mut i = 1;
    while i < rest.len() {
        let arg = rest[i].to_str().unwrap_or_default();
        match arg {
            "--output" | "-o" => {
                i += 1;
                output = Some(resolve_path(
                    cwd,
                    rest.get(i).ok_or_else(|| invalid("Missing --output"))?,
                ));
            }
            "--cols" => {
                i += 1;
                cols = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| invalid("Invalid --cols"))?;
            }
            "--rows" => {
                i += 1;
                rows = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| invalid("Invalid --rows"))?;
            }
            "--tile-width" => {
                i += 1;
                tile_width = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| invalid("Invalid --tile-width"))?;
            }
            "--padding" => {
                i += 1;
                padding = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| invalid("Invalid --padding"))?;
            }
            "--format" => {
                i += 1;
                let s = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .ok_or_else(|| invalid("Missing --format"))?;
                format = match s {
                    "jpg" | "jpeg" => Format::Jpeg,
                    "png" => Format::Png,
                    "webp" => Format::Webp,
                    _ => return Err(invalid(format!("Invalid --format for contact-sheet: {s}"))),
                };
            }
            "--quality" => {
                i += 1;
                quality = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| invalid("Invalid --quality"))?;
            }
            _ => return Err(invalid(format!("Unknown option: {arg}"))),
        }
        i += 1;
    }
    let output = output.ok_or_else(|| invalid("`contact-sheet` requires --output <path>"))?;
    let res = core::contact_sheet(
        engine, &input, &output, cols, rows, tile_width, padding, format, quality, cancel,
    )
    .map_err(|e| processing_err(e, cancel))?;
    emit(json!({"version": 1, "ok": true, "command": "contact-sheet", "result": res}))?;
    Ok(0)
}

fn cmd_cut(
    rest: &[OsString],
    cwd: &Path,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<u8> {
    let input = resolve_path(cwd, rest.first().ok_or_else(|| invalid("Missing input"))?);
    let mut output = None;
    let mut keep = Vec::new();
    let mut remove = Vec::new();
    let mut i = 1;
    while i < rest.len() {
        let arg = rest[i].to_str().unwrap_or_default();
        match arg {
            "--output" | "-o" => {
                i += 1;
                output = Some(resolve_path(
                    cwd,
                    rest.get(i).ok_or_else(|| invalid("Missing --output"))?,
                ));
            }
            "--keep" => {
                i += 1;
                let s = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .ok_or_else(|| invalid("Missing --keep"))?;
                keep = parse_range_list(s)?;
            }
            "--remove" => {
                i += 1;
                let s = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .ok_or_else(|| invalid("Missing --remove"))?;
                remove = parse_range_list(s)?;
            }
            _ => return Err(invalid(format!("Unknown option: {arg}"))),
        }
        i += 1;
    }
    let output = output.ok_or_else(|| invalid("`cut` requires --output <path>"))?;
    let settings = infer_settings_for_path(&output, None);
    let res = core::trim_segments(engine, &input, &output, keep, remove, &settings, cancel)
        .map_err(|e| processing_err(e, cancel))?;
    emit(json!({"version": 1, "ok": true, "command": "cut", "result": res}))?;
    Ok(0)
}

fn cmd_reverse(
    rest: &[OsString],
    cwd: &Path,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<u8> {
    let input = resolve_path(cwd, rest.first().ok_or_else(|| invalid("Missing input"))?);
    let mut output = None;
    let mut settings = Settings::new(Mode::Media);
    let mut max_dur = 120.0_f64;
    let mut i = 1;
    while i < rest.len() {
        let arg = rest[i].to_str().unwrap_or_default();
        match arg {
            "--output" | "-o" => {
                i += 1;
                output = Some(resolve_path(
                    cwd,
                    rest.get(i).ok_or_else(|| invalid("Missing --output"))?,
                ));
            }
            "--start" => {
                i += 1;
                let s = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .ok_or_else(|| invalid("Missing --start"))?;
                settings.trim_start = core::parse_timestamp(s).map_err(invalid)?;
            }
            "--end" => {
                i += 1;
                let s = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .ok_or_else(|| invalid("Missing --end"))?;
                settings.trim_end = Some(core::parse_timestamp(s).map_err(invalid)?);
            }
            "--max-duration" => {
                i += 1;
                max_dur = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| invalid("Invalid --max-duration"))?;
            }
            _ => return Err(invalid(format!("Unknown option: {arg}"))),
        }
        i += 1;
    }
    let output = output.ok_or_else(|| invalid("`reverse` requires --output <path>"))?;
    let mut final_settings = infer_settings_for_path(&output, None);
    final_settings.trim_start = settings.trim_start;
    final_settings.trim_end = settings.trim_end;
    let res = core::reverse_media(engine, &input, &output, &final_settings, max_dur, cancel)
        .map_err(|e| processing_err(e, cancel))?;
    emit(json!({"version": 1, "ok": true, "command": "reverse", "result": res}))?;
    Ok(0)
}

fn cmd_stack(
    rest: &[OsString],
    cwd: &Path,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<u8> {
    if rest.len() < 2 {
        return Err(invalid(
            "`stack` requires 2 input paths and --output <path>",
        ));
    }
    let first = resolve_path(cwd, &rest[0]);
    let second = resolve_path(cwd, &rest[1]);
    let mut output = None;
    let mut direction = libff::StackDirection::Horizontal;
    let mut audio_source = libff::StackAudioSource::First;
    let mut target_size = None;
    let mut fps = None;
    let mut i = 2;
    while i < rest.len() {
        let arg = rest[i].to_str().unwrap_or_default();
        match arg {
            "--output" | "-o" => {
                i += 1;
                output = Some(resolve_path(
                    cwd,
                    rest.get(i).ok_or_else(|| invalid("Missing --output"))?,
                ));
            }
            "--direction" => {
                i += 1;
                let s = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .ok_or_else(|| invalid("Missing --direction"))?;
                direction = match s {
                    "horizontal" | "hstack" => libff::StackDirection::Horizontal,
                    "vertical" | "vstack" => libff::StackDirection::Vertical,
                    _ => return Err(invalid(format!("Invalid --direction: {s}"))),
                };
            }
            "--audio" => {
                i += 1;
                let s = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .ok_or_else(|| invalid("Missing --audio"))?;
                audio_source = match s {
                    "first" => libff::StackAudioSource::First,
                    "second" => libff::StackAudioSource::Second,
                    "mix" => libff::StackAudioSource::Mix,
                    "remove" | "mute" => libff::StackAudioSource::Remove,
                    _ => return Err(invalid(format!("Invalid --audio for stack: {s}"))),
                };
            }
            "--size" => {
                i += 1;
                target_size = Some(
                    rest.get(i)
                        .and_then(|v| v.to_str())
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| invalid("Invalid --size"))?,
                );
            }
            "--fps" => {
                i += 1;
                fps = Some(
                    rest.get(i)
                        .and_then(|v| v.to_str())
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| invalid("Invalid --fps"))?,
                );
            }
            _ => return Err(invalid(format!("Unknown option: {arg}"))),
        }
        i += 1;
    }
    let output = output.ok_or_else(|| invalid("`stack` requires --output <path>"))?;
    let settings = infer_settings_for_path(&output, None);
    let res = core::stack_videos(
        engine,
        &first,
        &second,
        &output,
        direction,
        target_size,
        fps,
        audio_source,
        &settings,
        cancel,
    )
    .map_err(|e| processing_err(e, cancel))?;
    emit(json!({"version": 1, "ok": true, "command": "stack", "result": res}))?;
    Ok(0)
}

fn cmd_extract_subtitle(
    rest: &[OsString],
    cwd: &Path,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<u8> {
    let input = resolve_path(cwd, rest.first().ok_or_else(|| invalid("Missing input"))?);
    let mut output = None;
    let mut stream_index = 0usize;
    let mut format = libff::ExtractSubtitleFormat::Srt;
    let mut i = 1;
    while i < rest.len() {
        let arg = rest[i].to_str().unwrap_or_default();
        match arg {
            "--output" | "-o" => {
                i += 1;
                output = Some(resolve_path(
                    cwd,
                    rest.get(i).ok_or_else(|| invalid("Missing --output"))?,
                ));
            }
            "--stream" => {
                i += 1;
                stream_index = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| invalid("Invalid --stream"))?;
            }
            "--format" => {
                i += 1;
                let s = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .ok_or_else(|| invalid("Missing --format"))?;
                format = match s {
                    "srt" => libff::ExtractSubtitleFormat::Srt,
                    "ass" | "ssa" => libff::ExtractSubtitleFormat::Ass,
                    "vtt" | "webvtt" => libff::ExtractSubtitleFormat::Webvtt,
                    _ => return Err(invalid(format!("Invalid subtitle --format: {s}"))),
                };
            }
            _ => return Err(invalid(format!("Unknown option: {arg}"))),
        }
        i += 1;
    }
    let output = output.ok_or_else(|| invalid("`extract-subtitle` requires --output <path>"))?;
    let res = core::extract_subtitle(engine, &input, &output, stream_index, format, cancel)
        .map_err(|e| processing_err(e, cancel))?;
    emit(json!({"version": 1, "ok": true, "command": "extract-subtitle", "result": res}))?;
    Ok(0)
}

fn cmd_analyze(
    rest: &[OsString],
    cwd: &Path,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<u8> {
    let input = resolve_path(cwd, rest.first().ok_or_else(|| invalid("Missing input"))?);
    let mut want_crop = false;
    let mut want_audio = false;
    let mut want_silence = false;
    let mut thresh = -38.0_f32;
    let mut min_sil = 0.6_f64;
    let mut i = 1;
    while i < rest.len() {
        let arg = rest[i].to_str().unwrap_or_default();
        match arg {
            "--json" => {}
            "--crop" => want_crop = true,
            "--audio" => want_audio = true,
            "--silence" => want_silence = true,
            "--threshold-db" => {
                i += 1;
                thresh = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| invalid("Invalid --threshold-db"))?;
            }
            "--min-silence" => {
                i += 1;
                min_sil = rest
                    .get(i)
                    .and_then(|v| v.to_str())
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| invalid("Invalid --min-silence"))?;
            }
            _ => return Err(invalid(format!("Unknown option: {arg}"))),
        }
        i += 1;
    }
    let info = core::probe_native(engine, &input, cancel).map_err(|e| processing_err(e, cancel))?;
    if !want_crop && !want_audio && !want_silence {
        want_crop = info.has_video;
        want_audio = info.has_audio;
        want_silence = info.has_audio;
    }
    let tok = cancel.libff_token();
    let mut report = Map::new();
    report.insert("version".into(), json!(1));
    report.insert("path".into(), json!(input));
    if want_crop && info.has_video {
        let crop =
            core::detect_crop(engine, &input, 0.0, &tok).map_err(|e| processing_err(e, cancel))?;
        report.insert(
            "crop_suggestion".into(),
            json!({"top": crop.top, "bottom": crop.bottom, "left": crop.left, "right": crop.right, "has_black_bars": !crop.is_empty()}),
        );
    }
    if want_audio && info.has_audio {
        let audio =
            core::analyze_audio_preview(engine, &input, &Settings::new(Mode::Audio), 64, &tok)
                .map_err(|e| processing_err(e, cancel))?;
        report.insert(
            "audio_analysis".into(),
            json!({"duration_seconds": audio.duration_seconds, "raw_peak_dbfs": audio.raw_peak_db, "raw_rms_dbfs": audio.raw_rms_db, "clipped": audio.clipped}),
        );
    }
    if want_silence && info.has_audio {
        let sil = core::detect_silence(engine, &input, thresh, min_sil, cancel)
            .map_err(|e| processing_err(e, cancel))?;
        report.insert("silence_analysis".into(), json!(sil));
    }
    emit(Value::Object(report))?;
    Ok(0)
}

fn cmd_handoff(rest: &[OsString], cwd: &Path) -> Result<u8> {
    let mut files = Vec::new();
    let mut convert_flags = Vec::new();
    let mut note = String::new();
    let mut launch_gui = true;
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].to_str().unwrap_or_default();
        if arg == "--note" {
            i += 1;
            note = rest
                .get(i)
                .and_then(|v| v.to_str())
                .ok_or_else(|| invalid("Missing --note"))?
                .to_owned();
        } else if arg == "--no-launch" {
            launch_gui = false;
        } else if arg.starts_with("--") {
            convert_flags.push(rest[i].clone());
            // Forward paired flag values when present and not a boolean switch.
            if !job::is_boolean_convert_flag(arg)
                && let Some(next) = rest.get(i + 1)
            {
                i += 1;
                convert_flags.push(next.clone());
            }
        } else {
            files.push(resolve_path(cwd, &rest[i]).to_string_lossy().into_owned());
        }
        i += 1;
    }
    if files.is_empty() {
        return Err(invalid("`handoff` requires at least one file path"));
    }
    let (settings, out_opts) = job::parse_convert_flags(&convert_flags, cwd)?;
    let mut map = Map::new();
    map.insert("files".into(), json!(files));
    map.insert(
        "settings".into(),
        serde_json::to_value(&settings).map_err(Failure::job)?,
    );
    if let Some(dir) = out_opts.directory {
        map.insert("output_directory".into(), json!(dir));
    }
    map.insert("output_pattern".into(), json!(out_opts.pattern));
    map.insert("note".into(), json!(note));
    map.insert("launch_gui".into(), json!(launch_gui));
    let mut res =
        engine_ops::workspace_handoff(map).map_err(|e| Failure::new("handoff_failed", e, 1))?;
    if let Some(obj) = res.as_object_mut() {
        obj.insert("version".into(), json!(1));
    }
    emit(res)?;
    Ok(0)
}

fn default_pdf_output(input: &Path, out_dir: Option<&Path>, suffix: &str) -> PathBuf {
    let dir = out_dir.map(Path::to_path_buf).unwrap_or_else(|| {
        input
            .parent()
            .unwrap_or(Path::new("."))
            .join("FFCraft-output")
    });
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("document");
    dir.join(format!("{stem}_{suffix}.pdf"))
}

fn parse_pdf_image_format(raw: &str) -> Result<libff::PdfImageFormat> {
    match raw.to_ascii_lowercase().as_str() {
        "png" => Ok(libff::PdfImageFormat::Png),
        "jpg" | "jpeg" => Ok(libff::PdfImageFormat::Jpeg),
        "webp" => Ok(libff::PdfImageFormat::Webp),
        other => Err(invalid(format!("Unsupported PDF image format: {other}"))),
    }
}

fn cmd_pdf(
    rest: &[OsString],
    cwd: &Path,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<u8> {
    let sub = rest
        .first()
        .and_then(|s| s.to_str())
        .ok_or_else(|| {
            invalid(
                "Usage: ffc pdf <info|compress|merge|split|to-images|from-images|rotate|delete-pages|extract-images|watermark> ...",
            )
        })?;
    let args = &rest[1..];
    let mut inputs: Vec<PathBuf> = Vec::new();
    let mut output: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut level = libff::PdfCompressionLevel::Balanced;
    let mut quality: Option<u8> = None;
    let mut max_dim: Option<u32> = None;
    let mut pages: Option<String> = None;
    let mut pages_per_file: usize = 1;
    let mut format = libff::PdfImageFormat::Png;
    let mut dpi: u32 = 150;
    let mut page_size = libff::PdfPageSize::FitImage;
    let mut orientation = libff::PdfOrientation::Auto;
    let mut margin: f32 = 0.0;
    let mut degrees: i32 = 90;
    let mut prefix = String::new();
    let mut text = String::new();
    let mut page_numbers = false;
    let mut opacity: f32 = 0.25;
    let mut font_size: f32 = 36.0;
    let mut angle: f32 = 35.0;
    let mut clear_metadata = false;

    let mut i = 0;
    while i < args.len() {
        let a = args[i].to_str().unwrap_or_default();
        let next_str = |idx: &mut usize, flag: &str| -> Result<String> {
            *idx += 1;
            args.get(*idx)
                .and_then(|s| s.to_str())
                .map(str::to_owned)
                .ok_or_else(|| invalid(format!("Missing value for {flag}")))
        };
        match a {
            "--json" => {}
            "--clear-metadata" => clear_metadata = true,
            "--page-numbers" => page_numbers = true,
            "--output" | "-o" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| invalid("Missing value for --output"))?;
                output = Some(resolve_path(cwd, v));
            }
            "--out-dir" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| invalid("Missing value for --out-dir"))?;
                out_dir = Some(resolve_path(cwd, v));
            }
            "--level" => {
                let v = next_str(&mut i, "--level")?;
                level = match v.to_ascii_lowercase().as_str() {
                    "lossless" => libff::PdfCompressionLevel::Lossless,
                    "balanced" => libff::PdfCompressionLevel::Balanced,
                    "strong" => libff::PdfCompressionLevel::Strong,
                    _ => return Err(invalid(format!("Invalid --level: {v}"))),
                };
            }
            "--quality" => {
                let v = next_str(&mut i, "--quality")?;
                quality = Some(v.parse::<u8>().map_err(|_| invalid("Invalid --quality"))?);
            }
            "--max-dim" => {
                let v = next_str(&mut i, "--max-dim")?;
                max_dim = Some(v.parse::<u32>().map_err(|_| invalid("Invalid --max-dim"))?);
            }
            "--pages" => pages = Some(next_str(&mut i, "--pages")?),
            "--pages-per-file" => {
                let v = next_str(&mut i, "--pages-per-file")?;
                pages_per_file = v
                    .parse::<usize>()
                    .map_err(|_| invalid("Invalid --pages-per-file"))?;
            }
            "--format" => format = parse_pdf_image_format(&next_str(&mut i, "--format")?)?,
            "--dpi" => {
                let v = next_str(&mut i, "--dpi")?;
                dpi = v.parse::<u32>().map_err(|_| invalid("Invalid --dpi"))?;
            }
            "--page-size" => {
                let v = next_str(&mut i, "--page-size")?;
                page_size = match v.to_ascii_lowercase().as_str() {
                    "fit" | "fit_image" => libff::PdfPageSize::FitImage,
                    "a4" => libff::PdfPageSize::A4,
                    "letter" => libff::PdfPageSize::Letter,
                    _ => return Err(invalid(format!("Invalid --page-size: {v}"))),
                };
            }
            "--orientation" => {
                let v = next_str(&mut i, "--orientation")?;
                orientation = match v.to_ascii_lowercase().as_str() {
                    "auto" => libff::PdfOrientation::Auto,
                    "portrait" => libff::PdfOrientation::Portrait,
                    "landscape" => libff::PdfOrientation::Landscape,
                    _ => return Err(invalid(format!("Invalid --orientation: {v}"))),
                };
            }
            "--margin" => {
                let v = next_str(&mut i, "--margin")?;
                margin = v.parse::<f32>().map_err(|_| invalid("Invalid --margin"))?;
            }
            "--degrees" => {
                let v = next_str(&mut i, "--degrees")?;
                degrees = v.parse::<i32>().map_err(|_| invalid("Invalid --degrees"))?;
            }
            "--prefix" => prefix = next_str(&mut i, "--prefix")?,
            "--text" => text = next_str(&mut i, "--text")?,
            "--opacity" => {
                let v = next_str(&mut i, "--opacity")?;
                opacity = v.parse::<f32>().map_err(|_| invalid("Invalid --opacity"))?;
            }
            "--font-size" => {
                let v = next_str(&mut i, "--font-size")?;
                font_size = v
                    .parse::<f32>()
                    .map_err(|_| invalid("Invalid --font-size"))?;
            }
            "--angle" => {
                let v = next_str(&mut i, "--angle")?;
                angle = v.parse::<f32>().map_err(|_| invalid("Invalid --angle"))?;
            }
            flag if flag.starts_with('-') => {
                return Err(invalid(format!("Unknown option for ffc pdf {sub}: {flag}")));
            }
            _ => inputs.push(resolve_path(cwd, &args[i])),
        }
        i += 1;
    }

    match sub {
        "info" | "probe" => {
            let input = inputs
                .first()
                .ok_or_else(|| invalid("`ffc pdf info` requires a PDF path"))?;
            let info = core::pdf_probe(engine, input).map_err(|e| processing_err(e, cancel))?;
            emit(json!({"version":1,"ok":true,"command":"pdf.info","pdf":info}))?;
        }
        "compress" => {
            let input = inputs
                .first()
                .ok_or_else(|| invalid("`ffc pdf compress` requires a PDF path"))?;
            let out = output
                .unwrap_or_else(|| default_pdf_output(input, out_dir.as_deref(), "compressed"));
            let res = core::pdf_compress(
                engine,
                input,
                &out,
                libff::PdfCompressOptions {
                    level,
                    jpeg_quality: quality,
                    max_image_dim: max_dim,
                    strip_metadata: clear_metadata,
                },
                cancel,
                |_| {},
            )
            .map_err(|e| processing_err(e, cancel))?;
            emit(json!({"version":1,"ok":true,"command":"pdf.compress","result":res}))?;
        }
        "merge" => {
            if inputs.len() < 2 {
                return Err(invalid("`ffc pdf merge` requires at least 2 input files"));
            }
            let out = output
                .unwrap_or_else(|| default_pdf_output(&inputs[0], out_dir.as_deref(), "merged"));
            let res = core::pdf_merge(
                engine,
                &inputs,
                &out,
                libff::PdfMergeOptions {
                    strip_metadata: clear_metadata,
                },
                cancel,
                |_| {},
            )
            .map_err(|e| processing_err(e, cancel))?;
            emit(json!({"version":1,"ok":true,"command":"pdf.merge","result":res}))?;
        }
        "split" => {
            let input = inputs
                .first()
                .ok_or_else(|| invalid("`ffc pdf split` requires a PDF path"))?;
            if let Some(range) = pages.filter(|s| !s.trim().is_empty()) {
                let out = output
                    .unwrap_or_else(|| default_pdf_output(input, out_dir.as_deref(), "split"));
                let res = core::pdf_extract_pages(
                    engine,
                    input,
                    &out,
                    &range,
                    clear_metadata,
                    cancel,
                    |_| {},
                )
                .map_err(|e| processing_err(e, cancel))?;
                emit(json!({"version":1,"ok":true,"command":"pdf.split","result":res}))?;
            } else {
                let dir = out_dir.unwrap_or_else(|| {
                    input
                        .parent()
                        .unwrap_or(Path::new("."))
                        .join("FFCraft-output")
                });
                let batch = core::pdf_split(
                    engine,
                    input,
                    &dir,
                    &prefix,
                    libff::PdfSplitOptions {
                        page_range: None,
                        pages_per_file: pages_per_file.max(1),
                        strip_metadata: clear_metadata,
                    },
                    cancel,
                    |_| {},
                )
                .map_err(|e| processing_err(e, cancel))?;
                emit(json!({"version":1,"ok":true,"command":"pdf.split","outputs":batch.outputs}))?;
            }
        }
        "to-images" => {
            let input = inputs
                .first()
                .ok_or_else(|| invalid("`ffc pdf to-images` requires a PDF path"))?;
            let dir = out_dir.unwrap_or_else(|| {
                input
                    .parent()
                    .unwrap_or(Path::new("."))
                    .join("FFCraft-output")
            });
            let res = core::pdf_to_images(
                engine,
                input,
                &dir,
                libff::PdfToImagesOptions {
                    format,
                    dpi,
                    quality: quality.unwrap_or(85),
                    page_range: pages,
                    prefix,
                },
                cancel,
                |_| {},
            )
            .map_err(|e| processing_err(e, cancel))?;
            emit(json!({"version":1,"ok":true,"command":"pdf.to-images","images":res.images}))?;
        }
        "from-images" => {
            if inputs.is_empty() {
                return Err(invalid(
                    "`ffc pdf from-images` requires at least 1 image path",
                ));
            }
            let out = output.unwrap_or_else(|| {
                default_pdf_output(&inputs[0], out_dir.as_deref(), "from_images")
            });
            let res = core::images_to_pdf(
                engine,
                &inputs,
                &out,
                libff::ImagesToPdfOptions {
                    page_size,
                    orientation,
                    margin_pt: margin,
                    jpeg_quality: quality.unwrap_or(88),
                },
                cancel,
                |_| {},
            )
            .map_err(|e| processing_err(e, cancel))?;
            emit(json!({"version":1,"ok":true,"command":"pdf.from-images","result":res}))?;
        }
        "rotate" => {
            let input = inputs
                .first()
                .ok_or_else(|| invalid("`ffc pdf rotate` requires a PDF path"))?;
            let rotation =
                libff::PdfRotation::from_degrees(degrees).map_err(|e| invalid(e.to_string()))?;
            let out = output.unwrap_or_else(|| {
                default_pdf_output(
                    input,
                    out_dir.as_deref(),
                    &format!("rot{}", rotation.degrees()),
                )
            });
            let res = core::pdf_rotate(
                engine,
                input,
                &out,
                libff::PdfRotateOptions {
                    rotation,
                    page_range: pages,
                    strip_metadata: clear_metadata,
                },
                cancel,
                |_| {},
            )
            .map_err(|e| processing_err(e, cancel))?;
            emit(json!({"version":1,"ok":true,"command":"pdf.rotate","result":res}))?;
        }
        "delete-pages" => {
            let input = inputs
                .first()
                .ok_or_else(|| invalid("`ffc pdf delete-pages` requires a PDF path"))?;
            let range = pages
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| invalid("`ffc pdf delete-pages` requires --pages <range>"))?;
            let out =
                output.unwrap_or_else(|| default_pdf_output(input, out_dir.as_deref(), "edited"));
            let res = core::pdf_delete_pages(
                engine,
                input,
                &out,
                libff::PdfDeletePagesOptions {
                    page_range: range,
                    strip_metadata: clear_metadata,
                },
                cancel,
                |_| {},
            )
            .map_err(|e| processing_err(e, cancel))?;
            emit(json!({"version":1,"ok":true,"command":"pdf.delete-pages","result":res}))?;
        }
        "extract-images" => {
            let input = inputs
                .first()
                .ok_or_else(|| invalid("`ffc pdf extract-images` requires a PDF path"))?;
            let dir = out_dir.unwrap_or_else(|| {
                input
                    .parent()
                    .unwrap_or(Path::new("."))
                    .join("FFCraft-output")
            });
            let res = core::pdf_extract_images(
                engine,
                input,
                &dir,
                libff::PdfExtractImagesOptions {
                    format,
                    quality: quality.unwrap_or(90),
                    prefix,
                },
                cancel,
                |_| {},
            )
            .map_err(|e| processing_err(e, cancel))?;
            emit(
                json!({"version":1,"ok":true,"command":"pdf.extract-images","images":res.images}),
            )?;
        }
        "watermark" => {
            let input = inputs
                .first()
                .ok_or_else(|| invalid("`ffc pdf watermark` requires a PDF path"))?;
            let out = output
                .unwrap_or_else(|| default_pdf_output(input, out_dir.as_deref(), "watermarked"));
            let res = core::pdf_watermark(
                engine,
                input,
                &out,
                libff::PdfWatermarkOptions {
                    text,
                    page_numbers,
                    opacity,
                    font_size,
                    angle_deg: angle,
                    page_range: pages,
                    strip_metadata: clear_metadata,
                },
                cancel,
                |_| {},
            )
            .map_err(|e| processing_err(e, cancel))?;
            emit(json!({"version":1,"ok":true,"command":"pdf.watermark","result":res}))?;
        }
        _ => return Err(invalid(format!("Unknown pdf action: {sub}"))),
    }
    Ok(0)
}

fn parse_metadata_category(raw: &str) -> Option<libff::MetadataCategory> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "gps" | "location" => Some(libff::MetadataCategory::Location),
        "device" | "camera" | "lens" => Some(libff::MetadataCategory::Device),
        "time" | "timestamp" | "timestamps" | "date" => Some(libff::MetadataCategory::Timestamp),
        "author" | "artist" | "software" => Some(libff::MetadataCategory::Author),
        "document" | "doc" | "xmp" => Some(libff::MetadataCategory::Document),
        "technical" | "tech" | "color" => Some(libff::MetadataCategory::Technical),
        _ => None,
    }
}

fn cmd_metadata(
    rest: &[OsString],
    cwd: &Path,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<u8> {
    let sub = rest
        .first()
        .and_then(|s| s.to_str())
        .ok_or_else(|| invalid("Expected `ffc metadata <inspect|strip> <file> [options]`"))?;
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut remove_all = false;
    let mut categories: Vec<libff::MetadataCategory> = Vec::new();
    let mut entry_ids: Vec<String> = Vec::new();
    let mut preserve_orientation = true;
    let mut preserve_icc_profile = true;

    let mut it = rest[1..].iter();
    while let Some(arg) = it.next() {
        let s = arg.to_string_lossy();
        match s.as_ref() {
            "--json" => {}
            "--all" => remove_all = true,
            "--no-preserve-orientation" => preserve_orientation = false,
            "--no-preserve-icc" => preserve_icc_profile = false,
            "--out" | "-o" => {
                let v = it.next().ok_or_else(|| invalid("Missing --out path"))?;
                output = Some(resolve_path(cwd, v));
            }
            "--out-dir" => {
                let v = it.next().ok_or_else(|| invalid("Missing --out-dir path"))?;
                out_dir = Some(resolve_path(cwd, v));
            }
            "--categories" => {
                let v = it.next().ok_or_else(|| invalid("Missing --categories"))?;
                for part in v.to_string_lossy().split(',') {
                    if let Some(c) = parse_metadata_category(part) {
                        categories.push(c);
                    }
                }
            }
            "--keys" => {
                let v = it.next().ok_or_else(|| invalid("Missing --keys"))?;
                for part in v
                    .to_string_lossy()
                    .split(',')
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                {
                    entry_ids.push(part.to_owned());
                }
            }
            other if !other.starts_with("--") && input.is_none() => {
                input = Some(resolve_path(cwd, arg));
            }
            other => return Err(invalid(format!("Unknown option for metadata: {other}"))),
        }
    }
    let path = input.ok_or_else(|| invalid("Missing input file path for `ffc metadata`"))?;
    match sub {
        "inspect" => {
            let report = core::inspect_metadata(engine, &path, cancel)
                .map_err(|e| processing_err(e, cancel))?;
            emit(json!({"version":1,"ok":true,"command":"metadata.inspect","report":report}))?;
        }
        "strip" => {
            if !remove_all && categories.is_empty() && entry_ids.is_empty() {
                categories = libff::MetadataCategory::PRIVACY.to_vec();
            }
            let out = match output {
                Some(p) => p,
                None => core::default_clean_output_path(&path, out_dir.as_deref())
                    .map_err(|e| processing_err(e, cancel))?,
            };
            let res = core::strip_metadata(
                engine,
                &path,
                &out,
                libff::MetadataStripOptions {
                    remove_all,
                    categories,
                    entry_ids,
                    preserve_orientation,
                    preserve_icc_profile,
                    overwrite: false,
                },
                cancel,
            )
            .map_err(|e| processing_err(e, cancel))?;
            emit(json!({"version":1,"ok":true,"command":"metadata.strip","result":res}))?;
        }
        _ => return Err(invalid(format!("Unknown metadata action: {sub}"))),
    }
    Ok(0)
}
