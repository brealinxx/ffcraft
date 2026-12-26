# Rust Windows 试用版（W1，Unreleased）

2026-11-03 用户授权 Windows 先行可测试纵向实现，macOS 真机验收延期。**完整 M0 仍未通过，不代表 M1–M6 完成。** 未升级应用/Rust/GPUI Kit 版本，也不发布或合入 main。

## 本次已实现

默认启动真实工作区；`ffguitool-desktop.exe --m0` 才进入保留的平台交互窗口。原四项 M0 回归保留，M0 的 `windows-smoke.ps1` 现在显式传 `--m0`，其截图/断言不证明新工作区验收通过。

- 视频/音频与图片为两个独立模式，分别显示队列；文件导入使用独立参数，文件夹递归导入按根文件夹共享参数。文件夹中音频/视频共用一种输出设置，若只需音频可选 M4A/MP3；无视频的文件不能输出 MP4/MKV，提前拒绝。
- 导入、工具发现、ffprobe 和编码在后台；扫描可取消、跳过遇到的符号链接/Windows 重解析点、临时输出；递归扫描排除默认 `FFGUITool-output` 子树及本会话记录的生成文件，显式选择结果文件仍可导入；错误逐项报告。队列用虚拟化列表，支持选择、勾选、移除、清空当前模式。未验证千文件性能。
- 视频输出支持 MP4、MKV、MOV、AVI、WebM 和动图 GIF。普通视频可选软件 H.264/H.265/VP9/AV1，WebM 使用 VP9，GIF 使用调色板。视频体积可以按 MiB 或源文件大小的 1–100% 设定。预算使用裁剪后的时长、音频预算及 3% 封装余量，超限时最多校正一次，最终仍超限显示警告。软件 x264/VP9 的码率模式支持两遍编码。
- 视频可设最大高度、帧率和裁剪区间，可转码、复制或移除首个音轨，支持复制首个视频流转封装。WebM 复制前校验源流。可选择剥离 FFmpeg 元数据和章节。
- 音频支持 MP3、M4A、AAC、WAV、FLAC 和 OGG。WAV 使用 PCM，FLAC 使用无损压缩。MP3 仅接受标准码率，最高 320 kb/s。
- 静态图片输出 JPEG（质量映射至 mjpeg q）、PNG（独立无损压缩等级 0–9）、WebP（libwebp 质量），最大高度可选。图片质量 1–100；PNG 不把有损质量当压缩等级。GIF/动画、多页图像的完整保留不在本次范围，图片输出固定一帧。
- 输出目录可输入绝对路径或通过选择器设置；留空时在每个源目录下新建 `FFGUITool-output`。命名支持 `{name}`、`{label}`，必须含 `{name}`，非法字符替换并处理 Windows 保留名称；不允许命名逃逸目录。
- 单个常显、限高可滚动 CLI Preview，可复制（Windows 为 PowerShell，Unix 为 sh，使用字面量引用保护特殊字符）；预览显示最终路径并使用 `-n`，实际执行为同目录唯一临时文件，验证成功再发布。预览是参数展示，执行始终使用原始 `OsString`/`Command.args`，不执行预览字符串。
- 中英文、浅深主题，≥1180 DIP 三栏，较窄时参数和工作区顺序滚动；开始/取消固定在底部。Ctrl/Command+O 导入、Ctrl/Command+Enter 开始、Escape 取消。关闭默认退出，但有后台任务时先取消并等待线程、进程和临时文件收尾。
- 整批开始时冻结参数与输入，预留全部输出；失败可继续下一项，完成/失败/取消终态不接受迟到 Started/Progress，旧轮次事件不能写入新轮次。取消后不接收缓冲导入文件，但仍排空通道并等待后台收尾。每个设置作用域只保留一份业务设置，输入框为当前编辑视图，切换/开始前校验并刷新。

## 输出安全与范围

本次**没有覆盖选项**，既有输出一律失败且保留。输入及其别名/硬链接不能覆盖。临时文件位于目标目录，libff 完成编码并验证流/大小/时长后，用 `persist_noclobber` 原子拒绝竞争的新文件；失败/取消自动清理本次临时文件，不删除旧输出。确认取消与提交间仍以代码检查点为准：已成功发布的结果不回滚删除。

桌面工作区通过 libff 的取消令牌和输入中断回调停止任务，等待后台任务收尾。历史进程树回归仍独立覆盖 CLI 执行器。

## Windows 用户试用

解压当前 libff 测试包，在包含随包 DLL 的目录运行 `FFGUITool.exe`。测试数据使用绝对路径环境变量 `FFGUITOOL_APP_DATA` 隔离。构建工作区测试所需的外部参考工具由开发机提供。旧便携包的验证记录沿用当时的工具配置。

