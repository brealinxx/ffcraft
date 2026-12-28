use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
};

use crate::{
    capabilities::CapabilityRegistry,
    config::{
        AudioPreviewChunk, AudioWaveformSummary, ConcatOptions, ContactSheetOptions, CropMargins,
        EngineConfig, ExtractFramesOptions, ExtractFramesResult, ExtractSubtitleOptions,
        ImagesToVideoOptions, PreviewPair, ProbeOptions, ReverseOptions, SilenceReport,
        StackVideosOptions, StreamPreviewOptions, TranscodeOptions, TrimSegmentsOptions,
    },
    error::{Error, ErrorKind, Result},
    format::ProbeReport,
    hardware::HardwareSupport,
    icons::{self, RasterImageOptions, RasterImageResult},
    metadata::{self, MetadataReport, MetadataStripOptions, MetadataStripResult},
    pdf::{
        self, ImagesToPdfOptions, PdfBatchResult, PdfCompressOptions, PdfDeletePagesOptions,
        PdfExtractImagesOptions, PdfFileResult, PdfInfo, PdfMergeOptions, PdfRenderResult,
        PdfRotateOptions, PdfSplitOptions, PdfToImagesOptions, PdfWatermarkOptions,
    },
    progress::{Progress, ProgressPhase},
    scheduler::Scheduler,
    task::{
        CancellationToken, TaskEvent, TaskHandle, TaskId, TaskReporter, TaskSnapshot, TaskState,
    },
};

#[cfg(not(feature = "native-ffmpeg"))]
use crate::capabilities::Edition;

#[derive(Clone, Debug)]
pub struct EngineRuntime {
    pub backend: String,
    pub ffmpeg_versions: BTreeMap<String, String>,
    pub capabilities: CapabilityRegistry,
    pub hardware: HardwareSupport,
    pub has_libass: bool,
}

#[derive(Clone, Debug)]
pub struct TranscodeResult {
    pub output: PathBuf,
    pub bytes: u64,
}

pub(crate) trait Backend: Send + Sync {
    fn runtime(&self) -> EngineRuntime;

