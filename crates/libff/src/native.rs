use std::{collections::BTreeMap, fs, path::Path, time::Instant};

use ffmpeg_next as ffmpeg;
mod compose;
mod compose_extra;
mod mux;
mod preview;
mod track;

use crate::{
    capabilities::CapabilityRegistry,
    config::{
        AspectFitMode, AspectRatio, AudioCodecChoice, AudioMixdown, AudioMode, AudioPreviewChunk,
        AudioTrackSelection, AudioWaveformSummary, ConcatOptions, ContactSheetOptions, CropMargins,
        DeinterlaceMode, DenoiseMode, EngineConfig, ExternalAudioMode, ExtractFramesOptions,
        ExtractFramesResult, ExtractSubtitleFormat, ExtractSubtitleOptions, FrameRateMode,
        GifPaletteMode, ImagesToVideoOptions, OutputFormat, PreviewFrame, PreviewPair,
        ProbeOptions, ReverseOptions, SharpenMode, SilenceInterval, SilenceReport,
        StackAudioSource, StackDirection, StackVideosOptions, StreamPreviewOptions, SubtitleMode,
        TextWatermark, TranscodeOptions, TrimSegmentsOptions, VideoEncoder, VideoRotation,
        WatermarkPosition,
    },
    error::{Error, Result},
    format::{MediaChapter, MediaFormat, MediaStream, MediaStreamKind, ProbeReport, TimeBase},
    hardware::{HardwareAcceleration, HardwareDevice, HardwareSupport},
    pipeline::{Backend, EngineRuntime, TranscodeResult},
    progress::{Progress, ProgressPhase},
    task::CancellationToken,
};

pub struct NativeFfmpegRuntime {
    runtime: EngineRuntime,
    encoder_threads: usize,
}

impl NativeFfmpegRuntime {
    /// Inspect the linked libraries through the same extension-based muxer lookup as export.
    /// Output contexts are opened only in a private temporary directory and never encoded.
    pub fn export_support() -> Result<(Vec<String>, Vec<String>)> {
        let scratch = tempfile::tempdir()?;
        let mut formats = Vec::new();
        for extension in [
            "mp4", "mkv", "mov", "avi", "webm", "gif", "m4a", "mp3", "aac", "wav", "flac", "ogg",
            "jpg", "png", "webp",
        ] {
            let candidate = scratch.path().join(format!("probe.{extension}"));
            if ffmpeg::format::output(&candidate).is_ok() {
                formats.push(extension.to_owned());
            }
        }
        let encoders = [
            "libx264",
            "libx265",
            "libvpx-vp9",
            "libaom-av1",
            "h264_nvenc",
            "hevc_nvenc",
            "av1_nvenc",
            "h264_amf",
            "hevc_amf",
            "av1_amf",
            "h264_mf",
            "hevc_mf",
            "gif",
            "mjpeg",
            "png",
            "libwebp",
            "aac",
            "libmp3lame",
            "pcm_s16le",
            "flac",
            "libvorbis",
            "libopus",
            "ac3",
            "eac3",
            "mov_text",
            "srt",
            "ass",
            "webvtt",
        ]
        .into_iter()
        .filter(|name| ffmpeg::encoder::find_by_name(name).is_some())
        .map(str::to_owned)
        .collect();
        Ok((formats, encoders))
    }

    /// Inspect key runtime `libavfilter` filters (including `libass` `subtitles`/`ass` and `overlay`).
    pub fn filter_support() -> Vec<String> {
        let _ = ffmpeg::init();
        [
            "subtitles",
            "ass",
            "overlay",
            "colorchannelmixer",
            "atempo",
            "afade",
            "fade",
            "silenceremove",
            "acompressor",
            "pan",
            "pad",
            "concat",
            "amix",
            "palettegen",
            "paletteuse",
            "loudnorm",
            "cropdetect",
            "bwdif",
            "hqdn3d",
            "cas",
            "deband",
            "eq",
        ]
        .into_iter()
        .filter(|name| ffmpeg::filter::find(name).is_some())
        .map(str::to_owned)
        .collect()
    }

