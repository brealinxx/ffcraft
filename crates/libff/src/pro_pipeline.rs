//! Pure-Rust professional media & game-dev pipeline primitives (`unsafe_code = forbid`):
//! - RGB + Alpha Split video frame transforms (Left-Color/Right-Alpha, Top/Bottom, and Restore)
//! - Game texture processing (POT alignment, DirectX<->OpenGL normal Y-flip, normal renormalize,
//!   premultiplied/unpremultiplied alpha, alpha edge dilation)
//! - PBR channel packing (ORM / RMA / MaskMap) & channel unpacking
//! - Automated Media & Texture Quality Control (`evaluate_media_qc`)

use std::{
    fs,
    path::{Path, PathBuf},
};

use image::{DynamicImage, GenericImageView, ImageBuffer, Rgba, RgbaImage, imageops::FilterType};
use serde::{Deserialize, Serialize};

use crate::{
    Error, MetadataReport, ProbeReport, Result,
    icons::{RasterFormat, RasterImageOptions, convert_raster_image, load_raster_source},
    task::CancellationToken,
};

/// Alpha channel encoding/decoding workflow for VFX, live-stream gifts, and game engines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlphaSplitMode {
    /// Standard video encoding (no alpha split or special alpha container handling).
    #[default]
    None,
    /// Pack transparent video as 2W x H (left half RGB, right half grayscale Alpha) for mobile/GPU H.264/HEVC.
    LeftColorRightAlpha,
    /// Pack transparent video as W x 2H (top half RGB, bottom half grayscale Alpha).
    TopColorBottomAlpha,
    /// Restore a 2W x H Left-Color/Right-Alpha video back to true RGBA (W x H) for WebM VP9 / PNG.
    RestoreLeftColorRightAlpha,
    /// Restore a W x 2H Top-Color/Bottom-Alpha video back to true RGBA (W x H) for WebM VP9 / PNG.
    RestoreTopColorBottomAlpha,
    /// Preserve true alpha directly into VP9 (`yuva420p` WebM) or PNG without splitting.
    PreserveAlphaVp9,
}

impl AlphaSplitMode {
    pub fn is_active(self) -> bool {
        self != Self::None
    }

    pub fn requires_rgba_transform(self) -> bool {
        matches!(
            self,
            Self::LeftColorRightAlpha
                | Self::TopColorBottomAlpha
                | Self::RestoreLeftColorRightAlpha
                | Self::RestoreTopColorBottomAlpha
        )
    }

    pub fn outputs_true_alpha(self) -> bool {
        matches!(
            self,
            Self::RestoreLeftColorRightAlpha
                | Self::RestoreTopColorBottomAlpha
                | Self::PreserveAlphaVp9
        )
    }

    /// Compute encoded output dimensions `(out_w, out_h)` from pre-split frame dimensions.
    pub fn output_dimensions(self, width: u32, height: u32) -> (u32, u32) {
        let even = |v: u32| (v & !1).max(2);
        match self {
            Self::LeftColorRightAlpha => (even(width.saturating_mul(2)), even(height)),
            Self::TopColorBottomAlpha => (even(width), even(height.saturating_mul(2))),
            Self::RestoreLeftColorRightAlpha => (even((width / 2).max(2)), even(height)),
            Self::RestoreTopColorBottomAlpha => (even(width), even((height / 2).max(2))),
            Self::None | Self::PreserveAlphaVp9 => (width.max(2), height.max(2)),
        }
    }
}

