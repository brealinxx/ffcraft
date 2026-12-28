//! General-purpose structured JSON operations for the `ffc` CLI (`ffc exec <op> --spec <path|->`).
//!
//! Exposes `libff` and `ffcraft-core` capabilities over a stable, process-isolated CLI protocol
//! (`protocol_version = 1`) usable by shell scripts, CI pipelines, and external companion tools.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

use ffcraft_core::{
    self as core, Cancellation, Format, Mode, Outcome, OutputOptions, Preset, Request, Settings,
    SplitMode, WorkspaceHandoff, libff,
};
use serde_json::{Map, Value, json};

pub const PROTOCOL_VERSION: u32 = 1;

pub fn build_capabilities_json(engine: &libff::Engine) -> Value {
    let runtime = engine.runtime();
    #[cfg(feature = "native-ffmpeg")]
    let (formats, encoders, filters, has_libass) = {
        let (f, e) = libff::NativeFfmpegRuntime::export_support().unwrap_or_default();
        let flt = libff::NativeFfmpegRuntime::filter_support();
        let ass = libff::NativeFfmpegRuntime::has_libass();
        (f, e, flt, ass)
    };
    #[cfg(not(feature = "native-ffmpeg"))]
    let (formats, encoders, filters, has_libass) = (
        Vec::<String>::new(),
        Vec::<String>::new(),
        Vec::<String>::new(),
        false,
    );

    let hw_devices: Vec<Value> = runtime
        .hardware
        .devices
        .iter()
        .map(|d| json!({ "name": d.name, "available": d.available }))
        .collect();
    let has_gpu = runtime
        .hardware
        .devices
        .iter()
        .any(|d| d.available && d.acceleration != libff::HardwareAcceleration::Software);
    let enabled_caps: Vec<&str> = runtime.capabilities.enabled().map(|c| c.id()).collect();

    json!({
        "version": 1,
        "protocol_version": PROTOCOL_VERSION,
        "app_version": env!("CARGO_PKG_VERSION"),
        "license": "GPL-3.0-or-later",
        "backend": runtime.backend,
        "edition": format!("{:?}", runtime.capabilities.edition()).to_lowercase(),
        "enabled_capabilities": enabled_caps,
        "libraries": runtime.ffmpeg_versions,
        "output_formats": formats,
        "encoders": encoders,
        "filters": filters,
        "has_libass": has_libass,
        "hardware_encoding": has_gpu,
        "hardware_devices": hw_devices,
        "mcp_supported": false,
        "mcp_external_binary": "ffcraft-mcp",
        "pdf_supported": true,
        "exec_ops": [
            "probe",
            "plan",
            "convert",
            "compose",
            "analyze",
            "preset_manage",
            "handoff",
            "pdf",
            "metadata",
            "texture",
            "qc",
            "asset"
        ],
        "commands": [
            "capabilities",
            "probe",
            "plan",
            "run",
            "convert",
            "presets",
            "pdf",
            "concat",
            "split",
            "frames",
            "cover-video",
            "slideshow",
            "contact-sheet",
            "cut",
            "reverse",
            "stack",
            "extract-subtitle",
            "analyze",
            "handoff",
            "metadata",
            "exec"
        ]
    })
}

pub(crate) fn run_exec_op(
    op: &str,
    args: Map<String, Value>,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<Value, String> {
    match op {
        "probe" => op_media_probe(args, engine, cancel),
        "plan" => op_media_plan(args, engine, cancel),
        "convert" => op_media_convert(args, engine, cancel),
        "compose" => op_media_compose(args, engine, cancel),
        "analyze" => op_media_preview_analyze(args, engine, cancel),
        "preset_manage" => op_preset_manage(args),
        "handoff" => workspace_handoff(args),
        "pdf" => op_pdf_process(args, engine, cancel),
        "metadata" => op_media_metadata(args, engine, cancel),
        "texture" => op_texture_process(args, cancel),
        "qc" => op_media_qc(args, engine, cancel),
        "asset" => op_pro_assets(args, engine, cancel),
        _ => Err(format!("Unknown exec op: {op}")),
    }
}

fn parse_value_timestamp(v: &Value) -> Result<f64, String> {
    if let Some(n) = v.as_f64() {
        if n.is_finite() && n >= 0.0 {
            return Ok(n);
        }
        return Err(format!("Timestamp must be non-negative: {n}"));
    }
    if let Some(s) = v.as_str() {
        return core::parse_timestamp(s);
    }
    Err(format!("Invalid timestamp value: {v}"))
}

fn parse_segment_pairs(arr: Option<&Value>) -> Result<Vec<(f64, f64)>, String> {
    let Some(items) = arr.and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut pairs = Vec::with_capacity(items.len());
    for item in items {
        if let Some(pair) = item.as_array()
            && pair.len() == 2
        {
            pairs.push((
                parse_value_timestamp(&pair[0])?,
                parse_value_timestamp(&pair[1])?,
            ));
        } else if let Some(obj) = item.as_object()
            && let (Some(s), Some(e)) = (obj.get("start"), obj.get("end"))
        {
            pairs.push((parse_value_timestamp(s)?, parse_value_timestamp(e)?));
        } else {
            return Err(
                "Each segment must be [start, end] or {\"start\": ..., \"end\": ...}".into(),
            );
        }
    }
    Ok(pairs)
}

fn extract_paths(map: &Map<String, Value>) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    if let Some(p) = map.get("path").and_then(Value::as_str)
        && !p.trim().is_empty()
    {
        paths.push(PathBuf::from(p));
    }
    for key in ["paths", "files", "inputs"] {
        if let Some(arr) = map.get(key).and_then(Value::as_array) {
            for item in arr {
                if let Some(s) = item.as_str()
                    && !s.trim().is_empty()
                {
                    paths.push(PathBuf::from(s));
                }
            }
        }
    }
    if paths.is_empty() {
        return Err("Missing input file path(s)".into());
    }
    Ok(paths)
}

fn load_custom_presets() -> Vec<Preset> {
    WorkspaceHandoff::app_data_dir()
        .ok()
        .and_then(|dir| fs::read(dir.join("presets.json")).ok())
        .and_then(|bytes| serde_json::from_slice::<Vec<Preset>>(&bytes).ok())
        .unwrap_or_default()
}

fn save_custom_presets(presets: &[Preset]) -> Result<(), String> {
    WorkspaceHandoff::save_custom_presets(presets)
}

pub(crate) fn find_preset_by_id(id: &str) -> Option<Preset> {
    for mode in [Mode::Media, Mode::Audio, Mode::Image, Mode::Pdf] {
        if let Some(p) = core::builtin_presets(mode)
            .into_iter()
            .find(|p| p.id.eq_ignore_ascii_case(id))
        {
            return Some(p);
        }
    }
    load_custom_presets().into_iter().find(|p| {
        p.id.eq_ignore_ascii_case(id) || p.name_zh == id || p.name_en.eq_ignore_ascii_case(id)
    })
}

pub(crate) fn all_presets_json(filter_mode: Option<Mode>) -> Value {
    let modes: Vec<Mode> = match filter_mode {
        Some(m) => vec![m],
        None => vec![Mode::Media, Mode::Audio, Mode::Image, Mode::Pdf],
    };
    let mut list = Vec::new();
    for m in &modes {
        list.extend(core::builtin_presets(*m));
    }
    for custom in load_custom_presets() {
        if filter_mode.is_none_or(|m| custom.mode == m) {
            list.push(custom);
        }
    }
    json!({ "presets": list })
}

