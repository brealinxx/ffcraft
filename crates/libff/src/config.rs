use std::{num::NonZeroUsize, path::PathBuf, time::Duration};

use crate::{capabilities::Edition, hardware::HardwareAcceleration};

#[derive(Clone, Debug)]
pub struct PerformanceConfig {
    pub max_concurrent_tasks: NonZeroUsize,
    pub worker_stack_size: usize,
    pub video_encoder_threads: NonZeroUsize,
    pub hardware_acceleration: HardwareAcceleration,
    pub io_buffer_bytes: usize,
}

impl Default for PerformanceConfig {
    fn default() -> Self {
        let threads =
            std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).max(1));
        let concurrency = threads.clamp(1, 2);
        Self {
            max_concurrent_tasks: NonZeroUsize::new(concurrency).unwrap(),
            worker_stack_size: 2 * 1024 * 1024,
            video_encoder_threads: NonZeroUsize::new((threads / concurrency).clamp(1, 8)).unwrap(),
            hardware_acceleration: HardwareAcceleration::Auto,
            io_buffer_bytes: 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ProbeOptions {
    pub inspect_metadata: bool,
    pub inspect_all_streams: bool,
    pub timeout: Duration,
}

impl Default for ProbeOptions {
    fn default() -> Self {
        Self {
            inspect_metadata: true,
            inspect_all_streams: true,
            timeout: Duration::from_secs(30),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CropMargins {
    pub top: u32,
    pub bottom: u32,
    pub left: u32,
    pub right: u32,
}

impl CropMargins {
    pub fn is_empty(self) -> bool {
        self.top == 0 && self.bottom == 0 && self.left == 0 && self.right == 0
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum VideoRotation {
    #[default]
    None,
    Rotate90,
    Rotate180,
    Rotate270,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FrameRateMode {
    #[default]
    Constant,
    Peak,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DeinterlaceMode {
    #[default]
    Off,
    Fast,
    Default,
    Bob,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DenoiseMode {
    #[default]
    Off,
    Light,
    Medium,
    Strong,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SharpenMode {
    #[default]
    Off,
    Light,
    Medium,
    Strong,
    Adaptive,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AudioCodecChoice {
    #[default]
    Auto,
    Aac,
    Opus,
    Mp3,
    Ac3,
    Eac3,
    Flac,
    Vorbis,
    Pcm,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioBitDepth {
    #[default]
    Auto,
    Bit16,
    Bit24,
    Float32,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AudioMixdown {
    #[default]
    Original,
    Mono,
    Stereo,
    Surround51,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AudioTrackSelection {
    #[default]
    First,
    All,
    Index(usize),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SubtitleMode {
    #[default]
    None,
    CopyFirst,
    CopyAll,
    /// Burn the first embedded subtitle stream into the video via `libass`.
    BurnFirst,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubtitleBurnIn {
    pub path: PathBuf,
    pub font_size: Option<u32>,
    pub margin_v: Option<u32>,
    pub force_style: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WatermarkPosition {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
    Center,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WatermarkOverlay {
    pub image_path: PathBuf,
    pub position: WatermarkPosition,
    pub margin_px: u32,
    pub opacity: f32,
    pub scale_percent: u32,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GifPaletteMode {
    /// Global motion-weighted palette (`stats_mode=diff`) + Sierra2-4A dithering.
    #[default]
    Diff,
    /// Global full-frame palette (`stats_mode=full`) + Sierra2-4A dithering.
    Full,
    /// Per-frame palette (`stats_mode=single`) for rapidly changing scenes.
    Single,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ExternalAudioMode {
    #[default]
    Replace,
    Mix,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExternalAudioTrack {
    pub path: PathBuf,
    pub mode: ExternalAudioMode,
    pub volume_db: f32,
    pub loop_audio: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ConcatOptions {
    pub transcode: TranscodeOptions,
    pub target_width: Option<u32>,
    pub target_height: Option<u32>,
    pub target_fps: Option<u32>,
    pub audio_only: bool,
}

#[derive(Clone, Debug)]
pub struct ExtractFramesOptions {
    pub format: OutputFormat,
    pub quality: u8,
    pub png_level: u8,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
    pub timestamps_seconds: Vec<f64>,
    pub interval_seconds: Option<f64>,
    pub count: Option<u32>,
    pub prefix: String,
    pub overwrite: bool,
}

impl Default for ExtractFramesOptions {
    fn default() -> Self {
        Self {
            format: OutputFormat::Png,
            quality: 90,
            png_level: 6,
            max_width: None,
            max_height: None,
            timestamps_seconds: Vec::new(),
            interval_seconds: None,
            count: None,
            prefix: "frame".into(),
            overwrite: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ExtractedFrame {
    pub path: PathBuf,
    pub timestamp_seconds: f64,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug)]
pub struct ExtractFramesResult {
    pub frames: Vec<ExtractedFrame>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AspectRatio {
    #[default]
    Original,
    Ratio16x9,
    Ratio9x16,
    Ratio1x1,
    Ratio4x3,
    Ratio4x5,
    Ratio21x9,
}

impl AspectRatio {
    pub fn ratio(self) -> Option<(u32, u32)> {
        match self {
            Self::Original => None,
            Self::Ratio16x9 => Some((16, 9)),
            Self::Ratio9x16 => Some((9, 16)),
            Self::Ratio1x1 => Some((1, 1)),
            Self::Ratio4x3 => Some((4, 3)),
            Self::Ratio4x5 => Some((4, 5)),
            Self::Ratio21x9 => Some((21, 9)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AspectFitMode {
    /// Fill target canvas with softly blurred zoomed background and centered foreground.
    #[default]
    PadBlur,
    /// Letterbox/pillarbox with black bars.
    PadBlack,
    /// Letterbox/pillarbox with white bars.
    PadWhite,
    /// Center-crop source to fill target aspect ratio with zero bars.
    CropCenter,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextWatermark {
    pub text: String,
    pub position: WatermarkPosition,
    pub font_size: u32,
    pub font_name: String,
    pub color_hex: String,
    pub opacity: f32,
    pub margin_px: u32,
    pub outline: bool,
}

impl Default for TextWatermark {
    fn default() -> Self {
        Self {
            text: String::new(),
            position: WatermarkPosition::BottomRight,
            font_size: 36,
            font_name: String::new(),
            color_hex: "#FFFFFF".into(),
            opacity: 0.85,
            margin_px: 24,
            outline: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BlurRegion {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// Intensity 1..=10 (higher = stronger blur or larger mosaic blocks).
    pub strength: u8,
    /// `true` for crisp pixel mosaic, `false` for soft bicubic blur.
    pub mosaic: bool,
}

impl BlurRegion {
    pub fn is_active(self) -> bool {
        self.width >= 2 && self.height >= 2
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SilenceInterval {
    pub start_seconds: f64,
    pub end_seconds: f64,
    pub duration_seconds: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SilenceReport {
    pub duration_seconds: f64,
    pub threshold_db: f32,
    pub min_silence_seconds: f64,
    pub silences: Vec<SilenceInterval>,
    pub speech_segments: Vec<(f64, f64)>,
}

#[derive(Clone, Debug)]
pub struct ContactSheetOptions {
    pub columns: u32,
    pub rows: u32,
    pub tile_width: u32,
    pub padding: u32,
    pub format: OutputFormat,
    pub quality: u8,
    pub overwrite: bool,
}

impl Default for ContactSheetOptions {
    fn default() -> Self {
        Self {
            columns: 3,
            rows: 3,
            tile_width: 320,
            padding: 8,
            format: OutputFormat::Jpeg,
            quality: 88,
            overwrite: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ImagesToVideoOptions {
    pub transcode: TranscodeOptions,
    pub seconds_per_image: f64,
    pub fade_seconds: f64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: u32,
    pub fit_mode: AspectFitMode,
    pub audio_path: Option<PathBuf>,
    pub audio_volume_db: f32,
    pub loop_audio: bool,
}

impl Default for ImagesToVideoOptions {
    fn default() -> Self {
        Self {
            transcode: TranscodeOptions::default(),
            seconds_per_image: 3.0,
            fade_seconds: 0.4,
            width: None,
            height: None,
            fps: 30,
            fit_mode: AspectFitMode::PadBlur,
            audio_path: None,
            audio_volume_db: 0.0,
            loop_audio: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum StackDirection {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum StackAudioSource {
    #[default]
    First,
    Second,
    Mix,
    Remove,
}

#[derive(Clone, Debug, Default)]
pub struct StackVideosOptions {
    pub transcode: TranscodeOptions,
    pub direction: StackDirection,
    /// For Horizontal: per-side height; for Vertical: per-side width. `None` aligns to first video.
    pub target_size: Option<u32>,
    pub fps: Option<u32>,
    pub audio_source: StackAudioSource,
}

#[derive(Clone, Debug, Default)]
pub struct TrimSegmentsOptions {
    pub transcode: TranscodeOptions,
    /// Ordered list of `(start_seconds, end_seconds)` intervals to keep and stitch seamlessly.
    pub segments: Vec<(f64, f64)>,
    pub audio_only: bool,
}

#[derive(Clone, Debug)]
pub struct ReverseOptions {
    pub transcode: TranscodeOptions,
    /// Memory safety cap on source clip duration (seconds) for full in-memory reversal.
    pub max_duration_seconds: f64,
    pub audio_only: bool,
}

impl Default for ReverseOptions {
    fn default() -> Self {
        Self {
            transcode: TranscodeOptions::default(),
            max_duration_seconds: 120.0,
            audio_only: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ExtractSubtitleFormat {
    #[default]
    Srt,
    Ass,
    Webvtt,
}

impl ExtractSubtitleFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Srt => "srt",
            Self::Ass => "ass",
            Self::Webvtt => "vtt",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ExtractSubtitleOptions {
    /// Zero-based index among subtitle streams in the source file.
    pub stream_index: usize,
    pub format: ExtractSubtitleFormat,
    pub overwrite: bool,
}

#[derive(Clone, Debug)]
pub struct TranscodeOptions {
    pub video_codec: VideoEncoder,
    pub hardware_acceleration: HardwareAcceleration,
    pub crf: u8,
    pub video_bitrate_kbps: Option<u32>,
    pub png_level: u8,
    pub max_width: Option<u32>,
    pub preset: String,
    pub tune: Option<String>,
    pub profile: Option<String>,
    pub ten_bit: bool,
    pub extra_encoder_options: String,
    pub copy_audio: bool,
    pub overwrite: bool,
    pub output_format: OutputFormat,
    pub audio_mode: AudioMode,
    pub audio_codec: AudioCodecChoice,
    pub audio_bit_depth: AudioBitDepth,
    pub audio_bitrate_kbps: u32,
    pub audio_mixdown: AudioMixdown,
    pub audio_sample_rate: Option<u32>,
    pub audio_gain_db: f32,
    pub audio_normalize: bool,
    pub audio_compress: bool,
    pub audio_highpass_hz: u32,
    pub audio_remove_vocals: bool,
    pub audio_delay_ms: i32,
    pub audio_fade_in_seconds: f64,
    pub audio_fade_out_seconds: f64,
    pub audio_trim_silence: bool,
    pub audio_silence_threshold_db: f32,
    pub audio_tracks: AudioTrackSelection,
    pub external_audio: Option<ExternalAudioTrack>,
    pub cover_art_path: Option<PathBuf>,
    pub preserve_cover_art: bool,
    pub subtitle_mode: SubtitleMode,
    pub subtitle_burn_in: Option<SubtitleBurnIn>,
    pub subtitle_embed_path: Option<PathBuf>,
    pub watermark: Option<WatermarkOverlay>,
    pub text_watermark: Option<TextWatermark>,
    pub aspect_ratio: AspectRatio,
    pub aspect_fit_mode: AspectFitMode,
    pub blur_region: Option<BlurRegion>,
    pub video_fade_in_seconds: f64,
    pub video_fade_out_seconds: f64,
    pub speed: f64,
    pub gif_palette: GifPaletteMode,
    pub gif_max_colors: u16,
    pub max_height: Option<u32>,
    pub frame_rate: Option<u32>,
    pub frame_rate_mode: FrameRateMode,
    pub crop: CropMargins,
    pub rotation: VideoRotation,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
    pub deinterlace: DeinterlaceMode,
    pub denoise: DenoiseMode,
    pub sharpen: SharpenMode,
    pub deband: bool,
    pub colorspace_bt709: bool,
    pub grayscale: bool,
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub webp_lossless: bool,
    pub web_optimize: bool,
    pub trim_start_seconds: f64,
    pub trim_end_seconds: Option<f64>,
    pub clear_metadata: bool,
    pub keep_chapters: bool,
    /// Optional selective list of metadata keys to drop (case-insensitive) when `clear_metadata` is false.
    pub strip_metadata_keys: Vec<String>,
    pub stream_copy: bool,
    pub two_pass: bool,
    /// Optional Alpha Split / true-alpha VP9 video workflow.
    pub alpha_split: crate::pro_pipeline::AlphaSplitMode,
    /// Force constant frame rate (VFR -> CFR) using source nominal fps when `frame_rate` is unset.
    pub vfr_to_cfr: bool,
    /// Optional pure-Rust HDR -> SDR filmic tone mapping.
    pub hdr_tonemap: crate::cinema_audio::HdrToneMap,
    /// Optional built-in filmic color look.
    pub builtin_look: crate::cinema_audio::BuiltinLook,
    /// Optional external `.cube` 3D LUT path.
    pub lut_path: Option<PathBuf>,
    /// Blend intensity for color grade / 3D LUT (`0.0..=1.0`, default `1.0`).
    pub lut_intensity: f32,
}

impl Default for TranscodeOptions {
    fn default() -> Self {
        Self {
            video_codec: VideoEncoder::H264,
            hardware_acceleration: HardwareAcceleration::Software,
            crf: 23,
            video_bitrate_kbps: None,
            png_level: 6,
            max_width: None,
            preset: "medium".into(),
            tune: None,
            profile: None,
            ten_bit: false,
            extra_encoder_options: String::new(),
            copy_audio: true,
            overwrite: false,
            output_format: OutputFormat::Mp4,
            audio_mode: AudioMode::Copy,
            audio_codec: AudioCodecChoice::Auto,
            audio_bit_depth: AudioBitDepth::Auto,
            audio_bitrate_kbps: 128,
            audio_mixdown: AudioMixdown::Original,
            audio_sample_rate: None,
            audio_gain_db: 0.,
            audio_normalize: false,
            audio_compress: false,
            audio_highpass_hz: 0,
            audio_remove_vocals: false,
            audio_delay_ms: 0,
            audio_fade_in_seconds: 0.,
            audio_fade_out_seconds: 0.,
            audio_trim_silence: false,
            audio_silence_threshold_db: -40.,
            audio_tracks: AudioTrackSelection::First,
            external_audio: None,
            cover_art_path: None,
            preserve_cover_art: true,
            subtitle_mode: SubtitleMode::None,
            subtitle_burn_in: None,
            subtitle_embed_path: None,
            watermark: None,
            text_watermark: None,
            aspect_ratio: AspectRatio::Original,
            aspect_fit_mode: AspectFitMode::PadBlur,
            blur_region: None,
            video_fade_in_seconds: 0.,
            video_fade_out_seconds: 0.,
            speed: 1.0,
            gif_palette: GifPaletteMode::Diff,
            gif_max_colors: 256,
            max_height: None,
            frame_rate: None,
            frame_rate_mode: FrameRateMode::Constant,
            crop: CropMargins::default(),
            rotation: VideoRotation::None,
            flip_horizontal: false,
            flip_vertical: false,
            deinterlace: DeinterlaceMode::Off,
            denoise: DenoiseMode::Off,
            sharpen: SharpenMode::Off,
            deband: false,
            colorspace_bt709: false,
            grayscale: false,
            brightness: 0.,
            contrast: 1.,
            saturation: 1.,
            webp_lossless: false,
            web_optimize: true,
            trim_start_seconds: 0.,
            trim_end_seconds: None,
            clear_metadata: false,
            keep_chapters: true,
            strip_metadata_keys: Vec::new(),
            stream_copy: false,
            two_pass: false,
            alpha_split: crate::pro_pipeline::AlphaSplitMode::None,
            vfr_to_cfr: false,
            hdr_tonemap: crate::cinema_audio::HdrToneMap::Off,
            builtin_look: crate::cinema_audio::BuiltinLook::None,
            lut_path: None,
            lut_intensity: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VideoEncoder {
    H264,
    H265,
    Vp9,
    Av1,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioMode {
    Copy,
    Remove,
    Transcode,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutputFormat {
    Mp4,
    Mkv,
    Mov,
    Avi,
    Webm,
    Gif,
    M4a,
    Mp3,
    Aac,
    Wav,
    Flac,
    Ogg,
    Opus,
    Jpeg,
    Png,
    Webp,
}

#[derive(Clone, Debug)]
pub struct PreviewFrame {
    pub width: u32,
    pub height: u32,
    /// Tightly packed top-down BGRA pixels (`width * height * 4` bytes).
    pub bgra: Vec<u8>,
    pub timestamp_seconds: f64,
    pub source_width: u32,
    pub source_height: u32,
}

#[derive(Clone, Debug)]
pub struct PreviewPair {
    pub raw: PreviewFrame,
    pub filtered: PreviewFrame,
    pub source_bytes: Option<u64>,
    pub encoded_bytes: Option<u64>,
}

/// Live audio clock sample reported by the audio output backend (e.g., WASAPI).
#[derive(Clone, Copy, Debug)]
pub struct AudioClockSample {
    /// 1-based loop iteration epoch this timestamp belongs to.
    pub loop_epoch: u64,
    /// True audible media timestamp currently exiting the speakers (seconds).
    pub audible_seconds: f64,
}

/// Coordinates startup, loop boundaries, and true audible master-clock timing
/// between independent video and audio preview streaming threads.
#[derive(Default)]
pub struct PreviewSyncBridge {
    query_audio_clock: Option<std::sync::Arc<dyn Fn() -> Option<AudioClockSample> + Send + Sync>>,
    pub video_ready_epoch: std::sync::atomic::AtomicU64,
    pub audio_ready_epoch: std::sync::atomic::AtomicU64,
    pub audio_ended: std::sync::atomic::AtomicBool,
    pub video_ended: std::sync::atomic::AtomicBool,
}

impl std::fmt::Debug for PreviewSyncBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreviewSyncBridge")
            .field(
                "video_ready_epoch",
                &self
                    .video_ready_epoch
                    .load(std::sync::atomic::Ordering::Relaxed),
            )
            .field(
                "audio_ready_epoch",
                &self
                    .audio_ready_epoch
                    .load(std::sync::atomic::Ordering::Relaxed),
            )
            .field(
                "audio_ended",
                &self.audio_ended.load(std::sync::atomic::Ordering::Relaxed),
            )
            .field(
                "video_ended",
                &self.video_ended.load(std::sync::atomic::Ordering::Relaxed),
            )
            .finish()
    }
}

impl PreviewSyncBridge {
    pub fn with_audio_clock(
        query: impl Fn() -> Option<AudioClockSample> + Send + Sync + 'static,
    ) -> Self {
        Self {
            query_audio_clock: Some(std::sync::Arc::new(query)),
            video_ready_epoch: std::sync::atomic::AtomicU64::new(0),
            audio_ready_epoch: std::sync::atomic::AtomicU64::new(0),
            audio_ended: std::sync::atomic::AtomicBool::new(false),
            video_ended: std::sync::atomic::AtomicBool::new(false),
        }
    }

    pub fn sample_audio_clock(&self) -> Option<AudioClockSample> {
        self.query_audio_clock.as_ref().and_then(|f| f())
    }
}

/// Options controlling in-process continuous preview streaming (`stream_preview_with_options`).
#[derive(Clone, Debug, Default)]
pub struct StreamPreviewOptions {
    /// When `true`, skips FFmpeg filter graphs and second BGRA copy: decodes source directly
    /// through `libswscale` into BGRA and allows smooth playback up to 60fps.
    pub raw_only: bool,
    /// Optional legacy master audio clock (media seconds) updated by an external audio thread.
    pub audio_clock: Option<std::sync::Arc<std::sync::Mutex<Option<f64>>>>,
    /// Optional live A/V sync coordinator (startup/loop barrier + hardware-accurate audio clock).
    pub sync_bridge: Option<std::sync::Arc<PreviewSyncBridge>>,
}

/// Interleaved stereo `f32` PCM chunk for live WASAPI audio preview (raw + optional filtered).
#[derive(Clone, Debug)]
pub struct AudioPreviewChunk {
    pub loop_epoch: u64,
    pub timestamp_seconds: f64,
    pub sample_rate: u32,
    pub channels: u16,
    pub raw_f32: Vec<f32>,
    /// Populated when audio filters/mixdown/sample-rate edits are active; empty otherwise.
    pub filtered_f32: Vec<f32>,
}

/// Dual-layer (raw vs processed) waveform peaks and loudness stats for audio preview comparison.
#[derive(Clone, Debug)]
pub struct AudioWaveformSummary {
    pub duration_seconds: f64,
    pub source_sample_rate: u32,
    pub source_channels: u16,
    pub raw_peaks: Vec<f32>,
    pub filtered_peaks: Vec<f32>,
    pub raw_peak_db: f32,
    pub raw_rms_db: f32,
    pub filtered_peak_db: f32,
    pub filtered_rms_db: f32,
    pub clipped: bool,
    pub has_audio_edits: bool,
}

#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub edition: Edition,
    pub performance: PerformanceConfig,
    pub probe: ProbeOptions,
    pub runtime_root: Option<PathBuf>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            edition: Edition::Free,
            performance: PerformanceConfig::default(),
            probe: ProbeOptions::default(),
            runtime_root: None,
        }
    }
}
