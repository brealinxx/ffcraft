use super::*;

pub(super) type Description = (&'static str, &'static str);

pub(super) trait ParameterHelp: InteractiveElement + Sized {
    fn parameter_help(
        self,
        title: &'static str,
        (zh, en): Description,
        cx: &Context<TrialWorkspace>,
    ) -> Self {
        self.capture_any_mouse_down(cx.listener(
            move |this, event: &gpui_kit::MouseDownEvent, window, cx| {
                if event.button == MouseButton::Right {
                    window.prevent_default();
                    cx.stop_propagation();
                    let body = this.text(zh, en);
                    this.show_sheet(sheet::Content::Help { title, body }, window, cx);
                }
            },
        ))
    }
}
impl<T: InteractiveElement> ParameterHelp for T {}

pub(super) fn format_help(format: Format) -> Description {
    match format {
        Format::Mp4 => (
            "MP4 是保存视频和音轨的容器。搭配 H.264 视频和 AAC 音频时，适合发到手机、网页或分享给别人。",
            "MP4 holds video and audio tracks. Pair H.264 video with AAC audio for playback on phones and websites.",
        ),
        Format::Mkv => (
            "Matroska 容器能容纳多种视频和音频编码。适合在电脑上保存影片。分享前可先确认对方播放器支持其中的编码。",
            "Matroska accommodates many video and audio codecs. It suits desktop playback and archiving. Check codec support on the destination player.",
        ),
        Format::Webm => (
            "WebM 适合网页播放。本工具输出 WebM 时使用 VP9 编码视频，转码音轨时使用 Opus。",
            "WebM is designed for web playback. This tool encodes WebM video with VP9 and uses Opus when encoding audio.",
        ),
        Format::Mov => (
            "MOV 是 QuickTime 容器，常见于相机和剪辑软件。交给剪辑软件时，也要选择它支持的视频编码。",
            "MOV is a QuickTime container common in cameras and editors. Choose a video codec supported by your editing application.",
        ),
        Format::Avi => (
            "AVI 常见于较早的 Windows 视频软件。旧设备能否播放，还取决于文件中使用的编码。",
            "AVI is common in older Windows video software. Playback on older devices also depends on the codecs inside.",
        ),
        Format::Gif => (
            "GIF 适合短循环动图，没有声音。每帧最多 256 种颜色，降低帧率或尺寸通常能明显减小文件。",
            "GIF suits short, silent loops. Each frame supports up to 256 colors. Reducing frame rate or dimensions can substantially reduce size.",
        ),
        Format::M4a => (
            "M4A 是音频容器。本工具将声音编码为 AAC，适合导出音乐或提取视频中的声音。",
            "M4A is an audio container. This tool encodes the track as AAC for music or audio extracted from video.",
        ),
        Format::Mp3 => (
            "MP3 是兼容性很广的有损音频格式。较高码率通常能保留更多细节，也会增大文件。",
            "MP3 is a widely supported lossy audio format. Higher bitrates generally preserve more detail and produce larger files.",
        ),
        Format::Aac => (
            "AAC 是有损音频编码。选择此项会输出独立的 .aac 音频流，适合明确要求 AAC 流的设备或流程。",
            "AAC is a lossy audio codec. This option writes a standalone .aac stream for devices or workflows that request one.",
        ),
        Format::Ogg => (
            "Ogg 是开放的音频容器，本工具在其中使用 Vorbis 编码。适合支持 Ogg Vorbis 的游戏或播放器。",
            "Ogg is an open container. This tool writes Vorbis audio for games and players that support Ogg Vorbis.",
        ),
        Format::Opus => (
            "Opus 是新一代开源低延迟高压缩比音频编码，极小体积即可获得出色语音与音乐表现，广泛用于游戏与网页。",
            "Opus is a modern open low-latency audio format delivering great quality at tiny bitrates for games and web.",
        ),
        Format::Wav => (
            "WAV 在这里保存未压缩的 PCM 音频，适合后续剪辑。相同时长通常比 MP3 或 AAC 占用更多空间。",
            "WAV stores uncompressed PCM here and suits further editing. It usually takes more space than MP3 or AAC of the same duration.",
        ),
        Format::Flac => (
            "FLAC 对音频进行无损压缩，适合留档。把有损录音转为 FLAC 时，已有的细节损失仍会保留。",
            "FLAC compresses audio losslessly and suits archiving. Converting an existing lossy recording preserves its existing quality.",
        ),
        Format::Jpeg => (
            "JPEG 适合照片。调低质量可以减小文件，文字边缘可能出现压缩痕迹。透明区域无法保留。",
            "JPEG suits photographs. Lower quality reduces size and may introduce artifacts around text. JPEG cannot store transparency.",
        ),
        Format::Png => (
            "PNG 使用无损图像压缩，适合截图、图标和文字。压缩等级主要影响编码时间和大小。",
            "PNG uses lossless image compression and suits screenshots, icons and text. Compression level mainly changes encoding time and file size.",
        ),
        Format::Webp => (
            "WebP 适合网页图片。支持有损压缩（质量 1–100）或开启「无损 WebP」保留完整透明通道。",
            "WebP suits web images. Supports lossy quality (1–100) or lossless mode with alpha.",
        ),
        Format::Avif => (
            "AVIF 是新一代开源高压缩图像格式，同等画质下体积显著小于 JPEG 与 WebP，支持透明通道。",
            "AVIF is a next-gen high-efficiency image format with smaller sizes than JPEG/WebP and alpha support.",
        ),
        Format::Jxr => (
            "JPEG XR (.jxr) 是 Windows HDR 截图与专业影像格式，支持有损压缩（质量 1–99）、无损模式（质量 100）与透明通道，可与 JXR 源图同格式互转压缩。",
            "JPEG XR (.jxr) is the Windows HDR screenshot & photo format supporting lossy quality (1–99), lossless (100), and alpha.",
        ),
        Format::Ico => (
            "Windows 图标集 (.ico)：将原图/SVG 一键打包为包含 16/24/32/48/64/128/256 px 多分辨率透明帧的标准 Windows 图标。",
            "Windows Icon Pack (.ico): packs 16–256 px multi-resolution PNG frames into one standard Windows icon.",
        ),
        Format::Icns => (
            "Apple macOS 图标集 (.icns)：将原图/SVG 打包为包含 16–1024 px 标准 macOS 应用图标容器，可选苹果圆角裁切。",
            "Apple macOS Icon Pack (.icns): packs 16–1024 px standard macOS icon chunks with optional squircle rounding.",
        ),
        Format::Bmp => (
            "BMP 无压缩位图，广泛兼容传统软件与工业工具；透明通道将按背景色填充。",
            "BMP uncompressed bitmap for legacy compatibility; alpha is flattened onto the chosen background color.",
        ),
        Format::Tiff => (
            "TIFF 无损印刷与归档格式，完整保留像素细节与透明通道。",
            "TIFF lossless print/archival image format preserving full pixel detail and alpha.",
        ),
        Format::Tga => (
            "TGA（Targa）是 Unity / Unreal 与 3D 美术常用的无损游戏贴图格式，支持完整 32-bit RGBA 通道。",
            "TGA (Targa) is a lossless 32-bit RGBA texture format widely used in Unity, Unreal, and 3D art pipelines.",
        ),
        Format::Qoi => (
            "QOI（Quite OK Image）是极速无损 RGBA 图像格式，编解码速度比 PNG 快数十倍，适合中间件与贴图缓存。",
            "QOI (Quite OK Image) is an ultra-fast lossless RGBA format ideal for texture caches and asset pipelines.",
        ),
        Format::Dds => (
            "DirectDraw Surface (.dds) GPU 纹理容器，支持 BC1(DXT1) / BC3(DXT5) / BC4 / BC5 块压缩与自动 Mipmap 链，Unity/Unreal/DirectX 原生直读。",
            "DirectDraw Surface (.dds) GPU texture container with BC1/BC3/BC4/BC5 block compression and automatic Mipmaps for Unity/Unreal/DirectX.",
        ),
        Format::Ktx2 => (
            "Khronos KTX2.0 (.ktx2) 现代跨平台 Vulkan/WebGPU/glTF 纹理容器，内置 BC1/BC3/BC4/BC5 块压缩与 Mipmap 索引。",
            "Khronos KTX2.0 (.ktx2) modern cross-platform Vulkan/WebGPU/glTF GPU texture container with BC1/BC3/BC4/BC5 compression and Mipmaps.",
        ),
        Format::Pdf => (
            "PDF 文档处理模式，支持压缩瘦身、合并、拆分提取、PDF 转图片、图片转 PDF、旋转、删页、提取内嵌图片与水印页码。",
            "PDF workflow supporting compression, merge, split/extract, PDF-to-images, images-to-PDF, rotate, delete pages, image extraction, and watermarks.",
        ),
    }
}