fn resolve_settings_from_args(args: &Map<String, Value>) -> Result<Settings, String> {
    let mut fields = args
        .get("settings")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    for key in [
        "format",
        "codec",
        "hw_accel",
        "subtitle_burn_in",
        "subtitle_embed_path",
        "watermark_path",
        "text_watermark",
        "text_watermark_position",
        "text_watermark_font_size",
        "text_watermark_color",
        "text_watermark_opacity",
        "aspect_ratio",
        "aspect_fit_mode",
        "blur_region",
        "video_fade_in",
        "video_fade_out",
        "auto_crop",
        "rotation",
        "flip_h",
        "flip_v",
        "speed",
        "max_width",
        "max_height",
        "fps",
        "trim_start",
        "trim_end",
        "audio_kbps",
        "audio_normalize",
        "audio_compress",
        "audio_remove_vocals",
        "audio_delay_ms",
        "audio_fade_in",
        "audio_fade_out",
        "audio_trim_silence",
        "gif_palette",
        "external_audio_path",
        "cover_art_path",
        "stream_copy",
        "two_pass",
        "clear_metadata",
    ] {
        if let Some(v) = args.get(key)
            && !fields.contains_key(key)
        {
            fields.insert(key.to_owned(), v.clone());
        }
    }
    if let Some(a) = args.get("audio").and_then(Value::as_str)
        && matches!(a, "transcode" | "copy" | "remove")
        && !fields.contains_key("audio")
    {
        fields.insert("audio".into(), Value::from(a));
    }
    if args.get("mute").and_then(Value::as_bool) == Some(true) && !fields.contains_key("audio") {
        fields.insert("audio".into(), json!("remove"));
    }
    for key in ["trim_start", "trim_end"] {
        if let Some(v) = fields.get(key).cloned()
            && v.is_string()
        {
            let secs = parse_value_timestamp(&v)?;
            fields.insert(key.to_owned(), json!(secs));
        }
    }
    if let Some(target_mib) = args.get("target_mib")
        && !fields.contains_key("goal")
    {
        fields.insert("goal".into(), json!({ "target_mib": target_mib }));
    }
    if let Some(quality) = args.get("quality")
        && !fields.contains_key("goal")
    {
        fields.insert("goal".into(), json!({ "quality": quality }));
    }

    let base = if let Some(preset_id) = args.get("preset_id").and_then(Value::as_str) {
        find_preset_by_id(preset_id)
            .ok_or_else(|| format!("Preset not found: {preset_id}"))?
            .settings
    } else {
        let format: Format = if let Some(f) = fields.get("format") {
            serde_json::from_value(f.clone()).map_err(|e| format!("Invalid format: {e}"))?
        } else {
            Format::Mp4
        };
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
    };

    let mut effective = serde_json::to_value(&base).map_err(|e| e.to_string())?;
    let obj = effective
        .as_object_mut()
        .ok_or_else(|| "Internal settings serialization error".to_owned())?;
    if let Some(fmt_val) = fields.get("format")
        && let Ok(fmt) = serde_json::from_value::<Format>(fmt_val.clone())
    {
        if fmt.audio_only() {
            let fresh_audio = serde_json::to_value(Settings {
                format: fmt,
                ..Settings::new(Mode::Audio)
            })
            .map_err(|e| e.to_string())?;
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
                obj.insert("goal".into(), json!("audio_bitrate"));
            }
            if !fields.contains_key("audio") {
                obj.insert("audio".into(), json!("transcode"));
            }
        } else if fmt == Format::Gif {
            obj.insert("stream_copy".into(), json!(false));
            obj.insert("two_pass".into(), json!(false));
            obj.insert("image_target_kib".into(), json!(0.0));
            if !fields.contains_key("audio") {
                obj.insert("audio".into(), json!("remove"));
            }
            if !fields.contains_key("goal") {
                obj.insert("goal".into(), json!({ "quality": 23 }));
            }
        } else if fmt.mode() == Mode::Image {
            obj.insert("stream_copy".into(), json!(false));
            obj.insert("two_pass".into(), json!(false));
            if !fields.contains_key("fps") {
                obj.insert("fps".into(), json!(0));
            }
            if !fields.contains_key("audio") {
                obj.insert("audio".into(), json!("remove"));
            }
            if !fields.contains_key("goal") {
                obj.insert("goal".into(), json!({ "quality": 82 }));
            }
        } else {
            obj.insert("image_target_kib".into(), json!(0.0));
            if !fields.contains_key("goal")
                && (base.format.audio_only() || base.format.mode() == Mode::Image)
            {
                obj.insert("goal".into(), json!({ "quality": 23 }));
            }
            if fmt == Format::Webm && !fields.contains_key("codec") {
                obj.insert("codec".into(), json!("vp9"));
            }
        }
    }
    obj.extend(fields);
    let settings: Settings =
        serde_json::from_value(effective).map_err(|e| format!("Invalid settings: {e}"))?;
    settings.validate()?;
    Ok(settings)
}

fn op_media_probe(
    args: Map<String, Value>,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<Value, String> {
    core::ensure_platform_image_decoders();
    let paths = extract_paths(&args)?;
    let mut results = Vec::with_capacity(paths.len());
    for path in paths {
        let bytes = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if ext == "pdf" {
            match engine.probe_pdf(&path) {
                Ok(pdf) => results.push(json!({
                    "ok": true,
                    "path": path,
                    "bytes": bytes,
                    "pdf": pdf
                })),
                Err(err) => results.push(json!({
                    "ok": false,
                    "path": path,
                    "error": err.to_string()
                })),
            }
            continue;
        }
        if matches!(
            ext.as_str(),
            "svg"
                | "icns"
                | "ico"
                | "cur"
                | "qoi"
                | "tga"
                | "dds"
                | "ktx2"
                | "dxt5lz4"
                | "jxr"
                | "wdp"
                | "hdp"
        ) {
            match libff::probe_raster_image(&path) {
                Ok(img) => results.push(json!({
                    "ok": true,
                    "path": path,
                    "bytes": bytes,
                    "image": img
                })),
                Err(err) => results.push(json!({
                    "ok": false,
                    "path": path,
                    "error": err.to_string()
                })),
            }
            continue;
        }
        match engine
            .probe(&path)
            .and_then(|task| task.wait_with(|| cancel.is_cancelled(), |_| {}))
        {
            Ok(report) => results.push(json!({
                "ok": true,
                "path": path,
                "bytes": bytes,
                "media": report
            })),
            Err(err) => {
                if let Ok(img) = libff::probe_raster_image(&path) {
                    results.push(json!({
                        "ok": true,
                        "path": path,
                        "bytes": bytes,
                        "image": img
                    }));
                } else {
                    results.push(json!({
                        "ok": false,
                        "path": path,
                        "error": err.to_string()
                    }));
                }
            }
        }
    }
    Ok(json!({
        "files": results,
        "runtime": {
            "has_libass": engine.runtime().has_libass,
            "hardware_devices": engine.runtime().hardware.devices.iter().map(|d| &d.name).collect::<Vec<_>>()
        }
    }))
}

fn op_media_plan(
    args: Map<String, Value>,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<Value, String> {
    let files = extract_paths(&args)?;
    let settings = resolve_settings_from_args(&args)?;
    let output_options = OutputOptions {
        directory: args
            .get("output_directory")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from),
        pattern: args
            .get("output_pattern")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| OutputOptions::default().pattern),
    };
    let requests: Vec<Request> = files
        .iter()
        .enumerate()
        .map(|(i, p)| Request {
            id: i as u64 + 1,
            input: p.clone(),
            settings: settings.clone(),
        })
        .collect();
    let plan = core::plan(requests, &files, &output_options, cancel);
    let mut ok = true;
    let mut planned_files = Vec::new();
    for ((id, entry), input) in plan.entries.into_iter().zip(&files) {
        match entry {
            Ok(p) => match core::probe_native(engine, &p.request.input, cancel).and_then(|info| {
                let native = core::execute::native_options(&p.request.settings, &info)?;
                let est_duration = p.request.settings.duration(info.duration)?;
                let fft_cmd = core::fft_command_preview(
                    &p.request.input,
                    output_options.directory.as_deref(),
                    &output_options.pattern,
                    &p.request.settings,
                )
                .unwrap_or_default();
                let cmd = core::arguments(&p.request.input, &p.output, &p.request.settings, &info)
                    .map(|a| core::command_preview(Path::new("ffmpeg"), &a))
                    .unwrap_or_default();
                Ok((info, native, est_duration, fft_cmd, cmd))
            }) {
                Ok((info, native, est_duration, fft_cmd, cmd)) => {
                    planned_files.push(json!({
                        "id": id,
                        "status": "ready",
                        "input": p.request.input,
                        "output": p.output,
                        "source_bytes": info.bytes,
                        "estimated_duration_seconds": est_duration,
                        "estimated_video_bitrate_kbps": native.video_bitrate_kbps,
                        "uses_libass_subtitles": native.subtitle_burn_in.is_some()
                            || native.subtitle_mode == libff::SubtitleMode::BurnFirst,
                        "uses_watermark": native.watermark.is_some(),
                        "fft_command": fft_cmd,
                        "command_preview": cmd
                    }));
                }
                Err(err) => {
                    ok = false;
                    planned_files.push(json!({
                        "id": id,
                        "status": "error",
                        "input": input,
                        "message": err
                    }));
                }
            },
            Err(err) => {
                ok = false;
                planned_files.push(json!({
                    "id": id,
                    "status": "error",
                    "input": input,
                    "message": err
                }));
            }
        }
    }
    Ok(json!({
        "ok": ok,
        "settings": settings,
        "files": planned_files
    }))
}

