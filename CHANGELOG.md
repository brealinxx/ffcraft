# Changelog

## Unreleased

### Desktop UI / 桌面界面

- 新增默认展开的实时媒体预览区与 `libff` 内存预览引擎：选中视频或图片后在右侧工作区顶部实时预览与转码同源的滤镜/裁剪/旋转/调色效果，支持原片与效果拖拽对比滑块、可视化双滑块时间轴裁剪（起点/终点/播放头）、`cropdetect` 一键自动检测黑边、轻量化静音连续播放、5 秒试压片段（自动调用系统播放器检验音画与估算全片体积）及大图预览弹窗。
- Add a default-expanded live media preview stage backed by an in-memory `libff` preview renderer sharing the exact transcode filter graph: supports Before/After split comparison slider, dual-handle visual trim timeline, one-click `cropdetect` black-bar detection, lightweight mute loop playback, 5-second test-encode clip (with system playback & full output size estimate), and a Theater preview modal.

- 重新设计「处理参数」栏布局并新增自定义预设管理器：默认加宽至 348 DIP、将参数分组为通透微卡片、收拢常用格式为单行加下拉、尺寸/边缘裁剪/时间裁剪/色彩 EQ 改用双列或三列成对网格；支持在独立弹窗中自定义名称与备注保存新预设、重命名、覆盖更新当前参数及删除。
- Redesign the Processing Parameters inspector with a 348 DIP default width, lightweight grouped micro-cards, compact single-row format bar + dropdown, paired multi-column grids (dimensions, crop, trim, color EQ), and a dedicated Custom Presets modal for saving with custom names/notes, renaming, updating, and deleting user presets.

- 重构 Windows DirectX 11 液态玻璃折射着色器与模糊管线：升级为硬件多级 Mip 三线性磨砂模糊、C² 光滑三维超椭圆凸透镜斯涅尔折射、ClearType 次像素去彩边、预乘 Alpha 还原与细腻边缘棱镜高光，消除高对比度文字下的 CRT 彩条与稀疏重影。
- Redesign the Windows DirectX 11 Liquid Glass shader and blur pass with hardware mip-pyramid trilinear frosting, C²-smooth 3D squircle convex-lens Snell refraction, ClearType subpixel de-fringing, premultiplied-alpha correction, and delicate edge-only prism highlights, eliminating CRT-like RGB color bars and sparse ring ghosting.

- 新增 HandBrake 风格音视频工作流与预设体系：支持内置与自定义预设、参数栏分类标签页（常用/画面/滤镜/编码/音字，带改参标记）、常用 CRF/分辨率/帧率/音频码率快捷选择、标题栏 GPU 加速状态徽章、队列全选/清理已完成及自适应队列高度与可展开命令预览。
- Add HandBrake-style A/V controls and presets: built-in and saved custom presets, categorized parameter tabs with override dots, quick chips for CRF/resolution/fps/audio bitrate, title-bar GPU readiness badge, queue batch controls, viewport-adaptive queue height, and an expandable command preview.

- 新增第一版 GPU 液态玻璃通道。悬浮导航、玻璃按钮和输入文件操作区会使用半透明材质、边缘高光与外部拖放折射光斑。
- Add the first GPU Liquid Glass pass. The floating navigation, glass buttons and input-file actions use translucent material, edge highlights and an external-drag refraction lens.

- Windows 便携包新增短命令 `fft`。在设置中可加入用户 PATH，使用 `fft convert` 转换单个文件，原命令 `ffguitool-cli` 继续可用。
- The Windows portable package adds `fft` with single-file `convert` and an opt-in user PATH button in Settings. Existing `ffguitool-cli` commands remain compatible.

- 新增基于 libff 的 CLI，支持能力查询、探测、只读规划和批次执行。设置新增终端图标及 CLI 定位入口。
- Ship a libff CLI with JSON jobs, read-only planning and streamed results. Locate the executable from the terminal entry in Settings.

- 可编辑参数的说明移至灰色标签，输入框右键提供编辑菜单。
- Right-click an editable parameter label for help or its input for the editing menu.

- 排序与音频菜单从控件边缘展开和收起。添加文件与开始处理使用绿色，拖选项使用蓝色。处理参数支持右键查看中英文说明。
- Expand and collapse sort and audio menus from the trigger edge. Use green for Add files and Start, blue for draggable selections, and right-click help for inspector parameters.

- 新增批次参数确认、逐文件结算及可按结果配置的系统通知。音频处理改用下拉菜单，排序与音频菜单在关闭时淡出。外观支持已安装字体和界面缩放。
- Add batch review, per-file results and configurable outcome notifications. Fade out the sort and audio menus on dismissal. Customize the interface font and scale in Appearance.

- 设置分类的图标列对齐，设置选项支持拖选。语言切换即时刷新组件和操作提示。文件搜索旁的排序菜单支持导入顺序、名称、大小及类型。
- Align settings icons and enable drag selection. Refresh control text and feedback on language changes. Sort the file list by import order, name, size or extension.

- 设置新增关于页与默认输出命名、目录。活动日志支持七天保留、两种记录模式、逐份预览和删除。设置与输入摘要关闭时淡出。
- Add About and saved output defaults. Keep activity logs for seven days with standard and detailed recording, preview and deletion. Fade out Settings and Input summary on dismissal.

- 设置新增本地活动日志和默认跟随系统的主题选项。连续拖入文件时，已有内容的队列也显示蓝色加粗虚线。
- Add local activity logs and a system-following default theme. Show the blue dashed drop outline on subsequent file drags into the queue.

