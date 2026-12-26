# 项目状态 / Project status

本文记录 FFCraft 开源工作区（GPL-3.0-or-later）的当前基线、已实现能力与验证入口。日常开发约束见 [AGENTS.md](../AGENTS.md)。

## 当前基线 / Current baseline

- `dev` 是日常开发分支，固定 Rust 1.99.0、GPUI Kit 0.7.1 与 `Cargo.lock`。
- Cargo workspace 包含 `apps/desktop`、`apps/cli`、`crates/ui`、`crates/core`、`crates/libff` 和 `crates/windows-process`。
- 默认直接启动真实媒体工作区（`TrialWorkspace`），采用统一克制的 Precision Studio 深/浅双主题界面。

## 当前范围 / Current scope

- **桌面端与编码管线**：支持影音、音频与图片分模式队列、独立文件与文件夹共享参数、自定义预设管理、实时滤镜预览与 5 秒试压片段；支持软件 H.264/H.265/VP9/AV1、NVENC/AMF/MediaFoundation 硬件加速（自动软编回退）、GIF、六种音频容器及 JPEG/PNG/WebP 处理。
- **核心引擎与 CLI**：支持进程内 `libff` 探测/缩略图/转码/校验、并发批次提交、取消收尾、原子无覆盖输出保护（`persist_noclobber`）、命令预览、活动日志与 `ffc` / `ffcraft-cli` 命令行（含 `ffc exec <op> --spec -` 结构化 JSON 引擎协议）。
- **独立商业组件边界**：MCP 服务端已拆分为独立进程闭源组件 `ffcraft-mcp`（位于 `FFCraft-Pro` 仓），桌面端在同目录或 `PATH` 检测到 `ffcraft-mcp.exe` 时自动解锁一键接入面板。
- **待持续推进项**：系统托盘、正式安装包签名、跨平台（macOS/Linux）真机验收仍按 [RUST_WINDOWS_TRIAL.md](RUST_WINDOWS_TRIAL.md) 持续跟踪。

## 验证入口 / Verification

- 代码检查与测试：`scripts/rust/check.ps1`（`-Mode fast` / `-Mode targeted` / `-Mode full`）或 [DEVELOPMENT.md](DEVELOPMENT.md) 中的 Cargo 命令。
- Windows 开源便携包构建：`pwsh -ExecutionPolicy Bypass -File scripts/rust/build-windows.ps1`（加 `-Test` 同步运行 Release 测试），产物输出到 `TestResults/libff-current`。