fn op_media_convert(
    args: Map<String, Value>,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<Value, String> {
    let files = extract_paths(&args)?;
    let settings = resolve_settings_from_args(&args)?;
    let output_options = OutputOptions {
        directory: args
            .get("output_directory")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from),
        pattern: args
            .get("output_pattern")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| OutputOptions::default().pattern),
    };
    let source_sizes: Vec<u64> = files
        .iter()
        .map(|p| fs::metadata(p).map(|m| m.len()).unwrap_or(0))
        .collect();
    let requests: Vec<Request> = files
        .iter()
        .enumerate()
        .map(|(i, p)| Request {
            id: i as u64 + 1,
            input: p.clone(),
            settings: settings.clone(),
        })
        .collect();
    let plan = core::plan(requests, &files, &output_options, cancel);

    let mut completed = 0usize;
    let mut failed = 0usize;
    let mut warnings = 0usize;
    let mut outcomes = Vec::with_capacity(files.len());

    core::execute_native(plan, engine, cancel, |event| {
        if let core::Event::Finished(id, outcome) = event {
            let idx = (id as usize).saturating_sub(1);
            let input = files.get(idx).cloned().unwrap_or_default();
            let src_bytes = source_sizes.get(idx).copied().unwrap_or(0);
            match outcome {
                Outcome::Completed {
                    output,
                    bytes,
                    warning,
                } => {
                    completed += 1;
                    if warning.is_some() {
                        warnings += 1;
                    }
                    let savings_pct = if src_bytes > 0 {
                        ((src_bytes as f64 - bytes as f64) / src_bytes as f64 * 100.0 * 10.0)
                            .round()
                            / 10.0
                    } else {
                        0.0
                    };
                    outcomes.push(json!({
                        "id": id,
                        "status": if warning.is_some() { "warning" } else { "completed" },
                        "input": input,
                        "output": output,
                        "source_bytes": src_bytes,
                        "output_bytes": bytes,
                        "savings_percent": savings_pct,
                        "warning": warning
                    }));
                }
                Outcome::Failed(message) => {
                    failed += 1;
                    outcomes.push(json!({
                        "id": id,
                        "status": "failed",
                        "input": input,
                        "error": message
                    }));
                }
                Outcome::Cancelled => {
                    failed += 1;
                    outcomes.push(json!({
                        "id": id,
                        "status": "cancelled",
                        "input": input
                    }));
                }
            }
        }
    });

    Ok(json!({
        "ok": failed == 0,
        "summary": {
            "total": files.len(),
            "completed": completed,
            "warnings": warnings,
            "failed": failed
        },
        "results": outcomes
    }))
}

