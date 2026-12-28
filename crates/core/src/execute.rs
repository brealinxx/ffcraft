use crate::{
    Cancellation, Goal, MediaInfo, Result, Settings, Tools, VideoCodec, arguments, output_name,
    probe, process,
};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
#[derive(Clone, Debug)]
pub struct Request {
    pub id: u64,
    pub input: PathBuf,
    pub settings: Settings,
}
#[derive(Clone, Debug)]
pub struct OutputOptions {
    pub directory: Option<PathBuf>,
    pub pattern: String,
}
impl Default for OutputOptions {
    fn default() -> Self {
        Self {
            directory: None,
            pattern: "{name}_FFCraft_{label}".into(),
        }
    }
}
#[derive(Debug)]
pub struct Planned {
    pub request: Request,
    pub output: PathBuf,
}
pub struct BatchPlan {
    pub entries: Vec<(u64, Result<Planned>)>,
}
/// Shared by concurrent workspace batches. Planning has already canonicalized each parent.
#[derive(Clone, Default)]
pub struct OutputReservations(Arc<Mutex<HashSet<String>>>);

pub struct ReservedOutputs {
    registry: OutputReservations,
    keys: Vec<String>,
}

impl OutputReservations {
    pub fn reserve(&self, plan: &mut BatchPlan) -> ReservedOutputs {
        let mut active = self.0.lock().unwrap_or_else(|error| error.into_inner());
        let mut keys = Vec::new();
        for (_, entry) in &mut plan.entries {
            if let Ok(planned) = entry {
                let key = position_key(&planned.output);
                if active.insert(key.clone()) {
                    keys.push(key);
                } else {
                    *entry = Err(format!(
                        "输出路径已预留 / Output already reserved: {}",
                        planned.output.display()
                    ));
                }
            }
        }
        ReservedOutputs {
            registry: self.clone(),
            keys,
        }
    }
}

