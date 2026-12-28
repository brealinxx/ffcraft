use crate::{Cancellation, MediaInfo, Mode, Result, process};
use std::{
    collections::VecDeque,
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};
#[derive(Clone)]
struct CachedInfo {
    path: PathBuf,
    size: u64,
    modified: SystemTime,
    info: MediaInfo,
}
#[derive(Clone, Default)]
pub struct MediaInfoCache(Arc<Mutex<VecDeque<CachedInfo>>>);
impl MediaInfoCache {
    fn get(&self, path: &Path, size: u64, modified: SystemTime) -> Option<MediaInfo> {
        let mut entries = self.0.lock().ok()?;
        let index = entries.iter().position(|entry| entry.path == path)?;
        let entry = entries.remove(index)?;
        if entry.size != size || entry.modified != modified {
            return None;
        }
        let info = entry.info.clone();
        entries.push_front(entry);
        Some(info)
    }
    fn put(&self, entry: CachedInfo) {
        if let Ok(mut entries) = self.0.lock() {
            entries.retain(|old| old.path != entry.path);
            entries.push_front(entry);
            entries.truncate(512);
        }
    }
    pub fn discover(
        &self,
        paths: Vec<PathBuf>,
        mode: Mode,
        tools: &Tools,
        cancel: &Cancellation,
        emit: impl FnMut(ImportEvent),
    ) -> Result<()> {
        self.cached_discover(paths, mode, cancel, |path| probe(tools, path, cancel), emit)
    }

    pub fn discover_native(
        &self,
        paths: Vec<PathBuf>,
        mode: Mode,
        engine: &crate::libff::Engine,
        cancel: &Cancellation,
        emit: impl FnMut(ImportEvent),
    ) -> Result<()> {
        self.cached_discover(
            paths,
            mode,
            cancel,
            |path| probe_native(engine, path, cancel),
            emit,
        )
    }

    fn cached_discover(
        &self,
        paths: Vec<PathBuf>,
        mode: Mode,
        cancel: &Cancellation,
        mut read: impl FnMut(&Path) -> Result<MediaInfo>,
        emit: impl FnMut(ImportEvent),
    ) -> Result<()> {
        discover_with(
            paths,
            mode,
            cancel,
            |path| {
                let stamp = || {
                    let meta = fs::metadata(path).ok()?;
                    Some((meta.len(), meta.modified().ok()?))
                };
                let before = stamp();
                if let Some((size, modified)) = before
                    && let Some(info) = self.get(path, size, modified)
                {
                    return Ok(info);
                }
                let info = read(path)?;
                if let Some((size, modified)) = before
                    && before == stamp()
                {
                    self.put(CachedInfo {
                        path: path.to_owned(),
                        size,
                        modified,
                        info: info.clone(),
                    });
                }
                Ok(info)
            },
            emit,
        )
    }
}