1. 视频/音频模式添加一段视频，选中队列项，设 MP4、CRF 23、最大高度 720（源更小不放大），选择空测试输出目录，开始。检查逐项状态及结果路径，用播放器/ffprobe 验证。
2. 图片模式添加静态 PNG/JPEG，分别输出 JPEG/PNG/WebP，调整图片质量或 PNG 等级，核对尺寸与可读性；两种模式不会混成一个队列。
3. 添加文件夹，确认同一文件夹的行共用参数；独立添加的文件修改后切回其他文件，参数应各自保留。
4. 使用长视频开始后取消，或处理中关闭窗口；结束后只应保留原文件和已完成结果，没有 `.ffguitool-*` 临时文件。
5. 重跑同样输出名，应报告已存在而不改写；换名称/目录后再运行。缺失/坏媒体失败后其他任务应继续。
6. 切中英文/主题并检查最小 640×480 窗口，底部按钮应可达。实际 GUI、IME、缩放与辅助功能由用户/指挥官另行验收，本轮自动检查不替代这些项目。

## 当前试用范围

| 项目 | W1 状态 |
| --- | --- |
| 真实视频/音频/静态图片转码、队列作用域、取消与无覆盖事务 | 已实现上述限定范围 |
| 默认覆盖/自动重命名冲突策略、保持文件夹相对子目录 | 未迁移；重名失败、输出扁平；可手动改目录/名称 |
| 硬件编码、设备探测与自动软件回退 | 待移植 |
| 图片目标体积、自动缩小和图标输出 | 已支持 KiB 上限、有界质量搜索和可选缩小；ICO/ICNS 待移植 |
| 试压、预设/历史、工作区保存/恢复、旧 v1 显式导入 | 未迁移，不读取旧数据 |
| 混合媒体统一队列、多音轨/字幕、元数据完整保留、动画/多帧完整保留 | 不支持/未承诺 |
| 工作区外部拖放 | 已接入同一后台导入路径；M0 的原生回归仅覆盖 `--m0` |
| 托盘、更新/安装包、工具自动下载 | 待移植 |
| macOS、纯 Wayland、真实 IME、完整 DPI/辅助功能/性能矩阵 | 仍未验证；macOS 真机延期 |

## 构建与验证入口

Linux 构建与真实回归（需要 FFmpeg/ffprobe，不会按缺工具跳过）：

```bash
export CARGO_TARGET_DIR="$HOME/.cache/ffguitool-rust-target"
export FFGUITOOL_APP_DATA="$(mktemp -d /tmp/ffguitool-trial-tests-XXXXXX)"
python3 scripts/rust/test_doctor.py
cargo xtask check
cargo build -p ffguitool-desktop --release --locked
```

Windows 原生工具链/VS C++ 环境：`scripts/rust/build-windows.ps1 -Cargo <cargo.exe绝对路径> -Test` 先运行 workspace Release 测试再构建桌面 exe，保留独立 Windows Cargo/target 缓存和临时测试数据。它不启动 GUI。最终试用目录/zip 由指挥官整理，不能把交叉编译或本机 Linux 回归冒充 Windows 原生通过。

`test-windows-smoke.ps1` 仍是 M0 脚本的纯模拟故障注入入口；现有 CI 的 Windows-only 步骤会在新 PowerShell 进程运行它，并保存失败日志/metrics。Rust CI 的 workspace 测试现在包含 W1 真实媒体回归。**配置更新不代表云端已运行。**

## 本轮实际验证（2026-11-03）

| 检查 | 实际结果 | 限制 |
| --- | --- | --- |
| Linux `cargo xtask check` | 退出 0；fmt、Clippy -D warnings，Debug/Release 各 25 项：14 核心集成 + 1 runner + 10 UI；另 Windows 平台边界交叉 Clippy 通过 | 10 UI 为原 M0 的 4 项 + 工作区 6 项，无真实窗口；交叉 Clippy 仅静态检查 |
| Windows 原生 `build-windows.ps1 -Test` | 退出 0；Release 26 项：14 核心集成 + 1 runner + 10 UI + 1 Windows Job；exe 构建通过 | 独立 PowerShell 进程 600 秒外层期限，未触发；未运行 Windows Debug；最终候选125%真实GUI由指挥官另外验收通过，详见下方原生验收记录 |
| 核心实际媒体 | 两平台均通过 MP4、MKV、M4A、MP3、JPEG、PNG、WebP 可读性/编码器/缩放断言；真实 5fps、无音轨/移除音轨、JPEG 输入、MP3 32/320kb/s、目标达成及微小目标超限警告通过 | FFmpeg Linux 8.0.1、Windows 8.1.1；不等于所有工具版本/媒体类型 |
| 可靠性 | 整批快照/冲突、缺失输入位置与硬链接/junction/大小写保护、验证阶段竞争/取消、部分输出失败、真实坏媒体夹在好任务间、argv 特殊字符、有界双管道、探测/编码/任务间取消、父退出/回调panic后有管道或无管道的子孙进程停止通过 | 没有扩大为所有 OS/异常/并发情形的证明 |
| 工作区无界面回归 | 独立/共享设置、语言保持、无效输入阻止启动、旧轮次/终态事件拒绝、满通道取消及关窗等待、自定义输出真实处理→重扫过滤→显式结果重导入、footer按模式统计通过 | 该行是GPUI测试平台证据；实际编码中关闭另有下述原生证据，不涵盖所有对话框错误/关闭场景 |
| Windows Job 故障注入 | Job/Child创建、赋Job前、恢复前/后边界错误均确认子进程退出、句柄数回到基准；双终止失败有界返回并恢复真实清理通过 | 使用真实Job/Child及边界检查点；不是实际触发所有Win32 API权限/资源错误。首次普通std进程启动增加5个初始化句柄，独立预热后逐轮精确计数；失败日志保留 |
| doctor + M0 脚本模拟 | doctor 6 项、PowerShell 的 8 个剪贴板替身场景与 2 个初始化故障场景通过 | 不访问系统剪贴板/桌面；不代表 M0 全通过 |
| Linux Release exe | 编译/链接成功 | 本轮未启动可见窗口 |

