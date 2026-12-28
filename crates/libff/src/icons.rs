//! Pure-Rust icon-set generator (Windows `.ico` & Apple `.icns`), SVG rasterizer,
//! and extended Swiss-Army-Knife raster image converter (`AVIF`, `BMP`, `TIFF`, `TGA`, `QOI`, etc.).
//! Zero external DLLs, `unsafe_code = forbid`.

use std::{
    fs,
    io::{BufWriter, Cursor, Write},
    path::Path,
    sync::OnceLock,
};

/// Optional platform-native raster decoder hook (e.g., Windows WIC for `.jxr`/`.wdp`/`.hdp`
/// and OS-installed codecs). Returns `Ok((width, height, rgba8, is_hdr))`.
pub type ExternalImageDecoder = fn(&Path) -> std::result::Result<(u32, u32, Vec<u8>, bool), String>;

/// Optional platform-native raster encoder hook (e.g., Windows WIC for `.jxr` output).
/// Arguments: `(output_path, width, height, rgba8_pixels, quality_1_to_100)`.
pub type ExternalImageEncoder = fn(&Path, u32, u32, &[u8], u8) -> std::result::Result<(), String>;

static EXTERNAL_IMAGE_DECODER: OnceLock<ExternalImageDecoder> = OnceLock::new();
static EXTERNAL_IMAGE_ENCODER_JXR: OnceLock<ExternalImageEncoder> = OnceLock::new();

/// Register a process-wide fallback/native image decoder (kept outside `libff` so `libff`
/// remains 100% `unsafe_code = forbid` and platform-agnostic).
pub fn register_external_image_decoder(decoder: ExternalImageDecoder) {
    let _ = EXTERNAL_IMAGE_DECODER.set(decoder);
}

/// Register a process-wide native JPEG XR (`.jxr`) image encoder (e.g. Windows WIC).
pub fn register_external_jxr_encoder(encoder: ExternalImageEncoder) {
    let _ = EXTERNAL_IMAGE_ENCODER_JXR.set(encoder);
}

fn try_external_decode(path: &Path) -> Option<Result<DynamicImage>> {
    let decoder = EXTERNAL_IMAGE_DECODER.get()?;
    match decoder(path) {
        Ok((w, h, rgba, _is_hdr)) => {
            if let Some(buf) = RgbaImage::from_raw(w, h, rgba) {
                Some(Ok(DynamicImage::ImageRgba8(buf)))
            } else {
                Some(Err(Error::invalid_input(
                    "系统图像解码缓冲区尺寸不匹配 / Platform image buffer size mismatch",
                )
                .with_path(path)))
            }
        }
        Err(err) => Some(Err(Error::invalid_input(format!(
            "系统图像解码失败 / Platform image decode failed: {err}"
        ))
        .with_path(path))),
    }
}

use image::{
    DynamicImage, GenericImageView, ImageEncoder, ImageFormat, Rgba, RgbaImage,
    codecs::{
        avif::AvifEncoder,
        bmp::BmpEncoder,
        jpeg::JpegEncoder,
        png::{CompressionType, FilterType, PngEncoder},
        qoi::QoiEncoder,
        tga::TgaEncoder,
        tiff::TiffEncoder,
    },
    imageops::{self, FilterType as ResizeFilter},
};
use serde::{Deserialize, Serialize};

use crate::{
    config::{CropMargins, PreviewFrame, SharpenMode, VideoRotation},
    error::{Error, Result},
    progress::{Progress, ProgressPhase},
    task::CancellationToken,
};