- 固定参数栏标题与作用域，滚动边缘随内容余量柔化。布尔选项显示勾号并轻微回弹，输入焦点沿圆角描边。
- Pin the inspector title and scope, soften scroll edges, animate checkbox marks and trace the focused input outline.

- 侧栏圆形开关与三个模式图标对齐，展开后整词淡入。空文件区的内缩虚线在拖入文件时加粗变蓝。
- Align the circular sidebar toggle and workflow icons, fade in complete labels, and highlight the empty file area with a thicker blue dashed outline during a file drag.

- 工作区改用纯色背景与可折叠图标侧栏。参数操作使用胶囊按钮，按钮绘制和点击范围随面板裁切。
- Use solid workspace surfaces and a collapsible icon sidebar. Inspector actions use pill buttons clipped to the visible panel for drawing and hit testing.

- 处理参数的分段滑块在按下时抬起，支持同组跨行拖选，松手以弹簧动效贴合选项。
- Lift the inspector’s selection indicator on press, support dragging across rows in a group, and spring into the selected slot on release.

- 文件操作改为可换行的玻璃胶囊按钮组，嵌入 Glisse 的加号、垃圾桶和复制图标。
- Group file actions into wrapping glass buttons and embed the plus, trash and copy glyphs from Glisse.

- 工作区采用磨砂导航与浮层、分栏参数和连续文件列表，当前选择用蓝色侧条标识。
- Add frosted navigation and sheets, aligned inspector values and a continuous file list with a leading selection stripe.

- 处理期间可追加其他文件，libff 在并发上限内执行。改名输入框平滑撑开文件信息，定位按钮从「已完成」右侧移入。
- Submit additional files during processing with bounded libff concurrency. Renaming smoothly displaces file information, and the export action slides in beside the completion badge.

- 完成卡片可定位导出文件，详情可定位源文件和实际输出。双击文件名可原地改名。窄窗口分区增加留白，跨断点切换带淡入淡出。
- Reveal the exported file from a completed card and either file from media details. Double-click a source name to rename it in place. Narrow layouts use spaced panels and fade across the breakpoint.

- 工作流开关移到处理参数标题左侧，收起时其他栏连续补位。格式与编码目标的选中块可跨行直达。点击设置搜索框外会收回焦点底线。
- Move the workflow toggle beside Processing parameters and animate the freed space. Format and goal indicators travel between rows. Clicking outside settings search dismisses its focus underline.

- 新增独立音频队列和可折叠工作流栏。输出格式和编码目标分组，参数卡片按栏高裁切，输入焦点底线收尾淡出。Windows 窗口设置大小图标，标题栏仅保留文字。
- Add a dedicated audio workflow, collapsible navigation, grouped formats and encoding goals. Clip the parameter card to its column and fade the focus underline on blur. Set native window icons and use a text-only title bar.
- Windows 程序图标使用主分支 AppIcon。右键抽出媒体卡片时队列补位，关闭时归位。搜索和参数输入框获得焦点时展开底线。
- The Windows executable uses the original AppIcon. Opening media details lifts the card from the queue. Dismissing details returns it to its slot. Search and parameter fields show an animated focus underline.

### libff native engine / libff 原生引擎

- 扩展 `libff` 与精简 Windows SDK 能力（不引入额外第三方运行库 DLL）：新增 NVENC / AMF / MediaFoundation 硬件加速编码与自动软编回退、编码预设/Tune/Profile/10-bit/进阶字典参数、画面裁剪/旋转/翻转/最大宽与峰值帧率、去隔行（bwdif/yadif）/降噪（hqdn3d）/锐化（unsharp/CAS）/去色带/色彩 EQ 滤镜、多音轨选择/AC3/EAC3/声道混音/采样率/增益/EBU R128 响度归一化，以及内嵌字幕透传与 Web `faststart` 开关。
- Expand `libff` and the lean Windows SDK without extra third-party runtime DLLs: add NVENC / AMF / MediaFoundation hardware encoders with automatic software fallback, encoder presets/tune/profile/10-bit/extra options, crop/rotate/flip/max-width & peak FPS, deinterlace/denoise/sharpen (unsharp/CAS)/deband/EQ filters, multi-track audio with AC3/EAC3/mixdown/sample-rate/gain/EBU R128 loudness normalization, embedded subtitle passthrough, and Web `faststart`.

- Windows 测试程序与 ZIP 统一更新到 `TestResults/libff-current`，构建后显示压缩及解压大小。
- Windows builds refresh the portable app and ZIP in `TestResults/libff-current` and report compressed and unpacked sizes.
- 新增独立 `crates/libff`，通过 FFmpeg Libraries 提供原生初始化、版本检测、媒体探测、视频解码、`libswscale` 像素格式转换、H.264 转码、音频流复制、任务状态、进度、取消、调度和统一错误处理。
- 桌面工作区统一通过 libff 导入、生成缩略图、执行批次并复核输出。Windows 测试包随附按需从源码构建的 FFmpeg DLL，付费功能区分留待后续。
- All desktop editions use libff for import, thumbnails, batch conversion and output verification. The Windows package includes source-built FFmpeg libraries.
- 新增 libff 架构、依赖、包体和许可证文档，并加入无原生后端任务生命周期测试与真实 FFmpeg Libraries 探测/转码测试。

### Rust migration / Rust 迁移

- 重复导入复用最近 512 个文件的媒体信息，文件大小或修改时间变化时重新探测。
- Cache the last 512 import probes and invalidate entries when the size or modification time changes.

- 将外部拖放接入工作区，移植文件搜索、名称排序和失败筛选。
- Import external drops into the workspace, search file paths, sort by name and filter failed rows.

