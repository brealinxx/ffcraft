#![recursion_limit = "256"]

mod commands;
mod engine_ops;
mod job;

use ffcraft_core::{self as core, BatchPlan, Cancellation, Event, Outcome, libff};
use serde_json::{Map, Value, json};
use std::{
    env,
    ffi::OsString,
    fmt::Display,
    fs,
    io::{self, Read, Write},
    path::Path,
    process::ExitCode,
};

const HELP: &str = "FFCraft CLI — job protocol v1 & media workflows (GPL-3.0-or-later)
  ffc convert <file> [--preset ID] [--format mp4] [--codec h264] [--hw auto|nvenc|amf|mf]
                     [--target-mib N | --quality N] [--max-width N] [--max-height N] [--fps N]
                     [--aspect 9:16|16:9|1:1] [--aspect-mode pad_blur|pad_black|crop_center]
                     [--start T] [--end T] [--speed 0.25..4] [--rotate 90|180|270] [--flip-h] [--flip-v]
                     [--auto-crop] [--subtitle FILE] [--embed-subtitle FILE] [--watermark IMG]
                     [--text-watermark TEXT] [--fade-in S] [--fade-out S] [--mute] [--audio copy|remove|transcode]
                     [--audio-kbps N] [--normalize] [--compress-audio] [--remove-vocals] [--trim-silence]
                     [--audio-delay-ms MS] [--stream-copy] [--out-dir DIR] [--pattern TPL] [--jsonl]
  ffc capabilities --json
  ffc presets [--mode media|audio|image|pdf] [--json]
  ffc probe <file> --json
  ffc pdf <info|compress|merge|split|to-images|from-images|rotate|delete-pages|extract-images|watermark> ...
  ffc analyze <file> [--crop] [--audio] [--silence] [--json]
  ffc concat <f1> <f2>... --output <out> [--format mp4] [--width N] [--height N] [--fps N]
  ffc split <file> (--segment-seconds N | --max-mib N) [--out-dir DIR] [--prefix NAME]
  ffc cut <file> --output <out> (--keep 0:10-0:30,1:00-1:20 | --remove 0:30-1:00)
  ffc reverse <file> --output <out> [--start T] [--end T]
  ffc stack <left> <right> --output <out> [--direction horizontal|vertical] [--audio first|second|mix|remove]
  ffc frames <file> [--count N | --interval S | --timestamps 1,5,10] [--format png|jpg|webp] [--out-dir DIR]
  ffc contact-sheet <file> --output <sheet.jpg> [--cols 3] [--rows 3] [--tile-width 320]
  ffc cover-video --image <img.jpg> --audio <song.mp3> --output <out.mp4>
  ffc slideshow <img1> <img2>... --output <out.mp4> [--seconds 3] [--fade 0.4] [--audio bgm.mp3] [--aspect 9:16]
  ffc extract-subtitle <file> --output <out.srt> [--stream 0] [--format srt|ass|vtt]
  ffc handoff <file...> [--note TEXT] [convert options...]
  ffc plan --job <job.json>
  ffc run --job <job.json> --jsonl
  ffc exec <op> --spec <spec.json|->   Execute structured JSON engine op (probe|plan|convert|compose|analyze|preset_manage|handoff|pdf|metadata|texture|qc|asset)

Note: The standalone MCP server is distributed separately via FFCraft Pro (`ffcraft-mcp`).
Both ffc and ffcraft-cli accept the same commands. Exit 0: success, 1: processing failure, 2: usage/job error, 130: cancelled.";
pub(crate) struct Failure {
    pub(crate) code: &'static str,
    pub(crate) message: String,
    pub(crate) exit: u8,
}
pub(crate) type Result<T> = std::result::Result<T, Failure>;
impl Failure {
    pub(crate) fn new(code: &'static str, message: impl Display, exit: u8) -> Self {
        Self {
            code,
            message: message.to_string(),
            exit,
        }
    }
    pub(crate) fn job(message: impl Display) -> Self {
        Self::new("invalid_job", message, 2)
    }
    fn runtime(message: impl Display) -> Self {
        Self::new("engine_unavailable", message, 1)
    }
}
pub(crate) fn emit(value: Value) -> Result<()> {
    let mut output = io::stdout().lock();
    writeln!(output, "{value}")
        .and_then(|_| output.flush())
        .map_err(|e| Failure::new("output_io", e, 1))
}

