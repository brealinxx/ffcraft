use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{
    Cancellation, Format, MediaInfo, Outcome, OutputOptions, Request, Result, Settings,
    execute_native, libff, plan, probe_native,
};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitMode {
    /// Fixed segment duration in seconds (e.g. 60.0).
    SegmentSeconds(f64),
    /// Maximum target size per part in MiB (e.g. 15.0 for chat upload limits).
    MaxMib(f64),
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SplitPartResult {
    pub index: usize,
    pub start_seconds: f64,
    pub end_seconds: f64,
    pub output: PathBuf,
    pub bytes: u64,
    pub warning: Option<String>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ComposeFileResult {
    pub output: PathBuf,
    pub bytes: u64,
    pub duration_seconds: f64,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ExtractedFrameInfo {
    pub path: PathBuf,
    pub timestamp_seconds: f64,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
}

fn output_parent(output: &Path) -> Result<&Path> {
    let parent = output.parent().ok_or("Missing output parent directory")?;
    if parent.as_os_str().is_empty() {
        Ok(Path::new("."))
    } else {
        Ok(parent)
    }
}

fn check_output_safe(output: &Path, inputs: &[&Path]) -> Result<()> {
    if output.exists() {
        if inputs
            .iter()
            .any(|p| same_file::is_same_file(p, output).unwrap_or(false))
        {
            return Err("输出与输入文件相同 / Output aliases an input file".into());
        }
        return Err(format!(
            "输出已存在，不覆盖 / Output exists: {}",
            output.display()
        ));
    }
    Ok(())
}

/// Concatenate 2+ media files safely with temp-file probe verification before `persist_noclobber`.
#[allow(clippy::too_many_arguments)]
pub fn concat_files(
    engine: &libff::Engine,
    inputs: &[PathBuf],
    output: &Path,
    settings: &Settings,
    target_width: Option<u32>,
    target_height: Option<u32>,
    target_fps: Option<u32>,
    cancel: &Cancellation,
) -> Result<ComposeFileResult> {
    if inputs.len() < 2 {
        return Err("拼接至少需要 2 个输入文件 / Concat requires at least 2 files".into());
    }
    let input_refs: Vec<&Path> = inputs.iter().map(PathBuf::as_path).collect();
    check_output_safe(output, &input_refs)?;
    settings.validate()?;
    let info = probe_native(engine, &inputs[0], cancel)?;
    let mut transcode = crate::execute::native_options(settings, &info)?;
    transcode.overwrite = true;
    let parent = output_parent(output)?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let temporary = tempfile::Builder::new()
        .prefix(".ffcraft-concat-")
        .suffix(&format!(".{}", settings.format.extension()))
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?
        .into_temp_path();
    let opts = libff::ConcatOptions {
        transcode,
        target_width,
        target_height,
        target_fps,
        audio_only: settings.format.audio_only(),
    };
    engine
        .concat(inputs.to_vec(), temporary.to_path_buf(), opts)
        .map_err(|e| e.to_string())?
        .wait_with(|| cancel.is_cancelled(), |_| {})
        .map_err(|e| e.to_string())?;
    cancel.check()?;
    let verified = probe_native(engine, &temporary, cancel)?;
    if verified.bytes == 0 || (!settings.format.audio_only() && !verified.has_video) {
        return Err("拼接输出验证失败 / Concat output validation failed".into());
    }
    fs::File::options()
        .write(true)
        .open(&temporary)
        .map_err(|e| e.to_string())?
        .sync_all()
        .map_err(|e| e.to_string())?;
    cancel.check()?;
    temporary
        .persist_noclobber(output)
        .map_err(|e| format!("提交失败（原文件保留） / Commit refused: {e}"))?;
    Ok(ComposeFileResult {
        output: output.to_path_buf(),
        bytes: verified.bytes,
        duration_seconds: verified.duration,
    })
}

/// Split a video or audio file into numbered segments by fixed duration or max MiB per segment.
pub fn split_media(
    engine: &libff::Engine,
    input: &Path,
    output_dir: &Path,
    prefix: Option<&str>,
    mode: SplitMode,
    base_settings: &Settings,
    cancel: &Cancellation,
) -> Result<Vec<SplitPartResult>> {
    cancel.check()?;
    base_settings.validate()?;
    let info = probe_native(engine, input, cancel)?;
    if info.duration <= 0.1 {
        return Err("输入媒体时长无效，无法分段 / Input duration is invalid for splitting".into());
    }
    let trim_start = base_settings.trim_start.clamp(0.0, info.duration);
    let trim_end = base_settings
        .trim_end
        .unwrap_or(info.duration)
        .clamp(trim_start, info.duration);
    let total = trim_end - trim_start;
    if total <= 0.1 {
        return Err("有效裁剪时长过短 / Effective duration is too short".into());
    }

    let segment_secs = match mode {
        SplitMode::SegmentSeconds(sec) => {
            if !sec.is_finite() || sec < 0.5 {
                return Err("分段时长必须 >= 0.5 秒 / Segment duration must be >= 0.5s".into());
            }
            sec
        }
        SplitMode::MaxMib(max_mib) => {
            if !max_mib.is_finite() || max_mib < 0.1 {
                return Err("每段目标体积必须 >= 0.1 MiB / Max MiB per part must be >= 0.1".into());
            }
            let bytes_per_sec = (info.bytes as f64 / info.duration.max(0.1)).max(16_000.0);
            let target_bytes = max_mib * 1024.0 * 1024.0 * 0.92;
            (target_bytes / bytes_per_sec).clamp(1.0, total)
        }
    };

    let stem = prefix
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            input
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "part".into())
        });

    let mut ranges = Vec::new();
    let mut cursor = trim_start;
    while cursor < trim_end - 0.05 && ranges.len() < 200 {
        let end = (cursor + segment_secs).min(trim_end);
        ranges.push((cursor, end));
        cursor = end;
    }
    if ranges.is_empty() {
        ranges.push((trim_start, trim_end));
    }

    let mut results = Vec::with_capacity(ranges.len());
    for (idx, (start, end)) in ranges.into_iter().enumerate() {
        cancel.check()?;
        let mut seg_settings = base_settings.clone();
        seg_settings.trim_start = start;
        seg_settings.trim_end = Some(end);
        if let SplitMode::MaxMib(max_mib) = mode
            && !seg_settings.format.audio_only()
            && !seg_settings.stream_copy
        {
            seg_settings.goal = crate::Goal::TargetMiB(max_mib);
        }
        let req = Request {
            id: idx as u64 + 1,
            input: input.to_path_buf(),
            settings: seg_settings,
        };
        let out_opts = OutputOptions {
            directory: Some(output_dir.to_path_buf()),
            pattern: format!("{stem}_part{:03}_{{name}}", idx + 1),
        };
        let batch = plan(vec![req], &[input.to_path_buf()], &out_opts, cancel);
        let mut outcome_slot: Option<Outcome> = None;
        execute_native(batch, engine, cancel, |ev| {
            if let crate::Event::Finished(_, outcome) = ev {
                outcome_slot = Some(outcome);
            }
        });
        match outcome_slot {
            Some(Outcome::Completed {
                output,
                bytes,
                warning,
            }) => {
                results.push(SplitPartResult {
                    index: idx + 1,
                    start_seconds: start,
                    end_seconds: end,
                    output,
                    bytes,
                    warning,
                });
            }
            Some(Outcome::Failed(err)) => {
                return Err(format!(
                    "第 {} 段处理失败 / Part {} failed: {err}",
                    idx + 1,
                    idx + 1
                ));
            }
            Some(Outcome::Cancelled) => return Err("任务已取消 / Cancelled".into()),
            None => return Err("分段任务未返回结果 / Split task produced no outcome".into()),
        }
    }
    Ok(results)
}