    /// Whether `libass` hard-subtitle burn-in (`subtitles` filter) is compiled into this runtime.
    pub fn has_libass() -> bool {
        let _ = ffmpeg::init();
        ffmpeg::filter::find("subtitles").is_some()
    }

    pub(crate) fn new(config: &EngineConfig) -> Result<Self> {
        ffmpeg::init().map_err(|error| {
            ffmpeg_error("FFmpeg 初始化失败 / FFmpeg initialization failed", error)
        })?;
        let mut ffmpeg_versions = BTreeMap::new();
        ffmpeg_versions.insert("avutil".into(), format_version(ffmpeg::util::version()));
        ffmpeg_versions.insert("avcodec".into(), format_version(ffmpeg::codec::version()));
        ffmpeg_versions.insert("avformat".into(), format_version(ffmpeg::format::version()));
        ffmpeg_versions.insert("avfilter".into(), format_version(ffmpeg::filter::version()));
        ffmpeg_versions.insert(
            "swscale".into(),
            format_version(ffmpeg::software::scaling::version()),
        );
        ffmpeg_versions.insert(
            "swresample".into(),
            format_version(ffmpeg::software::resampling::version()),
        );

        let hardware = detect_hardware_support();
        let has_libass = ffmpeg::filter::find("subtitles").is_some();

        Ok(Self {
            encoder_threads: config.performance.video_encoder_threads.get(),
            runtime: EngineRuntime {
                backend: "FFmpeg Libraries / ffmpeg-next".into(),
                ffmpeg_versions,
                capabilities: CapabilityRegistry::for_edition(config.edition),
                hardware,
                has_libass,
            },
        })
    }
}

fn detect_hardware_support() -> HardwareSupport {
    let mut devices = vec![HardwareDevice {
        name: "Software".into(),
        acceleration: HardwareAcceleration::Software,
        available: true,
    }];
    if ffmpeg::encoder::find_by_name("h264_nvenc").is_some()
        || ffmpeg::encoder::find_by_name("hevc_nvenc").is_some()
    {
        devices.push(HardwareDevice {
            name: "NVENC".into(),
            acceleration: HardwareAcceleration::Nvenc,
            available: true,
        });
    }
    if ffmpeg::encoder::find_by_name("h264_amf").is_some()
        || ffmpeg::encoder::find_by_name("hevc_amf").is_some()
    {
        devices.push(HardwareDevice {
            name: "AMF".into(),
            acceleration: HardwareAcceleration::Amf,
            available: true,
        });
    }
    if ffmpeg::encoder::find_by_name("h264_mf").is_some()
        || ffmpeg::encoder::find_by_name("hevc_mf").is_some()
    {
        devices.push(HardwareDevice {
            name: "MediaFoundation".into(),
            acceleration: HardwareAcceleration::MediaFoundation,
            available: true,
        });
    }
    if ffmpeg::encoder::find_by_name("h264_videotoolbox").is_some()
        || ffmpeg::encoder::find_by_name("hevc_videotoolbox").is_some()
    {
        devices.push(HardwareDevice {
            name: "VideoToolbox".into(),
            acceleration: HardwareAcceleration::VideoToolbox,
            available: true,
        });
    }
    HardwareSupport { devices }
}

impl Backend for NativeFfmpegRuntime {
    fn runtime(&self) -> EngineRuntime {
        self.runtime.clone()
    }