pub fn probe_native(
    engine: &crate::libff::Engine,
    path: &Path,
    cancel: &Cancellation,
) -> Result<MediaInfo> {
    cancel.check()?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "pdf" {
        let pdf = engine.probe_pdf(path).map_err(|error| error.to_string())?;
        return Ok(MediaInfo {
            bytes: pdf.bytes,
            width: pdf.page_width_pt.round().max(0.0) as u32,
            height: pdf.page_height_pt.round().max(0.0) as u32,
            format_name: "pdf".into(),
            format_long_name: format!("PDF {}", pdf.version),
            is_pdf: true,
            pdf_pages: pdf.page_count,
            pdf_version: pdf.version,
            pdf_embedded_images: pdf.embedded_image_count,
            ..MediaInfo::default()
        });
    }
    crate::ensure_platform_image_decoders();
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
        let img = crate::libff::probe_raster_image(path).map_err(|error| error.to_string())?;
        return Ok(MediaInfo {
            bytes: img.bytes,
            width: img.width,
            height: img.height,
            has_video: true,
            format_name: ext,
            format_long_name: img.format.clone(),
            video_codec: img.format.to_ascii_lowercase(),
            icon_sizes: img.icon_sizes,
            has_alpha: img.has_alpha,
            ..MediaInfo::default()
        });
    }
    let report = match engine
        .probe(path)
        .map_err(|error| error.to_string())?
        .wait_with(|| cancel.is_cancelled(), |_| {})
    {
        Ok(report) => report,
        Err(ff_err) => {
            if let Ok(img) = crate::libff::probe_raster_image(path) {
                return Ok(MediaInfo {
                    bytes: img.bytes,
                    width: img.width,
                    height: img.height,
                    has_video: true,
                    format_name: ext,
                    format_long_name: img.format.clone(),
                    video_codec: img.format.to_ascii_lowercase(),
                    icon_sizes: img.icon_sizes,
                    has_alpha: img.has_alpha,
                    ..MediaInfo::default()
                });
            }
            return Err(ff_err.to_string());
        }
    };
    cancel.check()?;
    let mut info = MediaInfo {
        duration: report.duration_seconds.unwrap_or_default(),
        bytes: fs::metadata(path).map_err(|error| error.to_string())?.len(),
        format_name: report.format.name,
        format_long_name: report.format.description,
        overall_bit_rate: report.bit_rate.unwrap_or_default(),
        chapter_count: report.chapter_count,
        chapters: report.chapters,
        metadata: report.metadata,
        ..MediaInfo::default()
    };
    for stream in report.streams {
        match stream.kind {
            crate::libff::MediaStreamKind::Video if !info.has_video && !stream.attached_picture => {
                info.has_video = true;
                info.width = stream.width.unwrap_or_default();
                info.height = stream.height.unwrap_or_default();
                info.fps = stream.frame_rate.unwrap_or_default();
                info.video_codec = stream.codec;
                info.video_pixel_format = stream.pixel_format.unwrap_or_default();
                info.video_bit_depth = stream.bit_depth.unwrap_or_default();
                info.video_color_space = stream.color_space.unwrap_or_default();
                info.video_color_primaries = stream.color_primaries.unwrap_or_default();
                info.video_color_transfer = stream.color_transfer.unwrap_or_default();
                info.video_color_range = stream.color_range.unwrap_or_default();
                info.video_sar = stream.sample_aspect_ratio.unwrap_or_default();
                info.video_bit_rate = stream.bit_rate.unwrap_or_default();
                info.video_frames = stream.frames.unwrap_or_default();
                info.has_alpha = info.video_pixel_format.contains('a');
                info.duration = info
                    .duration
                    .max(stream.duration_seconds.unwrap_or_default());
            }
            crate::libff::MediaStreamKind::Audio => {
                info.audio_tracks.push(crate::StreamSummary {
                    index: stream.index,
                    codec: stream.codec.clone(),
                    channels: stream.channels.unwrap_or_default(),
                    sample_rate: stream.sample_rate.unwrap_or_default(),
                    language: stream.language.clone(),
                    title: stream.title.clone(),
                    sample_format: stream.sample_format.clone(),
                    channel_layout: stream.channel_layout.clone(),
                    bit_rate: stream.bit_rate.unwrap_or_default(),
                });
                if !info.has_audio {
                    info.has_audio = true;
                    info.audio_codec = stream.codec;
                    info.audio_kbps = stream
                        .bit_rate
                        .map(|rate| (rate as f64 / 1000.).ceil() as u32)
                        .unwrap_or_default();
                    info.duration = info
                        .duration
                        .max(stream.duration_seconds.unwrap_or_default());
                }
            }
            crate::libff::MediaStreamKind::Subtitle => {
                info.subtitle_tracks.push(crate::StreamSummary {
                    index: stream.index,
                    codec: stream.codec,
                    channels: 0,
                    sample_rate: 0,
                    language: stream.language,
                    title: stream.title,
                    sample_format: None,
                    channel_layout: None,
                    bit_rate: stream.bit_rate.unwrap_or_default(),
                });
            }
            _ => {}
        }
    }
    if !info.has_video && !info.has_audio {
        return Err("没有可处理媒体流 / No usable media streams".into());
    }
    Ok(info)
}
#[derive(Clone, Debug)]
pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}
impl Tools {
    pub fn discover() -> Result<Self> {
        Ok(Self {
            ffmpeg: find_tool("ffmpeg", "FFCRAFT_FFMPEG", "FFGUITOOL_FFMPEG")?,
            ffprobe: find_tool("ffprobe", "FFCRAFT_FFPROBE", "FFGUITOOL_FFPROBE")?,
        })
    }
}
fn find_tool(name: &str, key: &str, legacy_key: &str) -> Result<PathBuf> {
    if let Some(path) = env::var_os(key)
        .filter(|v| !v.is_empty())
        .or_else(|| env::var_os(legacy_key).filter(|v| !v.is_empty()))
    {
        let path = PathBuf::from(path);
        if path.is_absolute() && path.is_file() {
            return Ok(path);
        }
        return Err(format!(
            "{key}: 请设置工具绝对路径 / Set an absolute executable path"
        ));
    }
    let filename = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };
    let mut roots = Vec::new();
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        roots.extend([dir.to_owned(), dir.join("tools"), dir.join("tools/bin")]);
    }
    roots.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
    for root in roots {
        let p = root.join(&filename);
        if p.is_file() {
            return crate::canonicalize_clean(&p).map_err(|e| e.to_string());
        }
    }
    Err(format!(
        "缺少 {name} / Missing {name}: 设置 {key}，或放入程序 tools 目录 / set {key}, use tools/ or PATH"
    ))
}
pub fn probe(tools: &Tools, path: &Path, cancel: &Cancellation) -> Result<MediaInfo> {
    crate::ensure_platform_image_decoders();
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
        let img = crate::libff::probe_raster_image(path).map_err(|error| error.to_string())?;
        return Ok(MediaInfo {
            bytes: img.bytes,
            width: img.width,
            height: img.height,
            has_video: true,
            format_name: ext,
            format_long_name: img.format.clone(),
            video_codec: img.format.to_ascii_lowercase(),
            icon_sizes: img.icon_sizes,
            has_alpha: img.has_alpha,
            ..MediaInfo::default()
        });
    }
    let args:Vec<OsString>=["-v","error","-show_entries","format=duration:stream=codec_type,codec_name,width,height,duration,bit_rate:stream_disposition=attached_pic","-of","json"].into_iter().map(Into::into).chain(std::iter::once(path.as_os_str().to_owned())).collect();
    let output = process::run(
        &tools.ffprobe,
        &args,
        cancel,
        Duration::from_secs(30),
        |_| {},
    )?;
    if !output.success {
        if let Ok(img) = crate::libff::probe_raster_image(path) {
            return Ok(MediaInfo {
                bytes: img.bytes,
                width: img.width,
                height: img.height,
                has_video: true,
                format_name: ext,
                format_long_name: img.format.clone(),
                video_codec: img.format.to_ascii_lowercase(),
                icon_sizes: img.icon_sizes,
                has_alpha: img.has_alpha,
                ..MediaInfo::default()
            });
        }
        return Err(format!(
            "ffprobe (exit {:?}): {}",
            output.exit_code, output.stderr
        ));
    }
    let value: serde_json::Value =
        serde_json::from_str(&output.stdout).map_err(|e| format!("ffprobe JSON: {e}"))?;
    fn number(v: &serde_json::Value) -> f64 {
        v.as_f64()
            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            .filter(|n: &f64| n.is_finite())
            .unwrap_or(0.)
    }
    let mut info = MediaInfo {
        duration: number(&value["format"]["duration"]),
        bytes: fs::metadata(path).map_err(|e| e.to_string())?.len(),
        ..Default::default()
    };
    if let Some(streams) = value["streams"].as_array() {
        for s in streams {
            let kind = s["codec_type"].as_str().unwrap_or("");
            if kind == "video" && number(&s["disposition"]["attached_pic"]) == 0. && !info.has_video
            {
                info.has_video = true;
                info.width = number(&s["width"]) as u32;
                info.height = number(&s["height"]) as u32;
                info.video_codec = s["codec_name"].as_str().unwrap_or("").into();
                info.duration = info.duration.max(number(&s["duration"]));
            } else if kind == "audio" && !info.has_audio {
                info.has_audio = true;
                info.audio_kbps = (number(&s["bit_rate"]) / 1000.).ceil() as u32;
                info.audio_codec = s["codec_name"].as_str().unwrap_or("").into();
                info.duration = info.duration.max(number(&s["duration"]));
            }
        }
    }
    if !info.has_video && !info.has_audio {
        return Err("没有可处理媒体流 / No usable media streams".into());
    }
    Ok(info)
}
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum ImportEvent {
    File {
        path: PathBuf,
        root: Option<PathBuf>,
        info: MediaInfo,
    },
    Skipped(String),
}
fn reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}
/// Returns true when `path` has a file extension accepted in `mode`.
pub fn is_supported_in_mode(path: &Path, mode: Mode) -> bool {
    supported(path, mode)
}

