---
name: verify
description: >-
  Run real-app verification for FFCraft on Windows: fast/full checks, Release portable build,
  isolated real-window visual inspection (light & dark themes, full-DPI screenshots), smoke tests,
  and safe cleanup without touching user-owned processes. Activate after UI, preview, theme, or
  core pipeline changes when runtime verification is needed.
---

# FFCraft Real-Window Verification Runbook

Follow the verification level matching the risk of the change:

## 1. Static & Automated Checks

- **L1 (UI / copy / styling tweaks)**:
  ```powershell
  powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/rust/check.ps1 -Mode fast
  ```
- **L2 (`libff` / `core` / WASAPI / state machine changes)**:
  ```powershell
  powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/rust/check.ps1 -Mode targeted -Package <crate> -Filter <test_name>
  ```
- **L3 (Before merge to `main` or release)**:
  ```powershell
  powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/rust/check.ps1 -Mode full
  ```

## 2. Build Portable Windows Release Bundle

```powershell
pwsh -ExecutionPolicy Bypass -File scripts/rust/build-windows.ps1
```

Confirm output bundle size (`TestResults/libff-current/FFCraft-libff-Windows-x64.zip`) has no unexpected heavy DLL bloat.

## 3. Real-Window Visual & Behavioral Check (Windows Native)

When UI, preview, theme, motion, or interaction changed:

1. **Always isolate app data**: create a unique temp directory `$tmpAppData` and pass `FFCRAFT_APP_DATA=$tmpAppData` to the launched `FFCraft.exe` process. Never touch the user's real `%APPDATA%`.
2. **Never kill pre-existing `FFCraft.exe` processes**: track only the `$proc` returned by `Process::Start`, and close only `$proc` in a `finally` block.
3. **Use Per-Monitor V2 DPI awareness** (`SetProcessDpiAwarenessContext((IntPtr)(-4))`) before calling `GetWindowRect` + `PrintWindow($hwnd, $hdc, 2)` so screenshots capture 100% of the window at native DPI without clipping.
4. **Verify both themes**: set `$tmpAppData\theme` to `light` and `dark` respectively, and inspect the captured PNGs directly via `read_file`:
   - Check rounded corners (no rectangular hover/image bleed in light mode per `docs/UI_MOTION_GUIDE.md`).
   - Check preview full-frame aspect ratio (use synthetic `ffmpeg` media with visible 4-edge borders so any cropping is immediately obvious).
   - Check at least one negative/failure path (e.g. invalid input, cancel in flight, or clipping/error feedback) when core logic changed.
   - Verify core accessibility IDs (`trial.footer`, `trial.start`, `trial.cancel`, `trial.import`, `trial.mcp-status`, `trial.hardware-info`) remain present and non-clipped.

## 4. Cleanup & Reporting

- Delete only `$tmpAppData` and temp media generated during this check; never delete `../.cargo-targets` or pre-existing user files.
- In the final summary, report separately:
  1. Code changes made
  2. Exact verification commands executed and their results
  3. Real-window inspection observations (theme, window size, verified flows)
