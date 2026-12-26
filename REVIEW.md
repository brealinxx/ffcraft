# Code Review Guidelines (FFGUITool)

Failure in this repository means **data loss/overwriting user media, leaked Windows processes/audio/VRAM handles, violating the `unsafe` boundary, or broken light/dark GPUI rendering**. Every issue in those categories is **Important**.

- Every behavioral claim requires a concrete `file:line` citation as evidence.
- If a bug reflects a pattern across multiple files, report the pattern so all occurrences are fixed together.
- When `crates/windows-process` changes, verify handle/COM cleanup (`Drop` / `Release`) and Job teardown.
- When `crates/ui` changes, check against `docs/UI_MOTION_GUIDE.md`: no rectangular `overflow_hidden` corner bleed in light mode, no `img().size_full()` height clipping, `window.drop_image` on frame replacement, and `reduce_motion` compliance.
- When `crates/libff` or `crates/core` changes, verify temp-file atomic commit (`persist_noclobber`), input-overwrite protection, and GPU-to-CPU fallback.
- Skip `Cargo.lock`, generated artifacts, and formatting/clippy rules already enforced by `scripts/rust/check.ps1` and CI.
- Style, naming, and minor refactors are **Nit**. Report **at most 5 Nits** per review to avoid churn loops.