pub const DEFAULT_WINDOWS_ICO_SIZES: &[u32] = &[16, 24, 32, 48, 64, 128, 256];
pub const DEFAULT_APPLE_ICNS_SIZES: &[u32] = &[16, 32, 64, 128, 256, 512, 1024];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IconFitMode {
    /// Fit entire image inside the square icon canvas with transparent padding.
    #[default]
    Contain,
    /// Center-crop the image to fill the square icon canvas completely.
    Cover,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IconOptions {
    /// Target square pixel sizes. Empty uses format defaults
    /// (Windows ICO: 16..256; Apple ICNS: 16..1024).
    #[serde(default)]
    pub sizes: Vec<u32>,
    #[serde(default)]
    pub fit: IconFitMode,
    /// Rounded-corner / squircle radius as percentage of half-side (`0..=50`).
    /// `0` = square corners, `22` = Apple-like icon curve, `50` = full circle.
    #[serde(default)]
    pub corner_radius_percent: u8,
    /// Inner transparent margin as percentage of canvas side (`0..=30`).
    #[serde(default)]
    pub padding_percent: u8,
    /// Optional solid RGB background color painted behind the icon (clipped by corner radius).
    #[serde(default)]
    pub background_rgb: Option<[u8; 3]>,
}

impl Default for IconOptions {
    fn default() -> Self {
        Self {
            sizes: Vec::new(),
            fit: IconFitMode::Contain,
            corner_radius_percent: 0,
            padding_percent: 0,
            background_rgb: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RasterFormat {
    Ico,
    Icns,
    Avif,
    Jxr,
    Bmp,
    Tiff,
    Tga,
    Qoi,
    Png,
    Jpeg,
    Webp,
}

#[derive(Clone, Debug)]
pub struct RasterImageOptions {
    pub format: RasterFormat,
    /// Quality `1..=100` for JPEG / AVIF / WebP.
    pub quality: u8,
    /// PNG compression level `0..=9`.
    pub png_level: u8,
    pub webp_lossless: bool,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
    pub crop: CropMargins,
    pub rotation: VideoRotation,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
    pub grayscale: bool,
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub sharpen: SharpenMode,
    /// Optional solid RGB background when flattening transparent images (e.g. PNG/SVG -> JPG/BMP).
    pub background_rgb: Option<[u8; 3]>,
    pub icon: IconOptions,
    pub texture: crate::pro_pipeline::TextureProcessOptions,
    pub overwrite: bool,
}

impl Default for RasterImageOptions {
    fn default() -> Self {
        Self {
            format: RasterFormat::Png,
            quality: 85,
            png_level: 6,
            webp_lossless: false,
            max_width: None,
            max_height: None,
            crop: CropMargins::default(),
            rotation: VideoRotation::None,
            flip_horizontal: false,
            flip_vertical: false,
            grayscale: false,
            brightness: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            sharpen: SharpenMode::Off,
            background_rgb: None,
            icon: IconOptions::default(),
            texture: crate::pro_pipeline::TextureProcessOptions::default(),
            overwrite: false,
        }
    }
}

pub(crate) fn ensure_distinct_output(output: &Path, inputs: &[&Path]) -> Result<()> {
    let out_norm = output.canonicalize().ok().or_else(|| {
        let parent = output.parent()?.canonicalize().ok()?;
        Some(parent.join(output.file_name()?))
    });
    for input in inputs {
        if *input == output {
            return Err(
                Error::invalid_input("输入和输出不能相同 / Input and output must differ")
                    .with_path(output),
            );
        }
        if let (Some(out_p), Ok(in_p)) = (&out_norm, input.canonicalize())
            && out_p
                .to_string_lossy()
                .eq_ignore_ascii_case(&in_p.to_string_lossy())
        {
            return Err(Error::invalid_input(
                "输入和输出不能相同 / Output path aliases an input file",
            )
            .with_path(output));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RasterImageInfo {
    pub width: u32,
    pub height: u32,
    pub format: String,
    pub has_alpha: bool,
    pub icon_sizes: Vec<u32>,
    pub bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RasterImageResult {
    pub output: String,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
    pub sizes_written: Vec<u32>,
}

/// Parse `#RRGGBB` or `RRGGBB` hex string into `[r, g, b]`.
pub fn parse_hex_rgb(raw: &str) -> Option<[u8; 3]> {
    let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

/// Probe image dimensions, format, alpha, and icon-set sizes (supports SVG, ICO, ICNS, AVIF, BMP, TIFF, etc.).
pub fn probe_raster_image(path: &Path) -> Result<RasterImageInfo> {
    if !path.is_file() {
        return Err(
            Error::invalid_input("输入图片不存在 / Input image does not exist").with_path(path),
        );
    }
    let bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "svg" {
        let data = fs::read(path).map_err(|e| Error::io(e.to_string()).with_path(path))?;
        let opts = resvg::usvg::Options::default();
        let tree = resvg::usvg::Tree::from_data(&data, &opts)
            .map_err(|e| Error::invalid_input(format!("SVG 解析失败 / Invalid SVG: {e}")))?;
        let sz = tree.size();
        return Ok(RasterImageInfo {
            width: sz.width().round().max(1.0) as u32,
            height: sz.height().round().max(1.0) as u32,
            format: "SVG".into(),
            has_alpha: true,
            icon_sizes: Vec::new(),
            bytes,
        });
    }

    if ext == "icns" {
        let data = fs::read(path).map_err(|e| Error::io(e.to_string()).with_path(path))?;
        let sizes = parse_icns_sizes(&data)?;
        let img = decode_icns_largest(&data)?;
        return Ok(RasterImageInfo {
            width: img.width(),
            height: img.height(),
            format: "ICNS".into(),
            has_alpha: true,
            icon_sizes: sizes,
            bytes,
        });
    }

    let icon_sizes = if ext == "ico" {
        fs::read(path)
            .ok()
            .and_then(|b| parse_ico_sizes(&b))
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let img = load_source_image(path, 1024)?;
    let (width, height) = img.dimensions();
    let has_alpha = img.color().has_alpha();
    let format = match ext.as_str() {
        "ico" => "ICO",
        "cur" => "CUR",
        "avif" => "AVIF",
        "bmp" => "BMP",
        "tif" | "tiff" => "TIFF",
        "tga" => "TGA",
        "qoi" => "QOI",
        "dds" => "DDS",
        "ktx2" => "KTX2",
        "dxt5lz4" => "LZ4-DXT5",
        "jxr" | "wdp" | "hdp" => "JPEG XR",
        "jxl" => "JPEG XL",
        "jp2" | "j2k" => "JPEG 2000",
        "heic" | "heif" => "HEIF",
        "exr" => "OpenEXR",
        "hdr" => "Radiance HDR",
        "psd" => "PSD",
        "apng" => "APNG",
        "png" => "PNG",
        "webp" => "WebP",
        "jpg" | "jpeg" | "jfif" => "JPEG",
        "gif" => "GIF",
        _ => "IMAGE",
    }
    .to_owned();

    Ok(RasterImageInfo {
        width,
        height,
        format,
        has_alpha,
        icon_sizes,
        bytes,
    })
}

/// Render an SVG / ICNS / ICO / extended raster image to a top-down BGRA `PreviewFrame`.
pub fn render_raster_preview(path: &Path, max_dim: u32) -> Result<PreviewFrame> {
    let max_dim = max_dim.clamp(64, 4096);
    let img = load_source_image(path, max_dim)?;
    let (source_width, source_height) = img.dimensions();
    let resized = if source_width > max_dim || source_height > max_dim {
        img.resize(max_dim, max_dim, ResizeFilter::Lanczos3)
    } else {
        img
    };
    let rgba = resized.to_rgba8();
    let (width, height) = rgba.dimensions();
    let mut bgra = Vec::with_capacity((width * height * 4) as usize);
    for px in rgba.pixels() {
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
        source_width,
        source_height,
    })
}

/// Convert an image (including SVG / ICNS / ICO inputs) into Windows `.ico`, Apple `.icns`,
/// `AVIF`, `BMP`, `TIFF`, `TGA`, `QOI`, `PNG`, `JPEG`, or `WebP`.
pub fn convert_raster_image(
    input: &Path,
    output: &Path,
    options: &RasterImageOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
) -> Result<RasterImageResult> {
    if !input.is_file() {
        return Err(
            Error::invalid_input("输入图片不存在 / Input image does not exist").with_path(input),
        );
    }
    ensure_distinct_output(output, &[input])?;
    if output.exists() && !options.overwrite {
        return Err(
            Error::invalid_input("输出文件已存在 / Output already exists").with_path(output),
        );
    }
    cancel.check()?;
    report(Progress {
        phase: ProgressPhase::Probing,
        fraction: Some(0.1),
        processed_seconds: None,
        total_seconds: None,
        speed: None,
        message: Some("正在载入源图像 / Loading source image".into()),
    });

    let svg_render_target = match options.format {
        RasterFormat::Icns => options
            .icon
            .sizes
            .iter()
            .copied()
            .max()
            .unwrap_or(1024)
            .clamp(512, 2048),
        RasterFormat::Ico => options
            .icon
            .sizes
            .iter()
            .copied()
            .max()
            .unwrap_or(256)
            .clamp(256, 1024),
        _ => options
            .max_width
            .into_iter()
            .chain(options.max_height)
            .max()
            .unwrap_or(1024)
            .clamp(256, 4096),
    };

    let mut img = load_source_image(input, svg_render_target)?;
    cancel.check()?;

    report(Progress {
        phase: ProgressPhase::Encoding,
        fraction: Some(0.35),
        processed_seconds: None,
        total_seconds: None,
        speed: None,
        message: Some("正在应用图像处理 / Applying image transforms".into()),
    });
    img = apply_image_transforms(img, options);
    cancel.check()?;

    let parent = output.parent().ok_or_else(|| {
        Error::invalid_input("输出目录无效 / Invalid output directory").with_path(output)
    })?;
    fs::create_dir_all(parent).map_err(|e| Error::io(e.to_string()).with_path(parent))?;

    let mut tmp = tempfile::Builder::new()
        .prefix(".ffcraft-raster-")
        .tempfile_in(parent)
        .map_err(|e| Error::io(e.to_string()).with_path(parent))?;

    let (width, height, sizes_written) = match options.format {
        RasterFormat::Ico => {
            let (bytes, sizes) = build_windows_ico(&img, &options.icon, cancel)?;
            tmp.as_file_mut()
                .write_all(&bytes)
                .map_err(|e| Error::io(e.to_string()).with_path(output))?;
            let max_sz = sizes.iter().copied().max().unwrap_or(256);
            (max_sz, max_sz, sizes)
        }
        RasterFormat::Icns => {
            let (bytes, sizes) = build_apple_icns(&img, &options.icon, cancel)?;
            tmp.as_file_mut()
                .write_all(&bytes)
                .map_err(|e| Error::io(e.to_string()).with_path(output))?;
            let max_sz = sizes.iter().copied().max().unwrap_or(1024);
            (max_sz, max_sz, sizes)
        }
        RasterFormat::Avif => {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            let mut file = BufWriter::new(tmp.as_file_mut());
            let encoder =
                AvifEncoder::new_with_speed_quality(&mut file, 6, options.quality.clamp(1, 100));
            encoder
                .write_image(rgba.as_raw(), w, h, image::ExtendedColorType::Rgba8)
                .map_err(|e| Error::encode(format!("AVIF 编码失败 / AVIF encode failed: {e}")))?;
            file.flush()
                .map_err(|e| Error::io(e.to_string()).with_path(output))?;
            (w, h, Vec::new())
        }
        RasterFormat::Jxr => {
            let encoder = EXTERNAL_IMAGE_ENCODER_JXR.get().ok_or_else(|| {
                Error::encode(
                    "当前平台未注册 JPEG XR 编码器 / Native JPEG XR encoder unavailable on this platform",
                )
            })?;
            let rgba = if let Some(bg) = options.background_rgb {
                DynamicImage::ImageRgb8(flatten_to_rgb(&img, bg)).to_rgba8()
            } else {
                img.to_rgba8()
            };
            let (w, h) = rgba.dimensions();
            let tmp_jxr = tempfile::Builder::new()
                .prefix(".ffcraft-jxr-")
                .suffix(".jxr")
                .tempfile_in(parent)
                .map_err(|e| Error::io(e.to_string()).with_path(parent))?;
            let tmp_jxr_path = tmp_jxr.into_temp_path();
            encoder(
                &tmp_jxr_path,
                w,
                h,
                rgba.as_raw(),
                options.quality.clamp(1, 100),
            )
            .map_err(|e| Error::encode(format!("JXR 编码失败 / JXR encode failed: {e}")))?;
            let bytes = fs::read(&tmp_jxr_path)
                .map_err(|e| Error::io(e.to_string()).with_path(&tmp_jxr_path))?;
            tmp.as_file_mut()
                .write_all(&bytes)
                .map_err(|e| Error::io(e.to_string()).with_path(output))?;
            (w, h, Vec::new())
        }
        RasterFormat::Bmp => {
            let rgb = flatten_to_rgb(&img, options.background_rgb.unwrap_or([255, 255, 255]));
            let (w, h) = rgb.dimensions();
            let mut file = BufWriter::new(tmp.as_file_mut());
            BmpEncoder::new(&mut file)
                .write_image(rgb.as_raw(), w, h, image::ExtendedColorType::Rgb8)
                .map_err(|e| Error::encode(format!("BMP 编码失败 / BMP encode failed: {e}")))?;
            file.flush()
                .map_err(|e| Error::io(e.to_string()).with_path(output))?;
            (w, h, Vec::new())
        }
        RasterFormat::Tiff => {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            let mut file = BufWriter::new(tmp.as_file_mut());
            TiffEncoder::new(&mut file)
                .write_image(rgba.as_raw(), w, h, image::ExtendedColorType::Rgba8)
                .map_err(|e| Error::encode(format!("TIFF 编码失败 / TIFF encode failed: {e}")))?;
            file.flush()
                .map_err(|e| Error::io(e.to_string()).with_path(output))?;
            (w, h, Vec::new())
        }
        RasterFormat::Tga => {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            let mut file = BufWriter::new(tmp.as_file_mut());
            TgaEncoder::new(&mut file)
                .write_image(rgba.as_raw(), w, h, image::ExtendedColorType::Rgba8)
                .map_err(|e| Error::encode(format!("TGA 编码失败 / TGA encode failed: {e}")))?;
            file.flush()
                .map_err(|e| Error::io(e.to_string()).with_path(output))?;
            (w, h, Vec::new())
        }
        RasterFormat::Qoi => {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            let mut file = BufWriter::new(tmp.as_file_mut());
            QoiEncoder::new(&mut file)
                .write_image(rgba.as_raw(), w, h, image::ExtendedColorType::Rgba8)
                .map_err(|e| Error::encode(format!("QOI 编码失败 / QOI encode failed: {e}")))?;
            file.flush()
                .map_err(|e| Error::io(e.to_string()).with_path(output))?;
            (w, h, Vec::new())
        }
        RasterFormat::Png => {
            let rgba = if let Some(bg) = options.background_rgb {
                DynamicImage::ImageRgb8(flatten_to_rgb(&img, bg)).to_rgba8()
            } else {
                img.to_rgba8()
            };
            let (w, h) = rgba.dimensions();
            let comp = match options.png_level {
                0..=2 => CompressionType::Fast,
                3..=6 => CompressionType::Default,
                _ => CompressionType::Best,
            };
            let mut file = BufWriter::new(tmp.as_file_mut());
            PngEncoder::new_with_quality(&mut file, comp, FilterType::Adaptive)
                .write_image(rgba.as_raw(), w, h, image::ExtendedColorType::Rgba8)
                .map_err(|e| Error::encode(format!("PNG 编码失败 / PNG encode failed: {e}")))?;
            file.flush()
                .map_err(|e| Error::io(e.to_string()).with_path(output))?;
            (w, h, Vec::new())
        }
        RasterFormat::Jpeg => {
            let rgb = flatten_to_rgb(&img, options.background_rgb.unwrap_or([255, 255, 255]));
            let (w, h) = rgb.dimensions();
            let mut file = BufWriter::new(tmp.as_file_mut());
            JpegEncoder::new_with_quality(&mut file, options.quality.clamp(1, 100))
                .write_image(rgb.as_raw(), w, h, image::ExtendedColorType::Rgb8)
                .map_err(|e| Error::encode(format!("JPEG 编码失败 / JPEG encode failed: {e}")))?;
            file.flush()
                .map_err(|e| Error::io(e.to_string()).with_path(output))?;
            (w, h, Vec::new())
        }
        RasterFormat::Webp => {
            let rgba = if let Some(bg) = options.background_rgb {
                DynamicImage::ImageRgb8(flatten_to_rgb(&img, bg)).to_rgba8()
            } else {
                img.to_rgba8()
            };
            let (w, h) = rgba.dimensions();
            let mut file = BufWriter::new(tmp.as_file_mut());
            image::codecs::webp::WebPEncoder::new_lossless(&mut file)
                .write_image(rgba.as_raw(), w, h, image::ExtendedColorType::Rgba8)
                .map_err(|e| Error::encode(format!("WebP 编码失败 / WebP encode failed: {e}")))?;
            file.flush()
                .map_err(|e| Error::io(e.to_string()).with_path(output))?;
            (w, h, Vec::new())
        }
    };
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

    let bytes = fs::metadata(output).map(|m| m.len()).unwrap_or(0);
    report(Progress {
        phase: ProgressPhase::Finalizing,
        fraction: Some(1.0),
        processed_seconds: None,
        total_seconds: None,
        speed: None,
        message: Some("图像导出完成 / Image export completed".into()),
    });
    Ok(RasterImageResult {
        output: output.to_string_lossy().into_owned(),
        bytes,
        width,
        height,
        sizes_written,
    })
}

/// Build a standard Windows Vista+ multi-size `.ico` file (embedded PNG frames).
pub fn build_windows_ico(
    source: &DynamicImage,
    opts: &IconOptions,
    cancel: &CancellationToken,
) -> Result<(Vec<u8>, Vec<u32>)> {
    let mut sizes: Vec<u32> = if opts.sizes.is_empty() {
        DEFAULT_WINDOWS_ICO_SIZES.to_vec()
    } else {
        opts.sizes
            .iter()
            .copied()
            .filter(|&s| (16..=256).contains(&s))
            .collect()
    };
    sizes.sort_unstable();
    sizes.dedup();
    if sizes.is_empty() {
        sizes = DEFAULT_WINDOWS_ICO_SIZES.to_vec();
    }

    let mut frames: Vec<(u32, Vec<u8>)> = Vec::with_capacity(sizes.len());
    for &sz in &sizes {
        cancel.check()?;
        let canvas = render_square_icon_frame(source, sz, opts);
        let png = encode_rgba_png(&canvas)?;
        frames.push((sz, png));
    }

    let count = frames.len() as u16;
    let header_len = 6 + 16 * frames.len();
    let total_payload: usize = frames.iter().map(|(_, p)| p.len()).sum();
    let mut out = Vec::with_capacity(header_len + total_payload);

    // ICONDIR: reserved(0), type(1 = icon), count
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());

    let mut offset = header_len as u32;
    for (sz, png) in &frames {
        let dim = if *sz >= 256 { 0u8 } else { *sz as u8 };
        out.push(dim); // bWidth (0 means 256)
        out.push(dim); // bHeight (0 means 256)
        out.push(0); // bColorCount
        out.push(0); // bReserved
        out.extend_from_slice(&1u16.to_le_bytes()); // wPlanes
        out.extend_from_slice(&32u16.to_le_bytes()); // wBitCount
        out.extend_from_slice(&(png.len() as u32).to_le_bytes()); // dwBytesInRes
        out.extend_from_slice(&offset.to_le_bytes()); // dwImageOffset
        offset = offset
            .checked_add(png.len() as u32)
            .ok_or_else(|| Error::encode("ICO 文件尺寸溢出 / ICO size overflow"))?;
    }
    for (_, png) in &frames {
        out.extend_from_slice(png);
    }

    Ok((out, sizes))
}

/// Build a genuine Apple macOS `.icns` container with PNG OSType chunks (`icp4`..`ic10`).
pub fn build_apple_icns(
    source: &DynamicImage,
    opts: &IconOptions,
    cancel: &CancellationToken,
) -> Result<(Vec<u8>, Vec<u32>)> {
    let mut sizes: Vec<u32> = if opts.sizes.is_empty() {
        DEFAULT_APPLE_ICNS_SIZES.to_vec()
    } else {
        opts.sizes
            .iter()
            .copied()
            .filter(|s| icns_ostype_for_size(*s).is_some())
            .collect()
    };
    sizes.sort_unstable();
    sizes.dedup();
    if sizes.is_empty() {
        sizes = DEFAULT_APPLE_ICNS_SIZES.to_vec();
    }

    let mut chunks: Vec<([u8; 4], Vec<u8>)> = Vec::with_capacity(sizes.len());
    for &sz in &sizes {
        cancel.check()?;
        let ostype = icns_ostype_for_size(sz).expect("filtered valid Apple ICNS size");
        let canvas = render_square_icon_frame(source, sz, opts);
        let png = encode_rgba_png(&canvas)?;
        chunks.push((ostype, png));
    }

    let total_len: usize = 8 + chunks.iter().map(|(_, p)| 8 + p.len()).sum::<usize>();
    let total_len_u32 = u32::try_from(total_len)
        .map_err(|_| Error::encode("ICNS 文件尺寸溢出 / ICNS size overflow"))?;
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(b"icns");
    out.extend_from_slice(&total_len_u32.to_be_bytes());
    for (ostype, png) in &chunks {
        let chunk_len = (8 + png.len()) as u32;
        out.extend_from_slice(ostype);
        out.extend_from_slice(&chunk_len.to_be_bytes());
        out.extend_from_slice(png);
    }
    Ok((out, sizes))
}

fn icns_ostype_for_size(size: u32) -> Option<[u8; 4]> {
    match size {
        16 => Some(*b"icp4"),
        32 => Some(*b"icp5"),
        64 => Some(*b"icp6"),
        128 => Some(*b"ic07"),
        256 => Some(*b"ic08"),
        512 => Some(*b"ic09"),
        1024 => Some(*b"ic10"),
        _ => None,
    }
}

fn encode_rgba_png(img: &RgbaImage) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    let encoder = PngEncoder::new_with_quality(
        Cursor::new(&mut buf),
        CompressionType::Best,
        FilterType::Adaptive,
    );
    encoder
        .write_image(
            img.as_raw(),
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| Error::encode(format!("图标 PNG 帧编码失败 / Icon PNG encode failed: {e}")))?;
    Ok(buf)
}

fn render_square_icon_frame(source: &DynamicImage, target: u32, opts: &IconOptions) -> RgbaImage {
    let target = target.max(1);
    let pad_pct = opts.padding_percent.min(30) as f32 / 100.0;
    let pad_px = (target as f32 * pad_pct).round() as u32;
    let inner = target.saturating_sub(pad_px * 2).max(1);

    let mut canvas = RgbaImage::from_pixel(
        target,
        target,
        match opts.background_rgb {
            Some([r, g, b]) => Rgba([r, g, b, 255]),
            None => Rgba([0, 0, 0, 0]),
        },
    );

    let (sw, sh) = source.dimensions();
    if sw > 0 && sh > 0 {
        let fitted = match opts.fit {
            IconFitMode::Contain => source
                .resize(inner, inner, ResizeFilter::Lanczos3)
                .to_rgba8(),
            IconFitMode::Cover => source
                .resize_to_fill(inner, inner, ResizeFilter::Lanczos3)
                .to_rgba8(),
        };
        let ox = (target.saturating_sub(fitted.width())) / 2;
        let oy = (target.saturating_sub(fitted.height())) / 2;
        imageops::overlay(&mut canvas, &fitted, ox as i64, oy as i64);
    }

    let radius_pct = opts.corner_radius_percent.min(50);
    if radius_pct > 0 {
        apply_rounded_mask(&mut canvas, radius_pct);
    }
    canvas
}

/// Smooth anti-aliased rounded-rectangle alpha mask (percentage of half-side, `0..=50`).
fn apply_rounded_mask(img: &mut RgbaImage, radius_percent: u8) {
    let w = img.width() as f32;
    let h = img.height() as f32;
    let half_w = w * 0.5;
    let half_h = h * 0.5;
    let radius = half_w.min(half_h) * (radius_percent as f32 / 50.0);
    if radius <= 0.5 {
        return;
    }
    let bx = half_w - radius;
    let by = half_h - radius;

    for y in 0..img.height() {
        let py = (y as f32 + 0.5 - half_h).abs();
        for x in 0..img.width() {
            let px = (x as f32 + 0.5 - half_w).abs();
            let qx = (px - bx).max(0.0);
            let qy = (py - by).max(0.0);
            let dist = (qx * qx + qy * qy).sqrt() - radius;
            // Anti-alias across 1px edge
            if dist >= 0.5 {
                img.get_pixel_mut(x, y)[3] = 0;
            } else if dist > -0.5 {
                let coverage = (0.5 - dist).clamp(0.0, 1.0);
                let px_rgba = img.get_pixel_mut(x, y);
                px_rgba[3] = (px_rgba[3] as f32 * coverage).round() as u8;
            }
        }
    }
}

fn flatten_to_rgb(img: &DynamicImage, bg: [u8; 3]) -> image::RgbImage {
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut rgb = image::RgbImage::new(w, h);
    let [br, bg_c, bb] = [bg[0] as f32, bg[1] as f32, bg[2] as f32];
    for (x, y, px) in rgba.enumerate_pixels() {
        let a = px[3] as f32 / 255.0;
        let inv = 1.0 - a;
        let r = (px[0] as f32 * a + br * inv).round().clamp(0.0, 255.0) as u8;
        let g = (px[1] as f32 * a + bg_c * inv).round().clamp(0.0, 255.0) as u8;
        let b = (px[2] as f32 * a + bb * inv).round().clamp(0.0, 255.0) as u8;
        rgb.put_pixel(x, y, image::Rgb([r, g, b]));
    }
    rgb
}

fn apply_image_transforms(mut img: DynamicImage, opts: &RasterImageOptions) -> DynamicImage {
    // 1. Crop
    if !opts.crop.is_empty() {
        let (w, h) = img.dimensions();
        let left = opts.crop.left.min(w.saturating_sub(1));
        let top = opts.crop.top.min(h.saturating_sub(1));
        let cw = w
            .saturating_sub(left)
            .saturating_sub(opts.crop.right)
            .max(1);
        let ch = h
            .saturating_sub(top)
            .saturating_sub(opts.crop.bottom)
            .max(1);
        img = img.crop_imm(left, top, cw, ch);
    }

    // 2. Rotate & Flip
    img = match opts.rotation {
        VideoRotation::None => img,
        VideoRotation::Rotate90 => img.rotate90(),
        VideoRotation::Rotate180 => img.rotate180(),
        VideoRotation::Rotate270 => img.rotate270(),
    };
    if opts.flip_horizontal {
        img = img.fliph();
    }
    if opts.flip_vertical {
        img = img.flipv();
    }

    // 3. Resize (only for non-icon outputs; icons handle their own exact target sizes)
    if !matches!(opts.format, RasterFormat::Ico | RasterFormat::Icns) {
        let (w, h) = img.dimensions();
        let mw = opts.max_width.filter(|&v| v > 0);
        let mh = opts.max_height.filter(|&v| v > 0);
        if mw.is_some() || mh.is_some() {
            let max_w = mw.unwrap_or(u32::MAX);
            let max_h = mh.unwrap_or(u32::MAX);
            if w > max_w || h > max_h {
                img = img.resize(max_w, max_h, ResizeFilter::Lanczos3);
            }
        }
    }

    // 4. Color adjustments
    if opts.brightness.abs() > 0.005 {
        let delta = (opts.brightness.clamp(-0.5, 0.5) * 255.0).round() as i32;
        img = img.brighten(delta);
    }
    if (opts.contrast - 1.0).abs() > 0.005 {
        let c = (opts.contrast - 1.0) * 100.0;
        img = img.adjust_contrast(c);
    }
    if opts.grayscale {
        let alpha_img = img.to_rgba8();
        let mut out = alpha_img;
        for px in out.pixels_mut() {
            let luma = (0.2126 * px[0] as f32 + 0.7152 * px[1] as f32 + 0.0722 * px[2] as f32)
                .round()
                .clamp(0.0, 255.0) as u8;
            px[0] = luma;
            px[1] = luma;
            px[2] = luma;
        }
        img = DynamicImage::ImageRgba8(out);
    } else if (opts.saturation - 1.0).abs() > 0.005 {
        let sat = opts.saturation.clamp(0.0, 2.0);
        let mut out = img.to_rgba8();
        for px in out.pixels_mut() {
            let r = px[0] as f32;
            let g = px[1] as f32;
            let b = px[2] as f32;
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            px[0] = (luma + (r - luma) * sat).round().clamp(0.0, 255.0) as u8;
            px[1] = (luma + (g - luma) * sat).round().clamp(0.0, 255.0) as u8;
            px[2] = (luma + (b - luma) * sat).round().clamp(0.0, 255.0) as u8;
        }
        img = DynamicImage::ImageRgba8(out);
    }

    // 5. Sharpen
    let unsharp_sigma = match opts.sharpen {
        SharpenMode::Off => None,
        SharpenMode::Light => Some((0.8, 2)),
        SharpenMode::Medium => Some((1.2, 2)),
        SharpenMode::Strong => Some((1.8, 1)),
        SharpenMode::Adaptive => Some((1.0, 3)),
    };
    if let Some((sigma, threshold)) = unsharp_sigma {
        img = img.unsharpen(sigma, threshold);
    }

    // 6. Game / VFX texture post-ops (POT alignment, normal map Y flip / renormalize, alpha bleed, premultiply)
    if opts.texture.is_active() {
        img = DynamicImage::ImageRgba8(crate::pro_pipeline::apply_texture_ops(
            &img.to_rgba8(),
            &opts.texture,
        ));
    }

    img
}

pub(crate) fn load_and_transform_raster(
    input: &Path,
    options: &RasterImageOptions,
    cancel: &CancellationToken,
) -> Result<DynamicImage> {
    if !input.is_file() {
        return Err(
            Error::invalid_input("输入图片不存在 / Input image does not exist").with_path(input),
        );
    }
    cancel.check()?;
    let svg_target = options
        .max_width
        .into_iter()
        .chain(options.max_height)
        .max()
        .unwrap_or(1024)
        .clamp(256, 4096);
    let img = load_source_image(input, svg_target)?;
    cancel.check()?;
    Ok(apply_image_transforms(img, options))
}

pub(crate) fn load_raster_source(path: &Path) -> Result<DynamicImage> {
    load_source_image(path, 1024)
}

fn load_source_image(path: &Path, svg_target_dim: u32) -> Result<DynamicImage> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "svg" {
        return render_svg_file(path, svg_target_dim);
    }
    if ext == "icns" {
        let data = fs::read(path).map_err(|e| Error::io(e.to_string()).with_path(path))?;
        return decode_icns_largest(&data);
    }
    if ext == "dds" {
        let data = fs::read(path).map_err(|e| Error::io(e.to_string()).with_path(path))?;
        let (rgba, _) = crate::gpu_texture::decode_dds_bytes(&data)?;
        return Ok(DynamicImage::ImageRgba8(rgba));
    }
    if ext == "ktx2" {
        let data = fs::read(path).map_err(|e| Error::io(e.to_string()).with_path(path))?;
        let (rgba, _) = crate::gpu_texture::decode_ktx2_bytes(&data)?;
        return Ok(DynamicImage::ImageRgba8(rgba));
    }
    if ext == "dxt5lz4" {
        let data = fs::read(path).map_err(|e| Error::io(e.to_string()).with_path(path))?;
        let (rgba, _) = crate::gpu_texture::decode_lz4_dxt5_frame(&data, 0)?;
        return Ok(DynamicImage::ImageRgba8(rgba));
    }
    if matches!(ext.as_str(), "jxr" | "wdp" | "hdp") {
        if let Some(res) = try_external_decode(path) {
            return res;
        }
        return Err(Error::invalid_input(
            "当前平台未注册 JPEG XR (.jxr/.wdp/.hdp) 解码器 / JPEG XR decoder unavailable on this platform",
        )
        .with_path(path));
    }
    let reader = image::ImageReader::open(path)
        .map_err(|e| Error::io(e.to_string()).with_path(path))?
        .with_guessed_format()
        .map_err(|e| Error::io(e.to_string()).with_path(path))?;
    match reader.decode() {
        Ok(img) => Ok(img),
        Err(first_err) => {
            if let Some(Ok(img)) = try_external_decode(path) {
                return Ok(img);
            }
            Err(Error::invalid_input(format!(
                "图像解码失败 / Failed to decode image: {first_err}"
            ))
            .with_path(path))
        }
    }
}

fn render_svg_file(path: &Path, target_dim: u32) -> Result<DynamicImage> {
    let data = fs::read(path).map_err(|e| Error::io(e.to_string()).with_path(path))?;
    let opts = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(&data, &opts)
        .map_err(|e| Error::invalid_input(format!("SVG 解析失败 / Invalid SVG: {e}")))?;
    let sz = tree.size();
    let sw = sz.width().max(1.0);
    let sh = sz.height().max(1.0);
    let scale = (target_dim as f32 / sw.max(sh)).max(0.01);
    let pw = (sw * scale).round().clamp(1.0, 4096.0) as u32;
    let ph = (sh * scale).round().clamp(1.0, 4096.0) as u32;

    let mut pixmap = resvg::tiny_skia::Pixmap::new(pw, ph)
        .ok_or_else(|| Error::encode("SVG 画布分配失败 / Failed to allocate SVG pixmap"))?;
    let transform = resvg::tiny_skia::Transform::from_scale(pw as f32 / sw, ph as f32 / sh);
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    // Convert premultiplied RGBA from tiny-skia back to straight RGBA for `image`.
    let mut straight = vec![0u8; (pw * ph * 4) as usize];
    for (src, dst) in pixmap
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(straight.as_chunks_mut::<4>().0.iter_mut())
    {
        let a = src[3];
        if a == 0 {
            dst.copy_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            dst.copy_from_slice(src);
        } else {
            let af = a as f32 / 255.0;
            dst[0] = (src[0] as f32 / af).round().clamp(0.0, 255.0) as u8;
            dst[1] = (src[1] as f32 / af).round().clamp(0.0, 255.0) as u8;
            dst[2] = (src[2] as f32 / af).round().clamp(0.0, 255.0) as u8;
            dst[3] = a;
        }
    }
    let rgba = RgbaImage::from_raw(pw, ph, straight)
        .ok_or_else(|| Error::encode("SVG 像素缓冲构建失败 / Invalid RGBA buffer"))?;
    Ok(DynamicImage::ImageRgba8(rgba))
}

fn parse_ico_sizes(bytes: &[u8]) -> Option<Vec<u32>> {
    if bytes.len() < 6 || bytes[0..4] != [0, 0, 1, 0] {
        return None;
    }
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    if bytes.len() < 6 + count * 16 {
        return None;
    }
    let mut sizes = Vec::with_capacity(count);
    for i in 0..count {
        let off = 6 + i * 16;
        let w = if bytes[off] == 0 {
            256
        } else {
            bytes[off] as u32
        };
        sizes.push(w);
    }
    sizes.sort_unstable();
    sizes.dedup();
    Some(sizes)
}

fn parse_icns_sizes(bytes: &[u8]) -> Result<Vec<u32>> {
    if bytes.len() < 8 || &bytes[0..4] != b"icns" {
        return Err(Error::invalid_input(
            "无效的 ICNS 文件头 / Invalid ICNS header",
        ));
    }
    let mut pos = 8usize;
    let mut sizes = Vec::new();
    while pos + 8 <= bytes.len() {
        let tag = &bytes[pos..pos + 4];
        let len = u32::from_be_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        if len < 8 || pos.checked_add(len).is_none_or(|end| end > bytes.len()) {
            break;
        }
        let sz = match tag {
            b"icp4" | b"is32" => Some(16),
            b"icp5" | b"il32" | b"ic11" => Some(32),
            b"icp6" | b"ic12" => Some(64),
            b"ic07" | b"it32" => Some(128),
            b"ic08" | b"ic13" => Some(256),
            b"ic09" | b"ic14" => Some(512),
            b"ic10" => Some(1024),
            _ => None,
        };
        if let Some(s) = sz {
            sizes.push(s);
        }
        pos += len;
    }
    sizes.sort_unstable();
    sizes.dedup();
    Ok(sizes)
}

fn decode_icns_largest(bytes: &[u8]) -> Result<DynamicImage> {
    if bytes.len() < 8 || &bytes[0..4] != b"icns" {
        return Err(Error::invalid_input("无效的 ICNS 文件 / Invalid ICNS file"));
    }
    let mut pos = 8usize;
    let mut best: Option<DynamicImage> = None;
    let mut best_area = 0u64;
    while pos + 8 <= bytes.len() {
        let len = u32::from_be_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        if len < 8 || pos.checked_add(len).is_none_or(|end| end > bytes.len()) {
            break;
        }
        let payload = &bytes[pos + 8..pos + len];
        if payload.starts_with(b"\x89PNG\r\n\x1a\n")
            && let Ok(img) = image::load_from_memory_with_format(payload, ImageFormat::Png)
        {
            let area = u64::from(img.width()) * u64::from(img.height());
            if area > best_area {
                best_area = area;
                best = Some(img);
            }
        }
        pos += len;
    }
    best.ok_or_else(|| {
        Error::invalid_input("ICNS 中未找到可解码的 PNG 帧 / No PNG icon frame found in ICNS")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_rgba(w: u32, h: u32) -> DynamicImage {
        let mut img = RgbaImage::new(w, h);
        for (x, y, px) in img.enumerate_pixels_mut() {
            *px = Rgba([
                ((x * 255) / w.max(1)) as u8,
                ((y * 255) / h.max(1)) as u8,
                200,
                255,
            ]);
        }
        DynamicImage::ImageRgba8(img)
    }

    #[test]
    fn windows_ico_and_apple_icns_roundtrip_and_squircle_mask() {
        let src = sample_rgba(320, 200);
        let cancel = CancellationToken::default();

        // 1. Multi-size Windows ICO with rounded corners
        let ico_opts = IconOptions {
            sizes: vec![16, 32, 48, 256],
            fit: IconFitMode::Cover,
            corner_radius_percent: 25,
            padding_percent: 0,
            background_rgb: None,
        };
        let (ico_bytes, ico_sizes) = build_windows_ico(&src, &ico_opts, &cancel).unwrap();
        assert_eq!(ico_sizes, vec![16, 32, 48, 256]);
        assert_eq!(&ico_bytes[0..6], &[0, 0, 1, 0, 4, 0]);
        assert_eq!(parse_ico_sizes(&ico_bytes), Some(vec![16, 32, 48, 256]));
        // Must decode cleanly via standard `image` ICO decoder
        let decoded_ico =
            image::load_from_memory_with_format(&ico_bytes, ImageFormat::Ico).unwrap();
        assert!(decoded_ico.width() >= 16);

        // Verify corner pixel is transparent when corner_radius_percent > 0
        let frame = render_square_icon_frame(&src, 64, &ico_opts);
        assert_eq!(frame.get_pixel(0, 0)[3], 0);
        assert_eq!(frame.get_pixel(32, 32)[3], 255);

        // 2. Multi-size Apple ICNS
        let icns_opts = IconOptions {
            sizes: vec![16, 32, 128, 256, 512],
            fit: IconFitMode::Contain,
            corner_radius_percent: 22,
            padding_percent: 8,
            background_rgb: Some([255, 255, 255]),
        };
        let (icns_bytes, icns_sizes) = build_apple_icns(&src, &icns_opts, &cancel).unwrap();
        assert_eq!(icns_sizes, vec![16, 32, 128, 256, 512]);
        assert_eq!(&icns_bytes[0..4], b"icns");
        assert_eq!(
            parse_icns_sizes(&icns_bytes).unwrap(),
            vec![16, 32, 128, 256, 512]
        );
        let largest = decode_icns_largest(&icns_bytes).unwrap();
        assert_eq!(largest.dimensions(), (512, 512));
    }

    #[test]
    fn svg_to_ico_and_alpha_flatten_to_jpeg() {
        let dir = tempfile::tempdir().unwrap();
        let svg_path = dir.path().join("logo.svg");
        fs::write(
            &svg_path,
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128"><circle cx="64" cy="64" r="48" fill="#2563EB"/></svg>"##,
        )
        .unwrap();
        let info = probe_raster_image(&svg_path).unwrap();
        assert_eq!(info.format, "SVG");
        assert_eq!((info.width, info.height), (128, 128));

        let ico_out = dir.path().join("logo.ico");
        let cancel = CancellationToken::default();
        let res = convert_raster_image(
            &svg_path,
            &ico_out,
            &RasterImageOptions {
                format: RasterFormat::Ico,
                icon: IconOptions {
                    sizes: vec![16, 32, 64],
                    ..Default::default()
                },
                ..Default::default()
            },
            &cancel,
            &|_| {},
        )
        .unwrap();
        assert_eq!(res.sizes_written, vec![16, 32, 64]);
        assert!(res.bytes > 100);

        // Flatten transparent SVG onto white JPEG background (corner must be near white, not black!)
        let jpg_out = dir.path().join("logo.jpg");
        convert_raster_image(
            &svg_path,
            &jpg_out,
            &RasterImageOptions {
                format: RasterFormat::Jpeg,
                quality: 95,
                max_width: Some(128),
                max_height: Some(128),
                background_rgb: Some([255, 255, 255]),
                ..Default::default()
            },
            &cancel,
            &|_| {},
        )
        .unwrap();
        let decoded = image::open(&jpg_out).unwrap().to_rgb8();
        let corner = decoded.get_pixel(2, 2);
        assert!(corner[0] > 240 && corner[1] > 240 && corner[2] > 240);
    }
}