impl Drop for ReservedOutputs {
    fn drop(&mut self) {
        let mut active = self
            .registry
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for key in &self.keys {
            active.remove(key);
        }
    }
}
#[derive(Clone, Debug)]
pub enum Outcome {
    Completed {
        output: PathBuf,
        bytes: u64,
        warning: Option<String>,
    },
    Failed(String),
    Cancelled,
}
#[derive(Clone, Debug)]
pub enum Event {
    Started(u64),
    Progress(u64, f64),
    Finished(u64, Outcome),
}
/// Resolve an existing ancestor, then normalize the missing suffix. Protection
/// is about queue positions as well as the identity of currently existing files.
fn protected_position(path: &Path) -> Result<PathBuf> {
    use std::path::Component;
    let absolute = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(path)
    };
    let ancestor = absolute
        .ancestors()
        .find(|p| p.exists())
        .ok_or("Cannot resolve protected input parent")?;
    let mut resolved = crate::canonicalize_clean(ancestor).map_err(|e| e.to_string())?;
    let clean_ancestor = crate::strip_windows_verbatim(ancestor);
    let clean_absolute = crate::strip_windows_verbatim(&absolute);
    let suffix = clean_absolute
        .strip_prefix(&clean_ancestor)
        .or_else(|_| absolute.strip_prefix(ancestor))
        .map_err(|e| e.to_string())?;
    for part in suffix.components() {
        match part {
            Component::Normal(p) => resolved.push(p),
            Component::ParentDir => {
                resolved.pop();
            }
            Component::CurDir => {}
            _ => return Err("Invalid protected path suffix".into()),
        }
    }
    Ok(resolved)
}
fn position_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}
/// Reserve every destination before starting any subprocess. Requests own frozen settings.
/// W1 intentionally has no overwrite option: existing files (including aliases/hardlinks)
/// are always rejected, both during planning and at atomic publication.
pub fn plan(
    requests: Vec<Request>,
    protected_inputs: &[PathBuf],
    options: &OutputOptions,
    cancel: &Cancellation,
) -> BatchPlan {
    let mut reserved = HashSet::new();
    let protected: Result<HashSet<_>> = protected_inputs
        .iter()
        .map(|p| protected_position(p).map(|p| position_key(&p)))
        .collect();
    let combine_action = (requests.len() >= 2
        && requests.iter().all(|r| {
            r.settings.format == crate::Format::Pdf
                && r.settings.pdf.action.combines_multiple_inputs()
                && r.settings.pdf.action == requests[0].settings.pdf.action
        }))
    .then(|| requests[0].settings.pdf.action);
    let mut shared_combine_output: Option<PathBuf> = None;

    let entries = requests
        .into_iter()
        .map(|r| {
            let id = r.id;
            let result = (|| {
                cancel.check()?;
                let protected = protected.as_ref().map_err(Clone::clone)?;
                r.settings.validate()?;
                let input = crate::canonicalize_clean(&r.input).map_err(|e| e.to_string())?;
                if !input.is_file() {
                    return Err("Input is not a file".into());
                }
                if combine_action.is_some()
                    && let Some(shared) = shared_combine_output.clone()
                {
                    return Ok(Planned {
                        request: Request { input, ..r },
                        output: shared,
                    });
                }
                let directory = options.directory.clone().unwrap_or_else(|| {
                    input
                        .parent()
                        .unwrap_or(Path::new("."))
                        .join("FFCraft-output")
                });
                if !directory.is_absolute() {
                    return Err("输出目录必须是绝对路径 / Output directory must be absolute".into());
                }
                let ancestor = directory
                    .ancestors()
                    .find(|p| p.exists())
                    .ok_or("Output parent is unavailable")?;
                if !ancestor.is_dir() {
                    return Err(format!(
                        "Output parent is not a directory: {}",
                        ancestor.display()
                    ));
                }
                let output = protected_position(&directory)?.join(output_name(
                    &input,
                    &options.pattern,
                    &r.settings,
                )?);
                if protected.contains(&position_key(&output)) {
                    return Err(
                        "输出与队列输入位置相同 / Output aliases a protected input position".into(),
                    );
                }
                if output.exists() {
                    if protected_inputs
                        .iter()
                        .any(|p| same_file::is_same_file(p, &output).unwrap_or(false))
                    {
                        return Err("输出与队列输入相同 / Output aliases an input".into());
                    }
                    return Err(format!(
                        "输出已存在，不覆盖 / Output exists: {}",
                        output.display()
                    ));
                }
                // Conservatively reserve case-insensitively on all platforms for Windows parity.
                if !reserved.insert(position_key(&output)) {
                    return Err(format!(
                        "批次输出重名 / Duplicate batch output: {}",
                        output.display()
                    ));
                }
                if combine_action.is_some() {
                    shared_combine_output = Some(output.clone());
                }
                Ok(Planned {
                    request: Request { input, ..r },
                    output,
                })
            })();
            (id, result)
        })
        .collect();
    BatchPlan { entries }
}
fn prepare_output(output: &Path) -> Result<&Path> {
    let parent = output.parent().ok_or("Missing output parent")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    Ok(parent)
}
fn process_one(
    plan: Planned,
    tools: &Tools,
    cancel: &Cancellation,
    emit: &mut impl FnMut(Event),
) -> Result<Outcome> {
    cancel.check()?;
    let info = probe(tools, &plan.request.input, cancel)?;
    let duration = plan.request.settings.duration(info.duration)?;
    let parent = prepare_output(&plan.output)?;
    let temporary = tempfile::Builder::new()
        .prefix(".ffcraft-")
        .suffix(&format!(".{}", plan.request.settings.format.extension()))
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?;
    let args = arguments(
        &plan.request.input,
        temporary.path(),
        &plan.request.settings,
        &info,
    )?;
    let run = |args: &[std::ffi::OsString],
               start: f64,
               end: f64,
               emit: &mut dyn FnMut(Event)|
     -> Result<()> {
        let output = process::run(
            &tools.ffmpeg,
            args,
            cancel,
            Duration::from_secs(24 * 3600),
            |time| {
                emit(Event::Progress(
                    plan.request.id,
                    if duration > 0. {
                        start + (end - start) * (time / duration).clamp(0., 1.)
                    } else {
                        0.
                    },
                ));
            },
        )?;
        if !output.success {
            return Err(format!(
                "FFmpeg (exit {:?}): {}",
                output.exit_code, output.stderr
            ));
        }
        cancel.check()
    };
    let settings = &plan.request.settings;
    let image_budget = settings.image_target_kib > 0.;
    let target_bytes = if image_budget {
        Some(settings.image_target_kib * 1024.)
    } else {
        settings.target_mib(&info).map(|mib| mib * 1024. * 1024.)
    };
    let first_end = if target_bytes.is_some() { 0.83 } else { 0.98 };
    if image_budget {
        let mut attempts = 0;
        select_image_output(&plan.request, &info, temporary.path(), |path, candidate| {
            let args = arguments(&plan.request.input, path, candidate, &info)?;
            emit(Event::Progress(plan.request.id, f64::from(attempts) / 28.));
            attempts += 1;
            run(&args, 0., 0., &mut |_| {})
        })?;
    } else if settings.two_pass {
        let directory = tempfile::Builder::new()
            .prefix(".ffcraft-passes-")
            .tempdir_in(plan.output.parent().ok_or("Missing output parent")?)
            .map_err(|e| e.to_string())?;
        let log = directory.path().join("pass");
        run(
            &crate::command::pass_arguments(&args, 1, &log),
            0.,
            first_end * 0.45,
            emit,
        )?;
        run(
            &crate::command::pass_arguments(&args, 2, &log),
            first_end * 0.45,
            first_end,
            emit,
        )?;
    } else {
        run(&args, 0., first_end, emit)?;
    }
    let bytes = temporary
        .as_file()
        .metadata()
        .map_err(|e| e.to_string())?
        .len();
    if !image_budget
        && let Some(target) = target_bytes
        && bytes as f64 > target
    {
        let rate = crate::command::budgeted_rate(settings, &info)?;
        let corrected_rate = (rate as f64 * target / bytes as f64 * 0.92).max(16.) as u32;
        if corrected_rate < rate {
            let mut corrected = settings.clone();
            corrected.goal = Goal::Bitrate(corrected_rate);
            corrected.two_pass = false;
            let args = arguments(&plan.request.input, temporary.path(), &corrected, &info)?;
            run(&args, first_end, 0.98, emit)?;
        }
    }
    cancel.check()?;
    let verified = probe(tools, temporary.path(), cancel)?;
    validate_output(&plan.request.settings, &info, &verified)?;
    cancel.check()?;
    temporary.as_file().sync_all().map_err(|e| e.to_string())?;
    cancel.check()?;
    // persist_noclobber uses atomic no-replace publication; a competing file wins.
    temporary
        .persist_noclobber(&plan.output)
        .map_err(|e| format!("提交失败（原文件保留） / Commit refused: {e}"))?;
    let warning = target_bytes
        .filter(|target| verified.bytes as f64 > *target)
        .map(|_| "未达到目标体积 / Target size exceeded".into());
    Ok(Outcome::Completed {
        output: plan.output,
        bytes: verified.bytes,
        warning,
    })
}
fn select_image_output(
    request: &Request,
    info: &MediaInfo,
    output: &Path,
    mut encode: impl FnMut(&Path, &Settings) -> Result<()>,
) -> Result<()> {
    let mut settings = request.settings.clone();
    let Goal::Quality(max_quality) = settings.goal else {
        return Err("Invalid image quality".into());
    };
    let target = settings.image_target_kib * 1024.;
    let lossless = settings.format == crate::Format::Png
        || (settings.format == crate::Format::Webp && settings.webp_lossless);
    if settings.format == crate::Format::Png {
        settings.png_level = 9;
    }
    let candidate = tempfile::Builder::new()
        .prefix(".ffcraft-image-")
        .suffix(&format!(".{}", settings.format.extension()))
        .tempfile_in(output.parent().ok_or("Missing image output parent")?)
        .map_err(|e| e.to_string())?;
    let candidate = candidate.into_temp_path();
    let mut best_bytes = u64::MAX;
    let mut best_quality = 0;
    let height = if settings.max_height == 0 {
        info.height
    } else {
        settings.max_height.min(info.height)
    };
    for level in 0..6 {
        if level > 0 {
            if !settings.allow_image_resize || height <= 128 || settings.max_height == 128 {
                break;
            }
            settings.max_height = ((f64::from(height) * 0.75_f64.powi(level)) as u32).max(128);
        }
        let (mut low, mut high) = (1, i32::from(max_quality));
        let mut quality = high;
        for _ in 0..7 {
            settings.goal = Goal::Quality(quality as u8);
            encode(&candidate, &settings)?;
            let bytes = fs::metadata(&candidate).map_err(|e| e.to_string())?.len();
            if bytes == 0 {
                return Err("空图片 / Empty image output".into());
            }
            let fits = bytes as f64 <= target;
            if (fits && (best_bytes as f64 > target || quality > best_quality))
                || (best_bytes as f64 > target && bytes < best_bytes)
            {
                fs::copy(&candidate, output).map_err(|e| e.to_string())?;
                best_bytes = bytes;
                best_quality = quality;
            }
            if fits {
                low = quality + 1;
            } else {
                high = quality - 1;
            }
            if lossless || low > high {
                break;
            }
            quality = (low + high) / 2;
        }
        if best_bytes as f64 <= target {
            break;
        }
    }
    Ok(())
}
fn validate_output(s: &Settings, input: &MediaInfo, output: &MediaInfo) -> Result<()> {
    if output.bytes == 0
        || (s.format.audio_only() && !output.has_audio)
        || (!s.format.audio_only()
            && (!output.has_video || output.width == 0 || output.height == 0))
    {
        return Err("输出验证失败 / Output validation failed".into());
    }
    if s.format.mode() == crate::Mode::Media
        && !s.audio_trim_silence
        && input.duration > 0.
        && output.duration < s.duration(input.duration)? * 0.88
    {
        return Err("输出时长异常 / Output duration too short".into());
    }
    Ok(())
}
pub fn execute(plan: BatchPlan, tools: &Tools, cancel: &Cancellation, mut emit: impl FnMut(Event)) {
    for (id, entry) in plan.entries {
        if cancel.is_cancelled() {
            emit(Event::Finished(id, Outcome::Cancelled));
            continue;
        }
        emit(Event::Started(id));
        let result = entry.and_then(|plan| process_one(plan, tools, cancel, &mut emit));
        let outcome = match result {
            Ok(o) => o,
            Err(_) if cancel.is_cancelled() => Outcome::Cancelled,
            Err(e) => Outcome::Failed(e),
        };
        emit(Event::Finished(id, outcome));
    }
}