fn op_media_compose(
    args: Map<String, Value>,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<Value, String> {
    let action = args.get("action").and_then(Value::as_str).ok_or_else(|| {
        "Missing `action` (concat | split | trim_segments | reverse | stack_videos | extract_frames | contact_sheet | image_audio_to_video | images_to_video | extract_subtitle)".to_owned()
    })?;
    match action {
        "concat" => {
            let inputs: Vec<PathBuf> = args
                .get("inputs")
                .and_then(Value::as_array)
                .ok_or_else(|| "`concat` requires `inputs` array of 2+ paths".to_owned())?
                .iter()
                .filter_map(Value::as_str)
                .map(PathBuf::from)
                .collect();
            let output = args
                .get("output")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .ok_or_else(|| "`concat` requires `output` file path".to_owned())?;
            let settings = resolve_settings_from_args(&args)?;
            let target_width = args
                .get("target_width")
                .and_then(Value::as_u64)
                .map(|v| v as u32);
            let target_height = args
                .get("target_height")
                .and_then(Value::as_u64)
                .map(|v| v as u32);
            let target_fps = args
                .get("target_fps")
                .and_then(Value::as_u64)
                .map(|v| v as u32);
            let result = core::concat_files(
                engine,
                &inputs,
                &output,
                &settings,
                target_width,
                target_height,
                target_fps,
                cancel,
            )?;
            Ok(json!({ "ok": true, "action": "concat", "result": result }))
        }
        "split" => {
            let input = args
                .get("input")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .ok_or_else(|| "`split` requires `input` path".to_owned())?;
            let out_dir = args
                .get("output_directory")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    input
                        .parent()
                        .unwrap_or(Path::new("."))
                        .join("FFCraft-split")
                });
            let mode = if let Some(sec) = args.get("segment_seconds").and_then(Value::as_f64) {
                SplitMode::SegmentSeconds(sec)
            } else if let Some(mib) = args.get("max_mib").and_then(Value::as_f64) {
                SplitMode::MaxMib(mib)
            } else {
                return Err("`split` requires either `segment_seconds` or `max_mib`".into());
            };
            let prefix = args.get("prefix").and_then(Value::as_str);
            let settings = resolve_settings_from_args(&args)?;
            let parts =
                core::split_media(engine, &input, &out_dir, prefix, mode, &settings, cancel)?;
            Ok(json!({ "ok": true, "action": "split", "parts": parts }))
        }
        "trim_segments" => {
            let input = args
                .get("input")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .ok_or_else(|| "`trim_segments` requires `input` path".to_owned())?;
            let output = args
                .get("output")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .ok_or_else(|| "`trim_segments` requires `output` path".to_owned())?;
            let keep = parse_segment_pairs(args.get("keep_segments"))?;
            let remove = parse_segment_pairs(args.get("remove_segments"))?;
            let settings = resolve_settings_from_args(&args)?;
            let result =
                core::trim_segments(engine, &input, &output, keep, remove, &settings, cancel)?;
            Ok(json!({ "ok": true, "action": "trim_segments", "result": result }))
        }
        "reverse" => {
            let input = args
                .get("input")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .ok_or_else(|| "`reverse` requires `input` path".to_owned())?;
            let output = args
                .get("output")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .ok_or_else(|| "`reverse` requires `output` path".to_owned())?;
            let max_dur = args
                .get("max_duration_seconds")
                .and_then(Value::as_f64)
                .unwrap_or(120.0);
            let settings = resolve_settings_from_args(&args)?;
            let result = core::reverse_media(engine, &input, &output, &settings, max_dur, cancel)?;
            Ok(json!({ "ok": true, "action": "reverse", "result": result }))
        }
        "stack_videos" => {
            let inputs: Vec<PathBuf> = args
                .get("inputs")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    "`stack_videos` requires `inputs` array of 2 video paths".to_owned()
                })?
                .iter()
                .filter_map(Value::as_str)
                .map(PathBuf::from)
                .collect();
            if inputs.len() != 2 {
                return Err("`stack_videos` requires exactly 2 input video paths".into());
            }
            let output = args
                .get("output")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .ok_or_else(|| "`stack_videos` requires `output` path".to_owned())?;
            let direction = match args
                .get("direction")
                .and_then(Value::as_str)
                .unwrap_or("horizontal")
            {
                "vertical" | "vstack" | "top_bottom" => libff::StackDirection::Vertical,
                _ => libff::StackDirection::Horizontal,
            };
            let audio_source = match args
                .get("audio_source")
                .and_then(Value::as_str)
                .unwrap_or("first")
            {
                "second" => libff::StackAudioSource::Second,
                "mix" => libff::StackAudioSource::Mix,
                "remove" | "none" | "mute" => libff::StackAudioSource::Remove,
                _ => libff::StackAudioSource::First,
            };
            let target_size = args
                .get("target_size")
                .and_then(Value::as_u64)
                .map(|v| v as u32);
            let fps = args
                .get("target_fps")
                .and_then(Value::as_u64)
                .map(|v| v as u32);
            let settings = resolve_settings_from_args(&args)?;
            let result = core::stack_videos(
                engine,
                &inputs[0],
                &inputs[1],
                &output,
                direction,
                target_size,
                fps,
                audio_source,
                &settings,
                cancel,
            )?;
            Ok(json!({ "ok": true, "action": "stack_videos", "result": result }))
        }
        "extract_frames" => {
            let input = args
                .get("input")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .ok_or_else(|| "`extract_frames` requires `input` path".to_owned())?;
            let out_dir = args
                .get("output_directory")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    input
                        .parent()
                        .unwrap_or(Path::new("."))
                        .join("FFCraft-frames")
                });
            let format = match args.get("format").and_then(Value::as_str).unwrap_or("png") {
                "jpg" | "jpeg" => Format::Jpeg,
                "webp" => Format::Webp,
                _ => Format::Png,
            };
            let quality = args
                .get("quality")
                .and_then(Value::as_u64)
                .map(|v| v.clamp(1, 100) as u8)
                .unwrap_or(90);
            let max_width = args
                .get("target_width")
                .and_then(Value::as_u64)
                .map(|v| v as u32);
            let max_height = args
                .get("target_height")
                .and_then(Value::as_u64)
                .map(|v| v as u32);
            let mut timestamps = Vec::new();
            if let Some(arr) = args.get("timestamps").and_then(Value::as_array) {
                for item in arr {
                    timestamps.push(parse_value_timestamp(item)?);
                }
            }
            let interval_seconds = args.get("interval_seconds").and_then(Value::as_f64);
            let count = args.get("count").and_then(Value::as_u64).map(|v| v as u32);
            let prefix = args
                .get("prefix")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let frames = core::extract_frames(
                engine,
                &input,
                &out_dir,
                format,
                quality,
                max_width,
                max_height,
                timestamps,
                interval_seconds,
                count,
                prefix,
                cancel,
            )?;
            Ok(json!({ "ok": true, "action": "extract_frames", "frames": frames }))
        }
        "contact_sheet" => {
            let input = args
                .get("input")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .ok_or_else(|| "`contact_sheet` requires `input` path".to_owned())?;
            let output = args
                .get("output")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .ok_or_else(|| "`contact_sheet` requires `output` path".to_owned())?;
            let columns = args.get("columns").and_then(Value::as_u64).unwrap_or(3) as u32;
            let rows = args.get("rows").and_then(Value::as_u64).unwrap_or(3) as u32;
            let tile_width = args
                .get("tile_width")
                .and_then(Value::as_u64)
                .unwrap_or(320) as u32;
            let padding = args.get("padding").and_then(Value::as_u64).unwrap_or(8) as u32;
            let format = match args.get("format").and_then(Value::as_str).unwrap_or("jpg") {
                "png" => Format::Png,
                "webp" => Format::Webp,
                _ => Format::Jpeg,
            };
            let quality = args
                .get("quality")
                .and_then(Value::as_u64)
                .unwrap_or(88)
                .clamp(1, 100) as u8;
            let result = core::contact_sheet(
                engine, &input, &output, columns, rows, tile_width, padding, format, quality,
                cancel,
            )?;
            Ok(json!({ "ok": true, "action": "contact_sheet", "result": result }))
        }
        "image_audio_to_video" => {
            let image = args
                .get("image")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .ok_or_else(|| "`image_audio_to_video` requires `image` path".to_owned())?;
            let audio = args
                .get("audio")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .ok_or_else(|| "`image_audio_to_video` requires `audio` path".to_owned())?;
            let output = args
                .get("output")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .ok_or_else(|| "`image_audio_to_video` requires `output` path".to_owned())?;
            let settings = resolve_settings_from_args(&args)?;
            let result =
                core::image_audio_to_video(engine, &image, &audio, &output, &settings, cancel)?;
            Ok(json!({ "ok": true, "action": "image_audio_to_video", "result": result }))
        }
        "images_to_video" => {
            let inputs: Vec<PathBuf> = args
                .get("inputs")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    "`images_to_video` requires `inputs` array of image paths".to_owned()
                })?
                .iter()
                .filter_map(Value::as_str)
                .map(PathBuf::from)
                .collect();
            let output = args
                .get("output")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .ok_or_else(|| "`images_to_video` requires `output` path".to_owned())?;
            let seconds_per_image = args
                .get("seconds_per_image")
                .and_then(Value::as_f64)
                .unwrap_or(3.0);
            let fade_seconds = args
                .get("fade_seconds")
                .and_then(Value::as_f64)
                .unwrap_or(0.4);
            let width = args
                .get("target_width")
                .and_then(Value::as_u64)
                .map(|v| v as u32);
            let height = args
                .get("target_height")
                .and_then(Value::as_u64)
                .map(|v| v as u32);
            let fps = args.get("target_fps").and_then(Value::as_u64).unwrap_or(30) as u32;
            let fit_mode = args
                .get("fit_mode")
                .and_then(|v| serde_json::from_value::<core::AspectFitMode>(v.clone()).ok())
                .unwrap_or(core::AspectFitMode::PadBlur);
            let audio_path = args
                .get("audio")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from);
            let audio_volume_db = args
                .get("audio_volume_db")
                .and_then(Value::as_f64)
                .unwrap_or(0.0) as f32;
            let loop_audio = args
                .get("loop_audio")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let settings = resolve_settings_from_args(&args)?;
            let result = core::images_to_video(
                engine,
                &inputs,
                &output,
                &settings,
                seconds_per_image,
                fade_seconds,
                width,
                height,
                fps,
                fit_mode,
                audio_path,
                audio_volume_db,
                loop_audio,
                cancel,
            )?;
            Ok(json!({ "ok": true, "action": "images_to_video", "result": result }))
        }
        "extract_subtitle" => {
            let input = args
                .get("input")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .ok_or_else(|| "`extract_subtitle` requires `input` path".to_owned())?;
            let output = args
                .get("output")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .ok_or_else(|| "`extract_subtitle` requires `output` path".to_owned())?;
            let stream_index = args
                .get("stream_index")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            let fmt = match args.get("format").and_then(Value::as_str).unwrap_or("srt") {
                "ass" | "ssa" => libff::ExtractSubtitleFormat::Ass,
                "vtt" | "webvtt" => libff::ExtractSubtitleFormat::Webvtt,
                _ => libff::ExtractSubtitleFormat::Srt,
            };
            let result =
                core::extract_subtitle(engine, &input, &output, stream_index, fmt, cancel)?;
            Ok(json!({ "ok": true, "action": "extract_subtitle", "result": result }))
        }
        _ => Err(format!("Unknown compose action: {action}")),
    }
}

