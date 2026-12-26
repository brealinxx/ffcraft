# FFCraft

[中文](README.zh-CN.md) · [Download](https://github.com/brealinxx/ffcraft/releases/latest) · [Changelog](CHANGELOG.md)

A cross-platform Rust and GPUI Kit desktop application for compressing and converting video, audio, and images without writing FFmpeg commands.

## Features

### Workflows & Encoding
- **Separate workflows & presets**: Dedicated **Media**, **Audio**, and **Images** queues with independent per-file settings, directory-scoped shared folder settings, curated HandBrake-style built-in presets, and a custom preset manager supporting custom names, notes, renaming, updating, and deletion.
- **Live preview & 5s test clip**: Selecting a video or image expands a live preview stage at the top of the work column (collapsible or enlargeable to a Theater modal) backed by the same `libff` filter graph as transcoding—featuring a draggable Before/After split slider, dual-handle visual trim timeline, one-click `cropdetect` auto black-bar cropping, lightweight mute playback, and a 5-second test-encode clip with system playback and full output size estimation.
- **Video**: MP4, MKV, MOV, AVI, WebM, and animated GIF; software H.264/H.265/VP9/AV1 plus GPU hardware acceleration (NVENC / AMF / MediaFoundation with automatic software fallback); encoder speed preset, tune, profile, 10-bit depth, extra options, CRF or target file size (MiB or % of source) with bounded bitrate correction and software H.264/VP9 two-pass encoding; max width/height, constant or peak frame rate, pixel crop/rotate/flip, deinterlace/denoise/sharpen (including CAS)/deband/EQ color filters, trimming, stream copy, Web `faststart`, embedded subtitle passthrough, and metadata stripping.
- **Audio**: Extract or convert from audio files and video tracks to M4A, MP3, AAC, OGG, WAV, or FLAC with multi-track selection, AAC/Opus/MP3/AC3/EAC3/FLAC encoders, channel mixdown (source/stereo/mono/5.1), sample-rate control, dB gain, and EBU R128 loudness normalization.
- **Images**: JPEG, PNG (independent lossless compression level), and WebP with optional KiB target size limits and opt-in resizing.

### Queue, Batch Execution & Output Safety
- **Drag & drop + folder import**: Drop files or folders directly onto the workspace (including appending during an active import). Reuses an LRU cache of up to 512 recent media probes.
- **Queue tools**: Search by path, filter failed items, sort by import order, name, size, or extension, double-click to rename source files (preserving extensions), and play originals directly from thumbnails.
- **Concurrent batches & cancellation**: Submit selected files or retry failed rows while other batches are running. Parameters are frozen per submission, outputs are reserved up front, and Cancel cleanly stops active and queued runs.
- **Atomic output protection**: Encodes to a unique temporary file in the destination folder, verifies the result via `libff`, and commits without clobbering existing files or queue inputs.

### Interface & Precision Studio Design
- **Responsive three-column layout**: Collapsible 62 DIP workflow icon rail (expandable to ≥128 DIP), 348 DIP micro-card parameter inspector, and flexible work column (Live preview, Input files, Output settings, Command preview) with draggable column dividers above 1180 DIP and single-column fallback on narrower windows.
- **Precision Studio UI**: Clean, high-contrast dark and light themes built on upstream GPUI Kit with crisp neutral slate surfaces, restrained `7 / 8 / 10 DIP` geometry, docked non-overlapping toolbars, and live footer MCP + GPU status badges.
- **Interactive controls**: Parameter inspector with preset picker and categorized tabs (**Main / Pic / Flt / Vid / Aud** with change indicators); queue batch controls (select all/none, clear completed) and viewport-adaptive height; draggable multi-row segmented controls; right-click gray parameter labels for quick help; right-click file rows to expand Media Details; always-visible expandable/copyable Command preview; start review dialog, batch result summary, and optional system notifications.
- **Customization & logs**: Light/dark/system themes, installed font selection, 80–125% UI scale, bilingual UI (English / 中文), and 7-day Standard/Detailed activity logs.

## Command Line (`ffc`)

The portable Windows package includes `ffc.exe` and the compatible `ffcraft-cli.exe`, sharing the same `core` and `libff` engine as the desktop app. Open **Settings → Command line (CLI)** and choose **Add CLI to user PATH** to use `ffc convert` for single files or `ffc plan` / `ffc run` for versioned JSON batches. See [docs/CLI.md](docs/CLI.md).

## `libff` Native Engine

Import probing, thumbnails, transcoding, and output verification run in-process against FFmpeg Libraries via `crates/libff`. The Windows portable package bundles the required DLLs (built from FFmpeg 9.1 source with GPL encoders including x264 and x265). See [Architecture](docs/LIBFF_ARCHITECTURE.md) and [Dependencies & Distribution](docs/LIBFF_DEPENDENCIES.md).

## Development & Build

Requires Rust 1.99.0 (pinned in `rust-toolchain.toml`) and GPUI Kit 0.7.1.

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo test --workspace --release --locked
cargo build -p ffcraft-desktop --release --locked
```

- **Windows portable build**: `pwsh -File scripts/rust/build-windows.ps1` (updates the portable directory and ZIP in `TestResults/libff-current` and prints package sizes).
- **Environment diagnostics**: `scripts/rust/doctor.py`.
- More details: [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) · [docs/RUST_WINDOWS_TRIAL.md](docs/RUST_WINDOWS_TRIAL.md).

## License

Licensed under the **GNU General Public License v3.0 or later (GPL-3.0-or-later)** — see [LICENSE](LICENSE).

Optional commercial companion modules (such as the standalone `ffcraft-mcp` MCP Server in FFCraft Pro) are distributed separately as independent processes communicating strictly over FFCraft's documented CLI JSON protocol (`ffc exec` / `ffc --json`).