/// Transform a tightly packed `RGBA8` frame (`width * height * 4` bytes) according to `mode`.
/// Returns `(out_rgba, out_width, out_height)`.
pub fn transform_alpha_split_rgba(
    src: &[u8],
    width: u32,
    height: u32,
    mode: AlphaSplitMode,
) -> (Vec<u8>, u32, u32) {
    let w = width as usize;
    let h = height as usize;
    if src.len() < w * h * 4 || !mode.requires_rgba_transform() {
        return (src.to_vec(), width, height);
    }
    match mode {
        AlphaSplitMode::LeftColorRightAlpha => {
            let out_w = w * 2;
            let mut out = vec![255u8; out_w * h * 4];
            for y in 0..h {
                let src_row = &src[y * w * 4..(y + 1) * w * 4];
                let dst_row = &mut out[y * out_w * 4..(y + 1) * out_w * 4];
                for x in 0..w {
                    let sp = x * 4;
                    let r = src_row[sp];
                    let g = src_row[sp + 1];
                    let b = src_row[sp + 2];
                    let a = src_row[sp + 3];
                    // Left half: RGB (opaque)
                    let lp = x * 4;
                    dst_row[lp] = r;
                    dst_row[lp + 1] = g;
                    dst_row[lp + 2] = b;
                    dst_row[lp + 3] = 255;
                    // Right half: Alpha grayscale
                    let rp = (w + x) * 4;
                    dst_row[rp] = a;
                    dst_row[rp + 1] = a;
                    dst_row[rp + 2] = a;
                    dst_row[rp + 3] = 255;
                }
            }
            (out, (width * 2), height)
        }
        AlphaSplitMode::TopColorBottomAlpha => {
            let out_h = h * 2;
            let mut out = vec![255u8; w * out_h * 4];
            for y in 0..h {
                let src_row = &src[y * w * 4..(y + 1) * w * 4];
                let top_dst = &mut out[y * w * 4..(y + 1) * w * 4];
                for x in 0..w {
                    let p = x * 4;
                    top_dst[p] = src_row[p];
                    top_dst[p + 1] = src_row[p + 1];
                    top_dst[p + 2] = src_row[p + 2];
                    top_dst[p + 3] = 255;
                }
                let bot_dst = &mut out[(h + y) * w * 4..(h + y + 1) * w * 4];
                for x in 0..w {
                    let p = x * 4;
                    let a = src_row[p + 3];
                    bot_dst[p] = a;
                    bot_dst[p + 1] = a;
                    bot_dst[p + 2] = a;
                    bot_dst[p + 3] = 255;
                }
            }
            (out, width, height * 2)
        }
        AlphaSplitMode::RestoreLeftColorRightAlpha => {
            let half_w = (w / 2).max(1);
            let mut out = vec![0u8; half_w * h * 4];
            for y in 0..h {
                let src_row = &src[y * w * 4..(y + 1) * w * 4];
                let dst_row = &mut out[y * half_w * 4..(y + 1) * half_w * 4];
                for x in 0..half_w {
                    let lp = x * 4;
                    let rp = (half_w + x).min(w - 1) * 4;
                    let a = ((u16::from(src_row[rp])
                        + u16::from(src_row[rp + 1])
                        + u16::from(src_row[rp + 2]))
                        / 3) as u8;
                    dst_row[lp] = src_row[lp];
                    dst_row[lp + 1] = src_row[lp + 1];
                    dst_row[lp + 2] = src_row[lp + 2];
                    dst_row[lp + 3] = a;
                }
            }
            (out, half_w as u32, height)
        }
        AlphaSplitMode::RestoreTopColorBottomAlpha => {
            let half_h = (h / 2).max(1);
            let mut out = vec![0u8; w * half_h * 4];
            for y in 0..half_h {
                let top_row = &src[y * w * 4..(y + 1) * w * 4];
                let bot_y = (half_h + y).min(h - 1);
                let bot_row = &src[bot_y * w * 4..(bot_y + 1) * w * 4];
                let dst_row = &mut out[y * w * 4..(y + 1) * w * 4];
                for x in 0..w {
                    let p = x * 4;
                    let a = ((u16::from(bot_row[p])
                        + u16::from(bot_row[p + 1])
                        + u16::from(bot_row[p + 2]))
                        / 3) as u8;
                    dst_row[p] = top_row[p];
                    dst_row[p + 1] = top_row[p + 1];
                    dst_row[p + 2] = top_row[p + 2];
                    dst_row[p + 3] = a;
                }
            }
            (out, width, half_h as u32)
        }
        AlphaSplitMode::None | AlphaSplitMode::PreserveAlphaVp9 => (src.to_vec(), width, height),
    }
}

/// Power-of-two (POT) alignment strategy for GPU textures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PotAlignMode {
    #[default]
    None,
    /// Round each dimension to the nearest power of two.
    Nearest,
    /// Round each dimension up to the next power of two.
    Ceil,
    /// Round each dimension down to the previous power of two.
    Floor,
}

impl PotAlignMode {
    pub fn align(self, dim: u32, max_dim: u32) -> u32 {
        let clamped = if max_dim > 0 { dim.min(max_dim) } else { dim }.max(1);
        let aligned = match self {
            Self::None => clamped,
            Self::Ceil => clamped.next_power_of_two(),
            Self::Floor => prev_power_of_two(clamped),
            Self::Nearest => {
                let lo = prev_power_of_two(clamped);
                let hi = clamped.next_power_of_two();
                if hi.saturating_sub(clamped) < clamped.saturating_sub(lo) {
                    hi
                } else {
                    lo
                }
            }
        };
        let cap = if max_dim > 0 {
            prev_power_of_two(max_dim.max(1))
        } else {
            16384
        };
        aligned.min(cap).max(1)
    }
}

fn prev_power_of_two(v: u32) -> u32 {
    if v <= 1 {
        return 1;
    }
    1u32 << (31 - v.leading_zeros())
}

pub fn is_power_of_two(v: u32) -> bool {
    v > 0 && (v & (v - 1)) == 0
}