pub(super) const GOALS: [Description; 4] = [
    (
        "按画质编码，复杂画面会分配更多数据。视频 CRF 越低，保留的细节通常越多，最终体积随内容变化。",
        "Encode to a quality level. Complex scenes receive more data. Lower video CRF generally preserves more detail, and size varies with the content.",
    ),
    (
        "设置视频每秒使用的数据量（kb/s）。相同时长下，较高码率通常意味着更大的输出文件。",
        "Set the video data rate in kb/s. At the same duration, higher bitrates usually produce larger files.",
    ),
    (
        "为整个输出设置 MiB 目标。引擎根据裁剪后时长和音频预算估算视频码率，实际体积可能有偏差。",
        "Set a target for the entire output in MiB. Video bitrate is estimated from trimmed duration and audio budget. Final size may vary.",
    ),
    (
        "按每个源文件的大小分别计算目标。例如选 50%，100 MiB 的输入会以约 50 MiB 为目标。",
        "Size each output relative to its own source. At 50%, a 100 MiB source has a target of about 50 MiB.",
    ),
];

pub(super) fn codec_help(codec: core::VideoCodec) -> Description {
    use ffcraft_core::VideoCodec::*;
    match codec {
        H264 => (
            "H.264 适合通用播放与分享。优先考虑旧设备或广泛兼容性时可以选它。",
            "H.264 is widely supported for playback and sharing, including on older devices.",
        ),
        H265 => (
            "H.265（HEVC）在许多场景下能以较小文件保留相近画质。编码较慢，播放端需要支持 HEVC。",
            "H.265 (HEVC) can preserve similar quality at smaller sizes. Encoding takes more time and the player needs HEVC support.",
        ),
        Vp9 => (
            "VP9 常用于 WebM 和网页视频。适合在支持 VP9 的浏览器中播放，软件编码可能需要较长时间。",
            "VP9 is common in WebM and web video. It suits browsers with VP9 support, though software encoding can take time.",
        ),
        Av1 => (
            "AV1 适合重视压缩效率的分发场景。软件编码耗时通常较长，较旧的设备播放时可能更吃力。",
            "AV1 offers efficient compression for distribution. Software encoding can be slow and older devices may struggle with playback.",
        ),
    }
}