fn op_media_preview_analyze(
    args: Map<String, Value>,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<Value, String> {
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .ok_or_else(|| "Missing `path`".to_owned())?;
    let info = core::probe_native(engine, &path, cancel)?;
    let requested: Vec<String> = args
        .get("analyze")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_else(|| {
            let mut auto = Vec::new();
            if info.has_video && info.duration > 0.2 {
                auto.push("crop".to_owned());
            } else if info.has_video {
                auto.push("image_size".to_owned());
            }
            if info.has_audio {
                auto.push("audio".to_owned());
            }
            auto
        });

    let settings = if args.contains_key("settings") || args.contains_key("preset_id") {
        resolve_settings_from_args(&args)?
    } else if info.has_video && info.duration <= 0.2 {
        Settings::new(Mode::Image)
    } else if info.has_audio && !info.has_video {
        Settings::new(Mode::Audio)
    } else {
        Settings::new(Mode::Media)
    };
    let libff_cancel = cancel.libff_token();
    let sample_secs = args
        .get("sample_seconds")
        .map(parse_value_timestamp)
        .transpose()?
        .unwrap_or(0.0);

    let mut report = Map::new();
    report.insert("path".into(), json!(path));
    report.insert(
        "media_summary".into(),
        json!({
            "duration": info.duration,
            "width": info.width,
            "height": info.height,
            "fps": info.fps,
            "bytes": info.bytes,
            "has_video": info.has_video,
            "has_audio": info.has_audio
        }),
    );

    if requested.iter().any(|k| k == "crop") && info.has_video {
        cancel.check()?;
        let crop = core::detect_crop(engine, &path, sample_secs, &libff_cancel)?;
        report.insert(
            "crop_suggestion".into(),
            json!({
                "top": crop.top,
                "bottom": crop.bottom,
                "left": crop.left,
                "right": crop.right,
                "has_black_bars": !crop.is_empty()
            }),
        );
    }

    if requested.iter().any(|k| k == "audio") && info.has_audio {
        cancel.check()?;
        let summary = core::analyze_audio_preview(engine, &path, &settings, 64, &libff_cancel)?;
        report.insert(
            "audio_analysis".into(),
            json!({
                "duration_seconds": summary.duration_seconds,
                "sample_rate": summary.source_sample_rate,
                "channels": summary.source_channels,
                "raw_peak_dbfs": summary.raw_peak_db,
                "raw_rms_dbfs": summary.raw_rms_db,
                "filtered_peak_dbfs": summary.filtered_peak_db,
                "filtered_rms_dbfs": summary.filtered_rms_db,
                "clipped": summary.clipped,
                "has_audio_edits": summary.has_audio_edits
            }),
        );
    }

    if requested.iter().any(|k| k == "silence") && info.has_audio {
        cancel.check()?;
        let thresh = args
            .get("silence_threshold_db")
            .and_then(Value::as_f64)
            .unwrap_or(-38.0) as f32;
        let min_sec = args
            .get("min_silence_seconds")
            .and_then(Value::as_f64)
            .unwrap_or(0.6);
        let silence = core::detect_silence(engine, &path, thresh, min_sec, cancel)?;
        report.insert("silence_analysis".into(), json!(silence));
    }

    if requested.iter().any(|k| k == "image_size") && info.has_video {
        cancel.check()?;
        let pair =
            core::render_preview_pair(engine, &path, sample_secs, &settings, 960, &libff_cancel)?;
        let savings_pct = match (pair.source_bytes, pair.encoded_bytes) {
            (Some(src), Some(enc)) if src > 0 => {
                Some(((src as f64 - enc as f64) / src as f64 * 100.0 * 10.0).round() / 10.0)
            }
            _ => None,
        };
        report.insert(
            "image_preview".into(),
            json!({
                "source_width": pair.raw.source_width,
                "source_height": pair.raw.source_height,
                "output_width": pair.filtered.source_width,
                "output_height": pair.filtered.source_height,
                "source_bytes": pair.source_bytes,
                "encoded_bytes": pair.encoded_bytes,
                "savings_percent": savings_pct
            }),
        );
    }

    Ok(Value::Object(report))
}

fn op_preset_manage(args: Map<String, Value>) -> Result<Value, String> {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing `action` (list | get | save | rename | delete)".to_owned())?;
    let mode_filter: Option<Mode> = args
        .get("mode")
        .and_then(|v| serde_json::from_value::<Mode>(v.clone()).ok());
    match action {
        "list" => Ok(all_presets_json(mode_filter)),
        "get" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "`get` requires `id`".to_owned())?;
            let preset = find_preset_by_id(id).ok_or_else(|| format!("Preset not found: {id}"))?;
            Ok(json!({ "preset": preset }))
        }
        "save" => {
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "`save` requires non-empty `name`".to_owned())?;
            let settings = resolve_settings_from_args(&args)?;
            let mode = mode_filter.unwrap_or_else(|| {
                if settings.format.audio_only() {
                    Mode::Audio
                } else {
                    settings.format.mode()
                }
            });
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    let slug: String = name
                        .chars()
                        .map(|c| {
                            if c.is_ascii_alphanumeric() {
                                c.to_ascii_lowercase()
                            } else {
                                '_'
                            }
                        })
                        .collect();
                    format!("custom_{slug}")
                });
            let desc = args
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("Saved via CLI")
                .to_owned();
            let preset = Preset {
                id: id.clone(),
                name_zh: name.to_owned(),
                name_en: name.to_owned(),
                description_zh: desc.clone(),
                description_en: desc,
                mode,
                builtin: false,
                settings,
            };
            let mut customs = load_custom_presets();
            if let Some(existing) = customs.iter_mut().find(|p| p.id == id) {
                *existing = preset.clone();
            } else {
                customs.push(preset.clone());
            }
            save_custom_presets(&customs)?;
            Ok(json!({ "ok": true, "saved": preset }))
        }
        "rename" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "`rename` requires `id`".to_owned())?;
            let new_name = args
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "`rename` requires non-empty `name`".to_owned())?;
            let mut customs = load_custom_presets();
            let Some(target) = customs.iter_mut().find(|p| p.id == id) else {
                return Err(format!("Custom preset not found: {id}"));
            };
            target.name_zh = new_name.to_owned();
            target.name_en = new_name.to_owned();
            let updated = target.clone();
            save_custom_presets(&customs)?;
            Ok(json!({ "ok": true, "preset": updated }))
        }
        "delete" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "`delete` requires `id`".to_owned())?;
            let mut customs = load_custom_presets();
            let before = customs.len();
            customs.retain(|p| p.id != id);
            if customs.len() == before {
                return Err(format!("Custom preset not found: {id}"));
            }
            save_custom_presets(&customs)?;
            Ok(json!({ "ok": true, "deleted_id": id }))
        }
        _ => Err(format!("Unknown preset action: {action}")),
    }
}