/// Game / TA texture pre-processing options (pure Rust, lossless RGBA stage).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextureProcessOptions {
    pub pot_align: PotAlignMode,
    /// Optional cap on texture width/height (e.g. 512, 1024, 2048, 4096; 0 = unlimited).
    pub max_dimension: u32,
    /// Flip green channel (`G = 255 - G`) to convert DirectX <-> OpenGL normal maps.
    pub flip_normal_y: bool,
    /// Re-normalize tangent-space normal vectors `(R, G, B)` to unit length with `Z >= 0`.
    pub renormalize_normal: bool,
    /// Convert straight alpha to premultiplied alpha (`RGB *= A / 255`).
    pub premultiply_alpha: bool,
    /// Convert premultiplied alpha back to straight alpha (`RGB /= A / 255`).
    pub unpremultiply_alpha: bool,
    /// Dilate opaque edge RGB colors into transparent pixels (`0..=16` iterations) to prevent dark halos.
    pub alpha_dilation_px: u8,
}

impl TextureProcessOptions {
    pub fn is_active(&self) -> bool {
        self.pot_align != PotAlignMode::None
            || self.max_dimension > 0
            || self.flip_normal_y
            || self.renormalize_normal
            || self.premultiply_alpha
            || self.unpremultiply_alpha
            || self.alpha_dilation_px > 0
    }
}