- 移植图片目标体积、有限次质量搜索及可选缩小尺寸。
- Port image size limits, bounded quality search and opt-in downscaling.

- 支持单独处理当前文件、重试失败项、向其他独立文件复制参数。
- Run a selected file, retry included failures, and apply the current settings to other independent files.

- 从 v1.11.0 移植 MOV、AVI、WebM、GIF、AAC、WAV、FLAC 和 OGG 输出，加入软件编码器选择、裁剪、转封装、音轨复制、元数据清除、相对体积目标、一次超限校正及 x264/VP9 两遍编码。
- Port MOV, AVI, WebM, GIF, AAC, WAV, FLAC and OGG output, software codec selection, trimming, stream copy, metadata stripping, relative size targets, bounded bitrate correction and x264/VP9 two-pass encoding.

- 详情与队列在收展过程中持续显示任务状态和进度条。宽屏右栏在标题下滚动，处理参数与输入文件标题统一加粗。
- Carry task status and progress through the details transition. Scroll the wide file panel below its fixed title and use bold headings for both main columns.

- 参数字段增减时平滑收展卡片，当前输入支持查看队列摘要。队列与详情共享媒体摘要，音视频缩略图支持用系统播放器打开原片。
- Animate parameter panel height changes, open source totals from the workflow rail, and carry media metadata through the details transition. Audio and video thumbnails can now open the source in the system player.

- 移除处理参数卡片在切换设置或文件时的整卡弹动与淡化，保留选项滑块反馈。
- Keep the parameter panel stationary when switching settings or files. The selection indicator still moves within its control.

- 执行批次时显示 Broken Ring 和运行卡片的淡绿色呼吸效果。设置与媒体详情改为居中，设置搜索聚焦时突出输入框。
- Show a broken ring during batch execution and a subtle green pulse on running cards. Center settings and media details, and emphasize the focused settings search field.

- 统一工作区深浅主题的表面、留白、文字和交互配色。冷蓝灰画布、下沉队列和文件卡片形成层次，蓝色强调开始处理和空队列的添加文件。
- Unified workspace surfaces, spacing, typography and interaction colors in both themes. A cool-gray canvas surrounds the recessed queue and raised file cards. Blue highlights Start and the empty queue’s Add files action.

- 窗口跨过 1180 DIP 时直接切换布局。移除文件后可见任务行连续补位，右键详情从来源卡片展开，Escape 可在展开途中返回。系统减弱动态效果启用时使用淡化过渡。
- Crossing 1180 DIP immediately switches the workspace layout. Visible rows slide into place after removal. Media details expand from the source card and can reverse mid-transition with Escape. Reduced motion uses fades.

- 三栏间的常显竖线改为悬停和拖动时浮现的短柄，整条间隙支持调整栏宽。
- Column dividers now show a short grip on hover and drag. The full-height gap remains draggable.

- 命令预览的复制按钮加入勾号和文字切换动画，连续复制会延长反馈。
- The command copy button animates to a check mark and “Copied”. Copying again renews the confirmation.

- 重新设计工作区和设置中的分段选择控件。滑块在浅色主题下使用白色表面，在深色主题下使用石墨色表面，四周统一留白，工作流选中项使用强调色。
- Redesigned the workspace and settings segmented controls with inset white or graphite indicators matched to the active theme and accent-colored labels for the selected workflow.

- 2026-12-02 缩窄工作流导航和参数栏，为右侧文件队列与命令预览留出更多宽度。宽窗口使用图标和短标签切换模式。
- On December 2, 2026, narrowed the workflow rail and parameter panel to give the file queue and command preview more room. Wide windows show mode icons above short labels.

- 2026-12-02 修复输入文件队列的鼠标滚轮命中，队列内滚动不再带动外层工作区；移除缩略图点击切换和绿色勾选；输出格式、目标类型、工作流模式、设置分类和主题选项改用共享 `ease_out_quad` 高亮滑块。
- On December 2, 2026, fixed mouse-wheel hit testing for the input-file queue so scrolling inside it no longer moves the outer workspace. Removed thumbnail toggling and green check marks. Output format, goal type, workflow mode, settings categories and theme options now use shared `ease_out_quad` highlight sliders.

- 2026-12-02 修复任务队列独立滚动，加入可见滚动条并扩大输入文件区域；按工作流、处理参数、输入文件、输出设置和命令预览重新明确主界面功能分区。
- On December 2, 2026, fixed independent task-queue scrolling, added a visible scrollbar and expanded the input-files region, and clarified the main-window sections as workflow, processing parameters, input files, output settings, and command preview.

- 2026-12-01 优化 Rust 设置弹层为搜索加分类的双栏布局，左侧提供外观和语言入口，右侧显示对应选项；文件选择队列改为固定高度的独立滚动区域。
- On December 1, 2026, refined the Rust settings dialog into a searchable two-column layout with Appearance and Language categories on the left and their options on the right. The file-selection queue now has a fixed-height independent scroll area.

- 2026-12-01 从 `dev` 删除旧 C# 工程、Avalonia 视图、MSTest 项目、安装器、旧发布脚本和 .NET CI，`dev` 现在仅保留 Rust/Cargo 工作区与 Rust 验证入口。
- On December 1, 2026, removed the legacy C# project, Avalonia views, MSTest project, installer, legacy publishing scripts and .NET CI from `dev`. The branch now contains the Rust/Cargo workspace and Rust verification entry points.