pub(crate) fn workspace_handoff(args: Map<String, Value>) -> Result<Value, String> {
    let files = extract_paths(&args)?;
    for f in &files {
        if !f.is_file() {
            return Err(format!("Input file does not exist: {}", f.display()));
        }
    }
    let settings = resolve_settings_from_args(&args)?;
    let mode = args
        .get("mode")
        .and_then(|v| serde_json::from_value::<Mode>(v.clone()).ok())
        .unwrap_or_else(|| {
            if settings.format.audio_only() {
                Mode::Audio
            } else {
                settings.format.mode()
            }
        });
    let mut handoff = WorkspaceHandoff::new(mode, files, settings);
    handoff.output_directory = args
        .get("output_directory")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from);
    handoff.output_pattern = args
        .get("output_pattern")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned);
    handoff.auto_preview = args
        .get("auto_preview")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    handoff.note = args
        .get("note")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();

    let queued_path = handoff.enqueue()?;

    let launch_gui = args
        .get("launch_gui")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let mut delivery = "inbox_written";

    if launch_gui {
        for _ in 0..3 {
            thread::sleep(Duration::from_millis(150));
            if !queued_path.exists() {
                delivery = "active_window";
                break;
            }
        }
        if delivery != "active_window" {
            if WorkspaceHandoff::is_desktop_instance_alive() {
                delivery = "queued_for_active_window";
            } else {
                let desktop_exe = std::env::var_os("FFCRAFT_DESKTOP_EXE")
                    .filter(|v| !v.is_empty())
                    .or_else(|| std::env::var_os("FFGUITOOL_DESKTOP_EXE").filter(|v| !v.is_empty()))
                    .map(PathBuf::from)
                    .filter(|p| p.is_file())
                    .or_else(|| {
                        std::env::current_exe().ok().and_then(|exe| {
                            let preferred = exe
                                .with_file_name(format!("FFCraft{}", std::env::consts::EXE_SUFFIX));
                            if preferred.is_file() {
                                return Some(preferred);
                            }
                            let legacy = exe.with_file_name(format!(
                                "FFGUITool{}",
                                std::env::consts::EXE_SUFFIX
                            ));
                            legacy.is_file().then_some(legacy)
                        })
                    });
                if let Some(exe) = desktop_exe {
                    Command::new(&exe)
                        .arg("--handoff")
                        .arg(&queued_path)
                        .spawn()
                        .map_err(|e| format!("Failed to launch FFCraft desktop: {e}"))?;
                    delivery = "launched_window";
                }
            }
        }
    }

    Ok(json!({
        "ok": true,
        "delivery": delivery,
        "handoff_path": queued_path,
        "mode": handoff.mode,
        "file_count": handoff.files.len()
    }))
}

