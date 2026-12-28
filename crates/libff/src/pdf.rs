//! Pure-Rust PDF processing and rasterization built into `libff`.
//!
//! Provides probe, preview rasterization, merge, split/extract pages, PDF-to-images,
//! images-to-PDF, compression, page rotation, page deletion, embedded image extraction,
//! and watermark/page-number stamping with zero external native DLL dependencies.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::Arc,
};

use flate2::read::ZlibDecoder;
use hayro::{
    PixmapSettings, RenderCache, RenderSettings, hayro_interpret::InterpreterSettings,
    hayro_syntax::Pdf as HayroPdf, vello_cpu::color::palette::css::WHITE,
};
use image::{
    ColorType, DynamicImage, GenericImageView, ImageFormat, RgbImage, codecs::jpeg::JpegEncoder,
    imageops::FilterType,
};
use lopdf::{
    Dictionary, Document, Object, ObjectId, Stream,
    content::{Content, Operation},
    dictionary,
};

use crate::{CancellationToken, Error, PreviewFrame, Progress, ProgressPhase, Result};

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PdfInfo {
    pub page_count: usize,
    pub version: String,
    pub bytes: u64,
    pub encrypted: bool,
    pub page_width_pt: f32,
    pub page_height_pt: f32,
    pub title: Option<String>,
    pub author: Option<String>,
    pub creator: Option<String>,
    pub embedded_image_count: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PdfCompressionLevel {
    Lossless,
    #[default]
    Balanced,
    Strong,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PdfPageSize {
    #[default]
    FitImage,
    A4,
    Letter,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PdfOrientation {
    #[default]
    Auto,
    Portrait,
    Landscape,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PdfImageFormat {
    #[default]
    Png,
    #[serde(rename = "jpg", alias = "jpeg")]
    Jpeg,
    Webp,
}

impl PdfImageFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PdfRotation {
    #[default]
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

impl PdfRotation {
    pub fn degrees(self) -> i64 {
        match self {
            Self::Deg0 => 0,
            Self::Deg90 => 90,
            Self::Deg180 => 180,
            Self::Deg270 => 270,
        }
    }

    pub fn from_degrees(deg: i32) -> Result<Self> {
        match deg.rem_euclid(360) {
            0 => Ok(Self::Deg0),
            90 => Ok(Self::Deg90),
            180 => Ok(Self::Deg180),
            270 => Ok(Self::Deg270),
            _ => Err(Error::invalid_input(
                "旋转角度仅支持 0/90/180/270 度 / Rotation must be 0, 90, 180, or 270 degrees",
            )),
        }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PdfCompressOptions {
    pub level: PdfCompressionLevel,
    pub jpeg_quality: Option<u8>,
    pub max_image_dim: Option<u32>,
    pub strip_metadata: bool,
}

impl Default for PdfCompressOptions {
    fn default() -> Self {
        Self {
            level: PdfCompressionLevel::Balanced,
            jpeg_quality: None,
            max_image_dim: None,
            strip_metadata: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PdfMergeOptions {
    pub strip_metadata: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PdfSplitOptions {
    /// Optional 1-based range spec (e.g. `"1-3, 5, 8-10"`). When present, extracts those pages into one PDF.
    pub page_range: Option<String>,
    /// When `page_range` is `None`, split into chunks of `pages_per_file` pages (default 1).
    pub pages_per_file: usize,
    pub strip_metadata: bool,
}

impl Default for PdfSplitOptions {
    fn default() -> Self {
        Self {
            page_range: None,
            pages_per_file: 1,
            strip_metadata: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PdfToImagesOptions {
    pub format: PdfImageFormat,
    pub dpi: u32,
    pub quality: u8,
    pub page_range: Option<String>,
    pub prefix: String,
}

impl Default for PdfToImagesOptions {
    fn default() -> Self {
        Self {
            format: PdfImageFormat::Png,
            dpi: 150,
            quality: 85,
            page_range: None,
            prefix: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ImagesToPdfOptions {
    pub page_size: PdfPageSize,
    pub orientation: PdfOrientation,
    pub margin_pt: f32,
    pub jpeg_quality: u8,
}

impl Default for ImagesToPdfOptions {
    fn default() -> Self {
        Self {
            page_size: PdfPageSize::FitImage,
            orientation: PdfOrientation::Auto,
            margin_pt: 0.0,
            jpeg_quality: 88,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PdfRotateOptions {
    pub rotation: PdfRotation,
    pub page_range: Option<String>,
    pub strip_metadata: bool,
}

impl Default for PdfRotateOptions {
    fn default() -> Self {
        Self {
            rotation: PdfRotation::Deg90,
            page_range: None,
            strip_metadata: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PdfDeletePagesOptions {
    pub page_range: String,
    pub strip_metadata: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PdfExtractImagesOptions {
    pub format: PdfImageFormat,
    pub quality: u8,
    pub prefix: String,
}

impl Default for PdfExtractImagesOptions {
    fn default() -> Self {
        Self {
            format: PdfImageFormat::Png,
            quality: 90,
            prefix: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PdfWatermarkOptions {
    pub text: String,
    pub page_numbers: bool,
    pub opacity: f32,
    pub font_size: f32,
    pub angle_deg: f32,
    pub page_range: Option<String>,
    pub strip_metadata: bool,
}

impl Default for PdfWatermarkOptions {
    fn default() -> Self {
        Self {
            text: String::new(),
            page_numbers: false,
            opacity: 0.25,
            font_size: 36.0,
            angle_deg: 35.0,
            page_range: None,
            strip_metadata: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PdfFileResult {
    pub output: PathBuf,
    pub bytes: u64,
    pub page_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PdfBatchResult {
    pub outputs: Vec<PdfFileResult>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PdfExtractedImage {
    pub path: PathBuf,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
    pub page: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PdfRenderResult {
    pub images: Vec<PdfExtractedImage>,
}

/// Parse 1-based page range strings like `"1-3, 5, 8-last"` into sorted unique 1-based page numbers.
pub fn parse_page_range(spec: &str, total_pages: usize) -> Result<Vec<usize>> {
    if total_pages == 0 {
        return Err(Error::invalid_input(
            "PDF 不包含任何页面 / PDF has no pages",
        ));
    }
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Ok((1..=total_pages).collect());
    }
    let mut selected = BTreeSet::new();
    for raw_part in trimmed.split([',', '，', ';', '；']) {
        let part = raw_part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((left, right)) = part.split_once('-').or_else(|| part.split_once('~')) {
            let start = parse_page_token(left, total_pages)?;
            let end = parse_page_token(right, total_pages)?;
            let (lo, hi) = if start <= end {
                (start, end)
            } else {
                (end, start)
            };
            for page in lo..=hi {
                selected.insert(page);
            }
        } else {
            let page = parse_page_token(part, total_pages)?;
            selected.insert(page);
        }
    }
    if selected.is_empty() {
        return Err(Error::invalid_input(
            "页码范围不能为空 / Page range cannot be empty",
        ));
    }
    Ok(selected.into_iter().collect())
}

fn parse_page_token(token: &str, total_pages: usize) -> Result<usize> {
    let t = token.trim().to_ascii_lowercase();
    if matches!(t.as_str(), "last" | "end" | "末尾") {
        return Ok(total_pages);
    }
    let num = t.parse::<usize>().map_err(|_| {
        Error::invalid_input(format!(
            "无效页码 \"{token}\"，请使用如 1-3, 5 格式 / Invalid page token \"{token}\""
        ))
    })?;
    if num == 0 || num > total_pages {
        return Err(Error::invalid_input(format!(
            "页码 {num} 超出范围（共 {total_pages} 页） / Page {num} out of range (1..={total_pages})"
        )));
    }
    Ok(num)
}

fn progress_msg(phase: ProgressPhase, fraction: Option<f64>, msg: impl Into<String>) -> Progress {
    Progress {
        phase,
        fraction,
        processed_seconds: None,
        total_seconds: None,
        speed: None,
        message: Some(msg.into()),
    }
}

fn check_cancelled(cancel: &CancellationToken) -> Result<()> {
    if cancel.is_cancelled() {
        Err(Error::cancelled())
    } else {
        Ok(())
    }
}

fn load_pdf(path: &Path) -> Result<Document> {
    Document::load(path)
        .map_err(|err| Error::invalid_input(format!("无法读取 PDF 文件: {err}")).with_path(path))
}

fn pdf_string_value(obj: &Object) -> Option<String> {
    match obj {
        Object::String(bytes, _) => {
            if bytes.starts_with(&[0xFE, 0xFF]) && bytes.len() >= 2 {
                let utf16: Vec<u16> = bytes[2..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16(&utf16).ok()
            } else {
                Some(String::from_utf8_lossy(bytes).into_owned())
            }
        }
        _ => None,
    }
    .map(|s| s.trim().to_owned())
    .filter(|s| !s.is_empty())
}

fn read_info_string(doc: &Document, key: &[u8]) -> Option<String> {
    let info_ref = doc.trailer.get(b"Info").ok()?;
    let info_dict = match info_ref {
        Object::Reference(id) => doc.get_dictionary(*id).ok()?,
        Object::Dictionary(dict) => dict,
        _ => return None,
    };
    let val = info_dict.get(key).ok()?;
    pdf_string_value(val)
}

fn page_box_size(doc: &Document, page_id: ObjectId) -> (f32, f32) {
    let mut cur = Some(page_id);
    let mut depth = 0usize;
    while let Some(id) = cur {
        if depth > 32 {
            break;
        }
        depth += 1;
        let Ok(dict) = doc.get_dictionary(id) else {
            break;
        };
        for key in [b"CropBox".as_slice(), b"MediaBox".as_slice()] {
            if let Ok(obj) = dict.get(key) {
                let resolved = match obj {
                    Object::Reference(r) => doc.get_object(*r).ok(),
                    other => Some(other),
                };
                if let Some(Object::Array(arr)) = resolved
                    && arr.len() >= 4
                    && let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                        obj_to_f32(&arr[0]),
                        obj_to_f32(&arr[1]),
                        obj_to_f32(&arr[2]),
                        obj_to_f32(&arr[3]),
                    )
                {
                    let mut w = (x1 - x0).abs();
                    let mut h = (y1 - y0).abs();
                    let rot = dict
                        .get(b"Rotate")
                        .ok()
                        .and_then(|o| o.as_i64().ok())
                        .unwrap_or(0)
                        .rem_euclid(360);
                    if rot == 90 || rot == 270 {
                        std::mem::swap(&mut w, &mut h);
                    }
                    if w > 0.0 && h > 0.0 {
                        return (w, h);
                    }
                }
            }
        }
        cur = dict.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
    }
    (595.28, 841.89)
}

fn obj_to_f32(obj: &Object) -> Option<f32> {
    match obj {
        Object::Integer(i) => Some(*i as f32),
        Object::Real(r) => Some(*r as f32),
        _ => None,
    }
}

fn count_embedded_images(doc: &Document) -> usize {
    doc.objects
        .values()
        .filter(|obj| {
            let Object::Stream(stream) = obj else {
                return false;
            };
            stream
                .dict
                .get(b"Subtype")
                .ok()
                .and_then(|o| o.as_name().ok())
                == Some(b"Image".as_slice())
        })
        .count()
}

/// Probe a PDF document for metadata, page count, dimensions, and embedded image count.
pub fn probe_pdf(path: &Path) -> Result<PdfInfo> {
    let bytes = fs::metadata(path)
        .map_err(|err| Error::io(format!("读取 PDF 元数据失败: {err}")).with_path(path))?
        .len();
    let doc = load_pdf(path)?;
    let pages = doc.get_pages();
    let page_count = pages.len();
    let (page_width_pt, page_height_pt) = pages
        .values()
        .next()
        .map(|&id| page_box_size(&doc, id))
        .unwrap_or((0.0, 0.0));
    Ok(PdfInfo {
        page_count,
        version: doc.version.clone(),
        bytes,
        encrypted: doc.is_encrypted(),
        page_width_pt,
        page_height_pt,
        title: read_info_string(&doc, b"Title"),
        author: read_info_string(&doc, b"Author"),
        creator: read_info_string(&doc, b"Creator"),
        embedded_image_count: count_embedded_images(&doc),
    })
}

/// Render a single 1-based page of a PDF document into a BGRA `PreviewFrame` for UI thumbnails/preview.
pub fn render_pdf_preview(
    path: &Path,
    page_1based: usize,
    max_dimension: u32,
) -> Result<PreviewFrame> {
    let bytes =
        fs::read(path).map_err(|err| Error::io(format!("读取 PDF 失败: {err}")).with_path(path))?;
    let pdf = HayroPdf::new(Arc::new(bytes)).map_err(|err| {
        Error::invalid_input(format!("无法解析 PDF 预览: {err:?}")).with_path(path)
    })?;
    let pages = pdf.pages();
    if pages.is_empty() {
        return Err(Error::invalid_input("PDF 不包含页面 / PDF has no pages").with_path(path));
    }
    let idx = page_1based.saturating_sub(1).min(pages.len() - 1);
    let page = &pages[idx];
    let (pw, ph) = page.render_dimensions();
    let max_side = pw.max(ph).max(1.0);
    let target = max_dimension.clamp(64, 2400) as f32;
    let scale = (target / max_side).clamp(0.15, 4.0);
    let cache = RenderCache::new();
    let pixmap = hayro::render(
        page,
        &cache,
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        },
    );
    let width = u32::from(pixmap.width());
    let height = u32::from(pixmap.height());
    let raw = pixmap.data_as_u8_slice();
    // Convert RGBA (opaque on white bg) to BGRA for GPUI RenderImage.
    let mut bgra = Vec::with_capacity(raw.len());
    for px in raw.as_chunks::<4>().0 {
        bgra.push(px[2]);
        bgra.push(px[1]);
        bgra.push(px[0]);
        bgra.push(px[3]);
    }
    Ok(PreviewFrame {
        width,
        height,
        bgra,
        timestamp_seconds: 0.0,
        source_width: pw.round().max(1.0) as u32,
        source_height: ph.round().max(1.0) as u32,
    })
}

/// Render a 1-based PDF page directly into encoded PNG bytes for fast UI thumbnails.
pub fn render_pdf_thumbnail_png(
    path: &Path,
    page_1based: usize,
    max_dimension: u32,
) -> Result<Vec<u8>> {
    let bytes =
        fs::read(path).map_err(|err| Error::io(format!("读取 PDF 失败: {err}")).with_path(path))?;
    let pdf = HayroPdf::new(Arc::new(bytes)).map_err(|err| {
        Error::invalid_input(format!("无法解析 PDF 缩略图: {err:?}")).with_path(path)
    })?;
    let pages = pdf.pages();
    if pages.is_empty() {
        return Err(Error::invalid_input("PDF 不包含页面 / PDF has no pages").with_path(path));
    }
    let idx = page_1based.saturating_sub(1).min(pages.len() - 1);
    let page = &pages[idx];
    let (pw, ph) = page.render_dimensions();
    let max_side = pw.max(ph).max(1.0);
    let target = max_dimension.clamp(64, 1024) as f32;
    let scale = (target / max_side).clamp(0.15, 3.0);
    let cache = RenderCache::new();
    let pixmap = hayro::render(
        page,
        &cache,
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        },
    );
    pixmap
        .into_png()
        .map_err(|err| Error::internal(format!("编码 PDF 缩略图失败: {err}")))
}

fn strip_doc_metadata(doc: &mut Document) {
    doc.trailer.remove(b"Info");
    if let Ok(root_ref) = doc.trailer.get(b"Root").and_then(|o| o.as_reference())
        && let Ok(root) = doc.get_dictionary_mut(root_ref)
    {
        root.remove(b"Metadata");
    }
}

fn save_pdf_atomic_noclobber(
    doc: &mut Document,
    output_dir: &Path,
    stem_base: &str,
) -> Result<PdfFileResult> {
    fs::create_dir_all(output_dir)
        .map_err(|err| Error::io(format!("创建输出目录失败: {err}")).with_path(output_dir))?;
    doc.prune_objects();
    doc.delete_zero_length_streams();
    doc.renumber_objects();
    doc.compress();
    let temporary = tempfile::Builder::new()
        .prefix(".ffcraft-pdf-part-")
        .suffix(".pdf")
        .tempfile_in(output_dir)
        .map_err(|err| Error::io(format!("创建临时文件失败: {err}")).with_path(output_dir))?
        .into_temp_path();
    doc.save(&temporary)
        .map_err(|err| Error::io(format!("写入临时 PDF 失败: {err}")).with_path(&temporary))?;
    let verified = probe_pdf(&temporary)?;
    if verified.bytes == 0 || verified.page_count == 0 {
        return Err(Error::internal(
            "PDF 分片校验失败 / PDF split output validation failed",
        ));
    }
    fs::File::options()
        .write(true)
        .open(&temporary)
        .and_then(|f| f.sync_all())
        .map_err(|err| Error::io(format!("同步落盘失败: {err}")).with_path(&temporary))?;

    let mut pending = temporary;
    for attempt in 0u32..10_000 {
        let candidate = if attempt == 0 {
            output_dir.join(format!("{stem_base}.pdf"))
        } else {
            output_dir.join(format!("{stem_base}_{attempt}.pdf"))
        };
        match pending.persist_noclobber(&candidate) {
            Ok(()) => {
                return Ok(PdfFileResult {
                    output: candidate,
                    bytes: verified.bytes,
                    page_count: verified.page_count,
                });
            }
            Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => {
                pending = err.path;
            }
            Err(err) => {
                return Err(Error::io(format!("无法原子提交 PDF 输出: {}", err.error))
                    .with_path(&candidate));
            }
        }
    }
    Err(
        Error::io("输出目录存在过多同名 PDF 文件，已拒绝覆写 / Too many conflicting output PDFs")
            .with_path(output_dir),
    )
}

fn materialize_inherited_page_attrs(doc: &Document, page_dict: &mut Dictionary) {
    const INHERITABLE: [&[u8]; 4] = [b"MediaBox", b"CropBox", b"Rotate", b"Resources"];
    for key in INHERITABLE {
        if page_dict.has(key) {
            continue;
        }
        let mut parent = page_dict
            .get(b"Parent")
            .ok()
            .and_then(|o| o.as_reference().ok());
        let mut depth = 0usize;
        while let Some(pid) = parent {
            if depth > 32 {
                break;
            }
            depth += 1;
            let Ok(pdict) = doc.get_dictionary(pid) else {
                break;
            };
            if let Ok(val) = pdict.get(key) {
                page_dict.set(key.to_vec(), val.clone());
                break;
            }
            parent = pdict
                .get(b"Parent")
                .ok()
                .and_then(|o| o.as_reference().ok());
        }
    }
}

fn save_pdf_to_path(doc: &mut Document, output: &Path) -> Result<PdfFileResult> {
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| Error::io(format!("创建输出目录失败: {err}")).with_path(parent))?;
    }
    doc.prune_objects();
    doc.delete_zero_length_streams();
    doc.renumber_objects();
    doc.compress();
    let page_count = doc.get_pages().len();
    doc.save(output)
        .map_err(|err| Error::io(format!("写入 PDF 失败: {err}")).with_path(output))?;
    let bytes = fs::metadata(output)
        .map_err(|err| Error::io(format!("校验 PDF 输出失败: {err}")).with_path(output))?
        .len();
    Ok(PdfFileResult {
        output: output.to_path_buf(),
        bytes,
        page_count,
    })
}

fn encode_jpeg(img: &DynamicImage, quality: u8) -> Result<Vec<u8>> {
    let rgb = img.to_rgb8();
    let mut buf = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut buf, quality.clamp(10, 100));
    encoder
        .encode(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            ColorType::Rgb8.into(),
        )
        .map_err(|err| Error::internal(format!("JPEG 编码失败: {err}")))?;
    Ok(buf)
}

fn encode_image_bytes(img: &DynamicImage, format: PdfImageFormat, quality: u8) -> Result<Vec<u8>> {
    match format {
        PdfImageFormat::Jpeg => encode_jpeg(img, quality),
        PdfImageFormat::Png => {
            let mut buf = Cursor::new(Vec::new());
            img.write_to(&mut buf, ImageFormat::Png)
                .map_err(|err| Error::internal(format!("PNG 编码失败: {err}")))?;
            Ok(buf.into_inner())
        }
        PdfImageFormat::Webp => {
            let mut buf = Cursor::new(Vec::new());
            img.write_to(&mut buf, ImageFormat::WebP)
                .map_err(|err| Error::internal(format!("WebP 编码失败: {err}")))?;
            Ok(buf.into_inner())
        }
    }
}

fn stream_filter_names(dict: &Dictionary) -> Vec<Vec<u8>> {
    match dict.get(b"Filter") {
        Ok(Object::Name(name)) => vec![name.clone()],
        Ok(Object::Array(arr)) => arr
            .iter()
            .filter_map(|o| o.as_name().ok().map(|n| n.to_vec()))
            .collect(),
        _ => Vec::new(),
    }
}

fn decode_pdf_image_stream(stream: &Stream) -> Option<DynamicImage> {
    let dict = &stream.dict;
    if dict.get(b"Subtype").ok().and_then(|o| o.as_name().ok()) != Some(b"Image".as_slice()) {
        return None;
    }
    if dict
        .get(b"ImageMask")
        .ok()
        .and_then(|o| o.as_bool().ok())
        .unwrap_or(false)
    {
        return None;
    }
    let width = dict.get(b"Width").ok()?.as_i64().ok()? as u32;
    let height = dict.get(b"Height").ok()?.as_i64().ok()? as u32;
    if width == 0 || height == 0 || width > 20_000 || height > 20_000 {
        return None;
    }
    let filters = stream_filter_names(dict);
    if filters.as_slice() == [b"DCTDecode".to_vec()] {
        return image::load_from_memory_with_format(&stream.content, ImageFormat::Jpeg).ok();
    }
    let color_space = dict
        .get(b"ColorSpace")
        .ok()
        .and_then(|o| o.as_name().ok())
        .map(|s| s.to_vec())?;
    let bpc = dict
        .get(b"BitsPerComponent")
        .ok()
        .and_then(|o| o.as_i64().ok())
        .unwrap_or(8);
    if bpc != 8 {
        return None;
    }
    let raw = if filters.is_empty() {
        stream.content.clone()
    } else if filters.as_slice() == [b"FlateDecode".to_vec()] {
        if dict.get(b"DecodeParms").is_ok() {
            return None;
        }
        let mut decoder = ZlibDecoder::new(stream.content.as_slice());
        let mut out = Vec::new();
        decoder.read_to_end(&mut out).ok()?;
        out
    } else {
        return None;
    };
    if color_space == b"DeviceRGB" {
        let expected = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(3)?;
        if raw.len() == expected {
            return RgbImage::from_raw(width, height, raw).map(DynamicImage::ImageRgb8);
        }
    } else if color_space == b"DeviceGray" {
        let expected = (width as usize).checked_mul(height as usize)?;
        if raw.len() == expected {
            return image::GrayImage::from_raw(width, height, raw).map(DynamicImage::ImageLuma8);
        }
    }
    None
}

/// Compress a PDF by pruning unused objects, compressing content streams, and optionally
/// downscaling/recompressing embedded images.
pub fn compress_pdf(
    input: &Path,
    output: &Path,
    options: &PdfCompressOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
) -> Result<PdfFileResult> {
    check_cancelled(cancel)?;
    report(progress_msg(
        ProgressPhase::Initializing,
        None,
        "Loading PDF",
    ));
    let mut doc = load_pdf(input)?;
    if doc.is_encrypted() {
        return Err(
            Error::unsupported("暂不支持处理加密 PDF / Encrypted PDFs are not supported")
                .with_path(input),
        );
    }
    if options.strip_metadata {
        strip_doc_metadata(&mut doc);
    }

    let (default_quality, default_max_dim) = match options.level {
        PdfCompressionLevel::Lossless => (None, None),
        PdfCompressionLevel::Balanced => (Some(78u8), Some(2000u32)),
        PdfCompressionLevel::Strong => (Some(58u8), Some(1400u32)),
    };
    let target_quality = options.jpeg_quality.or(default_quality);
    let target_max_dim = options.max_image_dim.or(default_max_dim);

    if let Some(quality) = target_quality {
        let image_ids: Vec<ObjectId> = doc
            .objects
            .iter()
            .filter_map(|(&id, obj)| {
                let Object::Stream(stream) = obj else {
                    return None;
                };
                if stream
                    .dict
                    .get(b"Subtype")
                    .ok()
                    .and_then(|o| o.as_name().ok())
                    != Some(b"Image".as_slice())
                {
                    return None;
                }
                // Preserve masked/alpha images untouched to avoid artifacts.
                if stream.dict.get(b"SMask").is_ok() || stream.dict.get(b"Mask").is_ok() {
                    return None;
                }
                Some(id)
            })
            .collect();
        let total = image_ids.len().max(1);
        for (idx, id) in image_ids.into_iter().enumerate() {
            check_cancelled(cancel)?;
            report(progress_msg(
                ProgressPhase::Encoding,
                Some((idx as f64) / (total as f64)),
                "Recompressing embedded images",
            ));
            let Some(Object::Stream(stream)) = doc.objects.get(&id) else {
                continue;
            };
            let orig_len = stream.content.len();
            let Some(mut img) = decode_pdf_image_stream(stream) else {
                continue;
            };
            if let Some(max_dim) = target_max_dim {
                let (w, h) = img.dimensions();
                let max_side = w.max(h);
                if max_side > max_dim && max_dim >= 128 {
                    let scale = f64::from(max_dim) / f64::from(max_side);
                    let nw = ((f64::from(w) * scale).round() as u32).max(1);
                    let nh = ((f64::from(h) * scale).round() as u32).max(1);
                    img = img.resize_exact(nw, nh, FilterType::Lanczos3);
                }
            }
            if let Ok(jpeg_bytes) = encode_jpeg(&img, quality)
                && jpeg_bytes.len() + 256 < orig_len
                && let Some(Object::Stream(stream_mut)) = doc.objects.get_mut(&id)
            {
                let (nw, nh) = img.dimensions();
                stream_mut.content = jpeg_bytes;
                stream_mut
                    .dict
                    .set("Filter", Object::Name(b"DCTDecode".to_vec()));
                stream_mut
                    .dict
                    .set("ColorSpace", Object::Name(b"DeviceRGB".to_vec()));
                stream_mut.dict.set("BitsPerComponent", Object::Integer(8));
                stream_mut.dict.set("Width", Object::Integer(i64::from(nw)));
                stream_mut
                    .dict
                    .set("Height", Object::Integer(i64::from(nh)));
                stream_mut.dict.remove(b"DecodeParms");
                stream_mut
                    .dict
                    .set("Length", Object::Integer(stream_mut.content.len() as i64));
            }
        }
    }

    check_cancelled(cancel)?;
    report(progress_msg(
        ProgressPhase::Finalizing,
        Some(0.95),
        "Writing compressed PDF",
    ));
    let result = save_pdf_to_path(&mut doc, output)?;
    report(progress_msg(ProgressPhase::Completed, Some(1.0), "Done"));
    Ok(result)
}

/// Build an in-memory PDF document from one or more image files.
fn build_document_from_images(
    inputs: &[PathBuf],
    options: &ImagesToPdfOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
) -> Result<Document> {
    if inputs.is_empty() {
        return Err(Error::invalid_input(
            "至少需要一张图片才能生成 PDF / At least one image is required",
        ));
    }
    let mut doc = Document::with_version("1.4");
    let pages_id = doc.new_object_id();
    let mut page_ids = Vec::with_capacity(inputs.len());

    let total = inputs.len();
    for (idx, path) in inputs.iter().enumerate() {
        check_cancelled(cancel)?;
        report(progress_msg(
            ProgressPhase::Encoding,
            Some((idx as f64) / (total as f64)),
            format!("Embedding image {}/{total}", idx + 1),
        ));
        let img = crate::icons::load_raster_source(path)
            .map_err(|err| Error::invalid_input(format!("无法解码图片: {err}")).with_path(path))?;
        let (img_w, img_h) = img.dimensions();
        if img_w == 0 || img_h == 0 {
            return Err(
                Error::invalid_input("图片尺寸无效 / Invalid image dimensions").with_path(path),
            );
        }

        // Composite any alpha channel onto white paper before JPEG encoding.
        let flattened = flatten_onto_white(&img);
        let jpeg_bytes = encode_jpeg(&flattened, options.jpeg_quality.clamp(30, 100))?;

        let (page_w, page_h) = resolve_page_dimensions(
            options.page_size,
            options.orientation,
            img_w as f32,
            img_h as f32,
        );
        let margin = options
            .margin_pt
            .clamp(0.0, (page_w.min(page_h) * 0.4).max(0.0));
        let avail_w = (page_w - 2.0 * margin).max(1.0);
        let avail_h = (page_h - 2.0 * margin).max(1.0);
        let scale = (avail_w / img_w as f32).min(avail_h / img_h as f32);
        let draw_w = img_w as f32 * scale;
        let draw_h = img_h as f32 * scale;
        let draw_x = (page_w - draw_w) * 0.5;
        let draw_y = (page_h - draw_h) * 0.5;

        let image_stream = Stream::new(
            dictionary! {
                "Type" => "XObject",
                "Subtype" => "Image",
                "Width" => i64::from(img_w),
                "Height" => i64::from(img_h),
                "ColorSpace" => "DeviceRGB",
                "BitsPerComponent" => 8,
                "Filter" => "DCTDecode",
                "Length" => jpeg_bytes.len() as i64,
            },
            jpeg_bytes,
        );
        let image_id = doc.add_object(Object::Stream(image_stream));

        let content = Content {
            operations: vec![
                Operation::new("q", vec![]),
                Operation::new(
                    "cm",
                    vec![
                        draw_w.into(),
                        0.0f32.into(),
                        0.0f32.into(),
                        draw_h.into(),
                        draw_x.into(),
                        draw_y.into(),
                    ],
                ),
                Operation::new("Do", vec![Object::Name(b"Im0".to_vec())]),
                Operation::new("Q", vec![]),
            ],
        };
        let encoded_content = content
            .encode()
            .map_err(|err| Error::internal(format!("PDF 页面流编码失败: {err}")))?;
        let content_id = doc.add_object(Stream::new(dictionary! {}, encoded_content));

        let resources_dict = dictionary! {
            "XObject" => dictionary! {
                "Im0" => image_id,
            },
        };
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.0f32.into(), 0.0f32.into(), page_w.into(), page_h.into()],
            "Resources" => resources_dict,
            "Contents" => content_id,
        });
        page_ids.push(page_id);
    }

    let kids: Vec<Object> = page_ids.iter().map(|&id| Object::Reference(id)).collect();
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => kids,
            "Count" => page_ids.len() as i64,
        }),
    );
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);
    Ok(doc)
}

fn flatten_onto_white(img: &DynamicImage) -> DynamicImage {
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut rgb = RgbImage::new(w, h);
    for (x, y, px) in rgba.enumerate_pixels() {
        let a = u16::from(px[3]);
        let inv = 255u16 - a;
        let r = ((u16::from(px[0]) * a + 255 * inv) / 255) as u8;
        let g = ((u16::from(px[1]) * a + 255 * inv) / 255) as u8;
        let b = ((u16::from(px[2]) * a + 255 * inv) / 255) as u8;
        rgb.put_pixel(x, y, image::Rgb([r, g, b]));
    }
    DynamicImage::ImageRgb8(rgb)
}

fn resolve_page_dimensions(
    size: PdfPageSize,
    orientation: PdfOrientation,
    img_w: f32,
    img_h: f32,
) -> (f32, f32) {
    match size {
        PdfPageSize::FitImage => {
            // 1 px = 0.75 pt (96 DPI standard) clamped to sensible PDF page dimensions.
            let w = (img_w * 0.75).clamp(72.0, 14400.0);
            let h = (img_h * 0.75).clamp(72.0, 14400.0);
            match orientation {
                PdfOrientation::Portrait if w > h => (h, w),
                PdfOrientation::Landscape if h > w => (h, w),
                _ => (w, h),
            }
        }
        PdfPageSize::A4 | PdfPageSize::Letter => {
            let (base_w, base_h) = match size {
                PdfPageSize::A4 => (595.28f32, 841.89f32),
                PdfPageSize::Letter => (612.0f32, 792.0f32),
                PdfPageSize::FitImage => unreachable!(),
            };
            match orientation {
                PdfOrientation::Portrait => (base_w, base_h),
                PdfOrientation::Landscape => (base_h, base_w),
                PdfOrientation::Auto => {
                    if img_w > img_h {
                        (base_h, base_w)
                    } else {
                        (base_w, base_h)
                    }
                }
            }
        }
    }
}

/// Create a PDF from one or more image files.
pub fn images_to_pdf(
    inputs: &[PathBuf],
    output: &Path,
    options: &ImagesToPdfOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
) -> Result<PdfFileResult> {
    let mut doc = build_document_from_images(inputs, options, cancel, report)?;
    check_cancelled(cancel)?;
    report(progress_msg(
        ProgressPhase::Finalizing,
        Some(0.95),
        "Writing PDF",
    ));
    let result = save_pdf_to_path(&mut doc, output)?;
    report(progress_msg(ProgressPhase::Completed, Some(1.0), "Done"));
    Ok(result)
}

fn is_pdf_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// Merge multiple PDF files (and/or images) into a single PDF document in order.
pub fn merge_pdfs(
    inputs: &[PathBuf],
    output: &Path,
    options: &PdfMergeOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
) -> Result<PdfFileResult> {
    if inputs.len() < 2 {
        return Err(Error::invalid_input(
            "合并 PDF 至少需要 2 个输入文件 / Merging requires at least 2 input files",
        ));
    }
    check_cancelled(cancel)?;
    let mut max_id = 1u32;
    let mut documents_pages: Vec<(ObjectId, Object)> = Vec::new();
    let mut documents_objects: BTreeMap<ObjectId, Object> = BTreeMap::new();
    let mut merged = Document::with_version("1.5");

    let total = inputs.len();
    for (idx, path) in inputs.iter().enumerate() {
        check_cancelled(cancel)?;
        report(progress_msg(
            ProgressPhase::Encoding,
            Some((idx as f64) / (total as f64)),
            format!("Merging {}/{total}", idx + 1),
        ));
        let mut doc = if is_pdf_path(path) {
            let loaded = load_pdf(path)?;
            if loaded.is_encrypted() {
                return Err(Error::unsupported(
                    "暂不支持合并加密 PDF / Encrypted PDFs cannot be merged",
                )
                .with_path(path));
            }
            loaded
        } else {
            build_document_from_images(
                std::slice::from_ref(path),
                &ImagesToPdfOptions::default(),
                cancel,
                &|_| {},
            )?
        };
        doc.renumber_objects_with(max_id);
        max_id = doc.max_id + 1;

        for (_, page_id) in doc.get_pages() {
            if let Ok(mut page_obj) = doc.get_object(page_id).cloned() {
                if let Ok(page_dict) = page_obj.as_dict_mut() {
                    materialize_inherited_page_attrs(&doc, page_dict);
                }
                documents_pages.push((page_id, page_obj));
            }
        }
        documents_objects.extend(doc.objects);
    }

    let mut catalog_object: Option<(ObjectId, Object)> = None;
    let mut pages_id_opt: Option<ObjectId> = None;

    for (object_id, object) in documents_objects {
        match object.type_name().unwrap_or(b"") {
            b"Catalog" => {
                if catalog_object.is_none() {
                    catalog_object = Some((object_id, object));
                }
            }
            b"Pages" => {
                if pages_id_opt.is_none() {
                    pages_id_opt = Some(object_id);
                }
            }
            b"Page" | b"Outlines" | b"Outline" => {}
            _ => {
                merged.objects.insert(object_id, object);
            }
        }
    }

    let pages_id = pages_id_opt.ok_or_else(|| {
        Error::invalid_input("未在输入 PDF 中找到有效页面树 / No valid Pages root found")
    })?;
    let (catalog_id, catalog_obj) = catalog_object.ok_or_else(|| {
        Error::invalid_input("未在输入 PDF 中找到有效文档目录 / No valid Catalog root found")
    })?;

    let mut kids = Vec::with_capacity(documents_pages.len());
    for (page_id, mut page_obj) in documents_pages {
        if let Ok(dict) = page_obj.as_dict_mut() {
            dict.set("Parent", pages_id);
        }
        kids.push(Object::Reference(page_id));
        merged.objects.insert(page_id, page_obj);
    }

    merged.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Count" => kids.len() as i64,
            "Kids" => kids,
        }),
    );

    if let Ok(mut catalog_dict) = catalog_obj.as_dict().cloned() {
        catalog_dict.set("Pages", pages_id);
        catalog_dict.remove(b"Outlines");
        merged
            .objects
            .insert(catalog_id, Object::Dictionary(catalog_dict));
    }

    merged.trailer.set("Root", catalog_id);
    merged.max_id = merged.objects.len() as u32;
    if options.strip_metadata {
        strip_doc_metadata(&mut merged);
    }

    check_cancelled(cancel)?;
    report(progress_msg(
        ProgressPhase::Finalizing,
        Some(0.95),
        "Writing merged PDF",
    ));
    let result = save_pdf_to_path(&mut merged, output)?;
    report(progress_msg(ProgressPhase::Completed, Some(1.0), "Done"));
    Ok(result)
}

/// Extract a subset of pages into a single PDF file.
pub fn extract_pdf_pages(
    input: &Path,
    output: &Path,
    page_range: &str,
    strip_metadata: bool,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
) -> Result<PdfFileResult> {
    check_cancelled(cancel)?;
    let mut doc = load_pdf(input)?;
    if doc.is_encrypted() {
        return Err(
            Error::unsupported("暂不支持拆分加密 PDF / Encrypted PDFs cannot be split")
                .with_path(input),
        );
    }
    let total = doc.get_pages().len();
    let keep: BTreeSet<usize> = parse_page_range(page_range, total)?.into_iter().collect();
    let to_delete: Vec<u32> = (1..=total)
        .filter(|p| !keep.contains(p))
        .map(|p| p as u32)
        .collect();
    if !to_delete.is_empty() {
        doc.delete_pages(&to_delete);
    }
    if strip_metadata {
        strip_doc_metadata(&mut doc);
    }
    report(progress_msg(
        ProgressPhase::Finalizing,
        Some(0.9),
        "Writing extracted PDF",
    ));
    let result = save_pdf_to_path(&mut doc, output)?;
    report(progress_msg(ProgressPhase::Completed, Some(1.0), "Done"));
    Ok(result)
}

/// Split a PDF into multiple PDF files (either by page range or every N pages).
pub fn split_pdf_to_dir(
    input: &Path,
    output_dir: &Path,
    prefix: &str,
    options: &PdfSplitOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
) -> Result<PdfBatchResult> {
    check_cancelled(cancel)?;
    fs::create_dir_all(output_dir)
        .map_err(|err| Error::io(format!("创建输出目录失败: {err}")).with_path(output_dir))?;
    let base_doc = load_pdf(input)?;
    if base_doc.is_encrypted() {
        return Err(
            Error::unsupported("暂不支持拆分加密 PDF / Encrypted PDFs cannot be split")
                .with_path(input),
        );
    }
    let total = base_doc.get_pages().len();
    if total == 0 {
        return Err(Error::invalid_input("PDF 不包含页面 / PDF has no pages").with_path(input));
    }

    let stem = if prefix.trim().is_empty() {
        input
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("document")
            .to_owned()
    } else {
        prefix.trim().to_owned()
    };

    let chunks: Vec<Vec<usize>> = if let Some(range) = options
        .page_range
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        vec![parse_page_range(range, total)?]
    } else {
        let step = options.pages_per_file.max(1);
        (1..=total)
            .collect::<Vec<_>>()
            .chunks(step)
            .map(|c| c.to_vec())
            .collect()
    };

    let mut outputs = Vec::with_capacity(chunks.len());
    let num_chunks = chunks.len().max(1);
    for (idx, chunk) in chunks.into_iter().enumerate() {
        check_cancelled(cancel)?;
        report(progress_msg(
            ProgressPhase::Encoding,
            Some((idx as f64) / (num_chunks as f64)),
            format!("Writing split {}/{num_chunks}", idx + 1),
        ));
        let mut part_doc = base_doc.clone();
        let keep: BTreeSet<usize> = chunk.iter().copied().collect();
        let to_delete: Vec<u32> = (1..=total)
            .filter(|p| !keep.contains(p))
            .map(|p| p as u32)
            .collect();
        if !to_delete.is_empty() {
            part_doc.delete_pages(&to_delete);
        }
        if options.strip_metadata {
            strip_doc_metadata(&mut part_doc);
        }
        let first = chunk.first().copied().unwrap_or(1);
        let last = chunk.last().copied().unwrap_or(first);
        let suffix = if first == last {
            format!("p{first:03}")
        } else {
            format!("p{first:03}-{last:03}")
        };
        let saved =
            save_pdf_atomic_noclobber(&mut part_doc, output_dir, &format!("{stem}_{suffix}"))?;
        outputs.push(saved);
    }

    report(progress_msg(ProgressPhase::Completed, Some(1.0), "Done"));
    Ok(PdfBatchResult { outputs })
}

/// Rotate pages of a PDF document by 90, 180, or 270 degrees clockwise.
pub fn rotate_pdf(
    input: &Path,
    output: &Path,
    options: &PdfRotateOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
) -> Result<PdfFileResult> {
    check_cancelled(cancel)?;
    let mut doc = load_pdf(input)?;
    if doc.is_encrypted() {
        return Err(
            Error::unsupported("暂不支持旋转加密 PDF / Encrypted PDFs cannot be rotated")
                .with_path(input),
        );
    }
    let pages = doc.get_pages();
    let total = pages.len();
    let targets: BTreeSet<usize> = match options
        .page_range
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        Some(spec) => parse_page_range(spec, total)?.into_iter().collect(),
        None => (1..=total).collect(),
    };
    let delta = options.rotation.degrees();
    for (page_num, page_id) in pages {
        if !targets.contains(&(page_num as usize)) {
            continue;
        }
        if let Ok(dict) = doc.get_dictionary_mut(page_id) {
            let current = dict
                .get(b"Rotate")
                .ok()
                .and_then(|o| o.as_i64().ok())
                .unwrap_or(0);
            let next = (current + delta).rem_euclid(360);
            dict.set("Rotate", Object::Integer(next));
        }
    }
    if options.strip_metadata {
        strip_doc_metadata(&mut doc);
    }
    report(progress_msg(
        ProgressPhase::Finalizing,
        Some(0.9),
        "Saving PDF",
    ));
    let result = save_pdf_to_path(&mut doc, output)?;
    report(progress_msg(ProgressPhase::Completed, Some(1.0), "Done"));
    Ok(result)
}

/// Delete specified 1-based pages from a PDF document.
pub fn delete_pdf_pages(
    input: &Path,
    output: &Path,
    options: &PdfDeletePagesOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
) -> Result<PdfFileResult> {
    check_cancelled(cancel)?;
    if options.page_range.trim().is_empty() {
        return Err(Error::invalid_input(
            "请指定要删除的页码（如 2, 4-6） / Specify pages to delete (e.g. 2, 4-6)",
        ));
    }
    let mut doc = load_pdf(input)?;
    if doc.is_encrypted() {
        return Err(
            Error::unsupported("暂不支持编辑加密 PDF / Encrypted PDFs cannot be edited")
                .with_path(input),
        );
    }
    let total = doc.get_pages().len();
    let remove = parse_page_range(&options.page_range, total)?;
    if remove.len() >= total {
        return Err(Error::invalid_input(
            "不能删除全部页面，至少需保留 1 页 / Cannot delete all pages; keep at least 1 page",
        ));
    }
    let remove_u32: Vec<u32> = remove.into_iter().map(|p| p as u32).collect();
    doc.delete_pages(&remove_u32);
    if options.strip_metadata {
        strip_doc_metadata(&mut doc);
    }
    report(progress_msg(
        ProgressPhase::Finalizing,
        Some(0.9),
        "Saving PDF",
    ));
    let result = save_pdf_to_path(&mut doc, output)?;
    report(progress_msg(ProgressPhase::Completed, Some(1.0), "Done"));
    Ok(result)
}

/// Rasterize PDF pages to PNG, JPEG, or WebP images using the pure-Rust `hayro` engine.
pub fn pdf_to_images(
    input: &Path,
    output_dir: &Path,
    options: &PdfToImagesOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
) -> Result<PdfRenderResult> {
    check_cancelled(cancel)?;
    fs::create_dir_all(output_dir)
        .map_err(|err| Error::io(format!("创建输出目录失败: {err}")).with_path(output_dir))?;
    let bytes = fs::read(input)
        .map_err(|err| Error::io(format!("读取 PDF 失败: {err}")).with_path(input))?;
    let pdf = HayroPdf::new(Arc::new(bytes))
        .map_err(|err| Error::invalid_input(format!("无法解析 PDF: {err:?}")).with_path(input))?;
    let pages = pdf.pages();
    let total = pages.len();
    if total == 0 {
        return Err(Error::invalid_input("PDF 不包含页面 / PDF has no pages").with_path(input));
    }

    let target_pages = match options
        .page_range
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        Some(spec) => parse_page_range(spec, total)?,
        None => (1..=total).collect(),
    };

    let dpi = options.dpi.clamp(36, 600);
    let scale = (dpi as f32) / 72.0;
    let stem = if options.prefix.trim().is_empty() {
        input
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("page")
            .to_owned()
    } else {
        options.prefix.trim().to_owned()
    };

    let cache = RenderCache::new();
    let interp = InterpreterSettings::default();
    let render_cfg = RenderSettings::default();
    let mut images = Vec::with_capacity(target_pages.len());
    let count = target_pages.len().max(1);

    for (idx, page_num) in target_pages.into_iter().enumerate() {
        check_cancelled(cancel)?;
        report(progress_msg(
            ProgressPhase::Encoding,
            Some((idx as f64) / (count as f64)),
            format!("Rendering page {page_num}/{total}"),
        ));
        let page = &pages[page_num - 1];
        let pixmap = hayro::render(
            page,
            &cache,
            &interp,
            &render_cfg,
            &PixmapSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: WHITE,
            },
        );
        let width = u32::from(pixmap.width());
        let height = u32::from(pixmap.height());
        let ext = options.format.extension();

        let encoded = if options.format == PdfImageFormat::Png {
            pixmap
                .into_png()
                .map_err(|err| Error::internal(format!("PNG 编码失败: {err}")))?
        } else {
            let rgba = pixmap.data_as_u8_slice();
            let mut rgb = Vec::with_capacity((width as usize) * (height as usize) * 3);
            for px in rgba.as_chunks::<4>().0 {
                rgb.push(px[0]);
                rgb.push(px[1]);
                rgb.push(px[2]);
            }
            let rgb_img = RgbImage::from_raw(width, height, rgb)
                .ok_or_else(|| Error::internal("构造渲染图像失败 / Failed to build RGB image"))?;
            encode_image_bytes(
                &DynamicImage::ImageRgb8(rgb_img),
                options.format,
                options.quality,
            )?
        };

        let target =
            write_unique_noclobber(output_dir, &format!("{stem}_p{page_num:03}"), ext, &encoded)?;
        images.push(PdfExtractedImage {
            bytes: encoded.len() as u64,
            path: target,
            width,
            height,
            page: Some(page_num),
        });
    }

    report(progress_msg(ProgressPhase::Completed, Some(1.0), "Done"));
    Ok(PdfRenderResult { images })
}

/// Extract embedded images from a PDF document into individual image files.
pub fn extract_pdf_images(
    input: &Path,
    output_dir: &Path,
    options: &PdfExtractImagesOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
) -> Result<PdfRenderResult> {
    check_cancelled(cancel)?;
    fs::create_dir_all(output_dir)
        .map_err(|err| Error::io(format!("创建输出目录失败: {err}")).with_path(output_dir))?;
    let doc = load_pdf(input)?;
    if doc.is_encrypted() {
        return Err(Error::unsupported(
            "暂不支持提取加密 PDF 图片 / Encrypted PDFs are not supported",
        )
        .with_path(input));
    }
    let stem = if options.prefix.trim().is_empty() {
        input
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("pdf_img")
            .to_owned()
    } else {
        options.prefix.trim().to_owned()
    };

    let image_ids: Vec<ObjectId> = doc
        .objects
        .iter()
        .filter_map(|(&id, obj)| {
            let Object::Stream(stream) = obj else {
                return None;
            };
            if stream
                .dict
                .get(b"Subtype")
                .ok()
                .and_then(|o| o.as_name().ok())
                == Some(b"Image".as_slice())
            {
                Some(id)
            } else {
                None
            }
        })
        .collect();

    if image_ids.is_empty() {
        return Err(Error::invalid_input(
            "该 PDF 未检测到可提取的内嵌位图图片 / No embedded raster images found in this PDF",
        )
        .with_path(input));
    }

    let mut extracted = Vec::new();
    let total = image_ids.len().max(1);
    for (idx, id) in image_ids.into_iter().enumerate() {
        check_cancelled(cancel)?;
        report(progress_msg(
            ProgressPhase::Encoding,
            Some((idx as f64) / (total as f64)),
            format!("Extracting image {}/{total}", idx + 1),
        ));
        let Some(Object::Stream(stream)) = doc.objects.get(&id) else {
            continue;
        };
        let filters = stream_filter_names(&stream.dict);
        let (img_bytes, ext, width, height) = if filters.as_slice() == [b"DCTDecode".to_vec()]
            && options.format == PdfImageFormat::Jpeg
        {
            let w = stream
                .dict
                .get(b"Width")
                .ok()
                .and_then(|o| o.as_i64().ok())
                .unwrap_or(0) as u32;
            let h = stream
                .dict
                .get(b"Height")
                .ok()
                .and_then(|o| o.as_i64().ok())
                .unwrap_or(0) as u32;
            (stream.content.clone(), "jpg", w, h)
        } else if let Some(img) = decode_pdf_image_stream(stream) {
            let (w, h) = img.dimensions();
            let bytes = encode_image_bytes(&img, options.format, options.quality)?;
            (bytes, options.format.extension(), w, h)
        } else {
            continue;
        };

        let seq = extracted.len() + 1;
        let target =
            write_unique_noclobber(output_dir, &format!("{stem}_img{seq:03}"), ext, &img_bytes)?;
        extracted.push(PdfExtractedImage {
            bytes: img_bytes.len() as u64,
            path: target,
            width,
            height,
            page: None,
        });
    }

    if extracted.is_empty() {
        return Err(Error::invalid_input(
            "未找到支持的 RGB/JPEG/灰度内嵌图片格式 / No supported embedded image streams found",
        )
        .with_path(input));
    }
    report(progress_msg(ProgressPhase::Completed, Some(1.0), "Done"));
    Ok(PdfRenderResult { images: extracted })
}

/// Stamp a diagonal translucent text watermark and/or bottom page numbers onto PDF pages.
pub fn watermark_pdf(
    input: &Path,
    output: &Path,
    options: &PdfWatermarkOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
) -> Result<PdfFileResult> {
    check_cancelled(cancel)?;
    let text = options.text.trim();
    if text.is_empty() && !options.page_numbers && !options.strip_metadata {
        return Err(Error::invalid_input(
            "请输入水印文字、勾选添加页码或勾选清除元数据 / Provide watermark text, enable page numbers, or strip metadata",
        ));
    }
    let mut doc = load_pdf(input)?;
    if doc.is_encrypted() {
        return Err(Error::unsupported(
            "暂不支持编辑加密 PDF / Encrypted PDFs cannot be watermarked",
        )
        .with_path(input));
    }

    let pages = doc.get_pages();
    let total = pages.len();
    let targets: BTreeSet<usize> = match options
        .page_range
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        Some(spec) => parse_page_range(spec, total)?.into_iter().collect(),
        None => (1..=total).collect(),
    };

    if !text.is_empty() || options.page_numbers {
        let opacity = options.opacity.clamp(0.05, 1.0);
        let font_id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
        });
        let gs_id = doc.add_object(dictionary! {
            "Type" => "ExtGState",
            "ca" => opacity,
            "CA" => opacity,
        });

        let sanitized_text: String = text
            .chars()
            .map(|c| {
                if c.is_ascii() && !c.is_control() {
                    c
                } else {
                    '?'
                }
            })
            .collect();
        if !text.is_empty()
            && sanitized_text
                .chars()
                .all(|c| c == '?' || c.is_whitespace())
        {
            return Err(Error::invalid_input(
                "PDF 矢量文字水印目前支持 ASCII 英文与数字字符 / Vector PDF text watermark currently supports ASCII characters",
            ));
        }

        let font_size = options.font_size.clamp(8.0, 144.0);
        let rad = options.angle_deg.to_radians();
        let cos_a = rad.cos();
        let sin_a = rad.sin();

        for (page_num, page_id) in pages {
            check_cancelled(cancel)?;
            if !targets.contains(&(page_num as usize)) {
                continue;
            }
            let (pw, ph) = page_box_size(&doc, page_id);
            let mut ops = vec![
                Operation::new("q", vec![]),
                Operation::new("gs", vec![Object::Name(b"FFGS0".to_vec())]),
                Operation::new("rg", vec![0.35f32.into(), 0.35f32.into(), 0.35f32.into()]),
            ];
            if !sanitized_text.is_empty() {
                let approx_w = (sanitized_text.len() as f32) * font_size * 0.52;
                let cx = pw * 0.5 - (approx_w * 0.5) * cos_a;
                let cy = ph * 0.5 - (approx_w * 0.5) * sin_a;
                ops.extend([
                    Operation::new("BT", vec![]),
                    Operation::new(
                        "Tf",
                        vec![Object::Name(b"FFWM0".to_vec()), font_size.into()],
                    ),
                    Operation::new(
                        "Tm",
                        vec![
                            cos_a.into(),
                            sin_a.into(),
                            (-sin_a).into(),
                            cos_a.into(),
                            cx.into(),
                            cy.into(),
                        ],
                    ),
                    Operation::new(
                        "Tj",
                        vec![Object::string_literal(sanitized_text.as_bytes())],
                    ),
                    Operation::new("ET", vec![]),
                ]);
            }
            if options.page_numbers {
                let label = format!("{page_num} / {total}");
                let num_size = 10.0f32;
                let est_w = (label.len() as f32) * num_size * 0.52;
                let nx = (pw - est_w) * 0.5;
                let ny = 22.0f32;
                ops.extend([
                    Operation::new("BT", vec![]),
                    Operation::new("Tf", vec![Object::Name(b"FFWM0".to_vec()), num_size.into()]),
                    Operation::new(
                        "Tm",
                        vec![
                            1.0f32.into(),
                            0.0f32.into(),
                            0.0f32.into(),
                            1.0f32.into(),
                            nx.into(),
                            ny.into(),
                        ],
                    ),
                    Operation::new("Tj", vec![Object::string_literal(label.as_bytes())]),
                    Operation::new("ET", vec![]),
                ]);
            }
            ops.push(Operation::new("Q", vec![]));

            let overlay_bytes = Content { operations: ops }
                .encode()
                .map_err(|err| Error::internal(format!("编码水印流失败: {err}")))?;
            let overlay_id = doc.add_object(Stream::new(dictionary! {}, overlay_bytes));

            attach_overlay_to_page(&mut doc, page_id, overlay_id, font_id, gs_id)?;
        }
    }

    if options.strip_metadata {
        strip_doc_metadata(&mut doc);
    }

    report(progress_msg(
        ProgressPhase::Finalizing,
        Some(0.95),
        "Saving PDF",
    ));
    let result = save_pdf_to_path(&mut doc, output)?;
    report(progress_msg(ProgressPhase::Completed, Some(1.0), "Done"));
    Ok(result)
}

fn attach_overlay_to_page(
    doc: &mut Document,
    page_id: ObjectId,
    overlay_id: ObjectId,
    font_id: ObjectId,
    gs_id: ObjectId,
) -> Result<()> {
    // 1. Append overlay stream to page Contents.
    let existing_contents = doc
        .get_dictionary(page_id)
        .ok()
        .and_then(|d| d.get(b"Contents").ok().cloned());
    let new_contents = match existing_contents {
        Some(Object::Array(mut arr)) => {
            arr.push(Object::Reference(overlay_id));
            Object::Array(arr)
        }
        Some(Object::Reference(r)) => {
            Object::Array(vec![Object::Reference(r), Object::Reference(overlay_id)])
        }
        _ => Object::Reference(overlay_id),
    };
    if let Ok(page_dict) = doc.get_dictionary_mut(page_id) {
        page_dict.set("Contents", new_contents);
    }

    // 2. Ensure Resources dictionary has Font/FFWM0 and ExtGState/FFGS0.
    let res_obj = doc
        .get_dictionary(page_id)
        .ok()
        .and_then(|d| d.get(b"Resources").ok().cloned());
    let mut resources = match res_obj {
        Some(Object::Reference(r)) => doc.get_dictionary(r).cloned().unwrap_or_default(),
        Some(Object::Dictionary(d)) => d,
        _ => Dictionary::new(),
    };

    let mut fonts = match resources.get(b"Font").ok().cloned() {
        Some(Object::Reference(r)) => doc.get_dictionary(r).cloned().unwrap_or_default(),
        Some(Object::Dictionary(d)) => d,
        _ => Dictionary::new(),
    };
    fonts.set("FFWM0", Object::Reference(font_id));
    resources.set("Font", Object::Dictionary(fonts));

    let mut states = match resources.get(b"ExtGState").ok().cloned() {
        Some(Object::Reference(r)) => doc.get_dictionary(r).cloned().unwrap_or_default(),
        Some(Object::Dictionary(d)) => d,
        _ => Dictionary::new(),
    };
    states.set("FFGS0", Object::Reference(gs_id));
    resources.set("ExtGState", Object::Dictionary(states));

    if let Ok(page_dict) = doc.get_dictionary_mut(page_id) {
        page_dict.set("Resources", Object::Dictionary(resources));
    }
    Ok(())
}

fn write_unique_noclobber(dir: &Path, stem: &str, ext: &str, bytes: &[u8]) -> Result<PathBuf> {
    fs::create_dir_all(dir)
        .map_err(|err| Error::io(format!("创建输出目录失败: {err}")).with_path(dir))?;
    let mut tmp = tempfile::Builder::new()
        .prefix(".ffcraft-pdf-")
        .tempfile_in(dir)
        .map_err(|err| Error::io(format!("创建临时文件失败: {err}")).with_path(dir))?;
    std::io::Write::write_all(&mut tmp, bytes)
        .map_err(|err| Error::io(format!("写入临时文件失败: {err}")).with_path(dir))?;
    tmp.as_file()
        .sync_all()
        .map_err(|err| Error::io(format!("同步落盘失败: {err}")).with_path(dir))?;
    let mut pending = tmp.into_temp_path();
    for attempt in 0u32..10_000 {
        let candidate = if attempt == 0 {
            dir.join(format!("{stem}.{ext}"))
        } else {
            dir.join(format!("{stem}_{attempt}.{ext}"))
        };
        match pending.persist_noclobber(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => {
                pending = err.path;
            }
            Err(err) => {
                return Err(
                    Error::io(format!("输出文件无法提交: {}", err.error)).with_path(&candidate)
                );
            }
        }
    }
    Err(
        Error::io("输出目录存在过多同名文件，已拒绝覆写 / Too many conflicting output files")
            .with_path(dir),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    fn make_sample_png(dir: &Path, name: &str, color: [u8; 3]) -> PathBuf {
        let path = dir.join(name);
        let mut img = RgbImage::new(240, 160);
        for pixel in img.pixels_mut() {
            *pixel = Rgb(color);
        }
        img.save(&path).expect("save sample png");
        path
    }

    #[test]
    fn page_range_parser_handles_ranges_and_errors() {
        assert_eq!(
            parse_page_range("1-3, 5, 8-last", 10).unwrap(),
            vec![1, 2, 3, 5, 8, 9, 10]
        );
        assert_eq!(parse_page_range("", 4).unwrap(), vec![1, 2, 3, 4]);
        assert!(parse_page_range("0", 5).is_err());
        assert!(parse_page_range("6", 5).is_err());
        assert!(parse_page_range("abc", 5).is_err());
    }

    #[test]
    fn pdf_full_roundtrip_images_merge_split_rotate_delete_compress_render_watermark() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let cancel = CancellationToken::default();
        let img1 = make_sample_png(tmp.path(), "a.png", [220, 40, 40]);
        let img2 = make_sample_png(tmp.path(), "b.png", [40, 180, 70]);
        let img3 = make_sample_png(tmp.path(), "c.png", [40, 90, 220]);

        // 1. Images -> PDF
        let pdf1 = tmp.path().join("one.pdf");
        let r1 = images_to_pdf(
            &[img1.clone(), img2.clone()],
            &pdf1,
            &ImagesToPdfOptions {
                page_size: PdfPageSize::A4,
                orientation: PdfOrientation::Auto,
                margin_pt: 24.0,
                jpeg_quality: 90,
            },
            &cancel,
            &|_| {},
        )
        .expect("images_to_pdf 1");
        assert_eq!(r1.page_count, 2);

        let pdf2 = tmp.path().join("two.pdf");
        let r2 = images_to_pdf(
            &[img3],
            &pdf2,
            &ImagesToPdfOptions::default(),
            &cancel,
            &|_| {},
        )
        .expect("images_to_pdf 2");
        assert_eq!(r2.page_count, 1);

        // 2. Probe + Preview
        let info = probe_pdf(&pdf1).expect("probe_pdf");
        assert_eq!(info.page_count, 2);
        assert_eq!(info.embedded_image_count, 2);
        let preview = render_pdf_preview(&pdf1, 1, 256).expect("render_pdf_preview");
        assert!(preview.width > 0 && preview.height > 0);
        assert_eq!(
            preview.bgra.len(),
            (preview.width * preview.height * 4) as usize
        );

        // 3. Merge
        let merged = tmp.path().join("merged.pdf");
        let rm = merge_pdfs(
            &[pdf1.clone(), pdf2.clone()],
            &merged,
            &PdfMergeOptions {
                strip_metadata: true,
            },
            &cancel,
            &|_| {},
        )
        .expect("merge_pdfs");
        assert_eq!(rm.page_count, 3);

        // 4. Rotate + Watermark + Compress
        let rotated = tmp.path().join("rotated.pdf");
        let rr = rotate_pdf(
            &merged,
            &rotated,
            &PdfRotateOptions {
                rotation: PdfRotation::Deg90,
                page_range: Some("1-2".into()),
                strip_metadata: false,
            },
            &cancel,
            &|_| {},
        )
        .expect("rotate_pdf");
        assert_eq!(rr.page_count, 3);

        let wm = tmp.path().join("watermarked.pdf");
        let rw = watermark_pdf(
            &rotated,
            &wm,
            &PdfWatermarkOptions {
                text: "CONFIDENTIAL".into(),
                page_numbers: true,
                ..Default::default()
            },
            &cancel,
            &|_| {},
        )
        .expect("watermark_pdf");
        assert_eq!(rw.page_count, 3);

        let compressed = tmp.path().join("compressed.pdf");
        let rc = compress_pdf(
            &wm,
            &compressed,
            &PdfCompressOptions {
                level: PdfCompressionLevel::Strong,
                strip_metadata: true,
                ..Default::default()
            },
            &cancel,
            &|_| {},
        )
        .expect("compress_pdf");
        assert_eq!(rc.page_count, 3);

        // 5. Delete page 2
        let deleted = tmp.path().join("deleted.pdf");
        let rd = delete_pdf_pages(
            &compressed,
            &deleted,
            &PdfDeletePagesOptions {
                page_range: "2".into(),
                strip_metadata: false,
            },
            &cancel,
            &|_| {},
        )
        .expect("delete_pdf_pages");
        assert_eq!(rd.page_count, 2);

        // 6. Split to dir
        let split_dir = tmp.path().join("splits");
        let rs = split_pdf_to_dir(
            &deleted,
            &split_dir,
            "part",
            &PdfSplitOptions {
                page_range: None,
                pages_per_file: 1,
                strip_metadata: false,
            },
            &cancel,
            &|_| {},
        )
        .expect("split_pdf_to_dir");
        assert_eq!(rs.outputs.len(), 2);

        // 7. PDF -> Images (hayro)
        let img_out = tmp.path().join("rendered");
        let rimg = pdf_to_images(
            &deleted,
            &img_out,
            &PdfToImagesOptions {
                format: PdfImageFormat::Png,
                dpi: 96,
                quality: 85,
                page_range: Some("1-2".into()),
                prefix: "page".into(),
            },
            &cancel,
            &|_| {},
        )
        .expect("pdf_to_images");
        assert_eq!(rimg.images.len(), 2);
        assert!(rimg.images.iter().all(|i| i.path.exists() && i.bytes > 0));

        // 8. Extract embedded images
        let ext_dir = tmp.path().join("extracted");
        let rext = extract_pdf_images(
            &pdf1,
            &ext_dir,
            &PdfExtractImagesOptions {
                format: PdfImageFormat::Jpeg,
                quality: 90,
                prefix: "asset".into(),
            },
            &cancel,
            &|_| {},
        )
        .expect("extract_pdf_images");
        assert_eq!(rext.images.len(), 2);
    }
}