/// Extract still frames from a video into `output_dir` without overwriting existing files.
#[allow(clippy::too_many_arguments)]
pub fn extract_frames(
    engine: &libff::Engine,
    input: &Path,
    output_dir: &Path,
    format: Format,
    quality: u8,
    max_width: Option<u32>,
    max_height: Option<u32>,
    timestamps: Vec<f64>,
    interval_seconds: Option<f64>,
    count: Option<u32>,
    prefix: Option<String>,
    cancel: &Cancellation,
) -> Result<Vec<ExtractedFrameInfo>> {
    let out_fmt = match format {
        Format::Png => libff::OutputFormat::Png,
        Format::Jpeg => libff::OutputFormat::Jpeg,
        Format::Webp => libff::OutputFormat::Webp,
        _ => {
            return Err(
                "抽帧格式仅支持 png / jpg / webp / Frame format must be png, jpg, or webp".into(),
            );
        }
    };
    let opts = libff::ExtractFramesOptions {
        format: out_fmt,
        quality: quality.clamp(1, 100),
        png_level: 6,
        max_width,
        max_height,
        timestamps_seconds: timestamps,
        interval_seconds,
        count,
        prefix: prefix.unwrap_or_else(|| {
            input
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "frame".into())
        }),
        overwrite: false,
    };
    let res = engine
        .extract_frames(input, output_dir, opts)
        .map_err(|e| e.to_string())?
        .wait_with(|| cancel.is_cancelled(), |_| {})
        .map_err(|e| e.to_string())?;
    Ok(res
        .frames
        .into_iter()
        .map(|f| ExtractedFrameInfo {
            path: f.path,
            timestamp_seconds: f.timestamp_seconds,
            bytes: f.bytes,
            width: f.width,
            height: f.height,
        })
        .collect())
}

