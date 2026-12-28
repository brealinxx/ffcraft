//! `libff` is the media engine boundary for FFCraft.
//!
//! The public API owns task lifecycle, scheduling, progress and diagnostics.
//! FFmpeg objects are confined to the native backend and never cross into UI
//! code. Build with `native-ffmpeg` to enable the FFmpeg Libraries backend.

mod capabilities;
mod cinema_audio;
mod codec;
mod config;
mod core;
mod error;
mod filter;
mod format;
mod gpu_texture;
mod hardware;
mod icons;
mod metadata;
mod pdf;
mod pipeline;
mod pro_pipeline;
mod probe;
mod progress;
mod scheduler;
mod task;

#[cfg(feature = "native-ffmpeg")]
mod native;

pub use capabilities::{Capability, CapabilityRegistry, Edition};
pub use cinema_audio::{
    AppIconPackResult, BuiltinLook, CubeLut3D, HdrToneMap, apply_color_grade_rgba,
    apply_seamless_loop_pcm, build_app_icon_pack, make_seamless_loop_audio, make_seamless_loop_wav,
};
pub use codec::{CodecCapability, CodecFamily};
pub use config::{
    AspectFitMode, AspectRatio, AudioBitDepth, AudioClockSample, AudioCodecChoice, AudioMixdown,
    AudioMode, AudioPreviewChunk, AudioTrackSelection, AudioWaveformSummary, BlurRegion,
    ConcatOptions, ContactSheetOptions, CropMargins, DeinterlaceMode, DenoiseMode, EngineConfig,
    ExternalAudioMode, ExternalAudioTrack, ExtractFramesOptions, ExtractFramesResult,
    ExtractSubtitleFormat, ExtractSubtitleOptions, ExtractedFrame, FrameRateMode, GifPaletteMode,
    ImagesToVideoOptions, OutputFormat, PerformanceConfig, PreviewFrame, PreviewPair,
    PreviewSyncBridge, ProbeOptions, ReverseOptions, SharpenMode, SilenceInterval, SilenceReport,
    StackAudioSource, StackDirection, StackVideosOptions, StreamPreviewOptions, SubtitleBurnIn,
    SubtitleMode, TextWatermark, TranscodeOptions, TrimSegmentsOptions, VideoEncoder,
    VideoRotation, WatermarkOverlay, WatermarkPosition,
};
pub use core::EngineIdentity;
pub use error::{Error, ErrorKind, Result};
pub use filter::{FilterChain, FilterSpec};
pub use format::{MediaChapter, MediaFormat, MediaStream, MediaStreamKind, ProbeReport};
pub use gpu_texture::{
    GpuTextureCompression, GpuTextureEncodeOptions, GpuTextureInfo, Lz4Dxt5Info,
    SpriteFrameManifest, SpriteSheetOptions, SpriteSheetResult, build_sprite_sheet_from_files,
    decode_dds_bytes, decode_ktx2_bytes, decode_lz4_dxt5_frame, decode_surface, encode_dds_bytes,
    encode_gpu_texture_file, encode_gpu_texture_with_raster, encode_ktx2_bytes,
    encode_lz4_dxt5_frames, encode_lz4_dxt5_from_files, encode_surface, generate_mip_chain,
    lz4_compress_block, lz4_decompress_block,
};
pub use hardware::{HardwareAcceleration, HardwareDevice, HardwareSupport};
pub use icons::{
    DEFAULT_APPLE_ICNS_SIZES, DEFAULT_WINDOWS_ICO_SIZES, ExternalImageDecoder,
    ExternalImageEncoder, IconFitMode, IconOptions, RasterFormat, RasterImageInfo,
    RasterImageOptions, RasterImageResult, build_apple_icns, build_windows_ico,
    convert_raster_image, parse_hex_rgb, probe_raster_image, register_external_image_decoder,
    register_external_jxr_encoder, render_raster_preview,
};
pub use metadata::{
    MetadataCategory, MetadataEntry, MetadataReport, MetadataStripOptions, MetadataStripResult,
    PrivacyRisk, inspect_metadata, keys_to_strip_for_probe, strip_metadata_pure_rust,
};
pub use pdf::{
    ImagesToPdfOptions, PdfBatchResult, PdfCompressOptions, PdfCompressionLevel,
    PdfDeletePagesOptions, PdfExtractImagesOptions, PdfExtractedImage, PdfFileResult,
    PdfImageFormat, PdfInfo, PdfMergeOptions, PdfOrientation, PdfPageSize, PdfRenderResult,
    PdfRotateOptions, PdfRotation, PdfSplitOptions, PdfToImagesOptions, PdfWatermarkOptions,
    parse_page_range, probe_pdf, render_pdf_preview, render_pdf_thumbnail_png,
};
pub use pipeline::{Engine, EngineRuntime, TranscodeResult};
pub use pro_pipeline::{
    AlphaSplitMode, ChannelInput, PbrPackOptions, PotAlignMode, QcIssue, QcProfile, QcReport,
    QcSeverity, TextureProcessOptions, TextureProcessResult, apply_texture_ops, evaluate_media_qc,
    is_power_of_two, pack_pbr_channels, process_texture_file, transform_alpha_split_rgba,
    unpack_pbr_channels,
};
pub use probe::ProbeProfile;
pub use progress::{Progress, ProgressPhase};
pub use task::{CancellationToken, TaskEvent, TaskHandle, TaskId, TaskSnapshot, TaskState};

#[cfg(feature = "native-ffmpeg")]
pub use native::NativeFfmpegRuntime;