fn capabilities(engine: &libff::Engine) -> Result<Value> {
    let mut base = engine_ops::build_capabilities_json(engine);
    if let Some(obj) = base.as_object_mut() {
        obj.insert(
            "default_settings".into(),
            json!(core::Settings::new(core::Mode::Media)),
        );
        obj.insert(
            "goals".into(),
            json!({"quality":{"video":[0,51],"image":[1,100]},"bitrate":[16,200000],"target_mib":[0.01,1000000],"source_percent":[1,100]}),
        );
        obj.insert(
            "parameters".into(),
            json!({"fps":[0,120],"max_height":{"source":0,"range":[2,8192]},"audio_kbps":[16,512],"mp3_kbps":[16,24,32,40,48,56,64,80,96,112,128,160,192,224,256,320],"png_level":[0,9],"audio":["transcode","copy","remove"],"codec":["h264","h265","vp9","av1"],"speed":[0.25,4.0],"gif_palette":["diff","full","single"],"watermark_position":["top_left","top_right","bottom_left","bottom_right","center"]}),
        );
    }
    Ok(base)
}

fn preview(
    plan: BatchPlan,
    engine: &libff::Engine,
    cancel: &Cancellation,
    inputs: &[std::path::PathBuf],
) -> Result<u8> {
    let mut ok = true;
    let mut files = Vec::new();
    for ((id, entry), input) in plan.entries.into_iter().zip(inputs) {
        let result=entry.and_then(|p|{
            let info=core::probe_native(engine,&p.request.input,cancel)?;
            core::execute::native_options(&p.request.settings,&info)?;
            Ok(json!({"id":id,"input":p.request.input,"output":p.output,"settings":p.request.settings,"status":"ready"}))
        });
        files.push(result.unwrap_or_else(|error|{
            ok=false;
            json!({"id":id,"input":input,"status":"error","code":if cancel.is_cancelled(){"cancelled"}else{"plan_failed"},"message":error})
        }));
    }
    emit(json!({"version":1,"ok":ok,"files":files}))?;
    Ok(if cancel.is_cancelled() {
        130
    } else if ok {
        0
    } else {
        1
    })
}

fn run(
    plan: BatchPlan,
    engine: &libff::Engine,
    cancel: &Cancellation,
    inputs: &[std::path::PathBuf],
) -> Result<u8> {
    let mut completed = 0;
    let mut warnings = 0;
    let mut failed = 0;
    let mut cancelled = 0;
    let mut write_error = None;
    core::execute_native(plan, engine, cancel, |event| {
        if write_error.is_some() {
            return;
        }
        let (id, mut record) = match event {
            Event::Started(id) => (id, json!({"event":"started"})),
            Event::Progress(id, fraction) => (id, json!({"event":"progress","fraction":fraction})),
            Event::Finished(
                id,
                Outcome::Completed {
                    output,
                    bytes,
                    warning,
                },
            ) => {
                completed += 1;
                if warning.is_some() {
                    warnings += 1;
                }
                (
                    id,
                    json!({"event":"finished","status":if warning.is_some(){"warning"}else{"completed"},
                    "code":warning.as_ref().map(|_|"target_exceeded"),"output":output,"bytes":bytes,"message":warning}),
                )
            }
            Event::Finished(id, Outcome::Failed(message)) => {
                failed += 1;
                (
                    id,
                    json!({"event":"finished","status":"failed","code":"processing_failed","message":message}),
                )
            }
            Event::Finished(id, Outcome::Cancelled) => {
                cancelled += 1;
                (
                    id,
                    json!({"event":"finished","status":"cancelled","code":"cancelled"}),
                )
            }
        };
        record["version"] = 1.into();
        record["id"] = id.into();
        record["input"] = inputs[id as usize - 1].to_string_lossy().as_ref().into();
        if let Err(error) = emit(record) {
            write_error = Some(error);
            cancel.cancel();
        }
    });
    if let Some(error) = write_error {
        return Err(error);
    }
    emit(
        json!({"version":1,"event":"summary","completed":completed,"warnings":warnings,"failed":failed,"cancelled":cancelled}),
    )?;
    Ok(if cancelled > 0 {
        130
    } else if failed > 0 {
        1
    } else {
        0
    })
}

