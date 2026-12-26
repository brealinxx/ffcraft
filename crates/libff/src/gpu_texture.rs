//! Pure-Rust GPU texture & sprite-sheet pipeline (`unsafe_code = forbid`, zero extra heavy crates):
//! - BC1 (DXT1), BC3 (DXT5), BC4 (ATI1), BC5 (ATI2) 4x4 block compression & decompression
//! - Standard LZ4 block compression & decompression
//! - Standard DDS (DX9 FourCC & DX10 header) read/write with automatic Mipmap chains
//! - Standard Khronos KTX2.0 read/write with Vulkan format tags & Mipmap level index
//! - LZ4-DXT5 GPU texture video stream container (`.dxt5lz4`) encode, probe & random-access decode
//! - Sprite Sheet / Flipbook atlas builder with UV JSON manifest

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use image::{DynamicImage, ImageBuffer, Rgba, RgbaImage, imageops::FilterType};
use serde::{Deserialize, Serialize};

use crate::{
    Error, Result,
    icons::load_raster_source,
    pro_pipeline::{PotAlignMode, TextureProcessOptions, apply_texture_ops},
    task::CancellationToken,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuTextureCompression {
    /// BC1 / DXT1 (4 bpp RGB + 1-bit punch-through alpha).
    Bc1,
    /// BC3 / DXT5 (8 bpp RGBA with smooth interpolated alpha — default for UI/VFX/albedo+alpha).
    #[default]
    Bc3,
    /// BC4 / ATI1 (4 bpp single-channel grayscale: AO / Roughness / Height).
    Bc4,
    /// BC5 / ATI2 (8 bpp two-channel RG: tangent-space normal maps).
    Bc5,
    /// Uncompressed 32-bit RGBA8.
    Rgba8,
}

impl GpuTextureCompression {
    pub fn block_bytes(self) -> usize {
        match self {
            Self::Bc1 | Self::Bc4 => 8,
            Self::Bc3 | Self::Bc5 => 16,
            Self::Rgba8 => 4,
        }
    }

    pub fn is_block_compressed(self) -> bool {
        !matches!(self, Self::Rgba8)
    }

    fn dxgi_format(self) -> u32 {
        match self {
            Self::Bc1 => 71,   // DXGI_FORMAT_BC1_UNORM
            Self::Bc3 => 77,   // DXGI_FORMAT_BC3_UNORM
            Self::Bc4 => 80,   // DXGI_FORMAT_BC4_UNORM
            Self::Bc5 => 83,   // DXGI_FORMAT_BC5_UNORM
            Self::Rgba8 => 28, // DXGI_FORMAT_R8G8B8A8_UNORM
        }
    }

    fn vk_format(self) -> u32 {
        match self {
            Self::Bc1 => 133,  // VK_FORMAT_BC1_RGBA_UNORM_BLOCK
            Self::Bc3 => 137,  // VK_FORMAT_BC3_UNORM_BLOCK
            Self::Bc4 => 139,  // VK_FORMAT_BC4_UNORM_BLOCK
            Self::Bc5 => 141,  // VK_FORMAT_BC5_UNORM_BLOCK
            Self::Rgba8 => 37, // VK_FORMAT_R8G8B8A8_UNORM
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuTextureEncodeOptions {
    #[serde(default)]
    pub compression: GpuTextureCompression,
    #[serde(default = "default_true")]
    pub generate_mipmaps: bool,
    #[serde(default)]
    pub texture: TextureProcessOptions,
}

fn default_true() -> bool {
    true
}

impl Default for GpuTextureEncodeOptions {
    fn default() -> Self {
        Self {
            compression: GpuTextureCompression::Bc3,
            generate_mipmaps: true,
            texture: TextureProcessOptions::default(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GpuTextureInfo {
    pub format: String,
    pub compression: GpuTextureCompression,
    pub width: u32,
    pub height: u32,
    pub mip_levels: u32,
    pub bytes: u64,
}

// ---------------------------------------------------------------------------
// Pure-Rust BC1 / BC3 / BC4 / BC5 4x4 Block Compression & Decompression
// ---------------------------------------------------------------------------

fn rgb888_to_rgb565(r: u8, g: u8, b: u8) -> u16 {
    let r5 = (u16::from(r) >> 3) & 0x1F;
    let g6 = (u16::from(g) >> 2) & 0x3F;
    let b5 = (u16::from(b) >> 3) & 0x1F;
    (r5 << 11) | (g6 << 5) | b5
}

fn rgb565_to_rgb888(c: u16) -> [u8; 3] {
    let r5 = ((c >> 11) & 0x1F) as u8;
    let g6 = ((c >> 5) & 0x3F) as u8;
    let b5 = (c & 0x1F) as u8;
    [
        (r5 << 3) | (r5 >> 2),
        (g6 << 2) | (g6 >> 4),
        (b5 << 3) | (b5 >> 2),
    ]
}

fn encode_bc1_block(pixels: &[[u8; 4]; 16]) -> [u8; 8] {
    // Find bounding-box endpoints with subtle inset for sharper perceptual color fidelity.
    let mut min_c = [255u8; 3];
    let mut max_c = [0u8; 3];
    for p in pixels {
        for ch in 0..3 {
            min_c[ch] = min_c[ch].min(p[ch]);
            max_c[ch] = max_c[ch].max(p[ch]);
        }
    }
    let inset = [
        (max_c[0].saturating_sub(min_c[0])) >> 4,
        (max_c[1].saturating_sub(min_c[1])) >> 4,
        (max_c[2].saturating_sub(min_c[2])) >> 4,
    ];
    let c0_rgb = [
        max_c[0].saturating_sub(inset[0]),
        max_c[1].saturating_sub(inset[1]),
        max_c[2].saturating_sub(inset[2]),
    ];
    let c1_rgb = [
        min_c[0].saturating_add(inset[0]),
        min_c[1].saturating_add(inset[1]),
        min_c[2].saturating_add(inset[2]),
    ];
    let mut c0 = rgb888_to_rgb565(c0_rgb[0], c0_rgb[1], c0_rgb[2]);
    let mut c1 = rgb888_to_rgb565(c1_rgb[0], c1_rgb[1], c1_rgb[2]);
    if c0 < c1 {
        std::mem::swap(&mut c0, &mut c1);
    }
    let e0 = rgb565_to_rgb888(c0);
    let e1 = rgb565_to_rgb888(c1);
    let palette = if c0 > c1 {
        [
            e0,
            e1,
            [
                ((2 * u16::from(e0[0]) + u16::from(e1[0]) + 1) / 3) as u8,
                ((2 * u16::from(e0[1]) + u16::from(e1[1]) + 1) / 3) as u8,
                ((2 * u16::from(e0[2]) + u16::from(e1[2]) + 1) / 3) as u8,
            ],
            [
                ((u16::from(e0[0]) + 2 * u16::from(e1[0]) + 1) / 3) as u8,
                ((u16::from(e0[1]) + 2 * u16::from(e1[1]) + 1) / 3) as u8,
                ((u16::from(e0[2]) + 2 * u16::from(e1[2]) + 1) / 3) as u8,
            ],
        ]
    } else {
        [
            e0,
            e1,
            [
                ((u16::from(e0[0]) + u16::from(e1[0])) / 2) as u8,
                ((u16::from(e0[1]) + u16::from(e1[1])) / 2) as u8,
                ((u16::from(e0[2]) + u16::from(e1[2])) / 2) as u8,
            ],
            [0, 0, 0],
        ]
    };

    let mut indices = 0u32;
    let max_idx = if c0 > c1 { 4 } else { 3 };
    for (i, p) in pixels.iter().enumerate() {
        let mut best_idx = 0u32;
        let mut best_dist = u32::MAX;
        for (idx, pal) in palette.iter().enumerate().take(max_idx) {
            let dr = i32::from(p[0]) - i32::from(pal[0]);
            let dg = i32::from(p[1]) - i32::from(pal[1]);
            let db = i32::from(p[2]) - i32::from(pal[2]);
            let dist = (dr * dr * 2 + dg * dg * 4 + db * db) as u32;
            if dist < best_dist {
                best_dist = dist;
                best_idx = idx as u32;
            }
        }
        indices |= best_idx << (i * 2);
    }

    let mut out = [0u8; 8];
    out[0..2].copy_from_slice(&c0.to_le_bytes());
    out[2..4].copy_from_slice(&c1.to_le_bytes());
    out[4..8].copy_from_slice(&indices.to_le_bytes());
    out
}

fn decode_bc1_block(block: &[u8; 8]) -> [[u8; 4]; 16] {
    let c0 = u16::from_le_bytes([block[0], block[1]]);
    let c1 = u16::from_le_bytes([block[2], block[3]]);
    let indices = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
    let e0 = rgb565_to_rgb888(c0);
    let e1 = rgb565_to_rgb888(c1);
    let pal = if c0 > c1 {
        [
            [e0[0], e0[1], e0[2], 255],
            [e1[0], e1[1], e1[2], 255],
            [
                ((2 * u16::from(e0[0]) + u16::from(e1[0]) + 1) / 3) as u8,
                ((2 * u16::from(e0[1]) + u16::from(e1[1]) + 1) / 3) as u8,
                ((2 * u16::from(e0[2]) + u16::from(e1[2]) + 1) / 3) as u8,
                255,
            ],
            [
                ((u16::from(e0[0]) + 2 * u16::from(e1[0]) + 1) / 3) as u8,
                ((u16::from(e0[1]) + 2 * u16::from(e1[1]) + 1) / 3) as u8,
                ((u16::from(e0[2]) + 2 * u16::from(e1[2]) + 1) / 3) as u8,
                255,
            ],
        ]
    } else {
        [
            [e0[0], e0[1], e0[2], 255],
            [e1[0], e1[1], e1[2], 255],
            [
                ((u16::from(e0[0]) + u16::from(e1[0])) / 2) as u8,
                ((u16::from(e0[1]) + u16::from(e1[1])) / 2) as u8,
                ((u16::from(e0[2]) + u16::from(e1[2])) / 2) as u8,
                255,
            ],
            [0, 0, 0, 0],
        ]
    };
    let mut out = [[0u8; 4]; 16];
    for (i, dst) in out.iter_mut().enumerate() {
        let idx = ((indices >> (i * 2)) & 3) as usize;
        *dst = pal[idx];
    }
    out
}

fn encode_bc4_block(values: &[u8; 16]) -> [u8; 8] {
    let mut min_v = 255u8;
    let mut max_v = 0u8;
    for &v in values {
        min_v = min_v.min(v);
        max_v = max_v.max(v);
    }
    let a0 = max_v;
    let a1 = min_v;
    let mut pal = [0u8; 8];
    pal[0] = a0;
    pal[1] = a1;
    if a0 > a1 {
        for i in 1..7u16 {
            pal[(i + 1) as usize] = (((7 - i) * u16::from(a0) + i * u16::from(a1) + 3) / 7) as u8;
        }
    } else {
        for i in 1..5u16 {
            pal[(i + 1) as usize] = (((5 - i) * u16::from(a0) + i * u16::from(a1) + 2) / 5) as u8;
        }
        pal[6] = 0;
        pal[7] = 255;
    }

    let mut bits = 0u64;
    for (i, &v) in values.iter().enumerate() {
        let mut best_idx = 0u64;
        let mut best_err = u16::MAX;
        for (idx, &p) in pal.iter().enumerate() {
            let err = v.abs_diff(p) as u16;
            if err < best_err {
                best_err = err;
                best_idx = idx as u64;
                if err == 0 {
                    break;
                }
            }
        }
        bits |= best_idx << (i * 3);
    }

    let mut out = [0u8; 8];
    out[0] = a0;
    out[1] = a1;
    let bit_bytes = bits.to_le_bytes();
    out[2..8].copy_from_slice(&bit_bytes[0..6]);
    out
}

fn decode_bc4_block(block: &[u8; 8]) -> [u8; 16] {
    let a0 = block[0];
    let a1 = block[1];
    let mut pal = [0u8; 8];
    pal[0] = a0;
    pal[1] = a1;
    if a0 > a1 {
        for i in 1..7u16 {
            pal[(i + 1) as usize] = (((7 - i) * u16::from(a0) + i * u16::from(a1) + 3) / 7) as u8;
        }
    } else {
        for i in 1..5u16 {
            pal[(i + 1) as usize] = (((5 - i) * u16::from(a0) + i * u16::from(a1) + 2) / 5) as u8;
        }
        pal[6] = 0;
        pal[7] = 255;
    }
    let mut bit_bytes = [0u8; 8];
    bit_bytes[0..6].copy_from_slice(&block[2..8]);
    let bits = u64::from_le_bytes(bit_bytes);
    let mut out = [0u8; 16];
    for (i, dst) in out.iter_mut().enumerate() {
        let idx = ((bits >> (i * 3)) & 7) as usize;
        *dst = pal[idx];
    }
    out
}

fn extract_4x4(img: &RgbaImage, bx: u32, by: u32) -> [[u8; 4]; 16] {
    let (w, h) = img.dimensions();
    let mut block = [[0u8; 4]; 16];
    for py in 0..4u32 {
        let y = (by * 4 + py).min(h - 1);
        for px in 0..4u32 {
            let x = (bx * 4 + px).min(w - 1);
            block[(py * 4 + px) as usize] = img.get_pixel(x, y).0;
        }
    }
    block
}

/// Encode a single RGBA mip level into BC1 / BC3 / BC4 / BC5 / RGBA8 bytes.
pub fn encode_surface(img: &RgbaImage, comp: GpuTextureCompression) -> Vec<u8> {
    let (w, h) = img.dimensions();
    if comp == GpuTextureCompression::Rgba8 {
        return img.as_raw().clone();
    }
    let bw = w.div_ceil(4).max(1);
    let bh = h.div_ceil(4).max(1);
    let mut out = Vec::with_capacity((bw * bh) as usize * comp.block_bytes());
    for by in 0..bh {
        for bx in 0..bw {
            let px = extract_4x4(img, bx, by);
            match comp {
                GpuTextureCompression::Bc1 => out.extend_from_slice(&encode_bc1_block(&px)),
                GpuTextureCompression::Bc3 => {
                    let mut alphas = [0u8; 16];
                    for (i, p) in px.iter().enumerate() {
                        alphas[i] = p[3];
                    }
                    out.extend_from_slice(&encode_bc4_block(&alphas));
                    out.extend_from_slice(&encode_bc1_block(&px));
                }
                GpuTextureCompression::Bc4 => {
                    let mut reds = [0u8; 16];
                    for (i, p) in px.iter().enumerate() {
                        reds[i] = p[0];
                    }
                    out.extend_from_slice(&encode_bc4_block(&reds));
                }
                GpuTextureCompression::Bc5 => {
                    let mut reds = [0u8; 16];
                    let mut greens = [0u8; 16];
                    for (i, p) in px.iter().enumerate() {
                        reds[i] = p[0];
                        greens[i] = p[1];
                    }
                    out.extend_from_slice(&encode_bc4_block(&reds));
                    out.extend_from_slice(&encode_bc4_block(&greens));
                }
                GpuTextureCompression::Rgba8 => unreachable!(),
            }
        }
    }
    out
}

const MAX_GPU_TEXTURE_DIM: u32 = 16_384;
const MAX_GPU_TEXTURE_RGBA_BYTES: usize = 512 * 1024 * 1024;

/// Decode a single BC1 / BC3 / BC4 / BC5 / RGBA8 surface back into an `RgbaImage`.
pub fn decode_surface(
    data: &[u8],
    width: u32,
    height: u32,
    comp: GpuTextureCompression,
) -> Result<RgbaImage> {
    if width == 0 || height == 0 {
        return Err(Error::invalid_input(
            "纹理尺寸不能为 0 / Zero texture dimensions",
        ));
    }
    if width > MAX_GPU_TEXTURE_DIM || height > MAX_GPU_TEXTURE_DIM {
        return Err(Error::invalid_input(format!(
            "纹理尺寸超出安全上限 ({width}x{height} > {MAX_GPU_TEXTURE_DIM}) / Texture dimensions exceed limit"
        )));
    }
    let rgba_bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| Error::invalid_input("纹理尺寸溢出"))?;
    if rgba_bytes > MAX_GPU_TEXTURE_RGBA_BYTES {
        return Err(Error::invalid_input(
            "单张纹理解码内存超出 512 MiB 上限 / Decoded RGBA texture exceeds 512 MiB budget",
        ));
    }
    if comp == GpuTextureCompression::Rgba8 {
        if data.len() < rgba_bytes {
            return Err(Error::invalid_input("RGBA8 纹理数据不完整"));
        }
        return ImageBuffer::from_raw(width, height, data[..rgba_bytes].to_vec())
            .ok_or_else(|| Error::invalid_input("无法构建 RGBA8 图像"));
    }

    let bw = width.div_ceil(4).max(1) as usize;
    let bh = height.div_ceil(4).max(1) as usize;
    let bsize = comp.block_bytes();
    let needed = bw
        .checked_mul(bh)
        .and_then(|n| n.checked_mul(bsize))
        .ok_or_else(|| Error::invalid_input("块压缩纹理尺寸溢出"))?;
    if data.len() < needed {
        return Err(Error::invalid_input(format!(
            "纹理数据截断（需要 {needed} 字节，仅 {} 字节）",
            data.len()
        )));
    }

    let mut img: RgbaImage = ImageBuffer::new(width, height);
    for by in 0..bh {
        for bx in 0..bw {
            let off = (by * bw + bx) * bsize;
            let decoded: [[u8; 4]; 16] = match comp {
                GpuTextureCompression::Bc1 => {
                    let b: [u8; 8] = data[off..off + 8].try_into().unwrap();
                    decode_bc1_block(&b)
                }
                GpuTextureCompression::Bc3 => {
                    let ab: [u8; 8] = data[off..off + 8].try_into().unwrap();
                    let cb: [u8; 8] = data[off + 8..off + 16].try_into().unwrap();
                    let alphas = decode_bc4_block(&ab);
                    let mut rgb = decode_bc1_block(&cb);
                    for i in 0..16 {
                        rgb[i][3] = alphas[i];
                    }
                    rgb
                }
                GpuTextureCompression::Bc4 => {
                    let rb: [u8; 8] = data[off..off + 8].try_into().unwrap();
                    let vals = decode_bc4_block(&rb);
                    let mut out = [[0u8; 4]; 16];
                    for i in 0..16 {
                        out[i] = [vals[i], vals[i], vals[i], 255];
                    }
                    out
                }
                GpuTextureCompression::Bc5 => {
                    let rb: [u8; 8] = data[off..off + 8].try_into().unwrap();
                    let gb: [u8; 8] = data[off + 8..off + 16].try_into().unwrap();
                    let rs = decode_bc4_block(&rb);
                    let gs = decode_bc4_block(&gb);
                    let mut out = [[0u8; 4]; 16];
                    for i in 0..16 {
                        // Reconstruct tangent-space Z for visual inspection.
                        let nx = (f32::from(rs[i]) / 255.0) * 2.0 - 1.0;
                        let ny = (f32::from(gs[i]) / 255.0) * 2.0 - 1.0;
                        let nz = (1.0 - nx * nx - ny * ny).max(0.0).sqrt();
                        let b = ((nz * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                        out[i] = [rs[i], gs[i], b, 255];
                    }
                    out
                }
                GpuTextureCompression::Rgba8 => unreachable!(),
            };
            for py in 0..4u32 {
                let y = (by as u32) * 4 + py;
                if y >= height {
                    continue;
                }
                for px in 0..4u32 {
                    let x = (bx as u32) * 4 + px;
                    if x >= width {
                        continue;
                    }
                    img.put_pixel(x, y, Rgba(decoded[(py * 4 + px) as usize]));
                }
            }
        }
    }
    Ok(img)
}

pub fn generate_mip_chain(base: &RgbaImage, generate_mipmaps: bool) -> Vec<RgbaImage> {
    let mut chain = vec![base.clone()];
    if !generate_mipmaps {
        return chain;
    }
    let mut cur_w = base.width();
    let mut cur_h = base.height();
    while cur_w > 1 || cur_h > 1 {
        cur_w = (cur_w / 2).max(1);
        cur_h = (cur_h / 2).max(1);
        let prev = chain.last().unwrap();
        let next = image::imageops::resize(prev, cur_w, cur_h, FilterType::Triangle);
        chain.push(next);
    }
    chain
}

// ---------------------------------------------------------------------------
// Pure-Rust Standard LZ4 Block Compression & Decompression
// ---------------------------------------------------------------------------

const LZ4_HASH_BITS: usize = 14;
const LZ4_HASH_SIZE: usize = 1 << LZ4_HASH_BITS;
const LZ4_MIN_MATCH: usize = 4;

fn lz4_hash4(v: u32) -> usize {
    (v.wrapping_mul(2_654_435_761) >> (32 - LZ4_HASH_BITS)) as usize
}

/// Compress `input` using standard LZ4 block format.
pub fn lz4_compress_block(input: &[u8]) -> Vec<u8> {
    if input.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(input.len() / 2 + 32);
    let mut table = vec![u32::MAX; LZ4_HASH_SIZE];
    let mut anchor = 0usize;
    let mut pos = 0usize;
    let limit = input.len().saturating_sub(12);
    let match_limit = input.len().saturating_sub(5);

    while pos < limit {
        let seq = u32::from_le_bytes([input[pos], input[pos + 1], input[pos + 2], input[pos + 3]]);
        let h = lz4_hash4(seq);
        let cand = table[h];
        table[h] = pos as u32;

        if cand != u32::MAX {
            let ref_pos = cand as usize;
            let dist = pos - ref_pos;
            if dist > 0 && dist <= 65535 && input[ref_pos..ref_pos + 4] == input[pos..pos + 4] {
                let mut mlen = LZ4_MIN_MATCH;
                while pos + mlen < match_limit && input[ref_pos + mlen] == input[pos + mlen] {
                    mlen += 1;
                }
                let lit_len = pos - anchor;
                let extra_mlen = mlen - LZ4_MIN_MATCH;
                let token = ((lit_len.min(15) as u8) << 4) | (extra_mlen.min(15) as u8);
                out.push(token);
                if lit_len >= 15 {
                    let mut rem = lit_len - 15;
                    while rem >= 255 {
                        out.push(255);
                        rem -= 255;
                    }
                    out.push(rem as u8);
                }
                out.extend_from_slice(&input[anchor..pos]);
                out.extend_from_slice(&(dist as u16).to_le_bytes());
                if extra_mlen >= 15 {
                    let mut rem = extra_mlen - 15;
                    while rem >= 255 {
                        out.push(255);
                        rem -= 255;
                    }
                    out.push(rem as u8);
                }
                pos += mlen;
                anchor = pos;
                continue;
            }
        }
        pos += 1;
    }

    // Trailing literals
    let last_lits = input.len() - anchor;
    let token = (last_lits.min(15) as u8) << 4;
    out.push(token);
    if last_lits >= 15 {
        let mut rem = last_lits - 15;
        while rem >= 255 {
            out.push(255);
            rem -= 255;
        }
        out.push(rem as u8);
    }
    out.extend_from_slice(&input[anchor..]);
    out
}

/// Decompress a standard LZ4 block into at most `max_output_len` bytes.
pub fn lz4_decompress_block(input: &[u8], max_output_len: usize) -> Result<Vec<u8>> {
    if max_output_len > MAX_GPU_TEXTURE_RGBA_BYTES {
        return Err(Error::invalid_input(
            "LZ4 声明解压体积超出安全上限 / LZ4 output size exceeds safety limit",
        ));
    }
    let mut out = Vec::with_capacity(max_output_len.min(64 * 1024 * 1024));
    let mut ip = 0usize;
    while ip < input.len() {
        let token = input[ip];
        ip += 1;
        let mut lit_len = usize::from(token >> 4);
        if lit_len == 15 {
            loop {
                let b = *input
                    .get(ip)
                    .ok_or_else(|| Error::invalid_input("LZ4 字面量长度截断"))?;
                ip += 1;
                lit_len = lit_len
                    .checked_add(usize::from(b))
                    .ok_or_else(|| Error::invalid_input("LZ4 字面量长度溢出"))?;
                if b != 255 {
                    break;
                }
            }
        }
        let lit_end = ip
            .checked_add(lit_len)
            .ok_or_else(|| Error::invalid_input("LZ4 字面量越界"))?;
        let next_out_len = out
            .len()
            .checked_add(lit_len)
            .ok_or_else(|| Error::invalid_input("LZ4 字面量越界"))?;
        if lit_end > input.len() || next_out_len > max_output_len {
            return Err(Error::invalid_input("LZ4 字面量越界"));
        }
        out.extend_from_slice(&input[ip..lit_end]);
        ip = lit_end;
        if ip >= input.len() {
            break;
        }
        if ip.checked_add(2).is_none_or(|end| end > input.len()) {
            return Err(Error::invalid_input("LZ4 偏移量截断"));
        }
        let offset = usize::from(u16::from_le_bytes([input[ip], input[ip + 1]]));
        ip += 2;
        if offset == 0 || offset > out.len() {
            return Err(Error::invalid_input("LZ4 无效回溯偏移"));
        }
        let mut match_len = usize::from(token & 0x0F) + LZ4_MIN_MATCH;
        if (token & 0x0F) == 15 {
            loop {
                let b = *input
                    .get(ip)
                    .ok_or_else(|| Error::invalid_input("LZ4 匹配长度截断"))?;
                ip += 1;
                match_len = match_len
                    .checked_add(usize::from(b))
                    .ok_or_else(|| Error::invalid_input("LZ4 匹配长度溢出"))?;
                if b != 255 {
                    break;
                }
            }
        }
        if out
            .len()
            .checked_add(match_len)
            .is_none_or(|end| end > max_output_len)
        {
            return Err(Error::invalid_input("LZ4 解压超出声明大小"));
        }
        let start = out.len() - offset;
        for i in 0..match_len {
            let b = out[start + i];
            out.push(b);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Standard DDS (DX10 + DX9 FourCC) Read / Write
// ---------------------------------------------------------------------------

pub fn encode_dds_bytes(img: &RgbaImage, opts: &GpuTextureEncodeOptions) -> Vec<u8> {
    encode_dds_bytes_with_mips(img, opts).0
}

fn encode_dds_bytes_with_mips(img: &RgbaImage, opts: &GpuTextureEncodeOptions) -> (Vec<u8>, u32) {
    let mips = generate_mip_chain(img, opts.generate_mipmaps);
    let w = img.width();
    let h = img.height();
    let mip_count = mips.len() as u32;
    let comp = opts.compression;

    let level0_size = if comp.is_block_compressed() {
        (w.div_ceil(4).max(1) * h.div_ceil(4).max(1)) * comp.block_bytes() as u32
    } else {
        w * 4
    };
    let flags: u32 = 0x1
        | 0x2
        | 0x4
        | 0x1000
        | 0x20000
        | if comp.is_block_compressed() {
            0x80000
        } else {
            0x8
        };
    let caps: u32 = 0x1000 | if mip_count > 1 { 0x8 | 0x400000 } else { 0 };

    let mut out = Vec::with_capacity(148 + level0_size as usize * 2);
    out.extend_from_slice(b"DDS ");
    // DDS_HEADER (124 bytes)
    out.extend_from_slice(&124u32.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&level0_size.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes()); // depth
    out.extend_from_slice(&mip_count.to_le_bytes());
    out.extend_from_slice(&[0u8; 44]); // reserved1[11]
    // DDS_PIXELFORMAT (32 bytes): always emit DX10 extended header for clean BC1/BC3/BC4/BC5/RGBA8 interop
    out.extend_from_slice(&32u32.to_le_bytes());
    out.extend_from_slice(&0x4u32.to_le_bytes()); // DDPF_FOURCC
    out.extend_from_slice(b"DX10");
    out.extend_from_slice(&[0u8; 20]);
    out.extend_from_slice(&caps.to_le_bytes());
    out.extend_from_slice(&[0u8; 16]); // caps2..reserved2
    // DDS_HEADER_DXT10 (20 bytes)
    out.extend_from_slice(&comp.dxgi_format().to_le_bytes());
    out.extend_from_slice(&3u32.to_le_bytes()); // D3D10_RESOURCE_DIMENSION_TEXTURE2D
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes()); // arraySize
    out.extend_from_slice(&0u32.to_le_bytes());

    for mip in &mips {
        out.extend_from_slice(&encode_surface(mip, comp));
    }
    (out, mip_count)
}

pub fn decode_dds_bytes(bytes: &[u8]) -> Result<(RgbaImage, GpuTextureInfo)> {
    if bytes.len() < 128 || &bytes[0..4] != b"DDS " {
        return Err(Error::invalid_input("无效 DDS 文件头 / Invalid DDS header"));
    }
    let height = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
    let width = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
    let mip_levels = u32::from_le_bytes(bytes[28..32].try_into().unwrap()).max(1);
    let pf_flags = u32::from_le_bytes(bytes[80..84].try_into().unwrap());
    let fourcc = &bytes[84..88];

    let (comp, data_offset) = if (pf_flags & 0x4) != 0 {
        match fourcc {
            b"DXT1" => (GpuTextureCompression::Bc1, 128),
            b"DXT5" => (GpuTextureCompression::Bc3, 128),
            b"ATI1" | b"BC4U" => (GpuTextureCompression::Bc4, 128),
            b"ATI2" | b"BC5U" => (GpuTextureCompression::Bc5, 128),
            b"DX10" => {
                if bytes.len() < 148 {
                    return Err(Error::invalid_input("DDS DX10 头部不完整"));
                }
                let dxgi = u32::from_le_bytes(bytes[128..132].try_into().unwrap());
                let c = match dxgi {
                    70..=72 => GpuTextureCompression::Bc1,
                    76..=78 => GpuTextureCompression::Bc3,
                    79..=81 => GpuTextureCompression::Bc4,
                    82..=84 => GpuTextureCompression::Bc5,
                    27..=32 => GpuTextureCompression::Rgba8,
                    _ => {
                        return Err(Error::invalid_input(format!(
                            "暂不支持的 DDS DXGI 格式代码: {dxgi}"
                        )));
                    }
                };
                (c, 148)
            }
            _ => {
                return Err(Error::invalid_input(format!(
                    "不支持的 DDS FourCC: {:?}",
                    String::from_utf8_lossy(fourcc)
                )));
            }
        }
    } else {
        (GpuTextureCompression::Rgba8, 128)
    };

    let img = decode_surface(&bytes[data_offset..], width, height, comp)?;
    Ok((
        img,
        GpuTextureInfo {
            format: "DDS".into(),
            compression: comp,
            width,
            height,
            mip_levels,
            bytes: bytes.len() as u64,
        },
    ))
}

// ---------------------------------------------------------------------------
// Standard Khronos KTX2.0 Read / Write
// ---------------------------------------------------------------------------

const KTX2_MAGIC: [u8; 12] = [
    0xAB, 0x4B, 0x54, 0x58, 0x20, 0x32, 0x30, 0xBB, 0x0D, 0x0A, 0x1A, 0x0A,
];

pub fn encode_ktx2_bytes(img: &RgbaImage, opts: &GpuTextureEncodeOptions) -> Vec<u8> {
    encode_ktx2_bytes_with_mips(img, opts).0
}

fn encode_ktx2_bytes_with_mips(img: &RgbaImage, opts: &GpuTextureEncodeOptions) -> (Vec<u8>, u32) {
    let mips = generate_mip_chain(img, opts.generate_mipmaps);
    let w = img.width();
    let h = img.height();
    let comp = opts.compression;
    let level_count = mips.len() as u32;

    let mut level_payloads: Vec<Vec<u8>> = mips.iter().map(|m| encode_surface(m, comp)).collect();
    // KTX2 stores mip levels in order from smallest to largest in the payload, while levelIndex[0] is largest.
    let header_and_index = 80usize + (level_count as usize) * 24;
    let dfd_offset = header_and_index as u32;
    // Minimal valid 28-byte basic DFD block (totalSize = 28).
    let dfd: [u8; 28] = {
        let mut d = [0u8; 28];
        d[0..4].copy_from_slice(&28u32.to_le_bytes()); // dfdTotalSize
        d[4..8].copy_from_slice(&0u32.to_le_bytes()); // vendor/descriptorType
        d[8..12].copy_from_slice(&(2u32 | (24u32 << 16)).to_le_bytes()); // version=2, descBlockSize=24
        d[12] = match comp {
            GpuTextureCompression::Bc1 => 128,
            GpuTextureCompression::Bc3 => 130,
            GpuTextureCompression::Bc4 => 131,
            GpuTextureCompression::Bc5 => 132,
            GpuTextureCompression::Rgba8 => 1,
        };
        d[13] = 1; // BT.709 primaries
        d[14] = 2; // sRGB transfer
        d[15] = 0; // straight alpha
        if comp.is_block_compressed() {
            d[16] = 3; // blockWidth - 1 (4)
            d[17] = 3; // blockHeight - 1 (4)
        }
        d[20] = comp.block_bytes() as u8;
        d
    };
    let dfd_byte_len = dfd.len() as u32;
    let payload_start = (dfd_offset + dfd_byte_len).div_ceil(16) * 16;

    let mut offsets = vec![(0u64, 0u64, 0u64); mips.len()];
    let mut cursor = u64::from(payload_start);
    for idx in (0..mips.len()).rev() {
        let aligned = cursor.div_ceil(16) * 16;
        let len = level_payloads[idx].len() as u64;
        offsets[idx] = (aligned, len, len);
        cursor = aligned + len;
    }

    let mut out = Vec::with_capacity(cursor as usize);
    out.extend_from_slice(&KTX2_MAGIC);
    out.extend_from_slice(&comp.vk_format().to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes()); // typeSize
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // pixelDepth
    out.extend_from_slice(&0u32.to_le_bytes()); // layerCount
    out.extend_from_slice(&1u32.to_le_bytes()); // faceCount
    out.extend_from_slice(&level_count.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // supercompressionScheme = None (direct GPU upload)
    out.extend_from_slice(&dfd_offset.to_le_bytes());
    out.extend_from_slice(&dfd_byte_len.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // kvdByteOffset
    out.extend_from_slice(&0u32.to_le_bytes()); // kvdByteLength
    out.extend_from_slice(&0u64.to_le_bytes()); // sgdByteOffset
    out.extend_from_slice(&0u64.to_le_bytes()); // sgdByteLength

    for &(off, len, uncomp) in &offsets {
        out.extend_from_slice(&off.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&uncomp.to_le_bytes());
    }
    out.extend_from_slice(&dfd);
    for idx in (0..mips.len()).rev() {
        let target_off = offsets[idx].0 as usize;
        if out.len() < target_off {
            out.resize(target_off, 0);
        }
        out.append(&mut level_payloads[idx]);
    }
    (out, level_count)
}

pub fn decode_ktx2_bytes(bytes: &[u8]) -> Result<(RgbaImage, GpuTextureInfo)> {
    if bytes.len() < 104 || bytes[0..12] != KTX2_MAGIC {
        return Err(Error::invalid_input(
            "无效 KTX2 文件头 / Invalid KTX2 header",
        ));
    }
    let vk_format = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
    let width = u32::from_le_bytes(bytes[20..24].try_into().unwrap());
    let height = u32::from_le_bytes(bytes[24..28].try_into().unwrap());
    let level_count = u32::from_le_bytes(bytes[40..44].try_into().unwrap()).max(1);
    let supercomp = u32::from_le_bytes(bytes[44..48].try_into().unwrap());
    if supercomp != 0 {
        return Err(Error::invalid_input(format!(
            "暂不支持 KTX2 supercompressionScheme={supercomp}（支持未超压 BC1/BC3/BC4/BC5/RGBA8）"
        )));
    }
    let comp = match vk_format {
        131..=134 => GpuTextureCompression::Bc1,
        137 | 138 => GpuTextureCompression::Bc3,
        139 | 140 => GpuTextureCompression::Bc4,
        141 | 142 => GpuTextureCompression::Bc5,
        37 | 43 => GpuTextureCompression::Rgba8,
        _ => {
            return Err(Error::invalid_input(format!(
                "暂不支持的 KTX2 VkFormat: {vk_format}"
            )));
        }
    };
    let level0_off = u64::from_le_bytes(bytes[80..88].try_into().unwrap()) as usize;
    let level0_len = u64::from_le_bytes(bytes[88..96].try_into().unwrap()) as usize;
    if level0_off.saturating_add(level0_len) > bytes.len() {
        return Err(Error::invalid_input("KTX2 Level 0 数据越界"));
    }
    let img = decode_surface(
        &bytes[level0_off..level0_off + level0_len],
        width,
        height,
        comp,
    )?;
    Ok((
        img,
        GpuTextureInfo {
            format: "KTX2".into(),
            compression: comp,
            width,
            height,
            mip_levels: level_count,
            bytes: bytes.len() as u64,
        },
    ))
}

/// Convert any supported raster/texture image into a DDS or KTX2 file atomically (`persist_noclobber`).
pub fn encode_gpu_texture_file(
    input: &Path,
    output: &Path,
    is_ktx2: bool,
    opts: &GpuTextureEncodeOptions,
    cancel: &CancellationToken,
) -> Result<GpuTextureInfo> {
    encode_gpu_texture_with_raster(input, output, is_ktx2, None, opts, false, cancel)
}

/// Convert a source image with optional `RasterImageOptions` (crop, resize, rotation, flip, color, background)
/// plus `GpuTextureEncodeOptions` into a DDS or KTX2 GPU texture file atomically.
pub fn encode_gpu_texture_with_raster(
    input: &Path,
    output: &Path,
    is_ktx2: bool,
    raster: Option<&crate::icons::RasterImageOptions>,
    opts: &GpuTextureEncodeOptions,
    overwrite: bool,
    cancel: &CancellationToken,
) -> Result<GpuTextureInfo> {
    cancel.check()?;
    crate::icons::ensure_distinct_output(output, &[input])?;
    if output.exists() && !overwrite {
        return Err(Error::invalid_input(format!(
            "目标文件已存在，拒绝覆盖 / Output exists: {}",
            output.display()
        )));
    }
    let processed = if let Some(raster_opts) = raster {
        let mut combined = raster_opts.clone();
        // Let `load_and_transform_raster` run crop/rotate/flip/resize/color first, then apply `opts.texture` once.
        combined.texture = crate::pro_pipeline::TextureProcessOptions::default();
        let mut dyn_img = crate::icons::load_and_transform_raster(input, &combined, cancel)?;
        if let Some(bg) = combined.background_rgb
            && matches!(opts.compression, GpuTextureCompression::Bc1)
        {
            let rgba = dyn_img.to_rgba8();
            let (w, h) = rgba.dimensions();
            let mut flat = RgbaImage::new(w, h);
            for (x, y, px) in rgba.enumerate_pixels() {
                let a = px[3] as f32 / 255.0;
                let inv = 1.0 - a;
                let r = (px[0] as f32 * a + bg[0] as f32 * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let g = (px[1] as f32 * a + bg[1] as f32 * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let b = (px[2] as f32 * a + bg[2] as f32 * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                flat.put_pixel(x, y, Rgba([r, g, b, 255]));
            }
            dyn_img = DynamicImage::ImageRgba8(flat);
        }
        apply_texture_ops(&dyn_img.to_rgba8(), &opts.texture)
    } else {
        let base = load_raster_source(input)?.to_rgba8();
        apply_texture_ops(&base, &opts.texture)
    };
    cancel.check()?;
    let (bytes, mips) = if is_ktx2 {
        encode_ktx2_bytes_with_mips(&processed, opts)
    } else {
        encode_dds_bytes_with_mips(&processed, opts)
    };
    let parent = output
        .parent()
        .ok_or_else(|| Error::invalid_input(format!("无效输出路径: {}", output.display())))?;
    fs::create_dir_all(parent).map_err(|e| Error::io(e.to_string()))?;
    let mut tmp = tempfile::Builder::new()
        .prefix(".ffcraft-gputex-")
        .suffix(if is_ktx2 { ".ktx2" } else { ".dds" })
        .tempfile_in(parent)
        .map_err(|e| Error::io(e.to_string()))?;
    tmp.as_file_mut()
        .write_all(&bytes)
        .map_err(|e| Error::io(e.to_string()))?;
    tmp.as_file()
        .sync_all()
        .map_err(|e| Error::io(e.to_string()))?;
    if overwrite {
        tmp.persist(output)
            .map_err(|e| Error::invalid_input(format!("输出提交失败: {}", e.error)))?;
    } else {
        tmp.persist_noclobber(output)
            .map_err(|e| Error::invalid_input(format!("输出提交失败: {}", e.error)))?;
    }
    Ok(GpuTextureInfo {
        format: if is_ktx2 { "KTX2" } else { "DDS" }.into(),
        compression: opts.compression,
        width: processed.width(),
        height: processed.height(),
        mip_levels: mips,
        bytes: bytes.len() as u64,
    })
}

// ---------------------------------------------------------------------------
// LZ4-DXT5 Real-Time GPU Texture Video Stream (`.dxt5lz4`)
// ---------------------------------------------------------------------------

const DXT5_LZ4_MAGIC: &[u8; 8] = b"FFD5LZ4\0";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Lz4Dxt5Info {
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub frame_count: u32,
    pub bytes: u64,
}

/// Encode a sequence of RGBA frames into an atomic `.dxt5lz4` GPU texture video file.
pub fn encode_lz4_dxt5_frames(
    frames: &[RgbaImage],
    fps_num: u32,
    fps_den: u32,
    output: &Path,
    cancel: &CancellationToken,
) -> Result<Lz4Dxt5Info> {
    cancel.check()?;
    if frames.is_empty() {
        return Err(Error::invalid_input(
            "至少需要 1 帧才能生成 LZ4-DXT5 纹理流",
        ));
    }
    if output.exists() {
        return Err(Error::invalid_input(format!(
            "输出文件已存在，拒绝覆盖: {}",
            output.display()
        )));
    }
    let (w, h) = frames[0].dimensions();
    let fps_num = fps_num.max(1);
    let fps_den = fps_den.max(1);
    let count = frames.len() as u32;

    let mut compressed_frames = Vec::with_capacity(frames.len());
    for frame in frames {
        cancel.check()?;
        let aligned = if frame.dimensions() == (w, h) {
            frame.clone()
        } else {
            image::imageops::resize(frame, w, h, FilterType::Lanczos3)
        };
        let dxt5 = encode_surface(&aligned, GpuTextureCompression::Bc3);
        let raw_len = dxt5.len() as u32;
        let lz4 = lz4_compress_block(&dxt5);
        compressed_frames.push((lz4, raw_len));
    }

    let header_len = 8 + 24;
    let table_len = frames.len() * 16;
    let mut cursor = (header_len + table_len) as u64;
    let mut out = Vec::new();
    out.extend_from_slice(DXT5_LZ4_MAGIC);
    out.extend_from_slice(&1u32.to_le_bytes()); // version
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    out.extend_from_slice(&fps_num.to_le_bytes());
    out.extend_from_slice(&fps_den.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());

    for (lz4, raw_len) in &compressed_frames {
        out.extend_from_slice(&cursor.to_le_bytes());
        out.extend_from_slice(&(lz4.len() as u32).to_le_bytes());
        out.extend_from_slice(&raw_len.to_le_bytes());
        cursor += lz4.len() as u64;
    }
    for (lz4, _) in compressed_frames {
        out.extend_from_slice(&lz4);
    }

    let parent = output
        .parent()
        .ok_or_else(|| Error::invalid_input("无效输出路径"))?;
    fs::create_dir_all(parent).map_err(|e| Error::io(e.to_string()))?;
    let mut tmp = tempfile::Builder::new()
        .prefix(".ffcraft-dxt5lz4-")
        .suffix(".dxt5lz4")
        .tempfile_in(parent)
        .map_err(|e| Error::io(e.to_string()))?;
    tmp.as_file_mut()
        .write_all(&out)
        .map_err(|e| Error::io(e.to_string()))?;
    tmp.as_file()
        .sync_all()
        .map_err(|e| Error::io(e.to_string()))?;
    tmp.persist_noclobber(output)
        .map_err(|e| Error::invalid_input(format!("输出提交失败: {}", e.error)))?;

    Ok(Lz4Dxt5Info {
        width: w,
        height: h,
        fps_num,
        fps_den,
        frame_count: count,
        bytes: out.len() as u64,
    })
}

/// Encode ordered image files directly into a `.dxt5lz4` GPU texture video stream.
pub fn encode_lz4_dxt5_from_files(
    inputs: &[PathBuf],
    fps_num: u32,
    fps_den: u32,
    output: &Path,
    cancel: &CancellationToken,
) -> Result<Lz4Dxt5Info> {
    if inputs.is_empty() {
        return Err(Error::invalid_input("至少需要 1 张帧图片"));
    }
    let input_refs: Vec<&Path> = inputs.iter().map(PathBuf::as_path).collect();
    crate::icons::ensure_distinct_output(output, &input_refs)?;
    let mut frames = Vec::with_capacity(inputs.len());
    for p in inputs {
        cancel.check()?;
        frames.push(load_raster_source(p)?.to_rgba8());
    }
    encode_lz4_dxt5_frames(&frames, fps_num, fps_den, output, cancel)
}

pub fn decode_lz4_dxt5_frame(bytes: &[u8], frame_index: u32) -> Result<(RgbaImage, Lz4Dxt5Info)> {
    if bytes.len() < 32 || &bytes[0..8] != DXT5_LZ4_MAGIC {
        return Err(Error::invalid_input("无效 LZ4-DXT5 文件头"));
    }
    let width = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
    let height = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
    if width == 0 || height == 0 || width > MAX_GPU_TEXTURE_DIM || height > MAX_GPU_TEXTURE_DIM {
        return Err(Error::invalid_input(
            "LZ4-DXT5 帧尺寸无效或超出上限 / Invalid LZ4-DXT5 dimensions",
        ));
    }
    let expected_bc3_bytes = (width.div_ceil(4) as usize)
        .checked_mul(height.div_ceil(4) as usize)
        .and_then(|n| n.checked_mul(16))
        .ok_or_else(|| Error::invalid_input("LZ4-DXT5 块尺寸溢出"))?;
    let fps_num = u32::from_le_bytes(bytes[20..24].try_into().unwrap()).max(1);
    let fps_den = u32::from_le_bytes(bytes[24..28].try_into().unwrap()).max(1);
    let frame_count = u32::from_le_bytes(bytes[28..32].try_into().unwrap());
    if frame_count == 0 {
        return Err(Error::invalid_input("LZ4-DXT5 文件不包含任何帧"));
    }
    let idx = frame_index.min(frame_count - 1) as usize;
    let entry_off = idx
        .checked_mul(16)
        .and_then(|n| n.checked_add(32))
        .ok_or_else(|| Error::invalid_input("LZ4-DXT5 帧索引溢出"))?;
    if entry_off
        .checked_add(16)
        .is_none_or(|end| end > bytes.len())
    {
        return Err(Error::invalid_input("LZ4-DXT5 帧索引表截断"));
    }
    let offset = usize::try_from(u64::from_le_bytes(
        bytes[entry_off..entry_off + 8].try_into().unwrap(),
    ))
    .map_err(|_| Error::invalid_input("LZ4-DXT5 帧偏移溢出"))?;
    let comp_len =
        u32::from_le_bytes(bytes[entry_off + 8..entry_off + 12].try_into().unwrap()) as usize;
    let raw_len =
        u32::from_le_bytes(bytes[entry_off + 12..entry_off + 16].try_into().unwrap()) as usize;
    if raw_len != expected_bc3_bytes {
        return Err(Error::invalid_input(format!(
            "LZ4-DXT5 帧声明长度 ({raw_len}) 与 BC3 块尺寸 ({expected_bc3_bytes}) 不一致"
        )));
    }
    if offset
        .checked_add(comp_len)
        .is_none_or(|end| end > bytes.len())
    {
        return Err(Error::invalid_input("LZ4-DXT5 帧数据越界"));
    }
    let raw = lz4_decompress_block(&bytes[offset..offset + comp_len], raw_len)?;
    let img = decode_surface(&raw, width, height, GpuTextureCompression::Bc3)?;
    Ok((
        img,
        Lz4Dxt5Info {
            width,
            height,
            fps_num,
            fps_den,
            frame_count,
            bytes: bytes.len() as u64,
        },
    ))
}

// ---------------------------------------------------------------------------
// Sprite Sheet / Flipbook Atlas Builder + UV JSON Manifest
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SpriteSheetOptions {
    /// Columns in atlas (0 = auto near-square grid).
    #[serde(default)]
    pub columns: u32,
    #[serde(default)]
    pub padding_px: u32,
    /// Optional per-frame max width/height (0 = native first-frame dimensions).
    #[serde(default)]
    pub cell_width: u32,
    #[serde(default)]
    pub cell_height: u32,
    #[serde(default)]
    pub pot_align: PotAlignMode,
    #[serde(default = "default_fps_24")]
    pub fps: f32,
    #[serde(default = "default_true")]
    pub write_manifest: bool,
}

fn default_fps_24() -> f32 {
    24.0
}

impl Default for SpriteSheetOptions {
    fn default() -> Self {
        Self {
            columns: 0,
            padding_px: 0,
            cell_width: 0,
            cell_height: 0,
            pot_align: PotAlignMode::None,
            fps: 24.0,
            write_manifest: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SpriteFrameManifest {
    pub index: usize,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub uv: [f32; 4],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SpriteSheetResult {
    pub output: PathBuf,
    pub manifest: Option<PathBuf>,
    pub atlas_width: u32,
    pub atlas_height: u32,
    pub cell_width: u32,
    pub cell_height: u32,
    pub columns: u32,
    pub rows: u32,
    pub frame_count: usize,
    pub bytes: u64,
}

pub fn build_sprite_sheet_from_files(
    inputs: &[PathBuf],
    output: &Path,
    opts: &SpriteSheetOptions,
    cancel: &CancellationToken,
) -> Result<SpriteSheetResult> {
    cancel.check()?;
    if inputs.is_empty() {
        return Err(Error::invalid_input("精灵表至少需要 1 张输入图片"));
    }
    let input_refs: Vec<&Path> = inputs.iter().map(PathBuf::as_path).collect();
    crate::icons::ensure_distinct_output(output, &input_refs)?;
    if output.exists() {
        return Err(Error::invalid_input(format!(
            "输出文件已存在，拒绝覆盖: {}",
            output.display()
        )));
    }
    let mut frames = Vec::with_capacity(inputs.len());
    for p in inputs {
        cancel.check()?;
        frames.push(load_raster_source(p)?.to_rgba8());
    }
    let cell_w = if opts.cell_width > 0 {
        opts.cell_width
    } else {
        frames[0].width()
    };
    let cell_h = if opts.cell_height > 0 {
        opts.cell_height
    } else {
        frames[0].height()
    };
    let count = frames.len() as u32;
    let cols = if opts.columns > 0 {
        opts.columns.min(count)
    } else {
        (count as f64).sqrt().ceil() as u32
    }
    .max(1);
    let rows = count.div_ceil(cols).max(1);
    let pad = opts.padding_px;
    let raw_w = cols * cell_w + cols.saturating_sub(1) * pad;
    let raw_h = rows * cell_h + rows.saturating_sub(1) * pad;
    let atlas_w = if opts.pot_align != PotAlignMode::None {
        opts.pot_align.align(raw_w, 0).max(raw_w)
    } else {
        raw_w
    };
    let atlas_h = if opts.pot_align != PotAlignMode::None {
        opts.pot_align.align(raw_h, 0).max(raw_h)
    } else {
        raw_h
    };

    let mut atlas: RgbaImage = ImageBuffer::from_pixel(atlas_w, atlas_h, Rgba([0, 0, 0, 0]));
    let mut entries = Vec::with_capacity(frames.len());
    for (idx, frame) in frames.iter().enumerate() {
        cancel.check()?;
        let col = (idx as u32) % cols;
        let row = (idx as u32) / cols;
        let ox = col * (cell_w + pad);
        let oy = row * (cell_h + pad);
        let tile = if frame.dimensions() == (cell_w, cell_h) {
            frame.clone()
        } else {
            image::imageops::resize(frame, cell_w, cell_h, FilterType::Lanczos3)
        };
        image::imageops::overlay(&mut atlas, &tile, i64::from(ox), i64::from(oy));
        entries.push(SpriteFrameManifest {
            index: idx,
            x: ox,
            y: oy,
            width: cell_w,
            height: cell_h,
            uv: [
                ox as f32 / atlas_w as f32,
                oy as f32 / atlas_h as f32,
                (ox + cell_w) as f32 / atlas_w as f32,
                (oy + cell_h) as f32 / atlas_h as f32,
            ],
        });
    }

    let parent = output
        .parent()
        .ok_or_else(|| Error::invalid_input("无效输出路径"))?;
    fs::create_dir_all(parent).map_err(|e| Error::io(e.to_string()))?;
    let ext = output
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png")
        .to_ascii_lowercase();
    let tmp = tempfile::Builder::new()
        .prefix(".ffcraft-atlas-")
        .suffix(&format!(".{ext}"))
        .tempfile_in(parent)
        .map_err(|e| Error::io(e.to_string()))?;
    let tmp_path = tmp.into_temp_path();
    match ext.as_str() {
        "dds" => {
            let data = encode_dds_bytes(&atlas, &GpuTextureEncodeOptions::default());
            fs::write(&tmp_path, data).map_err(|e| Error::io(e.to_string()))?;
        }
        "ktx2" => {
            let data = encode_ktx2_bytes(&atlas, &GpuTextureEncodeOptions::default());
            fs::write(&tmp_path, data).map_err(|e| Error::io(e.to_string()))?;
        }
        _ => {
            DynamicImage::ImageRgba8(atlas)
                .save(&tmp_path)
                .map_err(|e| Error::encode(format!("精灵表保存失败: {e}")))?;
        }
    }
    if let Ok(f) = fs::File::open(&tmp_path) {
        let _ = f.sync_all();
    }
    let bytes = fs::metadata(&tmp_path).map(|m| m.len()).unwrap_or(0);
    tmp_path
        .persist_noclobber(output)
        .map_err(|e| Error::invalid_input(format!("输出提交失败: {}", e.error)))?;

    let manifest = if opts.write_manifest {
        let mpath = output.with_extension("json");
        if !mpath.exists() {
            let atlas_name = output
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .replace('\\', "\\\\")
                .replace('"', "\\\"");
            let mut json_str = format!(
                "{{\n  \"atlas\": \"{atlas_name}\",\n  \"atlas_width\": {atlas_w},\n  \"atlas_height\": {atlas_h},\n  \"cell_width\": {cell_w},\n  \"cell_height\": {cell_h},\n  \"columns\": {cols},\n  \"rows\": {rows},\n  \"fps\": {:.3},\n  \"frames\": [\n",
                opts.fps
            );
            for (i, e) in entries.iter().enumerate() {
                let comma = if i + 1 < entries.len() { "," } else { "" };
                json_str.push_str(&format!(
                    "    {{\"index\": {}, \"x\": {}, \"y\": {}, \"width\": {}, \"height\": {}, \"uv\": [{:.6}, {:.6}, {:.6}, {:.6}]}}{comma}\n",
                    e.index, e.x, e.y, e.width, e.height, e.uv[0], e.uv[1], e.uv[2], e.uv[3]
                ));
            }
            json_str.push_str("  ]\n}\n");
            if let Ok(mut mtmp) = tempfile::Builder::new()
                .prefix(".ffcraft-atlas-meta-")
                .suffix(".json")
                .tempfile_in(parent)
                && mtmp.as_file_mut().write_all(json_str.as_bytes()).is_ok()
                && mtmp.persist_noclobber(&mpath).is_ok()
            {
                Some(mpath)
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    Ok(SpriteSheetResult {
        output: output.to_path_buf(),
        manifest,
        atlas_width: atlas_w,
        atlas_height: atlas_h,
        cell_width: cell_w,
        cell_height: cell_h,
        columns: cols,
        rows,
        frame_count: frames.len(),
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_rgba_16x16() -> RgbaImage {
        ImageBuffer::from_fn(16, 16, |x, y| {
            Rgba([
                ((x * 16) as u8),
                ((y * 16) as u8),
                (((x + y) * 8) as u8),
                ((x * 12 + 64).min(255) as u8),
            ])
        })
    }

    #[test]
    fn lz4_block_roundtrip_compresses_repetitive_dxt5_data() {
        let mut src = Vec::new();
        for i in 0..2048u32 {
            src.extend_from_slice(&[0xAA, 0xBB, 0xCC, (i & 3) as u8, 0x11, 0x22, 0x33, 0x44]);
        }
        let comp = lz4_compress_block(&src);
        assert!(comp.len() < src.len() / 2);
        let back = lz4_decompress_block(&comp, src.len()).unwrap();
        assert_eq!(back, src);
    }

    #[test]
    fn dds_and_ktx2_roundtrip_all_bcn_compressions_with_mipmaps() {
        let img = test_rgba_16x16();
        for comp in [
            GpuTextureCompression::Bc1,
            GpuTextureCompression::Bc3,
            GpuTextureCompression::Bc4,
            GpuTextureCompression::Bc5,
            GpuTextureCompression::Rgba8,
        ] {
            let opts = GpuTextureEncodeOptions {
                compression: comp,
                generate_mipmaps: true,
                ..Default::default()
            };
            let dds = encode_dds_bytes(&img, &opts);
            let (d_img, d_info) = decode_dds_bytes(&dds).unwrap();
            assert_eq!((d_info.width, d_info.height), (16, 16));
            assert_eq!(d_info.mip_levels, 5);
            assert_eq!(d_img.dimensions(), (16, 16));

            let ktx = encode_ktx2_bytes(&img, &opts);
            let (k_img, k_info) = decode_ktx2_bytes(&ktx).unwrap();
            assert_eq!((k_info.width, k_info.height), (16, 16));
            assert_eq!(k_info.mip_levels, 5);
            assert_eq!(k_img.dimensions(), (16, 16));
        }
    }

    #[test]
    fn lz4_dxt5_sequence_and_sprite_sheet_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let f0 = test_rgba_16x16();
        let f1 = ImageBuffer::from_pixel(16, 16, Rgba([200u8, 100, 50, 180]));
        let seq_path = dir.path().join("fx.dxt5lz4");
        let info = encode_lz4_dxt5_frames(
            &[f0.clone(), f1.clone()],
            30,
            1,
            &seq_path,
            &CancellationToken::default(),
        )
        .unwrap();
        assert_eq!(info.frame_count, 2);
        let bytes = fs::read(&seq_path).unwrap();
        let (dec1, dec_info) = decode_lz4_dxt5_frame(&bytes, 1).unwrap();
        assert_eq!(dec_info.frame_count, 2);
        assert!((i16::from(dec1.get_pixel(8, 8)[3]) - 180).abs() <= 8);

        let p0 = dir.path().join("f0.png");
        let p1 = dir.path().join("f1.png");
        f0.save(&p0).unwrap();
        f1.save(&p1).unwrap();
        let atlas_path = dir.path().join("atlas.png");
        let res = build_sprite_sheet_from_files(
            &[p0, p1],
            &atlas_path,
            &SpriteSheetOptions {
                columns: 2,
                padding_px: 2,
                pot_align: PotAlignMode::Ceil,
                ..Default::default()
            },
            &CancellationToken::default(),
        )
        .unwrap();
        assert_eq!(res.atlas_width, 64);
        assert_eq!(res.atlas_height, 16);
        assert!(res.manifest.as_ref().is_some_and(|p| p.is_file()));
    }

    #[test]
    fn malformed_oversized_textures_and_lz4_headers_fail_safely() {
        assert!(decode_surface(&[], 32_768, 32_768, GpuTextureCompression::Bc3).is_err());
        assert!(lz4_decompress_block(&[0], usize::MAX).is_err());

        // Craft a .dxt5lz4 header claiming 16x16 but a forged 2 GiB raw_len
        let f0 = test_rgba_16x16();
        let dir = tempfile::tempdir().unwrap();
        let seq_path = dir.path().join("forged.dxt5lz4");
        encode_lz4_dxt5_frames(&[f0], 30, 1, &seq_path, &CancellationToken::default()).unwrap();
        let mut forged = fs::read(&seq_path).unwrap();
        forged[44..48].copy_from_slice(&(0x7FFF_0000_u32).to_le_bytes());
        assert!(decode_lz4_dxt5_frame(&forged, 0).is_err());
    }
}