/// Infer the most natural processing `Mode` for a file or folder based on its extension(s).
/// Returns `None` if the path is not a recognized video, audio, image, or PDF asset.
pub fn infer_mode_for_path(path: &Path) -> Option<Mode> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if reparse(&meta) {
            return None;
        }
        if meta.is_dir() {
            let mut counts = [0usize; 4]; // [Media, Audio, Image, Pdf]
            let mut first: Option<Mode> = None;
            let mut inspected = 0usize;
            if let Ok(entries) = fs::read_dir(path) {
                for entry in entries.flatten() {
                    if inspected >= 64 {
                        break;
                    }
                    let p = entry.path();
                    if p.is_file() {
                        inspected += 1;
                        if let Some(m) = infer_mode_for_extension(&p) {
                            first.get_or_insert(m);
                            counts[match m {
                                Mode::Media => 0,
                                Mode::Audio => 1,
                                Mode::Image => 2,
                                Mode::Pdf => 3,
                            }] += 1;
                        }
                    }
                }
            }
            let max_count = counts.iter().copied().max().unwrap_or(0);
            if max_count == 0 {
                return None;
            }
            let modes = [Mode::Media, Mode::Audio, Mode::Image, Mode::Pdf];
            if let Some(f) = first {
                let f_idx = match f {
                    Mode::Media => 0,
                    Mode::Audio => 1,
                    Mode::Image => 2,
                    Mode::Pdf => 3,
                };
                if counts[f_idx] == max_count {
                    return Some(f);
                }
            }
            return counts
                .iter()
                .enumerate()
                .max_by_key(|&(_, c)| *c)
                .map(|(i, _)| modes[i]);
        }
    }
    infer_mode_for_extension(path)
}

