# macOS / iOS 原生扩展接口与架构指南

FFCraft 采用 **「Rust 统一媒体核心 + 统一 Precision Studio 设计语言 + 平台原生克制材质」** 的全平台架构：

- **共享 Rust 核心层（全平台 100% 复用）**：`crates/libff`（进程内 FFmpeg 媒体管线，已预置 Apple VideoToolbox 硬编探测与路由）+ `crates/core`（状态机、预设、原子防覆盖输出、口语化时间解析、MCP 状态追踪及跨平台宿主桥接协议 `platform_bridge`）。
- **Windows / Linux 桌面壳**：使用上游固定版本 Rust GPUI 工作区，采用冷静高对比、零视觉干扰的 Precision Studio 专业工具界面，不再维护自定义 GPU 折射补丁。
- **macOS / iOS / iPadOS 原生壳（后续扩展）**：使用原生 SwiftUI / UIKit 通过 `FFCraftCore.xcframework` 调用本仓库的 Rust 核心；主内容区、参数栏与表单弹窗与 Windows/Linux 保持完全一致的冷静高对比风格，仅在系统原生的导航槽或全屏预览浮层按需调用 Apple 原生 `.glassEffect()` / `UIGlassEffect`。

---

## 1. Rust 核心已就绪的跨平台接口

位于 [crates/core/src/platform_bridge.rs](../crates/core/src/platform_bridge.rs)，遵循 `unsafe_code = forbid`，不引入任何外部 FFI 依赖：

| 类型 / 方法 | 用途 |
| :--- | :--- |
| `BRIDGE_API_VERSION` | 协议版本号（当前为 `1`），供 Swift/Kotlin 端启动握手校验 |
| `PlatformEngineHandle` | 线程安全（`Send + Sync`）的核心引擎控制器，持有 `libff::Engine`、并发输出路径预留表与按 `job_id` 索引的协作式取消表 |
| `dispatch_json(&str) -> String` | 统一 JSON 命令通道，支持 `get_capabilities`、`get_design_spec`、`list_presets`、`probe_media`、`plan_batch`、`analyze_media`、`compose_media`、`cancel_job`、`inspect_mcp_status` |
| `run_batch(job_id, requests, options, on_event)` | 带流式事件（`job_started` / `item_started` / `item_progress` / `item_finished` / `job_finished`）的批处理执行入口，可直接桥接至 Swift `AsyncStream<BridgeEvent>` |
| `render_preview_pair(...)` | 进程内返回 Before/After BGRA8 像素缓冲，零临时文件直接构造 `CGImage` / `UIImage` / `NSImage` |
| `UiDesignSpec::canonical()` | 导出全端共享的 Precision Studio 色彩、圆角与 6 类语义表面角色表（`WorkspaceCanvas` / `NavigationChrome` / `ContentSurface` / `ModalDialog` / `FloatingControl` / `StatusBadge`） |

### Apple VideoToolbox 硬编支持

`crates/libff` 与 `crates/core` 均已接入 `VideoToolbox`：
- `crates/libff/src/native.rs`：`detect_hardware_support()` 自动检测 `h264_videotoolbox` / `hevc_videotoolbox`。
- `crates/libff/src/native/track.rs`：`HardwareAcceleration::VideoToolbox` 与 `Auto` 自动优先选用 `h264_videotoolbox` / `hevc_videotoolbox`，失败平滑回退软件编码。
- `crates/core/src/model.rs`：`HardwareAccel::VideoToolbox` 已纳入序列化枚举与参数映射。

---

## 2. 后续启用 macOS / iOS 时的接入步骤

仓库已在 `docs/apple/` 预置了完整契约与参考封装：
- C ABI 头文件：[docs/apple/FFCraftCore.h](apple/FFCraftCore.h)
- Swift 6 封装与 Precision Studio 表面角色映射：[docs/apple/FFCraftBridge.swift](apple/FFCraftBridge.swift)

后续在 macOS 机器上开工时，只需三步即可接入 Xcode 工程：

1. **新增薄 FFI 打包 crate（例如 `crates/apple-ffi`，`crate-type = ["staticlib"]`）**
   - 仅依赖 `ffcraft-core`，将 `FFCraftCore.h` 中的 8 个 `extern "C"` 函数直接转发给 `PlatformEngineHandle`（或按需替换为 `uniffi` 自动生成绑定）。
2. **交叉编译 Apple 静态库并打包 `XCFramework`**
   ```bash
   rustup target add aarch64-apple-darwin aarch64-apple-ios aarch64-apple-ios-sim
   # 分别以对应平台的 FFmpeg / VideoToolbox 静态 SDK 编译 libffcraft_apple_ffi.a
   xcodebuild -create-xcframework \
     -library target/aarch64-apple-darwin/release/libffcraft_apple_ffi.a -headers docs/apple \
     -library target/aarch64-apple-ios/release/libffcraft_apple_ffi.a -headers docs/apple \
     -library target/aarch64-apple-ios-sim/release/libffcraft_apple_ffi.a -headers docs/apple \
     -output build/FFCraftCore.xcframework
   ```
3. **多端视觉风格统一原则（Windows/Linux GPUI ↔ Apple SwiftUI / UIKit）**
   - **85% 设计语言全端一致**：统一信息架构（模式导航 + 参数检验器 + 预览/文件队列 + 底部执行与 MCP/GPU 状态栏）、统一中性灰阶与品牌蓝、统一克制圆角（`7 / 8 / 10 pt`）与等宽数字排版。
   - **15% 材质按平台克制原生适配**：`ContentSurface` 与 `ModalDialog` 在所有平台均保持高对比实底可读；仅 `NavigationChrome` 与全屏画布上的 `FloatingControl` 可在 Apple 端按需调用系统原生 `.glassEffect()`，避免在非 Apple 平台强行仿制系统特效。