fn op_pdf_process(
    args: Map<String, Value>,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<Value, String> {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .ok_or("`pdf` requires `action`")?
        .to_ascii_lowercase();
    let single_input = args
        .get("path")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from);
    let mut inputs: Vec<PathBuf> = args
        .get("inputs")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| {
                    v.as_str()
                        .filter(|s| !s.trim().is_empty())
                        .map(PathBuf::from)
                })
                .collect()
        })
        .unwrap_or_default();
    if inputs.is_empty()
        && let Some(p) = single_input.clone()
    {
        inputs.push(p);
    }
    let output = args
        .get("output")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from);
    let out_dir = args
        .get("output_directory")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from);
    let prefix = args
        .get("prefix")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let pages = args
        .get("pages")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let clear_metadata = args
        .get("clear_metadata")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let quality = args
        .get("quality")
        .and_then(Value::as_u64)
        .map(|q| q.clamp(10, 100) as u8);
    let image_format = match args
        .get("format")
        .and_then(Value::as_str)
        .unwrap_or("png")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => libff::PdfImageFormat::Png,
        "jpg" | "jpeg" => libff::PdfImageFormat::Jpeg,
        "webp" => libff::PdfImageFormat::Webp,
        other => return Err(format!("Unsupported PDF image format: {other}")),
    };

    let default_out = |input: &Path, suffix: &str| -> PathBuf {
        let dir = out_dir.clone().unwrap_or_else(|| {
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
    };

    match action.as_str() {
        "info" => {
            let path = inputs.first().ok_or("`info` requires `path`")?;
            let info = core::pdf_probe(engine, path)?;
            Ok(json!({ "ok": true, "action": "info", "pdf": info }))
        }
        "compress" => {
            let path = inputs.first().ok_or("`compress` requires `path`")?;
            let level = match args
                .get("level")
                .and_then(Value::as_str)
                .unwrap_or("balanced")
                .to_ascii_lowercase()
                .as_str()
            {
                "lossless" => libff::PdfCompressionLevel::Lossless,
                "balanced" => libff::PdfCompressionLevel::Balanced,
                "strong" => libff::PdfCompressionLevel::Strong,
                other => return Err(format!("Invalid compression level: {other}")),
            };
            let max_image_dim = args
                .get("max_image_dim")
                .and_then(Value::as_u64)
                .map(|v| v as u32)
                .filter(|&v| v > 0);
            let out = output.unwrap_or_else(|| default_out(path, "compressed"));
            let src_bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            let res = core::pdf_compress(
                engine,
                path,
                &out,
                libff::PdfCompressOptions {
                    level,
                    jpeg_quality: quality,
                    max_image_dim,
                    strip_metadata: clear_metadata,
                },
                cancel,
                |_| {},
            )?;
            let savings_percent = if src_bytes > 0 {
                ((1.0 - (res.bytes as f64 / src_bytes as f64)) * 1000.0).round() / 10.0
            } else {
                0.0
            };
            Ok(json!({
                "ok": true,
                "action": "compress",
                "source_bytes": src_bytes,
                "savings_percent": savings_percent,
                "result": res
            }))
        }
        "merge" => {
            if inputs.len() < 2 {
                return Err("`merge` requires at least 2 paths in `inputs`".into());
            }
            let out = output.unwrap_or_else(|| default_out(&inputs[0], "merged"));
            let res = core::pdf_merge(
                engine,
                &inputs,
                &out,
                libff::PdfMergeOptions {
                    strip_metadata: clear_metadata,
                },
                cancel,
                |_| {},
            )?;
            Ok(json!({ "ok": true, "action": "merge", "result": res }))
        }
        "split" => {
            let path = inputs.first().ok_or("`split` requires `path`")?;
            if let Some(range) = pages {
                let out = output.unwrap_or_else(|| default_out(path, "split"));
                let res = core::pdf_extract_pages(
                    engine,
                    path,
                    &out,
                    &range,
                    clear_metadata,
                    cancel,
                    |_| {},
                )?;
                Ok(json!({ "ok": true, "action": "split", "result": res }))
            } else {
                let dir = out_dir.unwrap_or_else(|| {
                    path.parent()
                        .unwrap_or(Path::new("."))
                        .join("FFCraft-output")
                });
                let pages_per_file = args
                    .get("pages_per_file")
                    .and_then(Value::as_u64)
                    .unwrap_or(1)
                    .max(1) as usize;
                let batch = core::pdf_split(
                    engine,
                    path,
                    &dir,
                    &prefix,
                    libff::PdfSplitOptions {
                        page_range: None,
                        pages_per_file,
                        strip_metadata: clear_metadata,
                    },
                    cancel,
                    |_| {},
                )?;
                Ok(json!({ "ok": true, "action": "split", "outputs": batch.outputs }))
            }
        }
        "to_images" => {
            let path = inputs.first().ok_or("`to_images` requires `path`")?;
            let dir = out_dir.unwrap_or_else(|| {
                path.parent()
                    .unwrap_or(Path::new("."))
                    .join("FFCraft-output")
            });
            let dpi = args
                .get("dpi")
                .and_then(Value::as_u64)
                .unwrap_or(150)
                .clamp(36, 600) as u32;
            let res = core::pdf_to_images(
                engine,
                path,
                &dir,
                libff::PdfToImagesOptions {
                    format: image_format,
                    dpi,
                    quality: quality.unwrap_or(85),
                    page_range: pages,
                    prefix,
                },
                cancel,
                |_| {},
            )?;
            Ok(json!({ "ok": true, "action": "to_images", "images": res.images }))
        }
        "from_images" => {
            if inputs.is_empty() {
                return Err("`from_images` requires at least 1 image path in `inputs`".into());
            }
            let page_size = match args
                .get("page_size")
                .and_then(Value::as_str)
                .unwrap_or("fit_image")
                .to_ascii_lowercase()
                .as_str()
            {
                "fit" | "fit_image" => libff::PdfPageSize::FitImage,
                "a4" => libff::PdfPageSize::A4,
                "letter" => libff::PdfPageSize::Letter,
                other => return Err(format!("Invalid page_size: {other}")),
            };
            let orientation = match args
                .get("orientation")
                .and_then(Value::as_str)
                .unwrap_or("auto")
                .to_ascii_lowercase()
                .as_str()
            {
                "auto" => libff::PdfOrientation::Auto,
                "portrait" => libff::PdfOrientation::Portrait,
                "landscape" => libff::PdfOrientation::Landscape,
                other => return Err(format!("Invalid orientation: {other}")),
            };
            let margin_pt = args.get("margin_pt").and_then(Value::as_f64).unwrap_or(0.0) as f32;
            let out = output.unwrap_or_else(|| default_out(&inputs[0], "from_images"));
            let res = core::images_to_pdf(
                engine,
                &inputs,
                &out,
                libff::ImagesToPdfOptions {
                    page_size,
                    orientation,
                    margin_pt,
                    jpeg_quality: quality.unwrap_or(88),
                },
                cancel,
                |_| {},
            )?;
            Ok(json!({ "ok": true, "action": "from_images", "result": res }))
        }
        "rotate" => {
            let path = inputs.first().ok_or("`rotate` requires `path`")?;
            let deg = args.get("degrees").and_then(Value::as_i64).unwrap_or(90) as i32;
            let rotation = libff::PdfRotation::from_degrees(deg).map_err(|e| e.to_string())?;
            let out =
                output.unwrap_or_else(|| default_out(path, &format!("rot{}", rotation.degrees())));
            let res = core::pdf_rotate(
                engine,
                path,
                &out,
                libff::PdfRotateOptions {
                    rotation,
                    page_range: pages,
                    strip_metadata: clear_metadata,
                },
                cancel,
                |_| {},
            )?;
            Ok(json!({ "ok": true, "action": "rotate", "result": res }))
        }
        "delete_pages" => {
            let path = inputs.first().ok_or("`delete_pages` requires `path`")?;
            let range = pages.ok_or("`delete_pages` requires `pages` (e.g. '2, 4-5')")?;
            let out = output.unwrap_or_else(|| default_out(path, "edited"));
            let res = core::pdf_delete_pages(
                engine,
                path,
                &out,
                libff::PdfDeletePagesOptions {
                    page_range: range,
                    strip_metadata: clear_metadata,
                },
                cancel,
                |_| {},
            )?;
            Ok(json!({ "ok": true, "action": "delete_pages", "result": res }))
        }
        "extract_images" => {
            let path = inputs.first().ok_or("`extract_images` requires `path`")?;
            let dir = out_dir.unwrap_or_else(|| {
                path.parent()
                    .unwrap_or(Path::new("."))
                    .join("FFCraft-output")
            });
            let res = core::pdf_extract_images(
                engine,
                path,
                &dir,
                libff::PdfExtractImagesOptions {
                    format: image_format,
                    quality: quality.unwrap_or(90),
                    prefix,
                },
                cancel,
                |_| {},
            )?;
            Ok(json!({ "ok": true, "action": "extract_images", "images": res.images }))
        }
        "watermark" => {
            let path = inputs.first().ok_or("`watermark` requires `path`")?;
            let text = args
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let page_numbers = args
                .get("page_numbers")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let opacity = args.get("opacity").and_then(Value::as_f64).unwrap_or(0.25) as f32;
            let font_size = args
                .get("font_size")
                .and_then(Value::as_f64)
                .unwrap_or(36.0) as f32;
            let angle_deg = args.get("angle").and_then(Value::as_f64).unwrap_or(35.0) as f32;
            let out = output.unwrap_or_else(|| default_out(path, "watermarked"));
            let res = core::pdf_watermark(
                engine,
                path,
                &out,
                libff::PdfWatermarkOptions {
                    text,
                    page_numbers,
                    opacity,
                    font_size,
                    angle_deg,
                    page_range: pages,
                    strip_metadata: clear_metadata,
                },
                cancel,
                |_| {},
            )?;
            Ok(json!({ "ok": true, "action": "watermark", "result": res }))
        }
        other => Err(format!("Unknown pdf action: {other}")),
    }
}

fn op_media_metadata(
    args: Map<String, Value>,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<Value, String> {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .ok_or("`metadata` requires `action` (inspect | strip)")?;
    let path_str = args
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("`metadata` requires `path`")?;
    let path = PathBuf::from(path_str);
    match action {
        "inspect" => {
            let report = core::inspect_metadata(engine, &path, cancel)?;
            Ok(json!({ "ok": true, "action": "inspect", "report": report }))
        }
        "strip" => {
            let remove_all = args
                .get("remove_all")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let mut categories: Vec<libff::MetadataCategory> = args
                .get("categories")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| {
                            serde_json::from_value::<libff::MetadataCategory>(v.clone()).ok()
                        })
                        .collect()
                })
                .unwrap_or_default();
            let entry_ids: Vec<String> = args
                .get("entry_ids")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            if !remove_all && categories.is_empty() && entry_ids.is_empty() {
                categories = libff::MetadataCategory::PRIVACY.to_vec();
            }
            let preserve_orientation = args
                .get("preserve_orientation")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let preserve_icc_profile = args
                .get("preserve_icc_profile")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let out = match args
                .get("output")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(o) => PathBuf::from(o),
                None => {
                    let dir = args
                        .get("output_directory")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(PathBuf::from);
                    core::default_clean_output_path(&path, dir.as_deref())?
                }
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
            )?;
            Ok(json!({ "ok": true, "action": "strip", "result": res }))
        }
        other => Err(format!("Unknown metadata action: {other}")),
    }
}

fn parse_raster_format(s: &str) -> Result<libff::RasterFormat, String> {
    match s.trim().to_ascii_lowercase().as_str() {
        "png" | "" => Ok(libff::RasterFormat::Png),
        "tga" => Ok(libff::RasterFormat::Tga),
        "qoi" => Ok(libff::RasterFormat::Qoi),
        "webp" => Ok(libff::RasterFormat::Webp),
        "jpg" | "jpeg" => Ok(libff::RasterFormat::Jpeg),
        "bmp" => Ok(libff::RasterFormat::Bmp),
        "tiff" | "tif" => Ok(libff::RasterFormat::Tiff),
        "avif" => Ok(libff::RasterFormat::Avif),
        "jxr" | "wdp" | "hdp" => Ok(libff::RasterFormat::Jxr),
        other => Err(format!("Unsupported texture output format: {other}")),
    }
}

fn parse_pot_mode(s: &str) -> libff::PotAlignMode {
    match s.trim().to_ascii_lowercase().as_str() {
        "nearest" => libff::PotAlignMode::Nearest,
        "ceil" | "up" | "next" => libff::PotAlignMode::Ceil,
        "floor" | "down" | "prev" => libff::PotAlignMode::Floor,
        _ => libff::PotAlignMode::None,
    }
}

