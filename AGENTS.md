# FFCraft 开发指引

默认使用中文交流与交付。本文件只保留代码无法直接体现的隐性约束与验证策略；具体架构与 UI 动效/避坑细节请按需阅读 `docs/LIBFF_ARCHITECTURE.md` 与 `docs/UI_MOTION_GUIDE.md`。

## 协作与 Git 工作流

- **保留未提交改动**：开工前先看 `git status --short`，用户与多代理共用工作区，禁止重置或批量清理已有的未提交文件（如本地构建/文档草稿）。
- **分支与提交**：日常开发在 `dev` 分支进行；每项独立功能或 UI 改动提交独立 commit；不要自行修改版本号或自动 `git push`，除非明确要求。
- **文档同步**：仅在架构变更、重大面向用户能力更新或准备发版时更新中英文 README 与 `CHANGELOG.md`（未发布阶段保持 Unreleased）；常规小修不制造无关文档 diff。
- **交付口径**：明确区分「代码改动」「实际执行的检查命令」「真实窗口验证结果」；编译通过不等于功能或界面验收完成。

## 必须守住的架构与安全边界

- **单一 `unsafe` 边界**：仅 `crates/windows-process` 允许必要的 Win32/COM `unsafe`（如 Job 进程树、WASAPI 原生音频），其余 crate 保持 `unsafe_code = forbid`，确保内存与进程安全边界集中可审计。
- **`core` 与 UI 解耦**：`crates/core` 必须独立于 GPUI；原生 FFmpeg 对象仅限 `crates/libff` 内部，避免 CLI/测试与桌面端耦合。
- **固定工具链与零重型膨胀**：保持固定 Rust/GPUI 版本与 `Cargo.lock`（不引入第二套 GPUI，也不修改 Cargo registry）；桌面端采用统一克制的 Precision Studio 实底界面，新增能力以零额外重型运行时 DLL 膨胀为原则。
- **输出零破坏与双语文案**：所有编码写入目标目录内唯一临时文件，经 `libff` 探测校验后原子提交（`persist_noclobber`），默认永不覆盖已有文件及输入别名；界面新增文案同步提供中英文，不直接提及模仿第三方品牌；保留 `trial.footer`、`trial.start`、`trial.cancel`、`trial.import`、`trial.row.*.status` 辅助功能标识。

## Windows 工具链与环境隐性要点

- **Cargo 缓存与 SDK**：target 位于上一级 `../.cargo-targets/ffcraft`；libff Windows SDK 默认在 `../.cargo-targets/libff-sdk/installed/x64-windows-release`（或 `FFMPEG_DIR`）。直接调用 `cargo` 需设置 `FFMPEG_DIR`、将 `$FFMPEG_DIR\bin` 加入 `PATH` 并设 `LINK=/STACK:33554432`（防止 `ffmpeg-sys-next` 构建脚本栈溢出）。
- **测试隔离**：运行 UI 测试或真机冒烟时必须设置独立的临时 `FFCRAFT_APP_DATA` 绝对路径，否则并行测试会争抢 `desktop.json`。
- **进程安全**：收尾时仅清理本轮测试创建的临时目录与子进程，**绝不终止用户自己打开的 `FFCraft.exe`**，也绝不删除 `.cargo-targets` 缓存。

## 分级验证与自动纠错

优先使用统一脚本 `scripts/rust/check.ps1`（自动注入上述环境变量与隔离目录），按改动风险分级执行：

- **L1（简单 UI / 文案 / 样式调整）**：`scripts/rust/check.ps1 -Mode fast`（`fmt` + `clippy -D warnings` + `git diff --check`），需要视觉确认时构建便携包并执行真机截屏（见 `.agents/skills/verify/SKILL.md`），不重复跑冗长的全量套件。
- **L2（`libff` / `core` / WASAPI / 状态机改动）**：`scripts/rust/check.ps1 -Mode targeted -Package <crate> -Filter <name>`。
- **L3（跨模块大改 / 合并主线 / 发布前）**：`scripts/rust/check.ps1 -Mode full`（启用 `FFCRAFT_REQUIRE_FFMPEG=1` 跑完整 Debug + Release 测试）+ Release 便携包真机双主题窗口验证（见 `.agents/skills/verify/SKILL.md`）。
- **Windows 便携包构建**：`pwsh -ExecutionPolicy Bypass -File scripts/rust/build-windows.ps1`（产物输出到 `TestResults/libff-current/`）。
- **代码审查**：较大改动完成后，按根目录 `REVIEW.md` 使用独立上下文（如 `research` 子代理）审视 `git diff` 并仅修复实锤问题。