fn infer_mode_for_extension(p: &Path) -> Option<Mode> {
    let ext = p
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "pdf" {
        return Some(Mode::Pdf);
    }
    if ["mp4", "mkv", "mov", "avi", "webm", "wmv", "flv"].contains(&ext.as_str()) {
        return Some(Mode::Media);
    }
    if ["mp3", "aac", "m4a", "wav", "flac", "ogg", "opus", "wma"].contains(&ext.as_str()) {
        return Some(Mode::Audio);
    }
    if supported(p, Mode::Image) {
        return Some(Mode::Image);
    }
    None
}

fn supported(p: &Path, mode: Mode) -> bool {
    let ext = p
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match mode {
        Mode::Image => [
            "jpg", "jpeg", "jfif", "png", "apng", "webp", "bmp", "tif", "tiff", "heic", "heif",
            "gif", "ico", "cur", "icns", "svg", "qoi", "tga", "dds", "ktx2", "dxt5lz4", "avif",
            "jxr", "wdp", "hdp", "jxl", "jp2", "j2k", "exr", "hdr", "psd",
        ]
        .contains(&ext.as_str()),
        Mode::Media | Mode::Audio => [
            "mp4", "mkv", "mov", "avi", "webm", "wmv", "flv", "mp3", "aac", "m4a", "wav", "flac",
            "ogg", "opus", "wma",
        ]
        .contains(&ext.as_str()),
        Mode::Pdf => [
            "pdf", "jpg", "jpeg", "jfif", "png", "webp", "bmp", "tif", "tiff", "gif", "avif",
            "jxr", "wdp", "hdp", "heic", "heif", "svg",
        ]
        .contains(&ext.as_str()),
    }
}
/// Iterative traversal never follows symlinks/reparse points. Probe failures are
/// per-file diagnostics, not fatal to the remaining import.
pub fn discover(
    paths: Vec<PathBuf>,
    mode: Mode,
    tools: &Tools,
    cancel: &Cancellation,
    emit: impl FnMut(ImportEvent),
) -> Result<()> {
    discover_with(paths, mode, cancel, |path| probe(tools, path, cancel), emit)
}
fn discover_with(
    paths: Vec<PathBuf>,
    mode: Mode,
    cancel: &Cancellation,
    mut read_info: impl FnMut(&Path) -> Result<MediaInfo>,
    mut emit: impl FnMut(ImportEvent),
) -> Result<()> {
    let mut stack: Vec<_> = paths.into_iter().map(|p| (p, None)).collect();
    while let Some((path, root)) = stack.pop() {
        cancel.check()?;
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) => {
                emit(ImportEvent::Skipped(format!("{}: {e}", path.display())));
                continue;
            }
        };
        if reparse(&meta)
            || path.file_name().is_some_and(|s| {
                let name = s.to_string_lossy();
                name.starts_with(".ffcraft-") || name.starts_with(".ffguitool-")
            })
        {
            emit(ImportEvent::Skipped(format!(
                "跳过链接/临时文件 / Link or temporary: {}",
                path.display()
            )));
            continue;
        }
        if meta.is_dir() {
            // The default managed output subtree is excluded during recursive
            // discovery, also across sessions. Explicitly choosing it or a file
            // inside it is allowed; this is not a filename-wide exclusion.
            if root.is_some()
                && path.file_name().is_some_and(|n| {
                    let name = n.to_string_lossy();
                    name.eq_ignore_ascii_case("FFCraft-output")
                        || name.eq_ignore_ascii_case("FFGUITool-output")
                })
            {
                emit(ImportEvent::Skipped(format!(
                    "跳过默认输出目录 / Managed output folder: {}",
                    path.display()
                )));
                continue;
            }
            let root = root.or_else(|| Some(path.clone()));
            match fs::read_dir(&path) {
                Ok(entries) => {
                    for entry in entries {
                        cancel.check()?;
                        match entry {
                            Ok(e) => stack.push((e.path(), root.clone())),
                            Err(e) => emit(ImportEvent::Skipped(e.to_string())),
                        }
                    }
                }
                Err(e) => emit(ImportEvent::Skipped(e.to_string())),
            };
            continue;
        }
        if !meta.is_file() || !supported(&path, mode) {
            emit(ImportEvent::Skipped(format!(
                "模式不匹配 / Unsupported in this mode: {}",
                path.display()
            )));
            continue;
        }
        match crate::canonicalize_clean(&path)
            .map_err(|e| e.to_string())
            .and_then(|p| read_info(&p).map(|i| (p, i)))
        {
            Ok((path, info)) if mode == Mode::Audio && !info.has_audio => {
                cancel.check()?;
                emit(ImportEvent::Skipped(format!(
                    "缺少音轨 / No audio stream: {}",
                    path.display()
                )));
            }
            Ok((path, info)) => {
                cancel.check()?;
                emit(ImportEvent::File { path, root, info });
            }
            Err(e) => {
                cancel.check()?;
                emit(ImportEvent::Skipped(format!("{}: {e}", path.display())));
            }
        }
    }
    Ok(())
}
#[cfg(test)]
mod cache_tests {
    use super::*;
    #[test]
    fn hits_refresh_recency_and_metadata_changes_invalidate_one_entry() {
        let cache = MediaInfoCache::default();
        let modified = SystemTime::UNIX_EPOCH;
        let entry = |i: usize| CachedInfo {
            path: i.to_string().into(),
            size: 1,
            modified,
            info: MediaInfo::default(),
        };
        for i in 0..512 {
            cache.put(entry(i));
        }
        assert!(cache.get(Path::new("0"), 1, modified).is_some());
        cache.put(entry(512));
        assert!(cache.get(Path::new("1"), 1, modified).is_none());
        assert!(cache.get(Path::new("0"), 1, modified).is_some());
        assert!(cache.get(Path::new("2"), 2, modified).is_none());
        assert!(
            cache
                .get(Path::new("3"), 1, modified + Duration::from_secs(1))
                .is_none()
        );
        assert!(cache.get(Path::new("4"), 1, modified).is_some());
    }

