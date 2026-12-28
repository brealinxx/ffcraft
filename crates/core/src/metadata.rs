//! Safe core orchestration for ExifTool-grade metadata inspection, lossless selective scrubbing,
//! and pure-Rust icon/extended image exports (`ICO`, `ICNS`, `AVIF`, `BMP`, `TIFF`, `SVG` inputs).
//! Every write goes to a unique temporary file in the destination folder and commits atomically via
//! `persist_noclobber` (never overwriting existing files).

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{Cancellation, Format, Outcome, Result, Settings};

/// Inspect metadata for any supported image, PDF, video, or audio file via `libff`.
pub fn inspect_metadata(
    engine: &libff::Engine,
    path: &Path,
    cancel: &Cancellation,
) -> Result<libff::MetadataReport> {
    crate::ensure_platform_image_decoders();
    cancel.check()?;
    engine
        .inspect_metadata(path)
        .map_err(|e| e.to_string())?
        .wait_with(|| cancel.is_cancelled(), |_| {})
        .map_err(|e| e.to_string())
}

/// Losslessly strip selected metadata into `output` without ever overwriting an existing file.
pub fn strip_metadata(
    engine: &libff::Engine,
    input: &Path,
    output: &Path,
    options: libff::MetadataStripOptions,
    cancel: &Cancellation,
) -> Result<libff::MetadataStripResult> {
    crate::ensure_platform_image_decoders();
    cancel.check()?;
    if output.exists() {
        return Err(format!(
            "输出已存在，不覆盖 / Output exists: {}",
            output.display()
        ));
    }
    let parent = output
        .parent()
        .ok_or_else(|| "输出路径缺少父目录 / Missing output parent".to_owned())?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let ext = output.extension().and_then(|e| e.to_str()).unwrap_or("bin");
    let tmp = tempfile::Builder::new()
        .prefix(".ffcraft-meta-")
        .suffix(&format!(".{ext}"))
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?;
    let tmp_path = tmp.into_temp_path();
    let mut inner_opts = options;
    inner_opts.overwrite = true;

    let mut res = engine
        .strip_metadata(input, &tmp_path, inner_opts)
        .map_err(|e| e.to_string())?
        .wait_with(|| cancel.is_cancelled(), |_| {})
        .map_err(|e| e.to_string())?;
    crate::ensure_platform_image_decoders();
    cancel.check()?;

    tmp_path.persist_noclobber(output).map_err(|e| {
        format!(
            "输出提交失败（不覆盖已有文件） / Commit failed: {}",
            e.error
        )
    })?;
    res.output = output.to_string_lossy().into_owned();
    Ok(res)
}