fn op_texture_process(args: Map<String, Value>, cancel: &Cancellation) -> Result<Value, String> {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .ok_or("Missing `action`")?;
    let tex_opts = libff::TextureProcessOptions {
        pot_align: args
            .get("pot_align")
            .and_then(Value::as_str)
            .map(parse_pot_mode)
            .unwrap_or_default(),
        max_dimension: args
            .get("max_dimension")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32,
        flip_normal_y: args
            .get("flip_normal_y")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        renormalize_normal: args
            .get("renormalize_normal")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        premultiply_alpha: args
            .get("premultiply_alpha")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        unpremultiply_alpha: args
            .get("unpremultiply_alpha")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        alpha_dilation_px: args
            .get("alpha_dilation_px")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .min(16) as u8,
    };
    let fmt_str = args
        .get("format")
        .and_then(Value::as_str)
        .unwrap_or("png")
        .trim()
        .to_ascii_lowercase();
    let gpu_comp = match args
        .get("compression")
        .and_then(Value::as_str)
        .unwrap_or("bc3")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "bc1" | "dxt1" => libff::GpuTextureCompression::Bc1,
        "bc4" | "ati1" => libff::GpuTextureCompression::Bc4,
        "bc5" | "ati2" => libff::GpuTextureCompression::Bc5,
        "rgba8" | "rgba" => libff::GpuTextureCompression::Rgba8,
        _ => libff::GpuTextureCompression::Bc3,
    };
    let generate_mipmaps = args
        .get("generate_mipmaps")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let quality = args.get("quality").and_then(Value::as_u64).unwrap_or(92) as u8;

    match action {
        "process" => {
            let input = PathBuf::from(
                args.get("input")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("Missing `input` path")?,
            );
            let output = PathBuf::from(
                args.get("output")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("Missing `output` path")?,
            );
            if fmt_str == "dds" || fmt_str == "ktx2" {
                let res = libff::encode_gpu_texture_file(
                    &input,
                    &output,
                    fmt_str == "ktx2",
                    &libff::GpuTextureEncodeOptions {
                        compression: gpu_comp,
                        generate_mipmaps,
                        texture: tex_opts,
                    },
                    &cancel.libff_token(),
                )
                .map_err(|e| e.to_string())?;
                return Ok(json!({ "ok": true, "action": "process", "result": res }));
            }
            let fmt = parse_raster_format(&fmt_str)?;
            let res = libff::process_texture_file(
                &input,
                &output,
                fmt,
                &tex_opts,
                quality,
                &cancel.libff_token(),
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true, "action": "process", "result": res }))
        }
        "pack_pbr" => {
            let fmt = parse_raster_format(&fmt_str)?;
            let output = PathBuf::from(
                args.get("output")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("Missing `output` path")?,
            );
            let opt_path = |key: &str| {
                args.get(key)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
            };
            let pack_opts = libff::PbrPackOptions {
                r: libff::ChannelInput {
                    path: opt_path("r_path"),
                    default_value: 255,
                    ..Default::default()
                },
                g: libff::ChannelInput {
                    path: opt_path("g_path"),
                    default_value: 255,
                    invert: args
                        .get("invert_g")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    ..Default::default()
                },
                b: libff::ChannelInput {
                    path: opt_path("b_path"),
                    default_value: 0,
                    ..Default::default()
                },
                a: libff::ChannelInput {
                    path: opt_path("a_path"),
                    default_value: 255,
                    invert: args
                        .get("invert_a")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    ..Default::default()
                },
                texture: tex_opts,
                quality,
            };
            let res = libff::pack_pbr_channels(&output, fmt, &pack_opts, &cancel.libff_token())
                .map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true, "action": "pack_pbr", "result": res }))
        }
        "unpack_pbr" => {
            let input = PathBuf::from(
                args.get("input")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("Missing `input` path")?,
            );
            let output_dir = PathBuf::from(
                args.get("output_directory")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("Missing `output_directory`")?,
            );
            let outs = libff::unpack_pbr_channels(&input, &output_dir, &cancel.libff_token())
                .map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true, "action": "unpack_pbr", "outputs": outs }))
        }
        "sprite_sheet" => {
            let inputs: Vec<PathBuf> = args
                .get("inputs")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(PathBuf::from)
                        .collect()
                })
                .unwrap_or_default();
            let output = PathBuf::from(
                args.get("output")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("Missing `output` path")?,
            );
            let ss_opts = libff::SpriteSheetOptions {
                columns: args.get("columns").and_then(Value::as_u64).unwrap_or(0) as u32,
                padding_px: args.get("padding_px").and_then(Value::as_u64).unwrap_or(0) as u32,
                pot_align: tex_opts.pot_align,
                fps: args.get("fps").and_then(Value::as_f64).unwrap_or(24.0) as f32,
                ..Default::default()
            };
            let res = libff::build_sprite_sheet_from_files(
                &inputs,
                &output,
                &ss_opts,
                &cancel.libff_token(),
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true, "action": "sprite_sheet", "result": res }))
        }
        "lz4_dxt5" => {
            let inputs: Vec<PathBuf> = args
                .get("inputs")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(PathBuf::from)
                        .collect()
                })
                .unwrap_or_default();
            if inputs.is_empty() {
                return Err("Provide `inputs` image frame paths for lz4_dxt5".into());
            }
            let output = PathBuf::from(
                args.get("output")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("Missing `output` path")?,
            );
            let fps = args.get("fps").and_then(Value::as_u64).unwrap_or(30).max(1) as u32;
            let res =
                libff::encode_lz4_dxt5_from_files(&inputs, fps, 1, &output, &cancel.libff_token())
                    .map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true, "action": "lz4_dxt5", "result": res }))
        }
        other => Err(format!("Unknown texture action: {other}")),
    }
}

fn op_media_qc(
    args: Map<String, Value>,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<Value, String> {
    let mut paths = Vec::new();
    if let Some(p) = args
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        paths.push(PathBuf::from(p));
    }
    if let Some(arr) = args.get("paths").and_then(Value::as_array) {
        for v in arr {
            if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                paths.push(PathBuf::from(s));
            }
        }
    }
    if paths.is_empty() {
        return Err("Provide `path` or `paths` for qc".into());
    }
    let profile: libff::QcProfile = args
        .get("profile")
        .and_then(Value::as_str)
        .and_then(|s| serde_json::from_value(Value::String(s.to_owned())).ok())
        .unwrap_or_default();

    let mut reports = Vec::with_capacity(paths.len());
    for path in &paths {
        cancel.check()?;
        let probe = engine.probe(path).ok().and_then(|h| h.wait().ok());
        let meta = core::inspect_metadata(engine, path, cancel).ok();
        let report =
            libff::evaluate_media_qc(path, profile, probe.as_ref(), meta.as_ref(), None, None);
        reports.push(report);
    }
    let failed_count = reports.iter().filter(|r| !r.passed).count();
    Ok(json!({
        "ok": true,
        "profile": profile,
        "checked": reports.len(),
        "failed": failed_count,
        "reports": reports,
    }))
}

fn op_pro_assets(
    args: Map<String, Value>,
    engine: &libff::Engine,
    cancel: &Cancellation,
) -> Result<Value, String> {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .ok_or("Missing `action`")?;
    let input = PathBuf::from(
        args.get("input")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .ok_or("Missing `input` path")?,
    );
    match action {
        "app_icon_pack" => {
            let output_dir = PathBuf::from(
                args.get("output_directory")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("Missing `output_directory`")?,
            );
            let app_name = args
                .get("app_name")
                .and_then(Value::as_str)
                .unwrap_or("MyApp");
            let round = args
                .get("macos_round_corners")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let res = libff::build_app_icon_pack(
                &input,
                &output_dir,
                app_name,
                round,
                &cancel.libff_token(),
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true, "action": "app_icon_pack", "result": res }))
        }
        "seamless_loop" => {
            let output = PathBuf::from(
                args.get("output")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("Missing `output` WAV path")?,
            );
            let xfade = args
                .get("crossfade_seconds")
                .and_then(Value::as_f64)
                .unwrap_or(1.5);
            let (bytes, duration) = libff::make_seamless_loop_audio(
                engine,
                &input,
                &output,
                xfade,
                &cancel.libff_token(),
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({
                "ok": true,
                "action": "seamless_loop",
                "output": output,
                "bytes": bytes,
                "duration_seconds": duration,
            }))
        }
        other => Err(format!("Unknown asset action: {other}")),
    }
}
