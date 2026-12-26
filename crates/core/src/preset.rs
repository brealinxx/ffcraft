use crate::{
    Audio, AudioCodec, AudioMixdown, AudioTracks, EncoderPreset, Format, FrameRateMode, Goal,
    HardwareAccel, Mode, PdfAction, PdfSettings, Settings, Subtitles, VideoCodec, libff,
};

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Preset {
    pub id: String,
    pub name_zh: String,
    pub name_en: String,
    pub description_zh: String,
    pub description_en: String,
    pub mode: Mode,
    pub builtin: bool,
    pub settings: Settings,
}

impl Preset {
    pub fn label(&self, english: bool) -> &str {
        if english {
            &self.name_en
        } else {
            &self.name_zh
        }
    }

    pub fn description(&self, english: bool) -> &str {
        if english {
            &self.description_en
        } else {
            &self.description_zh
        }
    }
}

/// Curated HandBrake-inspired presets tailored for Media, Audio, and Image workflows.
pub fn builtin_presets(mode: Mode) -> Vec<Preset> {
    match mode {
        Mode::Media => vec![
            Preset {
                id: "fast_1080p30".into(),
                name_zh: "通用 1080p 均衡".into(),
                name_en: "Fast 1080p30".into(),
                description_zh:
                    "MP4 · H.264 CRF 22 · 最高 1080p / 30fps 峰值 · AAC 160k · Web 优化".into(),
                description_en:
                    "MP4 · H.264 CRF 22 · Max 1080p / 30fps peak · AAC 160k · Web optimized".into(),
                mode: Mode::Media,
                builtin: true,
                settings: Settings {
                    format: Format::Mp4,
                    codec: VideoCodec::H264,
                    encoder_preset: EncoderPreset::Fast,
                    goal: Goal::Quality(22),
                    max_height: 1080,
                    fps: 30,
                    fps_mode: FrameRateMode::Peak,
                    audio: Audio::Transcode,
                    audio_kbps: 160,
                    web_optimize: true,
                    ..Settings::new(Mode::Media)
                },
            },
            Preset {
                id: "hw_fast_1080p".into(),
                name_zh: "硬件极速 1080p".into(),
                name_en: "Hardware Fast 1080p".into(),
                description_zh: "自动调用 NVENC / AMF / MF 硬件加速，不可用时自动回退软件编码"
                    .into(),
                description_en:
                    "Auto GPU encode via NVENC / AMF / MF with automatic software fallback".into(),
                mode: Mode::Media,
                builtin: true,
                settings: Settings {
                    format: Format::Mp4,
                    codec: VideoCodec::H264,
                    hw_accel: HardwareAccel::Auto,
                    encoder_preset: EncoderPreset::Fast,
                    goal: Goal::Quality(23),
                    max_height: 1080,
                    audio: Audio::Transcode,
                    audio_kbps: 160,
                    web_optimize: true,
                    ..Settings::new(Mode::Media)
                },
            },
            Preset {
                id: "hq_1080p_mkv".into(),
                name_zh: "高清 1080p 多轨珍藏".into(),
                name_en: "HQ 1080p Surround".into(),
                description_zh: "MKV · H.265 10-bit CRF 20 · 保留全部音轨与内嵌字幕".into(),
                description_en: "MKV · H.265 10-bit CRF 20 · Keep all audio tracks & subtitles"
                    .into(),
                mode: Mode::Media,
                builtin: true,
                settings: Settings {
                    format: Format::Mkv,
                    codec: VideoCodec::H265,
                    encoder_preset: EncoderPreset::Slow,
                    ten_bit: true,
                    goal: Goal::Quality(20),
                    max_height: 1080,
                    audio: Audio::Copy,
                    audio_tracks: AudioTracks::All,
                    subtitles: Subtitles::CopyAll,
                    ..Settings::new(Mode::Media)
                },
            },
            Preset {
                id: "web_720p_compact".into(),
                name_zh: "网页/社交轻量 720p".into(),
                name_en: "Web Social 720p".into(),
                description_zh: "MP4 · H.264 CRF 25 · 720p / 30fps · 立体声响度均衡 · 快速起播"
                    .into(),
                description_en: "MP4 · H.264 CRF 25 · 720p / 30fps · Stereo loudnorm · Faststart"
                    .into(),
                mode: Mode::Media,
                builtin: true,
                settings: Settings {
                    format: Format::Mp4,
                    codec: VideoCodec::H264,
                    encoder_preset: EncoderPreset::Fast,
                    goal: Goal::Quality(25),
                    max_height: 720,
                    fps: 30,
                    fps_mode: FrameRateMode::Peak,
                    audio: Audio::Transcode,
                    audio_kbps: 128,
                    audio_mixdown: AudioMixdown::Stereo,
                    audio_normalize: true,
                    web_optimize: true,
                    ..Settings::new(Mode::Media)
                },
            },
            Preset {
                id: "archive_hevc_10bit".into(),
                name_zh: "高压缩 10-bit 归档".into(),
                name_en: "Archive HEVC 10-bit".into(),
                description_zh: "MKV · H.265 10-bit CRF 21 · 去色带 · 原分辨率 · 全轨保留".into(),
                description_en:
                    "MKV · H.265 10-bit CRF 21 · Deband · Source resolution · Keep all tracks"
                        .into(),
                mode: Mode::Media,
                builtin: true,
                settings: Settings {
                    format: Format::Mkv,
                    codec: VideoCodec::H265,
                    encoder_preset: EncoderPreset::Medium,
                    ten_bit: true,
                    deband: true,
                    goal: Goal::Quality(21),
                    audio: Audio::Copy,
                    audio_tracks: AudioTracks::All,
                    subtitles: Subtitles::CopyAll,
                    ..Settings::new(Mode::Media)
                },
            },
            Preset {
                id: "remux_lossless".into(),
                name_zh: "无损极速转封装".into(),
                name_en: "Lossless Remux".into(),
                description_zh: "直接复制视频/音频/字幕流到 MKV，秒级完成、零画质损失".into(),
                description_en: "Stream-copy video, audio, and subtitles into MKV with zero loss"
                    .into(),
                mode: Mode::Media,
                builtin: true,
                settings: Settings {
                    format: Format::Mkv,
                    stream_copy: true,
                    audio: Audio::Copy,
                    audio_tracks: AudioTracks::All,
                    subtitles: Subtitles::CopyAll,
                    ..Settings::new(Mode::Media)
                },
            },
            Preset {
                id: "hdr_to_sdr_bt709".into(),
                name_zh: "HDR 转 BT.709 通用 1080p".into(),
                name_en: "HDR to SDR BT.709 1080p".into(),
                description_zh: "将 BT.2020 HDR 素材转为标准 Rec.709 8-bit MP4，避免泛灰发白"
                    .into(),
                description_en: "Convert BT.2020 footage to standard Rec.709 8-bit MP4".into(),
                mode: Mode::Media,
                builtin: true,
                settings: Settings {
                    format: Format::Mp4,
                    codec: VideoCodec::H264,
                    max_height: 1080,
                    goal: Goal::Quality(21),
                    colorspace_bt709: true,
                    ..Settings::new(Mode::Media)
                },
            },
            Preset {
                id: "pro_alpha_split_lr".into(),
                name_zh: "专业 · 左彩右灰 MP4（特效/手游）".into(),
                name_en: "Pro · Alpha Split L/R MP4 (VFX/Unity)".into(),
                description_zh: "将透明通道视频拼合为左半 RGB + 右半 Alpha 灰度 MP4，移动端 GPU 直接硬解"
                    .into(),
                description_en: "Pack alpha video as Left RGB + Right grayscale Alpha MP4 for mobile/game shaders"
                    .into(),
                mode: Mode::Media,
                builtin: true,
                settings: Settings {
                    format: Format::Mp4,
                    codec: VideoCodec::H264,
                    goal: Goal::Quality(20),
                    alpha_split: libff::AlphaSplitMode::LeftColorRightAlpha,
                    ..Settings::new(Mode::Media)
                },
            },
            Preset {
                id: "pro_vp9_alpha_webm".into(),
                name_zh: "专业 · VP9 真透明 WebM".into(),
                name_en: "Pro · True-Alpha VP9 WebM".into(),
                description_zh: "保留完整 YUVA420P 透明通道输出 WebM，浏览器与网页特效直接播放"
                    .into(),
                description_en: "Preserve true YUVA420P alpha channel in WebM for web/VFX playback"
                    .into(),
                mode: Mode::Media,
                builtin: true,
                settings: Settings {
                    format: Format::Webm,
                    codec: VideoCodec::Vp9,
                    goal: Goal::Quality(28),
                    alpha_split: libff::AlphaSplitMode::PreserveAlphaVp9,
                    ..Settings::new(Mode::Media)
                },
            },
            Preset {
                id: "pro_vfr_to_cfr_edit".into(),
                name_zh: "专业 · 录屏 VFR → CFR 剪辑规范".into(),
                name_en: "Pro · Screen Capture VFR -> CFR".into(),
                description_zh: "强制恒定帧率 + 高画质 H.264，彻底解决录屏进剪辑软件音画脱同步"
                    .into(),
                description_en: "Lock variable frame rate captures to constant fps for NLE sync"
                    .into(),
                mode: Mode::Media,
                builtin: true,
                settings: Settings {
                    format: Format::Mp4,
                    codec: VideoCodec::H264,
                    goal: Goal::Quality(18),
                    vfr_to_cfr: true,
                    ..Settings::new(Mode::Media)
                },
            },
            Preset {
                id: "pro_cinema_aces_look".into(),
                name_zh: "专业 · ACES 电影映射 + 暖调 Look".into(),
                name_en: "Pro · ACES Filmic + Cinema Warm Look".into(),
                description_zh: "ACES 电影高光柔和压缩 + 电影暖调色彩风格，支持预览舞台实时分屏对比"
                    .into(),
                description_en: "ACES filmic highlight roll-off + warm cinema look with live split preview"
                    .into(),
                mode: Mode::Media,
                builtin: true,
                settings: Settings {
                    format: Format::Mp4,
                    codec: VideoCodec::H264,
                    goal: Goal::Quality(19),
                    hdr_tonemap: libff::HdrToneMap::AcesFilmic,
                    builtin_look: libff::BuiltinLook::CinemaWarm,
                    ..Settings::new(Mode::Media)
                },
            },
            Preset {
                id: "pro_nle_proxy_1080p".into(),
                name_zh: "专业 · 1080p 剪辑代理 (All-I 顺滑拖动)".into(),
                name_en: "Pro · 1080p Edit Proxy (All-I Scrubbing)".into(),
                description_zh: "关键帧全帧内编码 (keyint=1) + CFR，剪辑时间线零卡顿拖动".into(),
                description_en: "All-Intra keyint=1 + CFR 1080p proxy for buttery NLE timeline scrubbing"
                    .into(),
                mode: Mode::Media,
                builtin: true,
                settings: Settings {
                    format: Format::Mov,
                    codec: VideoCodec::H264,
                    encoder_preset: EncoderPreset::Veryfast,
                    goal: Goal::Quality(18),
                    max_height: 1080,
                    vfr_to_cfr: true,
                    extra_options: "keyint=1:min-keyint=1".into(),
                    ..Settings::new(Mode::Media)
                },
            },
        ],
        Mode::Audio => vec![
            Preset {
                id: "audio_aac_hq".into(),
                name_zh: "高质量 AAC (M4A)".into(),
                name_en: "High Quality M4A".into(),
                description_zh: "M4A · AAC 192 kb/s · 48 kHz".into(),
                description_en: "M4A · AAC 192 kb/s · 48 kHz".into(),
                mode: Mode::Audio,
                builtin: true,
                settings: Settings {
                    format: Format::M4a,
                    audio_codec: AudioCodec::Aac,
                    audio_kbps: 192,
                    audio_sample_rate: 48000,
                    ..Settings::new(Mode::Audio)
                },
            },
            Preset {
                id: "audio_podcast_norm".into(),
                name_zh: "播客/语音响度均衡".into(),
                name_en: "Podcast Loudnorm".into(),
                description_zh: "M4A · 128 kb/s · 立体声 · EBU R128 响度归一化".into(),
                description_en: "M4A · 128 kb/s · Stereo · EBU R128 loudness normalization".into(),
                mode: Mode::Audio,
                builtin: true,
                settings: Settings {
                    format: Format::M4a,
                    audio_kbps: 128,
                    audio_mixdown: AudioMixdown::Stereo,
                    audio_normalize: true,
                    ..Settings::new(Mode::Audio)
                },
            },
            Preset {
                id: "audio_mp3_compat".into(),
                name_zh: "通用 MP3 320k".into(),
                name_en: "Universal MP3 320k".into(),
                description_zh: "MP3 · 320 kb/s · 广泛兼容各类播放器与车载".into(),
                description_en: "MP3 · 320 kb/s · Broad player & car stereo compatibility".into(),
                mode: Mode::Audio,
                builtin: true,
                settings: Settings {
                    format: Format::Mp3,
                    audio_kbps: 320,
                    ..Settings::new(Mode::Audio)
                },
            },
            Preset {
                id: "audio_flac_lossless".into(),
                name_zh: "无损 FLAC 归档".into(),
                name_en: "Lossless FLAC".into(),
                description_zh: "FLAC 无损压缩，保留原始声道与采样率".into(),
                description_en: "Lossless FLAC keeping original channels and sample rate".into(),
                mode: Mode::Audio,
                builtin: true,
                settings: Settings {
                    format: Format::Flac,
                    ..Settings::new(Mode::Audio)
                },
            },
            Preset {
                id: "audio_wav_24bit".into(),
                name_zh: "母带级 24-bit WAV".into(),
                name_en: "Mastering 24-bit WAV".into(),
                description_zh: "未压缩 24-bit PCM · 48 kHz · 适合剪辑与后期制作".into(),
                description_en: "Uncompressed 24-bit PCM · 48 kHz · Ready for DAW/NLE".into(),
                mode: Mode::Audio,
                builtin: true,
                settings: Settings {
                    format: Format::Wav,
                    audio_bit_depth: libff::AudioBitDepth::Bit24,
                    audio_sample_rate: 48000,
                    ..Settings::new(Mode::Audio)
                },
            },
            Preset {
                id: "audio_pro_opus_96k".into(),
                name_zh: "专业 · 高效 Opus 96k（游戏/语音）".into(),
                name_en: "Pro · Opus 96k (Game/Voice)".into(),
                description_zh: "Opus 96 kb/s · 48 kHz · 极高压缩比与低延迟，适合游戏与网页音频"
                    .into(),
                description_en: "Opus 96 kb/s · 48 kHz · High efficiency for games & web".into(),
                mode: Mode::Audio,
                builtin: true,
                settings: Settings {
                    format: Format::Opus,
                    audio_codec: AudioCodec::Opus,
                    audio_kbps: 96,
                    audio_sample_rate: 48000,
                    ..Settings::new(Mode::Audio)
                },
            },
        ],
        Mode::Image => vec![
            Preset {
                id: "image_webp_web".into(),
                name_zh: "网页轻量 WebP".into(),
                name_en: "Web Compact WebP".into(),
                description_zh: "WebP 质量 82 · 兼顾画质与体积".into(),
                description_en: "WebP quality 82 · Balanced clarity and size".into(),
                mode: Mode::Image,
                builtin: true,
                settings: Settings {
                    format: Format::Webp,
                    goal: Goal::Quality(82),
                    ..Settings::new(Mode::Image)
                },
            },
            Preset {
                id: "image_jpg_photo".into(),
                name_zh: "高画质照片 JPG".into(),
                name_en: "Photo JPG Q90".into(),
                description_zh: "JPEG 质量 90 · 适合分享与相册存储".into(),
                description_en: "JPEG quality 90 · Great for photos and sharing".into(),
                mode: Mode::Image,
                builtin: true,
                settings: Settings {
                    format: Format::Jpeg,
                    goal: Goal::Quality(90),
                    ..Settings::new(Mode::Image)
                },
            },
            Preset {
                id: "image_png_lossless".into(),
                name_zh: "无损 PNG (压缩 9)".into(),
                name_en: "Lossless PNG Max".into(),
                description_zh: "PNG 最高无损压缩等级 9 · 适合截图与 UI 素材".into(),
                description_en: "PNG max lossless compression level 9 · Ideal for screenshots"
                    .into(),
                mode: Mode::Image,
                builtin: true,
                settings: Settings {
                    format: Format::Png,
                    png_level: 9,
                    ..Settings::new(Mode::Image)
                },
            },
            Preset {
                id: "image_windows_ico".into(),
                name_zh: "Windows ICO 多尺寸图标集".into(),
                name_en: "Windows ICO Icon Pack".into(),
                description_zh: "打包 16/24/32/48/64/128/256 px 透明 PNG 帧为标准 .ico".into(),
                description_en: "Multi-size 16–256 px Windows .ico icon pack".into(),
                mode: Mode::Image,
                builtin: true,
                settings: Settings {
                    format: Format::Ico,
                    icon: libff::IconOptions {
                        sizes: libff::DEFAULT_WINDOWS_ICO_SIZES.to_vec(),
                        fit: libff::IconFitMode::Contain,
                        corner_radius_percent: 0,
                        padding_percent: 0,
                        background_rgb: None,
                    },
                    ..Settings::new(Mode::Image)
                },
            },
            Preset {
                id: "image_apple_icns".into(),
                name_zh: "Apple ICNS macOS 图标集".into(),
                name_en: "Apple ICNS App Icon".into(),
                description_zh: "打包 16–1024 px 苹果圆角图标集为标准 macOS .icns".into(),
                description_en: "Multi-size 16–1024 px macOS .icns with subtle squircle radius"
                    .into(),
                mode: Mode::Image,
                builtin: true,
                settings: Settings {
                    format: Format::Icns,
                    icon: libff::IconOptions {
                        sizes: libff::DEFAULT_APPLE_ICNS_SIZES.to_vec(),
                        fit: libff::IconFitMode::Cover,
                        corner_radius_percent: 22,
                        padding_percent: 6,
                        background_rgb: None,
                    },
                    ..Settings::new(Mode::Image)
                },
            },
            Preset {
                id: "image_avif_ultra".into(),
                name_zh: "AVIF 极致体积图片".into(),
                name_en: "AVIF Ultra Compact".into(),
                description_zh: "新一代 AVIF 编码（质量 72）· 体积远小于 JPG/WebP".into(),
                description_en: "Next-gen AVIF Q72 · Smaller than JPEG and WebP".into(),
                mode: Mode::Image,
                builtin: true,
                settings: Settings {
                    format: Format::Avif,
                    goal: Goal::Quality(72),
                    ..Settings::new(Mode::Image)
                },
            },
            Preset {
                id: "image_webp_lossless".into(),
                name_zh: "WebP 无损图片".into(),
                name_en: "Lossless WebP".into(),
                description_zh: "保留完整像素与透明通道，比无损 PNG 体积更小".into(),
                description_en: "Pixel-perfect lossless WebP with alpha channel".into(),
                mode: Mode::Image,
                builtin: true,
                settings: Settings {
                    format: Format::Webp,
                    webp_lossless: true,
                    ..Settings::new(Mode::Image)
                },
            },
            Preset {
                id: "image_pro_unity_tga_pot".into(),
                name_zh: "专业 · 游戏贴图 TGA（POT 对齐 + 防黑边扩色）".into(),
                name_en: "Pro · Game Texture TGA (POT + Alpha Dilate)".into(),
                description_zh: "自动对齐至 2 的幂次（上限 2048）+ 4px 边缘扩色导出无损 TGA"
                    .into(),
                description_en: "Align to nearest power-of-two (max 2048) + 4px alpha dilation to TGA"
                    .into(),
                mode: Mode::Image,
                builtin: true,
                settings: Settings {
                    format: Format::Tga,
                    texture: libff::TextureProcessOptions {
                        pot_align: libff::PotAlignMode::Nearest,
                        max_dimension: 2048,
                        alpha_dilation_px: 4,
                        ..libff::TextureProcessOptions::default()
                    },
                    ..Settings::new(Mode::Image)
                },
            },
            Preset {
                id: "image_pro_normal_dx_gl".into(),
                name_zh: "专业 · 法线贴图 DirectX ↔ OpenGL (翻转 G)".into(),
                name_en: "Pro · Normal Map DirectX <-> OpenGL (Flip Y)".into(),
                description_zh: "翻转法线绿通道并重新归一化单位法线向量，无损 PNG 输出".into(),
                description_en: "Flip normal green channel and renormalize tangent vectors to PNG"
                    .into(),
                mode: Mode::Image,
                builtin: true,
                settings: Settings {
                    format: Format::Png,
                    texture: libff::TextureProcessOptions {
                        flip_normal_y: true,
                        renormalize_normal: true,
                        ..libff::TextureProcessOptions::default()
                    },
                    ..Settings::new(Mode::Image)
                },
            },
            Preset {
                id: "image_pro_dds_bc3_mip".into(),
                name_zh: "专业 · GPU 纹理 DDS (BC3/DXT5 + Mipmap)".into(),
                name_en: "Pro · GPU Texture DDS (BC3/DXT5 + Mipmaps)".into(),
                description_zh: "POT 对齐 + BC3(DXT5) 块压缩 + 完整 Mipmap 链，Unity/Unreal/DirectX 直读"
                    .into(),
                description_en: "POT aligned + BC3 (DXT5) block compression + full Mipmap chain"
                    .into(),
                mode: Mode::Image,
                builtin: true,
                settings: Settings {
                    format: Format::Dds,
                    texture: libff::TextureProcessOptions {
                        pot_align: libff::PotAlignMode::Nearest,
                        max_dimension: 2048,
                        alpha_dilation_px: 2,
                        ..libff::TextureProcessOptions::default()
                    },
                    gpu_texture: libff::GpuTextureEncodeOptions {
                        compression: libff::GpuTextureCompression::Bc3,
                        generate_mipmaps: true,
                        ..libff::GpuTextureEncodeOptions::default()
                    },
                    ..Settings::new(Mode::Image)
                },
            },
            Preset {
                id: "image_pro_ktx2_bc5_normal".into(),
                name_zh: "专业 · 法线纹理 KTX2 (BC5 + Mipmap)".into(),
                name_en: "Pro · Normal Map KTX2 (BC5 + Mipmaps)".into(),
                description_zh: "BC5 双通道法线压缩 + Mipmap 链输出标准 Khronos KTX2.0 容器".into(),
                description_en: "BC5 two-channel normal map compression + Mipmaps into Khronos KTX2"
                    .into(),
                mode: Mode::Image,
                builtin: true,
                settings: Settings {
                    format: Format::Ktx2,
                    texture: libff::TextureProcessOptions {
                        pot_align: libff::PotAlignMode::Nearest,
                        renormalize_normal: true,
                        ..libff::TextureProcessOptions::default()
                    },
                    gpu_texture: libff::GpuTextureEncodeOptions {
                        compression: libff::GpuTextureCompression::Bc5,
                        generate_mipmaps: true,
                        ..libff::GpuTextureEncodeOptions::default()
                    },
                    ..Settings::new(Mode::Image)
                },
            },
        ],
        Mode::Pdf => vec![
            Preset {
                id: "pdf_compress_balanced".into(),
                name_zh: "PDF 均衡瘦身".into(),
                name_en: "PDF Balanced Compress".into(),
                description_zh: "压缩流结构并优化内嵌大图（质量 78），适合邮件与传输".into(),
                description_en: "Compress streams & optimize large embedded images (Q78)".into(),
                mode: Mode::Pdf,
                builtin: true,
                settings: Settings {
                    pdf: PdfSettings {
                        action: PdfAction::Compress,
                        compression: libff::PdfCompressionLevel::Balanced,
                        jpeg_quality: 78,
                        ..PdfSettings::default()
                    },
                    ..Settings::new(Mode::Pdf)
                },
            },
            Preset {
                id: "pdf_merge_all".into(),
                name_zh: "合并多个 PDF / 图片".into(),
                name_en: "Merge PDFs & Images".into(),
                description_zh: "将勾选的多个 PDF 与图片按列表顺序无缝合并为一份 PDF".into(),
                description_en: "Combine checked PDFs & images in queue order into one PDF".into(),
                mode: Mode::Pdf,
                builtin: true,
                settings: Settings {
                    pdf: PdfSettings {
                        action: PdfAction::Merge,
                        ..PdfSettings::default()
                    },
                    ..Settings::new(Mode::Pdf)
                },
            },
            Preset {
                id: "pdf_to_png_150".into(),
                name_zh: "PDF 逐页转高清图片".into(),
                name_en: "PDF Pages to PNG (150 DPI)".into(),
                description_zh: "使用内置纯 Rust 渲染引擎按 150 DPI 导出每页为 PNG".into(),
                description_en: "Render every PDF page to crisp 150 DPI PNG images".into(),
                mode: Mode::Pdf,
                builtin: true,
                settings: Settings {
                    pdf: PdfSettings {
                        action: PdfAction::ToImages,
                        image_format: libff::PdfImageFormat::Png,
                        dpi: 150,
                        ..PdfSettings::default()
                    },
                    ..Settings::new(Mode::Pdf)
                },
            },
            Preset {
                id: "pdf_images_to_a4".into(),
                name_zh: "图片合成为 A4 PDF".into(),
                name_en: "Images to A4 PDF".into(),
                description_zh: "将多张图片居中排版为标准 A4 文档（边距 24 pt）".into(),
                description_en: "Pack selected images into a standard A4 PDF with 24pt margin"
                    .into(),
                mode: Mode::Pdf,
                builtin: true,
                settings: Settings {
                    pdf: PdfSettings {
                        action: PdfAction::FromImages,
                        page_size: libff::PdfPageSize::A4,
                        orientation: libff::PdfOrientation::Auto,
                        margin_pt: 24.0,
                        jpeg_quality: 88,
                        ..PdfSettings::default()
                    },
                    ..Settings::new(Mode::Pdf)
                },
            },
            Preset {
                id: "pdf_split_single".into(),
                name_zh: "按单页拆分 PDF".into(),
                name_en: "Split PDF Per Page".into(),
                description_zh: "将 PDF 的每一页分别保存为独立 PDF 文档".into(),
                description_en: "Split each page into its own standalone PDF document".into(),
                mode: Mode::Pdf,
                builtin: true,
                settings: Settings {
                    pdf: PdfSettings {
                        action: PdfAction::Split,
                        pages_per_file: 1,
                        ..PdfSettings::default()
                    },
                    ..Settings::new(Mode::Pdf)
                },
            },
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_builtin_presets_are_valid() {
        for mode in [Mode::Media, Mode::Audio, Mode::Image, Mode::Pdf] {
            let presets = builtin_presets(mode);
            assert!(!presets.is_empty());
            for preset in presets {
                assert_eq!(preset.mode, mode);
                preset
                    .settings
                    .validate()
                    .unwrap_or_else(|err| panic!("preset {} invalid: {err}", preset.id));
            }
        }
    }

    #[test]
    fn settings_deserialize_legacy_json_without_new_fields() {
        let legacy = serde_json::json!({
            "codec": "h264",
            "stream_copy": false,
            "two_pass": false,
            "clear_metadata": false,
            "trim_start": 0.0,
            "trim_end": null,
            "format": "mp4",
            "goal": { "quality": 23 },
            "max_height": 0,
            "fps": 0,
            "audio": "transcode",
            "audio_kbps": 128,
            "png_level": 6,
            "image_target_kib": 0.0,
            "allow_image_resize": false
        });
        let parsed: Settings = serde_json::from_value(legacy).expect("legacy settings deserialize");
        assert_eq!(parsed, Settings::new(Mode::Media));
    }
}