pub fn execute_native(
    plan: BatchPlan,
    engine: &crate::libff::Engine,
    cancel: &Cancellation,
    mut emit: impl FnMut(Event),
) {
    // Check if this batch is a multi-input PDF combine action (Merge or FromImages with >= 2 entries).
    let combine_action = plan
        .entries
        .iter()
        .find_map(|(_, e)| e.as_ref().ok())
        .filter(|p| {
            p.request.settings.format == crate::Format::Pdf
                && p.request.settings.pdf.action.combines_multiple_inputs()
        })
        .map(|p| p.request.settings.pdf.action);

    if combine_action.is_some() && plan.entries.len() >= 2 {
        let first_err = plan
            .entries
            .iter()
            .find_map(|(_, e)| e.as_ref().err().cloned());
        if let Some(err) = first_err {
            for (id, entry) in plan.entries {
                emit(Event::Started(id));
                let msg = entry.err().unwrap_or_else(|| err.clone());
                emit(Event::Finished(id, Outcome::Failed(msg)));
            }
            return;
        }
        let mut ids = Vec::with_capacity(plan.entries.len());
        let mut inputs = Vec::with_capacity(plan.entries.len());
        let mut first_plan: Option<Planned> = None;
        for (id, entry) in plan.entries {
            ids.push(id);
            if let Ok(planned) = entry {
                inputs.push(planned.request.input.clone());
                if first_plan.is_none() {
                    first_plan = Some(planned);
                }
            }
        }
        for &id in &ids {
            emit(Event::Started(id));
        }
        let result = if let Some(first) = first_plan {
            let settings = &first.request.settings;
            let p = &settings.pdf;
            let mut progress_cb = |f: f64| {
                for &id in &ids {
                    emit(Event::Progress(id, f));
                }
            };
            match p.action {
                crate::PdfAction::Merge => crate::pdf::pdf_merge(
                    engine,
                    &inputs,
                    &first.output,
                    crate::libff::PdfMergeOptions {
                        strip_metadata: settings.clear_metadata,
                    },
                    cancel,
                    &mut progress_cb,
                ),
                crate::PdfAction::FromImages => crate::pdf::images_to_pdf(
                    engine,
                    &inputs,
                    &first.output,
                    crate::libff::ImagesToPdfOptions {
                        page_size: p.page_size,
                        orientation: p.orientation,
                        margin_pt: p.margin_pt,
                        jpeg_quality: p.jpeg_quality,
                    },
                    cancel,
                    &mut progress_cb,
                ),
                _ => unreachable!(),
            }
        } else {
            Err("无有效输入文件 / No valid input files".into())
        };
        for &id in &ids {
            let outcome = match &result {
                Ok(res) => Outcome::Completed {
                    output: res.output.clone(),
                    bytes: res.bytes,
                    warning: None,
                },
                Err(_) if cancel.is_cancelled() => Outcome::Cancelled,
                Err(err) => Outcome::Failed(err.clone()),
            };
            emit(Event::Finished(id, outcome));
        }
        return;
    }

    for (id, entry) in plan.entries {
        if cancel.is_cancelled() {
            emit(Event::Finished(id, Outcome::Cancelled));
            continue;
        }
        emit(Event::Started(id));
        let outcome = match entry {
            Ok(planned) => process_one_native(planned, engine, cancel, &mut emit),
            Err(error) => Err(error),
        };
        let outcome = match outcome {
            Ok(value) => value,
            Err(_) if cancel.is_cancelled() => Outcome::Cancelled,
            Err(error) => Outcome::Failed(error),
        };
        emit(Event::Finished(id, outcome));
    }
}