fn dispatch(args: &[OsString]) -> Result<u8> {
    if args.is_empty() || matches!(args,[flag] if flag=="--help" || flag=="-h") {
        println!("{HELP}");
        return Ok(0);
    }
    if matches!(args,[flag] if flag=="--version") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return Ok(0);
    }
    let command = args[0].to_str().unwrap_or_default();
    let rest = &args[1..];
    if matches!(
        command,
        "presets"
            | "concat"
            | "split"
            | "frames"
            | "cover-video"
            | "slideshow"
            | "contact-sheet"
            | "cut"
            | "reverse"
            | "stack"
            | "extract-subtitle"
            | "analyze"
            | "handoff"
            | "pdf"
            | "metadata"
    ) {
        if matches!(rest, [flag] if flag == "--help" || flag == "-h") {
            println!("{HELP}");
            return Ok(0);
        }
        let edition = match env::var("FFCRAFT_EDITION")
            .ok()
            .filter(|v| !v.is_empty())
            .or_else(|| env::var("FFGUITOOL_EDITION").ok().filter(|v| !v.is_empty()))
            .as_deref()
        {
            Some("free") => libff::Edition::Free,
            _ => libff::Edition::Pro,
        };
        let engine = libff::Engine::new(libff::EngineConfig {
            edition,
            ..Default::default()
        })
        .map_err(Failure::runtime)?;
        if engine.runtime().backend == "unavailable" {
            return Err(Failure::runtime("Build with native-ffmpeg"));
        }
        let cancel = Cancellation::default();
        let token = cancel.clone();
        let _ = ctrlc::set_handler(move || token.cancel());
        return commands::run_subcommand(command, rest, &engine, &cancel);
    }
    if command == "mcp" {
        return Err(Failure::new(
            "mcp_external_module",
            "FFCraft MCP Server is distributed as the standalone `ffcraft-mcp` binary (FFCraft Pro). Configure your MCP client to launch `ffcraft-mcp` instead of `ffc mcp`.",
            2,
        ));
    }
    if command == "exec" {
        let (op, spec_source) = match rest {
            [op, flag, spec] if flag == "--spec" => (
                op.to_str()
                    .ok_or_else(|| Failure::new("invalid_arguments", "Invalid UTF-8 op name", 2))?,
                spec,
            ),
            _ => {
                return Err(Failure::new(
                    "invalid_arguments",
                    "Usage: ffc exec <op> --spec <spec.json|->",
                    2,
                ));
            }
        };
        let raw = if spec_source == "-" {
            let mut buf = String::new();
            io::stdin()
                .read_to_string(&mut buf)
                .map_err(|e| Failure::job(format!("Failed to read spec from stdin: {e}")))?;
            buf
        } else {
            fs::read_to_string(Path::new(spec_source))
                .map_err(|e| Failure::job(format!("Failed to read spec file: {e}")))?
        };
        let parsed: Value = serde_json::from_str(raw.trim().trim_start_matches('\u{feff}'))
            .map_err(|e| Failure::job(format!("Invalid JSON spec: {e}")))?;
        let args_map: Map<String, Value> = parsed
            .as_object()
            .cloned()
            .ok_or_else(|| Failure::job("JSON spec root must be an object"))?;

        let edition = match env::var("FFCRAFT_EDITION")
            .ok()
            .filter(|v| !v.is_empty())
            .or_else(|| env::var("FFGUITOOL_EDITION").ok().filter(|v| !v.is_empty()))
            .as_deref()
        {
            Some("free") => libff::Edition::Free,
            _ => libff::Edition::Pro,
        };
        let engine = libff::Engine::new(libff::EngineConfig {
            edition,
            ..Default::default()
        })
        .map_err(Failure::runtime)?;
        if engine.runtime().backend == "unavailable" {
            return Err(Failure::runtime("Build with native-ffmpeg"));
        }
        let cancel = Cancellation::default();
        let token = cancel.clone();
        let _ = ctrlc::set_handler(move || token.cancel());
        let mut result = engine_ops::run_exec_op(op, args_map, &engine, &cancel).map_err(|e| {
            if cancel.is_cancelled() {
                Failure::new("cancelled", e, 130)
            } else {
                Failure::new("exec_failed", e, 1)
            }
        })?;
        if let Some(obj) = result.as_object_mut() {
            obj.entry("version".to_owned()).or_insert_with(|| json!(1));
        }
        emit(result)?;
        return Ok(0);
    }
    let path = match (command, rest) {
        ("convert", [flag]) if flag == "--help" || flag == "-h" => {
            println!("{HELP}");
            return Ok(0);
        }
        ("capabilities", []) => None,
        ("capabilities", [flag]) if flag == "--json" => None,
        ("convert", [path, ..]) => Some(Path::new(path)),
        ("probe", [path]) => Some(Path::new(path)),
        ("probe", [path, flag]) if flag == "--json" => Some(Path::new(path)),
        ("plan" | "run", [flag, path]) if flag == "--job" => Some(Path::new(path)),
        ("plan", [flag, path, mode]) if flag == "--job" && mode == "--json" => {
            Some(Path::new(path))
        }
        ("run", [flag, path, mode]) if flag == "--job" && mode == "--jsonl" => {
            Some(Path::new(path))
        }
        _ => {
            return Err(Failure::new("invalid_arguments", "See ffc --help", 2));
        }
    };
    let edition = match env::var("FFCRAFT_EDITION")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| env::var("FFGUITOOL_EDITION").ok().filter(|v| !v.is_empty()))
        .as_deref()
    {
        Some("free") => libff::Edition::Free,
        _ => libff::Edition::Pro,
    };
    let engine = libff::Engine::new(libff::EngineConfig {
        edition,
        ..Default::default()
    })
    .map_err(Failure::runtime)?;
    if engine.runtime().backend == "unavailable" {
        return Err(Failure::runtime("Build with native-ffmpeg"));
    }
    let Some(path) = path else {
        emit(capabilities(&engine)?)?;
        return Ok(0);
    };
    let cancel = Cancellation::default();
    let token = cancel.clone();
    ctrlc::set_handler(move || token.cancel()).map_err(|e| Failure::new("signal_handler", e, 1))?;
    if command == "probe" {
        core::ensure_platform_image_decoders();
        if path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            let pdf = engine
                .probe_pdf(path)
                .map_err(|e| Failure::new("probe_failed", e, 1))?;
            emit(json!({"version":1,"pdf":pdf}))?;
            return Ok(0);
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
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
            let img =
                libff::probe_raster_image(path).map_err(|e| Failure::new("probe_failed", e, 1))?;
            emit(json!({"version":1,"image":img}))?;
            return Ok(0);
        }
        match engine
            .probe(path)
            .and_then(|task| task.wait_with(|| cancel.is_cancelled(), |_| {}))
        {
            Ok(report) => {
                emit(json!({"version":1,"media":report}))?;
                return Ok(0);
            }
            Err(e) => {
                if !cancel.is_cancelled()
                    && let Ok(img) = libff::probe_raster_image(path)
                {
                    emit(json!({"version":1,"image":img}))?;
                    return Ok(0);
                }
                return Err(if cancel.is_cancelled() {
                    Failure::new("cancelled", e, 130)
                } else {
                    Failure::new("probe_failed", e, 1)
                });
            }
        }
    }
    let (requests, options) = if command == "convert" {
        job::single(path, &rest[1..])?
    } else {
        job::load(path)?
    };
    let inputs: Vec<_> = requests.iter().map(|r| r.input.clone()).collect();
    let mut protected = inputs.clone();
    if command != "convert" {
        protected.push(path.to_path_buf());
    }
    let plan = core::plan(requests, &protected, &options, &cancel);
    if command == "plan" {
        preview(plan, &engine, &cancel, &inputs)
    } else {
        run(plan, &engine, &cancel, &inputs)
    }
}

pub fn entry() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match dispatch(&args) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            let _ = emit(
                json!({"version":1,"event":"error","code":error.code,"message":error.message}),
            );
            ExitCode::from(error.exit)
        }
    }
}
