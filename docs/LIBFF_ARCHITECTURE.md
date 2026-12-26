# libff 媒体引擎架构

## 定位

`libff` 是 FFCraft 的 Rust 媒体处理基础设施。它负责任务生命周期、媒体探测、解码与编码流程编排、调度、进度和统一错误。GPUI 只通过 `libff` 的公共 Rust API 访问这些能力，不能持有 FFmpeg 的 C 指针或直接调用 FFmpeg 函数。

桌面应用默认链接原生后端。所有版本使用相同的运行库、任务调度器和输出保护。

## 当前仓库关系

```mermaid
graph TD
    Desktop[apps/desktop] --> UI[crates/ui]
    UI --> Core[crates/core]
    Core --> LibFF[crates/libff]
    LibFF --> FFI[ffmpeg-next / ffmpeg-sys-next]
```

`TrialWorkspace` 将冻结的批次交给 `crates/core`。核心层负责路径保护、预算和结果校验，通过 `Engine::probe` 和 `Engine::transcode` 读取或生成媒体。命令预览保留等价参数供复制。

## 模块职责

| 模块 | 职责 |
| --- | --- |
| `core` | 引擎创建、运行时身份、后端生命周期 |
| `format` | 容器、流、时间基和探测结果模型 |
| `codec` | 编解码能力模型，FFmpeg 对象只留在原生后端 |
| `filter` | 可扩展的缩放、帧率、裁剪和像素格式描述 |
| `pipeline` | 公共 `Engine`、后端边界、探测和转码任务提交 |
| `native` | FFmpeg Libraries FFI 适配，包含解封装、解码、缩放、编码和封装 |
| `probe` | 探测档案定义 |
| `task` | 任务 ID、状态快照、事件、取消令牌和等待接口 |
| `scheduler` | 有界并发许可和取消感知等待 |
| `progress` | 阶段、时间戳进度、速度字段和人类可读信息 |
| `error` | 错误类别、路径、底层错误码和上下文链 |
| `config` | 引擎、性能、探测和转码设置 |
| `hardware` | 硬件能力模型，为后续平台后端保留入口 |
| `capabilities` | Free / Pro 功能注册表 |

FFmpeg 的资源拥有关系由 `ffmpeg-next` 管理。FFmpeg 对象不会出现在 `libff` 公共 API、`crates/core` 或 GPUI 类型中。FFI 线程只通过任务闭包接收取消令牌，任务终态前释放输入、解码器、编码器、缩放器和输出容器。

## 第一阶段公共 API

```rust
use libff::{Engine, EngineConfig, TaskEvent, TranscodeOptions};

let engine = Engine::new(EngineConfig::default())?;
let runtime = engine.runtime();

let mut probe = engine.probe("input.mp4")?;
let report = probe.wait()?;

let mut transcode = engine.transcode(
    "input.mp4",
    "output.mp4",
    TranscodeOptions::default(),
)?;
while let Ok(event) = transcode.recv() {
    match event {
        TaskEvent::Progress(progress) => println!("{:?}", progress.phase),
        TaskEvent::Completed(result) => break,
        TaskEvent::Failed(error) => return Err(error.into()),
        TaskEvent::Cancelled => break,
        TaskEvent::State(_) => {}
    }
}
```

任务状态按 `Queued`、`Running`、`Completed`、`Failed` 和 `Cancelled` 变化。`TaskHandle::snapshot` 可以在 UI 轮询时读取最新快照，`TaskHandle::cancel` 设置取消令牌。FFmpeg 的输入中断回调和每个解码、编码、封装检查点都会检查令牌，取消后会清理临时输出。

`native/mux.rs` 选择流、映射时间戳并封装。`native/track.rs` 管理解码器、滤镜图和编码器。软件两遍使用任务专属目录，体积目标及图片质量搜索由 core 限定尝试次数。

## FFmpeg 运行时

`NativeFfmpegRuntime::new` 调用 FFmpeg 初始化入口并读取 `avutil`、`avcodec`、`avformat`、`avfilter`、`swscale` 和 `swresample` 版本。Windows 加载器在应用入口前解析 DLL，因此测试包需逐项核验传递依赖。

开发构建可以把 `FFMPEG_DIR` 指向含有 `include`、`lib` 和 `bin` 的 FFmpeg 开发目录。

```powershell
$env:FFMPEG_DIR = 'C:\Tools\ffmpeg-dev'
$env:PATH = "$env:FFMPEG_DIR\bin;$env:PATH"
cargo test -p libff --features native-ffmpeg --test native_pipeline
```

Windows 源码构建和打包步骤见 [依赖清单](LIBFF_DEPENDENCIES.md)。

## Free / Pro 能力注册

`CapabilityRegistry::for_edition` 为 Free 开放基础探测、基础转码、基础播放、批处理和硬件加速，为 Pro 额外开放智能编码、Media QC、专业 Inspector、可视化工作流和高级自动化。业务模块应通过 `require` 或能力查询访问注册表，不能散落 `is_pro` 判断。

Free 与 Pro 使用同一个 `Engine` 和同一套 Pipeline。产品授权只决定高级业务能力，不能改变 FFmpeg 基础解码、编码和输出语义。Pro 的智能参数和 QC 应作为上层任务建立在 `ProbeReport`、`Progress` 和转码结果之上。

## 性能和流畅度

媒体工作在线程池外的有界任务线程中运行，GPUI 线程只处理任务事件和快照。`PerformanceConfig::max_concurrent_tasks` 控制同时运行的任务数，默认值为 1，防止多个编码器争用 CPU、内存和磁盘带宽。进度事件包含阶段、已处理媒体时间、总时长和速度字段，后续可以加入节流合并而不改变 API。

原生后端不会启动 FFmpeg CLI。FFmpeg 的 C 库在进程内执行，任务取消通过中断回调和检查点处理。输入错误、编码器缺失、像素格式转换失败、输出封装失败和取消都会经由统一 `Error` 返回。

## 下一阶段

Windows 测试包以软件编码为基线。硬件设备枚举和原生硬件编码、内置播放、多音轨、HDR 和其他平台的分发验收仍待实现。后续 Pro 服务可使用现有探测结果和任务 API 扩展 Inspector、质量检测及自动化。