fn process_one_native(
    plan: Planned,
    engine: &crate::libff::Engine,
    cancel: &Cancellation,
    emit: &mut impl FnMut(Event),
) -> Result<Outcome> {
    cancel.check()?;
    if plan.request.settings.format == crate::Format::Pdf {
        return crate::pdf::process_pdf_single(
            engine,
            &plan.request.input,
            &plan.output,
            &plan.request.settings,
            cancel,
            |v| emit(Event::Progress(plan.request.id, v)),
        );
    }
    if crate::metadata::should_use_rust_image_pipeline(&plan.request.input, &plan.request.settings)
    {
        return crate::metadata::process_raster_image_native(
            engine,
            &plan.request.input,
            &plan.output,
            &plan.request.settings,
            cancel,
            |v| emit(Event::Progress(plan.request.id, v)),
        );
    }
    let info = crate::media::probe_native(engine, &plan.request.input, cancel)?;
    let parent = prepare_output(&plan.output)?;
    // If input is a WIC/SVG/Icon/GPU-texture format that FFmpeg cannot demux directly (e.g., `.jxr`
    // -> `.jxl` / `.jp2` / `.exr` / `.hdr` or lossy `.webp`), transparently stage a lossless PNG
    // so every input image format converts cleanly to every FFmpeg output image format.
    let in_ext = plan
        .request
        .input
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let _staged_png: Option<tempfile::TempPath> = if matches!(
        in_ext.as_str(),
        "jxr" | "wdp" | "hdp" | "svg" | "icns" | "ico" | "cur" | "ktx2" | "dxt5lz4"
    ) {
        crate::ensure_platform_image_decoders();
        let staged = tempfile::Builder::new()
            .prefix(".ffcraft-stage-")
            .suffix(".png")
            .tempfile_in(parent)
            .map_err(|e| e.to_string())?
            .into_temp_path();
        let stage_opts = crate::libff::RasterImageOptions {
            format: crate::libff::RasterFormat::Png,
            png_level: 1,
            overwrite: true,
            ..Default::default()
        };
        engine
            .convert_raster_image(&plan.request.input, &staged, stage_opts)
            .map_err(|e| e.to_string())?
            .wait_with(|| cancel.is_cancelled(), |_| {})
            .map_err(|e| e.to_string())?;
        Some(staged)
    } else {
        None
    };
    let effective_input: &Path = _staged_png
        .as_deref()
        .unwrap_or(plan.request.input.as_path());
    let temporary = tempfile::Builder::new()
        .prefix(".ffcraft-")
        .suffix(&format!(".{}", plan.request.settings.format.extension()))
        .tempfile_in(parent)
        .map_err(|error| error.to_string())?;
    let temporary = temporary.into_temp_path();
    let mut effective_settings = plan.request.settings.clone();
    if effective_settings.auto_crop
        && effective_settings.crop.is_empty()
        && !effective_settings.format.audio_only()
        && !effective_settings.stream_copy
        && info.has_video
    {
        let sample_t = if info.duration > 1.0 {
            (info.duration * 0.25).min(15.0)
        } else {
            0.0
        };
        let libff_cancel = cancel.libff_token();
        if let Ok(detected) = engine.detect_crop(&plan.request.input, sample_t, &libff_cancel)
            && !detected.is_empty()
        {
            effective_settings.crop = crate::Crop {
                top: detected.top,
                bottom: detected.bottom,
                left: detected.left,
                right: detected.right,
            };
        }
    }
    if !effective_settings.clear_metadata
        && !effective_settings.metadata_strip_categories.is_empty()
        && let Ok(meta_report) =
            crate::metadata::inspect_metadata(engine, &plan.request.input, cancel)
    {
        let strip_opts = crate::libff::MetadataStripOptions {
            remove_all: false,
            categories: effective_settings.metadata_strip_categories.clone(),
            entry_ids: effective_settings.metadata_strip_keys.clone(),
            preserve_orientation: effective_settings.preserve_orientation,
            preserve_icc_profile: effective_settings.preserve_icc_profile,
            overwrite: true,
        };
        let (_, mut resolved_keys) =
            crate::libff::keys_to_strip_for_probe(&meta_report, &strip_opts);
        for k in &effective_settings.metadata_strip_keys {
            if !resolved_keys.iter().any(|r| r.eq_ignore_ascii_case(k)) {
                resolved_keys.push(k.clone());
            }
        }
        effective_settings.metadata_strip_keys = resolved_keys;
    }
    let settings = &effective_settings;
    let target = if settings.image_target_kib > 0. {
        Some(settings.image_target_kib * 1024.)
    } else {
        settings.target_mib(&info).map(|m| m * 1024. * 1024.)
    };
    let encode = |path: &Path, settings: &Settings, progress: &mut dyn FnMut(f64)| -> Result<()> {
        cancel.check()?;
        let options = native_options(settings, &info)?;
        engine
            .transcode(effective_input, path, options)
            .map_err(|e| e.to_string())?
            .wait_with(
                || cancel.is_cancelled(),
                |update| {
                    if let Some(v) = update.fraction {
                        progress(v.clamp(0., 1.));
                    }
                },
            )
            .map_err(|e| e.to_string())?;
        cancel.check()
    };
    if settings.image_target_kib > 0. {
        let mut attempts = 0;
        select_image_output(&plan.request, &info, &temporary, |path, candidate| {
            emit(Event::Progress(plan.request.id, f64::from(attempts) / 28.));
            attempts += 1;
            encode(path, candidate, &mut |_| {})
        })?;
    } else {
        let end = if target.is_some() { 0.83 } else { 0.98 };
        encode(&temporary, settings, &mut |v| {
            emit(Event::Progress(plan.request.id, v * end))
        })?;
        let bytes = fs::metadata(&temporary).map_err(|e| e.to_string())?.len();
        if let Some(target) = target
            && bytes as f64 > target
        {
            let rate = crate::command::budgeted_rate(settings, &info)?;
            let smaller = (rate as f64 * target / bytes as f64 * 0.92).max(16.) as u32;
            if smaller < rate {
                let mut retry = settings.clone();
                retry.goal = Goal::Bitrate(smaller);
                retry.two_pass = false;
                encode(&temporary, &retry, &mut |v| {
                    emit(Event::Progress(plan.request.id, end + (0.98 - end) * v))
                })?;
            }
        }
    }
    let verified = crate::media::probe_native(engine, &temporary, cancel)?;
    validate_output(&plan.request.settings, &info, &verified)?;
    fs::File::options()
        .write(true)
        .open(&temporary)
        .map_err(|e| e.to_string())?
        .sync_all()
        .map_err(|error| error.to_string())?;
    cancel.check()?;
    temporary
        .persist_noclobber(&plan.output)
        .map_err(|error| format!("提交失败（原文件保留） / Commit refused: {error}"))?;
    Ok(Outcome::Completed {
        output: plan.output,
        bytes: verified.bytes,
        warning: target
            .filter(|t| verified.bytes as f64 > *t)
            .map(|_| "未达到目标体积 / Target size exceeded".into()),
    })
}

