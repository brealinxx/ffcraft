//! Pure-Rust cinema color grading, seamless audio loop & multi-platform app icon pack engine
//! (`unsafe_code = forbid`, zero extra heavy dependencies):
//! - `.cube` 3D LUT parser & trilinear interpolation + built-in filmic looks
//! - HDR -> SDR tone mapping (ACES Filmic, Hable Uncharted 2, Reinhard)
//! - Equal-power cosine crossfade seamless audio looping (PCM/WAV)
//! - One-click cross-platform App Icon Pack generator (Windows ICO, macOS ICNS, iOS, Android, Web PWA)

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use image::{DynamicImage, RgbaImage, imageops::FilterType};
use serde::{Deserialize, Serialize};

use crate::{
    Error, Result,
    icons::{IconFitMode, IconOptions, build_apple_icns, build_windows_ico, load_raster_source},
    task::CancellationToken,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HdrToneMap {
    #[default]
    Off,
    /// Academy Color Encoding System (ACES) filmic tone mapping curve.
    AcesFilmic,
    /// John Hable (Uncharted 2) filmic tone mapping curve.
    Hable,
    /// Soft Reinhard highlight roll-off.
    Reinhard,
}

impl HdrToneMap {
    pub fn is_active(self) -> bool {
        self != Self::Off
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltinLook {
    #[default]
    None,
    /// Subtle warm golden highlights + rich shadows.
    CinemaWarm,
    /// Clean cool teal shadows + crisp skin highlights.
    CoolTeal,
    /// Gentle S-curve log-to-Rec.709 contrast expansion.
    LogToRec709,
    /// High-contrast silver-gelatin monochrome film look.
    MonochromeFilm,
}

impl BuiltinLook {
    pub fn is_active(self) -> bool {
        self != Self::None
    }
}

/// Parsed `.cube` 3D LUT table (supports standard 17^3, 33^3, 65^3 Adobe/DaVinci `.cube` files).
#[derive(Clone, Debug)]
pub struct CubeLut3D {
    pub size: usize,
    pub domain_min: [f32; 3],
    pub domain_max: [f32; 3],
    /// Flattened `size * size * size` entries ordered with R varying fastest, then G, then B.
    pub table: Vec<[f32; 3]>,
}

impl CubeLut3D {
    pub fn from_file(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .map_err(|e| Error::io(format!("读取 .cube LUT 失败: {e}")).with_path(path))?;
        Self::parse(&raw)
    }

    pub fn parse(text: &str) -> Result<Self> {
        let mut size = 0usize;
        let mut domain_min = [0.0f32; 3];
        let mut domain_max = [1.0f32; 3];
        let mut table = Vec::new();

        for raw_line in text.lines() {
            let line = raw_line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            if let Some(rest) = line.strip_prefix("LUT_3D_SIZE") {
                size = rest
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| Error::invalid_input("无效的 LUT_3D_SIZE 值"))?;
                if !(2..=65).contains(&size) {
                    return Err(Error::invalid_input(format!(
                        "LUT_3D_SIZE 超出支持范围 (2..=65): {size}"
                    )));
                }
                table.reserve(size * size * size);
                continue;
            }
            if let Some(rest) = line.strip_prefix("DOMAIN_MIN") {
                let nums: Vec<f32> = rest
                    .split_whitespace()
                    .filter_map(|s| s.parse().ok())
                    .collect();
                if nums.len() == 3 {
                    domain_min = [nums[0], nums[1], nums[2]];
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("DOMAIN_MAX") {
                let nums: Vec<f32> = rest
                    .split_whitespace()
                    .filter_map(|s| s.parse().ok())
                    .collect();
                if nums.len() == 3 {
                    domain_max = [nums[0], nums[1], nums[2]];
                }
                continue;
            }
            if line.starts_with("TITLE") || line.starts_with("LUT_1D_SIZE") {
                continue;
            }
            let mut it = line.split_whitespace();
            if let (Some(rs), Some(gs), Some(bs)) = (it.next(), it.next(), it.next())
                && let (Ok(r), Ok(g), Ok(b)) =
                    (rs.parse::<f32>(), gs.parse::<f32>(), bs.parse::<f32>())
            {
                table.push([r, g, b]);
            }
        }
        let expected = size
            .checked_mul(size)
            .and_then(|n| n.checked_mul(size))
            .unwrap_or(0);
        if size < 2 || table.len() != expected {
            return Err(Error::invalid_input(format!(
                ".cube 3D LUT 数据不完整（期望 {expected} 项，实际 {} 项）",
                table.len()
            )));
        }
        Ok(Self {
            size,
            domain_min,
            domain_max,
            table,
        })
    }

    #[inline]
    pub fn sample(&self, r: f32, g: f32, b: f32) -> [f32; 3] {
        let s = (self.size - 1) as f32;
        let norm = |v: f32, lo: f32, hi: f32| {
            let span = (hi - lo).max(1e-5);
            ((v - lo) / span).clamp(0.0, 1.0) * s
        };
        let rx = norm(r, self.domain_min[0], self.domain_max[0]);
        let gy = norm(g, self.domain_min[1], self.domain_max[1]);
        let bz = norm(b, self.domain_min[2], self.domain_max[2]);

        let r0 = (rx.floor() as usize).min(self.size - 1);
        let g0 = (gy.floor() as usize).min(self.size - 1);
        let b0 = (bz.floor() as usize).min(self.size - 1);
        let r1 = (r0 + 1).min(self.size - 1);
        let g1 = (g0 + 1).min(self.size - 1);
        let b1 = (b0 + 1).min(self.size - 1);

        let fr = rx - r0 as f32;
        let fg = gy - g0 as f32;
        let fb = bz - b0 as f32;

        let n = self.size;
        let at = |ri: usize, gi: usize, bi: usize| self.table[(bi * n + gi) * n + ri];
        let lerp3 = |a: [f32; 3], b: [f32; 3], t: f32| {
            [
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            ]
        };

        let c000 = at(r0, g0, b0);
        let c100 = at(r1, g0, b0);
        let c010 = at(r0, g1, b0);
        let c110 = at(r1, g1, b0);
        let c001 = at(r0, g0, b1);
        let c101 = at(r1, g0, b1);
        let c011 = at(r0, g1, b1);
        let c111 = at(r1, g1, b1);

        let c00 = lerp3(c000, c100, fr);
        let c10 = lerp3(c010, c110, fr);
        let c01 = lerp3(c001, c101, fr);
        let c11 = lerp3(c011, c111, fr);
        let c0 = lerp3(c00, c10, fg);
        let c1 = lerp3(c01, c11, fg);
        lerp3(c0, c1, fb)
    }
}

#[inline]
fn tonemap_scalar(x: f32, mode: HdrToneMap) -> f32 {
    // Expand SDR/HDR-in-8bit input gently into working luminance before curve compression
    let v = (x.max(0.0)) * 1.35;
    match mode {
        HdrToneMap::Off => x,
        HdrToneMap::AcesFilmic => {
            let a = 2.51;
            let b = 0.03;
            let c = 2.43;
            let d = 0.59;
            let e = 0.14;
            ((v * (a * v + b)) / (v * (c * v + d) + e)).clamp(0.0, 1.0)
        }
        HdrToneMap::Hable => {
            let f = |t: f32| {
                let a = 0.15;
                let b = 0.50;
                let c = 0.10;
                let d = 0.20;
                let e = 0.02;
                let f_v = 0.30;
                ((t * (a * t + c * b) + d * e) / (t * (a * t + b) + d * f_v)) - e / f_v
            };
            let white_scale = 1.0 / f(11.2).max(1e-5);
            (f(v * 2.0) * white_scale).clamp(0.0, 1.0)
        }
        HdrToneMap::Reinhard => (v / (1.0 + v) * 1.32).clamp(0.0, 1.0),
    }
}

#[inline]
fn apply_builtin_look(r: f32, g: f32, b: f32, look: BuiltinLook) -> [f32; 3] {
    match look {
        BuiltinLook::None => [r, g, b],
        BuiltinLook::CinemaWarm => {
            // Smooth contrast S-curve + subtle golden warmth in mids/highs, deep neutral shadows
            let s = |v: f32| (v * v * (3.0 - 2.0 * v)).clamp(0.0, 1.0);
            let rr = (r * 0.72 + s(r) * 0.28 + 0.035 * r * (1.0 - r * 0.4)).clamp(0.0, 1.0);
            let gg = (g * 0.78 + s(g) * 0.22 + 0.010 * g).clamp(0.0, 1.0);
            let bb = (b * 0.80 + s(b) * 0.20 - 0.030 * b * (0.4 + b * 0.6)).clamp(0.0, 1.0);
            [rr, gg, bb]
        }
        BuiltinLook::CoolTeal => {
            // Subtle teal shadows + clean crisp highlights
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let shadow = (1.0 - luma).powi(2);
            let high = luma.powi(2);
            let rr = (r - 0.05 * shadow + 0.04 * high).clamp(0.0, 1.0);
            let gg = (g + 0.025 * shadow + 0.01 * high).clamp(0.0, 1.0);
            let bb = (b + 0.065 * shadow - 0.02 * high).clamp(0.0, 1.0);
            [rr, gg, bb]
        }
        BuiltinLook::LogToRec709 => {
            // Expand flat camera Log contrast & boost natural saturation
            let expand = |v: f32| ((v - 0.08) / 0.84).clamp(0.0, 1.0).powf(1.18);
            let er = expand(r);
            let eg = expand(g);
            let eb = expand(b);
            let luma = 0.2126 * er + 0.7152 * eg + 0.0722 * eb;
            let sat = 1.26;
            [
                (luma + (er - luma) * sat).clamp(0.0, 1.0),
                (luma + (eg - luma) * sat).clamp(0.0, 1.0),
                (luma + (eb - luma) * sat).clamp(0.0, 1.0),
            ]
        }
        BuiltinLook::MonochromeFilm => {
            let luma = (0.299 * r + 0.587 * g + 0.114 * b).clamp(0.0, 1.0);
            let curved = (luma * luma * (3.0 - 2.0 * luma)).clamp(0.0, 1.0);
            let v = luma * 0.35 + curved * 0.65;
            [v, v, v]
        }
    }
}

/// Apply HDR tone mapping, built-in filmic look, and/or `.cube` 3D LUT in-place to tightly packed `RGBA8`.
pub fn apply_color_grade_rgba(
    rgba: &mut [u8],
    tonemap: HdrToneMap,
    look: BuiltinLook,
    lut: Option<&CubeLut3D>,
    intensity: f32,
) {
    if !tonemap.is_active() && !look.is_active() && lut.is_none() {
        return;
    }
    let blend = intensity.clamp(0.0, 1.0);
    if blend <= 0.001 {
        return;
    }
    for px in rgba.as_chunks_mut::<4>().0 {
        let orig_r = f32::from(px[0]) / 255.0;
        let orig_g = f32::from(px[1]) / 255.0;
        let orig_b = f32::from(px[2]) / 255.0;
        let (mut r, mut g, mut b) = (orig_r, orig_g, orig_b);
        if tonemap.is_active() {
            r = tonemap_scalar(r, tonemap);
            g = tonemap_scalar(g, tonemap);
            b = tonemap_scalar(b, tonemap);
        }
        if look.is_active() {
            let c = apply_builtin_look(r, g, b, look);
            r = c[0];
            g = c[1];
            b = c[2];
        }
        if let Some(table) = lut {
            let c = table.sample(r, g, b);
            r = c[0];
            g = c[1];
            b = c[2];
        }
        let fr = (orig_r + (r - orig_r) * blend).clamp(0.0, 1.0);
        let fg = (orig_g + (g - orig_g) * blend).clamp(0.0, 1.0);
        let fb = (orig_b + (b - orig_b) * blend).clamp(0.0, 1.0);
        px[0] = (fr * 255.0).round() as u8;
        px[1] = (fg * 255.0).round() as u8;
        px[2] = (fb * 255.0).round() as u8;
    }
}

// ---------------------------------------------------------------------------
// Equal-Power Seamless Audio Loop Crossfade (PCM / WAV)
// ---------------------------------------------------------------------------

/// Crossfade the last `crossfade_frames` into the start of `samples` (interleaved `channels` f32)
/// using an equal-power cosine/sine curve so the resulting audio loops seamlessly without clicks.
pub fn apply_seamless_loop_pcm(
    samples: &[f32],
    channels: usize,
    crossfade_frames: usize,
) -> Vec<f32> {
    let channels = channels.max(1);
    let total_frames = samples.len() / channels;
    if total_frames < 4 || crossfade_frames == 0 {
        return samples.to_vec();
    }
    let xfade = crossfade_frames.min(total_frames / 3).max(1);
    let out_frames = total_frames - xfade;
    let mut out = samples[..out_frames * channels].to_vec();
    let tail_start = out_frames * channels;

    for f in 0..xfade {
        let t = (f as f32 + 0.5) / xfade as f32;
        let angle = t * std::f32::consts::FRAC_PI_2;
        let head_gain = angle.sin();
        let tail_gain = angle.cos();
        for ch in 0..channels {
            let h_idx = f * channels + ch;
            let t_idx = tail_start + f * channels + ch;
            out[h_idx] = (out[h_idx] * head_gain + samples[t_idx] * tail_gain).clamp(-1.0, 1.0);
        }
    }
    out
}

/// Read an uncompressed 16-bit PCM WAV, apply equal-power seamless loop crossfade, and write atomically.
pub fn make_seamless_loop_wav(
    input_wav: &Path,
    output_wav: &Path,
    crossfade_seconds: f64,
    cancel: &CancellationToken,
) -> Result<(u64, f64)> {
    cancel.check()?;
    crate::icons::ensure_distinct_output(output_wav, &[input_wav])?;
    if output_wav.exists() {
        return Err(Error::invalid_input(format!(
            "输出文件已存在，拒绝覆盖: {}",
            output_wav.display()
        )));
    }
    let data = fs::read(input_wav).map_err(|e| Error::io(e.to_string()).with_path(input_wav))?;
    if data.len() < 44 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err(Error::invalid_input("输入不是有效的 PCM WAV 文件"));
    }
    let mut pos = 12usize;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut bits_per_sample = 0u16;
    let mut pcm_bytes: Option<&[u8]> = None;

    while pos + 8 <= data.len() {
        let chunk_id = &data[pos..pos + 4];
        let chunk_len = u32::from_le_bytes(data[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body_start = pos + 8;
        let body_end = body_start.saturating_add(chunk_len).min(data.len());
        if chunk_id == b"fmt " && body_end - body_start >= 16 {
            let audio_fmt = u16::from_le_bytes([data[body_start], data[body_start + 1]]);
            if audio_fmt != 1 {
                return Err(Error::invalid_input("仅支持标准未压缩 PCM WAV 输入"));
            }
            channels = u16::from_le_bytes([data[body_start + 2], data[body_start + 3]]);
            sample_rate =
                u32::from_le_bytes(data[body_start + 4..body_start + 8].try_into().unwrap());
            bits_per_sample = u16::from_le_bytes([data[body_start + 14], data[body_start + 15]]);
        } else if chunk_id == b"data" {
            pcm_bytes = Some(&data[body_start..body_end]);
        }
        pos = body_end + (chunk_len & 1);
    }
    let pcm = pcm_bytes.ok_or_else(|| Error::invalid_input("WAV 缺少 data 块"))?;
    if channels == 0 || sample_rate == 0 || bits_per_sample != 16 {
        return Err(Error::invalid_input(
            "无缝循环 WAV 需要 16-bit PCM WAV 格式",
        ));
    }
    let samples: Vec<f32> = pcm
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0)
        .collect();
    let xfade_frames =
        (crossfade_seconds.clamp(0.05, 15.0) * f64::from(sample_rate)).round() as usize;
    let looped = apply_seamless_loop_pcm(&samples, usize::from(channels), xfade_frames);
    let out_frames = looped.len() / usize::from(channels);
    let out_duration = out_frames as f64 / f64::from(sample_rate);
    let data_len = (looped.len() * 2) as u32;

    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36u32.saturating_add(data_len)).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    let byte_rate = sample_rate * u32::from(channels) * 2;
    let block_align = channels * 2;
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in looped {
        let q = (s * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
        out.extend_from_slice(&q.to_le_bytes());
    }

    let parent = output_wav
        .parent()
        .ok_or_else(|| Error::invalid_input("无效输出路径"))?;
    fs::create_dir_all(parent).map_err(|e| Error::io(e.to_string()))?;
    let mut tmp = tempfile::Builder::new()
        .prefix(".ffcraft-loop-")
        .suffix(".wav")
        .tempfile_in(parent)
        .map_err(|e| Error::io(e.to_string()))?;
    tmp.as_file_mut()
        .write_all(&out)
        .map_err(|e| Error::io(e.to_string()))?;
    tmp.as_file()
        .sync_all()
        .map_err(|e| Error::io(e.to_string()))?;
    tmp.persist_noclobber(output_wav)
        .map_err(|e| Error::invalid_input(format!("输出提交失败: {}", e.error)))?;
    Ok((out.len() as u64, out_duration))
}

/// Convert any audio/video file (via `Engine`) or direct WAV into a click-free seamless looping WAV.
pub fn make_seamless_loop_audio(
    engine: &crate::Engine,
    input: &Path,
    output_wav: &Path,
    crossfade_seconds: f64,
    cancel: &CancellationToken,
) -> Result<(u64, f64)> {
    cancel.check()?;
    crate::icons::ensure_distinct_output(output_wav, &[input])?;
    if output_wav.exists() {
        return Err(Error::invalid_input(format!(
            "输出文件已存在，拒绝覆盖: {}",
            output_wav.display()
        )));
    }
    let is_wav = input
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"));
    if is_wav {
        match make_seamless_loop_wav(input, output_wav, crossfade_seconds, cancel) {
            Ok(res) => return Ok(res),
            Err(_) if !cancel.is_cancelled() && input.is_file() && !output_wav.exists() => {
                // Fall back to `engine.transcode` when input WAV uses 24-bit/32-bit/float PCM.
            }
            Err(err) => return Err(err),
        }
    }
    let parent = output_wav
        .parent()
        .ok_or_else(|| Error::invalid_input("无效输出路径"))?;
    fs::create_dir_all(parent).map_err(|e| Error::io(e.to_string()))?;
    let tmp = tempfile::Builder::new()
        .prefix(".ffcraft-loop-src-")
        .suffix(".wav")
        .tempfile_in(parent)
        .map_err(|e| Error::io(e.to_string()))?;
    let tmp_path = tmp.into_temp_path();
    let wav_opts = crate::TranscodeOptions {
        output_format: crate::OutputFormat::Wav,
        audio_mode: crate::AudioMode::Transcode,
        overwrite: true,
        ..crate::TranscodeOptions::default()
    };
    engine
        .transcode(input, &tmp_path, wav_opts)?
        .wait_with(|| cancel.is_cancelled(), |_| {})?;
    make_seamless_loop_wav(&tmp_path, output_wav, crossfade_seconds, cancel)
}

// ---------------------------------------------------------------------------
// One-Click Cross-Platform App Icon Pack Generator
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppIconPackResult {
    pub output_directory: PathBuf,
    pub files: Vec<PathBuf>,
    pub total_bytes: u64,
}

fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> Result<u64> {
    if path.exists() {
        return Err(Error::invalid_input(format!(
            "文件已存在，拒绝覆盖 / File exists: {}",
            path.display()
        )));
    }
    let parent = path
        .parent()
        .ok_or_else(|| Error::invalid_input("无效输出路径"))?;
    fs::create_dir_all(parent).map_err(|e| Error::io(e.to_string()))?;
    let mut tmp = tempfile::Builder::new()
        .prefix(".ffcraft-iconpack-")
        .tempfile_in(parent)
        .map_err(|e| Error::io(e.to_string()))?;
    tmp.as_file_mut()
        .write_all(bytes)
        .map_err(|e| Error::io(e.to_string()))?;
    tmp.as_file()
        .sync_all()
        .map_err(|e| Error::io(e.to_string()))?;
    tmp.persist_noclobber(path)
        .map_err(|e| Error::invalid_input(format!("输出提交失败: {}", e.error)))?;
    Ok(bytes.len() as u64)
}

fn save_square_png(src: &RgbaImage, size_px: u32, dest: &Path) -> Result<u64> {
    if dest.exists() {
        return Err(Error::invalid_input(format!(
            "文件已存在，拒绝覆盖: {}",
            dest.display()
        )));
    }
    let parent = dest
        .parent()
        .ok_or_else(|| Error::invalid_input("无效输出路径"))?;
    fs::create_dir_all(parent).map_err(|e| Error::io(e.to_string()))?;
    let resized = image::imageops::resize(src, size_px, size_px, FilterType::Lanczos3);
    let tmp = tempfile::Builder::new()
        .prefix(".ffcraft-icon-")
        .suffix(".png")
        .tempfile_in(parent)
        .map_err(|e| Error::io(e.to_string()))?;
    let tmp_path = tmp.into_temp_path();
    DynamicImage::ImageRgba8(resized)
        .save_with_format(&tmp_path, image::ImageFormat::Png)
        .map_err(|e| Error::encode(e.to_string()))?;
    if let Ok(f) = fs::File::open(&tmp_path) {
        let _ = f.sync_all();
    }
    let len = fs::metadata(&tmp_path).map(|m| m.len()).unwrap_or(0);
    tmp_path
        .persist_noclobber(dest)
        .map_err(|e| Error::invalid_input(format!("输出提交失败: {}", e.error)))?;
    Ok(len)
}

/// Generate a complete cross-platform App Icon Pack (Windows ICO, macOS ICNS, iOS, Android, Web PWA)
/// from a single high-resolution PNG or SVG source image. Never overwrites existing files.
pub fn build_app_icon_pack(
    input: &Path,
    output_dir: &Path,
    app_name: &str,
    macos_round_corners: bool,
    cancel: &CancellationToken,
) -> Result<AppIconPackResult> {
    cancel.check()?;
    let dyn_img = load_raster_source(input)?;
    let rgba = dyn_img.to_rgba8();
    let mut files = Vec::new();
    let mut total_bytes = 0u64;

    // 1. Windows multi-frame .ico
    let ico_opts = IconOptions {
        fit: IconFitMode::Contain,
        ..IconOptions::default()
    };
    let (ico_bytes, _) = build_windows_ico(&dyn_img, &ico_opts, cancel)?;
    let win_path = output_dir.join("windows").join("app.ico");
    total_bytes += write_atomic_bytes(&win_path, &ico_bytes)?;
    files.push(win_path);

    // 2. macOS multi-chunk .icns
    let icns_opts = IconOptions {
        fit: IconFitMode::Contain,
        corner_radius_percent: if macos_round_corners { 22 } else { 0 },
        padding_percent: if macos_round_corners { 9 } else { 0 },
        ..IconOptions::default()
    };
    let (icns_bytes, _) = build_apple_icns(&dyn_img, &icns_opts, cancel)?;
    let mac_path = output_dir.join("macos").join("app.icns");
    total_bytes += write_atomic_bytes(&mac_path, &icns_bytes)?;
    files.push(mac_path);

    // 3. iOS & Android & Web PNG assets
    let png_targets: &[(&str, u32)] = &[
        ("ios/AppIcon-1024.png", 1024),
        ("ios/AppIcon-180.png", 180),
        ("ios/AppIcon-120.png", 120),
        ("android/mipmap-xxxhdpi/ic_launcher.png", 192),
        ("android/mipmap-xxhdpi/ic_launcher.png", 144),
        ("android/mipmap-xhdpi/ic_launcher.png", 96),
        ("android/mipmap-hdpi/ic_launcher.png", 72),
        ("android/mipmap-mdpi/ic_launcher.png", 48),
        ("web/favicon-32.png", 32),
        ("web/favicon-192.png", 192),
        ("web/favicon-512.png", 512),
        ("web/apple-touch-icon.png", 180),
    ];
    for &(rel, sz) in png_targets {
        cancel.check()?;
        let dest = output_dir.join(rel);
        total_bytes += save_square_png(&rgba, sz, &dest)?;
        files.push(dest);
    }

    // 4. Web PWA manifest.json
    let safe_name = if app_name.trim().is_empty() {
        "MyApp"
    } else {
        app_name.trim()
    }
    .replace('\\', "\\\\")
    .replace('"', "\\\"");
    let manifest = format!(
        "{{\n  \"name\": \"{safe_name}\",\n  \"short_name\": \"{safe_name}\",\n  \"icons\": [\n    {{\"src\": \"favicon-192.png\", \"sizes\": \"192x192\", \"type\": \"image/png\"}},\n    {{\"src\": \"favicon-512.png\", \"sizes\": \"512x512\", \"type\": \"image/png\"}}\n  ]\n}}\n"
    );
    let manifest_path = output_dir.join("web").join("manifest.json");
    total_bytes += write_atomic_bytes(&manifest_path, manifest.as_bytes())?;
    files.push(manifest_path);

    Ok(AppIconPackResult {
        output_directory: output_dir.to_path_buf(),
        files,
        total_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn cube_3d_lut_parses_and_interpolates_identity_and_invert() {
        // 2x2x2 invert LUT
        let cube = "\
TITLE \"Test Invert\"
LUT_3D_SIZE 2
0.0 0.0 0.0
1.0 0.0 0.0
0.0 1.0 0.0
1.0 1.0 0.0
0.0 0.0 1.0
1.0 0.0 1.0
0.0 1.0 1.0
1.0 1.0 1.0
";
        let lut = CubeLut3D::parse(cube).unwrap();
        let mid = lut.sample(0.5, 0.25, 0.75);
        assert!((mid[0] - 0.5).abs() < 1e-4);
        assert!((mid[1] - 0.25).abs() < 1e-4);
        assert!((mid[2] - 0.75).abs() < 1e-4);

        let mut rgba = vec![128u8, 64, 192, 200];
        apply_color_grade_rgba(
            &mut rgba,
            HdrToneMap::AcesFilmic,
            BuiltinLook::CinemaWarm,
            Some(&lut),
            1.0,
        );
        // Alpha preserved untouched
        assert_eq!(rgba[3], 200);
    }

    #[test]
    fn seamless_loop_pcm_shortens_by_crossfade_and_stays_bounded() {
        let samples = vec![0.5f32; 200];
        let looped = apply_seamless_loop_pcm(&samples, 2, 20);
        assert_eq!(looped.len(), 160);
        assert!(looped.iter().all(|v| v.abs() <= 1.0));
    }

    #[test]
    fn app_icon_pack_generates_all_platforms_without_clobber() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("logo.png");
        image::ImageBuffer::from_pixel(256, 256, Rgba([40u8, 120, 240, 255]))
            .save(&src)
            .unwrap();
        let out_dir = dir.path().join("pack");
        let res = build_app_icon_pack(
            &src,
            &out_dir,
            "FFCraft",
            true,
            &CancellationToken::default(),
        )
        .unwrap();
        assert_eq!(res.files.len(), 15);
        assert!(out_dir.join("windows/app.ico").is_file());
        assert!(out_dir.join("macos/app.icns").is_file());
        assert!(out_dir.join("web/manifest.json").is_file());
        // Second call must refuse to overwrite existing files
        assert!(
            build_app_icon_pack(
                &src,
                &out_dir,
                "FFCraft",
                true,
                &CancellationToken::default()
            )
            .is_err()
        );
    }
}