- 2026-11-30 优化 Windows 试用工作区首版 UI，采用顶部工具栏和三栏卡片布局，使用圆角面板、分组操作按钮、状态标签及文件/文件夹/命令图标；语言切换、媒体模式和设置入口统一移至底部操作栏右侧，主题选项收纳到设置菜单，加入统一二次方缓出动效、队列进度平滑过渡和窄窗口单列布局，保留现有导入、参数、执行、取消和辅助功能标识。
- On November 30, 2026, refreshed the first Windows trial workspace UI with a top toolbar, three-column cards, rounded panels, grouped actions, status badges and file/folder/command icons. Moved language switching, the media-mode indicator and settings entry to the right side of the bottom action bar, placed theme choices inside the settings menu, and added shared quadratic ease-out motion, smooth queue progress interpolation and a true single-column narrow layout, while preserving existing import, parameter, execution, cancellation and accessibility identifiers.
- 2026-11-30 调整任务卡片的文件信息、状态和进度层级，处理中使用低透明度状态填充，已知时长显示柔和进度条，未知时长使用整卡颜色和状态轨道表达执行与完成；CLI Preview 改为终端式标题栏、提示符、等宽字体和独立滚动区域。
- On November 30, 2026, refined task cards with separate file, state and progress layers. Running tasks use a low-opacity status wash, known durations show a soft progress bar, and unknown durations use card tint and a status rail. CLI Preview now uses a terminal-style header, prompt, monospace type and an independent scrolling area.
- 2026-11-30 修复任务卡片缩略图异步加载与视频首帧生成，卡片任意区域点击可切换当前参数文件，收紧状态胶囊尺寸并保留多文件队列滚动。
- On November 30, 2026, fixed asynchronous task-card thumbnails and generated video first-frame previews, made the whole card select its parameter file, tightened status-pill sizing and retained scrolling for multi-file queues.
- 2026-12-01 将页脚设置入口收敛为齿轮图标，语言与主题放入居中的双栏设置面板并使用半透明深色遮罩；文件卡片右键打开双栏媒体详情，文件名与媒体信息左端对齐，宽窗口三栏改为可拖动分隔并保留最小内容宽度。
- On December 1, 2026, reduced the footer settings entry to a gear icon, moved language and theme into a centered two-column settings dialog with a dim backdrop, added a two-column media details dialog on card right-click, aligned file names with media metadata, and made the wide three-column layout resizable with content-aware minimum widths.

- 2026-11-23 按用户授权先收口 Windows/Linux M0 基础门槛，macOS 真机构建延期；Windows 原生 Release 测试、M0 交互检查和 W1 启停检查通过，生成未签名便携试用包 `TestResults/rust-windows-trial-20261123/FFGUITool-Rust-Windows-x64-20261123.zip`。包内不捆绑 FFmpeg，完整三平台 M0、真实 IME、其他 DPI 和正式发布仍单独验收。
- On November 23, 2026, the Windows/Linux M0 baseline was closed for the authorized trial scope while native macOS construction was deferred. Native Windows Release tests, M0 interaction checks and W1 startup/close checks passed. An unsigned portable trial package was generated at `TestResults/rust-windows-trial-20261123/FFGUITool-Rust-Windows-x64-20261123.zip`. FFmpeg is not bundled. Full three-platform M0, native IME, other DPI settings and formal release remain separate acceptance items.

- On November 3, 2026, the coordinator verified the final candidate (SHA-256 `19f3fd618080607fc386e093d0e2793b20311022d1aaab602d65046250bb9eaa`) on native Windows at 125% scaling: real video/image/audio conversion, continuation after an output conflict, 16 locale/theme/window-size combinations, cancellation during encoding, and cleanup when closing during encoding all passed. Generated source hashes remained unchanged. Full M0, native IME, other DPI settings and macOS remain unverified; independent final review and trial packaging remain with the coordinator.
- 2026-11-03 指挥官已在最终候选（SHA-256 `19f3fd618080607fc386e093d0e2793b20311022d1aaab602d65046250bb9eaa`）完成 Windows 125% 真实验收：视频/图片/音频转换、冲突后继续、16组语言/主题/窗口尺寸，以及实际编码中取消和关窗收尾均通过，生成源文件哈希不变。完整 M0、真实 IME、其他 DPI 和 macOS 仍未验收，最终独立审查与试用打包由指挥官收口。

- W1 review fixes align audio bitrate and output labels, exclude managed output subtrees from recursive import while allowing explicit result imports, protect missing input positions, and reject buffered imports after cancellation and stale run events. A narrow Windows Job ownership layer cleans up the process tree before joining pipes, including error and unwind paths. Row/footer status has accessible names and counts use the current mode. See the trial guide for the pinned library’s UIA IsEnabled limitation and final-candidate validation boundaries.
- W1 审查返工补强了音频码率与命名一致性、递归导入排除管理输出（仍允许显式重选结果）、缺失输入位置保护、取消后的缓冲导入和旧轮次事件隔离。Windows 使用独立小型 Job 所有权边界，异常先终止任务树再收尾管道；行状态与底部状态有明确辅助功能名称，完成数按当前模式统计。固定库的 UIA IsEnabled 限制及原生最终候选验证边界见试用说明。

- Add the Windows-first trial workspace and a GPUI-independent media core: separate media/image queues, file/folder settings scopes, software H.264, M4A/MP3 and JPEG/PNG/WebP processing, command preview, progress and cancellation. Freeze batches, reserve outputs, bound both pipes, kill process groups/Windows Jobs and publish validated temporary files atomically without overwriting. Preserve the original exercise under `--m0`; add real FFmpeg and workspace regressions plus `build-windows.ps1 -Test`. Full M0/macOS device acceptance and Avalonia parity remain incomplete; session persistence is not implemented.
- 新增 Windows 先行试用工作区及独立媒体核心：视频/音频与图片分模式队列、文件/文件夹参数作用域、软件 H.264、M4A/MP3、JPEG/PNG/WebP 处理、命令预览、进度和取消；整批冻结并预留输出、双管道有界读取、Unix 进程组/Windows Job 收尾，临时输出验证后原子无覆盖发布。原验证窗口保留 `--m0`，新增真实 FFmpeg/工作区回归和 `build-windows.ps1 -Test`。完整 M0/macOS 真机及 Avalonia 等价迁移未完成，队列暂不持久化。