    fn probe(
        &self,
        path: &Path,
        options: &ProbeOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<ProbeReport>;

    fn transcode(
        &self,
        input: &Path,
        output: &Path,
        options: &TranscodeOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult>;

    fn render_preview_pair(
        &self,
        input: &Path,
        timestamp_seconds: f64,
        options: &TranscodeOptions,
        max_dimension: u32,
        cancel: &CancellationToken,
    ) -> Result<PreviewPair>;

    #[allow(clippy::too_many_arguments)]
    fn stream_preview(
        &self,
        input: &Path,
        start_seconds: f64,
        end_seconds: Option<f64>,
        options: &TranscodeOptions,
        max_dimension: u32,
        stream_options: &StreamPreviewOptions,
        cancel: &CancellationToken,
        on_frame: &mut dyn FnMut(PreviewPair) -> bool,
    ) -> Result<()>;

    fn detect_crop(
        &self,
        input: &Path,
        sample_seconds: f64,
        cancel: &CancellationToken,
    ) -> Result<CropMargins>;

    fn stream_audio_preview(
        &self,
        input: &Path,
        start_seconds: f64,
        end_seconds: Option<f64>,
        options: &TranscodeOptions,
        cancel: &CancellationToken,
        on_chunk: &mut dyn FnMut(AudioPreviewChunk) -> bool,
    ) -> Result<()>;

    fn analyze_audio_preview(
        &self,
        input: &Path,
        options: &TranscodeOptions,
        bins: usize,
        cancel: &CancellationToken,
    ) -> Result<AudioWaveformSummary>;

    fn detect_silence(
        &self,
        input: &Path,
        threshold_db: f32,
        min_silence_seconds: f64,
        cancel: &CancellationToken,
    ) -> Result<SilenceReport>;

    fn concat(
        &self,
        inputs: &[PathBuf],
        output: &Path,
        options: &ConcatOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult>;

    fn extract_frames(
        &self,
        input: &Path,
        output_dir: &Path,
        options: &ExtractFramesOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<ExtractFramesResult>;

    fn image_audio_to_video(
        &self,
        image: &Path,
        audio: &Path,
        output: &Path,
        options: &TranscodeOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult>;

    fn contact_sheet(
        &self,
        input: &Path,
        output: &Path,
        options: &ContactSheetOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult>;

    fn images_to_video(
        &self,
        images: &[PathBuf],
        output: &Path,
        options: &ImagesToVideoOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult>;

    fn trim_segments(
        &self,
        input: &Path,
        output: &Path,
        options: &TrimSegmentsOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult>;

    fn reverse_media(
        &self,
        input: &Path,
        output: &Path,
        options: &ReverseOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult>;

    fn stack_videos(
        &self,
        first: &Path,
        second: &Path,
        output: &Path,
        options: &StackVideosOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult>;

    fn extract_subtitle(
        &self,
        input: &Path,
        output: &Path,
        options: &ExtractSubtitleOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult>;
}

struct EngineInner {
    backend: Arc<dyn Backend>,
    scheduler: Arc<Scheduler>,
    probe_scheduler: Arc<Scheduler>,
    stack_size: usize,
    probe_options: ProbeOptions,
    next_task: AtomicU64,
    tasks: Mutex<BTreeMap<TaskId, Arc<Mutex<TaskSnapshot>>>>,
}

#[derive(Clone)]
pub struct Engine {
    inner: Arc<EngineInner>,
}

impl Engine {
    pub fn new(config: EngineConfig) -> Result<Self> {
        let concurrency = config.performance.max_concurrent_tasks.get();
        if concurrency == 0 {
            return Err(Error::configuration(
                "并发任务数必须大于零 / Concurrent task count must be positive",
            ));
        }

        #[cfg(feature = "native-ffmpeg")]
        let backend: Arc<dyn Backend> = Arc::new(crate::native::NativeFfmpegRuntime::new(&config)?);
        #[cfg(not(feature = "native-ffmpeg"))]
        let backend: Arc<dyn Backend> = Arc::new(UnavailableBackend {
            edition: config.edition,
        });

        Ok(Self {
            inner: Arc::new(EngineInner {
                backend,
                scheduler: Arc::new(Scheduler::new(concurrency)),
                probe_scheduler: Arc::new(Scheduler::new(concurrency.max(4))),
                stack_size: config.performance.worker_stack_size,
                probe_options: config.probe,
                next_task: AtomicU64::new(1),
                tasks: Mutex::new(BTreeMap::new()),
            }),
        })
    }

    pub fn runtime(&self) -> EngineRuntime {
        self.inner.backend.runtime()
    }

    pub fn task(&self, id: TaskId) -> Option<TaskSnapshot> {
        self.inner
            .tasks
            .lock()
            .ok()?
            .get(&id)
            .and_then(|snapshot| snapshot.lock().ok().map(|snapshot| snapshot.clone()))
    }

    pub fn probe(&self, path: impl Into<PathBuf>) -> Result<TaskHandle<ProbeReport>> {
        let path = path.into();
        let backend = Arc::clone(&self.inner.backend);
        let options = self.inner.probe_options.clone();
        self.submit_probe("libff-probe", move |cancel, report| {
            backend.probe(&path, &options, &cancel, &report)
        })
    }

    pub fn probe_with(
        &self,
        path: impl Into<PathBuf>,
        options: ProbeOptions,
    ) -> Result<TaskHandle<ProbeReport>> {
        let path = path.into();
        let backend = Arc::clone(&self.inner.backend);
        self.submit_probe("libff-probe", move |cancel, report| {
            backend.probe(&path, &options, &cancel, &report)
        })
    }

    pub fn transcode(
        &self,
        input: impl Into<PathBuf>,
        output: impl Into<PathBuf>,
        options: TranscodeOptions,
    ) -> Result<TaskHandle<TranscodeResult>> {
        let input = input.into();
        let output = output.into();
        let backend = Arc::clone(&self.inner.backend);
        self.submit("libff-transcode", move |cancel, report| {
            backend.transcode(&input, &output, &options, &cancel, &report)
        })
    }

    /// Render a raw + filtered BGRA preview frame pair synchronously on the caller's thread.
    /// Runs outside the transcode scheduler so interactive preview stays responsive.
    pub fn render_preview_pair(
        &self,
        input: impl AsRef<Path>,
        timestamp_seconds: f64,
        options: &TranscodeOptions,
        max_dimension: u32,
        cancel: &CancellationToken,
    ) -> Result<PreviewPair> {
        self.inner.backend.render_preview_pair(
            input.as_ref(),
            timestamp_seconds,
            options,
            max_dimension,
            cancel,
        )
    }

    /// Stream sequential raw + filtered BGRA preview frames in-process without reopening the file
    /// or rebuilding filter graphs between frames. Loops cleanly within `[start_seconds, end_seconds]`.
    #[allow(clippy::too_many_arguments)]
    pub fn stream_preview(
        &self,
        input: impl AsRef<Path>,
        start_seconds: f64,
        end_seconds: Option<f64>,
        options: &TranscodeOptions,
        max_dimension: u32,
        cancel: &CancellationToken,
        on_frame: &mut dyn FnMut(PreviewPair) -> bool,
    ) -> Result<()> {
        self.stream_preview_with_options(
            input,
            start_seconds,
            end_seconds,
            options,
            max_dimension,
            &StreamPreviewOptions::default(),
            cancel,
            on_frame,
        )
    }

    /// Stream sequential BGRA preview frames with optional raw-only 60fps passthrough and
    /// live audio master-clock A/V synchronization.
    #[allow(clippy::too_many_arguments)]
    pub fn stream_preview_with_options(
        &self,
        input: impl AsRef<Path>,
        start_seconds: f64,
        end_seconds: Option<f64>,
        options: &TranscodeOptions,
        max_dimension: u32,
        stream_options: &StreamPreviewOptions,
        cancel: &CancellationToken,
        on_frame: &mut dyn FnMut(PreviewPair) -> bool,
    ) -> Result<()> {
        self.inner.backend.stream_preview(
            input.as_ref(),
            start_seconds,
            end_seconds,
            options,
            max_dimension,
            stream_options,
            cancel,
            on_frame,
        )
    }

    /// Detect black-bar crop margins around `sample_seconds` using FFmpeg's `cropdetect` filter.
    pub fn detect_crop(
        &self,
        input: impl AsRef<Path>,
        sample_seconds: f64,
        cancel: &CancellationToken,
    ) -> Result<CropMargins> {
        self.inner
            .backend
            .detect_crop(input.as_ref(), sample_seconds, cancel)
    }

    pub fn stream_audio_preview(
        &self,
        input: impl AsRef<Path>,
        start_seconds: f64,
        end_seconds: Option<f64>,
        options: &TranscodeOptions,
        cancel: &CancellationToken,
        on_chunk: &mut dyn FnMut(AudioPreviewChunk) -> bool,
    ) -> Result<()> {
        self.inner.backend.stream_audio_preview(
            input.as_ref(),
            start_seconds,
            end_seconds,
            options,
            cancel,
            on_chunk,
        )
    }

    pub fn analyze_audio_preview(
        &self,
        input: impl AsRef<Path>,
        options: &TranscodeOptions,
        bins: usize,
        cancel: &CancellationToken,
    ) -> Result<AudioWaveformSummary> {
        self.inner
            .backend
            .analyze_audio_preview(input.as_ref(), options, bins, cancel)
    }

    pub fn detect_silence(
        &self,
        input: impl AsRef<Path>,
        threshold_db: f32,
        min_silence_seconds: f64,
        cancel: &CancellationToken,
    ) -> Result<SilenceReport> {
        self.inner
            .backend
            .detect_silence(input.as_ref(), threshold_db, min_silence_seconds, cancel)
    }

    pub fn concat(
        &self,
        inputs: Vec<PathBuf>,
        output: impl Into<PathBuf>,
        options: ConcatOptions,
    ) -> Result<TaskHandle<TranscodeResult>> {
        let output = output.into();
        let backend = Arc::clone(&self.inner.backend);
        self.submit("libff-concat", move |cancel, report| {
            backend.concat(&inputs, &output, &options, &cancel, &report)
        })
    }

    pub fn extract_frames(
        &self,
        input: impl Into<PathBuf>,
        output_dir: impl Into<PathBuf>,
        options: ExtractFramesOptions,
    ) -> Result<TaskHandle<ExtractFramesResult>> {
        let input = input.into();
        let output_dir = output_dir.into();
        let backend = Arc::clone(&self.inner.backend);
        self.submit("libff-frames", move |cancel, report| {
            backend.extract_frames(&input, &output_dir, &options, &cancel, &report)
        })
    }

    pub fn image_audio_to_video(
        &self,
        image: impl Into<PathBuf>,
        audio: impl Into<PathBuf>,
        output: impl Into<PathBuf>,
        options: TranscodeOptions,
    ) -> Result<TaskHandle<TranscodeResult>> {
        let image = image.into();
        let audio = audio.into();
        let output = output.into();
        let backend = Arc::clone(&self.inner.backend);
        self.submit("libff-cover-video", move |cancel, report| {
            backend.image_audio_to_video(&image, &audio, &output, &options, &cancel, &report)
        })
    }

    pub fn contact_sheet(
        &self,
        input: impl Into<PathBuf>,
        output: impl Into<PathBuf>,
        options: ContactSheetOptions,
    ) -> Result<TaskHandle<TranscodeResult>> {
        let input = input.into();
        let output = output.into();
        let backend = Arc::clone(&self.inner.backend);
        self.submit("libff-contact-sheet", move |cancel, report| {
            backend.contact_sheet(&input, &output, &options, &cancel, &report)
        })
    }

    pub fn images_to_video(
        &self,
        images: Vec<PathBuf>,
        output: impl Into<PathBuf>,
        options: ImagesToVideoOptions,
    ) -> Result<TaskHandle<TranscodeResult>> {
        let output = output.into();
        let backend = Arc::clone(&self.inner.backend);
        self.submit("libff-slideshow", move |cancel, report| {
            backend.images_to_video(&images, &output, &options, &cancel, &report)
        })
    }

    pub fn trim_segments(
        &self,
        input: impl Into<PathBuf>,
        output: impl Into<PathBuf>,
        options: TrimSegmentsOptions,
    ) -> Result<TaskHandle<TranscodeResult>> {
        let input = input.into();
        let output = output.into();
        let backend = Arc::clone(&self.inner.backend);
        self.submit("libff-trim-segments", move |cancel, report| {
            backend.trim_segments(&input, &output, &options, &cancel, &report)
        })
    }

    pub fn reverse_media(
        &self,
        input: impl Into<PathBuf>,
        output: impl Into<PathBuf>,
        options: ReverseOptions,
    ) -> Result<TaskHandle<TranscodeResult>> {
        let input = input.into();
        let output = output.into();
        let backend = Arc::clone(&self.inner.backend);
        self.submit("libff-reverse", move |cancel, report| {
            backend.reverse_media(&input, &output, &options, &cancel, &report)
        })
    }

    pub fn stack_videos(
        &self,
        first: impl Into<PathBuf>,
        second: impl Into<PathBuf>,
        output: impl Into<PathBuf>,
        options: StackVideosOptions,
    ) -> Result<TaskHandle<TranscodeResult>> {
        let first = first.into();
        let second = second.into();
        let output = output.into();
        let backend = Arc::clone(&self.inner.backend);
        self.submit("libff-stack", move |cancel, report| {
            backend.stack_videos(&first, &second, &output, &options, &cancel, &report)
        })
    }

    pub fn extract_subtitle(
        &self,
        input: impl Into<PathBuf>,
        output: impl Into<PathBuf>,
        options: ExtractSubtitleOptions,
    ) -> Result<TaskHandle<TranscodeResult>> {
        let input = input.into();
        let output = output.into();
        let backend = Arc::clone(&self.inner.backend);
        self.submit("libff-extract-sub", move |cancel, report| {
            backend.extract_subtitle(&input, &output, &options, &cancel, &report)
        })
    }

    pub fn probe_pdf(&self, path: impl AsRef<Path>) -> Result<PdfInfo> {
        pdf::probe_pdf(path.as_ref())
    }

    pub fn render_pdf_preview(
        &self,
        path: impl AsRef<Path>,
        page_1based: usize,
        max_dimension: u32,
    ) -> Result<crate::PreviewFrame> {
        pdf::render_pdf_preview(path.as_ref(), page_1based, max_dimension)
    }

    pub fn render_pdf_thumbnail_png(
        &self,
        path: impl AsRef<Path>,
        page_1based: usize,
        max_dimension: u32,
    ) -> Result<Vec<u8>> {
        pdf::render_pdf_thumbnail_png(path.as_ref(), page_1based, max_dimension)
    }

    pub fn compress_pdf(
        &self,
        input: impl Into<PathBuf>,
        output: impl Into<PathBuf>,
        options: PdfCompressOptions,
    ) -> Result<TaskHandle<PdfFileResult>> {
        let input = input.into();
        let output = output.into();
        self.submit("libff-pdf-compress", move |cancel, report| {
            pdf::compress_pdf(&input, &output, &options, &cancel, &report)
        })
    }

    pub fn merge_pdfs(
        &self,
        inputs: Vec<PathBuf>,
        output: impl Into<PathBuf>,
        options: PdfMergeOptions,
    ) -> Result<TaskHandle<PdfFileResult>> {
        let output = output.into();
        self.submit("libff-pdf-merge", move |cancel, report| {
            pdf::merge_pdfs(&inputs, &output, &options, &cancel, &report)
        })
    }

    pub fn extract_pdf_pages(
        &self,
        input: impl Into<PathBuf>,
        output: impl Into<PathBuf>,
        page_range: String,
        strip_metadata: bool,
    ) -> Result<TaskHandle<PdfFileResult>> {
        let input = input.into();
        let output = output.into();
        self.submit("libff-pdf-extract-pages", move |cancel, report| {
            pdf::extract_pdf_pages(
                &input,
                &output,
                &page_range,
                strip_metadata,
                &cancel,
                &report,
            )
        })
    }

    pub fn split_pdf(
        &self,
        input: impl Into<PathBuf>,
        output_dir: impl Into<PathBuf>,
        prefix: String,
        options: PdfSplitOptions,
    ) -> Result<TaskHandle<PdfBatchResult>> {
        let input = input.into();
        let output_dir = output_dir.into();
        self.submit("libff-pdf-split", move |cancel, report| {
            pdf::split_pdf_to_dir(&input, &output_dir, &prefix, &options, &cancel, &report)
        })
    }

    pub fn pdf_to_images(
        &self,
        input: impl Into<PathBuf>,
        output_dir: impl Into<PathBuf>,
        options: PdfToImagesOptions,
    ) -> Result<TaskHandle<PdfRenderResult>> {
        let input = input.into();
        let output_dir = output_dir.into();
        self.submit("libff-pdf-to-images", move |cancel, report| {
            pdf::pdf_to_images(&input, &output_dir, &options, &cancel, &report)
        })
    }

    pub fn images_to_pdf(
        &self,
        inputs: Vec<PathBuf>,
        output: impl Into<PathBuf>,
        options: ImagesToPdfOptions,
    ) -> Result<TaskHandle<PdfFileResult>> {
        let output = output.into();
        self.submit("libff-images-to-pdf", move |cancel, report| {
            pdf::images_to_pdf(&inputs, &output, &options, &cancel, &report)
        })
    }

    pub fn rotate_pdf(
        &self,
        input: impl Into<PathBuf>,
        output: impl Into<PathBuf>,
        options: PdfRotateOptions,
    ) -> Result<TaskHandle<PdfFileResult>> {
        let input = input.into();
        let output = output.into();
        self.submit("libff-pdf-rotate", move |cancel, report| {
            pdf::rotate_pdf(&input, &output, &options, &cancel, &report)
        })
    }

    pub fn delete_pdf_pages(
        &self,
        input: impl Into<PathBuf>,
        output: impl Into<PathBuf>,
        options: PdfDeletePagesOptions,
    ) -> Result<TaskHandle<PdfFileResult>> {
        let input = input.into();
        let output = output.into();
        self.submit("libff-pdf-delete-pages", move |cancel, report| {
            pdf::delete_pdf_pages(&input, &output, &options, &cancel, &report)
        })
    }

    pub fn extract_pdf_images(
        &self,
        input: impl Into<PathBuf>,
        output_dir: impl Into<PathBuf>,
        options: PdfExtractImagesOptions,
    ) -> Result<TaskHandle<PdfRenderResult>> {
        let input = input.into();
        let output_dir = output_dir.into();
        self.submit("libff-pdf-extract-images", move |cancel, report| {
            pdf::extract_pdf_images(&input, &output_dir, &options, &cancel, &report)
        })
    }

    pub fn watermark_pdf(
        &self,
        input: impl Into<PathBuf>,
        output: impl Into<PathBuf>,
        options: PdfWatermarkOptions,
    ) -> Result<TaskHandle<PdfFileResult>> {
        let input = input.into();
        let output = output.into();
        self.submit("libff-pdf-watermark", move |cancel, report| {
            pdf::watermark_pdf(&input, &output, &options, &cancel, &report)
        })
    }

    pub fn convert_raster_image(
        &self,
        input: impl Into<PathBuf>,
        output: impl Into<PathBuf>,
        options: RasterImageOptions,
    ) -> Result<TaskHandle<RasterImageResult>> {
        let input = input.into();
        let output = output.into();
        self.submit("libff-raster-image", move |cancel, report| {
            icons::convert_raster_image(&input, &output, &options, &cancel, &report)
        })
    }

    pub fn inspect_metadata(&self, path: impl Into<PathBuf>) -> Result<TaskHandle<MetadataReport>> {
        let path = path.into();
        let backend = Arc::clone(&self.inner.backend);
        let probe_options = self.inner.probe_options.clone();
        self.submit_probe("libff-metadata-inspect", move |cancel, report| {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if matches!(
                ext.as_str(),
                "jpg"
                    | "jpeg"
                    | "jfif"
                    | "png"
                    | "webp"
                    | "tif"
                    | "tiff"
                    | "pdf"
                    | "jxr"
                    | "wdp"
                    | "hdp"
                    | "svg"
                    | "icns"
                    | "ico"
                    | "cur"
                    | "qoi"
                    | "tga"
                    | "dds"
                    | "ktx2"
                    | "dxt5lz4"
            ) {
                metadata::inspect_metadata(&path, None)
            } else {
                match backend.probe(&path, &probe_options, &cancel, &*report) {
                    Ok(probe) => metadata::inspect_metadata(&path, Some(&probe)),
                    Err(err) if icons::probe_raster_image(&path).is_ok() => {
                        let _ = err;
                        metadata::inspect_metadata(&path, None)
                    }
                    Err(err) => Err(err),
                }
            }
        })
    }

    pub fn strip_metadata(
        &self,
        input: impl Into<PathBuf>,
        output: impl Into<PathBuf>,
        options: MetadataStripOptions,
    ) -> Result<TaskHandle<MetadataStripResult>> {
        let input = input.into();
        let output = output.into();
        let backend = Arc::clone(&self.inner.backend);
        let probe_options = self.inner.probe_options.clone();
        self.submit("libff-metadata-strip", move |cancel, report| {
            if let Some(res) = metadata::strip_metadata_pure_rust(&input, &output, &options)? {
                return Ok(res);
            }
            // Video / Audio lossless container remux with selective metadata filtering.
            let before_probe = backend.probe(&input, &probe_options, &cancel, &*report)?;
            let before_report = metadata::inspect_metadata(&input, Some(&before_probe))?;
            let bytes_before = std::fs::metadata(&input).map(|m| m.len()).unwrap_or(0);
            let (clear_all, strip_keys) =
                metadata::keys_to_strip_for_probe(&before_report, &options);
            let ext = output
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let output_format = match ext.as_str() {
                "mp4" | "m4v" => crate::config::OutputFormat::Mp4,
                "mkv" => crate::config::OutputFormat::Mkv,
                "mov" => crate::config::OutputFormat::Mov,
                "avi" => crate::config::OutputFormat::Avi,
                "webm" => crate::config::OutputFormat::Webm,
                "m4a" => crate::config::OutputFormat::M4a,
                "mp3" => crate::config::OutputFormat::Mp3,
                "aac" => crate::config::OutputFormat::Aac,
                "wav" => crate::config::OutputFormat::Wav,
                "flac" => crate::config::OutputFormat::Flac,
                "ogg" => crate::config::OutputFormat::Ogg,
                _ => {
                    return Err(Error::unsupported(
                        "该格式暂不支持无损元数据脱敏，请通过转码并勾选清除元数据处理 / Format does not support lossless metadata scrub",
                    ));
                }
            };
            let tx = TranscodeOptions {
                output_format,
                stream_copy: true,
                audio_mode: crate::config::AudioMode::Copy,
                audio_tracks: crate::config::AudioTrackSelection::All,
                subtitle_mode: crate::config::SubtitleMode::CopyAll,
                preserve_cover_art: true,
                copy_audio: true,
                clear_metadata: clear_all,
                keep_chapters: !clear_all,
                strip_metadata_keys: strip_keys,
                overwrite: options.overwrite,
                ..TranscodeOptions::default()
            };
            let res = backend.transcode(&input, &output, &tx, &cancel, &*report)?;
            let after_probe = backend.probe(&output, &probe_options, &cancel, &*report)?;
            let after_report = metadata::inspect_metadata(&output, Some(&after_probe))?;
            let removed_count = before_report
                .entries
                .len()
                .saturating_sub(after_report.entries.len());
            Ok(MetadataStripResult {
                output: output.to_string_lossy().into_owned(),
                bytes_before,
                bytes_after: res.bytes,
                removed_count,
                remaining_count: after_report.entries.len(),
                lossless: true,
            })
        })
    }

    fn submit<T, F>(&self, name: &str, job: F) -> Result<TaskHandle<T>>
    where
        T: Send + 'static,
        F: FnOnce(CancellationToken, Box<dyn Fn(Progress) + Send + Sync>) -> Result<T>
            + Send
            + 'static,
    {
        self.submit_on(Arc::clone(&self.inner.scheduler), name, job)
    }

    fn submit_probe<T, F>(&self, name: &str, job: F) -> Result<TaskHandle<T>>
    where
        T: Send + 'static,
        F: FnOnce(CancellationToken, Box<dyn Fn(Progress) + Send + Sync>) -> Result<T>
            + Send
            + 'static,
    {
        self.submit_on(Arc::clone(&self.inner.probe_scheduler), name, job)
    }

    fn submit_on<T, F>(
        &self,
        scheduler: Arc<Scheduler>,
        name: &str,
        job: F,
    ) -> Result<TaskHandle<T>>
    where
        T: Send + 'static,
        F: FnOnce(CancellationToken, Box<dyn Fn(Progress) + Send + Sync>) -> Result<T>
            + Send
            + 'static,
    {
        let id = self.inner.next_task.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = mpsc::channel::<TaskEvent<T>>();
        let cancel = CancellationToken::default();
        let snapshot = Arc::new(Mutex::new(TaskSnapshot {
            id,
            state: TaskState::Queued,
            progress: Progress::phase(ProgressPhase::Queued),
            error: None,
        }));
        {
            let mut tasks = self.inner.tasks.lock().map_err(|_| {
                Error::new(
                    ErrorKind::Internal,
                    "任务注册表锁已损坏 / Task registry lock poisoned",
                )
            })?;
            while tasks.len() >= 512 {
                let Some(oldest) = tasks.iter().find_map(|(&id, snapshot)| {
                    let state = snapshot.lock().ok()?.state;
                    matches!(
                        state,
                        TaskState::Completed | TaskState::Failed | TaskState::Cancelled
                    )
                    .then_some(id)
                }) else {
                    break;
                };
                tasks.remove(&oldest);
            }
            tasks.insert(id, Arc::clone(&snapshot));
        }

        let stack_size = self.inner.stack_size;
        let task_cancel = cancel.clone();
        let task_snapshot = Arc::clone(&snapshot);
        let worker = thread::Builder::new()
            .name(format!("{name}-{id}"))
            .stack_size(stack_size)
            .spawn(move || {
                let reporter = Arc::new(TaskReporter {
                    sender,
                    snapshot: task_snapshot,
                });
                let permit = match scheduler.acquire(&task_cancel) {
                    Ok(permit) => permit,
                    Err(error) if error.kind == ErrorKind::Cancelled => {
                        reporter.cancel();
                        return;
                    }
                    Err(error) => {
                        reporter.fail(error);
                        return;
                    }
                };
                let _permit = permit;
                if task_cancel.is_cancelled() {
                    reporter.cancel();
                    return;
                }
                reporter.state(TaskState::Running);
                let progress_reporter = Arc::clone(&reporter);
                let progress: Box<dyn Fn(Progress) + Send + Sync> = Box::new(move |progress| {
                    progress_reporter.progress(progress);
                });
                let result = job(task_cancel.clone(), progress);
                match result {
                    Ok(_value) if task_cancel.is_cancelled() => reporter.cancel(),
                    Ok(value) => reporter.complete(value),
                    Err(error)
                        if error.kind == ErrorKind::Cancelled || task_cancel.is_cancelled() =>
                    {
                        reporter.cancel()
                    }
                    Err(error) => reporter.fail(error),
                }
            })
            .map_err(|error| Error::new(ErrorKind::Internal, error.to_string()))?;
        drop(worker);

        Ok(TaskHandle::new(id, cancel, receiver, snapshot))
    }
}

#[cfg(not(feature = "native-ffmpeg"))]
struct UnavailableBackend {
    edition: Edition,
}

#[cfg(not(feature = "native-ffmpeg"))]
impl Backend for UnavailableBackend {
    fn runtime(&self) -> EngineRuntime {
        EngineRuntime {
            backend: "unavailable".into(),
            ffmpeg_versions: BTreeMap::new(),
            capabilities: CapabilityRegistry::for_edition(self.edition),
            hardware: HardwareSupport::software_only(),
            has_libass: false,
        }
    }

    fn probe(
        &self,
        _path: &Path,
        _options: &ProbeOptions,
        cancel: &CancellationToken,
        _report: &dyn Fn(Progress),
    ) -> Result<ProbeReport> {
        cancel.check()?;
        Err(Error::unavailable(
            "libff 当前未启用 FFmpeg Libraries 后端 / Build with native-ffmpeg to enable the FFmpeg Libraries backend",
        ))
    }

    fn transcode(
        &self,
        _input: &Path,
        _output: &Path,
        _options: &TranscodeOptions,
        cancel: &CancellationToken,
        _report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult> {
        cancel.check()?;
        Err(Error::unavailable(
            "libff 当前未启用 FFmpeg Libraries 后端 / Build with native-ffmpeg to enable the FFmpeg Libraries backend",
        ))
    }

    fn render_preview_pair(
        &self,
        _input: &Path,
        _timestamp_seconds: f64,
        _options: &TranscodeOptions,
        _max_dimension: u32,
        cancel: &CancellationToken,
    ) -> Result<PreviewPair> {
        cancel.check()?;
        Err(Error::unavailable(
            "libff 当前未启用 FFmpeg Libraries 后端 / Build with native-ffmpeg to enable the FFmpeg Libraries backend",
        ))
    }

    fn stream_preview(
        &self,
        _input: &Path,
        _start_seconds: f64,
        _end_seconds: Option<f64>,
        _options: &TranscodeOptions,
        _max_dimension: u32,
        _stream_options: &StreamPreviewOptions,
        cancel: &CancellationToken,
        _on_frame: &mut dyn FnMut(PreviewPair) -> bool,
    ) -> Result<()> {
        cancel.check()?;
        Err(Error::unavailable(
            "libff 当前未启用 FFmpeg Libraries 后端 / Build with native-ffmpeg to enable the FFmpeg Libraries backend",
        ))
    }

    fn detect_crop(
        &self,
        _input: &Path,
        _sample_seconds: f64,
        cancel: &CancellationToken,
    ) -> Result<CropMargins> {
        cancel.check()?;
        Err(Error::unavailable(
            "libff 当前未启用 FFmpeg Libraries 后端 / Build with native-ffmpeg to enable the FFmpeg Libraries backend",
        ))
    }

    fn stream_audio_preview(
        &self,
        _input: &Path,
        _start_seconds: f64,
        _end_seconds: Option<f64>,
        _options: &TranscodeOptions,
        cancel: &CancellationToken,
        _on_chunk: &mut dyn FnMut(AudioPreviewChunk) -> bool,
    ) -> Result<()> {
        cancel.check()?;
        Err(Error::unavailable(
            "libff 当前未启用 FFmpeg Libraries 后端 / Build with native-ffmpeg to enable the FFmpeg Libraries backend",
        ))
    }

    fn analyze_audio_preview(
        &self,
        _input: &Path,
        _options: &TranscodeOptions,
        _bins: usize,
        cancel: &CancellationToken,
    ) -> Result<AudioWaveformSummary> {
        cancel.check()?;
        Err(Error::unavailable(
            "libff 当前未启用 FFmpeg Libraries 后端 / Build with native-ffmpeg to enable the FFmpeg Libraries backend",
        ))
    }

    fn detect_silence(
        &self,
        _input: &Path,
        _threshold_db: f32,
        _min_silence_seconds: f64,
        cancel: &CancellationToken,
    ) -> Result<SilenceReport> {
        cancel.check()?;
        Err(Error::unavailable(
            "libff 当前未启用 FFmpeg Libraries 后端 / Build with native-ffmpeg to enable the FFmpeg Libraries backend",
        ))
    }

    fn concat(
        &self,
        _inputs: &[PathBuf],
        _output: &Path,
        _options: &ConcatOptions,
        cancel: &CancellationToken,
        _report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult> {
        cancel.check()?;
        Err(Error::unavailable(
            "libff 当前未启用 FFmpeg Libraries 后端 / Build with native-ffmpeg to enable the FFmpeg Libraries backend",
        ))
    }

    fn extract_frames(
        &self,
        _input: &Path,
        _output_dir: &Path,
        _options: &ExtractFramesOptions,
        cancel: &CancellationToken,
        _report: &dyn Fn(Progress),
    ) -> Result<ExtractFramesResult> {
        cancel.check()?;
        Err(Error::unavailable(
            "libff 当前未启用 FFmpeg Libraries 后端 / Build with native-ffmpeg to enable the FFmpeg Libraries backend",
        ))
    }

    fn image_audio_to_video(
        &self,
        _image: &Path,
        _audio: &Path,
        _output: &Path,
        _options: &TranscodeOptions,
        cancel: &CancellationToken,
        _report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult> {
        cancel.check()?;
        Err(Error::unavailable(
            "libff 当前未启用 FFmpeg Libraries 后端 / Build with native-ffmpeg to enable the FFmpeg Libraries backend",
        ))
    }

    fn contact_sheet(
        &self,
        _input: &Path,
        _output: &Path,
        _options: &ContactSheetOptions,
        cancel: &CancellationToken,
        _report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult> {
        cancel.check()?;
        Err(Error::unavailable(
            "libff 当前未启用 FFmpeg Libraries 后端 / Build with native-ffmpeg to enable the FFmpeg Libraries backend",
        ))
    }

    fn images_to_video(
        &self,
        _images: &[PathBuf],
        _output: &Path,
        _options: &ImagesToVideoOptions,
        cancel: &CancellationToken,
        _report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult> {
        cancel.check()?;
        Err(Error::unavailable(
            "libff 当前未启用 FFmpeg Libraries 后端 / Build with native-ffmpeg to enable the FFmpeg Libraries backend",
        ))
    }

    fn trim_segments(
        &self,
        _input: &Path,
        _output: &Path,
        _options: &TrimSegmentsOptions,
        cancel: &CancellationToken,
        _report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult> {
        cancel.check()?;
        Err(Error::unavailable(
            "libff 当前未启用 FFmpeg Libraries 后端 / Build with native-ffmpeg to enable the FFmpeg Libraries backend",
        ))
    }

    fn reverse_media(
        &self,
        _input: &Path,
        _output: &Path,
        _options: &ReverseOptions,
        cancel: &CancellationToken,
        _report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult> {
        cancel.check()?;
        Err(Error::unavailable(
            "libff 当前未启用 FFmpeg Libraries 后端 / Build with native-ffmpeg to enable the FFmpeg Libraries backend",
        ))
    }

    fn stack_videos(
        &self,
        _first: &Path,
        _second: &Path,
        _output: &Path,
        _options: &StackVideosOptions,
        cancel: &CancellationToken,
        _report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult> {
        cancel.check()?;
        Err(Error::unavailable(
            "libff 当前未启用 FFmpeg Libraries 后端 / Build with native-ffmpeg to enable the FFmpeg Libraries backend",
        ))
    }

    fn extract_subtitle(
        &self,
        _input: &Path,
        _output: &Path,
        _options: &ExtractSubtitleOptions,
        cancel: &CancellationToken,
        _report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult> {
        cancel.check()?;
        Err(Error::unavailable(
            "libff 当前未启用 FFmpeg Libraries 后端 / Build with native-ffmpeg to enable the FFmpeg Libraries backend",
        ))
    }
}