    #[test]
    fn jxr_and_extended_image_formats_are_supported_and_routed() {
        for ext in [
            "jxr", "wdp", "hdp", "jfif", "cur", "jxl", "jp2", "j2k", "exr", "hdr", "psd", "apng",
        ] {
            let p = PathBuf::from(format!("sample.{ext}"));
            assert!(
                supported(&p, Mode::Image),
                "expected .{ext} to be supported in Mode::Image"
            );
        }
        for ext in ["jxr", "wdp", "hdp", "avif", "jfif", "heic", "heif", "svg"] {
            let p = PathBuf::from(format!("page.{ext}"));
            assert!(
                supported(&p, Mode::Pdf),
                "expected .{ext} to be supported in Mode::Pdf"
            );
        }
        let img_settings = crate::Settings::new(Mode::Image);
        for ext in ["jxr", "wdp", "hdp", "cur"] {
            assert!(
                crate::should_use_rust_image_pipeline(
                    Path::new(&format!("capture.{ext}")),
                    &img_settings
                ),
                "expected .{ext} to route through pure-Rust/WIC raster pipeline"
            );
        }
        assert_eq!(
            infer_mode_for_path(Path::new("shot.jxr")),
            Some(Mode::Image)
        );
        assert_eq!(
            infer_mode_for_path(Path::new("clip.mp4")),
            Some(Mode::Media)
        );
        assert_eq!(
            infer_mode_for_path(Path::new("song.flac")),
            Some(Mode::Audio)
        );
        assert_eq!(infer_mode_for_path(Path::new("doc.pdf")), Some(Mode::Pdf));
        assert_eq!(infer_mode_for_path(Path::new("readme.txt")), None);
    }
}