- Add a Cargo workspace pinned to Rust 1.99.0 and GPUI Kit 0.7.1, a platform exercise window, environment diagnostics, and separate native CI for Linux x64, Windows MSVC x64, and both macOS architectures. Linux checks and Debug/Release interaction tests pass; WSLg windows have been viewed, and native Windows x64 Release startup/resize/close checks pass at 125% scaling. Full M0, macOS, native IME and media acceptance remain pending; Native file/folder dialogs and cancellation now pass under WSLg/X11 with Desktop Portal.
- 新增锁定 Rust 1.99.0 和 GPUI Kit 0.7.1 的 Cargo workspace、平台交互验证窗口、环境诊断与 Linux x64、Windows MSVC x64、macOS 双架构独立原生 CI。Linux 检查与 Debug/Release 交互测试已通过，WSLg 窗口已查看，Windows x64 原生 Release 在 125% 缩放下通过启动/尺寸/关闭检查。完整 M0、macOS、真实输入法和媒体验收仍待完成；安装 Desktop Portal 后，WSLg/X11 原生文件/目录选择与取消已通过。
- Separate file and folder dialogs, preserve input and localize status when changing language/theme, and add native Windows build/smoke scripts with isolated data, screenshots and failure reports. Extend graphics diagnostics to require a usable Linux FileChooser portal.
- 拆分文件与文件夹选择；切换语言/主题保留输入并刷新状态文案；新增 Windows 原生构建/窗口冒烟脚本，隔离测试数据并保留截图和失败报告；图形诊断新增 Linux FileChooser Portal 门槛。
- Expose accessible names/identifiers for M0 controls, selected paths and status. Add `windows-smoke.ps1 -Interactions` with generated file/folder fixtures, native clipboard and keyboard checks, dialog cancellation assertions, 16 locale/theme/size screenshots, and failure diagnostics. Windows Release interaction tests pass; real IME and complete input accessibility focus reporting remain pending.
- 为 M0 控件、选中路径及状态提供可访问名称/标识；新增 `windows-smoke.ps1 -Interactions`，使用生成的文件/目录检查原生剪贴板、键盘、对话框及取消，记录 16 组语言/主题/尺寸截图并保留失败诊断。Windows Release 交互单测通过；真实 IME 及完整输入框辅助功能焦点上报仍待验证。
- Fix external file/folder drops after keyboard input with a local compatibility handler for pinned GPUI pre 0.3.8. Add cancellation/late-submit regression coverage and `-Interactions -DragDrop` using a visible Windows OLE source. Linux Debug/Release and Windows Release each pass four interaction tests; nine native Windows checks, clipboard restoration and normal exit pass. Linux/macOS native drag/drop and manual Explorer dragging remain unverified.
- 修复固定 GPUI pre 0.3.8 在键盘输入后无法接收外部文件/目录拖放的问题；新增取消及迟到提交回归，`-Interactions -DragDrop` 使用可见 Windows OLE 源。Linux Debug/Release 和 Windows Release 各通过 4 个交互测试，Windows 9 组原生检查、剪贴板恢复及正常退出通过；Linux/macOS 原生拖放与手工 Explorer 拖放仍待验收。
- Harden M0 Windows smoke failure cleanup: confirm asynchronous clipboard copy before status assertions using a unique run string and stable sequence checks; preserve external changes and fail on restoration errors. Protect type loading/initialization and report writing from diagnostic/cleanup failures. Add dependency-free PowerShell fault-injection checks without accessing the desktop or system clipboard, plus a Windows-only Rust CI step in a fresh PowerShell process with always-uploaded diagnostics. The updated cloud workflow has not been run; native GUI/IME revalidation remains pending.
- 补强 M0 Windows 冒烟失败收尾：通过本轮唯一文字和稳定序列检查确认异步复制后，再断言状态；保留外部剪贴板变化，恢复异常仍失败。类型加载/初始化纳入失败报告保护区，诊断及收尾失败不阻断报告；新增无需额外依赖的 PowerShell 故障注入检查，不访问桌面或系统剪贴板；Rust CI 仅 Windows job 在新 PowerShell 进程运行并始终上传诊断。更新后的云端工作流尚未运行，原生 GUI/IME 仍待重新验证。
- Make the Linux dependency installer stop on any APT index update failure; document explicit proxy options for sudo when ordinary downloads work but APT times out.
- Linux 依赖安装脚本在任一 APT 索引更新失败时停止；补充普通下载正常但 sudo APT 超时时的显式代理用法。
- Retain the Avalonia source and release workflow; document the staged migration and [actual M0 checks](docs/RUST_M0_ACCEPTANCE.md). No version bump or replacement release.
- 保留 Avalonia 源码和发布链，维护分阶段迁移攻略及[M0 实际检查记录](docs/RUST_M0_ACCEPTANCE.md)；不升级版本或发布替代版。

## v1.11.0 — 2026-09-28

### Changed