/// Apply game texture operations in-memory to an `RgbaImage`.
pub fn apply_texture_ops(img: &RgbaImage, opts: &TextureProcessOptions) -> RgbaImage {
    let mut work = img.clone();
    let (w, h) = work.dimensions();

    // 1. Optional POT alignment or max dimension resize
    let target_w = if opts.pot_align != PotAlignMode::None {
        opts.pot_align.align(w, opts.max_dimension)
    } else if opts.max_dimension > 0 && w.max(h) > opts.max_dimension {
        let scale = opts.max_dimension as f64 / w.max(h) as f64;
        ((w as f64 * scale).round() as u32).max(1)
    } else {
        w
    };
    let target_h = if opts.pot_align != PotAlignMode::None {
        opts.pot_align.align(h, opts.max_dimension)
    } else if opts.max_dimension > 0 && w.max(h) > opts.max_dimension {
        let scale = opts.max_dimension as f64 / w.max(h) as f64;
        ((h as f64 * scale).round() as u32).max(1)
    } else {
        h
    };
    if target_w != w || target_h != h {
        work = image::imageops::resize(&work, target_w, target_h, FilterType::Lanczos3);
    }

    // 2. Normal map Y-flip (DirectX <-> OpenGL)
    if opts.flip_normal_y {
        for p in work.pixels_mut() {
            p[1] = 255u8.saturating_sub(p[1]);
        }
    }

    // 3. Normal vector renormalization
    if opts.renormalize_normal {
        for p in work.pixels_mut() {
            let nx = (f32::from(p[0]) / 255.0) * 2.0 - 1.0;
            let ny = (f32::from(p[1]) / 255.0) * 2.0 - 1.0;
            let nz = ((f32::from(p[2]) / 255.0) * 2.0 - 1.0).max(0.0);
            let len = (nx * nx + ny * ny + nz * nz).sqrt();
            if len > 1e-5 {
                let ux = ((nx / len) * 0.5 + 0.5).clamp(0.0, 1.0);
                let uy = ((ny / len) * 0.5 + 0.5).clamp(0.0, 1.0);
                let uz = ((nz / len) * 0.5 + 0.5).clamp(0.0, 1.0);
                p[0] = (ux * 255.0).round() as u8;
                p[1] = (uy * 255.0).round() as u8;
                p[2] = (uz * 255.0).round() as u8;
            } else {
                p[0] = 128;
                p[1] = 128;
                p[2] = 255;
            }
        }
    }

    // 4. Alpha dilation (bleed opaque RGB outward into alpha==0 neighbors before premultiply)
    if opts.alpha_dilation_px > 0 {
        dilate_transparent_edges(&mut work, opts.alpha_dilation_px.min(16));
    }

    // 5. Premultiply or unpremultiply alpha
    if opts.premultiply_alpha && !opts.unpremultiply_alpha {
        for p in work.pixels_mut() {
            let a = u16::from(p[3]);
            p[0] = ((u16::from(p[0]) * a + 127) / 255) as u8;
            p[1] = ((u16::from(p[1]) * a + 127) / 255) as u8;
            p[2] = ((u16::from(p[2]) * a + 127) / 255) as u8;
        }
    } else if opts.unpremultiply_alpha {
        for p in work.pixels_mut() {
            let a = u16::from(p[3]);
            if let Some(r) = (u16::from(p[0]) * 255 + a / 2).checked_div(a) {
                p[0] = r.min(255) as u8;
                p[1] = ((u16::from(p[1]) * 255 + a / 2) / a).min(255) as u8;
                p[2] = ((u16::from(p[2]) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }

    work
}

/// Iteratively bleed RGB from opaque pixels into adjacent zero-alpha pixels while keeping alpha=0.
fn dilate_transparent_edges(img: &mut RgbaImage, iterations: u8) {
    let (w, h) = img.dimensions();
    if w < 2 || h < 2 || iterations == 0 {
        return;
    }
    let len = (w * h) as usize;
    let mut valid: Vec<bool> = img.pixels().map(|p| p[3] > 0).collect();
    let mut colors: Vec<[u8; 3]> = img.pixels().map(|p| [p[0], p[1], p[2]]).collect();

    let mut next_valid = valid.clone();
    let mut next_colors = colors.clone();
    const OFFSETS: [(i32, i32); 8] = [
        (-1, -1),
        (0, -1),
        (1, -1),
        (-1, 0),
        (1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
    ];

    for _ in 0..iterations {
        let mut changed = false;
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let idx = (y as u32 * w + x as u32) as usize;
                if valid[idx] {
                    continue;
                }
                let mut sum_r = 0u32;
                let mut sum_g = 0u32;
                let mut sum_b = 0u32;
                let mut count = 0u32;
                for (dx, dy) in OFFSETS {
                    let nx = x + dx;
                    let ny = y + dy;
                    if nx >= 0 && ny >= 0 && nx < w as i32 && ny < h as i32 {
                        let nidx = (ny as u32 * w + nx as u32) as usize;
                        if valid[nidx] {
                            let c = colors[nidx];
                            sum_r += u32::from(c[0]);
                            sum_g += u32::from(c[1]);
                            sum_b += u32::from(c[2]);
                            count += 1;
                        }
                    }
                }
                if let Some(avg_r) = sum_r.checked_div(count) {
                    next_colors[idx] = [
                        avg_r as u8,
                        sum_g.checked_div(count).unwrap_or(0) as u8,
                        sum_b.checked_div(count).unwrap_or(0) as u8,
                    ];
                    next_valid[idx] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
        valid.copy_from_slice(&next_valid);
        colors.copy_from_slice(&next_colors);
    }

    for i in 0..len {
        let px = img.get_pixel_mut((i as u32) % w, (i as u32) / w);
        if px[3] == 0 && valid[i] {
            px[0] = colors[i][0];
            px[1] = colors[i][1];
            px[2] = colors[i][2];
        }
    }
}

/// Process a single texture file through `TextureProcessOptions` and save atomically in `format`.
pub fn process_texture_file(
    input: &Path,
    output: &Path,
    format: RasterFormat,
    texture: &TextureProcessOptions,
    quality: u8,
    cancel: &CancellationToken,
) -> Result<TextureProcessResult> {
    cancel.check()?;
    let raster_opts = RasterImageOptions {
        format,
        quality,
        texture: texture.clone(),
        ..RasterImageOptions::default()
    };
    let res = convert_raster_image(input, output, &raster_opts, cancel, &|_| {})?;
    Ok(TextureProcessResult {
        output: PathBuf::from(res.output),
        bytes: res.bytes,
        width: res.width,
        height: res.height,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TextureProcessResult {
    pub output: PathBuf,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
}

/// Source channel specification for PBR channel packing (e.g. ORM, RMA, Unity MaskMap).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChannelInput {
    pub path: Option<PathBuf>,
    /// Which channel to sample from the source (`0=R, 1=G, 2=B, 3=A, 4=Luminance`).
    #[serde(default = "default_luma_channel")]
    pub source_channel: u8,
    /// Constant value (`0..=255`) used when `path` is `None`.
    #[serde(default = "default_fill_255")]
    pub default_value: u8,
    /// Invert sampled value (`255 - v`), e.g. Roughness <-> Smoothness.
    #[serde(default)]
    pub invert: bool,
}

fn default_luma_channel() -> u8 {
    4
}
fn default_fill_255() -> u8 {
    255
}

impl Default for ChannelInput {
    fn default() -> Self {
        Self {
            path: None,
            source_channel: 4,
            default_value: 255,
            invert: false,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PbrPackOptions {
    pub r: ChannelInput,
    pub g: ChannelInput,
    pub b: ChannelInput,
    pub a: ChannelInput,
    #[serde(default)]
    pub texture: TextureProcessOptions,
    #[serde(default = "default_quality_92")]
    pub quality: u8,
}

fn default_quality_92() -> u8 {
    92
}

fn sample_channel(img: &RgbaImage, x: u32, y: u32, ch: u8) -> u8 {
    let p = img.get_pixel(x, y);
    match ch {
        0 => p[0],
        1 => p[1],
        2 => p[2],
        3 => p[3],
        _ => ((u16::from(p[0]) * 77 + u16::from(p[1]) * 150 + u16::from(p[2]) * 29) >> 8) as u8,
    }
}

/// Pack up to 4 grayscale/color textures into a single RGBA PBR texture (e.g. ORM: R=AO, G=Roughness, B=Metallic).
pub fn pack_pbr_channels(
    output: &Path,
    format: RasterFormat,
    opts: &PbrPackOptions,
    cancel: &CancellationToken,
) -> Result<TextureProcessResult> {
    if cancel.is_cancelled() {
        return Err(Error::cancelled());
    }
    if output.exists() {
        return Err(
            Error::invalid_input("输出文件已存在 / Output already exists").with_path(output),
        );
    }
    let input_paths: Vec<&Path> = [&opts.r, &opts.g, &opts.b, &opts.a]
        .into_iter()
        .filter_map(|spec| spec.path.as_deref())
        .filter(|p| !p.as_os_str().is_empty())
        .collect();
    crate::icons::ensure_distinct_output(output, &input_paths)?;
    let load_opt = |spec: &ChannelInput| -> Result<Option<RgbaImage>> {
        match spec.path.as_deref() {
            Some(p) if !p.as_os_str().is_empty() => Ok(Some(load_raster_source(p)?.to_rgba8())),
            _ => Ok(None),
        }
    };
    let imgs = [
        load_opt(&opts.r)?,
        load_opt(&opts.g)?,
        load_opt(&opts.b)?,
        load_opt(&opts.a)?,
    ];
    let (base_w, base_h) = imgs
        .iter()
        .flatten()
        .map(|i| i.dimensions())
        .max_by_key(|&(w, h)| u64::from(w) * u64::from(h))
        .ok_or_else(|| {
            Error::invalid_input("至少提供一个通道输入图片 / Provide at least one channel image")
        })?;

    let resized: [Option<RgbaImage>; 4] = imgs.map(|opt| {
        opt.map(|im| {
            if im.dimensions() == (base_w, base_h) {
                im
            } else {
                image::imageops::resize(&im, base_w, base_h, FilterType::Lanczos3)
            }
        })
    });
    let specs = [&opts.r, &opts.g, &opts.b, &opts.a];
    let mut packed: RgbaImage = ImageBuffer::new(base_w, base_h);
    for y in 0..base_h {
        if y % 128 == 0 && cancel.is_cancelled() {
            return Err(Error::cancelled());
        }
        for x in 0..base_w {
            let mut px = [0u8; 4];
            for ch in 0..4 {
                let raw = match &resized[ch] {
                    Some(im) => sample_channel(im, x, y, specs[ch].source_channel),
                    None => specs[ch].default_value,
                };
                px[ch] = if specs[ch].invert {
                    255u8.saturating_sub(raw)
                } else {
                    raw
                };
            }
            packed.put_pixel(x, y, Rgba(px));
        }
    }

    let final_img = apply_texture_ops(&packed, &opts.texture);
    let (out_w, out_h) = final_img.dimensions();
    let parent = output.parent().ok_or_else(|| {
        Error::invalid_input(format!(
            "无效输出路径 / Invalid output path: {}",
            output.display()
        ))
    })?;
    fs::create_dir_all(parent).map_err(|e| Error::io(format!("创建输出目录失败: {e}")))?;

    let tmp_in = tempfile::Builder::new()
        .prefix(".ffcraft-pbr-")
        .suffix(".png")
        .tempfile_in(parent)
        .map_err(|e| Error::io(format!("创建 PBR 临时文件失败: {e}")))?;
    DynamicImage::ImageRgba8(final_img)
        .save_with_format(tmp_in.path(), image::ImageFormat::Png)
        .map_err(|e| Error::encode(format!("写入 PBR 临时图像失败: {e}")))?;

    let res = convert_raster_image(
        tmp_in.path(),
        output,
        &RasterImageOptions {
            format,
            quality: opts.quality,
            ..RasterImageOptions::default()
        },
        cancel,
        &|_| {},
    )?;
    Ok(TextureProcessResult {
        output: PathBuf::from(res.output),
        bytes: res.bytes,
        width: out_w,
        height: out_h,
    })
}

/// Unpack an RGBA texture into 4 grayscale PNG files (`<stem>_R.png`, `_G.png`, `_B.png`, `_A.png`).
pub fn unpack_pbr_channels(
    input: &Path,
    output_dir: &Path,
    cancel: &CancellationToken,
) -> Result<Vec<PathBuf>> {
    if cancel.is_cancelled() {
        return Err(Error::cancelled());
    }
    fs::create_dir_all(output_dir).map_err(|e| Error::io(format!("创建输出目录失败: {e}")))?;
    let rgba = load_raster_source(input)?.to_rgba8();
    let (w, h) = rgba.dimensions();
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("texture");

    let mut outputs = Vec::with_capacity(4);
    for (idx, suffix) in ["R", "G", "B", "A"].iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(Error::cancelled());
        }
        let target = output_dir.join(format!("{stem}_{suffix}.png"));
        if target.exists() {
            return Err(Error::invalid_input(format!(
                "目标文件已存在，拒绝覆盖 / Output exists: {}",
                target.display()
            )));
        }
        let mut gray = image::GrayImage::new(w, h);
        for (x, y, p) in rgba.enumerate_pixels() {
            gray.put_pixel(x, y, image::Luma([p[idx]]));
        }
        let tmp = tempfile::Builder::new()
            .prefix(".ffcraft-ch-")
            .suffix(".png")
            .tempfile_in(output_dir)
            .map_err(|e| Error::io(format!("创建通道临时文件失败: {e}")))?;
        DynamicImage::ImageLuma8(gray)
            .save_with_format(tmp.path(), image::ImageFormat::Png)
            .map_err(|e| Error::encode(format!("保存通道图像失败: {e}")))?;
        tmp.persist_noclobber(&target)
            .map_err(|e| Error::invalid_input(format!("无法提交通道输出: {}", e.error)))?;
        outputs.push(target);
    }
    Ok(outputs)
}

/// Professional Quality Control profiles for automated media & asset audits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QcProfile {
    #[default]
    General,
    UnityMobile,
    UnrealGame,
    BroadcastWeb,
    Podcast,
    PrivacyClean,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QcSeverity {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QcIssue {
    pub code: String,
    pub severity: QcSeverity,
    pub message_zh: String,
    pub message_en: String,
    pub recommendation_zh: String,
    pub recommendation_en: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QcReport {
    pub path: PathBuf,
    pub profile: QcProfile,
    pub passed: bool,
    pub width: u32,
    pub height: u32,
    pub duration_seconds: f64,
    pub bytes: u64,
    pub is_image: bool,
    pub issues: Vec<QcIssue>,
}

/// Evaluate a media or texture file against a professional QC profile using probe & metadata reports.
pub fn evaluate_media_qc(
    path: &Path,
    profile: QcProfile,
    probe: Option<&ProbeReport>,
    metadata: Option<&MetadataReport>,
    audio_peak_db: Option<f32>,
    audio_rms_db: Option<f32>,
) -> QcReport {
    let mut issues = Vec::new();
    let bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_image = matches!(
        ext.as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "jfif"
            | "webp"
            | "tga"
            | "qoi"
            | "bmp"
            | "tiff"
            | "tif"
            | "avif"
            | "heic"
            | "heif"
            | "jxr"
            | "wdp"
            | "hdp"
            | "jxl"
            | "jp2"
            | "j2k"
            | "exr"
            | "hdr"
            | "psd"
            | "apng"
            | "dds"
            | "ktx2"
            | "dxt5lz4"
            | "ico"
            | "cur"
            | "icns"
            | "svg"
    );

    let (mut width, mut height, mut duration) = (0u32, 0u32, 0.0f64);
    let mut fps = 0.0f64;
    let mut vfr_suspect = false;

    if let Some(p) = probe {
        duration = p.duration_seconds.unwrap_or(0.0);
        if let Some(v) = p
            .streams
            .iter()
            .find(|s| s.kind == crate::MediaStreamKind::Video && !s.attached_picture)
        {
            width = v.width.unwrap_or(0);
            height = v.height.unwrap_or(0);
            fps = v.frame_rate.unwrap_or(0.0);
            // Detect likely VFR / non-standard recording frame rate (e.g. 29.43 fps or 58.12 fps).
            if !is_image && fps > 1.0 {
                let nearest = [23.976, 24.0, 25.0, 29.97, 30.0, 50.0, 59.94, 60.0, 120.0]
                    .iter()
                    .copied()
                    .min_by(|a, b| (a - fps).abs().total_cmp(&(b - fps).abs()))
                    .unwrap_or(30.0);
                if (fps - nearest).abs() > 0.35 {
                    vfr_suspect = true;
                }
            }
        }
    } else if is_image && let Ok(im) = load_raster_source(path) {
        (width, height) = im.dimensions();
    }

    // 1. Game texture checks (POT + max dimension)
    if is_image && matches!(profile, QcProfile::UnityMobile | QcProfile::UnrealGame) {
        if width > 0 && height > 0 && (!is_power_of_two(width) || !is_power_of_two(height)) {
            issues.push(QcIssue {
                code: "non_pot_texture".into(),
                severity: QcSeverity::Error,
                message_zh: format!("贴图尺寸 {width}×{height} 不是 2 的幂次（NPOT），会影响 Mipmap 与 GPU 块压缩"),
                message_en: format!("Texture dimensions {width}x{height} are not power-of-two (NPOT), breaking GPU block compression / mipmaps"),
                recommendation_zh: "启用 POT 对齐（如 Nearest/Ceil）并导出 DDS/KTX2 或 TGA/PNG".into(),
                recommendation_en: "Apply POT alignment (Nearest/Ceil) via texture_process".into(),
            });
        }
        let limit = if profile == QcProfile::UnityMobile {
            2048
        } else {
            4096
        };
        if width > limit || height > limit {
            issues.push(QcIssue {
                code: "texture_oversized".into(),
                severity: QcSeverity::Warning,
                message_zh: format!("贴图尺寸 {width}×{height} 超过目标上限 {limit}px"),
                message_en: format!("Texture {width}x{height} exceeds target cap of {limit}px"),
                recommendation_zh: format!("设置纹理最大边上限 max_dimension={limit}"),
                recommendation_en: format!("Cap texture with max_dimension={limit}"),
            });
        }
    }

    // 2. Video editing / broadcast checks (VFR, odd dimensions)
    if !is_image && width > 0 && height > 0 {
        if width % 2 != 0 || height % 2 != 0 {
            issues.push(QcIssue {
                code: "odd_video_dimensions".into(),
                severity: QcSeverity::Error,
                message_zh: format!("视频宽高 {width}×{height} 包含奇数，H.264/HEVC YUV420 硬解会失败"),
                message_en: format!("Video dimensions {width}x{height} are odd; YUV420 hardware decoders require even dimensions"),
                recommendation_zh: "通过 FFCraft 转码自动偶数对齐".into(),
                recommendation_en: "Transcode through FFCraft to align to even dimensions".into(),
            });
        }
        if vfr_suspect && matches!(profile, QcProfile::BroadcastWeb | QcProfile::General) {
            issues.push(QcIssue {
                code: "vfr_frame_rate_risk".into(),
                severity: QcSeverity::Warning,
                message_zh: format!("检测到非常规/疑似可变帧率（{fps:.2} fps），导入剪辑软件可能导致音画不同步"),
                message_en: format!("Non-standard / likely VFR frame rate ({fps:.2} fps) may cause A/V drift in NLEs"),
                recommendation_zh: "开启「强制恒定帧率 (VFR → CFR)」导出 30/60 fps".into(),
                recommendation_en: "Enable VFR -> CFR conversion at 30 or 60 fps".into(),
            });
        }
    }

    // 3. Audio loudness / clipping checks
    if let Some(peak) = audio_peak_db
        && peak > -0.3
    {
        issues.push(QcIssue {
            code: "audio_clipping".into(),
            severity: QcSeverity::Error,
            message_zh: format!("音频峰值达到 {peak:.1} dBFS，存在削波失真风险"),
            message_en: format!("Audio peak hits {peak:.1} dBFS (clipping risk)"),
            recommendation_zh: "开启 EBU R128 响度均衡（audio_normalize=true）并启用动态压缩"
                .into(),
            recommendation_en: "Enable EBU R128 loudness normalization and dynamics compressor"
                .into(),
        });
    }
    if let Some(rms) = audio_rms_db
        && matches!(profile, QcProfile::BroadcastWeb | QcProfile::Podcast)
        && (rms < -28.0 || rms > -9.0)
    {
        issues.push(QcIssue {
            code: "audio_loudness_out_of_range".into(),
            severity: QcSeverity::Warning,
            message_zh: format!("音频平均响度估算为 {rms:.1} dBFS，偏离流媒体/播客推荐区间"),
            message_en: format!(
                "Audio RMS ({rms:.1} dBFS) falls outside recommended streaming/podcast range"
            ),
            recommendation_zh: "开启响度均衡（Loudnorm）统一听感".into(),
            recommendation_en: "Enable Loudnorm to standardize perceived loudness".into(),
        });
    }

    // 4. Privacy / metadata checks
    if let Some(meta) = metadata {
        if meta.has_gps {
            issues.push(QcIssue {
                code: "gps_privacy_leak".into(),
                severity: if profile == QcProfile::PrivacyClean {
                    QcSeverity::Error
                } else {
                    QcSeverity::Warning
                },
                message_zh: "文件包含精确 GPS 地理位置元数据，外发存在隐私泄露风险".into(),
                message_en: "File contains GPS coordinates metadata (privacy leak risk)".into(),
                recommendation_zh: "使用 FFCraft 隐私脱敏或开启 clear_metadata 清除敏感标签".into(),
                recommendation_en: "Scrub GPS/EXIF metadata via FFCraft privacy scrubber".into(),
            });
        } else if meta.sensitive_count > 0 && profile == QcProfile::PrivacyClean {
            issues.push(QcIssue {
                code: "sensitive_metadata_present".into(),
                severity: QcSeverity::Warning,
                message_zh: format!(
                    "检测到 {} 项敏感元数据（设备/作者/时间等）",
                    meta.sensitive_count
                ),
                message_en: format!(
                    "{} sensitive metadata tags detected (camera/author/timestamps)",
                    meta.sensitive_count
                ),
                recommendation_zh: "一键清除元数据后交付".into(),
                recommendation_en: "Strip sensitive metadata before delivery".into(),
            });
        }
    }

    let passed = !issues.iter().any(|i| i.severity == QcSeverity::Error);
    QcReport {
        path: path.to_path_buf(),
        profile,
        passed,
        width,
        height,
        duration_seconds: duration,
        bytes,
        is_image,
        issues,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_split_left_right_roundtrip_preserves_rgb_and_alpha() {
        // 2x2 RGBA test frame with distinct RGB and alpha values
        let src = vec![
            10, 20, 30, 0, // (0,0) transparent
            40, 50, 60, 128, // (1,0) semi-transparent
            70, 80, 90, 255, // (0,1) opaque
            100, 110, 120, 64, // (1,1)
        ];
        let (split, sw, sh) =
            transform_alpha_split_rgba(&src, 2, 2, AlphaSplitMode::LeftColorRightAlpha);
        assert_eq!((sw, sh), (4, 2));
        // Right half pixel (x=2, y=0) holds alpha=0 as grayscale; (x=3, y=0) holds alpha=128
        assert_eq!(&split[8..12], &[0, 0, 0, 255]);
        assert_eq!(&split[12..16], &[128, 128, 128, 255]);

        let (restored, rw, rh) =
            transform_alpha_split_rgba(&split, sw, sh, AlphaSplitMode::RestoreLeftColorRightAlpha);
        assert_eq!((rw, rh), (2, 2));
        assert_eq!(restored, src);
    }

    #[test]
    fn texture_ops_pot_normal_y_flip_and_dilation() {
        let mut img: RgbaImage = ImageBuffer::from_pixel(3, 3, Rgba([0, 0, 0, 0]));
        img.put_pixel(1, 1, Rgba([128, 200, 255, 255]));
        let out = apply_texture_ops(
            &img,
            &TextureProcessOptions {
                pot_align: PotAlignMode::None,
                max_dimension: 0,
                flip_normal_y: true,
                renormalize_normal: false,
                premultiply_alpha: false,
                unpremultiply_alpha: false,
                alpha_dilation_px: 1,
            },
        );
        // Center pixel G flipped: 255 - 200 = 55
        assert_eq!(out.get_pixel(1, 1), &Rgba([128, 55, 255, 255]));
        // Neighboring transparent pixel received dilated RGB while keeping alpha == 0
        assert_eq!(out.get_pixel(0, 0), &Rgba([128, 55, 255, 0]));

        assert_eq!(PotAlignMode::Nearest.align(600, 2048), 512);
        assert_eq!(PotAlignMode::Ceil.align(600, 2048), 1024);
        assert_eq!(PotAlignMode::Floor.align(600, 2048), 512);
    }

    #[test]
    fn pbr_channel_pack_and_unpack_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let ao_path = dir.path().join("ao.png");
        let rough_path = dir.path().join("rough.png");
        let metal_path = dir.path().join("metal.png");
        ImageBuffer::from_pixel(4, 4, Rgba([200u8, 200, 200, 255]))
            .save(&ao_path)
            .unwrap();
        ImageBuffer::from_pixel(4, 4, Rgba([100u8, 100, 100, 255]))
            .save(&rough_path)
            .unwrap();
        ImageBuffer::from_pixel(4, 4, Rgba([50u8, 50, 50, 255]))
            .save(&metal_path)
            .unwrap();

        let orm_path = dir.path().join("orm.png");
        let res = pack_pbr_channels(
            &orm_path,
            RasterFormat::Png,
            &PbrPackOptions {
                r: ChannelInput {
                    path: Some(ao_path),
                    ..Default::default()
                },
                g: ChannelInput {
                    path: Some(rough_path),
                    ..Default::default()
                },
                b: ChannelInput {
                    path: Some(metal_path),
                    ..Default::default()
                },
                a: ChannelInput::default(),
                ..Default::default()
            },
            &CancellationToken::default(),
        )
        .unwrap();
        assert_eq!((res.width, res.height), (4, 4));
        let loaded = image::open(&orm_path).unwrap().to_rgba8();
        let px = loaded.get_pixel(0, 0);
        assert!((i16::from(px[0]) - 200).abs() <= 2);
        assert!((i16::from(px[1]) - 100).abs() <= 2);
        assert!((i16::from(px[2]) - 50).abs() <= 2);
        assert_eq!(px[3], 255);

        let unpacked_dir = dir.path().join("unpacked");
        let outs =
            unpack_pbr_channels(&orm_path, &unpacked_dir, &CancellationToken::default()).unwrap();
        assert_eq!(outs.len(), 4);
    }

    #[test]
    fn qc_detects_npot_texture_for_unity_mobile() {
        let dir = tempfile::tempdir().unwrap();
        let tex = dir.path().join("hero_300x200.png");
        ImageBuffer::from_pixel(300, 200, Rgba([255u8, 0, 0, 255]))
            .save(&tex)
            .unwrap();
        let report = evaluate_media_qc(&tex, QcProfile::UnityMobile, None, None, None, None);
        assert!(!report.passed);
        assert!(report.issues.iter().any(|i| i.code == "non_pot_texture"));
    }
}