pub(super) const AUDIO_HANDLING: Description = (
    "转码可调整音频码率；复制保留原音轨编码，需要目标容器兼容；移除会输出无声视频。",
    "Encode to change audio bitrate, copy to preserve the original encoded track in a compatible container, or remove audio for silent video.",
);
pub(super) const TWO_PASS: Description = (
    "第一遍分析画面复杂度，第二遍分配码率。适合有体积或码率要求的视频，处理时间也会增加。",
    "The first pass measures scene complexity. The second uses it to distribute bitrate. This helps with bitrate or size targets and takes extra time.",
);
pub(super) const RESIZE: Description = (
    "质量调整仍达不到体积目标时，允许引擎尝试缩小图像尺寸。细小文字和纹理可能因此变得模糊。",
    "Allow smaller image dimensions if compression alone cannot meet the size target. Fine text and textures may become softer.",
);
pub(super) const REMUX: Description = (
    "直接复制已编码的视频流到新容器，速度快且保留原画质。目标容器必须支持源编码，缩放和改帧率需要重新编码。",
    "Copy the encoded video into a new container quickly while preserving quality. The container must support the source codec. Scaling and frame-rate changes require encoding.",
);
pub(super) const METADATA: Description = (
    "移除传入的元数据和章节，例如标题、作者或拍摄信息。画面中已经存在的日期和水印会保留。",
    "Remove source metadata and chapters, such as titles, authors and recording information. Dates or watermarks embedded in the picture remain visible.",
);
pub(super) const APPLY_ALL: Description = (
    "将当前文件的参数复制到同一工作流中的其他独立文件。可用它为一组文件统一格式与质量。",
    "Copy the current settings to other individual files in this workflow, for example to give a group the same format and quality.",
);
pub(super) const HW_ACCEL: Description = (
    "选择软件编码或 GPU 硬件加速（NVENC / AMF / MediaFoundation）。选自动时会优先尝试可用 GPU，失败则自动回退软件编码。",
    "Choose CPU software encoding or GPU hardware acceleration (NVENC / AMF / MediaFoundation). Auto prefers an available GPU encoder and falls back cleanly to software.",
);
pub(super) const TEN_BIT: Description = (
    "输出 10-bit 色深（yuv420p10le），可明显减少暗场与渐变色带并提升 H.265/AV1 压缩效率。仅用于软件编码。",
    "Encode with 10-bit color depth (yuv420p10le) to reduce banding and improve H.265/AV1 efficiency. Available for software encoding.",
);
pub(super) const WEB_OPTIMIZE: Description = (
    "将 MP4/MOV 索引表（moov）移到文件开头，便于网页或播放器边下载边秒开起播。",
    "Move the MP4/MOV moov index to the start of the file so web and streaming players can begin playback immediately.",
);
pub(super) const LOUDNORM: Description = (
    "按 EBU R128 标准（-16 LUFS）自动均衡整体响度，适合播客、人声或音量忽大忽小的素材。",
    "Normalize perceived loudness to EBU R128 (-16 LUFS), ideal for podcasts, speech, or uneven audio recordings.",
);
pub(super) const DEBAND: Description = (
    "平滑大面积渐变区域（如天空、暗景与动漫色块）中的 8-bit 阶梯色带。",
    "Smooth banding artifacts in flat gradients such as skies, dark scenes, and animation.",
);
pub(super) const SUBTITLES: Description = (
    "控制源文件内嵌字幕流的处理方式。MKV 支持直接保留常见文本/图形字幕；MP4 仅保留兼容的 mov_text 字幕。",
    "Choose how embedded subtitle tracks are handled. MKV copies common text and bitmap tracks; MP4 copies compatible mov_text tracks.",
);

