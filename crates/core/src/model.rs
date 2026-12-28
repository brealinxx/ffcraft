#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Media,
    Audio,
    Image,
    Pdf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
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
    #[serde(rename = "jpg", alias = "jpeg")]
    Jpeg,
    Png,
    Webp,
    Avif,
    #[serde(alias = "wdp", alias = "hdp")]
    Jxr,
    Ico,
    Icns,
    Bmp,
    Tiff,
    Tga,
    Qoi,
    Dds,
    Ktx2,
    Pdf,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
            Self::Mov => "mov",
            Self::Avi => "avi",
            Self::Webm => "webm",
            Self::Gif => "gif",
            Self::M4a => "m4a",
            Self::Mp3 => "mp3",
            Self::Aac => "aac",
            Self::Wav => "wav",
            Self::Flac => "flac",
            Self::Ogg => "ogg",
            Self::Opus => "opus",
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Avif => "avif",
            Self::Jxr => "jxr",
            Self::Ico => "ico",
            Self::Icns => "icns",
            Self::Bmp => "bmp",
            Self::Tiff => "tiff",
            Self::Tga => "tga",
            Self::Qoi => "qoi",
            Self::Dds => "dds",
            Self::Ktx2 => "ktx2",
            Self::Pdf => "pdf",
        }
    }
    pub fn mode(self) -> Mode {
        match self {
            Self::Jpeg
            | Self::Png
            | Self::Webp
            | Self::Avif
            | Self::Jxr
            | Self::Ico
            | Self::Icns
            | Self::Bmp
            | Self::Tiff
            | Self::Tga
            | Self::Qoi
            | Self::Dds
            | Self::Ktx2 => Mode::Image,
            Self::Pdf => Mode::Pdf,
            _ => Mode::Media,
        }
    }
    pub fn is_icon_pack(self) -> bool {
        matches!(self, Self::Ico | Self::Icns)
    }
    pub fn audio_only(self) -> bool {
        matches!(
            self,
            Self::M4a | Self::Mp3 | Self::Aac | Self::Wav | Self::Flac | Self::Ogg | Self::Opus
        )
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Goal {
    /// Audio-only output uses audio_kbps as its sole rate parameter.
    AudioBitrate,
    Quality(u8),
    Bitrate(u32),
    #[serde(rename = "target_mib")]
    TargetMiB(f64),
    SourcePercent(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Audio {
    Transcode,
    Remove,
    Copy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoCodec {
    H264,
    H265,
    Vp9,
    Av1,
}

impl VideoCodec {
    pub fn encoder(self) -> &'static str {
        match self {
            Self::H264 => "libx264",
            Self::H265 => "libx265",
            Self::Vp9 => "libvpx-vp9",
            Self::Av1 => "libaom-av1",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HardwareAccel {
    #[default]
    Software,
    Auto,
    Nvenc,
    Amf,
    MediaFoundation,
    VideoToolbox,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EncoderPreset {
    Ultrafast,
    Veryfast,
    Fast,
    #[default]
    Medium,
    Slow,
    Slower,
}

impl EncoderPreset {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ultrafast => "ultrafast",
            Self::Veryfast => "veryfast",
            Self::Fast => "fast",
            Self::Medium => "medium",
            Self::Slow => "slow",
            Self::Slower => "slower",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EncoderTune {
    #[default]
    None,
    Film,
    Animation,
    Grain,
    FastDecode,
    ZeroLatency,
}

impl EncoderTune {
    pub fn as_str(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Film => Some("film"),
            Self::Animation => Some("animation"),
            Self::Grain => Some("grain"),
            Self::FastDecode => Some("fastdecode"),
            Self::ZeroLatency => Some("zerolatency"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameRateMode {
    #[default]
    Constant,
    Peak,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Crop {
    #[serde(default)]
    pub top: u32,
    #[serde(default)]
    pub bottom: u32,
    #[serde(default)]
    pub left: u32,
    #[serde(default)]
    pub right: u32,
}

impl Crop {
    pub fn is_empty(self) -> bool {
        self.top == 0 && self.bottom == 0 && self.left == 0 && self.right == 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rotation {
    #[default]
    None,
    Rotate90,
    Rotate180,
    Rotate270,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Deinterlace {
    #[default]
    Off,
    Fast,
    Default,
    Bob,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Denoise {
    #[default]
    Off,
    Light,
    Medium,
    Strong,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sharpen {
    #[default]
    Off,
    Light,
    Medium,
    Strong,
    Adaptive,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioCodec {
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioMixdown {
    #[default]
    Original,
    Mono,
    Stereo,
    Surround51,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioTracks {
    #[default]
    First,
    All,
    Index(usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Subtitles {
    #[default]
    None,
    CopyFirst,
    CopyAll,
    BurnFirst,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatermarkPosition {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
    Center,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GifPalette {
    #[default]
    Diff,
    Full,
    Single,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalAudioMode {
    #[default]
    Replace,
    Mix,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AspectRatio {
    #[default]
    #[serde(alias = "source", alias = "none")]
    Original,
    #[serde(
        rename = "16:9",
        alias = "ratio16x9",
        alias = "16x9",
        alias = "landscape"
    )]
    Ratio16x9,
    #[serde(
        rename = "9:16",
        alias = "ratio9x16",
        alias = "9x16",
        alias = "vertical",
        alias = "portrait"
    )]
    Ratio9x16,
    #[serde(rename = "1:1", alias = "ratio1x1", alias = "1x1", alias = "square")]
    Ratio1x1,
    #[serde(rename = "4:3", alias = "ratio4x3", alias = "4x3")]
    Ratio4x3,
    #[serde(rename = "4:5", alias = "ratio4x5", alias = "4x5")]
    Ratio4x5,
    #[serde(
        rename = "21:9",
        alias = "ratio21x9",
        alias = "21x9",
        alias = "ultrawide"
    )]
    Ratio21x9,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AspectFitMode {
    #[default]
    #[serde(alias = "blur", alias = "blur_bg")]
    PadBlur,
    #[serde(alias = "black", alias = "pad")]
    PadBlack,
    #[serde(alias = "white")]
    PadWhite,
    #[serde(alias = "crop", alias = "fill")]
    CropCenter,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlurRegion {
    #[serde(default)]
    pub x: u32,
    #[serde(default)]
    pub y: u32,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default = "default_blur_strength")]
    pub strength: u8,
    #[serde(default = "default_true")]
    pub mosaic: bool,
}

impl BlurRegion {
    pub fn is_active(self) -> bool {
        self.width >= 2 && self.height >= 2
    }
}

fn default_blur_strength() -> u8 {
    5
}

fn default_text_watermark_pos() -> WatermarkPosition {
    WatermarkPosition::BottomRight
}

fn default_text_watermark_font_size() -> u32 {
    36
}

fn default_text_watermark_color() -> String {
    "#FFFFFF".into()
}

fn default_text_watermark_opacity() -> f32 {
    0.85
}

fn default_text_watermark_margin() -> u32 {
    24
}

/// Parse human/spoken timestamps such as `"90"`, `"90.5"`, `"90s"`, `"1:30"`, `"01:02:03.5"`,
/// `"1m30s"`, `"1h2m3s"`, `"2分30秒"`, or `"30秒"` into seconds.
pub fn parse_timestamp(raw: &str) -> crate::Result<f64> {
    let s = raw.trim();
    if s.is_empty() {
        return Err("时间戳不能为空 / Empty timestamp".into());
    }
    if let Ok(v) = s.parse::<f64>() {
        if v.is_finite() && v >= 0.0 {
            return Ok(v);
        }
        return Err(format!("无效时间值: {s} / Invalid timestamp: {s}"));
    }
    if s.contains(':') {
        let parts: Vec<&str> = s.split(':').collect();
        if parts.len() == 2 || parts.len() == 3 {
            let mut total = 0.0_f64;
            for part in parts {
                let v: f64 = part
                    .trim()
                    .parse()
                    .map_err(|_| format!("无效时间格式: {s} / Invalid timestamp: {s}"))?;
                if !v.is_finite() || v < 0.0 {
                    return Err(format!("无效时间格式: {s} / Invalid timestamp: {s}"));
                }
                total = total * 60.0 + v;
            }
            return Ok(total);
        }
    }
    // Natural spoken units: e.g. 1h2m3.5s, 2分30秒, 45秒, 90s
    let normalized = s
        .replace("小时", "h")
        .replace('时', "h")
        .replace("分钟", "m")
        .replace('分', "m")
        .replace('秒', "s")
        .replace(' ', "");
    let mut num = String::new();
    let mut total = 0.0_f64;
    let mut matched_unit = false;
    for ch in normalized.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            num.push(ch);
        } else {
            let factor = match ch.to_ascii_lowercase() {
                'h' => 3600.0,
                'm' => 60.0,
                's' => 1.0,
                _ => return Err(format!("无法识别的时间格式: {s} / Invalid timestamp: {s}")),
            };
            let v: f64 = num
                .parse()
                .map_err(|_| format!("无法识别的时间格式: {s} / Invalid timestamp: {s}"))?;
            if !v.is_finite() || v < 0.0 {
                return Err(format!("无效时间格式: {s} / Invalid timestamp: {s}"));
            }
            total += v * factor;
            num.clear();
            matched_unit = true;
        }
    }
    if !num.is_empty() {
        let v: f64 = num
            .parse()
            .map_err(|_| format!("无法识别的时间格式: {s} / Invalid timestamp: {s}"))?;
        if !v.is_finite() || v < 0.0 {
            return Err(format!("无效时间格式: {s} / Invalid timestamp: {s}"));
        }
        total += v;
    }
    if matched_unit && total.is_finite() {
        Ok(total)
    } else {
        Err(format!("无法识别的时间格式: {s} / Invalid timestamp: {s}"))
    }
}

fn default_one() -> f32 {
    1.0
}

fn default_one_f64() -> f64 {
    1.0
}
fn default_one_f32() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

fn default_watermark_margin() -> u32 {
    16
}

fn default_watermark_opacity() -> f32 {
    0.75
}

fn default_watermark_scale() -> u32 {
    15
}

fn default_gif_colors() -> u16 {
    256
}

fn default_silence_db() -> f32 {
    -40.0
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub codec: VideoCodec,
    #[serde(default)]
    pub hw_accel: HardwareAccel,
    #[serde(default)]
    pub encoder_preset: EncoderPreset,
    #[serde(default)]
    pub encoder_tune: EncoderTune,
    #[serde(default)]
    pub encoder_profile: String,
    #[serde(default)]
    pub ten_bit: bool,
    #[serde(default)]
    pub extra_options: String,
    pub stream_copy: bool,
    pub two_pass: bool,
    pub clear_metadata: bool,
    #[serde(default = "default_true")]
    pub keep_chapters: bool,
    #[serde(default)]
    pub metadata_strip_categories: Vec<libff::MetadataCategory>,
    #[serde(default)]
    pub metadata_strip_keys: Vec<String>,
    #[serde(default = "default_true")]
    pub preserve_orientation: bool,
    #[serde(default = "default_true")]
    pub preserve_icc_profile: bool,
    #[serde(default = "default_true")]
    pub web_optimize: bool,
    pub trim_start: f64,
    pub trim_end: Option<f64>,
    pub format: Format,
    pub goal: Goal,
    #[serde(default)]
    pub max_width: u32,
    pub max_height: u32,
    pub fps: u32,
    #[serde(default)]
    pub fps_mode: FrameRateMode,
    #[serde(default)]
    pub crop: Crop,
    #[serde(default)]
    pub rotation: Rotation,
    #[serde(default)]
    pub flip_h: bool,
    #[serde(default)]
    pub flip_v: bool,
    #[serde(default)]
    pub deinterlace: Deinterlace,
    #[serde(default)]
    pub denoise: Denoise,
    #[serde(default)]
    pub sharpen: Sharpen,
    #[serde(default)]
    pub deband: bool,
    #[serde(default)]
    pub colorspace_bt709: bool,
    #[serde(default)]
    pub grayscale: bool,
    #[serde(default)]
    pub brightness: f32,
    #[serde(default = "default_one")]
    pub contrast: f32,
    #[serde(default = "default_one")]
    pub saturation: f32,
    pub audio: Audio,
    #[serde(default)]
    pub audio_codec: AudioCodec,
    #[serde(default)]
    pub audio_bit_depth: libff::AudioBitDepth,
    pub audio_kbps: u32,
    #[serde(default)]
    pub audio_mixdown: AudioMixdown,
    #[serde(default)]
    pub audio_sample_rate: u32,
    #[serde(default)]
    pub audio_gain_db: f32,
    #[serde(default)]
    pub audio_normalize: bool,
    #[serde(default)]
    pub audio_compress: bool,
    #[serde(default)]
    pub audio_highpass_hz: u32,
    #[serde(default)]
    pub audio_remove_vocals: bool,
    #[serde(default)]
    pub audio_delay_ms: i32,
    #[serde(default)]
    pub audio_fade_in: f64,
    #[serde(default)]
    pub audio_fade_out: f64,
    #[serde(default)]
    pub audio_trim_silence: bool,
    #[serde(default = "default_silence_db")]
    pub audio_silence_threshold_db: f32,
    #[serde(default)]
    pub audio_tracks: AudioTracks,
    #[serde(default)]
    pub external_audio_path: String,
    #[serde(default)]
    pub external_audio_mode: ExternalAudioMode,
    #[serde(default)]
    pub external_audio_volume_db: f32,
    #[serde(default = "default_true")]
    pub external_audio_loop: bool,
    #[serde(default)]
    pub cover_art_path: String,
    #[serde(default = "default_true")]
    pub preserve_cover_art: bool,
    #[serde(default)]
    pub subtitles: Subtitles,
    #[serde(default)]
    pub subtitle_burn_in: String,
    #[serde(default)]
    pub subtitle_embed_path: String,
    #[serde(default)]
    pub subtitle_font_size: u32,
    #[serde(default)]
    pub subtitle_margin_v: u32,
    #[serde(default)]
    pub subtitle_force_style: String,
    #[serde(default)]
    pub watermark_path: String,
    #[serde(default)]
    pub watermark_position: WatermarkPosition,
    #[serde(default = "default_watermark_margin")]
    pub watermark_margin_px: u32,
    #[serde(default = "default_watermark_opacity")]
    pub watermark_opacity: f32,
    #[serde(default = "default_watermark_scale")]
    pub watermark_scale_percent: u32,
    #[serde(default)]
    pub text_watermark: String,
    #[serde(default = "default_text_watermark_pos")]
    pub text_watermark_position: WatermarkPosition,
    #[serde(default = "default_text_watermark_font_size")]
    pub text_watermark_font_size: u32,
    #[serde(default = "default_text_watermark_color")]
    pub text_watermark_color: String,
    #[serde(default = "default_text_watermark_opacity")]
    pub text_watermark_opacity: f32,
    #[serde(default = "default_text_watermark_margin")]
    pub text_watermark_margin_px: u32,
    #[serde(default)]
    pub aspect_ratio: AspectRatio,
    #[serde(default)]
    pub aspect_fit_mode: AspectFitMode,
    #[serde(default)]
    pub blur_region: Option<BlurRegion>,
    #[serde(default)]
    pub video_fade_in: f64,
    #[serde(default)]
    pub video_fade_out: f64,
    #[serde(default)]
    pub auto_crop: bool,
    #[serde(default = "default_one_f64")]
    pub speed: f64,
    #[serde(default)]
    pub gif_palette: GifPalette,
    #[serde(default = "default_gif_colors")]
    pub gif_max_colors: u16,
    pub png_level: u8,
    #[serde(default)]
    pub webp_lossless: bool,
    #[serde(default)]
    pub image_bg_color: String,
    #[serde(default)]
    pub icon: libff::IconOptions,
    pub image_target_kib: f64,
    pub allow_image_resize: bool,
    #[serde(default)]
    pub alpha_split: libff::AlphaSplitMode,
    #[serde(default)]
    pub vfr_to_cfr: bool,
    #[serde(default)]
    pub hdr_tonemap: libff::HdrToneMap,
    #[serde(default)]
    pub builtin_look: libff::BuiltinLook,
    #[serde(default)]
    pub lut_path: String,
    #[serde(default = "default_one_f32")]
    pub lut_intensity: f32,
    #[serde(default)]
    pub texture: libff::TextureProcessOptions,
    #[serde(default)]
    pub gpu_texture: libff::GpuTextureEncodeOptions,
    #[serde(default)]
    pub pdf: PdfSettings,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PdfAction {
    #[default]
    Compress,
    Merge,
    Split,
    ToImages,
    FromImages,
    Rotate,
    DeletePages,
    ExtractImages,
    Watermark,
}

impl PdfAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Compress => "compress",
            Self::Merge => "merge",
            Self::Split => "split",
            Self::ToImages => "to-images",
            Self::FromImages => "from-images",
            Self::Rotate => "rotate",
            Self::DeletePages => "delete-pages",
            Self::ExtractImages => "extract-images",
            Self::Watermark => "watermark",
        }
    }

    pub fn combines_multiple_inputs(self) -> bool {
        matches!(self, Self::Merge | Self::FromImages)
    }

    pub fn outputs_directory(self) -> bool {
        matches!(self, Self::ToImages | Self::ExtractImages)
    }
}

fn default_pdf_jpeg_quality() -> u8 {
    80
}
fn default_pdf_dpi() -> u32 {
    150
}
fn default_pdf_pages_per_file() -> usize {
    1
}
fn default_pdf_watermark_opacity() -> f32 {
    0.25
}
fn default_pdf_watermark_font_size() -> f32 {
    36.0
}
fn default_pdf_watermark_angle() -> f32 {
    35.0
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PdfSettings {
    #[serde(default)]
    pub action: PdfAction,
    #[serde(default)]
    pub compression: libff::PdfCompressionLevel,
    #[serde(default = "default_pdf_jpeg_quality")]
    pub jpeg_quality: u8,
    #[serde(default)]
    pub max_image_dim: u32,
    #[serde(default)]
    pub page_range: String,
    #[serde(default = "default_pdf_pages_per_file")]
    pub pages_per_file: usize,
    #[serde(default)]
    pub image_format: libff::PdfImageFormat,
    #[serde(default = "default_pdf_dpi")]
    pub dpi: u32,
    #[serde(default)]
    pub page_size: libff::PdfPageSize,
    #[serde(default)]
    pub orientation: libff::PdfOrientation,
    #[serde(default)]
    pub margin_pt: f32,
    #[serde(default)]
    pub rotation: libff::PdfRotation,
    #[serde(default)]
    pub watermark_text: String,
    #[serde(default)]
    pub page_numbers: bool,
    #[serde(default = "default_pdf_watermark_opacity")]
    pub watermark_opacity: f32,
    #[serde(default = "default_pdf_watermark_font_size")]
    pub watermark_font_size: f32,
    #[serde(default = "default_pdf_watermark_angle")]
    pub watermark_angle: f32,
}

impl Default for PdfSettings {
    fn default() -> Self {
        Self {
            action: PdfAction::Compress,
            compression: libff::PdfCompressionLevel::Balanced,
            jpeg_quality: default_pdf_jpeg_quality(),
            max_image_dim: 0,
            page_range: String::new(),
            pages_per_file: default_pdf_pages_per_file(),
            image_format: libff::PdfImageFormat::Png,
            dpi: default_pdf_dpi(),
            page_size: libff::PdfPageSize::FitImage,
            orientation: libff::PdfOrientation::Auto,
            margin_pt: 0.0,
            rotation: libff::PdfRotation::Deg90,
            watermark_text: String::new(),
            page_numbers: false,
            watermark_opacity: default_pdf_watermark_opacity(),
            watermark_font_size: default_pdf_watermark_font_size(),
            watermark_angle: default_pdf_watermark_angle(),
        }
    }
}

impl Settings {
    pub fn new(mode: Mode) -> Self {
        Self {
            codec: VideoCodec::H264,
            hw_accel: HardwareAccel::Software,
            encoder_preset: EncoderPreset::Medium,
            encoder_tune: EncoderTune::None,
            encoder_profile: String::new(),
            ten_bit: false,
            extra_options: String::new(),
            stream_copy: false,
            two_pass: false,
            clear_metadata: false,
            keep_chapters: true,
            metadata_strip_categories: Vec::new(),
            metadata_strip_keys: Vec::new(),
            preserve_orientation: true,
            preserve_icc_profile: true,
            web_optimize: true,
            trim_start: 0.,
            trim_end: None,
            format: match mode {
                Mode::Image => Format::Jpeg,
                Mode::Audio => Format::M4a,
                Mode::Media => Format::Mp4,
                Mode::Pdf => Format::Pdf,
            },
            goal: match mode {
                Mode::Image | Mode::Pdf => Goal::Quality(80),
                Mode::Audio => Goal::AudioBitrate,
                Mode::Media => Goal::Quality(23),
            },
            max_width: 0,
            max_height: 0,
            fps: 0,
            fps_mode: FrameRateMode::Constant,
            crop: Crop::default(),
            rotation: Rotation::None,
            flip_h: false,
            flip_v: false,
            deinterlace: Deinterlace::Off,
            denoise: Denoise::Off,
            sharpen: Sharpen::Off,
            deband: false,
            colorspace_bt709: false,
            grayscale: false,
            brightness: 0.,
            contrast: 1.,
            saturation: 1.,
            audio: Audio::Transcode,
            audio_codec: AudioCodec::Auto,
            audio_bit_depth: libff::AudioBitDepth::Auto,
            audio_kbps: 128,
            audio_mixdown: AudioMixdown::Original,
            audio_sample_rate: 0,
            audio_gain_db: 0.,
            audio_normalize: false,
            audio_compress: false,
            audio_highpass_hz: 0,
            audio_remove_vocals: false,
            audio_delay_ms: 0,
            audio_fade_in: 0.,
            audio_fade_out: 0.,
            audio_trim_silence: false,
            audio_silence_threshold_db: -40.,
            audio_tracks: AudioTracks::First,
            external_audio_path: String::new(),
            external_audio_mode: ExternalAudioMode::Replace,
            external_audio_volume_db: 0.,
            external_audio_loop: true,
            cover_art_path: String::new(),
            preserve_cover_art: true,
            subtitles: Subtitles::None,
            subtitle_burn_in: String::new(),
            subtitle_embed_path: String::new(),
            subtitle_font_size: 0,
            subtitle_margin_v: 0,
            subtitle_force_style: String::new(),
            watermark_path: String::new(),
            watermark_position: WatermarkPosition::TopRight,
            watermark_margin_px: 16,
            watermark_opacity: 0.75,
            watermark_scale_percent: 15,
            text_watermark: String::new(),
            text_watermark_position: WatermarkPosition::BottomRight,
            text_watermark_font_size: 36,
            text_watermark_color: "#FFFFFF".into(),
            text_watermark_opacity: 0.85,
            text_watermark_margin_px: 24,
            aspect_ratio: AspectRatio::Original,
            aspect_fit_mode: AspectFitMode::PadBlur,
            blur_region: None,
            video_fade_in: 0.,
            video_fade_out: 0.,
            auto_crop: false,
            speed: 1.0,
            gif_palette: GifPalette::Diff,
            gif_max_colors: 256,
            png_level: 6,
            webp_lossless: false,
            image_bg_color: String::new(),
            icon: libff::IconOptions::default(),
            image_target_kib: 0.,
            allow_image_resize: false,
            alpha_split: libff::AlphaSplitMode::None,
            vfr_to_cfr: false,
            hdr_tonemap: libff::HdrToneMap::Off,
            builtin_look: libff::BuiltinLook::None,
            lut_path: String::new(),
            lut_intensity: 1.0,
            texture: libff::TextureProcessOptions::default(),
            gpu_texture: libff::GpuTextureEncodeOptions::default(),
            pdf: PdfSettings::default(),
        }
    }

    pub fn has_video_filters(&self) -> bool {
        !self.crop.is_empty()
            || self.auto_crop
            || self.aspect_ratio != AspectRatio::Original
            || self.rotation != Rotation::None
            || self.flip_h
            || self.flip_v
            || self.deinterlace != Deinterlace::Off
            || self.denoise != Denoise::Off
            || self.sharpen != Sharpen::Off
            || self.deband
            || self.grayscale
            || self.brightness.abs() > 0.005
            || (self.contrast - 1.).abs() > 0.005
            || (self.saturation - 1.).abs() > 0.005
            || self.blur_region.is_some_and(|r| r.is_active())
            || self.video_fade_in > 0.01
            || self.video_fade_out > 0.01
            || self.alpha_split.is_active()
            || self.vfr_to_cfr
            || self.hdr_tonemap.is_active()
            || self.builtin_look.is_active()
            || !self.lut_path.trim().is_empty()
            || self.subtitles == Subtitles::BurnFirst
            || !self.subtitle_burn_in.trim().is_empty()
            || !self.watermark_path.trim().is_empty()
            || !self.text_watermark.trim().is_empty()
            || (self.speed - 1.0).abs() > 0.005
    }

    pub fn has_dimension_edits(&self) -> bool {
        self.max_width != 0
            || self.max_height != 0
            || !self.crop.is_empty()
            || self.auto_crop
            || self.aspect_ratio != AspectRatio::Original
            || self.rotation != Rotation::None
            || self.flip_h
            || self.flip_v
    }

    pub fn has_filter_edits(&self) -> bool {
        self.deinterlace != Deinterlace::Off
            || self.denoise != Denoise::Off
            || self.sharpen != Sharpen::Off
            || self.deband
            || self.grayscale
            || self.brightness.abs() > 0.005
            || (self.contrast - 1.).abs() > 0.005
            || (self.saturation - 1.).abs() > 0.005
            || self.blur_region.is_some_and(|r| r.is_active())
            || self.video_fade_in > 0.01
            || self.video_fade_out > 0.01
            || self.alpha_split.is_active()
            || self.vfr_to_cfr
            || self.hdr_tonemap.is_active()
            || self.builtin_look.is_active()
            || !self.lut_path.trim().is_empty()
            || self.subtitles == Subtitles::BurnFirst
            || !self.subtitle_burn_in.trim().is_empty()
            || !self.watermark_path.trim().is_empty()
            || !self.text_watermark.trim().is_empty()
    }

    pub fn video_encoding(&self) -> bool {
        self.format.mode() == Mode::Media
            && !self.format.audio_only()
            && self.format != Format::Gif
            && !self.stream_copy
    }

    pub fn supports_two_pass(&self) -> bool {
        self.video_encoding()
            && self.hw_accel == HardwareAccel::Software
            && (self.format == Format::Webm
                || matches!(self.codec, VideoCodec::H264 | VideoCodec::Vp9))
            && matches!(
                self.goal,
                Goal::Bitrate(_) | Goal::TargetMiB(_) | Goal::SourcePercent(_)
            )
    }

    pub fn target_mib(&self, info: &MediaInfo) -> Option<f64> {
        match self.goal {
            Goal::TargetMiB(mib) => Some(mib),
            Goal::SourcePercent(percent) => {
                Some(info.bytes as f64 / (1024. * 1024.) * f64::from(percent) / 100.)
            }
            _ => None,
        }
    }

    pub fn validate(&self) -> crate::Result<()> {
        if self.format == Format::Pdf {
            if !(10..=100).contains(&self.pdf.jpeg_quality) {
                return Err("PDF 图片质量范围应为 10–100 / PDF JPEG quality must be 10–100".into());
            }
            if !(36..=600).contains(&self.pdf.dpi) {
                return Err("PDF 渲染 DPI 范围应为 36–600 / PDF DPI must be 36–600".into());
            }
            if self.pdf.pages_per_file == 0 || self.pdf.pages_per_file > 10_000 {
                return Err("每份页数应为 1–10000 / Pages per split file must be 1–10000".into());
            }
            if !self.pdf.margin_pt.is_finite() || !(0.0..=200.0).contains(&self.pdf.margin_pt) {
                return Err("PDF 页边距范围应为 0–200 pt / PDF margin must be 0–200 pt".into());
            }
            if !self.pdf.watermark_opacity.is_finite()
                || !(0.05..=1.0).contains(&self.pdf.watermark_opacity)
            {
                return Err(
                    "水印不透明度应为 0.05–1.0 / Watermark opacity must be 0.05–1.0".into(),
                );
            }
            if !self.pdf.watermark_font_size.is_finite()
                || !(8.0..=144.0).contains(&self.pdf.watermark_font_size)
            {
                return Err("水印字号应为 8–144 pt / Watermark font size must be 8–144 pt".into());
            }
            if !self.pdf.watermark_angle.is_finite()
                || !(-180.0..=180.0).contains(&self.pdf.watermark_angle)
            {
                return Err("水印角度应为 -180–180° / Watermark angle must be -180–180".into());
            }
            if self.pdf.max_image_dim != 0 && !(128..=16_000).contains(&self.pdf.max_image_dim) {
                return Err(
                    "内嵌图最大边长应为 0 或 128–16000 px / Max image dimension must be 0 or 128–16000"
                        .into(),
                );
            }
            if self.pdf.action == PdfAction::DeletePages && self.pdf.page_range.trim().is_empty() {
                return Err(
                    "删除页面需指定页码范围（如 2, 4-6） / Specify page range to delete (e.g. 2, 4-6)"
                        .into(),
                );
            }
            if self.pdf.action == PdfAction::Watermark
                && self.pdf.watermark_text.trim().is_empty()
                && !self.pdf.page_numbers
                && !self.clear_metadata
            {
                return Err(
                    "请输入水印文字、勾选页码或勾选清除元数据 / Enter watermark text, enable page numbers, or strip metadata"
                        .into(),
                );
            }
            return Ok(());
        }
        if !self.image_target_kib.is_finite()
            || self.image_target_kib < 0.
            || (self.image_target_kib > 0. && self.format.mode() != Mode::Image)
        {
            return Err("图片目标大小无效 / Invalid image size target".into());
        }
        if self.two_pass && !self.supports_two_pass() {
            return Err("两遍编码需要 H.264 或 VP9 软件码率模式 / Two-pass requires software H.264 or VP9 bitrate encoding".into());
        }
        if matches!(self.goal, Goal::SourcePercent(0 | 101..)) {
            return Err("相对目标范围为 1–100% / Relative target must be 1–100%".into());
        }
        if (self.stream_copy || self.format == Format::Gif)
            && !matches!(self.goal, Goal::Quality(_))
        {
            return Err("此模式无法控制码率 / Rate targeting is unavailable in this mode".into());
        }
        if !self.trim_start.is_finite()
            || self.trim_start < 0.
            || self
                .trim_end
                .is_some_and(|end| !end.is_finite() || end <= self.trim_start)
        {
            return Err("裁剪终点必须晚于起点 / Invalid trim interval".into());
        }
        if self.audio == Audio::Copy
            && (self.speed - 1.0).abs() > 0.005
            && self.format.mode() == Mode::Media
            && !self.format.audio_only()
            && self.format != Format::Gif
        {
            return Err(
                "变速播放不能与复制音轨同用，请改为音频转码或移除音轨 / Speed change requires audio transcode or remove (cannot copy audio)"
                    .into(),
            );
        }
        if self.stream_copy
            && (self.max_height != 0
                || self.max_width != 0
                || self.fps != 0
                || self.has_video_filters()
                || self.format.mode() != Mode::Media
                || self.format.audio_only()
                || self.format == Format::Gif)
        {
            return Err(
                "流复制与缩放、裁剪、滤镜、改帧率或目标格式冲突 / Incompatible stream copy settings"
                    .into(),
            );
        }
        if self.max_height > 8192
            || self.max_height == 1
            || self.max_width > 15360
            || self.max_width == 1
            || self.crop.top > 4096
            || self.crop.bottom > 4096
            || self.crop.left > 4096
            || self.crop.right > 4096
            || self.fps > 120
            || !(16..=512).contains(&self.audio_kbps)
            || self.png_level > 9
            || !self.brightness.is_finite()
            || !(-0.5..=0.5).contains(&self.brightness)
            || !self.contrast.is_finite()
            || !(0.5..=2.0).contains(&self.contrast)
            || !self.saturation.is_finite()
            || !(0.0..=2.0).contains(&self.saturation)
            || !self.audio_gain_db.is_finite()
            || !(-20.0..=20.0).contains(&self.audio_gain_db)
            || !self.speed.is_finite()
            || !(0.25..=4.0).contains(&self.speed)
            || !self.audio_fade_in.is_finite()
            || !(0.0..=600.0).contains(&self.audio_fade_in)
            || !self.audio_fade_out.is_finite()
            || !(0.0..=600.0).contains(&self.audio_fade_out)
            || !self.audio_silence_threshold_db.is_finite()
            || !(-80.0..=-5.0).contains(&self.audio_silence_threshold_db)
            || !self.watermark_opacity.is_finite()
            || !(0.05..=1.0).contains(&self.watermark_opacity)
            || !(5..=80).contains(&self.watermark_scale_percent)
            || !(16..=256).contains(&self.gif_max_colors)
            || !self.external_audio_volume_db.is_finite()
            || !(-40.0..=20.0).contains(&self.external_audio_volume_db)
            || !(-10_000..=10_000).contains(&self.audio_delay_ms)
            || !self.video_fade_in.is_finite()
            || !(0.0..=600.0).contains(&self.video_fade_in)
            || !self.video_fade_out.is_finite()
            || !(0.0..=600.0).contains(&self.video_fade_out)
            || !self.text_watermark_opacity.is_finite()
            || !(0.05..=1.0).contains(&self.text_watermark_opacity)
            || !(10..=240).contains(&self.text_watermark_font_size)
            || self.watermark_margin_px > 512
            || self.text_watermark_margin_px > 512
            || self.subtitle_margin_v > 512
            || !self.lut_intensity.is_finite()
            || !(0.0..=1.0).contains(&self.lut_intensity)
            || self.texture.alpha_dilation_px > 16
        {
            return Err("参数范围无效 / Invalid parameter range".into());
        }
        if !self.text_watermark.trim().is_empty()
            && !self.text_watermark_color.trim().is_empty()
            && libff::parse_hex_rgb(&self.text_watermark_color).is_none()
        {
            return Err("文字水印颜色应为 #RRGGBB / Text watermark color must be #RRGGBB".into());
        }
        if !self.subtitle_embed_path.trim().is_empty() && self.format != Format::Mkv {
            return Err(
                "外挂软字幕封装目前支持 MKV 容器（若需导出 MP4 请改用硬字幕烧录） / Soft subtitle embedding requires MKV format (use subtitle_burn_in for MP4)"
                    .into(),
            );
        }
        if self.audio_sample_rate != 0
            && ![
                8000, 11025, 16000, 22050, 24000, 32000, 44100, 48000, 88200, 96000, 176400, 192000,
            ]
            .contains(&self.audio_sample_rate)
        {
            return Err("音频采样率无效 / Unsupported audio sample rate".into());
        }
        match self.goal {
            Goal::Quality(0) if self.format.mode() == Mode::Image => {
                return Err("图片质量必须为 1–100 / Image quality must be 1–100".into());
            }
            Goal::Quality(v)
                if v > if self.format.mode() == Mode::Image {
                    100
                } else {
                    51
                } =>
            {
                return Err("质量范围无效 / Invalid quality".into());
            }
            Goal::Bitrate(v) if !(16..=200_000).contains(&v) => {
                return Err("码率范围无效 / Invalid bitrate".into());
            }
            Goal::TargetMiB(v) if !v.is_finite() || !(0.01..=1_000_000.).contains(&v) => {
                return Err("目标体积无效 / Invalid target size".into());
            }
            _ => {}
        }
        if !self.image_bg_color.trim().is_empty()
            && libff::parse_hex_rgb(&self.image_bg_color).is_none()
        {
            return Err("背景色格式应为 #RRGGBB / Background color must be #RRGGBB".into());
        }
        if self.icon.corner_radius_percent > 50 {
            return Err("图标圆角百分比应为 0–50 / Icon corner radius must be 0–50%".into());
        }
        if self.icon.padding_percent > 30 {
            return Err("图标内边距百分比应为 0–30 / Icon padding must be 0–30%".into());
        }
        if self.audio_highpass_hz != 0 && !(20..=2000).contains(&self.audio_highpass_hz) {
            return Err(
                "音频高通频率应为 0 或 20–2000 Hz / Audio highpass must be 0 or 20–2000 Hz".into(),
            );
        }
        if self.format.mode() == Mode::Image
            && (!matches!(self.goal, Goal::Quality(_)) || self.fps != 0)
        {
            return Err(
                "图片只支持质量/PNG压缩等级 / Images require quality or PNG compression".into(),
            );
        }
        if self.format.audio_only()
            && (self.audio == Audio::Remove
                || self.max_height != 0
                || self.max_width != 0
                || self.fps != 0
                || self.has_video_filters()
                || self.goal != Goal::AudioBitrate)
        {
            return Err("音频输出不支持此组合 / Unsupported audio output settings".into());
        }
        if !self.format.audio_only() && self.goal == Goal::AudioBitrate {
            return Err(
                "音频码率模式仅用于音频输出 / Audio bitrate mode requires audio output".into(),
            );
        }
        let effective_mp3 = self.format == Format::Mp3
            || (self.audio == Audio::Transcode && self.audio_codec == AudioCodec::Mp3);
        if effective_mp3
            && ![
                16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
            ]
            .contains(&self.audio_kbps)
        {
            return Err(
                "MP3 需要标准码率（最高 320 kb/s） / Use a standard MP3 bitrate up to 320 kb/s"
                    .into(),
            );
        }
        Ok(())
    }

    pub fn duration(&self, source: f64) -> crate::Result<f64> {
        let speed = if self.speed.is_finite() && (0.25..=4.0).contains(&self.speed) {
            self.speed
        } else {
            1.0
        };
        if self.trim_start == 0. && self.trim_end.is_none() {
            return Ok(source / speed);
        }
        let end = self.trim_end.unwrap_or(source).min(source);
        if end <= self.trim_start {
            return Err("裁剪区间超出源文件时长 / Trim outside source duration".into());
        }
        Ok((end - self.trim_start) / speed)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StreamSummary {
    pub index: usize,
    pub codec: String,
    pub channels: u16,
    pub sample_rate: u32,
    pub language: Option<String>,
    pub title: Option<String>,
    pub sample_format: Option<String>,
    pub channel_layout: Option<String>,
    pub bit_rate: u64,
}

#[derive(Clone, Debug, Default)]
pub struct MediaInfo {
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_video: bool,
    pub has_audio: bool,
    pub bytes: u64,
    pub format_name: String,
    pub format_long_name: String,
    pub overall_bit_rate: u64,
    pub video_codec: String,
    pub video_pixel_format: String,
    pub video_bit_depth: u8,
    pub video_color_space: String,
    pub video_color_primaries: String,
    pub video_color_transfer: String,
    pub video_color_range: String,
    pub video_sar: String,
    pub video_bit_rate: u64,
    pub video_frames: u64,
    pub audio_codec: String,
    pub audio_kbps: u32,
    pub audio_tracks: Vec<StreamSummary>,
    pub subtitle_tracks: Vec<StreamSummary>,
    pub chapter_count: usize,
    pub chapters: Vec<libff::MediaChapter>,
    pub is_pdf: bool,
    pub pdf_pages: usize,
    pub pdf_version: String,
    pub pdf_embedded_images: usize,
    pub icon_sizes: Vec<u32>,
    pub has_alpha: bool,
    pub metadata: std::collections::BTreeMap<String, String>,
}

#[cfg(test)]
mod model_tests {
    use super::*;

    #[test]
    fn parse_timestamp_supports_numeric_clock_and_spoken_units() {
        assert!((parse_timestamp("90").unwrap() - 90.0).abs() < 1e-6);
        assert!((parse_timestamp("12.5s").unwrap() - 12.5).abs() < 1e-6);
        assert!((parse_timestamp("1:30").unwrap() - 90.0).abs() < 1e-6);
        assert!((parse_timestamp("01:02:03.5").unwrap() - 3723.5).abs() < 1e-6);
        assert!((parse_timestamp("2分30秒").unwrap() - 150.0).abs() < 1e-6);
        assert!((parse_timestamp("1小时2分3秒").unwrap() - 3723.0).abs() < 1e-6);
        assert!(parse_timestamp("").is_err());
        assert!(parse_timestamp("-5").is_err());
    }

    #[test]
    fn invert_remove_segments_handles_overlap_and_edges() {
        let kept = crate::invert_remove_segments(10.0, &[(2.0, 4.0), (3.5, 6.0)]);
        assert_eq!(kept, vec![(0.0, 2.0), (6.0, 10.0)]);
    }
}