- Capture detached workspace snapshots on the UI thread and serialize/commit through one background writer, coalescing pending saves and awaiting the final save on exit.
- Coalesce running progress at 100 ms, retain synchronous terminal ordering, and calculate totals incrementally. Freeze execution inputs before background process startup; launch desktop notifications off the UI thread.
- Cache batch collection facts independently of parameter changes; synchronize shared execution policy for preview, saving and execution. Replace the media cache's full clear with bounded LRU eviction.
- Use one range notification for large queue permutations while preserving task identity, no-op containers and small incremental updates.
- Introduce parameter, queue and output view models, explicit task editor state with version 1 workspace compatibility, and injectable processing/persistence dependencies.
- Add responsive task/settings columns from 1180 DIP, one list/editor selection, per-file list removal, counted apply-to-all, parameter-adjacent presets/encoding controls, semantic warning colors, a compact CLI panel, and result counts with collapsed details/history.

### Fixed

- Preserve saved task parameters and the active file when restoring a queue; retain shared-folder editor state, legacy relative targets and percentage controls.
- Restore image quality goals consistently, flush pending slider changes before applying settings to all files, and retain missing-input failure states.
- Keep language changes from reapplying encoding presets or resetting task states.
- Keep image quality estimates from displaying a video bitrate warning.
- Exclude missing independent inputs from execution and retries after workspace restoration.
- Prevent collection reordering from launching unintended task-editor restores.

### Validation

- Validate release tags against the project version before packaging, with regression checks for explicit tags, environment defaults and mismatches.
- Run CI for dev and main; add Windows Release workspace recovery checks with bounded startup waits, failure diagnostics and artifact retention.

- Added snapshot isolation, save coalescing/failure recovery, incremental progress, LRU, collection-summary, range-reorder and editor-compatibility regression coverage.
- Extended real-window checks with continuous editing/autosave, progress storms, actual short image batches, restart recovery, selection checks and three window sizes. See [measurements and limitations](docs/PERFORMANCE.md).

## v1.10.0

### Added

- Added reusable presets, processing history, saved-queue recovery, and sample image/video comparisons.
- Added bounded target-size correction, compatible software two-pass encoding, and explicit oversized-output warnings.
- Added safe temporary-output transactions, media validation, process-tree cancellation, and hardware probe/fallback handling.
- Added a refreshed bilingual README with a main-window screenshot and a separate development guide.

### Changed

- Removed the duplicate CLI Preview expander while retaining the command panel and copy action.
- Grouped destination, naming, and subfolder settings; moved tray behavior and image concurrency into application preferences.
- Made main-window selectors and action groups adapt to narrow layouts, and displayed the current file/shared folder parameter scope.
- Added localized import counts and skip reasons without changing the separate media-mode workflow.
- Debounced queue searches by 200 ms and replaced clear/repopulate refreshes with incremental updates that preserve task identity and state.
- Updated translated labels immediately when switching languages, using cached hardware capabilities instead of probing again.

### Validation

- Added regression tests for import classification, cancellation, and incremental queue updates.
- Added an opt-in desktop UI runner with isolated configuration, 1,000 synthetic files, response measurements, and bilingual/theme screenshots.

## v1.9.0

### Added

- Added browser-style source tabs for video and image files. Every file task keeps its own processing settings and analysis state.
- Added a shared-settings folder workflow with a batch preview, per-file inclusion controls, and optional subfolder scanning.
- Added task queue actions for processing the current file or all files, cancelling an active queue, and retrying failed tasks.
- Added queue progress and per-task status reporting. A failed task no longer prevents the remaining tasks from running.
- Added output conflict handling with automatic renaming or explicit overwrite behavior.
- Added automated coverage for processing workspaces, task selection, failure continuation, cancellation, and output conflicts.

### Changed

- Unified independent file tabs and shared folder entries around the `ProcessingTask` model.
- Extracted media discovery, command execution, result formatting, and queue coordination from `MainWindowViewModel` into focused services and a processing-specific partial view model.
- Updated drag-and-drop so multiple supported video or image files become independent tasks instead of replacing the current input.
- Updated the main window layout to expose source tabs, batch controls, queue progress, retry, and cancellation actions.

### Fixed

- Preserved each file tab's settings when switching between multiple video or image inputs.
- Prevented folder batches from accidentally diverging into per-file settings by keeping one shared configuration for the batch.
- Prevented existing or duplicate output paths from being overwritten silently.

### Version

- Updated application version metadata from `1.8.0` to `1.9.0`.
- Updated assembly version and file version to `1.9.0.0`.
- Updated Windows application manifest assembly identity to `1.9.0.0`.
- Updated installer and package documentation version metadata to `1.9.0`.

## v1.8.0

### Added

- Added a system tray icon with quick actions for Video mode, Image mode, and full application exit.
- Added ICO and ICNS image conversion output support, including selectable icon sizes written into a single icon file.

### Changed

- Changed the main window close button to minimize the app to the system tray instead of exiting.
- Changed ICO export behavior to create a single `.ico` file instead of automatically packaging generated icons into a ZIP archive.
- Updated English and Chinese README feature lists to mention ICO and ICNS conversion support.

### Fixed

- Fixed setup wizard completion after FFmpeg is detected from the system command path.
- Unified FFmpeg and ExifTool setup status display through the wizard progress/status area.
- Fixed preset and image-mode editability so WeChat/QQ presets keep target size locked while advanced mode remains editable, and image target size controls remain editable.
- Fixed ICO/ICNS image conversion UI so resolution conversion is disabled for icon output.

### Version

- Updated application version metadata from `1.7.0` to `1.8.0`.
- Updated assembly version and file version to `1.8.0.0`.
- Updated Windows application manifest assembly identity to `1.8.0.0`.
- Updated installer and package documentation version metadata to `1.8.0`.