/// Build a safe default non-colliding output path for a scrubbed copy (e.g. `<name>_clean.<ext>`).
pub fn default_clean_output_path(input: &Path, output_dir: Option<&Path>) -> Result<PathBuf> {
    let dir = match output_dir {
        Some(d) => d.to_path_buf(),
        None => input
            .parent()
            .ok_or("缺少输入目录 / Missing input directory")?
            .join("FFCraft-output"),
    };
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("media");
    let ext = input.extension().and_then(|s| s.to_str()).unwrap_or("bin");
    let base = dir.join(format!("{stem}_FFCraft_clean.{ext}"));
    if !base.exists() {
        return Ok(base);
    }
    for n in 2..=9999 {
        let candidate = dir.join(format!("{stem}_FFCraft_clean_{n}.{ext}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err("无法生成唯一输出文件名 / Could not allocate unique clean filename".into())
}

/// Returns true when the conversion should run through `libff`'s pure-Rust/WIC raster/icon engine
/// (Windows ICO, Apple ICNS, AVIF, JXR, BMP, TIFF, TGA, QOI, DDS, KTX2, or WIC/SVG/ICNS/ICO inputs).
pub fn should_use_rust_image_pipeline(input: &Path, settings: &Settings) -> bool {
    if matches!(
        settings.format,
        Format::Ico
            | Format::Icns
            | Format::Avif
            | Format::Jxr
            | Format::Bmp
            | Format::Tiff
            | Format::Tga
            | Format::Qoi
            | Format::Dds
            | Format::Ktx2
    ) {
        return true;
    }
    if settings.format.mode() != crate::Mode::Image {
        return false;
    }
    if settings.texture.is_active() {
        return true;
    }
    let ext = input
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    // Route formats decoded by `image` + `resvg` + `gpu_texture` + Windows WIC (`.jxr`/`.wdp`/`.hdp`).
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
        // Keep lossy WebP on FFmpeg's libwebp (staged via temp PNG) so lossy quality & target size work.
        if settings.format == Format::Webp && !settings.webp_lossless {
            return false;
        }
        return true;
    }
    // Use pure-Rust pipeline when user explicitly chose an alpha background fill color for opaque targets
    // (fixes transparent PNG -> JPEG black background!) while keeping lossy WebP on FFmpeg libwebp.
    !settings.image_bg_color.trim().is_empty()
        && !(settings.format == Format::Webp && !settings.webp_lossless)
        && settings.watermark_path.trim().is_empty()
        && settings.text_watermark.trim().is_empty()
        && settings.blur_region.is_none()
        && settings.image_target_kib <= 0.0
}

/// Execute pure-Rust icon/raster conversion with unique temp file + verification + `persist_noclobber`.
pub fn process_raster_image_native(
    engine: &libff::Engine,
    input: &Path,
    output: &Path,
    settings: &Settings,
    cancel: &Cancellation,
    mut on_progress: impl FnMut(f64),
) -> Result<Outcome> {
    crate::ensure_platform_image_decoders();
    cancel.check()?;
    if output.exists() {
        return Err(format!(
            "输出已存在，不覆盖 / Output exists: {}",
            output.display()
        ));
    }
    let parent = output
        .parent()
        .ok_or_else(|| "输出路径缺少父目录 / Missing output parent".to_owned())?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let ext = settings.format.extension();
    let tmp = tempfile::Builder::new()
        .prefix(".ffcraft-img-")
        .suffix(&format!(".{ext}"))
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?;
    let tmp_path = tmp.into_temp_path();

    let quality = match settings.goal {
        crate::Goal::Quality(q) => q.clamp(1, 100),
        _ => 85,
    };
    let bg_rgb = if !settings.image_bg_color.trim().is_empty() {
        libff::parse_hex_rgb(&settings.image_bg_color)
    } else {
        None
    };
    let mut icon = settings.icon.clone();
    if icon.background_rgb.is_none() {
        icon.background_rgb = bg_rgb;
    }
    let build_raster_opts = |format: libff::RasterFormat| libff::RasterImageOptions {
        format,
        quality,
        png_level: settings.png_level,
        webp_lossless: settings.webp_lossless,
        max_width: (settings.max_width != 0).then_some(settings.max_width),
        max_height: (settings.max_height != 0).then_some(settings.max_height),
        crop: libff::CropMargins {
            top: settings.crop.top,
            bottom: settings.crop.bottom,
            left: settings.crop.left,
            right: settings.crop.right,
        },
        rotation: match settings.rotation {
            crate::Rotation::None => libff::VideoRotation::None,
            crate::Rotation::Rotate90 => libff::VideoRotation::Rotate90,
            crate::Rotation::Rotate180 => libff::VideoRotation::Rotate180,
            crate::Rotation::Rotate270 => libff::VideoRotation::Rotate270,
        },
        flip_horizontal: settings.flip_h,
        flip_vertical: settings.flip_v,
        grayscale: settings.grayscale,
        brightness: settings.brightness,
        contrast: settings.contrast,
        saturation: settings.saturation,
        sharpen: match settings.sharpen {
            crate::Sharpen::Off => libff::SharpenMode::Off,
            crate::Sharpen::Light => libff::SharpenMode::Light,
            crate::Sharpen::Medium => libff::SharpenMode::Medium,
            crate::Sharpen::Strong => libff::SharpenMode::Strong,
            crate::Sharpen::Adaptive => libff::SharpenMode::Adaptive,
        },
        background_rgb: bg_rgb,
        icon: icon.clone(),
        texture: settings.texture.clone(),
        overwrite: true,
    };

    if matches!(settings.format, Format::Dds | Format::Ktx2) {
        let raster_opts = build_raster_opts(libff::RasterFormat::Png);
        let mut gpu_opts = settings.gpu_texture.clone();
        gpu_opts.texture = settings.texture.clone();
        let res = libff::encode_gpu_texture_with_raster(
            input,
            &tmp_path,
            settings.format == Format::Ktx2,
            Some(&raster_opts),
            &gpu_opts,
            true,
            &cancel.libff_token(),
        )
        .map_err(|e| e.to_string())?;
        on_progress(1.0);
        crate::ensure_platform_image_decoders();
        cancel.check()?;
        if fs::metadata(&tmp_path).map(|m| m.len()).unwrap_or(0) == 0 {
            return Err("生成的 GPU 压缩纹理文件为空 / Generated GPU texture is empty".into());
        }
        tmp_path.persist_noclobber(output).map_err(|e| {
            format!(
                "输出提交失败（不覆盖已有文件） / Commit failed: {}",
                e.error
            )
        })?;
        return Ok(Outcome::Completed {
            output: output.to_path_buf(),
            bytes: res.bytes,
            warning: None,
        });
    }

    let format = match settings.format {
        Format::Ico => libff::RasterFormat::Ico,
        Format::Icns => libff::RasterFormat::Icns,
        Format::Avif => libff::RasterFormat::Avif,
        Format::Jxr => libff::RasterFormat::Jxr,
        Format::Bmp => libff::RasterFormat::Bmp,
        Format::Tiff => libff::RasterFormat::Tiff,
        Format::Tga => libff::RasterFormat::Tga,
        Format::Qoi => libff::RasterFormat::Qoi,
        Format::Png => libff::RasterFormat::Png,
        Format::Jpeg => libff::RasterFormat::Jpeg,
        Format::Webp => libff::RasterFormat::Webp,
        _ => return Err("不支持的图像导出格式 / Unsupported raster format".into()),
    };

    let target_bytes = (settings.image_target_kib > 0.0
        && !matches!(settings.format, Format::Ico | Format::Icns))
    .then_some(settings.image_target_kib * 1024.0);

    let final_bytes = if let Some(target) = target_bytes {
        let lossy = matches!(settings.format, Format::Jpeg | Format::Jxr | Format::Avif);
        let src_h = libff::probe_raster_image(input)
            .map(|i| i.height)
            .unwrap_or(0);
        let base_h = if settings.max_height == 0 {
            src_h
        } else if src_h > 0 {
            settings.max_height.min(src_h)
        } else {
            settings.max_height
        };
        let cand_tmp = tempfile::Builder::new()
            .prefix(".ffcraft-img-cand-")
            .suffix(&format!(".{ext}"))
            .tempfile_in(parent)
            .map_err(|e| e.to_string())?;
        let cand_path = cand_tmp.into_temp_path();
        let mut best_bytes = u64::MAX;
        let mut best_quality = 0i32;
        let mut attempt = 0u32;
        let max_q = i32::from(quality.clamp(1, 100));

        for level in 0..6 {
            cancel.check()?;
            let mut cur_max_h = (settings.max_height != 0).then_some(settings.max_height);
            if level > 0 {
                if !settings.allow_image_resize || base_h <= 128 {
                    break;
                }
                let scaled = ((f64::from(base_h) * 0.75_f64.powi(level)) as u32).max(128);
                if cur_max_h.is_some_and(|h| scaled >= h) {
                    break;
                }
                cur_max_h = Some(scaled);
            }
            let (mut low, mut high) = (1i32, max_q);
            let mut q = high;
            for _ in 0..7 {
                cancel.check()?;
                attempt += 1;
                on_progress((f64::from(attempt) / 24.0).min(0.95));
                let mut opts = build_raster_opts(format);
                opts.quality = q as u8;
                opts.max_height = cur_max_h;
                if settings.format == Format::Png {
                    opts.png_level = 9;
                }
                let res = engine
                    .convert_raster_image(input, &cand_path, opts)
                    .map_err(|e| e.to_string())?
                    .wait_with(|| cancel.is_cancelled(), |_| {})
                    .map_err(|e| e.to_string())?;
                if res.bytes == 0 {
                    return Err("空图片 / Empty image output".into());
                }
                let fits = res.bytes as f64 <= target;
                if (fits && (best_bytes as f64 > target || q > best_quality))
                    || (best_bytes as f64 > target && res.bytes < best_bytes)
                {
                    fs::copy(&cand_path, &tmp_path).map_err(|e| e.to_string())?;
                    best_bytes = res.bytes;
                    best_quality = q;
                }
                if fits {
                    low = q + 1;
                } else {
                    high = q - 1;
                }
                if !lossy || low > high {
                    break;
                }
                q = (low + high) / 2;
            }
            if best_bytes as f64 <= target {
                break;
            }
        }
        on_progress(1.0);
        if best_bytes == u64::MAX {
            return Err("自动压缩未能生成有效输出 / Auto-compress produced no output".into());
        }
        best_bytes
    } else {
        let opts = build_raster_opts(format);
        let result = engine
            .convert_raster_image(input, &tmp_path, opts)
            .map_err(|e| e.to_string())?
            .wait_with(
                || cancel.is_cancelled(),
                |p| {
                    if let Some(f) = p.fraction {
                        on_progress(f);
                    }
                },
            )
            .map_err(|e| e.to_string())?;
        result.bytes
    };
    crate::ensure_platform_image_decoders();
    cancel.check()?;

    // Verify output is readable before atomic commit (skip heavy re-decode for AVIF if decoder absent)
    if !matches!(settings.format, Format::Avif) {
        let _ = libff::probe_raster_image(&tmp_path).map_err(|e| e.to_string())?;
    } else if fs::metadata(&tmp_path).map(|m| m.len()).unwrap_or(0) == 0 {
        return Err("生成的 AVIF 文件为空 / Generated AVIF is empty".into());
    }

    tmp_path.persist_noclobber(output).map_err(|e| {
        format!(
            "输出提交失败（不覆盖已有文件） / Commit failed: {}",
            e.error
        )
    })?;
    let warning = target_bytes
        .filter(|target| final_bytes as f64 > *target)
        .map(|_| "未达到目标体积 / Target size exceeded".into());
    Ok(Outcome::Completed {
        output: output.to_path_buf(),
        bytes: final_bytes,
        warning,
    })
}