Windows 首轮测试因规范化路径的 `\\?\` 前缀与夹具原路径直接比较而失败，已改为比较规范化身份并完整重跑通过；首轮日志保留。早期新 UI 测试在同个 GPUI update 闭包中提前断言尚未派发的输入订阅，也已改为实际切换动作后核对，失败日志保留。没有降低生产行为或跳过依赖来使测试通过。

Windows exe 原生产物在 `C:\Users\Administrator\AppData\Local\FFGUITool-Rust\target\x86_64-pc-windows-msvc\release\ffguitool-desktop.exe`，由指挥官后续核验并整理试用目录/zip；本轮未打包、签名或发布。产物 SHA-256 与源码摘要见实施报告目录的 `artifacts.json`。以上本机路径只是证据位置，不是产品硬编码。

实施报告、成功/失败日志和相对基线完整补丁位于 `/tmp/ffguitool-windows-trial-20261103-p0y7o123/`。实现员工未运行真实GUI；指挥官已对**同一最终候选**完成两轮原生验收，`commander-final-ui.md`及以下metrics均记录SHA-256 `19f3fd618080607fc386e093d0e2793b20311022d1aaab602d65046250bb9eaa`，passed=true、exit_code=0：

- `TestResults/rust-windows-trial/windows-20261103-p0y7o123/ui-final/`：125%（120DPI）原生文件对话框/中文空格路径；H.264高180/12fps、WebP高240、M4A/AAC；输出冲突后下一任务继续；参数跨文件/模式/语言/主题保持；中英文×浅深主题×1280/1180/900/640DIP共16组，footer可见；输入hash不变。
- 同级`ui-cancel-final/`：生成20秒1080p视频，观察到真实FFmpeg PID及临时文件后取消；确认已取消/闲置、进程不存在、无临时或最终输出。重新实际编码后关窗，20秒内退出0、编码器退出、输出目录为空、输入hash不变。
- 指挥官已查看最终英文640浅色、英文1180深色和取消截图，并通过contact-1280/1180/900/640四张对照图实际核对全部16组截图；导航不再截断，当前模式计数正确。打包目录内可执行文件为 `TestResults/rust-windows-trial/windows-20261103-p0y7o123/FFGUITool-Rust-Windows-x64/FFGUITool-Rust.exe`，hash与原生产物一致；打包/交付由指挥官负责。

旧候选的`ui-cancel-first/second`失败证据保留，原因为UIA判据与脚本时序，不称作取消后泄漏。固定GPUI视觉disabled按钮仍可能上报UIA IsEnabled=true；本次状态名称补强不等于全库辅助功能修复。完整M0、真实IME、100/150/200%DPI、macOS构建/真机和千文件性能仍未完成。独立最终审查结果不由这些GUI通过记录代替。

最终无界面证据：`final-acceptance-linux.log`、`final-acceptance-native.log`、`native-final-metrics.json`。原生命令为 `build-windows.ps1 -Cargo <固定原生Cargo> -TargetDirectory <独立Windows缓存> -Test`；外层限时包装与本机路径只位于报告目录，不写入产品。缺工具/失败不skip，所有测试0 ignored。

## 2026-11-23 Windows 试用包

本轮按用户授权先收口 Windows/Linux M0 基础门槛，macOS 真机构建单独延期。Windows 原生 Release workspace 测试 26 项通过，W1 默认入口启动/关闭通过，M0 `-Interactions` 通过。自动 OLE 拖放首次运行在提交阶段超时，重跑后取消和提交均通过，报告保留供追查。

便携包位于 `TestResults/rust-windows-trial-20261123/FFGUITool-Rust-Windows-x64-20261123.zip`，包内 exe 为 `FFGUITool-Rust.exe`。压缩包 SHA-256 是 `5BB2D8E21F9068744A717C1FF24384B0A965E0ACFC29A48B237E65064445D7BA`，exe SHA-256 是 `BDE88F737FD4F439BFAE7D367D50EB84EE03D97042667304DF20984F04F69AFC`。包体不包含 FFmpeg，用户测试前需配置 `ffmpeg.exe` 和 `ffprobe.exe`。

本轮修正 `windows-smoke.ps1` 对精简 Windows PowerShell 环境缺少 `Get-FileHash` 的兼容性，改用 SHA-256 流计算。测试报告统一保存在 `TestResults/rust-windows-trial-20261123/verification/`。当前包仍是未提交工作区候选，用户实测结果需要与 exe SHA-256 一起反馈。
