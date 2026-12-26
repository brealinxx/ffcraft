# 项目状态 / Project status

本文记录 Rust 工作区的当前基线、能力范围与验证入口。日常开发约束见 [AGENTS.md](../AGENTS.md)。

## 当前基线 / Current baseline

- `dev` 是日常开发分支，固定 Rust 1.99.0、GPUI Kit 0.7.1 与 `Cargo.lock`。
- Cargo workspace 包含 `apps/desktop`、`apps/cli`、`crates/ui`、`crates/core`、`crates/libff` 和 `crates/windows-process`。
- 默认直接启动真实媒体工作区（`TrialWorkspace`），采用统一克制的 Precision Studio 深/浅双主题界面。

## 当前范围 / Current scope

- 支持影音、音频与图片分模式队列，独立文件与文件夹共享参数，软件 H.264/H.265/VP9/AV1、GIF、六种音频容器及 JPEG/PNG/WebP 处理。
- 支持进程内 `libff` 探测/缩略图/转码/校验、并发批次提交、取消收尾、原子无覆盖输出保护、命令预览、活动日志、原生 MCP 服务与 `fft` 命令行入口。
- 硬件编码、预设/历史持久化、试压、托盘、安装包及跨平台真机验收仍按 [RUST_WINDOWS_TRIAL.md](RUST_WINDOWS_TRIAL.md) 跟踪。

## 验证入口 / Verification

- 代码检查与测试：`scripts/rust/check.ps1`（`-Mode fast` / `-Mode targeted` / `-Mode full`）或 [DEVELOPMENT.md](DEVELOPMENT.md) 中的 Cargo 命令。
- Windows 便携包构建：`pwsh -File scripts/rust/build-windows.ps1`（加 `-Test` 同步运行 Release 测试）。