pub fn native_options(
    settings: &Settings,
    info: &MediaInfo,
) -> Result<crate::libff::TranscodeOptions> {
    crate::command::validate_streams(settings, info)?;
    settings.duration(info.duration)?;
    let goal = match settings.goal {
        Goal::Quality(value) => value,
        Goal::Bitrate(_) => 23,
        Goal::TargetMiB(_) | Goal::SourcePercent(_) => 23,
        Goal::AudioBitrate => 23,
    };
    Ok(crate::libff::TranscodeOptions {
        video_codec: match settings.codec {
            VideoCodec::H264 => crate::libff::VideoEncoder::H264,
            VideoCodec::H265 => crate::libff::VideoEncoder::H265,
            VideoCodec::Vp9 => crate::libff::VideoEncoder::Vp9,
            VideoCodec::Av1 => crate::libff::VideoEncoder::Av1,
        },
        hardware_acceleration: match settings.hw_accel {
            crate::HardwareAccel::Software => crate::libff::HardwareAcceleration::Software,
            crate::HardwareAccel::Auto => crate::libff::HardwareAcceleration::Auto,
            crate::HardwareAccel::Nvenc => crate::libff::HardwareAcceleration::Nvenc,
            crate::HardwareAccel::Amf => crate::libff::HardwareAcceleration::Amf,
            crate::HardwareAccel::MediaFoundation => {
                crate::libff::HardwareAcceleration::MediaFoundation
            }
            crate::HardwareAccel::VideoToolbox => crate::libff::HardwareAcceleration::VideoToolbox,
        },
        crf: goal,
        video_bitrate_kbps: match settings.goal {
            Goal::Bitrate(rate) => Some(rate),
            Goal::SourcePercent(_) | Goal::TargetMiB(_) => {
                Some(crate::command::budgeted_rate(settings, info)?)
            }
            _ => None,
        },
        png_level: settings.png_level,
        max_width: (settings.max_width != 0).then_some(settings.max_width),
        preset: settings.encoder_preset.as_str().into(),
        tune: settings.encoder_tune.as_str().map(str::to_owned),
        profile: (!settings.encoder_profile.trim().is_empty())
            .then(|| settings.encoder_profile.trim().to_owned()),
        ten_bit: settings.ten_bit,
        extra_encoder_options: settings.extra_options.clone(),
        copy_audio: matches!(settings.audio, crate::Audio::Copy | crate::Audio::Transcode),
        overwrite: true,
        output_format: match settings.format {
            crate::Format::Mp4 => crate::libff::OutputFormat::Mp4,
            crate::Format::Mkv => crate::libff::OutputFormat::Mkv,
            crate::Format::Mov => crate::libff::OutputFormat::Mov,
            crate::Format::Avi => crate::libff::OutputFormat::Avi,
            crate::Format::Webm => crate::libff::OutputFormat::Webm,
            crate::Format::Gif => crate::libff::OutputFormat::Gif,
            crate::Format::M4a => crate::libff::OutputFormat::M4a,
            crate::Format::Mp3 => crate::libff::OutputFormat::Mp3,
            crate::Format::Aac => crate::libff::OutputFormat::Aac,
            crate::Format::Wav => crate::libff::OutputFormat::Wav,
            crate::Format::Flac => crate::libff::OutputFormat::Flac,
            crate::Format::Ogg => crate::libff::OutputFormat::Ogg,
            crate::Format::Opus => crate::libff::OutputFormat::Opus,
            crate::Format::Jpeg => crate::libff::OutputFormat::Jpeg,
            crate::Format::Png => crate::libff::OutputFormat::Png,
            crate::Format::Webp => crate::libff::OutputFormat::Webp,
            crate::Format::Avif
            | crate::Format::Jxr
            | crate::Format::Ico
            | crate::Format::Icns
            | crate::Format::Bmp
            | crate::Format::Tiff
            | crate::Format::Tga
            | crate::Format::Qoi
            | crate::Format::Dds
            | crate::Format::Ktx2
            | crate::Format::Pdf => {
                return Err(
                    "该格式请走内置纯 Rust 图像/图标/PDF 管线 / Format uses the pure-Rust image/icon/PDF pipeline"
                        .into(),
                );
            }
        },
        audio_mode: match settings.audio {
            crate::Audio::Copy => crate::libff::AudioMode::Copy,
            crate::Audio::Remove => crate::libff::AudioMode::Remove,
            crate::Audio::Transcode => crate::libff::AudioMode::Transcode,
        },
        audio_codec: match settings.audio_codec {
            crate::AudioCodec::Auto => crate::libff::AudioCodecChoice::Auto,
            crate::AudioCodec::Aac => crate::libff::AudioCodecChoice::Aac,
            crate::AudioCodec::Opus => crate::libff::AudioCodecChoice::Opus,
            crate::AudioCodec::Mp3 => crate::libff::AudioCodecChoice::Mp3,
            crate::AudioCodec::Ac3 => crate::libff::AudioCodecChoice::Ac3,
            crate::AudioCodec::Eac3 => crate::libff::AudioCodecChoice::Eac3,
            crate::AudioCodec::Flac => crate::libff::AudioCodecChoice::Flac,
            crate::AudioCodec::Vorbis => crate::libff::AudioCodecChoice::Vorbis,
            crate::AudioCodec::Pcm => crate::libff::AudioCodecChoice::Pcm,
        },
        audio_bit_depth: settings.audio_bit_depth,
        audio_bitrate_kbps: settings.audio_kbps,
        audio_mixdown: match settings.audio_mixdown {
            crate::AudioMixdown::Original => crate::libff::AudioMixdown::Original,
            crate::AudioMixdown::Mono => crate::libff::AudioMixdown::Mono,
            crate::AudioMixdown::Stereo => crate::libff::AudioMixdown::Stereo,
            crate::AudioMixdown::Surround51 => crate::libff::AudioMixdown::Surround51,
        },
        audio_sample_rate: (settings.audio_sample_rate != 0).then_some(settings.audio_sample_rate),
        audio_gain_db: settings.audio_gain_db,
        audio_normalize: settings.audio_normalize,
        audio_compress: settings.audio_compress,
        audio_highpass_hz: settings.audio_highpass_hz,
        audio_remove_vocals: settings.audio_remove_vocals,
        audio_delay_ms: settings.audio_delay_ms,
        audio_fade_in_seconds: settings.audio_fade_in,
        audio_fade_out_seconds: settings.audio_fade_out,
        audio_trim_silence: settings.audio_trim_silence,
        audio_silence_threshold_db: settings.audio_silence_threshold_db,
        audio_tracks: match settings.audio_tracks {
            crate::AudioTracks::First => crate::libff::AudioTrackSelection::First,
            crate::AudioTracks::All => crate::libff::AudioTrackSelection::All,
            crate::AudioTracks::Index(idx) => crate::libff::AudioTrackSelection::Index(idx),
        },
        external_audio: (!settings.external_audio_path.trim().is_empty()).then(|| {
            crate::libff::ExternalAudioTrack {
                path: PathBuf::from(settings.external_audio_path.trim()),
                mode: match settings.external_audio_mode {
                    crate::ExternalAudioMode::Replace => crate::libff::ExternalAudioMode::Replace,
                    crate::ExternalAudioMode::Mix => crate::libff::ExternalAudioMode::Mix,
                },
                volume_db: settings.external_audio_volume_db,
                loop_audio: settings.external_audio_loop,
            }
        }),
        cover_art_path: (!settings.cover_art_path.trim().is_empty())
            .then(|| PathBuf::from(settings.cover_art_path.trim())),
        preserve_cover_art: settings.preserve_cover_art,
        subtitle_mode: match settings.subtitles {
            crate::Subtitles::None => crate::libff::SubtitleMode::None,
            crate::Subtitles::CopyFirst => crate::libff::SubtitleMode::CopyFirst,
            crate::Subtitles::CopyAll => crate::libff::SubtitleMode::CopyAll,
            crate::Subtitles::BurnFirst => crate::libff::SubtitleMode::BurnFirst,
        },
        subtitle_burn_in: (!settings.subtitle_burn_in.trim().is_empty()).then(|| {
            crate::libff::SubtitleBurnIn {
                path: PathBuf::from(settings.subtitle_burn_in.trim()),
                font_size: (settings.subtitle_font_size > 0).then_some(settings.subtitle_font_size),
                margin_v: (settings.subtitle_margin_v > 0).then_some(settings.subtitle_margin_v),
                force_style: (!settings.subtitle_force_style.trim().is_empty())
                    .then(|| settings.subtitle_force_style.trim().to_owned()),
            }
        }),
        subtitle_embed_path: (!settings.subtitle_embed_path.trim().is_empty())
            .then(|| PathBuf::from(settings.subtitle_embed_path.trim())),
        watermark: (!settings.watermark_path.trim().is_empty()).then(|| {
            crate::libff::WatermarkOverlay {
                image_path: PathBuf::from(settings.watermark_path.trim()),
                position: map_watermark_position(settings.watermark_position),
                margin_px: settings.watermark_margin_px,
                opacity: settings.watermark_opacity,
                scale_percent: settings.watermark_scale_percent,
            }
        }),
        text_watermark: (!settings.text_watermark.trim().is_empty()).then(|| {
            crate::libff::TextWatermark {
                text: settings.text_watermark.trim().to_owned(),
                position: map_watermark_position(settings.text_watermark_position),
                font_size: settings.text_watermark_font_size,
                font_name: String::new(),
                color_hex: settings.text_watermark_color.clone(),
                opacity: settings.text_watermark_opacity,
                margin_px: settings.text_watermark_margin_px,
                outline: true,
            }
        }),
        aspect_ratio: map_aspect_ratio(settings.aspect_ratio),
        aspect_fit_mode: map_aspect_fit_mode(settings.aspect_fit_mode),
        blur_region: settings.blur_region.filter(|r| r.is_active()).map(|r| {
            crate::libff::BlurRegion {
                x: r.x,
                y: r.y,
                width: r.width,
                height: r.height,
                strength: r.strength,
                mosaic: r.mosaic,
            }
        }),
        video_fade_in_seconds: settings.video_fade_in,
        video_fade_out_seconds: settings.video_fade_out,
        speed: settings.speed,
        gif_palette: match settings.gif_palette {
            crate::GifPalette::Diff => crate::libff::GifPaletteMode::Diff,
            crate::GifPalette::Full => crate::libff::GifPaletteMode::Full,
            crate::GifPalette::Single => crate::libff::GifPaletteMode::Single,
        },
        gif_max_colors: settings.gif_max_colors,
        max_height: (settings.max_height != 0).then_some(settings.max_height),
        frame_rate: (settings.fps != 0).then_some(settings.fps),
        frame_rate_mode: match settings.fps_mode {
            crate::FrameRateMode::Constant => crate::libff::FrameRateMode::Constant,
            crate::FrameRateMode::Peak => crate::libff::FrameRateMode::Peak,
        },
        crop: crate::libff::CropMargins {
            top: settings.crop.top,
            bottom: settings.crop.bottom,
            left: settings.crop.left,
            right: settings.crop.right,
        },
        rotation: match settings.rotation {
            crate::Rotation::None => crate::libff::VideoRotation::None,
            crate::Rotation::Rotate90 => crate::libff::VideoRotation::Rotate90,
            crate::Rotation::Rotate180 => crate::libff::VideoRotation::Rotate180,
            crate::Rotation::Rotate270 => crate::libff::VideoRotation::Rotate270,
        },
        flip_horizontal: settings.flip_h,
        flip_vertical: settings.flip_v,
        deinterlace: match settings.deinterlace {
            crate::Deinterlace::Off => crate::libff::DeinterlaceMode::Off,
            crate::Deinterlace::Fast => crate::libff::DeinterlaceMode::Fast,
            crate::Deinterlace::Default => crate::libff::DeinterlaceMode::Default,
            crate::Deinterlace::Bob => crate::libff::DeinterlaceMode::Bob,
        },
        denoise: match settings.denoise {
            crate::Denoise::Off => crate::libff::DenoiseMode::Off,
            crate::Denoise::Light => crate::libff::DenoiseMode::Light,
            crate::Denoise::Medium => crate::libff::DenoiseMode::Medium,
            crate::Denoise::Strong => crate::libff::DenoiseMode::Strong,
        },
        sharpen: match settings.sharpen {
            crate::Sharpen::Off => crate::libff::SharpenMode::Off,
            crate::Sharpen::Light => crate::libff::SharpenMode::Light,
            crate::Sharpen::Medium => crate::libff::SharpenMode::Medium,
            crate::Sharpen::Strong => crate::libff::SharpenMode::Strong,
            crate::Sharpen::Adaptive => crate::libff::SharpenMode::Adaptive,
        },
        deband: settings.deband,
        colorspace_bt709: settings.colorspace_bt709,
        grayscale: settings.grayscale,
        brightness: settings.brightness,
        contrast: settings.contrast,
        saturation: settings.saturation,
        webp_lossless: settings.webp_lossless,
        web_optimize: settings.web_optimize,
        trim_start_seconds: settings.trim_start,
        trim_end_seconds: settings.trim_end,
        clear_metadata: settings.clear_metadata,
        keep_chapters: settings.keep_chapters,
        strip_metadata_keys: settings.metadata_strip_keys.clone(),
        stream_copy: settings.stream_copy,
        two_pass: settings.two_pass,
        alpha_split: settings.alpha_split,
        vfr_to_cfr: settings.vfr_to_cfr,
        hdr_tonemap: settings.hdr_tonemap,
        builtin_look: settings.builtin_look,
        lut_path: (!settings.lut_path.trim().is_empty())
            .then(|| PathBuf::from(settings.lut_path.trim())),
        lut_intensity: settings.lut_intensity,
    })
}

