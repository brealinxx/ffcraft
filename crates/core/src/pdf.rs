//! Safe, non-destructive PDF workflow orchestration built over `libff::Engine`.
//!
//! Every single-file PDF output writes to a private `.ffcraft-pdf-*` temp file
//! inside the destination directory, verifies the saved PDF via `probe_pdf`,
//! calls `sync_all`, and commits atomically via `persist_noclobber`.

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{Cancellation, PdfAction, Result, Settings, libff};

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

fn commit_verified_pdf(
    engine: &libff::Engine,
    temporary: tempfile::TempPath,
    output: &Path,
    cancel: &Cancellation,
) -> Result<libff::PdfFileResult> {
    cancel.check()?;
    let verified = engine.probe_pdf(&temporary).map_err(|e| e.to_string())?;
    if verified.bytes == 0 || verified.page_count == 0 {
        return Err("PDF 输出校验失败 / PDF output validation failed".into());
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
    Ok(libff::PdfFileResult {
        output: output.to_path_buf(),
        bytes: verified.bytes,
        page_count: verified.page_count,
    })
}

fn temp_pdf_in(parent: &Path, prefix: &str) -> Result<tempfile::TempPath> {
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    Ok(tempfile::Builder::new()
        .prefix(prefix)
        .suffix(".pdf")
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?
        .into_temp_path())
}

pub fn pdf_probe(engine: &libff::Engine, path: &Path) -> Result<libff::PdfInfo> {
    engine.probe_pdf(path).map_err(|e| e.to_string())
}

pub fn pdf_compress(
    engine: &libff::Engine,
    input: &Path,
    output: &Path,
    options: libff::PdfCompressOptions,
    cancel: &Cancellation,
    mut on_progress: impl FnMut(f64),
) -> Result<libff::PdfFileResult> {
    cancel.check()?;
    check_output_safe(output, &[input])?;
    let temporary = temp_pdf_in(output_parent(output)?, ".ffcraft-pdf-cmp-")?;
    engine
        .compress_pdf(input.to_path_buf(), temporary.to_path_buf(), options)
        .map_err(|e| e.to_string())?
        .wait_with(
            || cancel.is_cancelled(),
            |p| {
                if let Some(f) = p.fraction {
                    on_progress(f.clamp(0.0, 1.0));
                }
            },
        )
        .map_err(|e| e.to_string())?;
    commit_verified_pdf(engine, temporary, output, cancel)
}

pub fn pdf_merge(
    engine: &libff::Engine,
    inputs: &[PathBuf],
    output: &Path,
    options: libff::PdfMergeOptions,
    cancel: &Cancellation,
    mut on_progress: impl FnMut(f64),
) -> Result<libff::PdfFileResult> {
    cancel.check()?;
    let refs: Vec<&Path> = inputs.iter().map(PathBuf::as_path).collect();
    check_output_safe(output, &refs)?;
    let temporary = temp_pdf_in(output_parent(output)?, ".ffcraft-pdf-merge-")?;
    engine
        .merge_pdfs(inputs.to_vec(), temporary.to_path_buf(), options)
        .map_err(|e| e.to_string())?
        .wait_with(
            || cancel.is_cancelled(),
            |p| {
                if let Some(f) = p.fraction {
                    on_progress(f.clamp(0.0, 1.0));
                }
            },
        )
        .map_err(|e| e.to_string())?;
    commit_verified_pdf(engine, temporary, output, cancel)
}

pub fn pdf_extract_pages(
    engine: &libff::Engine,
    input: &Path,
    output: &Path,
    page_range: &str,
    strip_metadata: bool,
    cancel: &Cancellation,
    mut on_progress: impl FnMut(f64),
) -> Result<libff::PdfFileResult> {
    cancel.check()?;
    check_output_safe(output, &[input])?;
    let temporary = temp_pdf_in(output_parent(output)?, ".ffcraft-pdf-ext-")?;
    engine
        .extract_pdf_pages(
            input.to_path_buf(),
            temporary.to_path_buf(),
            page_range.to_owned(),
            strip_metadata,
        )
        .map_err(|e| e.to_string())?
        .wait_with(
            || cancel.is_cancelled(),
            |p| {
                if let Some(f) = p.fraction {
                    on_progress(f.clamp(0.0, 1.0));
                }
            },
        )
        .map_err(|e| e.to_string())?;
    commit_verified_pdf(engine, temporary, output, cancel)
}

pub fn pdf_split(
    engine: &libff::Engine,
    input: &Path,
    output_dir: &Path,
    prefix: &str,
    options: libff::PdfSplitOptions,
    cancel: &Cancellation,
    mut on_progress: impl FnMut(f64),
) -> Result<libff::PdfBatchResult> {
    cancel.check()?;
    engine
        .split_pdf(
            input.to_path_buf(),
            output_dir.to_path_buf(),
            prefix.to_owned(),
            options,
        )
        .map_err(|e| e.to_string())?
        .wait_with(
            || cancel.is_cancelled(),
            |p| {
                if let Some(f) = p.fraction {
                    on_progress(f.clamp(0.0, 1.0));
                }
            },
        )
        .map_err(|e| e.to_string())
}

pub fn pdf_to_images(
    engine: &libff::Engine,
    input: &Path,
    output_dir: &Path,
    options: libff::PdfToImagesOptions,
    cancel: &Cancellation,
    mut on_progress: impl FnMut(f64),
) -> Result<libff::PdfRenderResult> {
    cancel.check()?;
    engine
        .pdf_to_images(input.to_path_buf(), output_dir.to_path_buf(), options)
        .map_err(|e| e.to_string())?
        .wait_with(
            || cancel.is_cancelled(),
            |p| {
                if let Some(f) = p.fraction {
                    on_progress(f.clamp(0.0, 1.0));
                }
            },
        )
        .map_err(|e| e.to_string())
}

pub fn images_to_pdf(
    engine: &libff::Engine,
    inputs: &[PathBuf],
    output: &Path,
    options: libff::ImagesToPdfOptions,
    cancel: &Cancellation,
    mut on_progress: impl FnMut(f64),
) -> Result<libff::PdfFileResult> {
    cancel.check()?;
    let refs: Vec<&Path> = inputs.iter().map(PathBuf::as_path).collect();
    check_output_safe(output, &refs)?;
    let temporary = temp_pdf_in(output_parent(output)?, ".ffcraft-img2pdf-")?;
    engine
        .images_to_pdf(inputs.to_vec(), temporary.to_path_buf(), options)
        .map_err(|e| e.to_string())?
        .wait_with(
            || cancel.is_cancelled(),
            |p| {
                if let Some(f) = p.fraction {
                    on_progress(f.clamp(0.0, 1.0));
                }
            },
        )
        .map_err(|e| e.to_string())?;
    commit_verified_pdf(engine, temporary, output, cancel)
}

pub fn pdf_rotate(
    engine: &libff::Engine,
    input: &Path,
    output: &Path,
    options: libff::PdfRotateOptions,
    cancel: &Cancellation,
    mut on_progress: impl FnMut(f64),
) -> Result<libff::PdfFileResult> {
    cancel.check()?;
    check_output_safe(output, &[input])?;
    let temporary = temp_pdf_in(output_parent(output)?, ".ffcraft-pdf-rot-")?;
    engine
        .rotate_pdf(input.to_path_buf(), temporary.to_path_buf(), options)
        .map_err(|e| e.to_string())?
        .wait_with(
            || cancel.is_cancelled(),
            |p| {
                if let Some(f) = p.fraction {
                    on_progress(f.clamp(0.0, 1.0));
                }
            },
        )
        .map_err(|e| e.to_string())?;
    commit_verified_pdf(engine, temporary, output, cancel)
}

pub fn pdf_delete_pages(
    engine: &libff::Engine,
    input: &Path,
    output: &Path,
    options: libff::PdfDeletePagesOptions,
    cancel: &Cancellation,
    mut on_progress: impl FnMut(f64),
) -> Result<libff::PdfFileResult> {
    cancel.check()?;
    check_output_safe(output, &[input])?;
    let temporary = temp_pdf_in(output_parent(output)?, ".ffcraft-pdf-del-")?;
    engine
        .delete_pdf_pages(input.to_path_buf(), temporary.to_path_buf(), options)
        .map_err(|e| e.to_string())?
        .wait_with(
            || cancel.is_cancelled(),
            |p| {
                if let Some(f) = p.fraction {
                    on_progress(f.clamp(0.0, 1.0));
                }
            },
        )
        .map_err(|e| e.to_string())?;
    commit_verified_pdf(engine, temporary, output, cancel)
}

pub fn pdf_extract_images(
    engine: &libff::Engine,
    input: &Path,
    output_dir: &Path,
    options: libff::PdfExtractImagesOptions,
    cancel: &Cancellation,
    mut on_progress: impl FnMut(f64),
) -> Result<libff::PdfRenderResult> {
    cancel.check()?;
    engine
        .extract_pdf_images(input.to_path_buf(), output_dir.to_path_buf(), options)
        .map_err(|e| e.to_string())?
        .wait_with(
            || cancel.is_cancelled(),
            |p| {
                if let Some(f) = p.fraction {
                    on_progress(f.clamp(0.0, 1.0));
                }
            },
        )
        .map_err(|e| e.to_string())
}

pub fn pdf_watermark(
    engine: &libff::Engine,
    input: &Path,
    output: &Path,
    options: libff::PdfWatermarkOptions,
    cancel: &Cancellation,
    mut on_progress: impl FnMut(f64),
) -> Result<libff::PdfFileResult> {
    cancel.check()?;
    check_output_safe(output, &[input])?;
    let temporary = temp_pdf_in(output_parent(output)?, ".ffcraft-pdf-wm-")?;
    engine
        .watermark_pdf(input.to_path_buf(), temporary.to_path_buf(), options)
        .map_err(|e| e.to_string())?
        .wait_with(
            || cancel.is_cancelled(),
            |p| {
                if let Some(f) = p.fraction {
                    on_progress(f.clamp(0.0, 1.0));
                }
            },
        )
        .map_err(|e| e.to_string())?;
    commit_verified_pdf(engine, temporary, output, cancel)
}

/// Dispatch a single queued file in `Mode::Pdf` using its configured `PdfSettings`.
pub(crate) fn process_pdf_single(
    engine: &libff::Engine,
    input: &Path,
    planned_output: &Path,
    settings: &Settings,
    cancel: &Cancellation,
    mut on_progress: impl FnMut(f64),
) -> Result<crate::Outcome> {
    let p = &settings.pdf;
    let out_dir = output_parent(planned_output)?;
    let stem = planned_output
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("pdf_output");
    let opt_range = (!p.page_range.trim().is_empty()).then(|| p.page_range.trim().to_owned());

    match p.action {
        PdfAction::Compress => {
            let res = pdf_compress(
                engine,
                input,
                planned_output,
                libff::PdfCompressOptions {
                    level: p.compression,
                    jpeg_quality: (p.compression != libff::PdfCompressionLevel::Lossless)
                        .then_some(p.jpeg_quality),
                    max_image_dim: (p.max_image_dim > 0).then_some(p.max_image_dim),
                    strip_metadata: settings.clear_metadata,
                },
                cancel,
                on_progress,
            )?;
            Ok(crate::Outcome::Completed {
                output: res.output,
                bytes: res.bytes,
                warning: None,
            })
        }
        PdfAction::Split => {
            if let Some(range) = opt_range {
                let res = pdf_extract_pages(
                    engine,
                    input,
                    planned_output,
                    &range,
                    settings.clear_metadata,
                    cancel,
                    on_progress,
                )?;
                Ok(crate::Outcome::Completed {
                    output: res.output,
                    bytes: res.bytes,
                    warning: None,
                })
            } else {
                let target_dir = out_dir.join(stem);
                let batch = pdf_split(
                    engine,
                    input,
                    &target_dir,
                    stem,
                    libff::PdfSplitOptions {
                        page_range: None,
                        pages_per_file: p.pages_per_file.max(1),
                        strip_metadata: settings.clear_metadata,
                    },
                    cancel,
                    on_progress,
                )?;
                let total_bytes = batch.outputs.iter().map(|o| o.bytes).sum();
                let first_out = batch
                    .outputs
                    .first()
                    .map(|o| o.output.clone())
                    .unwrap_or(target_dir);
                Ok(crate::Outcome::Completed {
                    output: first_out,
                    bytes: total_bytes,
                    warning: None,
                })
            }
        }
        PdfAction::ToImages => {
            let target_dir = out_dir.join(stem);
            let rendered = pdf_to_images(
                engine,
                input,
                &target_dir,
                libff::PdfToImagesOptions {
                    format: p.image_format,
                    dpi: p.dpi,
                    quality: p.jpeg_quality,
                    page_range: opt_range,
                    prefix: stem.to_owned(),
                },
                cancel,
                on_progress,
            )?;
            let total_bytes = rendered.images.iter().map(|i| i.bytes).sum();
            let first_out = rendered
                .images
                .first()
                .map(|i| i.path.clone())
                .unwrap_or(target_dir);
            Ok(crate::Outcome::Completed {
                output: first_out,
                bytes: total_bytes,
                warning: None,
            })
        }
        PdfAction::FromImages => {
            let res = images_to_pdf(
                engine,
                &[input.to_path_buf()],
                planned_output,
                libff::ImagesToPdfOptions {
                    page_size: p.page_size,
                    orientation: p.orientation,
                    margin_pt: p.margin_pt,
                    jpeg_quality: p.jpeg_quality,
                },
                cancel,
                on_progress,
            )?;
            Ok(crate::Outcome::Completed {
                output: res.output,
                bytes: res.bytes,
                warning: None,
            })
        }
        PdfAction::Merge => {
            // Single-file fallback if only one file was dispatched individually: copy/optimize.
            let res = pdf_compress(
                engine,
                input,
                planned_output,
                libff::PdfCompressOptions {
                    level: libff::PdfCompressionLevel::Lossless,
                    jpeg_quality: None,
                    max_image_dim: None,
                    strip_metadata: settings.clear_metadata,
                },
                cancel,
                &mut on_progress,
            )?;
            Ok(crate::Outcome::Completed {
                output: res.output,
                bytes: res.bytes,
                warning: Some(
                    "合并需要选中 2 个及以上文件，已按单文件无损优化导出 / Merging requires 2+ files; exported single optimized PDF"
                        .into(),
                ),
            })
        }
        PdfAction::Rotate => {
            let res = pdf_rotate(
                engine,
                input,
                planned_output,
                libff::PdfRotateOptions {
                    rotation: p.rotation,
                    page_range: opt_range,
                    strip_metadata: settings.clear_metadata,
                },
                cancel,
                on_progress,
            )?;
            Ok(crate::Outcome::Completed {
                output: res.output,
                bytes: res.bytes,
                warning: None,
            })
        }
        PdfAction::DeletePages => {
            let res = pdf_delete_pages(
                engine,
                input,
                planned_output,
                libff::PdfDeletePagesOptions {
                    page_range: p.page_range.clone(),
                    strip_metadata: settings.clear_metadata,
                },
                cancel,
                on_progress,
            )?;
            Ok(crate::Outcome::Completed {
                output: res.output,
                bytes: res.bytes,
                warning: None,
            })
        }
        PdfAction::ExtractImages => {
            let target_dir = out_dir.join(stem);
            let extracted = pdf_extract_images(
                engine,
                input,
                &target_dir,
                libff::PdfExtractImagesOptions {
                    format: p.image_format,
                    quality: p.jpeg_quality,
                    prefix: stem.to_owned(),
                },
                cancel,
                on_progress,
            )?;
            let total_bytes = extracted.images.iter().map(|i| i.bytes).sum();
            let first_out = extracted
                .images
                .first()
                .map(|i| i.path.clone())
                .unwrap_or(target_dir);
            Ok(crate::Outcome::Completed {
                output: first_out,
                bytes: total_bytes,
                warning: None,
            })
        }
        PdfAction::Watermark => {
            let res = pdf_watermark(
                engine,
                input,
                planned_output,
                libff::PdfWatermarkOptions {
                    text: p.watermark_text.clone(),
                    page_numbers: p.page_numbers,
                    opacity: p.watermark_opacity,
                    font_size: p.watermark_font_size,
                    angle_deg: p.watermark_angle,
                    page_range: opt_range,
                    strip_metadata: settings.clear_metadata,
                },
                cancel,
                on_progress,
            )?;
            Ok(crate::Outcome::Completed {
                output: res.output,
                bytes: res.bytes,
                warning: None,
            })
        }
    }
}
