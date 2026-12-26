# FFCraft

[English](README.md) · [下载](https://github.com/brealinxx/ffcraft/releases/latest) · [更新记录](CHANGELOG.md)

基于 Rust 与 GPUI Kit 的跨平台桌面媒体压缩与转换工具，支持视频、音频和图片，无需手写 FFmpeg 命令。

## 功能特性

### 工作流与编码能力
- **分模式工作流与预设系统**：提供独立的**影音**、**音频**和**图片**队列；独立导入的文件各自保存参数，文件夹导入按目录与工作流共享参数；内置多种 HandBrake 风格常用预设，并支持自定义预设命名、备注、重命名、更新与删除。
- **实时预览与试压**：选中视频或图片后在右侧工作区顶部默认展开实时预览区（可收起或放大至大图预览弹窗），与转码共享同一 `libff` 滤镜管线；支持原片/效果前后拖拽对比、可视化双滑块时间裁剪条、一键 `cropdetect` 黑边自动检测、轻量静音预览播放及 5 秒试压片段（自动用系统播放器打开并预估全片体积）。
- **视频处理**：支持 MP4、MKV、MOV、AVI、WebM 和动图 GIF；支持软件 H.264/H.265/VP9/AV1 及 GPU 硬件加速（NVENC / AMF / MediaFoundation，自动模式不可用时无缝回退软件）；支持编码速度档位、Tune、Profile、10-bit 色深、进阶字典参数、CRF 质量或按 MiB / 源文件占比设定目标体积（含受控码率校正与软件 H.264/VP9 两遍编码）、最大宽高、恒定/峰值帧率、像素裁剪/旋转/镜像、去隔行/降噪/锐化（含 CAS）/去色带/色彩 EQ 滤镜、时间裁剪、流复制、Web 快速起播（`faststart`）、内嵌字幕透传与清除元数据。
- **音频处理**：支持从音频文件或含音轨视频导出 M4A、MP3、AAC、OGG、WAV、FLAC，支持多音轨选择/保留、AAC/Opus/MP3/AC3/EAC3/FLAC 编码、声道混音（原声道/立体声/单声道/5.1）、采样率调整、手动音量增益与 EBU R128 响度归一化。
- **图片处理**：支持 JPEG、PNG（独立无损压缩等级）和 WebP，支持按 KiB 设体积上限及可选自动缩小尺寸。

### 队列、批处理与输出保护
- **拖放与后台导入**：支持文件或文件夹拖入（含导入期间继续追加），使用最多 512 条的媒体信息 LRU 缓存加速重复导入。
- **队列管理**：支持路径搜索、失败项筛选，按导入顺序/名称/大小/扩展名排序；双击文件名可直接重命名源文件并保留扩展名；点击缩略图播放按钮可调用系统播放器预览原片。
- **并发批次与取消**：处理期间可继续切换文件并单独提交或重试失败项；每次提交冻结参数并预留输出，「取消」同步停止运行中与排队中的批次。
- **原子提交与防覆盖**：先编码至目标目录唯一临时文件，经 `libff` 校验通过后原子提交，默认不覆盖已有文件或队列输入。

### 界面与 Precision Studio 设计语言
- **响应式三栏布局**：窗口宽度 ≥1180 DIP 时采用可收展 62 DIP 图标导航栏（展开 ≥128 DIP）、348 DIP 微卡片式处理参数栏与自适应工作区（实时预览、输入文件、输出设置、命令预览），支持拖动栏间分隔线；窄窗口平滑切换为单列布局。
- **Precision Studio 实底界面**：基于上游 GPUI Kit 打造的深/浅双主题专业工具界面，采用冷静克制的三层中性色阶、`7 / 8 / 10 DIP` 统一圆角体系、无遮挡停靠操作栏与右下角实时 `MCP` + `GPU` 状态胶囊。
- **交互细节**：参数栏顶部提供预设切换与「常用 / 画面 / 滤镜 / 编码 / 音字」分类标签（含改参提示点）；队列区支持全选/全不选、清理已完成项与自适应高度；格式、目标、编码器与设置选项采用可点击/跨行拖选的分段控件；右键点击灰色参数标签查看说明，右键任务行展开媒体详情并支持定位源文件/导出文件；提供常显可展开/复制的命令预览、开始前核对、批次结算及可选系统通知。
- **个性化与日志**：支持浅色/深色/跟随系统主题、系统字体选择、80%–125% 界面缩放、中英文切换，以及保留 7 天的标准/详细活动日志。

## 命令行工具（`ffc`）

Windows 便携包随附与桌面共享同一 `core` / `libff` 引擎的 `ffc.exe`（兼容原命令 `ffcraft-cli.exe`）。在「设置 → 命令行 CLI」点击「将 CLI 加入用户 PATH」后，即可使用 `ffc convert` 处理单文件，或使用 `ffc plan` / `ffc run` 规划与执行 JSON 批量任务。详见 [docs/CLI.md](docs/CLI.md)。

## `libff` 原生媒体引擎

导入探测、缩略图、转码与输出校验均在进程内通过 `crates/libff` 调用 FFmpeg Libraries 完成。Windows 便携包随附运行所需 DLL（基于 FFmpeg 9.1 源码构建，包含 x264、x265 等 GPL 编码器）。详见 [引擎架构](docs/LIBFF_ARCHITECTURE.md) 与 [构建与分发](docs/LIBFF_DEPENDENCIES.md)。

## 本地开发与构建

仓库通过 `rust-toolchain.toml` 固定 Rust 1.99.0，界面基于 GPUI Kit 0.7.1。

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo test --workspace --release --locked
cargo build -p ffcraft-desktop --release --locked
```

- **Windows 便携包构建**：运行 `pwsh -File scripts/rust/build-windows.ps1`，在 `TestResults/libff-current` 更新便携程序与 ZIP 并输出包体大小。
- **环境诊断**：`scripts/rust/doctor.py`。
- 更多开发说明见 [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) 与 [docs/RUST_WINDOWS_TRIAL.md](docs/RUST_WINDOWS_TRIAL.md)。

## 许可证

本项目采用 **GNU General Public License v3.0 或更高版本（GPL-3.0-or-later）** 开源，详见 [LICENSE](LICENSE)。

可选的商业付费扩展组件（如独立进程的 FFCraft Pro `ffcraft-mcp` 服务端）作为独立闭源仓库与独立可执行程序分发，仅通过公开文档化的 `ffc` 命令行 JSON 协议与本开源引擎进行跨进程交互。