/// Build `TranscodeOptions` focused on visual filters, audio filters, and image compression for live preview.
pub fn preview_options(settings: &Settings) -> crate::libff::TranscodeOptions {
    let output_format = match settings.format {
        crate::Format::Jpeg => crate::libff::OutputFormat::Jpeg,
        crate::Format::Png => crate::libff::OutputFormat::Png,
        crate::Format::Webp => crate::libff::OutputFormat::Webp,
        _ => crate::libff::OutputFormat::Mp4,
    };
    let image_quality = match settings.goal {
        crate::Goal::Quality(q) => q,
        _ => 85,
    };
    crate::libff::TranscodeOptions {
        output_format,
        crf: image_quality,
        png_level: settings.png_level,
        audio_mode: match settings.audio {
            crate::Audio::Transcode => crate::libff::AudioMode::Transcode,
            crate::Audio::Copy => crate::libff::AudioMode::Copy,
            crate::Audio::Remove => crate::libff::AudioMode::Remove,
        },
        audio_bitrate_kbps: settings.audio_kbps,
        audio_mixdown: match settings.audio_mixdown {
            crate::AudioMixdown::Original => crate::libff::AudioMixdown::Original,
            crate::AudioMixdown::Stereo => crate::libff::AudioMixdown::Stereo,
            crate::AudioMixdown::Mono => crate::libff::AudioMixdown::Mono,
            crate::AudioMixdown::Surround51 => crate::libff::AudioMixdown::Surround51,
        },
        audio_sample_rate: (settings.audio_sample_rate != 0).then_some(settings.audio_sample_rate),
        audio_gain_db: settings.audio_gain_db,
        audio_normalize: settings.audio_normalize,
        audio_compress: settings.audio_compress,
        audio_highpass_hz: settings.audio_highpass_hz,
        audio_remove_vocals: settings.audio_remove_vocals,
        audio_delay_ms: settings.audio_delay_ms,
        audio_fade_in_seconds: settings.audio_fade_in,
        audio_fade_out_seconds: settings.audio_fade_out,
        audio_trim_silence: settings.audio_trim_silence,
        audio_silence_threshold_db: settings.audio_silence_threshold_db,
        subtitle_mode: match settings.subtitles {
            crate::Subtitles::BurnFirst => crate::libff::SubtitleMode::BurnFirst,
            _ => crate::libff::SubtitleMode::None,
        },
        subtitle_burn_in: (!settings.subtitle_burn_in.trim().is_empty()).then(|| {
            crate::libff::SubtitleBurnIn {
                path: PathBuf::from(settings.subtitle_burn_in.trim()),
                font_size: (settings.subtitle_font_size > 0).then_some(settings.subtitle_font_size),
                margin_v: (settings.subtitle_margin_v > 0).then_some(settings.subtitle_margin_v),
                force_style: (!settings.subtitle_force_style.trim().is_empty())
                    .then(|| settings.subtitle_force_style.trim().to_owned()),
            }
        }),
        watermark: (!settings.watermark_path.trim().is_empty()).then(|| {
            crate::libff::WatermarkOverlay {
                image_path: PathBuf::from(settings.watermark_path.trim()),
                position: map_watermark_position(settings.watermark_position),
                margin_px: settings.watermark_margin_px,
                opacity: settings.watermark_opacity,
                scale_percent: settings.watermark_scale_percent,
            }
        }),
        text_watermark: (!settings.text_watermark.trim().is_empty()).then(|| {
            crate::libff::TextWatermark {
                text: settings.text_watermark.trim().to_owned(),
                position: map_watermark_position(settings.text_watermark_position),
                font_size: settings.text_watermark_font_size,
                font_name: String::new(),
                color_hex: settings.text_watermark_color.clone(),
                opacity: settings.text_watermark_opacity,
                margin_px: settings.text_watermark_margin_px,
                outline: true,
            }
        }),
        aspect_ratio: map_aspect_ratio(settings.aspect_ratio),
        aspect_fit_mode: map_aspect_fit_mode(settings.aspect_fit_mode),
        blur_region: settings.blur_region.filter(|r| r.is_active()).map(|r| {
            crate::libff::BlurRegion {
                x: r.x,
                y: r.y,
                width: r.width,
                height: r.height,
                strength: r.strength,
                mosaic: r.mosaic,
            }
        }),
        video_fade_in_seconds: settings.video_fade_in,
        video_fade_out_seconds: settings.video_fade_out,
        speed: settings.speed,
        max_width: (settings.max_width != 0).then_some(settings.max_width),
        max_height: (settings.max_height != 0).then_some(settings.max_height),
        crop: crate::libff::CropMargins {
            top: settings.crop.top,
            bottom: settings.crop.bottom,
            left: settings.crop.left,
            right: settings.crop.right,
        },
        rotation: match settings.rotation {
            crate::Rotation::None => crate::libff::VideoRotation::None,
            crate::Rotation::Rotate90 => crate::libff::VideoRotation::Rotate90,
            crate::Rotation::Rotate180 => crate::libff::VideoRotation::Rotate180,
            crate::Rotation::Rotate270 => crate::libff::VideoRotation::Rotate270,
        },
        flip_horizontal: settings.flip_h,
        flip_vertical: settings.flip_v,
        deinterlace: match settings.deinterlace {
            crate::Deinterlace::Off => crate::libff::DeinterlaceMode::Off,
            crate::Deinterlace::Fast => crate::libff::DeinterlaceMode::Fast,
            crate::Deinterlace::Default => crate::libff::DeinterlaceMode::Default,
            crate::Deinterlace::Bob => crate::libff::DeinterlaceMode::Bob,
        },
        denoise: match settings.denoise {
            crate::Denoise::Off => crate::libff::DenoiseMode::Off,
            crate::Denoise::Light => crate::libff::DenoiseMode::Light,
            crate::Denoise::Medium => crate::libff::DenoiseMode::Medium,
            crate::Denoise::Strong => crate::libff::DenoiseMode::Strong,
        },
        sharpen: match settings.sharpen {
            crate::Sharpen::Off => crate::libff::SharpenMode::Off,
            crate::Sharpen::Light => crate::libff::SharpenMode::Light,
            crate::Sharpen::Medium => crate::libff::SharpenMode::Medium,
            crate::Sharpen::Strong => crate::libff::SharpenMode::Strong,
            crate::Sharpen::Adaptive => crate::libff::SharpenMode::Adaptive,
        },
        deband: settings.deband,
        colorspace_bt709: settings.colorspace_bt709,
        grayscale: settings.grayscale,
        webp_lossless: settings.webp_lossless,
        brightness: settings.brightness,
        contrast: settings.contrast,
        saturation: settings.saturation,
        stream_copy: settings.stream_copy,
        alpha_split: settings.alpha_split,
        vfr_to_cfr: settings.vfr_to_cfr,
        hdr_tonemap: settings.hdr_tonemap,
        builtin_look: settings.builtin_look,
        lut_path: (!settings.lut_path.trim().is_empty())
            .then(|| PathBuf::from(settings.lut_path.trim())),
        lut_intensity: settings.lut_intensity,
        ..crate::libff::TranscodeOptions::default()
    }
}