/// Combine a single cover image + audio track into a video (MP4/MKV/MOV/WebM) with probe-before-commit.
pub fn image_audio_to_video(
    engine: &libff::Engine,
    image: &Path,
    audio: &Path,
    output: &Path,
    settings: &Settings,
    cancel: &Cancellation,
) -> Result<ComposeFileResult> {
    check_output_safe(output, &[image, audio])?;
    settings.validate()?;
    let img_info = probe_native(engine, image, cancel)?;
    let audio_info = probe_native(engine, audio, cancel)?;
    let combined = MediaInfo {
        duration: audio_info.duration.max(0.1),
        width: img_info.width,
        height: img_info.height,
        fps: f64::from(settings.fps.max(10)),
        has_video: img_info.has_video,
        has_audio: audio_info.has_audio,
        bytes: img_info.bytes.saturating_add(audio_info.bytes),
        video_codec: img_info.video_codec,
        audio_codec: audio_info.audio_codec,
        audio_kbps: audio_info.audio_kbps,
        audio_tracks: audio_info.audio_tracks,
        subtitle_tracks: Vec::new(),
        chapter_count: 0,
        ..MediaInfo::default()
    };
    let mut opts = crate::execute::native_options(settings, &combined)?;
    opts.overwrite = true;
    let parent = output_parent(output)?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let temporary = tempfile::Builder::new()
        .prefix(".ffcraft-cover-")
        .suffix(&format!(".{}", settings.format.extension()))
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?
        .into_temp_path();
    engine
        .image_audio_to_video(image, audio, temporary.to_path_buf(), opts)
        .map_err(|e| e.to_string())?
        .wait_with(|| cancel.is_cancelled(), |_| {})
        .map_err(|e| e.to_string())?;
    cancel.check()?;
    let verified = probe_native(engine, &temporary, cancel)?;
    if verified.bytes == 0 || !verified.has_video {
        return Err("图音合成输出验证失败 / Cover video output validation failed".into());
    }
    fs::File::options()
        .write(true)
        .open(&temporary)
        .map_err(|e| e.to_string())?
        .sync_all()
        .map_err(|e| e.to_string())?;
    cancel.check()?;
    temporary
        .persist_noclobber(output)
        .map_err(|e| format!("提交失败（原文件保留） / Commit refused: {e}"))?;
    Ok(ComposeFileResult {
        output: output.to_path_buf(),
        bytes: verified.bytes,
        duration_seconds: verified.duration,
    })
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SilenceIntervalInfo {
    pub start_seconds: f64,
    pub end_seconds: f64,
    pub duration_seconds: f64,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SilenceAnalysisResult {
    pub duration_seconds: f64,
    pub threshold_db: f32,
    pub min_silence_seconds: f64,
    pub silences: Vec<SilenceIntervalInfo>,
    pub speech_segments: Vec<(f64, f64)>,
}

/// Detect silent gaps and non-silent speech ranges in an audio or video file.
pub fn detect_silence(
    engine: &libff::Engine,
    input: &Path,
    threshold_db: f32,
    min_silence_seconds: f64,
    cancel: &Cancellation,
) -> Result<SilenceAnalysisResult> {
    cancel.check()?;
    let tok = cancel.libff_token();
    let rep = engine
        .detect_silence(input, threshold_db, min_silence_seconds, &tok)
        .map_err(|e| e.to_string())?;
    cancel.check()?;
    Ok(SilenceAnalysisResult {
        duration_seconds: rep.duration_seconds,
        threshold_db: rep.threshold_db,
        min_silence_seconds: rep.min_silence_seconds,
        silences: rep
            .silences
            .into_iter()
            .map(|s| SilenceIntervalInfo {
                start_seconds: s.start_seconds,
                end_seconds: s.end_seconds,
                duration_seconds: s.duration_seconds,
            })
            .collect(),
        speech_segments: rep.speech_segments,
    })
}

/// Generate a thumbnail contact sheet grid (e.g. 3x3 / 4x4) with atomic non-destructive output.
#[allow(clippy::too_many_arguments)]
pub fn contact_sheet(
    engine: &libff::Engine,
    input: &Path,
    output: &Path,
    columns: u32,
    rows: u32,
    tile_width: u32,
    padding: u32,
    format: Format,
    quality: u8,
    cancel: &Cancellation,
) -> Result<ComposeFileResult> {
    check_output_safe(output, &[input])?;
    let out_fmt = match format {
        Format::Png => libff::OutputFormat::Png,
        Format::Webp => libff::OutputFormat::Webp,
        Format::Jpeg => libff::OutputFormat::Jpeg,
        _ => {
            return Err(
                "拼图格式仅支持 jpg / png / webp / Contact sheet format must be jpg, png, or webp"
                    .into(),
            );
        }
    };
    let parent = output_parent(output)?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let temporary = tempfile::Builder::new()
        .prefix(".ffcraft-sheet-")
        .suffix(&format!(".{}", format.extension()))
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?
        .into_temp_path();
    let opts = libff::ContactSheetOptions {
        columns: columns.clamp(1, 12),
        rows: rows.clamp(1, 12),
        tile_width: tile_width.clamp(64, 1280),
        padding: padding.min(48),
        format: out_fmt,
        quality: quality.clamp(1, 100),
        overwrite: true,
    };
    engine
        .contact_sheet(input, temporary.to_path_buf(), opts)
        .map_err(|e| e.to_string())?
        .wait_with(|| cancel.is_cancelled(), |_| {})
        .map_err(|e| e.to_string())?;
    cancel.check()?;
    let verified = probe_native(engine, &temporary, cancel)?;
    if verified.bytes == 0 || !verified.has_video {
        return Err("拼图输出验证失败 / Contact sheet validation failed".into());
    }
    fs::File::options()
        .write(true)
        .open(&temporary)
        .map_err(|e| e.to_string())?
        .sync_all()
        .map_err(|e| e.to_string())?;
    cancel.check()?;
    temporary
        .persist_noclobber(output)
        .map_err(|e| format!("提交失败（原文件保留） / Commit refused: {e}"))?;
    Ok(ComposeFileResult {
        output: output.to_path_buf(),
        bytes: verified.bytes,
        duration_seconds: 0.0,
    })
}

/// Build a slideshow video from multiple photos with optional crossfade & background music.
#[allow(clippy::too_many_arguments)]
pub fn images_to_video(
    engine: &libff::Engine,
    images: &[PathBuf],
    output: &Path,
    settings: &Settings,
    seconds_per_image: f64,
    fade_seconds: f64,
    width: Option<u32>,
    height: Option<u32>,
    fps: u32,
    fit_mode: crate::AspectFitMode,
    audio_path: Option<PathBuf>,
    audio_volume_db: f32,
    loop_audio: bool,
    cancel: &Cancellation,
) -> Result<ComposeFileResult> {
    if images.is_empty() {
        return Err("幻灯片至少需要 1 张图片 / Slideshow requires at least 1 image".into());
    }
    let mut input_refs: Vec<&Path> = images.iter().map(PathBuf::as_path).collect();
    if let Some(a) = audio_path.as_deref() {
        input_refs.push(a);
    }
    check_output_safe(output, &input_refs)?;
    settings.validate()?;
    let first_info = probe_native(engine, &images[0], cancel)?;
    let total_dur = (images.len() as f64 * seconds_per_image.clamp(0.2, 60.0)).max(0.5);
    let synthetic = MediaInfo {
        duration: total_dur,
        width: width.unwrap_or(first_info.width.max(2)),
        height: height.unwrap_or(first_info.height.max(2)),
        fps: f64::from(fps.clamp(1, 60)),
        has_video: true,
        has_audio: audio_path.is_some(),
        bytes: first_info.bytes,
        ..Default::default()
    };
    let mut transcode = crate::execute::native_options(settings, &synthetic)?;
    transcode.overwrite = true;
    let parent = output_parent(output)?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let temporary = tempfile::Builder::new()
        .prefix(".ffcraft-slide-")
        .suffix(&format!(".{}", settings.format.extension()))
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?
        .into_temp_path();
    let opts = libff::ImagesToVideoOptions {
        transcode,
        seconds_per_image: seconds_per_image.clamp(0.2, 60.0),
        fade_seconds: fade_seconds.clamp(0.0, 5.0),
        width,
        height,
        fps: fps.clamp(1, 60),
        fit_mode: crate::execute::map_aspect_fit_mode(fit_mode),
        audio_path,
        audio_volume_db: audio_volume_db.clamp(-40.0, 20.0),
        loop_audio,
    };
    engine
        .images_to_video(images.to_vec(), temporary.to_path_buf(), opts)
        .map_err(|e| e.to_string())?
        .wait_with(|| cancel.is_cancelled(), |_| {})
        .map_err(|e| e.to_string())?;
    cancel.check()?;
    let verified = probe_native(engine, &temporary, cancel)?;
    if verified.bytes == 0 || !verified.has_video {
        return Err("幻灯片输出验证失败 / Slideshow validation failed".into());
    }
    fs::File::options()
        .write(true)
        .open(&temporary)
        .map_err(|e| e.to_string())?
        .sync_all()
        .map_err(|e| e.to_string())?;
    cancel.check()?;
    temporary
        .persist_noclobber(output)
        .map_err(|e| format!("提交失败（原文件保留） / Commit refused: {e}"))?;
    Ok(ComposeFileResult {
        output: output.to_path_buf(),
        bytes: verified.bytes,
        duration_seconds: verified.duration,
    })
}

/// Compute kept ranges by subtracting sorted/unsorted `remove_ranges` from `[0, total_duration]`.
pub fn invert_remove_segments(
    total_duration: f64,
    remove_ranges: &[(f64, f64)],
) -> Vec<(f64, f64)> {
    let mut cleaned: Vec<(f64, f64)> = remove_ranges
        .iter()
        .filter_map(|&(s, e)| {
            if !s.is_finite() || !e.is_finite() {
                return None;
            }
            let s = s.clamp(0.0, total_duration);
            let e = e.clamp(0.0, total_duration);
            (e > s + 0.01).then_some((s, e))
        })
        .collect();
    cleaned.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (s, e) in cleaned {
        if let Some(last) = merged.last_mut()
            && s <= last.1 + 0.02
        {
            last.1 = last.1.max(e);
        } else {
            merged.push((s, e));
        }
    }
    let mut keep = Vec::new();
    let mut cursor = 0.0_f64;
    for (s, e) in merged {
        if s > cursor + 0.05 {
            keep.push((cursor, s));
        }
        cursor = cursor.max(e);
    }
    if total_duration > cursor + 0.05 {
        keep.push((cursor, total_duration));
    }
    keep
}

/// Keep multiple time segments (or remove unwanted middle ranges) and stitch seamlessly in one pass.
pub fn trim_segments(
    engine: &libff::Engine,
    input: &Path,
    output: &Path,
    keep_segments: Vec<(f64, f64)>,
    remove_segments: Vec<(f64, f64)>,
    settings: &Settings,
    cancel: &Cancellation,
) -> Result<ComposeFileResult> {
    check_output_safe(output, &[input])?;
    settings.validate()?;
    let info = probe_native(engine, input, cancel)?;
    let segments = if !keep_segments.is_empty() {
        keep_segments
    } else if !remove_segments.is_empty() {
        if info.duration <= 0.1 {
            return Err("无法读取源时长以计算删除补集 / Source duration unavailable".into());
        }
        invert_remove_segments(info.duration, &remove_segments)
    } else {
        return Err(
            "请提供 keep_segments 或 remove_segments / Provide keep_segments or remove_segments"
                .into(),
        );
    };
    if segments.is_empty() {
        return Err("剪辑后无剩余有效片段 / No remaining segments after cut".into());
    }
    let mut transcode = crate::execute::native_options(settings, &info)?;
    transcode.overwrite = true;
    let parent = output_parent(output)?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let temporary = tempfile::Builder::new()
        .prefix(".ffcraft-cut-")
        .suffix(&format!(".{}", settings.format.extension()))
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?
        .into_temp_path();
    let opts = libff::TrimSegmentsOptions {
        transcode,
        segments,
        audio_only: settings.format.audio_only(),
    };
    engine
        .trim_segments(input, temporary.to_path_buf(), opts)
        .map_err(|e| e.to_string())?
        .wait_with(|| cancel.is_cancelled(), |_| {})
        .map_err(|e| e.to_string())?;
    cancel.check()?;
    let verified = probe_native(engine, &temporary, cancel)?;
    if verified.bytes == 0
        || (settings.format.audio_only() && !verified.has_audio)
        || (!settings.format.audio_only() && !verified.has_video)
    {
        return Err("多段剪辑输出验证失败 / Segment trim validation failed".into());
    }
    fs::File::options()
        .write(true)
        .open(&temporary)
        .map_err(|e| e.to_string())?
        .sync_all()
        .map_err(|e| e.to_string())?;
    cancel.check()?;
    temporary
        .persist_noclobber(output)
        .map_err(|e| format!("提交失败（原文件保留） / Commit refused: {e}"))?;
    Ok(ComposeFileResult {
        output: output.to_path_buf(),
        bytes: verified.bytes,
        duration_seconds: verified.duration,
    })
}

/// Reverse video and/or audio playback safely with atomic verification.
pub fn reverse_media(
    engine: &libff::Engine,
    input: &Path,
    output: &Path,
    settings: &Settings,
    max_duration_seconds: f64,
    cancel: &Cancellation,
) -> Result<ComposeFileResult> {
    check_output_safe(output, &[input])?;
    settings.validate()?;
    let info = probe_native(engine, input, cancel)?;
    let mut transcode = crate::execute::native_options(settings, &info)?;
    transcode.overwrite = true;
    let parent = output_parent(output)?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let temporary = tempfile::Builder::new()
        .prefix(".ffcraft-rev-")
        .suffix(&format!(".{}", settings.format.extension()))
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?
        .into_temp_path();
    let opts = libff::ReverseOptions {
        transcode,
        max_duration_seconds: max_duration_seconds.clamp(1.0, 600.0),
        audio_only: settings.format.audio_only(),
    };
    engine
        .reverse_media(input, temporary.to_path_buf(), opts)
        .map_err(|e| e.to_string())?
        .wait_with(|| cancel.is_cancelled(), |_| {})
        .map_err(|e| e.to_string())?;
    cancel.check()?;
    let verified = probe_native(engine, &temporary, cancel)?;
    if verified.bytes == 0
        || (settings.format.audio_only() && !verified.has_audio)
        || (!settings.format.audio_only() && !verified.has_video)
    {
        return Err("倒放输出验证失败 / Reverse output validation failed".into());
    }
    fs::File::options()
        .write(true)
        .open(&temporary)
        .map_err(|e| e.to_string())?
        .sync_all()
        .map_err(|e| e.to_string())?;
    cancel.check()?;
    temporary
        .persist_noclobber(output)
        .map_err(|e| format!("提交失败（原文件保留） / Commit refused: {e}"))?;
    Ok(ComposeFileResult {
        output: output.to_path_buf(),
        bytes: verified.bytes,
        duration_seconds: verified.duration,
    })
}

/// Stack two videos side-by-side (`Horizontal`) or top-over-bottom (`Vertical`).
#[allow(clippy::too_many_arguments)]
pub fn stack_videos(
    engine: &libff::Engine,
    first: &Path,
    second: &Path,
    output: &Path,
    direction: libff::StackDirection,
    target_size: Option<u32>,
    fps: Option<u32>,
    audio_source: libff::StackAudioSource,
    settings: &Settings,
    cancel: &Cancellation,
) -> Result<ComposeFileResult> {
    check_output_safe(output, &[first, second])?;
    settings.validate()?;
    let info = probe_native(engine, first, cancel)?;
    let mut transcode = crate::execute::native_options(settings, &info)?;
    transcode.overwrite = true;
    let parent = output_parent(output)?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let temporary = tempfile::Builder::new()
        .prefix(".ffcraft-stack-")
        .suffix(&format!(".{}", settings.format.extension()))
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?
        .into_temp_path();
    let opts = libff::StackVideosOptions {
        transcode,
        direction,
        target_size,
        fps,
        audio_source,
    };
    engine
        .stack_videos(first, second, temporary.to_path_buf(), opts)
        .map_err(|e| e.to_string())?
        .wait_with(|| cancel.is_cancelled(), |_| {})
        .map_err(|e| e.to_string())?;
    cancel.check()?;
    let verified = probe_native(engine, &temporary, cancel)?;
    if verified.bytes == 0 || !verified.has_video {
        return Err("分屏输出验证失败 / Stack output validation failed".into());
    }
    fs::File::options()
        .write(true)
        .open(&temporary)
        .map_err(|e| e.to_string())?
        .sync_all()
        .map_err(|e| e.to_string())?;
    cancel.check()?;
    temporary
        .persist_noclobber(output)
        .map_err(|e| format!("提交失败（原文件保留） / Commit refused: {e}"))?;
    Ok(ComposeFileResult {
        output: output.to_path_buf(),
        bytes: verified.bytes,
        duration_seconds: verified.duration,
    })
}

/// Extract an embedded text subtitle track into `.srt`, `.ass`, or `.vtt` atomically.
pub fn extract_subtitle(
    engine: &libff::Engine,
    input: &Path,
    output: &Path,
    stream_index: usize,
    format: libff::ExtractSubtitleFormat,
    cancel: &Cancellation,
) -> Result<ComposeFileResult> {
    check_output_safe(output, &[input])?;
    let parent = output_parent(output)?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let temporary = tempfile::Builder::new()
        .prefix(".ffcraft-sub-")
        .suffix(&format!(".{}", format.extension()))
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?
        .into_temp_path();
    let opts = libff::ExtractSubtitleOptions {
        stream_index,
        format,
        overwrite: true,
    };
    let res = engine
        .extract_subtitle(input, temporary.to_path_buf(), opts)
        .map_err(|e| e.to_string())?
        .wait_with(|| cancel.is_cancelled(), |_| {})
        .map_err(|e| e.to_string())?;
    cancel.check()?;
    fs::File::options()
        .write(true)
        .open(&temporary)
        .map_err(|e| e.to_string())?
        .sync_all()
        .map_err(|e| e.to_string())?;
    cancel.check()?;
    temporary
        .persist_noclobber(output)
        .map_err(|e| format!("提交失败（原文件保留） / Commit refused: {e}"))?;
    Ok(ComposeFileResult {
        output: output.to_path_buf(),
        bytes: res.bytes,
        duration_seconds: 0.0,
    })
}