pub(super) fn field_help(index: usize, settings: &Settings) -> Option<Description> {
    Some(match index {
        VALUE => match settings.goal {
            Goal::Quality(_) if settings.format.mode() == Mode::Image => (
                "取值越高，图像保留的细节通常越多，文件也会更大。",
                "Higher values generally retain more image detail and increase file size.",
            ),
            Goal::Quality(_) => GOALS[0],
            Goal::Bitrate(_) => GOALS[1],
            Goal::TargetMiB(_) => GOALS[2],
            Goal::SourcePercent(_) => GOALS[3],
            Goal::AudioBitrate => return field_help(AUDIO, settings),
        },
        HEIGHT => (
            "设置输出高度上限，宽度随比例调整。输入 0 使用原始高度，较小的图像不会被放大。",
            "Cap output height while preserving aspect ratio. Zero keeps the source height. Smaller sources are not enlarged.",
        ),
        WIDTH => (
            "设置输出宽度上限，高度随比例调整。输入 0 不限宽度，较小的画面不会被放大。",
            "Cap output width while preserving aspect ratio. Zero leaves width unconstrained without upscaling.",
        ),
        FPS => (
            "帧率是每秒画面数。输入 0 沿用源帧率。峰值模式下仅在源帧率高于上限时才降帧。",
            "Frames per second. Zero keeps the source rate. Peak mode only caps sources faster than the target rate.",
        ),
        AUDIO => (
            "每秒用于声音的数据量。较高码率通常能保留更多音乐细节，也会增加输出大小。",
            "The amount of data used per second of audio. Higher rates generally preserve more musical detail and increase output size.",
        ),
        PNG => (
            "0 到 9 控制无损压缩的力度。较高等级可能生成更小文件，所需编码时间通常更长。",
            "Levels 0 to 9 control lossless compression effort. Higher levels can produce smaller files and generally take longer.",
        ),
        TRIM_START => (
            "指定从源文件的哪个时间点开始保留。可输入秒数或时:分:秒，0 表示从头开始。",
            "Choose where the retained portion starts. Enter seconds or hours:minutes:seconds. Zero starts at the beginning.",
        ),
        TRIM_END => (
            "指定源文件时间轴上的结束位置，须在起点之后。留空将一直保留到片尾。",
            "Set the end position on the source timeline after the start point. Leave it blank to keep everything through the end.",
        ),
        IMAGE_TARGET => (
            "限制单张图片的输出体积，单位 KiB。填 0 取消上限。很小的目标可能需要同时允许缩小尺寸。",
            "Limit each image in KiB. Zero removes the limit. A very small target may also require allowing smaller dimensions.",
        ),
        CROP_TOP | CROP_BOTTOM | CROP_LEFT | CROP_RIGHT => (
            "按像素裁去画面四周边缘（如上下黑边）。裁剪在缩放之前执行，0 表示不裁剪。",
            "Crop pixels from the frame edges (such as letterbox bars) before scaling. Zero disables cropping on that side.",
        ),
        BRIGHTNESS => (
            "调节画面亮度偏移，范围 -0.50 到 0.50，默认 0.00 为不变。",
            "Adjust picture brightness offset from -0.50 to 0.50 (0.00 = unchanged).",
        ),
        CONTRAST => (
            "调节画面对比度倍率，范围 0.50 到 2.00，默认 1.00 为不变。",
            "Adjust picture contrast multiplier from 0.50 to 2.00 (1.00 = unchanged).",
        ),
        SATURATION => (
            "调节画面色彩饱和度倍率，范围 0.00 到 2.00，默认 1.00 为不变。",
            "Adjust color saturation multiplier from 0.00 to 2.00 (1.00 = unchanged).",
        ),
        AUDIO_GAIN => (
            "手动增减音频音量增益，单位 dB（范围 -20 到 +20），0.0 为原始音量。",
            "Manual audio gain in dB (-20 to +20). Zero leaves original volume unchanged.",
        ),
        ENCODER_PROFILE => (
            "可选编码器规格（如 H.264 填 baseline / main / high，留空由编码器自动决定）。",
            "Optional encoder profile (e.g. baseline, main, high for H.264; blank for automatic).",
        ),
        EXTRA_OPTIONS => (
            "以 key=value:key2=value2 格式传递进阶编码器字典参数，面向高级用户。",
            "Pass advanced encoder options as key=value:key2=value2 pairs for power users.",
        ),
        _ => return None,
    })
}
