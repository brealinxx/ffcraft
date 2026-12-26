# Rust 开发与验证 / Rust development and verification

[中文 README](../README.zh-CN.md) · [English README](../README.md) · [开发约束 / Agent guide](../AGENTS.md)

## 分支与工具链 / Branch and toolchain

- 日常开发使用 `dev` 分支。`rust-toolchain.toml` 固定 Rust 1.99.0，界面基于上游 GPUI Kit 0.7.1（无本地 vendored 渲染补丁）。
- Windows 构建使用原生 MSVC 工具链（VS DevShell + Windows SDK）；Linux 与 macOS 使用对应平台原生环境。

## 检查与测试 / Checks and tests

需要 FFmpeg / ffprobe 的测试在缺少依赖时必须失败。在 Windows 上直接调用 `cargo` 前，请先加载 VS DevShell，并将 `FFMPEG_DIR` 指向本地 `libff-sdk` 安装目录（同时将 `$env:FFMPEG_DIR\bin` 加入 `PATH`，并设置 `$env:LINK = "$env:LINK /STACK:33554432"`）：

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
$env:FFCRAFT_REQUIRE_FFMPEG = '1'
cargo test --workspace --locked
cargo test --workspace --release --locked
git diff --check
```

- `scripts/rust/check.ps1`（支持 `-Mode fast` / `-Mode targeted` / `-Mode full`）统一注入 SDK 环境变量并汇总格式、Clippy、测试和差异检查。
- 图形与构建环境只读诊断：`python scripts/rust/doctor.py --require-graphics`。

## Windows 便携包构建 / Windows portable build

```powershell
pwsh -ExecutionPolicy Bypass -File scripts/rust/build-windows.ps1 -Test
```

- `.cargo/config.toml` 将本地 Cargo target 统一指向仓库上一级的 `.cargo-targets/ffcraft`。
- 构建脚本默认查找同级 `../.cargo-targets/libff-sdk/installed/x64-windows-release`（可通过 `FFMPEG_DIR` 覆盖），在 `TestResults/libff-current` 更新开源便携目录（含 `FFCraft.exe`、`ffc.exe`、`ffcraft-cli.exe`、随包 DLL、许可证与 `manifest.json`）及 ZIP，并输出压缩与解压体积。
- 如需将开源便携包与独立商业扩展 `ffcraft-mcp.exe` 组装为全功能 Pro 测试包，请在开源便携目录生成后执行同级 `FFCraft-Pro` 仓库中的 `packaging/build-pro-bundle.ps1`（详见商业仓 `docs/PACKAGING_AND_LICENSING.md`）。

## 相关文档 / Related docs

- 试用工作区范围与输出保护：[RUST_WINDOWS_TRIAL.md](RUST_WINDOWS_TRIAL.md)
- `libff` 引擎架构与源码依赖：[LIBFF_ARCHITECTURE.md](LIBFF_ARCHITECTURE.md) · [LIBFF_DEPENDENCIES.md](LIBFF_DEPENDENCIES.md)
- UI 布局、材质与动效规范：[UI_MOTION_GUIDE.md](UI_MOTION_GUIDE.md)
