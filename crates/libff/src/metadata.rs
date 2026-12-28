//! ExifTool-grade metadata inspector and lossless selective privacy scrubber.
//!
//! Supports:
//! - **JPEG**: EXIF (IFD0 / ExifIFD / GPSIFD), XMP, IPTC, COM, ICC — lossless tag-level selective scrub (zero re-encoding).
//! - **PNG**: `eXIf`, `tEXt`, `zTXt`, `iTXt` (XMP), `tIME`, `iCCP` — lossless chunk/tag selective scrub with CRC32 rebuild.
//! - **WebP**: RIFF `EXIF`, `XMP `, `ICCP` + `VP8X` flags — lossless chunk/tag selective scrub.
//! - **PDF**: All `/Info` keys, `/Root /Metadata` XMP stream, plus embedded JPEG EXIF scan & selective scrub.
//! - **Video / Audio**: Container & per-stream tags (QuickTime GPS ISO6709, device, creation_time, encoder, author, etc.)
//!   with lossless stream-copy selective metadata filtering.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::Path,
};

use flate2::read::ZlibDecoder;
use serde::{Deserialize, Serialize};
use std::io::Read;

use crate::{
    error::{Error, Result},
    format::ProbeReport,
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetadataCategory {
    Location,
    Device,
    Timestamp,
    Author,
    Document,
    Technical,
}

impl MetadataCategory {
    pub const ALL: [Self; 6] = [
        Self::Location,
        Self::Device,
        Self::Timestamp,
        Self::Author,
        Self::Document,
        Self::Technical,
    ];

    pub const PRIVACY: [Self; 5] = [
        Self::Location,
        Self::Device,
        Self::Timestamp,
        Self::Author,
        Self::Document,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Location => "GPS 与位置",
            Self::Device => "相机与镜头设备",
            Self::Timestamp => "拍摄与修改时间",
            Self::Author => "作者、软件与注释",
            Self::Document => "文档与 XMP 记录",
            Self::Technical => "色彩与技术参数",
        }
    }

    pub fn label_en(self) -> &'static str {
        match self {
            Self::Location => "GPS & Location",
            Self::Device => "Camera & Lens",
            Self::Timestamp => "Timestamps",
            Self::Author => "Author & Software",
            Self::Document => "Document & XMP",
            Self::Technical => "Technical & Color",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrivacyRisk {
    High,
    Medium,
    Low,
    Safe,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataEntry {
    pub id: String,
    pub source: String,
    pub key: String,
    pub label_zh: String,
    pub label_en: String,
    pub value: String,
    pub category: MetadataCategory,
    pub risk: PrivacyRisk,
    pub removable: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MetadataReport {
    pub path: String,
    pub format: String,
    pub entries: Vec<MetadataEntry>,
    pub sensitive_count: usize,
    pub high_risk_count: usize,
    pub has_gps: bool,
    pub gps_summary: Option<String>,
    pub camera_summary: Option<String>,
    pub has_icc_profile: bool,
    pub orientation: Option<u16>,
    pub supports_lossless_strip: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataStripOptions {
    /// Strip every removable entry (still respecting `preserve_orientation` & `preserve_icc_profile`).
    #[serde(default)]
    pub remove_all: bool,
    /// Strip all entries belonging to these categories.
    #[serde(default)]
    pub categories: Vec<MetadataCategory>,
    /// Strip specific entries by `MetadataEntry::id` (or raw tag key).
    #[serde(default)]
    pub entry_ids: Vec<String>,
    /// Keep EXIF Orientation (`0x0112`) so portrait photos never rotate sideways.
    #[serde(default = "default_true")]
    pub preserve_orientation: bool,
    /// Keep embedded ICC color profile so colors never shift.
    #[serde(default = "default_true")]
    pub preserve_icc_profile: bool,
    #[serde(default)]
    pub overwrite: bool,
}

fn default_true() -> bool {
    true
}

impl Default for MetadataStripOptions {
    fn default() -> Self {
        Self {
            remove_all: false,
            categories: MetadataCategory::PRIVACY.to_vec(),
            entry_ids: Vec::new(),
            preserve_orientation: true,
            preserve_icc_profile: true,
            overwrite: false,
        }
    }
}

impl MetadataStripOptions {
    pub fn should_remove(&self, entry: &MetadataEntry) -> bool {
        if !entry.removable {
            return false;
        }
        if self.preserve_orientation && entry.id.ends_with(":ifd0:0x0112") {
            return false;
        }
        if self.preserve_icc_profile
            && matches!(entry.id.as_str(), "jpeg:icc" | "png:iccp" | "webp:iccp")
        {
            return false;
        }
        if self.remove_all {
            return true;
        }
        if self.categories.contains(&entry.category) {
            return true;
        }
        self.entry_ids.iter().any(|wanted| {
            wanted.eq_ignore_ascii_case(&entry.id) || wanted.eq_ignore_ascii_case(&entry.key)
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MetadataStripResult {
    pub output: String,
    pub bytes_before: u64,
    pub bytes_after: u64,
    pub removed_count: usize,
    pub remaining_count: usize,
    pub lossless: bool,
}

/// Inspect metadata for any supported image, PDF, video, or audio file.
/// Pass an optional FFmpeg `ProbeReport` for video/audio container & stream tags.
pub fn inspect_metadata(path: &Path, probe: Option<&ProbeReport>) -> Result<MetadataReport> {
    if !path.is_file() {
        return Err(
            Error::invalid_input("输入文件不存在 / Input file does not exist").with_path(path),
        );
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let mut report = MetadataReport {
        path: path.to_string_lossy().into_owned(),
        format: ext.to_ascii_uppercase(),
        ..MetadataReport::default()
    };

    match ext.as_str() {
        "jpg" | "jpeg" | "jfif" => {
            let bytes = fs::read(path).map_err(|e| Error::io(e.to_string()).with_path(path))?;
            report.format = "JPEG".into();
            report.supports_lossless_strip = true;
            inspect_jpeg(&bytes, &mut report);
        }
        "jxr" | "wdp" | "hdp" => {
            report.format = "JPEG XR".into();
            report.supports_lossless_strip = false;
        }
        "png" => {
            let bytes = fs::read(path).map_err(|e| Error::io(e.to_string()).with_path(path))?;
            report.format = "PNG".into();
            report.supports_lossless_strip = true;
            inspect_png(&bytes, &mut report);
        }
        "webp" => {
            let bytes = fs::read(path).map_err(|e| Error::io(e.to_string()).with_path(path))?;
            report.format = "WebP".into();
            report.supports_lossless_strip = true;
            inspect_webp(&bytes, &mut report);
        }
        "tif" | "tiff" => {
            let bytes = fs::read(path).map_err(|e| Error::io(e.to_string()).with_path(path))?;
            report.format = "TIFF".into();
            report.supports_lossless_strip = false;
            parse_tiff_exif(&bytes, "exif", &mut report);
        }
        "pdf" => {
            report.format = "PDF".into();
            report.supports_lossless_strip = true;
            inspect_pdf_metadata(path, &mut report)?;
        }
        _ => {
            if let Some(p) = probe {
                report.format = p.format.name.to_ascii_uppercase();
                report.supports_lossless_strip = true;
                inspect_probe_metadata(p, &mut report);
            }
        }
    }

    finalize_report_summaries(&mut report);
    Ok(report)
}

/// Losslessly strip selected metadata from JPEG, PNG, WebP, or PDF files without re-encoding pixels.
/// Returns `Ok(None)` if the file format requires container remuxing (video/audio), which `Engine::strip_metadata` handles.
pub fn strip_metadata_pure_rust(
    input: &Path,
    output: &Path,
    options: &MetadataStripOptions,
) -> Result<Option<MetadataStripResult>> {
    if !input.is_file() {
        return Err(
            Error::invalid_input("输入文件不存在 / Input file does not exist").with_path(input),
        );
    }
    let same_file = input == output
        || (output.exists() && fs::canonicalize(input).ok() == fs::canonicalize(output).ok());
    if same_file {
        return Err(Error::invalid_input(
            "输入和输出不能相同 / Input and output must differ",
        ));
    }
    if output.exists() && !options.overwrite {
        return Err(
            Error::invalid_input("输出文件已存在 / Output already exists").with_path(output),
        );
    }
    let ext = input
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let before_report = inspect_metadata(input, None)?;
    let bytes_before = fs::metadata(input).map(|m| m.len()).unwrap_or(0);

    let stripped_bytes = match ext.as_str() {
        "jpg" | "jpeg" => {
            let raw = fs::read(input).map_err(|e| Error::io(e.to_string()).with_path(input))?;
            Some(strip_jpeg_lossless(&raw, &before_report, options)?)
        }
        "png" => {
            let raw = fs::read(input).map_err(|e| Error::io(e.to_string()).with_path(input))?;
            Some(strip_png_lossless(&raw, &before_report, options)?)
        }
        "webp" => {
            let raw = fs::read(input).map_err(|e| Error::io(e.to_string()).with_path(input))?;
            Some(strip_webp_lossless(&raw, &before_report, options)?)
        }
        "pdf" => {
            let parent = output.parent().ok_or_else(|| {
                Error::invalid_input("输出目录无效 / Invalid output directory").with_path(output)
            })?;
            fs::create_dir_all(parent).map_err(|e| Error::io(e.to_string()).with_path(parent))?;
            strip_pdf_metadata_selective(input, output, &before_report, options)?;
            let after_report = inspect_metadata(output, None)?;
            let bytes_after = fs::metadata(output).map(|m| m.len()).unwrap_or(0);
            let removed_count = before_report
                .entries
                .len()
                .saturating_sub(after_report.entries.len());
            return Ok(Some(MetadataStripResult {
                output: output.to_string_lossy().into_owned(),
                bytes_before,
                bytes_after,
                removed_count,
                remaining_count: after_report.entries.len(),
                lossless: true,
            }));
        }
        _ => None,
    };

    let Some(bytes) = stripped_bytes else {
        return Ok(None);
    };

    let parent = output.parent().ok_or_else(|| {
        Error::invalid_input("输出目录无效 / Invalid output directory").with_path(output)
    })?;
    fs::create_dir_all(parent).map_err(|e| Error::io(e.to_string()).with_path(parent))?;
    let mut tmp = tempfile::Builder::new()
        .prefix(".ffcraft-meta-")
        .tempfile_in(parent)
        .map_err(|e| Error::io(e.to_string()).with_path(parent))?;
    tmp.as_file_mut()
        .write_all(&bytes)
        .map_err(|e| Error::io(e.to_string()).with_path(output))?;
    tmp.as_file()
        .sync_all()
        .map_err(|e| Error::io(e.to_string()).with_path(output))?;
    if options.overwrite {
        tmp.persist(output)
            .map_err(|e| Error::io(e.error.to_string()).with_path(output))?;
    } else {
        tmp.persist_noclobber(output)
            .map_err(|e| Error::io(e.error.to_string()).with_path(output))?;
    }

    let after_report = inspect_metadata(output, None)?;
    let bytes_after = bytes.len() as u64;
    let removed_count = before_report
        .entries
        .len()
        .saturating_sub(after_report.entries.len());
    Ok(Some(MetadataStripResult {
        output: output.to_string_lossy().into_owned(),
        bytes_before,
        bytes_after,
        removed_count,
        remaining_count: after_report.entries.len(),
        lossless: true,
    }))
}

/// Compute container/stream metadata keys to drop during FFmpeg remux / transcode.
pub fn keys_to_strip_for_probe(
    report: &MetadataReport,
    options: &MetadataStripOptions,
) -> (bool, Vec<String>) {
    if options.remove_all {
        return (true, Vec::new());
    }
    let mut keys = Vec::new();
    for entry in &report.entries {
        if options.should_remove(entry) {
            keys.push(entry.key.clone());
        }
    }
    (false, keys)
}

fn finalize_report_summaries(report: &mut MetadataReport) {
    let mut sensitive = 0usize;
    let mut high = 0usize;
    let mut has_gps = false;
    let mut lat_val: Option<String> = None;
    let mut lon_val: Option<String> = None;
    let mut quicktime_loc: Option<String> = None;
    let mut make: Option<String> = None;
    let mut model: Option<String> = None;
    let mut lens: Option<String> = None;
    let mut fnumber: Option<String> = None;
    let mut exposure: Option<String> = None;
    let mut iso: Option<String> = None;
    let mut focal: Option<String> = None;

    for e in &report.entries {
        if e.risk != PrivacyRisk::Safe {
            sensitive += 1;
        }
        if e.risk == PrivacyRisk::High {
            high += 1;
        }
        if e.category == MetadataCategory::Location {
            has_gps = true;
        }
        match e.key.as_str() {
            "GPSLatitude" => lat_val = Some(e.value.clone()),
            "GPSLongitude" => lon_val = Some(e.value.clone()),
            "Make" => make = Some(e.value.clone()),
            "Model" => model = Some(e.value.clone()),
            "LensModel" => lens = Some(e.value.clone()),
            "FNumber" => fnumber = Some(e.value.clone()),
            "ExposureTime" => exposure = Some(e.value.clone()),
            "ISOSpeedRatings" => iso = Some(format!("ISO {}", e.value)),
            "FocalLength" => focal = Some(e.value.clone()),
            k if k.to_ascii_lowercase().contains("location") => {
                quicktime_loc = Some(e.value.clone());
            }
            _ => {}
        }
    }

    report.sensitive_count = sensitive;
    report.high_risk_count = high;
    report.has_gps = has_gps;
    report.gps_summary = match (lat_val, lon_val, quicktime_loc) {
        (Some(lat), Some(lon), _) => Some(format!("{lat}, {lon}")),
        (_, _, Some(loc)) => Some(loc),
        _ => None,
    };

    let mut cam_parts = Vec::new();
    match (make, model) {
        (Some(mk), Some(md)) => {
            if md
                .to_ascii_lowercase()
                .starts_with(&mk.to_ascii_lowercase())
            {
                cam_parts.push(md);
            } else {
                cam_parts.push(format!("{mk} {md}"));
            }
        }
        (None, Some(md)) => cam_parts.push(md),
        (Some(mk), None) => cam_parts.push(mk),
        (None, None) => {}
    }
    if let Some(l) = lens {
        cam_parts.push(l);
    }
    let shot: Vec<String> = [focal, fnumber, exposure, iso]
        .into_iter()
        .flatten()
        .collect();
    if !shot.is_empty() {
        cam_parts.push(shot.join(" · "));
    }
    if !cam_parts.is_empty() {
        report.camera_summary = Some(cam_parts.join(" · "));
    }
}

// ---------------------------------------------------------------------------
// 1. JPEG Parser & Lossless Selective Scrubber
// ---------------------------------------------------------------------------

fn inspect_jpeg(data: &[u8], report: &mut MetadataReport) {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return;
    }
    let mut pos = 2usize;
    let mut icc_seen = false;
    while pos + 2 <= data.len() {
        if data[pos] != 0xFF {
            break;
        }
        while pos < data.len() && data[pos] == 0xFF {
            pos += 1;
        }
        if pos >= data.len() {
            break;
        }
        let marker = data[pos];
        pos += 1;
        if marker == 0xD9 || marker == 0xDA {
            break; // EOI or SOS (start of image scan)
        }
        if (0xD0..=0xD7).contains(&marker) || marker == 0x01 {
            continue;
        }
        if pos + 2 > data.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
        if seg_len < 2 || pos + seg_len > data.len() {
            break;
        }
        let payload = &data[pos + 2..pos + seg_len];
        match marker {
            0xE1 => {
                if let Some(tiff) = payload.strip_prefix(b"Exif\0\0") {
                    parse_tiff_exif(tiff, "exif", report);
                } else if let Some(xmp) = payload.strip_prefix(b"http://ns.adobe.com/xap/1.0/\0") {
                    inspect_xmp_xml(xmp, "jpeg:xmp", "XMP", report);
                }
            }
            0xE2 => {
                if payload.starts_with(b"ICC_PROFILE\0") && !icc_seen {
                    icc_seen = true;
                    report.has_icc_profile = true;
                    report.entries.push(MetadataEntry {
                        id: "jpeg:icc".into(),
                        source: "ICC".into(),
                        key: "ICC_PROFILE".into(),
                        label_zh: "ICC 色彩配置文件".into(),
                        label_en: "ICC Color Profile".into(),
                        value: format!("{} bytes", payload.len()),
                        category: MetadataCategory::Technical,
                        risk: PrivacyRisk::Safe,
                        removable: true,
                    });
                }
            }
            0xED => {
                if payload.starts_with(b"Photoshop 3.0\0") {
                    report.entries.push(MetadataEntry {
                        id: "jpeg:iptc".into(),
                        source: "IPTC".into(),
                        key: "IPTC / Photoshop".into(),
                        label_zh: "IPTC / Photoshop 编辑数据".into(),
                        label_en: "IPTC / Photoshop Data".into(),
                        value: format!("{} bytes", payload.len()),
                        category: MetadataCategory::Document,
                        risk: PrivacyRisk::Low,
                        removable: true,
                    });
                }
            }
            0xFE => {
                let text = String::from_utf8_lossy(payload).trim().to_owned();
                if !text.is_empty() {
                    report.entries.push(MetadataEntry {
                        id: "jpeg:com".into(),
                        source: "JPEG".into(),
                        key: "Comment".into(),
                        label_zh: "JPEG 注释".into(),
                        label_en: "JPEG Comment".into(),
                        value: truncate_val(&text, 240),
                        category: MetadataCategory::Author,
                        risk: PrivacyRisk::Low,
                        removable: true,
                    });
                }
            }
            _ => {}
        }
        pos += seg_len;
    }
}

fn strip_jpeg_lossless(
    data: &[u8],
    report: &MetadataReport,
    options: &MetadataStripOptions,
) -> Result<Vec<u8>> {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return Err(Error::invalid_input("无效的 JPEG 文件 / Invalid JPEG file"));
    }
    let drop_ids: BTreeSet<&str> = report
        .entries
        .iter()
        .filter(|e| options.should_remove(e))
        .map(|e| e.id.as_str())
        .collect();
    let drop_xmp = drop_ids.iter().any(|id| id.starts_with("jpeg:xmp"));
    let drop_iptc = drop_ids.contains("jpeg:iptc");
    let drop_com = drop_ids.contains("jpeg:com");
    let drop_icc = drop_ids.contains("jpeg:icc");

    let mut out = Vec::with_capacity(data.len());
    out.extend_from_slice(&[0xFF, 0xD8]);
    let mut pos = 2usize;
    while pos + 2 <= data.len() {
        let seg_start = pos;
        if data[pos] != 0xFF {
            out.extend_from_slice(&data[pos..]);
            break;
        }
        while pos < data.len() && data[pos] == 0xFF {
            pos += 1;
        }
        if pos >= data.len() {
            out.extend_from_slice(&data[seg_start..]);
            break;
        }
        let marker = data[pos];
        pos += 1;
        if marker == 0xDA || marker == 0xD9 {
            // Copy Start-Of-Scan & entire compressed image payload untouched!
            out.extend_from_slice(&data[seg_start..]);
            break;
        }
        if (0xD0..=0xD7).contains(&marker) || marker == 0x01 {
            out.extend_from_slice(&data[seg_start..pos]);
            continue;
        }
        if pos + 2 > data.len() {
            out.extend_from_slice(&data[seg_start..]);
            break;
        }
        let seg_len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
        if seg_len < 2 || pos + seg_len > data.len() {
            out.extend_from_slice(&data[seg_start..]);
            break;
        }
        let payload = &data[pos + 2..pos + seg_len];
        let seg_end = pos + seg_len;
        pos = seg_end;

        match marker {
            0xE1 => {
                if let Some(tiff) = payload.strip_prefix(b"Exif\0\0") {
                    if let Some(rebuilt) = rebuild_filtered_tiff(tiff, "exif", &drop_ids, options) {
                        let new_payload_len = 6 + rebuilt.len();
                        let len16 = u16::try_from(new_payload_len + 2).map_err(|_| {
                            Error::encode(
                                "重建后的 EXIF 段超过 JPEG 64 KiB 限制 / Rebuilt EXIF exceeds 64 KiB JPEG APP1 limit",
                            )
                        })?;
                        out.extend_from_slice(&[0xFF, 0xE1]);
                        out.extend_from_slice(&len16.to_be_bytes());
                        out.extend_from_slice(b"Exif\0\0");
                        out.extend_from_slice(&rebuilt);
                    }
                    continue;
                } else if payload.starts_with(b"http://ns.adobe.com/xap/1.0/\0") && drop_xmp {
                    continue;
                }
            }
            0xE2 if payload.starts_with(b"ICC_PROFILE\0") && drop_icc => continue,
            0xED if payload.starts_with(b"Photoshop 3.0\0") && drop_iptc => continue,
            0xFE if drop_com => continue,
            _ => {}
        }
        out.extend_from_slice(&data[seg_start..seg_end]);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// 2. PNG Parser & Lossless Selective Scrubber
// ---------------------------------------------------------------------------

const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

fn inspect_png(data: &[u8], report: &mut MetadataReport) {
    if data.len() < 8 || &data[0..8] != PNG_SIG {
        return;
    }
    let mut pos = 8usize;
    while pos + 12 <= data.len() {
        let len =
            u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        let ctype = &data[pos + 4..pos + 8];
        if pos + 12 + len > data.len() {
            break;
        }
        let payload = &data[pos + 8..pos + 8 + len];
        match ctype {
            b"eXIf" => parse_tiff_exif(payload, "png:exif", report),
            b"tEXt" => {
                if let Some(nul) = payload.iter().position(|&b| b == 0) {
                    let key = String::from_utf8_lossy(&payload[..nul]).into_owned();
                    let val = String::from_utf8_lossy(&payload[nul + 1..]).into_owned();
                    push_png_text_entry("tEXt", &key, &val, report);
                }
            }
            b"zTXt" => {
                if let Some(nul) = payload.iter().position(|&b| b == 0)
                    && nul + 2 <= payload.len()
                {
                    let key = String::from_utf8_lossy(&payload[..nul]).into_owned();
                    let mut dec = ZlibDecoder::new(&payload[nul + 2..]).take(2 * 1024 * 1024);
                    let mut text = String::new();
                    if dec.read_to_string(&mut text).is_ok() {
                        push_png_text_entry("zTXt", &key, &text, report);
                    }
                }
            }
            b"iTXt" => {
                if let Some(nul) = payload.iter().position(|&b| b == 0) {
                    let key = String::from_utf8_lossy(&payload[..nul]).into_owned();
                    let rest = &payload[nul + 1..];
                    if rest.len() >= 2 {
                        let comp_flag = rest[0];
                        // skip comp_flag, comp_method, language\0, translated\0
                        let mut idx = 2usize;
                        for _ in 0..2 {
                            if let Some(n) = rest[idx..].iter().position(|&b| b == 0) {
                                idx += n + 1;
                            } else {
                                idx = rest.len();
                            }
                        }
                        let raw_text = &rest[idx..];
                        let decoded = if comp_flag == 1 {
                            let mut dec = ZlibDecoder::new(raw_text).take(2 * 1024 * 1024);
                            let mut buf = Vec::new();
                            let _ = dec.read_to_end(&mut buf);
                            buf
                        } else {
                            raw_text.to_vec()
                        };
                        if key == "XML:com.adobe.xmp" {
                            inspect_xmp_xml(&decoded, "png:itxt:xmp", "PNG XMP", report);
                        } else {
                            let val = String::from_utf8_lossy(&decoded).into_owned();
                            push_png_text_entry("iTXt", &key, &val, report);
                        }
                    }
                }
            }
            b"tIME" if payload.len() == 7 => {
                let year = u16::from_be_bytes([payload[0], payload[1]]);
                let val = format!(
                    "{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
                    year, payload[2], payload[3], payload[4], payload[5], payload[6]
                );
                report.entries.push(MetadataEntry {
                    id: "png:time".into(),
                    source: "PNG".into(),
                    key: "tIME".into(),
                    label_zh: "PNG 修改时间".into(),
                    label_en: "PNG Modification Time".into(),
                    value: val,
                    category: MetadataCategory::Timestamp,
                    risk: PrivacyRisk::Medium,
                    removable: true,
                });
            }
            b"iCCP" => {
                report.has_icc_profile = true;
                let name = payload
                    .iter()
                    .position(|&b| b == 0)
                    .map(|n| String::from_utf8_lossy(&payload[..n]).into_owned())
                    .unwrap_or_else(|| "ICC Profile".into());
                report.entries.push(MetadataEntry {
                    id: "png:iccp".into(),
                    source: "ICC".into(),
                    key: "iCCP".into(),
                    label_zh: "ICC 色彩配置文件".into(),
                    label_en: "ICC Color Profile".into(),
                    value: format!("{name} ({} bytes)", payload.len()),
                    category: MetadataCategory::Technical,
                    risk: PrivacyRisk::Safe,
                    removable: true,
                });
            }
            _ => {}
        }
        pos += 12 + len;
    }
}

fn push_png_text_entry(chunk: &str, key: &str, val: &str, report: &mut MetadataReport) {
    let (cat, risk, zh, en) = classify_generic_tag(key);
    report.entries.push(MetadataEntry {
        id: format!("png:{chunk}:{key}"),
        source: format!("PNG {chunk}"),
        key: key.to_owned(),
        label_zh: zh,
        label_en: en,
        value: truncate_val(val.trim(), 240),
        category: cat,
        risk,
        removable: true,
    });
}

fn strip_png_lossless(
    data: &[u8],
    report: &MetadataReport,
    options: &MetadataStripOptions,
) -> Result<Vec<u8>> {
    if data.len() < 8 || &data[0..8] != PNG_SIG {
        return Err(Error::invalid_input("无效的 PNG 文件 / Invalid PNG file"));
    }
    let drop_ids: BTreeSet<&str> = report
        .entries
        .iter()
        .filter(|e| options.should_remove(e))
        .map(|e| e.id.as_str())
        .collect();
    let drop_xmp = drop_ids.iter().any(|id| id.starts_with("png:itxt:xmp"));

    let mut out = Vec::with_capacity(data.len());
    out.extend_from_slice(PNG_SIG);
    let mut pos = 8usize;
    while pos + 12 <= data.len() {
        let len =
            u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        if pos + 12 + len > data.len() {
            out.extend_from_slice(&data[pos..]);
            break;
        }
        let ctype: [u8; 4] = [data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]];
        let payload = &data[pos + 8..pos + 8 + len];
        let chunk_end = pos + 12 + len;

        let drop_chunk = match &ctype {
            b"eXIf" => {
                if let Some(rebuilt) =
                    rebuild_filtered_tiff(payload, "png:exif", &drop_ids, options)
                {
                    write_png_chunk(&mut out, *b"eXIf", &rebuilt);
                }
                pos = chunk_end;
                continue;
            }
            b"tIME" => drop_ids.contains("png:time"),
            b"iCCP" => drop_ids.contains("png:iccp"),
            b"tEXt" | b"zTXt" | b"iTXt" => {
                let key = payload
                    .iter()
                    .position(|&b| b == 0)
                    .map(|n| String::from_utf8_lossy(&payload[..n]).into_owned())
                    .unwrap_or_default();
                let cstr = std::str::from_utf8(&ctype).unwrap_or("tEXt");
                if &ctype == b"iTXt" && key == "XML:com.adobe.xmp" {
                    drop_xmp
                } else {
                    drop_ids.contains(format!("png:{cstr}:{key}").as_str())
                }
            }
            _ => false,
        };
        if !drop_chunk {
            out.extend_from_slice(&data[pos..chunk_end]);
        }
        pos = chunk_end;
    }
    Ok(out)
}

fn write_png_chunk(out: &mut Vec<u8>, ctype: [u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(&ctype);
    out.extend_from_slice(payload);
    let mut crc = 0xFFFF_FFFFu32;
    for &b in ctype.iter().chain(payload.iter()) {
        crc = crc32_step(crc, b);
    }
    out.extend_from_slice(&(!crc).to_be_bytes());
}

fn crc32_step(mut crc: u32, byte: u8) -> u32 {
    crc ^= u32::from(byte);
    for _ in 0..8 {
        let mask = (crc & 1).wrapping_neg();
        crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
    }
    crc
}

// ---------------------------------------------------------------------------
// 3. WebP Parser & Lossless Selective Scrubber
// ---------------------------------------------------------------------------

fn inspect_webp(data: &[u8], report: &mut MetadataReport) {
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WEBP" {
        return;
    }
    let mut pos = 12usize;
    while pos + 8 <= data.len() {
        let fourcc = &data[pos..pos + 4];
        let len = u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
            as usize;
        if pos + 8 + len > data.len() {
            break;
        }
        let payload = &data[pos + 8..pos + 8 + len];
        match fourcc {
            b"EXIF" => {
                let tiff = payload.strip_prefix(b"Exif\0\0").unwrap_or(payload);
                parse_tiff_exif(tiff, "webp:exif", report);
            }
            b"XMP " => inspect_xmp_xml(payload, "webp:xmp", "WebP XMP", report),
            b"ICCP" => {
                report.has_icc_profile = true;
                report.entries.push(MetadataEntry {
                    id: "webp:iccp".into(),
                    source: "ICC".into(),
                    key: "ICCP".into(),
                    label_zh: "ICC 色彩配置文件".into(),
                    label_en: "ICC Color Profile".into(),
                    value: format!("{} bytes", payload.len()),
                    category: MetadataCategory::Technical,
                    risk: PrivacyRisk::Safe,
                    removable: true,
                });
            }
            _ => {}
        }
        pos += 8 + len + (len & 1);
    }
}

fn strip_webp_lossless(
    data: &[u8],
    report: &MetadataReport,
    options: &MetadataStripOptions,
) -> Result<Vec<u8>> {
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WEBP" {
        return Err(Error::invalid_input("无效的 WebP 文件 / Invalid WebP file"));
    }
    let drop_ids: BTreeSet<&str> = report
        .entries
        .iter()
        .filter(|e| options.should_remove(e))
        .map(|e| e.id.as_str())
        .collect();
    let drop_xmp = drop_ids.iter().any(|id| id.starts_with("webp:xmp"));
    let drop_icc = drop_ids.contains("webp:iccp");

    let mut chunks: Vec<([u8; 4], Vec<u8>)> = Vec::new();
    let mut has_exif = false;
    let mut has_xmp = false;
    let mut has_icc = false;

    let mut pos = 12usize;
    while pos + 8 <= data.len() {
        let fourcc: [u8; 4] = [data[pos], data[pos + 1], data[pos + 2], data[pos + 3]];
        let len = u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
            as usize;
        if pos + 8 + len > data.len() {
            break;
        }
        let payload = &data[pos + 8..pos + 8 + len];
        pos += 8 + len + (len & 1);

        match &fourcc {
            b"EXIF" => {
                let tiff = payload.strip_prefix(b"Exif\0\0").unwrap_or(payload);
                if let Some(rebuilt) = rebuild_filtered_tiff(tiff, "webp:exif", &drop_ids, options)
                {
                    has_exif = true;
                    chunks.push((*b"EXIF", rebuilt));
                }
            }
            b"XMP " => {
                if !drop_xmp {
                    has_xmp = true;
                    chunks.push((*b"XMP ", payload.to_vec()));
                }
            }
            b"ICCP" => {
                if !drop_icc {
                    has_icc = true;
                    chunks.push((*b"ICCP", payload.to_vec()));
                }
            }
            _ => chunks.push((fourcc, payload.to_vec())),
        }
    }

    // Update VP8X header flags so WebP decoders agree with the remaining metadata chunks.
    for (fourcc, payload) in &mut chunks {
        if fourcc == b"VP8X" && !payload.is_empty() {
            if has_icc {
                payload[0] |= 1 << 5;
            } else {
                payload[0] &= !(1 << 5);
            }
            if has_exif {
                payload[0] |= 1 << 3;
            } else {
                payload[0] &= !(1 << 3);
            }
            if has_xmp {
                payload[0] |= 1 << 2;
            } else {
                payload[0] &= !(1 << 2);
            }
        }
    }

    let mut body = Vec::with_capacity(data.len());
    body.extend_from_slice(b"WEBP");
    for (fourcc, payload) in chunks {
        body.extend_from_slice(&fourcc);
        body.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        body.extend_from_slice(&payload);
        if payload.len() % 2 == 1 {
            body.push(0);
        }
    }
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

// ---------------------------------------------------------------------------
// 4. PDF Metadata Inspector & Selective Scrubber
// ---------------------------------------------------------------------------

fn inspect_pdf_metadata(path: &Path, report: &mut MetadataReport) -> Result<()> {
    let doc = lopdf::Document::load(path)
        .map_err(|e| Error::invalid_input(format!("PDF 打开失败 / Failed to load PDF: {e}")))?;

    if let Ok(info_ref) = doc.trailer.get(b"Info") {
        let dict_opt = match info_ref {
            lopdf::Object::Reference(id) => doc.get_dictionary(*id).ok(),
            lopdf::Object::Dictionary(d) => Some(d),
            _ => None,
        };
        if let Some(dict) = dict_opt {
            for (key_bytes, obj) in dict.iter() {
                let key = String::from_utf8_lossy(key_bytes).into_owned();
                let val = decode_pdf_string(obj);
                if val.is_empty() {
                    continue;
                }
                let (cat, risk, zh, en) = classify_pdf_info_key(&key);
                report.entries.push(MetadataEntry {
                    id: format!("pdf:info:{key}"),
                    source: "PDF Info".into(),
                    key,
                    label_zh: zh,
                    label_en: en,
                    value: truncate_val(&val, 240),
                    category: cat,
                    risk,
                    removable: true,
                });
            }
        }
    }

    if let Ok(root_id) = doc
        .trailer
        .get(b"Root")
        .and_then(lopdf::Object::as_reference)
        && let Ok(root) = doc.get_dictionary(root_id)
        && let Ok(meta_ref) = root.get(b"Metadata").and_then(lopdf::Object::as_reference)
        && let Ok(lopdf::Object::Stream(stream)) = doc.get_object(meta_ref)
    {
        let xml = stream
            .decompressed_content()
            .unwrap_or_else(|_| stream.content.clone());
        let before = report.entries.len();
        inspect_xmp_xml(&xml, "pdf:xmp", "PDF XMP", report);
        if report.entries.len() == before && !xml.is_empty() {
            report.entries.push(MetadataEntry {
                id: "pdf:xmp".into(),
                source: "PDF XMP".into(),
                key: "XMP Metadata Stream".into(),
                label_zh: "PDF XMP 文档元数据流".into(),
                label_en: "PDF XMP Metadata Stream".into(),
                value: format!("{} bytes", xml.len()),
                category: MetadataCategory::Document,
                risk: PrivacyRisk::Low,
                removable: true,
            });
        }
    }

    // Check embedded JPEG images for hidden EXIF/GPS!
    let mut embedded_exif_count = 0usize;
    let mut embedded_gps = false;
    for obj in doc.objects.values() {
        if let lopdf::Object::Stream(stream) = obj {
            let is_dct = stream
                .dict
                .get(b"Filter")
                .ok()
                .map(|f| format!("{f:?}").contains("DCTDecode"))
                .unwrap_or(false);
            if is_dct && stream.content.starts_with(&[0xFF, 0xD8]) {
                let mut sub = MetadataReport::default();
                inspect_jpeg(&stream.content, &mut sub);
                if sub.entries.iter().any(|e| e.risk != PrivacyRisk::Safe) {
                    embedded_exif_count += 1;
                    if sub
                        .entries
                        .iter()
                        .any(|e| e.category == MetadataCategory::Location)
                    {
                        embedded_gps = true;
                    }
                }
            }
        }
    }
    if embedded_exif_count > 0 {
        report.entries.push(MetadataEntry {
            id: "pdf:embedded_exif".into(),
            source: "PDF Image EXIF".into(),
            key: "EmbeddedImageEXIF".into(),
            label_zh: "内嵌图片 EXIF 隐私数据".into(),
            label_en: "Embedded Image EXIF Metadata".into(),
            value: if embedded_gps {
                format!("{embedded_exif_count} 张内嵌图片含 EXIF（含 GPS 定位！）")
            } else {
                format!("{embedded_exif_count} 张内嵌图片含 EXIF 元数据")
            },
            category: if embedded_gps {
                MetadataCategory::Location
            } else {
                MetadataCategory::Device
            },
            risk: if embedded_gps {
                PrivacyRisk::High
            } else {
                PrivacyRisk::Medium
            },
            removable: true,
        });
    }

    Ok(())
}

fn strip_pdf_metadata_selective(
    input: &Path,
    output: &Path,
    report: &MetadataReport,
    options: &MetadataStripOptions,
) -> Result<()> {
    let mut doc = lopdf::Document::load(input)
        .map_err(|e| Error::invalid_input(format!("PDF 打开失败 / Failed to load PDF: {e}")))?;

    let drop_ids: BTreeSet<&str> = report
        .entries
        .iter()
        .filter(|e| options.should_remove(e))
        .map(|e| e.id.as_str())
        .collect();

    if options.remove_all {
        doc.trailer.remove(b"Info");
    } else if let Ok(info_ref) = doc.trailer.get(b"Info").cloned() {
        let keys_to_drop: Vec<Vec<u8>> = drop_ids
            .iter()
            .filter_map(|id| id.strip_prefix("pdf:info:"))
            .map(|k| k.as_bytes().to_vec())
            .collect();
        if !keys_to_drop.is_empty() {
            let empty_after = match info_ref {
                lopdf::Object::Reference(id) => {
                    if let Ok(dict) = doc.get_dictionary_mut(id) {
                        for k in &keys_to_drop {
                            dict.remove(k);
                        }
                        dict.is_empty()
                    } else {
                        false
                    }
                }
                lopdf::Object::Dictionary(mut d) => {
                    for k in &keys_to_drop {
                        d.remove(k);
                    }
                    let empty = d.is_empty();
                    if !empty {
                        doc.trailer.set(b"Info", lopdf::Object::Dictionary(d));
                    }
                    empty
                }
                _ => false,
            };
            if empty_after {
                doc.trailer.remove(b"Info");
            }
        }
    }

    let drop_xmp = options.remove_all || drop_ids.iter().any(|id| id.starts_with("pdf:xmp"));
    if drop_xmp
        && let Ok(root_id) = doc
            .trailer
            .get(b"Root")
            .and_then(lopdf::Object::as_reference)
        && let Ok(root) = doc.get_dictionary_mut(root_id)
    {
        root.remove(b"Metadata");
    }

    let drop_embedded_exif = options.remove_all
        || drop_ids.contains("pdf:embedded_exif")
        || options.categories.iter().any(|c| {
            matches!(
                c,
                MetadataCategory::Location
                    | MetadataCategory::Device
                    | MetadataCategory::Timestamp
                    | MetadataCategory::Author
            )
        });
    if drop_embedded_exif {
        let strip_all_privacy = MetadataStripOptions {
            remove_all: true,
            preserve_orientation: true,
            preserve_icc_profile: true,
            ..Default::default()
        };
        for obj in doc.objects.values_mut() {
            if let lopdf::Object::Stream(stream) = obj {
                let is_dct = stream
                    .dict
                    .get(b"Filter")
                    .ok()
                    .map(|f| format!("{f:?}").contains("DCTDecode"))
                    .unwrap_or(false);
                if is_dct && stream.content.starts_with(&[0xFF, 0xD8]) {
                    let mut sub = MetadataReport::default();
                    inspect_jpeg(&stream.content, &mut sub);
                    if !sub.entries.is_empty()
                        && let Ok(cleaned) =
                            strip_jpeg_lossless(&stream.content, &sub, &strip_all_privacy)
                    {
                        stream.content = cleaned;
                        stream.dict.set(
                            b"Length",
                            lopdf::Object::Integer(stream.content.len() as i64),
                        );
                    }
                }
            }
        }
    }

    doc.prune_objects();
    let parent = output.parent().ok_or_else(|| {
        Error::invalid_input("输出目录无效 / Invalid output directory").with_path(output)
    })?;
    let mut tmp = tempfile::Builder::new()
        .prefix(".ffcraft-pdf-meta-")
        .suffix(".pdf")
        .tempfile_in(parent)
        .map_err(|e| Error::io(e.to_string()).with_path(parent))?;
    doc.save_to(tmp.as_file_mut())
        .map_err(|e| Error::encode(format!("PDF 保存失败 / Failed to save PDF: {e}")))?;
    tmp.as_file()
        .sync_all()
        .map_err(|e| Error::io(e.to_string()).with_path(output))?;
    if options.overwrite {
        tmp.persist(output)
            .map_err(|e| Error::io(e.error.to_string()).with_path(output))?;
    } else {
        tmp.persist_noclobber(output)
            .map_err(|e| Error::io(e.error.to_string()).with_path(output))?;
    }
    Ok(())
}

fn decode_pdf_string(obj: &lopdf::Object) -> String {
    let bytes = match obj {
        lopdf::Object::String(b, _) => b.as_slice(),
        _ => return String::new(),
    };
    if bytes.starts_with(&[0xFE, 0xFF]) && bytes.len() >= 2 {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units).trim().to_owned()
    } else {
        String::from_utf8_lossy(bytes).trim().to_owned()
    }
}

fn classify_pdf_info_key(key: &str) -> (MetadataCategory, PrivacyRisk, String, String) {
    match key {
        "Author" => (
            MetadataCategory::Author,
            PrivacyRisk::Medium,
            "文档作者".into(),
            "Author".into(),
        ),
        "Creator" => (
            MetadataCategory::Author,
            PrivacyRisk::Low,
            "创建程序".into(),
            "Creator Application".into(),
        ),
        "Producer" => (
            MetadataCategory::Document,
            PrivacyRisk::Low,
            "PDF 生成引擎".into(),
            "PDF Producer".into(),
        ),
        "CreationDate" => (
            MetadataCategory::Timestamp,
            PrivacyRisk::Medium,
            "创建时间".into(),
            "Creation Date".into(),
        ),
        "ModDate" => (
            MetadataCategory::Timestamp,
            PrivacyRisk::Medium,
            "修改时间".into(),
            "Modification Date".into(),
        ),
        "Title" => (
            MetadataCategory::Document,
            PrivacyRisk::Low,
            "文档标题".into(),
            "Title".into(),
        ),
        "Subject" => (
            MetadataCategory::Document,
            PrivacyRisk::Low,
            "文档主题".into(),
            "Subject".into(),
        ),
        "Keywords" => (
            MetadataCategory::Document,
            PrivacyRisk::Low,
            "关键词".into(),
            "Keywords".into(),
        ),
        _ => (
            MetadataCategory::Document,
            PrivacyRisk::Low,
            key.to_owned(),
            key.to_owned(),
        ),
    }
}

// ---------------------------------------------------------------------------
// 5. Video / Audio Container & Stream Metadata Inspector
// ---------------------------------------------------------------------------

fn inspect_probe_metadata(probe: &ProbeReport, report: &mut MetadataReport) {
    for (k, v) in &probe.metadata {
        let trimmed = v.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (cat, risk, zh, en) = classify_generic_tag(k);
        report.entries.push(MetadataEntry {
            id: format!("container:{k}"),
            source: "Container".into(),
            key: k.clone(),
            label_zh: zh,
            label_en: en,
            value: truncate_val(trimmed, 240),
            category: cat,
            risk,
            removable: true,
        });
    }
    for stream in &probe.streams {
        for (k, v) in &stream.metadata {
            let trimmed = v.trim();
            if trimmed.is_empty() {
                continue;
            }
            let (cat, risk, zh, en) = classify_generic_tag(k);
            report.entries.push(MetadataEntry {
                id: format!("stream:{}:{k}", stream.index),
                source: format!("Stream #{}", stream.index),
                key: k.clone(),
                label_zh: zh,
                label_en: en,
                value: truncate_val(trimmed, 240),
                category: cat,
                risk,
                removable: !k.eq_ignore_ascii_case("rotate"),
            });
        }
    }
}

fn classify_generic_tag(key: &str) -> (MetadataCategory, PrivacyRisk, String, String) {
    let lower = key.to_ascii_lowercase();
    if lower.contains("location")
        || lower.contains("gps")
        || lower.contains("latitude")
        || lower.contains("longitude")
    {
        return (
            MetadataCategory::Location,
            PrivacyRisk::High,
            "地理位置 / GPS".into(),
            "Location / GPS".into(),
        );
    }
    if lower.contains("serial") || lower.contains("owner") {
        return (
            MetadataCategory::Device,
            PrivacyRisk::High,
            "设备序列号 / 所有者".into(),
            "Device Serial / Owner".into(),
        );
    }
    if lower.contains("make")
        || lower.contains("model")
        || lower.contains("lens")
        || lower.contains("device")
        || lower.contains("camera")
    {
        return (
            MetadataCategory::Device,
            PrivacyRisk::Medium,
            format!("设备信息 ({key})"),
            format!("Device ({key})"),
        );
    }
    if lower.contains("date")
        || lower.contains("time")
        || lower.contains("created")
        || lower.contains("year")
    {
        return (
            MetadataCategory::Timestamp,
            PrivacyRisk::Medium,
            "拍摄 / 创建时间".into(),
            "Creation / Date Time".into(),
        );
    }
    if lower.contains("artist")
        || lower.contains("author")
        || lower.contains("creator")
        || lower.contains("copyright")
        || lower.contains("comment")
        || lower.contains("software")
        || lower.contains("encoder")
        || lower.contains("album")
        || lower.contains("title")
        || lower.contains("handler_name")
    {
        return (
            MetadataCategory::Author,
            PrivacyRisk::Low,
            key.to_owned(),
            key.to_owned(),
        );
    }
    if lower.contains("brand")
        || lower.contains("language")
        || lower.contains("rotate")
        || lower.contains("color")
    {
        return (
            MetadataCategory::Technical,
            PrivacyRisk::Safe,
            key.to_owned(),
            key.to_owned(),
        );
    }
    (
        MetadataCategory::Document,
        PrivacyRisk::Low,
        key.to_owned(),
        key.to_owned(),
    )
}

// ---------------------------------------------------------------------------
// 6. Lightweight XMP XML Extractor
// ---------------------------------------------------------------------------

fn inspect_xmp_xml(xml_bytes: &[u8], id_prefix: &str, source: &str, report: &mut MetadataReport) {
    let text = String::from_utf8_lossy(xml_bytes);
    let interesting = [
        (
            "xmp:CreatorTool",
            "编辑软件",
            "Creator Tool",
            MetadataCategory::Author,
            PrivacyRisk::Low,
        ),
        (
            "xmp:CreateDate",
            "XMP 创建时间",
            "XMP Create Date",
            MetadataCategory::Timestamp,
            PrivacyRisk::Medium,
        ),
        (
            "xmp:ModifyDate",
            "XMP 修改时间",
            "XMP Modify Date",
            MetadataCategory::Timestamp,
            PrivacyRisk::Medium,
        ),
        (
            "photoshop:DateCreated",
            "Photoshop 拍摄时间",
            "Photoshop Date Created",
            MetadataCategory::Timestamp,
            PrivacyRisk::Medium,
        ),
        (
            "pdf:Producer",
            "PDF 生成工具",
            "PDF Producer",
            MetadataCategory::Document,
            PrivacyRisk::Low,
        ),
        (
            "dc:creator",
            "创作者",
            "Creator",
            MetadataCategory::Author,
            PrivacyRisk::Medium,
        ),
        (
            "aux:Lens",
            "镜头信息 (XMP)",
            "Lens (XMP)",
            MetadataCategory::Device,
            PrivacyRisk::Medium,
        ),
        (
            "aux:SerialNumber",
            "机身序列号 (XMP)",
            "Serial Number (XMP)",
            MetadataCategory::Device,
            PrivacyRisk::High,
        ),
        (
            "exif:GPSLatitude",
            "GPS 纬度 (XMP)",
            "GPS Latitude (XMP)",
            MetadataCategory::Location,
            PrivacyRisk::High,
        ),
        (
            "exif:GPSLongitude",
            "GPS 经度 (XMP)",
            "GPS Longitude (XMP)",
            MetadataCategory::Location,
            PrivacyRisk::High,
        ),
        (
            "xmpMM:DocumentID",
            "文档唯一 ID",
            "Document ID",
            MetadataCategory::Document,
            PrivacyRisk::Low,
        ),
    ];
    let mut found = 0usize;
    for (tag, zh, en, cat, risk) in interesting {
        if let Some(val) = extract_xml_attr_or_elem(&text, tag) {
            found += 1;
            report.entries.push(MetadataEntry {
                id: format!("{id_prefix}:{tag}"),
                source: source.to_owned(),
                key: tag.to_owned(),
                label_zh: zh.to_owned(),
                label_en: en.to_owned(),
                value: truncate_val(&val, 200),
                category: cat,
                risk,
                removable: true,
            });
        }
    }
    if found == 0 && !text.trim().is_empty() {
        report.entries.push(MetadataEntry {
            id: id_prefix.to_owned(),
            source: source.to_owned(),
            key: "XMP".into(),
            label_zh: "XMP 扩展元数据块".into(),
            label_en: "XMP Metadata Packet".into(),
            value: format!("{} bytes", xml_bytes.len()),
            category: MetadataCategory::Document,
            risk: PrivacyRisk::Low,
            removable: true,
        });
    }
}

fn extract_xml_attr_or_elem(xml: &str, name: &str) -> Option<String> {
    // Attribute form: name="value"
    let attr_pat = format!("{name}=\"");
    if let Some(start) = xml.find(&attr_pat) {
        let rest = &xml[start + attr_pat.len()..];
        if let Some(end) = rest.find('"') {
            let v = rest[..end].trim();
            if !v.is_empty() {
                return Some(v.to_owned());
            }
        }
    }
    // Element form: <name>value</name> or nested <rdf:li>value</rdf:li>
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    if let Some(s) = xml.find(&open) {
        let rest = &xml[s + open.len()..];
        if let Some(e) = rest.find(&close) {
            let inner = &rest[..e];
            if let Some(li_s) = inner.find("<rdf:li>") {
                let li_rest = &inner[li_s + 8..];
                if let Some(li_e) = li_rest.find("</rdf:li>") {
                    let v = li_rest[..li_e].trim();
                    if !v.is_empty() {
                        return Some(v.to_owned());
                    }
                }
            }
            let stripped = inner.trim();
            if !stripped.is_empty() && !stripped.contains('<') {
                return Some(stripped.to_owned());
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// 7. Pure-Rust TIFF / EXIF IFD Parser & Selective Rebuilder
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Endian {
    Little,
    Big,
}

impl Endian {
    fn u16(self, b: &[u8]) -> u16 {
        match self {
            Self::Little => u16::from_le_bytes([b[0], b[1]]),
            Self::Big => u16::from_be_bytes([b[0], b[1]]),
        }
    }
    fn u32(self, b: &[u8]) -> u32 {
        match self {
            Self::Little => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            Self::Big => u32::from_be_bytes([b[0], b[1], b[2], b[3]]),
        }
    }
    fn i32(self, b: &[u8]) -> i32 {
        self.u32(b) as i32
    }
}

#[derive(Clone, Debug)]
struct RawIfdEntry {
    tag: u16,
    typ: u16,
    count: u32,
    raw_bytes: Vec<u8>,
}

fn tiff_type_size(typ: u16) -> usize {
    match typ {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 => 4,
        5 | 10 | 12 => 8,
        _ => 0,
    }
}

fn parse_tiff_header(tiff: &[u8]) -> Option<(Endian, usize)> {
    if tiff.len() < 8 {
        return None;
    }
    let endian = match &tiff[0..2] {
        b"II" => Endian::Little,
        b"MM" => Endian::Big,
        _ => return None,
    };
    if endian.u16(&tiff[2..4]) != 42 {
        return None;
    }
    let ifd0_off = endian.u32(&tiff[4..8]) as usize;
    if ifd0_off >= tiff.len() {
        return None;
    }
    Some((endian, ifd0_off))
}

fn read_ifd_entries(tiff: &[u8], endian: Endian, offset: usize) -> Vec<RawIfdEntry> {
    if offset + 2 > tiff.len() {
        return Vec::new();
    }
    let count = endian.u16(&tiff[offset..offset + 2]) as usize;
    let mut entries = Vec::new();
    for i in 0..count.min(256) {
        let pos = offset + 2 + i * 12;
        if pos + 12 > tiff.len() {
            break;
        }
        let tag = endian.u16(&tiff[pos..pos + 2]);
        let typ = endian.u16(&tiff[pos + 2..pos + 4]);
        let cnt = endian.u32(&tiff[pos + 4..pos + 8]);
        let unit = tiff_type_size(typ);
        let Some(total) = (cnt as usize).checked_mul(unit) else {
            continue;
        };
        if total == 0 || total > 512 * 1024 {
            continue;
        }
        let raw_bytes = if total <= 4 {
            tiff[pos + 8..pos + 8 + total].to_vec()
        } else {
            let val_off = endian.u32(&tiff[pos + 8..pos + 12]) as usize;
            if val_off + total > tiff.len() {
                continue;
            }
            tiff[val_off..val_off + total].to_vec()
        };
        entries.push(RawIfdEntry {
            tag,
            typ,
            count: cnt,
            raw_bytes,
        });
    }
    entries
}

fn parse_tiff_exif(tiff: &[u8], id_prefix: &str, report: &mut MetadataReport) {
    let Some((endian, ifd0_off)) = parse_tiff_header(tiff) else {
        return;
    };
    let ifd0 = read_ifd_entries(tiff, endian, ifd0_off);
    let mut exif_off = None;
    let mut gps_off = None;

    for e in &ifd0 {
        if e.tag == 0x8769 && e.raw_bytes.len() >= 4 {
            exif_off = Some(endian.u32(&e.raw_bytes[0..4]) as usize);
            continue;
        }
        if e.tag == 0x8825 && e.raw_bytes.len() >= 4 {
            gps_off = Some(endian.u32(&e.raw_bytes[0..4]) as usize);
            continue;
        }
        if e.tag == 0x0112 && e.raw_bytes.len() >= 2 {
            report.orientation = Some(endian.u16(&e.raw_bytes[0..2]));
        }
        if let Some(entry) = decode_exif_entry(id_prefix, "ifd0", endian, e) {
            report.entries.push(entry);
        }
    }

    if let Some(off) = exif_off {
        for e in read_ifd_entries(tiff, endian, off) {
            if let Some(entry) = decode_exif_entry(id_prefix, "exif", endian, &e) {
                report.entries.push(entry);
            }
        }
    }

    if let Some(off) = gps_off {
        let gps_entries = read_ifd_entries(tiff, endian, off);
        let mut refs: BTreeMap<u16, String> = BTreeMap::new();
        for e in &gps_entries {
            if matches!(e.tag, 0x0001 | 0x0003 | 0x0005) {
                let s = decode_ascii(&e.raw_bytes);
                if !s.is_empty() {
                    refs.insert(e.tag, s);
                } else if e.tag == 0x0005 && !e.raw_bytes.is_empty() {
                    refs.insert(
                        e.tag,
                        if e.raw_bytes[0] == 1 {
                            "-".into()
                        } else {
                            "+".into()
                        },
                    );
                }
            }
        }
        for e in &gps_entries {
            if matches!(e.tag, 0x0001 | 0x0003 | 0x0005) {
                continue; // Folded cleanly into Lat / Lon / Alt
            }
            if let Some(entry) = decode_gps_entry(id_prefix, endian, e, &refs) {
                report.entries.push(entry);
            }
        }
    }
}

fn decode_ascii(raw: &[u8]) -> String {
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[..end]).trim().to_owned()
}

fn decode_rational(endian: Endian, raw: &[u8]) -> Option<(u32, u32)> {
    if raw.len() < 8 {
        return None;
    }
    let num = endian.u32(&raw[0..4]);
    let den = endian.u32(&raw[4..8]);
    (den != 0).then_some((num, den))
}

fn decode_srational(endian: Endian, raw: &[u8]) -> Option<(i32, i32)> {
    if raw.len() < 8 {
        return None;
    }
    let num = endian.i32(&raw[0..4]);
    let den = endian.i32(&raw[4..8]);
    (den != 0).then_some((num, den))
}

fn decode_dms(endian: Endian, raw: &[u8], hemi: &str) -> Option<String> {
    if raw.len() < 24 {
        return None;
    }
    let (d_n, d_d) = decode_rational(endian, &raw[0..8])?;
    let (m_n, m_d) = decode_rational(endian, &raw[8..16])?;
    let (s_n, s_d) = decode_rational(endian, &raw[16..24])?;
    let d = f64::from(d_n) / f64::from(d_d);
    let m = f64::from(m_n) / f64::from(m_d);
    let s = f64::from(s_n) / f64::from(s_d);
    let dec = d + m / 60.0 + s / 3600.0;
    let sign = if matches!(hemi, "S" | "W") { -dec } else { dec };
    Some(format!(
        "{sign:.6}° {hemi} ({:.0}° {:.0}' {:.1}\")",
        d, m, s
    ))
}

fn decode_gps_entry(
    id_prefix: &str,
    endian: Endian,
    e: &RawIfdEntry,
    refs: &BTreeMap<u16, String>,
) -> Option<MetadataEntry> {
    let (key, zh, en, value) = match e.tag {
        0x0002 => {
            let hemi = refs.get(&0x0001).map(String::as_str).unwrap_or("N");
            (
                "GPSLatitude",
                "GPS 纬度",
                "GPS Latitude",
                decode_dms(endian, &e.raw_bytes, hemi)?,
            )
        }
        0x0004 => {
            let hemi = refs.get(&0x0003).map(String::as_str).unwrap_or("E");
            (
                "GPSLongitude",
                "GPS 经度",
                "GPS Longitude",
                decode_dms(endian, &e.raw_bytes, hemi)?,
            )
        }
        0x0006 => {
            let (n, d) = decode_rational(endian, &e.raw_bytes)?;
            let sign = refs.get(&0x0005).map(String::as_str).unwrap_or("");
            let alt = f64::from(n) / f64::from(d);
            (
                "GPSAltitude",
                "GPS 海拔高度",
                "GPS Altitude",
                format!("{sign}{alt:.1} m"),
            )
        }
        0x0007 if e.raw_bytes.len() >= 24 => {
            let (h_n, h_d) = decode_rational(endian, &e.raw_bytes[0..8])?;
            let (m_n, m_d) = decode_rational(endian, &e.raw_bytes[8..16])?;
            let (s_n, s_d) = decode_rational(endian, &e.raw_bytes[16..24])?;
            (
                "GPSTimeStamp",
                "GPS 时间 (UTC)",
                "GPS Timestamp (UTC)",
                format!("{:02}:{:02}:{:02} UTC", h_n / h_d, m_n / m_d, s_n / s_d),
            )
        }
        0x001D => (
            "GPSDateStamp",
            "GPS 日期",
            "GPS Date",
            decode_ascii(&e.raw_bytes),
        ),
        0x0011 => {
            let (n, d) = decode_rational(endian, &e.raw_bytes)?;
            (
                "GPSImgDirection",
                "拍摄方位角",
                "GPS Image Direction",
                format!("{:.1}°", f64::from(n) / f64::from(d)),
            )
        }
        _ => return None,
    };
    if value.trim().is_empty() {
        return None;
    }
    Some(MetadataEntry {
        id: format!("{id_prefix}:gps:0x{:04x}", e.tag),
        source: "GPS".into(),
        key: key.into(),
        label_zh: zh.into(),
        label_en: en.into(),
        value,
        category: MetadataCategory::Location,
        risk: PrivacyRisk::High,
        removable: true,
    })
}

fn decode_exif_entry(
    id_prefix: &str,
    ifd_name: &str,
    endian: Endian,
    e: &RawIfdEntry,
) -> Option<MetadataEntry> {
    let (key, zh, en, cat, risk) = match (ifd_name, e.tag) {
        ("ifd0", 0x010F) => (
            "Make",
            "相机厂商",
            "Camera Make",
            MetadataCategory::Device,
            PrivacyRisk::Medium,
        ),
        ("ifd0", 0x0110) => (
            "Model",
            "相机/手机型号",
            "Camera Model",
            MetadataCategory::Device,
            PrivacyRisk::Medium,
        ),
        ("ifd0", 0x0112) => (
            "Orientation",
            "图像方向",
            "Orientation",
            MetadataCategory::Technical,
            PrivacyRisk::Safe,
        ),
        ("ifd0", 0x0131) => (
            "Software",
            "处理软件 / 系统版本",
            "Software",
            MetadataCategory::Device,
            PrivacyRisk::Medium,
        ),
        ("ifd0", 0x0132) => (
            "DateTime",
            "文件修改时间",
            "Modify Date",
            MetadataCategory::Timestamp,
            PrivacyRisk::Medium,
        ),
        ("ifd0", 0x013B) => (
            "Artist",
            "拍摄者 / 作者",
            "Artist",
            MetadataCategory::Author,
            PrivacyRisk::Medium,
        ),
        ("ifd0", 0x013C) => (
            "HostComputer",
            "主机设备",
            "Host Computer",
            MetadataCategory::Device,
            PrivacyRisk::Medium,
        ),
        ("ifd0", 0x010E) => (
            "ImageDescription",
            "图像描述",
            "Image Description",
            MetadataCategory::Author,
            PrivacyRisk::Low,
        ),
        ("ifd0", 0x8298) => (
            "Copyright",
            "版权信息",
            "Copyright",
            MetadataCategory::Author,
            PrivacyRisk::Low,
        ),
        ("exif", 0x829A) => (
            "ExposureTime",
            "快门速度",
            "Exposure Time",
            MetadataCategory::Technical,
            PrivacyRisk::Safe,
        ),
        ("exif", 0x829D) => (
            "FNumber",
            "光圈值",
            "Aperture (F-Number)",
            MetadataCategory::Technical,
            PrivacyRisk::Safe,
        ),
        ("exif", 0x8827) => (
            "ISOSpeedRatings",
            "ISO 感光度",
            "ISO Speed",
            MetadataCategory::Technical,
            PrivacyRisk::Safe,
        ),
        ("exif", 0x9003) => (
            "DateTimeOriginal",
            "原始拍摄时间",
            "Date Taken",
            MetadataCategory::Timestamp,
            PrivacyRisk::Medium,
        ),
        ("exif", 0x9004) => (
            "DateTimeDigitized",
            "数字化时间",
            "Create Date",
            MetadataCategory::Timestamp,
            PrivacyRisk::Medium,
        ),
        ("exif", 0x9010) => (
            "OffsetTime",
            "修改时区偏移",
            "Offset Time",
            MetadataCategory::Timestamp,
            PrivacyRisk::Medium,
        ),
        ("exif", 0x9011) => (
            "OffsetTimeOriginal",
            "拍摄时区偏移",
            "Offset Time Original",
            MetadataCategory::Timestamp,
            PrivacyRisk::Medium,
        ),
        ("exif", 0x920A) => (
            "FocalLength",
            "镜头焦距",
            "Focal Length",
            MetadataCategory::Technical,
            PrivacyRisk::Safe,
        ),
        ("exif", 0xA405) => (
            "FocalLengthIn35mmFilm",
            "等效 35mm 焦距",
            "35mm Focal Length",
            MetadataCategory::Technical,
            PrivacyRisk::Safe,
        ),
        ("exif", 0x927C) => (
            "MakerNote",
            "厂商私有数据 (MakerNote)",
            "MakerNote",
            MetadataCategory::Device,
            PrivacyRisk::Medium,
        ),
        ("exif", 0x9286) => (
            "UserComment",
            "用户注释",
            "User Comment",
            MetadataCategory::Author,
            PrivacyRisk::Low,
        ),
        ("exif", 0xA430) => (
            "CameraOwnerName",
            "相机所有者姓名",
            "Camera Owner",
            MetadataCategory::Author,
            PrivacyRisk::High,
        ),
        ("exif", 0xA431) => (
            "BodySerialNumber",
            "机身序列号",
            "Body Serial Number",
            MetadataCategory::Device,
            PrivacyRisk::High,
        ),
        ("exif", 0xA433) => (
            "LensMake",
            "镜头厂商",
            "Lens Make",
            MetadataCategory::Device,
            PrivacyRisk::Medium,
        ),
        ("exif", 0xA434) => (
            "LensModel",
            "镜头型号",
            "Lens Model",
            MetadataCategory::Device,
            PrivacyRisk::Medium,
        ),
        ("exif", 0xA435) => (
            "LensSerialNumber",
            "镜头序列号",
            "Lens Serial Number",
            MetadataCategory::Device,
            PrivacyRisk::High,
        ),
        ("exif", 0xA001) => (
            "ColorSpace",
            "色彩空间",
            "Color Space",
            MetadataCategory::Technical,
            PrivacyRisk::Safe,
        ),
        _ => return None,
    };

    let value = match e.tag {
        0x927C => format!("{} bytes (厂商私有二进制块)", e.raw_bytes.len()),
        0x0112 if e.raw_bytes.len() >= 2 => {
            let v = endian.u16(&e.raw_bytes[0..2]);
            match v {
                1 => "1 (正常 / Normal)".into(),
                3 => "3 (旋转 180°)".into(),
                6 => "6 (顺时针 90°)".into(),
                8 => "8 (逆时针 90°)".into(),
                _ => v.to_string(),
            }
        }
        0x829A => {
            let (n, d) = decode_rational(endian, &e.raw_bytes)?;
            if n == 0 {
                return None;
            }
            if n < d && d % n == 0 {
                format!("1/{} s", d / n)
            } else if n < d {
                format!("1/{:.0} s", f64::from(d) / f64::from(n))
            } else {
                format!("{:.2} s", f64::from(n) / f64::from(d))
            }
        }
        0x829D => {
            let (n, d) = decode_rational(endian, &e.raw_bytes)?;
            format!("f/{:.1}", f64::from(n) / f64::from(d))
        }
        0x920A => {
            let (n, d) = decode_rational(endian, &e.raw_bytes)?;
            let mm = f64::from(n) / f64::from(d);
            if (mm - mm.round()).abs() < 0.05 {
                format!("{:.0} mm", mm)
            } else {
                format!("{mm:.1} mm")
            }
        }
        0xA405 if e.raw_bytes.len() >= 2 => format!("{} mm", endian.u16(&e.raw_bytes[0..2])),
        0xA001 if e.raw_bytes.len() >= 2 => match endian.u16(&e.raw_bytes[0..2]) {
            1 => "sRGB".into(),
            0xFFFF => "Uncalibrated / Display P3".into(),
            v => v.to_string(),
        },
        0x9286 => {
            let stripped = e
                .raw_bytes
                .strip_prefix(b"ASCII\0\0\0")
                .unwrap_or(&e.raw_bytes);
            decode_ascii(stripped)
        }
        _ => match e.typ {
            2 => decode_ascii(&e.raw_bytes),
            3 if e.raw_bytes.len() >= 2 => endian.u16(&e.raw_bytes[0..2]).to_string(),
            4 if e.raw_bytes.len() >= 4 => endian.u32(&e.raw_bytes[0..4]).to_string(),
            5 => {
                let (n, d) = decode_rational(endian, &e.raw_bytes)?;
                format!("{:.3}", f64::from(n) / f64::from(d))
            }
            10 => {
                let (n, d) = decode_srational(endian, &e.raw_bytes)?;
                format!("{:.3}", f64::from(n) / f64::from(d))
            }
            _ => decode_ascii(&e.raw_bytes),
        },
    };
    if value.trim().is_empty() {
        return None;
    }

    Some(MetadataEntry {
        id: format!("{id_prefix}:{ifd_name}:0x{:04x}", e.tag),
        source: "EXIF".into(),
        key: key.into(),
        label_zh: zh.into(),
        label_en: en.into(),
        value: truncate_val(&value, 240),
        category: cat,
        risk,
        removable: true,
    })
}

/// Rebuild a compact Little-Endian TIFF block keeping only non-dropped entries across IFD0, ExifIFD, and GPSIFD.
/// Returns `None` if all entries were removed (allowing caller to drop the entire EXIF segment/chunk cleanly).
fn rebuild_filtered_tiff(
    tiff: &[u8],
    id_prefix: &str,
    drop_ids: &BTreeSet<&str>,
    options: &MetadataStripOptions,
) -> Option<Vec<u8>> {
    let (endian, ifd0_off) = parse_tiff_header(tiff)?;
    let raw_ifd0 = read_ifd_entries(tiff, endian, ifd0_off);
    let mut exif_off = None;
    let mut gps_off = None;

    let mut keep_ifd0 = Vec::new();
    for e in raw_ifd0 {
        if e.tag == 0x8769 && e.raw_bytes.len() >= 4 {
            exif_off = Some(endian.u32(&e.raw_bytes[0..4]) as usize);
            continue;
        }
        if e.tag == 0x8825 && e.raw_bytes.len() >= 4 {
            gps_off = Some(endian.u32(&e.raw_bytes[0..4]) as usize);
            continue;
        }
        // Drop raw TIFF internal file-offset pointer tags (thumbnail/strip/sub-IFD pointers)
        // that would dangle after compact IFD repacking.
        if matches!(e.tag, 0x0111 | 0x0144 | 0x014A | 0x0201 | 0x0202 | 0xA005) {
            continue;
        }
        let id = format!("{id_prefix}:ifd0:0x{:04x}", e.tag);
        let is_orient = e.tag == 0x0112;
        if (options.preserve_orientation && is_orient)
            || (!options.remove_all && !drop_ids.contains(id.as_str()))
        {
            keep_ifd0.push(normalize_entry_le(&e, endian));
        }
    }

    let mut keep_exif = Vec::new();
    if let Some(off) = exif_off {
        for e in read_ifd_entries(tiff, endian, off) {
            if matches!(e.tag, 0xA005 | 0x0201 | 0x0202) {
                continue;
            }
            let id = format!("{id_prefix}:exif:0x{:04x}", e.tag);
            if !options.remove_all && !drop_ids.contains(id.as_str()) {
                keep_exif.push(normalize_entry_le(&e, endian));
            }
        }
    }

    // If the entire Location category (or remove_all) is requested, drop EVERY GPSIFD tag
    // including unknown/proprietary GPS tags so zero GPS data can leak.
    // Otherwise drop only the exact selected GPS tags and their paired Ref tag (never flipping
    // S/W hemispheres when only altitude/timestamp is removed).
    let drop_all_gps =
        options.remove_all || options.categories.contains(&MetadataCategory::Location);
    let mut keep_gps = Vec::new();
    if let Some(off) = gps_off
        && !drop_all_gps
    {
        for e in read_ifd_entries(tiff, endian, off) {
            let linked_drop = match e.tag {
                0x0001 => drop_ids.contains(format!("{id_prefix}:gps:0x0002").as_str()),
                0x0003 => drop_ids.contains(format!("{id_prefix}:gps:0x0004").as_str()),
                0x0005 => drop_ids.contains(format!("{id_prefix}:gps:0x0006").as_str()),
                _ => drop_ids.contains(format!("{id_prefix}:gps:0x{:04x}", e.tag).as_str()),
            };
            if !linked_drop {
                keep_gps.push(normalize_entry_le(&e, endian));
            }
        }
    }

    if keep_ifd0.is_empty() && keep_exif.is_empty() && keep_gps.is_empty() {
        return None;
    }

    // Reserve pointer entries in IFD0 for ExifIFD and GPSIFD if non-empty
    let has_exif = !keep_exif.is_empty();
    let has_gps = !keep_gps.is_empty();
    if has_exif {
        keep_ifd0.push(RawIfdEntry {
            tag: 0x8769,
            typ: 4,
            count: 1,
            raw_bytes: vec![0, 0, 0, 0],
        });
    }
    if has_gps {
        keep_ifd0.push(RawIfdEntry {
            tag: 0x8825,
            typ: 4,
            count: 1,
            raw_bytes: vec![0, 0, 0, 0],
        });
    }
    keep_ifd0.sort_by_key(|e| e.tag);
    keep_exif.sort_by_key(|e| e.tag);
    keep_gps.sort_by_key(|e| e.tag);

    let mut out = Vec::new();
    // Little-Endian TIFF header: "II", 42, IFD0 offset = 8
    out.extend_from_slice(b"II");
    out.extend_from_slice(&42u16.to_le_bytes());
    out.extend_from_slice(&8u32.to_le_bytes());

    let ifd0_start = out.len();
    let ifd0_val_positions = write_ifd_le(&mut out, &keep_ifd0);

    if has_exif {
        let exif_pos = out.len() as u32;
        if let Some(&ptr_pos) = ifd0_val_positions.get(&0x8769) {
            out[ptr_pos..ptr_pos + 4].copy_from_slice(&exif_pos.to_le_bytes());
        }
        write_ifd_le(&mut out, &keep_exif);
    }
    if has_gps {
        let gps_pos = out.len() as u32;
        if let Some(&ptr_pos) = ifd0_val_positions.get(&0x8825) {
            out[ptr_pos..ptr_pos + 4].copy_from_slice(&gps_pos.to_le_bytes());
        }
        write_ifd_le(&mut out, &keep_gps);
    }
    let _ = ifd0_start;
    Some(out)
}

fn normalize_entry_le(e: &RawIfdEntry, endian: Endian) -> RawIfdEntry {
    if endian == Endian::Little {
        return e.clone();
    }
    let mut converted = e.raw_bytes.clone();
    match e.typ {
        3 | 8 => {
            for chunk in converted.as_chunks_mut::<2>().0 {
                chunk.reverse();
            }
        }
        4 | 9 | 11 | 5 | 10 => {
            for chunk in converted.as_chunks_mut::<4>().0 {
                chunk.reverse();
            }
        }
        12 => {
            for chunk in converted.as_chunks_mut::<8>().0 {
                chunk.reverse();
            }
        }
        _ => {}
    }
    RawIfdEntry {
        tag: e.tag,
        typ: e.typ,
        count: e.count,
        raw_bytes: converted,
    }
}

fn write_ifd_le(out: &mut Vec<u8>, entries: &[RawIfdEntry]) -> BTreeMap<u16, usize> {
    let mut val_offsets = BTreeMap::new();
    let count = entries.len() as u16;
    out.extend_from_slice(&count.to_le_bytes());

    let table_start = out.len();
    // Reserve 12 bytes per entry + 4 bytes next_ifd = 0
    out.resize(table_start + entries.len() * 12 + 4, 0);

    for (i, e) in entries.iter().enumerate() {
        let pos = table_start + i * 12;
        out[pos..pos + 2].copy_from_slice(&e.tag.to_le_bytes());
        out[pos + 2..pos + 4].copy_from_slice(&e.typ.to_le_bytes());
        out[pos + 4..pos + 8].copy_from_slice(&e.count.to_le_bytes());
        val_offsets.insert(e.tag, pos + 8);
        if e.raw_bytes.len() <= 4 {
            out[pos + 8..pos + 8 + e.raw_bytes.len()].copy_from_slice(&e.raw_bytes);
        } else {
            let data_off = out.len() as u32;
            out[pos + 8..pos + 12].copy_from_slice(&data_off.to_le_bytes());
            out.extend_from_slice(&e.raw_bytes);
            if e.raw_bytes.len() % 2 == 1 {
                out.push(0);
            }
        }
    }
    val_offsets
}

fn truncate_val(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageEncoder;

    /// Build a valid synthetic JPEG containing EXIF (Make, Model, Orientation=6, LensModel, GPS Lat/Lon)
    /// + XMP + ICC_PROFILE + JPEG Comment for exact ExifTool-grade round-trip testing.
    fn synthetic_camera_jpeg() -> Vec<u8> {
        let img = image::RgbImage::from_pixel(32, 24, image::Rgb([60, 120, 210]));
        let mut base_jpg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut base_jpg, 90)
            .write_image(img.as_raw(), 32, 24, image::ExtendedColorType::Rgb8)
            .unwrap();

        // Build TIFF block with IFD0 (Make, Model, Orientation=6) + ExifIFD (LensModel, FNumber) + GPSIFD (Beijing 39.9042N, 116.4074E)
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II");
        tiff.extend_from_slice(&42u16.to_le_bytes());
        tiff.extend_from_slice(&8u32.to_le_bytes());

        let ifd0 = vec![
            RawIfdEntry {
                tag: 0x010F,
                typ: 2,
                count: 6,
                raw_bytes: b"Apple\0".to_vec(),
            },
            RawIfdEntry {
                tag: 0x0110,
                typ: 2,
                count: 14,
                raw_bytes: b"iPhone 16 Pro\0".to_vec(),
            },
            RawIfdEntry {
                tag: 0x0112,
                typ: 3,
                count: 1,
                raw_bytes: 6u16.to_le_bytes().to_vec(),
            },
            RawIfdEntry {
                tag: 0x8769,
                typ: 4,
                count: 1,
                raw_bytes: vec![0; 4],
            },
            RawIfdEntry {
                tag: 0x8825,
                typ: 4,
                count: 1,
                raw_bytes: vec![0; 4],
            },
        ];
        let pos0 = write_ifd_le(&mut tiff, &ifd0);

        let exif_off = tiff.len() as u32;
        tiff[pos0[&0x8769]..pos0[&0x8769] + 4].copy_from_slice(&exif_off.to_le_bytes());
        let exif_ifd = vec![
            RawIfdEntry {
                tag: 0x829D,
                typ: 5,
                count: 1,
                raw_bytes: [18u32.to_le_bytes(), 10u32.to_le_bytes()].concat(),
            },
            RawIfdEntry {
                tag: 0xA434,
                typ: 2,
                count: 24,
                raw_bytes: b"iPhone 16 Pro back 24mm\0".to_vec(),
            },
        ];
        write_ifd_le(&mut tiff, &exif_ifd);

        let gps_off = tiff.len() as u32;
        tiff[pos0[&0x8825]..pos0[&0x8825] + 4].copy_from_slice(&gps_off.to_le_bytes());
        let lat_bytes = [
            39u32.to_le_bytes(),
            1u32.to_le_bytes(),
            54u32.to_le_bytes(),
            1u32.to_le_bytes(),
            1512u32.to_le_bytes(),
            100u32.to_le_bytes(),
        ]
        .concat();
        let lon_bytes = [
            116u32.to_le_bytes(),
            1u32.to_le_bytes(),
            24u32.to_le_bytes(),
            1u32.to_le_bytes(),
            2664u32.to_le_bytes(),
            100u32.to_le_bytes(),
        ]
        .concat();
        let gps_ifd = vec![
            RawIfdEntry {
                tag: 0x0001,
                typ: 2,
                count: 2,
                raw_bytes: b"N\0".to_vec(),
            },
            RawIfdEntry {
                tag: 0x0002,
                typ: 5,
                count: 3,
                raw_bytes: lat_bytes,
            },
            RawIfdEntry {
                tag: 0x0003,
                typ: 2,
                count: 2,
                raw_bytes: b"E\0".to_vec(),
            },
            RawIfdEntry {
                tag: 0x0004,
                typ: 5,
                count: 3,
                raw_bytes: lon_bytes,
            },
        ];
        write_ifd_le(&mut tiff, &gps_ifd);

        let mut out = Vec::new();
        out.extend_from_slice(&[0xFF, 0xD8]);
        // APP1 Exif
        let exif_payload = [b"Exif\0\0".as_slice(), &tiff].concat();
        out.extend_from_slice(&[0xFF, 0xE1]);
        out.extend_from_slice(&((exif_payload.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(&exif_payload);
        // APP2 ICC
        let icc_payload = b"ICC_PROFILE\0\x01\x01FAKEICC";
        out.extend_from_slice(&[0xFF, 0xE2]);
        out.extend_from_slice(&((icc_payload.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(icc_payload);
        // COM
        let com = b"Shot on private phone";
        out.extend_from_slice(&[0xFF, 0xFE]);
        out.extend_from_slice(&((com.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(com);
        // Rest of JPEG after SOI
        out.extend_from_slice(&base_jpg[2..]);
        out
    }

    #[test]
    fn jpeg_exif_gps_inspect_and_selective_lossless_scrub() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("iphone_photo.jpg");
        fs::write(&src, synthetic_camera_jpeg()).unwrap();

        let report = inspect_metadata(&src, None).unwrap();
        assert!(report.has_gps);
        assert!(report.high_risk_count >= 2);
        assert!(report.has_icc_profile);
        assert_eq!(report.orientation, Some(6));
        assert!(
            report
                .gps_summary
                .as_deref()
                .unwrap_or("")
                .contains("39.904200")
        );
        assert!(
            report
                .camera_summary
                .as_deref()
                .unwrap_or("")
                .contains("iPhone 16 Pro")
        );

        // 1. Strip ONLY GPS Location while preserving Camera Model, Lens, Orientation, and ICC!
        let gps_only_out = dir.path().join("no_gps.jpg");
        let res = strip_metadata_pure_rust(
            &src,
            &gps_only_out,
            &MetadataStripOptions {
                remove_all: false,
                categories: vec![MetadataCategory::Location],
                entry_ids: Vec::new(),
                preserve_orientation: true,
                preserve_icc_profile: true,
                overwrite: false,
            },
        )
        .unwrap()
        .unwrap();
        assert!(res.lossless);
        assert_eq!(res.removed_count, 2);

        let after_gps = inspect_metadata(&gps_only_out, None).unwrap();
        assert!(!after_gps.has_gps);
        assert_eq!(after_gps.orientation, Some(6));
        assert!(after_gps.has_icc_profile);
        assert!(after_gps.entries.iter().any(|e| e.key == "Model"));
        assert!(after_gps.entries.iter().any(|e| e.key == "LensModel"));
        // Verify JPEG still decodes cleanly!
        let decoded = image::open(&gps_only_out).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (32, 24));

        // 2. Strip ALL privacy categories while preserving Orientation & ICC!
        let full_priv_out = dir.path().join("clean_privacy.jpg");
        strip_metadata_pure_rust(&src, &full_priv_out, &MetadataStripOptions::default())
            .unwrap()
            .unwrap();
        let after_priv = inspect_metadata(&full_priv_out, None).unwrap();
        assert!(!after_priv.has_gps);
        assert_eq!(after_priv.sensitive_count, 0);
        assert_eq!(after_priv.orientation, Some(6));
        assert!(after_priv.has_icc_profile);
    }

    #[test]
    fn png_text_and_time_selective_lossless_scrub() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("shot.png");
        let img = image::RgbaImage::from_pixel(16, 16, image::Rgba([20, 80, 160, 255]));
        let mut base = Vec::new();
        image::codecs::png::PngEncoder::new(&mut base)
            .write_image(img.as_raw(), 16, 16, image::ExtendedColorType::Rgba8)
            .unwrap();
        // Inject tEXt Author + tEXt Software right before IEND (last 12 bytes)
        let mut with_meta = base[..base.len() - 12].to_vec();
        write_png_chunk(&mut with_meta, *b"tEXt", b"Author\0Alice Secret");
        write_png_chunk(&mut with_meta, *b"tEXt", b"Software\0PrivateCam 2.0");
        write_png_chunk(&mut with_meta, *b"tIME", &[0x07, 0xEA, 12, 19, 10, 30, 0]);
        with_meta.extend_from_slice(&base[base.len() - 12..]);
        fs::write(&src, with_meta).unwrap();

        let before = inspect_metadata(&src, None).unwrap();
        assert_eq!(before.entries.len(), 3);

        // Strip ONLY Timestamp (`tIME`) + Author, keeping Software!
        let out = dir.path().join("cleaned.png");
        strip_metadata_pure_rust(
            &src,
            &out,
            &MetadataStripOptions {
                remove_all: false,
                categories: vec![MetadataCategory::Timestamp],
                entry_ids: vec!["png:tEXt:Author".into()],
                preserve_orientation: true,
                preserve_icc_profile: true,
                overwrite: false,
            },
        )
        .unwrap()
        .unwrap();
        let after = inspect_metadata(&out, None).unwrap();
        assert_eq!(after.entries.len(), 1);
        assert_eq!(after.entries[0].key, "Software");
        let decoded = image::open(&out).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (16, 16));
    }

    #[test]
    fn jpeg_gps_hemisphere_preserved_and_unknown_gps_tags_wiped() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("south_west_gps.jpg");

        // Build base JPEG with S/W GPS + GPSAltitude + unmapped GPS tag 0x001F
        let img = image::RgbImage::from_pixel(16, 16, image::Rgb([100, 140, 180]));
        let mut base_jpg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut base_jpg, 85)
            .encode(img.as_raw(), 16, 16, image::ExtendedColorType::Rgb8)
            .unwrap();

        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II");
        tiff.extend_from_slice(&42u16.to_le_bytes());
        tiff.extend_from_slice(&8u32.to_le_bytes());

        let ifd0 = vec![
            RawIfdEntry {
                tag: 0x0110,
                typ: 2,
                count: 10,
                raw_bytes: b"Pixel 9 P\0".to_vec(),
            },
            RawIfdEntry {
                tag: 0x8825,
                typ: 4,
                count: 1,
                raw_bytes: vec![0; 4],
            },
        ];
        let pos0 = write_ifd_le(&mut tiff, &ifd0);
        let gps_off = tiff.len() as u32;
        tiff[pos0[&0x8825]..pos0[&0x8825] + 4].copy_from_slice(&gps_off.to_le_bytes());

        let lat_bytes = [
            33u32.to_le_bytes(),
            1u32.to_le_bytes(),
            52u32.to_le_bytes(),
            1u32.to_le_bytes(),
            768u32.to_le_bytes(),
            100u32.to_le_bytes(),
        ]
        .concat();
        let lon_bytes = [
            70u32.to_le_bytes(),
            1u32.to_le_bytes(),
            39u32.to_le_bytes(),
            1u32.to_le_bytes(),
            3600u32.to_le_bytes(),
            100u32.to_le_bytes(),
        ]
        .concat();
        let alt_bytes = [520u32.to_le_bytes(), 10u32.to_le_bytes()].concat();
        let gps_ifd = vec![
            RawIfdEntry {
                tag: 0x0001,
                typ: 2,
                count: 2,
                raw_bytes: b"S\0".to_vec(),
            },
            RawIfdEntry {
                tag: 0x0002,
                typ: 5,
                count: 3,
                raw_bytes: lat_bytes,
            },
            RawIfdEntry {
                tag: 0x0003,
                typ: 2,
                count: 2,
                raw_bytes: b"W\0".to_vec(),
            },
            RawIfdEntry {
                tag: 0x0004,
                typ: 5,
                count: 3,
                raw_bytes: lon_bytes,
            },
            RawIfdEntry {
                tag: 0x0005,
                typ: 1,
                count: 1,
                raw_bytes: vec![0u8],
            },
            RawIfdEntry {
                tag: 0x0006,
                typ: 5,
                count: 1,
                raw_bytes: alt_bytes,
            },
            RawIfdEntry {
                tag: 0x001F,
                typ: 5,
                count: 1,
                raw_bytes: [5u32.to_le_bytes(), 1u32.to_le_bytes()].concat(),
            },
        ];
        write_ifd_le(&mut tiff, &gps_ifd);

        let mut jpg = Vec::new();
        jpg.extend_from_slice(&[0xFF, 0xD8]);
        let exif_payload = [b"Exif\0\0".as_slice(), &tiff].concat();
        jpg.extend_from_slice(&[0xFF, 0xE1]);
        jpg.extend_from_slice(&((exif_payload.len() + 2) as u16).to_be_bytes());
        jpg.extend_from_slice(&exif_payload);
        jpg.extend_from_slice(&base_jpg[2..]);
        fs::write(&src, jpg).unwrap();

        let before = inspect_metadata(&src, None).unwrap();
        let before_gps = before.gps_summary.as_deref().unwrap_or("");
        assert!(
            before_gps.contains("-33.") && before_gps.contains("-70."),
            "expected S/W negative coords, got: {before_gps}"
        );
        assert!(before.entries.iter().any(|e| e.id == "exif:gps:0x0006"));

        // 1. Delete ONLY GPSAltitude: S/W hemisphere sign MUST NOT flip to positive N/E
        let no_alt = dir.path().join("no_alt.jpg");
        strip_metadata_pure_rust(
            &src,
            &no_alt,
            &MetadataStripOptions {
                remove_all: false,
                categories: Vec::new(),
                entry_ids: vec!["exif:gps:0x0006".into()],
                preserve_orientation: true,
                preserve_icc_profile: true,
                overwrite: false,
            },
        )
        .unwrap()
        .unwrap();
        let after_alt = inspect_metadata(&no_alt, None).unwrap();
        assert!(!after_alt.entries.iter().any(|e| e.id == "exif:gps:0x0006"));
        let after_gps = after_alt.gps_summary.as_deref().unwrap_or("");
        assert!(
            after_gps.contains("-33.") && after_gps.contains("-70."),
            "S/W hemisphere sign must be preserved after removing GPSAltitude, got: {after_gps}"
        );

        // 2. Delete Location category: ENTIRE GPS IFD (including unmapped 0x001F) must be gone
        let no_loc = dir.path().join("no_loc.jpg");
        strip_metadata_pure_rust(
            &src,
            &no_loc,
            &MetadataStripOptions {
                remove_all: false,
                categories: vec![MetadataCategory::Location],
                entry_ids: Vec::new(),
                preserve_orientation: true,
                preserve_icc_profile: true,
                overwrite: false,
            },
        )
        .unwrap()
        .unwrap();
        let after_loc = inspect_metadata(&no_loc, None).unwrap();
        assert!(!after_loc.has_gps);
        assert!(after_loc.entries.iter().any(|e| e.key == "Model"));
        // Verify raw APP1 TIFF no longer has 0x8825 GPS pointer tag
        let bytes = fs::read(&no_loc).unwrap();
        let app1_pos = bytes
            .windows(6)
            .position(|w| w == b"Exif\0\0")
            .expect("Exif APP1 should still hold Model");
        let (endian, ifd0_off) = parse_tiff_header(&bytes[app1_pos + 6..]).unwrap();
        let entries = read_ifd_entries(&bytes[app1_pos + 6..], endian, ifd0_off);
        assert!(
            !entries.iter().any(|e| e.tag == 0x8825),
            "GPS IFD pointer 0x8825 must be completely stripped"
        );
    }
}