## v1.7.0

### Added

- Added automated test coverage for command generation, output paths, image format mapping, batch file filtering, version metadata, package naming, README examples, changelog entries, and release icons.
- Added GitHub Actions CI for Windows, macOS, and Linux builds with `dotnet test`, release metadata checks, and tag-triggered publishing.
- Added `scripts/release-check.ps1` to verify version consistency, changelog coverage, icon files, and README package naming.
- Added local file logging for app startup, FFmpeg detection, FFmpeg command execution, stderr summaries, output diagnostics, and crashes.
- Added FFmpeg failure actions for copying error details, copying the full command, and opening the log directory.
- Added FFmpeg encoder capability probing so unavailable codec/image options can be hidden from the UI.
- Added Help menu update checking and GitHub Releases access.
- Added external JSON localization override support through `i18n/*.json` and `%AppData%/FFGUITool/i18n/*.json`.
- Added Linux publish targets to the PowerShell and Bash publish scripts.

### Changed

- Reorganized the menu bar into Tools, Preferences, and Help groups.
- Improved local data cleanup so app logs are included in cleanup prompts and cleanup behavior.
- Updated the Windows uninstall helper to remove `%AppData%\FFGUITool` and the app registry key after uninstall.
- Centralized media file extension filtering through `MediaFileSupport`.

### Fixed

- Fixed hard-coded English strings in update-check and failure-action UI paths so they follow the selected language.
- Fixed release automation to run standard `dotnet test` instead of a custom test runner command.

### Version

- Updated application version metadata from `1.6.0` to `1.7.0`.
- Updated assembly version and file version to `1.7.0.0`.
- Updated Windows application manifest assembly identity to `1.7.0.0`.
- Updated installer and package documentation version metadata to `1.7.0`.

## v1.6.0

### Added

- Added broader image input support for HEIF, GIF, TIFF, ICO, TGA, and AVIF files in image mode.
- Added automatic release package version detection from the project file for Portable, installer, and DMG names.
- Added macOS bundle icon wiring through `AppIcon.icns` and explicit Windows installer shortcut icon wiring through `icon.ico`.

### Changed

- Updated English and Chinese README files to match the current video, audio, image, metadata, theme, and packaging features.
- Improved button layout and hit areas in the main window.

### Fixed

- Fixed CLI preview fallback text so it follows the selected UI language.
- Fixed macOS DMG app bundles missing the application icon.
- Fixed Windows installer shortcuts continuing to use stale default icon sources.

### Version

- Updated application version metadata from `1.5.0` to `1.6.0`.
- Updated assembly version and file version to `1.6.0.0`.
- Updated Windows application manifest assembly identity to `1.6.0.0`.
- Updated installer and macOS bundle version metadata to `1.6.0`.

## v1.5.0

### Added

- Added Settings menu theme switching with System, Light, and Dark modes, including current-selection markers.
- Added persistent local app configuration in `%AppData%\FFGUITool\config.json` for theme and language preferences.
- Added a local data cleanup action for removing app config files and registry records.
- Added audio bitrate choices for audio conversion, including 320, 256, 128, 96, 64, and 8 kb/s.
- Added AV1 (`libaom-av1`) as a selectable video encoder.
- Added Windows Inno Setup installer generation for x64, x86, and ARM64 packages.
- Added macOS DMG installer packaging support for Intel and Apple Silicon builds.
- Added installer-time app language selection so FFGUITool can start in the selected Chinese or English interface language.

### Changed

- Renamed release package outputs to distinguish Portable archives from Installer packages.
- Simplified release documentation and clarified package naming for Windows and macOS architectures.
- Improved advanced conversion layout so dynamically shown conversion controls stay above the Privacy section.
- Improved audio-only conversion summaries so output messages match the actual audio conversion result.
- Updated the About dialog to include ExifTool version information.
- Updated ExifTool settings from the menu to open the setup wizard directly on the ExifTool tab.

### Fixed

- Disabled video format and resolution conversion controls now appear greyed out and non-clickable while audio conversion is enabled.
- Fixed language refresh behavior for conversion option lists.
- Fixed theme icon/state consistency between the main window and menu actions.
- Fixed Inno Setup Chinese language file resolution by bundling the required language file.

### Version

- Updated application version metadata from `1.4.0` to `1.5.0`.
- Updated assembly version and file version to `1.5.0.0`.
- Updated Windows application manifest assembly identity to `1.5.0.0`.
- Updated installer and macOS bundle version metadata to `1.5.0`.

## v1.4.0

### Added

- Added ExifTool integration for image and video metadata detection, including sensitive fields such as GPS location, author, creation time, device model, lens, software, and handler metadata.
- Added optional ExifTool configuration to the FFmpeg setup wizard, with system command detection, executable selection, folder search, and zip archive installation.
- Added an advanced metadata removal option that runs ExifTool after output creation to strip metadata from generated files.
- Added localized Chinese and English labels for metadata removal and its sensitive-information preview.
- Added a unified redetect action that checks both FFmpeg and ExifTool configuration status.

### Changed

- Image quality changes now update target-size estimates and per-file ratio values in real time.
- Image batch estimates now show the expected total output size for all images.
- Image per-file ratio and target-size controls now display one decimal place.
- Reworked the menu bar by removing the File menu, renaming Tools to Settings, and moving language selection under Settings.
- Metadata removal is disabled when ExifTool is not available.
- Renamed the redetect menu item from FFmpeg-only wording to a general redetect action.
- Reduced startup/runtime overhead by removing unused dependency injection setup, the embedded Inter font package, and release trace logging.