pub fn render_preview_pair(
    engine: &crate::libff::Engine,
    input: &Path,
    timestamp_seconds: f64,
    settings: &Settings,
    max_dimension: u32,
    cancel: &crate::libff::CancellationToken,
) -> Result<crate::libff::PreviewPair> {
    let options = preview_options(settings);
    engine
        .render_preview_pair(input, timestamp_seconds, &options, max_dimension, cancel)
        .map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
pub fn stream_preview(
    engine: &crate::libff::Engine,
    input: &Path,
    start_seconds: f64,
    end_seconds: Option<f64>,
    settings: &Settings,
    max_dimension: u32,
    cancel: &crate::libff::CancellationToken,
    on_frame: &mut dyn FnMut(crate::libff::PreviewPair) -> bool,
) -> Result<()> {
    stream_preview_with_options(
        engine,
        input,
        start_seconds,
        end_seconds,
        settings,
        max_dimension,
        &crate::libff::StreamPreviewOptions::default(),
        cancel,
        on_frame,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn stream_preview_with_options(
    engine: &crate::libff::Engine,
    input: &Path,
    start_seconds: f64,
    end_seconds: Option<f64>,
    settings: &Settings,
    max_dimension: u32,
    stream_options: &crate::libff::StreamPreviewOptions,
    cancel: &crate::libff::CancellationToken,
    on_frame: &mut dyn FnMut(crate::libff::PreviewPair) -> bool,
) -> Result<()> {
    let options = preview_options(settings);
    engine
        .stream_preview_with_options(
            input,
            start_seconds,
            end_seconds,
            &options,
            max_dimension,
            stream_options,
            cancel,
            on_frame,
        )
        .map_err(|e| e.to_string())
}

pub fn detect_crop(
    engine: &crate::libff::Engine,
    input: &Path,
    sample_seconds: f64,
    cancel: &crate::libff::CancellationToken,
) -> Result<crate::Crop> {
    let margins = engine
        .detect_crop(input, sample_seconds, cancel)
        .map_err(|e| e.to_string())?;
    Ok(crate::Crop {
        top: margins.top,
        bottom: margins.bottom,
        left: margins.left,
        right: margins.right,
    })
}

pub fn stream_audio_preview(
    engine: &crate::libff::Engine,
    input: &Path,
    start_seconds: f64,
    end_seconds: Option<f64>,
    settings: &Settings,
    cancel: &crate::libff::CancellationToken,
    on_chunk: &mut dyn FnMut(crate::libff::AudioPreviewChunk) -> bool,
) -> Result<()> {
    let options = preview_options(settings);
    engine
        .stream_audio_preview(
            input,
            start_seconds,
            end_seconds,
            &options,
            cancel,
            on_chunk,
        )
        .map_err(|e| e.to_string())
}

pub fn analyze_audio_preview(
    engine: &crate::libff::Engine,
    input: &Path,
    settings: &Settings,
    bins: usize,
    cancel: &crate::libff::CancellationToken,
) -> Result<crate::libff::AudioWaveformSummary> {
    let options = preview_options(settings);
    engine
        .analyze_audio_preview(input, &options, bins, cancel)
        .map_err(|e| e.to_string())
}

#[derive(Clone, Debug)]
pub struct TestClipResult {
    pub path: PathBuf,
    pub clip_bytes: u64,
    pub clip_duration: f64,
    pub estimated_full_bytes: Option<u64>,
}

/// Encode a short preview clip (e.g. 5 seconds) starting at `start_seconds` into a temporary file
/// using the exact current transcode settings, returning the output path and estimated full size.
pub fn encode_test_clip(
    engine: &crate::libff::Engine,
    input: &Path,
    settings: &Settings,
    info: &MediaInfo,
    start_seconds: f64,
    clip_seconds: f64,
    cancel: &Cancellation,
) -> Result<TestClipResult> {
    cancel.check()?;
    let full_duration = settings.duration(info.duration).unwrap_or(info.duration);
    let mut clip_settings = settings.clone();
    clip_settings.two_pass = false;
    let start = start_seconds.clamp(0., (info.duration - 0.5).max(0.));
    let end = if info.duration > 0. {
        let limit = settings
            .trim_end
            .unwrap_or(info.duration)
            .min(info.duration);
        let requested_end = (start + clip_seconds.max(1.)).min(limit);
        if requested_end > start + 0.25 {
            Some(requested_end)
        } else {
            None
        }
    } else {
        Some(start + clip_seconds.max(1.))
    };
    clip_settings.trim_start = start;
    clip_settings.trim_end = end;
    let clip_duration = end
        .map(|e| (e - start).max(0.25))
        .unwrap_or_else(|| full_duration.max(0.25));
    let mut options = native_options(&clip_settings, info)?;
    options.overwrite = true;

    let ext = clip_settings.format.extension();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let output = std::env::temp_dir().join(format!(
        "ffcraft-test-clip-{}-{stamp}.{ext}",
        std::process::id()
    ));
    let result = engine
        .transcode(input, &output, options)
        .map_err(|e| e.to_string())?
        .wait_with(|| cancel.is_cancelled(), |_| {})
        .map_err(|e| e.to_string())?;
    cancel.check()?;
    let estimated_full_bytes = if full_duration > 0.25 && clip_duration > 0.25 {
        Some(((result.bytes as f64) * (full_duration / clip_duration)).round() as u64)
    } else {
        None
    };
    Ok(TestClipResult {
        path: result.output,
        clip_bytes: result.bytes,
        clip_duration,
        estimated_full_bytes,
    })
}

pub(crate) fn map_watermark_position(
    pos: crate::WatermarkPosition,
) -> crate::libff::WatermarkPosition {
    match pos {
        crate::WatermarkPosition::TopLeft => crate::libff::WatermarkPosition::TopLeft,
        crate::WatermarkPosition::TopRight => crate::libff::WatermarkPosition::TopRight,
        crate::WatermarkPosition::BottomLeft => crate::libff::WatermarkPosition::BottomLeft,
        crate::WatermarkPosition::BottomRight => crate::libff::WatermarkPosition::BottomRight,
        crate::WatermarkPosition::Center => crate::libff::WatermarkPosition::Center,
    }
}

pub(crate) fn map_aspect_ratio(ar: crate::AspectRatio) -> crate::libff::AspectRatio {
    match ar {
        crate::AspectRatio::Original => crate::libff::AspectRatio::Original,
        crate::AspectRatio::Ratio16x9 => crate::libff::AspectRatio::Ratio16x9,
        crate::AspectRatio::Ratio9x16 => crate::libff::AspectRatio::Ratio9x16,
        crate::AspectRatio::Ratio1x1 => crate::libff::AspectRatio::Ratio1x1,
        crate::AspectRatio::Ratio4x3 => crate::libff::AspectRatio::Ratio4x3,
        crate::AspectRatio::Ratio4x5 => crate::libff::AspectRatio::Ratio4x5,
        crate::AspectRatio::Ratio21x9 => crate::libff::AspectRatio::Ratio21x9,
    }
}

pub(crate) fn map_aspect_fit_mode(mode: crate::AspectFitMode) -> crate::libff::AspectFitMode {
    match mode {
        crate::AspectFitMode::PadBlur => crate::libff::AspectFitMode::PadBlur,
        crate::AspectFitMode::PadBlack => crate::libff::AspectFitMode::PadBlack,
        crate::AspectFitMode::PadWhite => crate::libff::AspectFitMode::PadWhite,
        crate::AspectFitMode::CropCenter => crate::libff::AspectFitMode::CropCenter,
    }
}