    fn probe(
        &self,
        path: &Path,
        options: &ProbeOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<ProbeReport> {
        if !path.is_file() {
            return Err(
                Error::invalid_input("输入文件不存在 / Input file does not exist").with_path(path),
            );
        }
        cancel.check()?;
        report(Progress {
            phase: ProgressPhase::Probing,
            fraction: Some(0.),
            processed_seconds: None,
            total_seconds: None,
            speed: None,
            message: Some("打开媒体容器 / Opening media container".into()),
        });

        let started = Instant::now();
        let timeout = options.timeout;
        let cancel_for_interrupt = cancel.clone();
        let input = match ffmpeg::format::input_with_interrupt(path, move || {
            cancel_for_interrupt.is_cancelled() || started.elapsed() >= timeout
        }) {
            Ok(input) => input,
            Err(_) if cancel.is_cancelled() => return Err(Error::cancelled()),
            Err(_) if started.elapsed() >= timeout => {
                return Err(Error::timeout("媒体探测超时 / Media probe timed out"));
            }
            Err(error) => {
                return Err(ffmpeg_error(
                    "媒体容器打开失败 / Failed to open media container",
                    error,
                ));
            }
        };
        cancel.check()?;

        let duration_seconds = positive_seconds(input.duration(), ffmpeg::ffi::AV_TIME_BASE as f64);
        let bit_rate = positive_u64(input.bit_rate());
        let format = input.format();
        let mut streams = Vec::new();
        for stream in input.streams() {
            cancel.check()?;
            let parameters = stream.parameters();
            let kind = stream_kind(parameters.medium());
            let codec = parameters.id().name().to_owned();
            let stream_duration =
                positive_seconds(stream.duration(), 1. / f64::from(stream.time_base()));
            let stream_meta = stream.metadata();
            let language = stream_meta.get("language").map(str::to_owned);
            let title = stream_meta.get("title").map(str::to_owned);
            let stream_meta_map: BTreeMap<String, String> = if options.inspect_metadata {
                stream_meta
                    .iter()
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .collect()
            } else {
                BTreeMap::new()
            };
            let avg_rate = stream.avg_frame_rate();
            let frame_rate = if avg_rate.0 > 0 && avg_rate.1 > 0 {
                let fps = avg_rate.0 as f64 / avg_rate.1 as f64;
                (fps.is_finite() && fps > 0. && fps <= 1000.).then_some(fps)
            } else {
                None
            };
            let mut media_stream = MediaStream {
                index: stream.index(),
                attached_picture: stream
                    .disposition()
                    .contains(ffmpeg::format::stream::Disposition::ATTACHED_PIC),
                kind,
                codec,
                duration_seconds: stream_duration,
                time_base: Some(TimeBase {
                    numerator: stream.time_base().0,
                    denominator: stream.time_base().1,
                }),
                frames: positive_u64(stream.frames()),
                bit_rate: positive_u64(parameters.bit_rate()),
                frame_rate,
                language,
                title,
                metadata: stream_meta_map,
                ..MediaStream::default()
            };

            if let Ok(context) = ffmpeg::codec::context::Context::from_parameters(parameters) {
                match kind {
                    MediaStreamKind::Video => {
                        if let Ok(video) = context.decoder().video() {
                            media_stream.width = Some(video.width());
                            media_stream.height = Some(video.height());
                            let pix = video.format();
                            if pix != ffmpeg::format::Pixel::None {
                                let name = format!("{pix:?}").to_ascii_lowercase();
                                media_stream.bit_depth = Some(if name.contains("10") {
                                    10
                                } else if name.contains("12") {
                                    12
                                } else if name.contains("16") {
                                    16
                                } else {
                                    8
                                });
                                media_stream.pixel_format = Some(name);
                            }
                            let cs = video.color_space();
                            if cs != ffmpeg::color::Space::Unspecified {
                                media_stream.color_space = Some(format!("{cs:?}"));
                            }
                            let cp = video.color_primaries();
                            if cp != ffmpeg::color::Primaries::Unspecified {
                                media_stream.color_primaries = Some(format!("{cp:?}"));
                            }
                            let ct = video.color_transfer_characteristic();
                            if ct != ffmpeg::color::TransferCharacteristic::Unspecified {
                                media_stream.color_transfer = Some(format!("{ct:?}"));
                            }
                            let cr = video.color_range();
                            if cr != ffmpeg::color::Range::Unspecified {
                                media_stream.color_range = Some(format!("{cr:?}"));
                            }
                            let sar = video.aspect_ratio();
                            if sar.0 > 0 && sar.1 > 0 {
                                media_stream.sample_aspect_ratio =
                                    Some(format!("{}:{}", sar.0, sar.1));
                            }
                        }
                    }
                    MediaStreamKind::Audio => {
                        if let Ok(audio) = context.decoder().audio() {
                            media_stream.sample_rate = Some(audio.rate());
                            media_stream.channels = Some(audio.channels());
                            let sfmt = audio.format();
                            if sfmt != ffmpeg::format::Sample::None {
                                media_stream.sample_format = Some(sfmt.name().to_owned());
                                media_stream.bit_depth = match sfmt {
                                    ffmpeg::format::Sample::U8(_) => Some(8),
                                    ffmpeg::format::Sample::I16(_) => Some(16),
                                    ffmpeg::format::Sample::I32(_)
                                    | ffmpeg::format::Sample::F32(_) => Some(32),
                                    ffmpeg::format::Sample::I64(_)
                                    | ffmpeg::format::Sample::F64(_) => Some(64),
                                    _ => None,
                                };
                            }
                            let cl = audio.channel_layout();
                            if cl.bits() != 0 {
                                media_stream.channel_layout = Some(match audio.channels() {
                                    1 => "Mono".into(),
                                    2 => "Stereo".into(),
                                    6 => "5.1".into(),
                                    8 => "7.1".into(),
                                    n => format!("{n} ch"),
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }
            streams.push(media_stream);
        }

        let chapters: Vec<MediaChapter> = input
            .chapters()
            .map(|ch| {
                let tb = f64::from(ch.time_base());
                MediaChapter {
                    title: ch.metadata().get("title").unwrap_or("").to_owned(),
                    start_seconds: (ch.start() as f64 * tb).max(0.0),
                    end_seconds: (ch.end() as f64 * tb).max(0.0),
                }
            })
            .collect();
        let chapter_count = chapters.len();
        let metadata = if options.inspect_metadata {
            input
                .metadata()
                .iter()
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .collect()
        } else {
            BTreeMap::new()
        };
        if !options.inspect_all_streams {
            streams.truncate(1);
        }
        report(Progress {
            phase: ProgressPhase::Probing,
            fraction: Some(1.),
            processed_seconds: duration_seconds,
            total_seconds: duration_seconds,
            speed: None,
            message: Some("媒体探测完成 / Media probe completed".into()),
        });
        Ok(ProbeReport {
            path: path.to_string_lossy().into_owned(),
            format: MediaFormat {
                name: format.name().into(),
                description: format.description().into(),
                extensions: format.extensions().into_iter().map(str::to_owned).collect(),
            },
            duration_seconds,
            bit_rate,
            streams,
            metadata,
            chapter_count,
            chapters,
        })
    }

    fn transcode(
        &self,
        input: &Path,
        output: &Path,
        options: &TranscodeOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult> {
        if options.two_pass
            && (!matches!(options.video_codec, VideoEncoder::H264 | VideoEncoder::Vp9)
                && options.output_format != OutputFormat::Webm)
        {
            return Err(Error::unsupported(
                "两遍编码支持 H.264 和 VP9 / Two-pass supports H.264 and VP9",
            ));
        }
        if !input.is_file() {
            return Err(
                Error::invalid_input("输入文件不存在 / Input file does not exist").with_path(input),
            );
        }
        if input == output {
            return Err(Error::invalid_input(
                "输入和输出不能相同 / Input and output must differ",
            ));
        }
        if output.exists() && !options.overwrite {
            return Err(
                Error::invalid_input("输出文件已存在 / Output already exists").with_path(output),
            );
        }
        let parent = output.parent().ok_or_else(|| {
            Error::invalid_input("输出目录不可用 / Output directory is unavailable")
        })?;
        fs::create_dir_all(parent).map_err(Error::from)?;
        let suffix = output
            .extension()
            .map(|extension| format!(".{}", extension.to_string_lossy()))
            .unwrap_or_else(|| ".tmp".into());
        let new_temp = || -> Result<tempfile::TempPath> {
            Ok(tempfile::Builder::new()
                .prefix(".libff-")
                .suffix(&suffix)
                .tempfile_in(parent)
                .map_err(Error::from)?
                .into_temp_path())
        };
        let mut temporary = new_temp()?;

        let run_with = |temp_path: &Path, opts: &TranscodeOptions, pass| {
            mux::run(
                input,
                temp_path,
                opts,
                cancel,
                report,
                pass,
                self.encoder_threads,
            )
            .map_err(|e| ffmpeg_error("媒体管线 / Media pipeline", e))
        };
        let result = if options.two_pass {
            let dir = tempfile::Builder::new()
                .prefix(".ffcraft-passes-")
                .tempdir()
                .or_else(|_| {
                    tempfile::Builder::new()
                        .prefix(".ffcraft-passes-")
                        .tempdir_in(parent)
                })?;
            let log_buf = strip_windows_verbatim(&dir.path().join("pass.log"));
            let log = log_buf
                .to_str()
                .ok_or_else(|| Error::invalid_input("Invalid pass log path"))?;
            let pass1_temp = temporary.to_path_buf();
            run_with(&pass1_temp, options, Some((1, log)))?;
            finalize_two_pass_logs(dir.path());
            cancel.check()?;
            drop(temporary);
            temporary = new_temp()?;
            let pass2_temp = temporary.to_path_buf();
            if options.output_format == OutputFormat::Webm
                || options.video_codec == VideoEncoder::Vp9
            {
                let stats = fs::read_to_string(&log_buf).map_err(|e| Error::unsupported(format!(
                    "VP9 两遍编码需要项目构建的 FFmpeg 库 / VP9 pass statistics unavailable: {e}"
                )))?;
                run_with(&pass2_temp, options, Some((2, &stats)))
            } else {
                run_with(&pass2_temp, options, Some((2, log)))
            }
        } else {
            let temp_path = temporary.to_path_buf();
            match run_with(&temp_path, options, None) {
                Ok(()) => Ok(()),
                Err(_hw_err)
                    if options.hardware_acceleration != HardwareAcceleration::Software
                        && !options.stream_copy
                        && !cancel.is_cancelled() =>
                {
                    // Hardware encoder failed at runtime (e.g. MFT/driver constraint on first frame);
                    // recreate a clean temporary output and transparently fall back to CPU software encoding.
                    drop(temporary);
                    temporary = new_temp()?;
                    let sw_temp = temporary.to_path_buf();
                    let mut sw_opts = options.clone();
                    sw_opts.hardware_acceleration = HardwareAcceleration::Software;
                    run_with(&sw_temp, &sw_opts, None)
                }
                Err(err) => Err(err),
            }
        };
        match result {
            Ok(()) => {
                cancel.check()?;
                let temporary_path = temporary.to_path_buf();
                let bytes = fs::metadata(&temporary_path).map_err(Error::from)?.len();
                if bytes == 0 {
                    return Err(Error::ffmpeg("输出为空 / Empty native output"));
                }
                if options.overwrite {
                    temporary.persist(output)
                } else {
                    temporary.persist_noclobber(output)
                }
                .map_err(|err| Error::from(err.error))?;
                Ok(TranscodeResult {
                    output: output.to_owned(),
                    bytes,
                })
            }
            Err(error) => {
                drop(temporary);
                Err(error.with_context("原生转码 Pipeline 失败 / Native transcode pipeline failed"))
            }
        }
    }

    fn render_preview_pair(
        &self,
        input: &Path,
        timestamp_seconds: f64,
        options: &TranscodeOptions,
        max_dimension: u32,
        cancel: &CancellationToken,
    ) -> Result<PreviewPair> {
        if !input.is_file() {
            return Err(
                Error::invalid_input("输入文件不存在 / Input file does not exist").with_path(input),
            );
        }
        cancel.check()?;
        preview::render_pair(input, timestamp_seconds, options, max_dimension, cancel).map_err(
            |err| {
                if cancel.is_cancelled() {
                    Error::cancelled()
                } else {
                    ffmpeg_error("预览帧渲染失败 / Preview frame render failed", err)
                }
            },
        )
    }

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
    ) -> Result<()> {
        if !input.is_file() {
            return Err(
                Error::invalid_input("输入文件不存在 / Input file does not exist").with_path(input),
            );
        }
        cancel.check()?;
        preview::stream_preview(
            input,
            start_seconds,
            end_seconds,
            options,
            max_dimension,
            stream_options,
            cancel,
            on_frame,
        )
        .map_err(|err| {
            if cancel.is_cancelled() {
                Error::cancelled()
            } else {
                ffmpeg_error("预览流播放失败 / Preview stream failed", err)
            }
        })
    }

    fn detect_crop(
        &self,
        input: &Path,
        sample_seconds: f64,
        cancel: &CancellationToken,
    ) -> Result<CropMargins> {
        if !input.is_file() {
            return Err(
                Error::invalid_input("输入文件不存在 / Input file does not exist").with_path(input),
            );
        }
        cancel.check()?;
        preview::detect_crop(input, sample_seconds, cancel).map_err(|err| {
            if cancel.is_cancelled() {
                Error::cancelled()
            } else {
                ffmpeg_error("黑边自动检测失败 / Crop detection failed", err)
            }
        })
    }

    fn stream_audio_preview(
        &self,
        input: &Path,
        start_seconds: f64,
        end_seconds: Option<f64>,
        options: &TranscodeOptions,
        cancel: &CancellationToken,
        on_chunk: &mut dyn FnMut(AudioPreviewChunk) -> bool,
    ) -> Result<()> {
        if !input.is_file() {
            return Err(
                Error::invalid_input("输入文件不存在 / Input file does not exist").with_path(input),
            );
        }
        cancel.check()?;
        preview::stream_audio_preview(input, start_seconds, end_seconds, options, cancel, on_chunk)
            .map_err(|err| {
                if cancel.is_cancelled() {
                    Error::cancelled()
                } else {
                    ffmpeg_error("音频预览流播放失败 / Audio preview stream failed", err)
                }
            })
    }

    fn analyze_audio_preview(
        &self,
        input: &Path,
        options: &TranscodeOptions,
        bins: usize,
        cancel: &CancellationToken,
    ) -> Result<AudioWaveformSummary> {
        if !input.is_file() {
            return Err(
                Error::invalid_input("输入文件不存在 / Input file does not exist").with_path(input),
            );
        }
        cancel.check()?;
        preview::analyze_audio_preview(input, options, bins, cancel).map_err(|err| {
            if cancel.is_cancelled() {
                Error::cancelled()
            } else {
                ffmpeg_error("音频波形分析失败 / Audio waveform analysis failed", err)
            }
        })
    }

    fn detect_silence(
        &self,
        input: &Path,
        threshold_db: f32,
        min_silence_seconds: f64,
        cancel: &CancellationToken,
    ) -> Result<SilenceReport> {
        if !input.is_file() {
            return Err(
                Error::invalid_input("输入文件不存在 / Input file does not exist").with_path(input),
            );
        }
        cancel.check()?;
        preview::detect_silence(input, threshold_db, min_silence_seconds, cancel).map_err(|err| {
            if cancel.is_cancelled() {
                Error::cancelled()
            } else {
                ffmpeg_error("静音区间检测失败 / Silence detection failed", err)
            }
        })
    }

    fn concat(
        &self,
        inputs: &[std::path::PathBuf],
        output: &Path,
        options: &ConcatOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult> {
        compose::concat(
            inputs,
            output,
            options,
            cancel,
            report,
            self.encoder_threads,
        )
    }

    fn extract_frames(
        &self,
        input: &Path,
        output_dir: &Path,
        options: &ExtractFramesOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<ExtractFramesResult> {
        compose::extract_frames(input, output_dir, options, cancel, report)
    }

    fn image_audio_to_video(
        &self,
        image: &Path,
        audio: &Path,
        output: &Path,
        options: &TranscodeOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult> {
        compose::image_audio_to_video(
            image,
            audio,
            output,
            options,
            cancel,
            report,
            self.encoder_threads,
        )
    }

    fn contact_sheet(
        &self,
        input: &Path,
        output: &Path,
        options: &ContactSheetOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult> {
        compose_extra::contact_sheet(input, output, options, cancel, report)
    }

    fn images_to_video(
        &self,
        images: &[std::path::PathBuf],
        output: &Path,
        options: &ImagesToVideoOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult> {
        compose_extra::images_to_video(
            images,
            output,
            options,
            cancel,
            report,
            self.encoder_threads,
        )
    }

    fn trim_segments(
        &self,
        input: &Path,
        output: &Path,
        options: &TrimSegmentsOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult> {
        compose_extra::trim_segments(input, output, options, cancel, report, self.encoder_threads)
    }

    fn reverse_media(
        &self,
        input: &Path,
        output: &Path,
        options: &ReverseOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult> {
        compose_extra::reverse_media(input, output, options, cancel, report, self.encoder_threads)
    }

    fn stack_videos(
        &self,
        first: &Path,
        second: &Path,
        output: &Path,
        options: &StackVideosOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult> {
        compose_extra::stack_videos(
            first,
            second,
            output,
            options,
            cancel,
            report,
            self.encoder_threads,
        )
    }

    fn extract_subtitle(
        &self,
        input: &Path,
        output: &Path,
        options: &ExtractSubtitleOptions,
        cancel: &CancellationToken,
        report: &dyn Fn(Progress),
    ) -> Result<TranscodeResult> {
        compose_extra::extract_subtitle(input, output, options, cancel, report)
    }
}

fn stream_kind(kind: ffmpeg::media::Type) -> MediaStreamKind {
    match kind {
        ffmpeg::media::Type::Video => MediaStreamKind::Video,
        ffmpeg::media::Type::Audio => MediaStreamKind::Audio,
        ffmpeg::media::Type::Subtitle => MediaStreamKind::Subtitle,
        ffmpeg::media::Type::Data => MediaStreamKind::Data,
        ffmpeg::media::Type::Attachment => MediaStreamKind::Attachment,
        _ => MediaStreamKind::Unknown,
    }
}

fn positive_u64(value: i64) -> Option<u64> {
    (value >= 0).then_some(value as u64)
}

fn positive_seconds(value: i64, scale: f64) -> Option<f64> {
    let seconds = value as f64 / scale;
    (seconds.is_finite() && seconds > 0.).then_some(seconds)
}

fn format_version(version: u32) -> String {
    format!(
        "{}.{}.{}",
        version >> 16,
        (version >> 8) & 0xff,
        version & 0xff
    )
}

fn ffmpeg_error(context: &str, error: ffmpeg::Error) -> Error {
    Error::ffmpeg(format!("{context}: {error}"))
}

fn strip_windows_verbatim(path: &Path) -> std::path::PathBuf {
    if let Some(s) = path.to_str()
        && let Some(stripped) = s.strip_prefix(r"\\?\")
        && stripped.as_bytes().get(1) == Some(&b':')
        && stripped.len() < 240
    {
        return std::path::PathBuf::from(stripped);
    }
    path.to_path_buf()
}

/// Recover from transient Windows Defender / AV file-handle contention when `libx264` closes
/// `pass.log.temp` / `pass.log.mbtree.temp` and calls a single non-retried `MoveFileExW`.
fn finalize_two_pass_logs(dir: &Path) {
    for name in ["pass.log", "pass.log.mbtree"] {
        let final_path = dir.join(name);
        let temp_path = dir.join(format!("{name}.temp"));
        if final_path.exists() || !temp_path.exists() {
            continue;
        }
        for _ in 0..10 {
            if fs::rename(&temp_path, &final_path).is_ok() || final_path.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        if !final_path.exists() && temp_path.exists() && fs::copy(&temp_path, &final_path).is_ok() {
            let _ = fs::remove_file(&temp_path);
        }
    }
}