### Fixed

- Fixed image target-size calculations so per-file percentage compression is applied consistently during batch processing.
- Fixed video source details so duration and bitrate refresh immediately after analysis instead of waiting for a language/layout refresh.
- Improved image fallback compression by allowing smaller image dimensions to be parsed before resize retries.

### Version

- Updated application version metadata from `1.3.0` to `1.4.0`.
- Updated assembly version and file version to `1.4.0.0`.
- Updated Windows application manifest assembly identity to `1.4.0.0`.

## v1.3.0

### Added

- Added per-file ratio batch compression for video and image folders so each source file gets its own target size.
- Added folder drag-and-drop support for video, audio, and image batch workflows.
- Added video advanced controls for CRF quality mode and hardware acceleration.
- Added automatic hardware encoder recommendation with NVIDIA, Intel, AMD, Apple VideoToolbox, and VAAPI candidates.
- Added a hardware acceleration help dialog explaining performance, quality, compatibility, and fallback tradeoffs.

### Changed

- Batch mode now shows a per-file ratio control instead of applying one absolute target size to every file.
- CRF mode now disables target-size and bitrate controls because output size cannot be reliably predicted.
- CRF controls stay hidden until CRF mode is enabled.
- Image advanced mode now labels the quality control as quality instead of bitrate.
- Output names now use the source filename first, followed by `FFGUIToolOutPut` and the active output label.
- Hardware acceleration labels and options now refresh when switching languages.
- Shortened advanced-mode labels and descriptions to fit better in English and Chinese layouts.

### Fixed

- Fixed a freeze when dragging folders that contain videos into the app.
- Fixed batch CLI previews so the sample video bitrate updates when the per-file ratio changes.
- Fixed image batch mode so changing the quality slider no longer rewrites the per-file ratio.
- Fixed image batch CLI previews so quality-related FFmpeg parameters update immediately.
- Fixed missing Apple VideoToolbox options on macOS.

### Version

- Updated application version metadata from `1.2.0` to `1.3.0`.
- Updated assembly version and file version to `1.3.0.0`.
- Updated Windows application manifest assembly identity to `1.3.0.0`.

## v1.2.0

### Added

- Added a startup mode selector for video processing and image processing.
- Added image processing mode with image compression, format conversion, and resize presets.
- Added image target-size controls with KB/MB unit selection.
- Added target-size driven image compression retries that reduce quality and then dimensions when needed.
- Added system notifications and detailed completion summaries for successful or failed processing.

### Changed

- Video processing mode keeps the existing video workflow after mode selection.
- Image mode now shows image-specific source details such as file size, format, and resolution.
- Image target-size slider now uses the selected image size as the maximum value and 1 KB as the minimum.
- Advanced mode now starts closed in both processing modes.
- Estimate text now stays blank until an input is selected or settings provide enough context.
- Updated mode selector layout with fixed, symmetrical mode cards.
- Improved localized text refresh when switching languages.

### Fixed

- Fixed default output directory handling when the user does not choose an output folder.
- Fixed image file-size display for small files by using B, KB, MB, or GB as appropriate.
- Fixed image target-size unit conversion between KB and MB.
- Fixed image-mode estimate and completion messages so they no longer show video bitrate wording.
- Fixed alignment of the image target-size input and unit selector.

### Version

- Updated application version metadata from `1.1.0` to `1.2.0`.
- Updated assembly version and file version to `1.2.0.0`.
- Updated Windows application manifest assembly identity to `1.2.0.0`.

## v1.1.0

### Added

- Added target-size based compression. The main compression slider now uses the selected video's file size as the maximum target size and recalculates the target bitrate automatically.
- Added compression presets:
  - None: manual target-size compression.
  - WeChat/QQ: H.264, max 720p, max 30fps, 800k-1500k video bitrate, AAC 96k audio.
  - Email attachment: H.264, default 25MB target, max 720p, AAC 64k audio.
  - Web upload: H.264 CRF 23, source resolution/framerate, AAC 128k audio.
  - Extreme compression: H.265 CRF 30, max 480p, max 24fps, AAC 48k audio.
- Added help dialogs for compression presets and conversion tools.
- Added advanced mode for power-user settings.
- Added format conversion tools for MP4, MKV, WebM, MOV, AVI, and video-to-GIF output.
- Added audio conversion and audio extraction support for MP3, AAC, M4A, WAV, FLAC, and OGG.
- Added resolution conversion options for 2160p, 1080p, 720p, 480p, and 360p.
- Added support for selecting audio files as input.
- Added drag-and-drop support for a single video or audio file.
- Added folder batch mode. Selecting a folder now scans supported media files and applies the same settings to each file.

### Changed

- Moved target bitrate and encoder selection behind advanced mode.
- Moved format, audio, and resolution conversion toggles into advanced mode.
- Updated the advanced mode control styling to make it visually distinct from regular conversion toggles.
- CLI preview now reflects preset, conversion, audio extraction, GIF, and batch-mode choices more clearly.
- Batch-mode CLI preview now shows a batch summary and the first generated command as an example.
- Output file names now include the target size and selected output format.
- WebM output now uses VP9 video with Opus audio by default.

### Fixed

- Prevented conflicting conversion modes from being enabled together.
- Audio conversion is now exclusive and automatically disables video format and resolution conversion.
- GIF output now removes audio automatically.
- Audio input now disables video-only conversion controls.
- Target bitrate is now synchronized from target size, presets, and advanced bitrate edits.

### Version

- Updated application version metadata from `1.0.0` to `1.1.0`.
- Updated assembly version and file version to `1.1.0.0`.
