//! Cross-platform host bridge contract for native UI shells (macOS / iOS SwiftUI & UIKit,
//! Linux, Android) sharing FFCraft's Rust `core` + `libff` media engine.
//!
//! Design goals:
//! - **Zero UI coupling**: pure safe Rust (`unsafe_code = forbid`), independent of GPUI.
//! - **FFI / UniFFI ready**: versioned, `serde`-serializable command/response/event envelope
//!   paired with a thread-safe `PlatformEngineHandle` (`Send + Sync`) and cooperative job
//!   cancellation so a thin C-ABI or UniFFI wrapper crate can expose every capability to
//!   Swift (`AsyncStream` / `@Observable`) or Kotlin (`Flow`) without duplicating media logic.
//! - **Unified Precision Studio design tokens**: exports canonical semantic surface roles
//!   ([`SurfaceRole`]), color palette, and radius tokens ([`UiDesignSpec`]) shared across
//!   Windows/Linux GPUI and future native Apple SwiftUI/UIKit shells — keeping content and
//!   dialogs calm everywhere while letting macOS/iOS opt into native `.glassEffect()` only
//!   on eligible navigation/floating overlay slots.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use serde::{Deserialize, Serialize};

use crate::{
    AspectFitMode, Cancellation, ComposeFileResult, Event, Format, Goal, MediaInfo, Mode, Outcome,
    OutputOptions, Preset, Request, Settings, SilenceAnalysisResult, SplitMode, SplitPartResult,
    StreamSummary, analyze_audio_preview, builtin_presets, concat_files, contact_sheet,
    detect_crop, detect_silence, execute::OutputReservations, execute_native, extract_frames,
    extract_subtitle, image_audio_to_video, images_to_video, inspect_mcp_overview, libff,
    parse_timestamp, plan, probe_native, render_preview_pair, reverse_media, split_media,
    stack_videos, trim_segments,
};

/// Semantic version of the cross-platform bridge JSON/FFI protocol.
pub const BRIDGE_API_VERSION: u32 = 1;

fn default_media_settings() -> Settings {
    Settings::new(Mode::Media)
}

fn default_boxed_media_settings() -> Box<Settings> {
    Box::new(Settings::new(Mode::Media))
}

/// Host operating system target consuming the shared Rust media core.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformKind {
    Windows,
    MacOs,
    IOs,
    Linux,
    Android,
}

impl PlatformKind {
    pub const fn current() -> Self {
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(target_os = "macos")]
        {
            Self::MacOs
        }
        #[cfg(target_os = "ios")]
        {
            Self::IOs
        }
        #[cfg(target_os = "android")]
        {
            Self::Android
        }
        #[cfg(not(any(
            target_os = "windows",
            target_os = "macos",
            target_os = "ios",
            target_os = "android"
        )))]
        {
            Self::Linux
        }
    }
}

/// Semantic UI surface role shared across Windows/Linux GPUI and native Apple SwiftUI/UIKit.
/// Enforces a unified Precision Studio design language across platforms: content surfaces and
/// dialogs stay calm and high-contrast everywhere, while Apple native shells may selectively
/// apply OS-native `.glassEffect()` / `UIGlassEffect` only to navigation chrome or lightweight
/// floating overlays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceRole {
    /// Outer workspace backdrop (`#181a1f` dark / `#edf0f5` light).
    WorkspaceCanvas,
    /// Primary navigation rail, title bar, and bottom status dock.
    /// Eligible for native `.glassEffect(.regular)` on macOS 26 / iOS 26 if desired.
    NavigationChrome,
    /// Calm, high-legibility content containers (parameters, file queue, media preview).
    /// Must remain clean and high-contrast on every platform (never distorted glass).
    ContentSurface,
    /// Modal sheets, settings, MCP status, and detail inspectors.
    /// High-contrast opaque/clean material so dense paths and forms stay effortless to read.
    ModalDialog,
    /// Lightweight controls genuinely floating over full-bleed media (e.g. theater HUD).
    /// Eligible for native `.glassEffect(.regular.interactive())` on Apple platforms.
    FloatingControl,
    /// Compact capsule indicators reserved for live status badges (MCP, GPU, size delta).
    StatusBadge,
}

/// Shared dark/light Precision Studio neutral & semantic hex palette.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudioPalette {
    pub canvas_dark: String,
    pub chrome_dark: String,
    pub surface_dark: String,
    pub primary_dark: String,
    pub canvas_light: String,
    pub chrome_light: String,
    pub surface_light: String,
    pub primary_light: String,
}

/// Cross-platform surface token entry for a single [`SurfaceRole`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfaceToken {
    pub role: SurfaceRole,
    pub corner_radius_pt: f32,
    pub apple_native_glass_eligible: bool,
    pub apple_swiftui_equivalent: String,
    pub apple_uikit_equivalent: String,
}

/// Unified Precision Studio design specification shared by all platform UI shells.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiDesignSpec {
    pub api_version: u32,
    pub design_system: String,
    pub wide_breakpoint_pt: f32,
    pub control_radius_pt: f32,
    pub track_radius_pt: f32,
    pub panel_radius_pt: f32,
    pub palette: StudioPalette,
    pub surfaces: Vec<SurfaceToken>,
}

impl UiDesignSpec {
    pub fn canonical() -> Self {
        Self {
            api_version: BRIDGE_API_VERSION,
            design_system: "precision_studio".into(),
            wide_breakpoint_pt: 1180.0,
            control_radius_pt: 7.0,
            track_radius_pt: 8.0,
            panel_radius_pt: 10.0,
            palette: StudioPalette {
                canvas_dark: "#181a1f".into(),
                chrome_dark: "#1f2229".into(),
                surface_dark: "#22262e".into(),
                primary_dark: "#2b6fe8".into(),
                canvas_light: "#edf0f5".into(),
                chrome_light: "#f5f7fa".into(),
                surface_light: "#ffffff".into(),
                primary_light: "#1d63d0".into(),
            },
            surfaces: vec![
                SurfaceToken {
                    role: SurfaceRole::WorkspaceCanvas,
                    corner_radius_pt: 0.0,
                    apple_native_glass_eligible: false,
                    apple_swiftui_equivalent: "Color(.windowBackgroundColor)".into(),
                    apple_uikit_equivalent: "UIColor.systemGroupedBackground".into(),
                },
                SurfaceToken {
                    role: SurfaceRole::NavigationChrome,
                    corner_radius_pt: 10.0,
                    apple_native_glass_eligible: true,
                    apple_swiftui_equivalent: "NavigationSplitView sidebar / optional .glassEffect(.regular)".into(),
                    apple_uikit_equivalent: "UISplitViewController sidebar / optional UIGlassEffect(style: .regular)".into(),
                },
                SurfaceToken {
                    role: SurfaceRole::ContentSurface,
                    corner_radius_pt: 10.0,
                    apple_native_glass_eligible: false,
                    apple_swiftui_equivalent: "Color(.controlBackgroundColor) with 1pt subtle separator".into(),
                    apple_uikit_equivalent: "UIColor.secondarySystemGroupedBackground".into(),
                },
                SurfaceToken {
                    role: SurfaceRole::ModalDialog,
                    corner_radius_pt: 10.0,
                    apple_native_glass_eligible: false,
                    apple_swiftui_equivalent: ".sheet with clean opaque/thick material for high text contrast".into(),
                    apple_uikit_equivalent: "UISheetPresentationController with clean high-contrast background".into(),
                },
                SurfaceToken {
                    role: SurfaceRole::FloatingControl,
                    corner_radius_pt: 8.0,
                    apple_native_glass_eligible: true,
                    apple_swiftui_equivalent: ".glassEffect(.regular.interactive(), in: .capsule) over full-bleed media only".into(),
                    apple_uikit_equivalent: "UIGlassEffect(style: .regular) with isInteractive = true".into(),
                },
                SurfaceToken {
                    role: SurfaceRole::StatusBadge,
                    corner_radius_pt: 999.0,
                    apple_native_glass_eligible: false,
                    apple_swiftui_equivalent: "Capsule() with semantic dot + 1pt hairline border".into(),
                    apple_uikit_equivalent: "UIButton.Configuration.bordered() with capsule cornerStyle".into(),
                },
            ],
        }
    }
}

/// Hardware acceleration descriptor returned to native UI shells.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeHardwareDevice {
    pub id: String,
    pub name: String,
    pub available: bool,
}

/// Engine capability report for host UI feature discovery.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeCapabilities {
    pub api_version: u32,
    pub engine_version: String,
    pub platform: PlatformKind,
    pub hardware_devices: Vec<BridgeHardwareDevice>,
    pub has_hardware_encoder: bool,
    pub supports_videotoolbox: bool,
    pub supports_live_preview: bool,
    pub supports_mcp_presence: bool,
}

/// Serializable transcode request matching [`crate::Request`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BridgeRequest {
    pub id: u64,
    pub input: String,
    #[serde(default = "default_media_settings")]
    pub settings: Settings,
}

impl From<BridgeRequest> for Request {
    fn from(req: BridgeRequest) -> Self {
        Self {
            id: req.id,
            input: PathBuf::from(req.input),
            settings: req.settings,
        }
    }
}

/// Serializable output options matching [`crate::OutputOptions`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BridgeOutputOptions {
    #[serde(default)]
    pub directory: Option<String>,
    #[serde(default = "default_output_pattern")]
    pub pattern: String,
}

fn default_output_pattern() -> String {
    OutputOptions::default().pattern
}

impl Default for BridgeOutputOptions {
    fn default() -> Self {
        Self {
            directory: None,
            pattern: default_output_pattern(),
        }
    }
}

impl From<BridgeOutputOptions> for OutputOptions {
    fn from(opts: BridgeOutputOptions) -> Self {
        Self {
            directory: opts
                .directory
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from),
            pattern: opts.pattern,
        }
    }
}

/// Serializable stream summary for Swift/Kotlin media inspectors.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeStreamSummary {
    pub index: usize,
    pub codec: String,
    pub language: String,
    pub title: String,
    pub channels: u16,
}

impl From<StreamSummary> for BridgeStreamSummary {
    fn from(s: StreamSummary) -> Self {
        Self {
            index: s.index,
            codec: s.codec,
            language: s.language.unwrap_or_default(),
            title: s.title.unwrap_or_default(),
            channels: s.channels,
        }
    }
}

/// Serializable media probe result matching [`crate::MediaInfo`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BridgeMediaInfo {
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_video: bool,
    pub has_audio: bool,
    pub bytes: u64,
    pub video_codec: String,
    pub audio_codec: String,
    pub audio_kbps: u32,
    pub audio_tracks: Vec<BridgeStreamSummary>,
    pub subtitle_tracks: Vec<BridgeStreamSummary>,
    pub chapter_count: usize,
}

impl From<MediaInfo> for BridgeMediaInfo {
    fn from(info: MediaInfo) -> Self {
        Self {
            duration: info.duration,
            width: info.width,
            height: info.height,
            fps: info.fps,
            has_video: info.has_video,
            has_audio: info.has_audio,
            bytes: info.bytes,
            video_codec: info.video_codec,
            audio_codec: info.audio_codec,
            audio_kbps: info.audio_kbps,
            audio_tracks: info.audio_tracks.into_iter().map(Into::into).collect(),
            subtitle_tracks: info.subtitle_tracks.into_iter().map(Into::into).collect(),
            chapter_count: info.chapter_count,
        }
    }
}

/// Dry-run plan entry returned by [`BridgeCommand::PlanBatch`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgePlanEntry {
    pub id: u64,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Serializable execution outcome matching [`crate::Outcome`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum BridgeOutcome {
    Completed {
        output: String,
        bytes: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        warning: Option<String>,
    },
    Failed {
        message: String,
    },
    Cancelled,
}

impl From<Outcome> for BridgeOutcome {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Completed {
                output,
                bytes,
                warning,
            } => Self::Completed {
                output: output.display().to_string(),
                bytes,
                warning,
            },
            Outcome::Failed(message) => Self::Failed { message },
            Outcome::Cancelled => Self::Cancelled,
        }
    }
}

/// Streaming lifecycle event delivered to native UI shells during batch execution.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum BridgeEvent {
    JobStarted {
        job_id: u64,
        total_items: usize,
    },
    ItemStarted {
        job_id: u64,
        item_id: u64,
    },
    ItemProgress {
        job_id: u64,
        item_id: u64,
        progress: f64,
    },
    ItemFinished {
        job_id: u64,
        item_id: u64,
        outcome: BridgeOutcome,
    },
    JobFinished {
        job_id: u64,
    },
}

/// Native preview pixel buffer ready for direct `CGImage` / `UIImage` / `NSImage` construction.
#[derive(Clone, Debug)]
pub struct BridgePreviewPair {
    pub width: u32,
    pub height: u32,
    pub before_bgra: Vec<u8>,
    pub after_bgra: Vec<u8>,
    pub timestamp: f64,
    pub source_width: u32,
    pub source_height: u32,
}

/// Analysis mode for [`BridgeCommand::AnalyzeMedia`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BridgeAnalysisKind {
    AutoCrop {
        #[serde(default)]
        timestamp: f64,
    },
    Waveform {
        #[serde(default = "default_boxed_media_settings")]
        settings: Box<Settings>,
        #[serde(default = "default_waveform_bins")]
        bins: usize,
    },
    Silence {
        #[serde(default = "default_silence_threshold_db")]
        threshold_db: f32,
        #[serde(default = "default_silence_min_duration")]
        min_duration: f64,
    },
}

fn default_waveform_bins() -> usize {
    120
}

fn default_silence_threshold_db() -> f32 {
    -35.0
}

fn default_silence_min_duration() -> f64 {
    0.5
}

/// Structured multi-input / composition actions matching `crates/core/src/compose.rs`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum BridgeComposeAction {
    Concat {
        inputs: Vec<String>,
        output: String,
        #[serde(default = "default_boxed_media_settings")]
        settings: Box<Settings>,
    },
    Split {
        input: String,
        output_dir: String,
        #[serde(default)]
        segment_seconds: Option<f64>,
        #[serde(default)]
        max_mib: Option<f64>,
        #[serde(default = "default_boxed_media_settings")]
        settings: Box<Settings>,
    },
    TrimSegments {
        input: String,
        output: String,
        /// Each tuple is `(start, end)` accepting numeric seconds or spoken timestamps (`"1:30"`, `"2分30秒"`).
        segments: Vec<(String, String)>,
        /// When `true`, deletes the given ranges and keeps everything else.
        #[serde(default)]
        remove: bool,
        #[serde(default)]
        crf: Option<u8>,
    },
    Reverse {
        input: String,
        output: String,
        #[serde(default)]
        crf: Option<u8>,
    },
    StackVideos {
        first: String,
        second: String,
        output: String,
        #[serde(default)]
        vertical: bool,
        #[serde(default)]
        crf: Option<u8>,
    },
    ExtractFrames {
        input: String,
        output_dir: String,
        #[serde(default = "default_interval")]
        interval_seconds: f64,
        #[serde(default = "default_max_frames")]
        max_frames: u32,
    },
    ContactSheet {
        input: String,
        output: String,
        #[serde(default = "default_grid")]
        columns: u32,
        #[serde(default = "default_grid")]
        rows: u32,
        #[serde(default = "default_tile_width")]
        tile_width: u32,
    },
    ImageAudioToVideo {
        image: String,
        audio: String,
        output: String,
        #[serde(default)]
        crf: Option<u8>,
    },
    ImagesToVideo {
        images: Vec<String>,
        output: String,
        #[serde(default)]
        audio: Option<String>,
        #[serde(default = "default_seconds_per_image")]
        seconds_per_image: f64,
        #[serde(default = "default_slideshow_fps")]
        fps: u32,
        #[serde(default)]
        crf: Option<u8>,
    },
    ExtractSubtitle {
        input: String,
        output: String,
        #[serde(default)]
        stream_index: usize,
    },
}

fn default_interval() -> f64 {
    1.0
}

fn default_max_frames() -> u32 {
    12
}

fn default_grid() -> u32 {
    3
}

fn default_tile_width() -> u32 {
    480
}

fn default_seconds_per_image() -> f64 {
    3.0
}

fn default_slideshow_fps() -> u32 {
    30
}

/// Top-level command dispatched across the C-ABI / JSON bridge boundary.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum BridgeCommand {
    GetCapabilities,
    #[serde(alias = "get_glass_design_spec")]
    GetDesignSpec,
    ListPresets {
        #[serde(default)]
        mode: Option<Mode>,
    },
    ProbeMedia {
        path: String,
    },
    PlanBatch {
        requests: Vec<BridgeRequest>,
        #[serde(default)]
        options: BridgeOutputOptions,
    },
    AnalyzeMedia {
        path: String,
        analysis: BridgeAnalysisKind,
    },
    ComposeMedia {
        compose: BridgeComposeAction,
    },
    CancelJob {
        job_id: u64,
    },
    InspectMcpStatus,
}

/// Uniform JSON response envelope returned to native host clients.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BridgeResponse {
    pub api_version: u32,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl BridgeResponse {
    pub fn ok<T: Serialize>(value: T) -> Self {
        match serde_json::to_value(value) {
            Ok(data) => Self {
                api_version: BRIDGE_API_VERSION,
                ok: true,
                data: Some(data),
                error: None,
            },
            Err(err) => Self::err(format!("Failed to serialize bridge payload: {err}")),
        }
    }

    pub fn err(message: impl Into<String>) -> Self {
        Self {
            api_version: BRIDGE_API_VERSION,
            ok: false,
            data: None,
            error: Some(message.into()),
        }
    }
}

/// Thread-safe stateful host handle wrapping `libff::Engine` for macOS / iOS / Android / CLI FFI.
pub struct PlatformEngineHandle {
    engine: libff::Engine,
    reservations: OutputReservations,
    jobs: Arc<Mutex<HashMap<u64, Cancellation>>>,
}

impl PlatformEngineHandle {
    /// Initializes a native in-process `libff::Engine` ready for cross-platform host calls.
    pub fn new() -> crate::Result<Self> {
        let engine = libff::Engine::new(libff::EngineConfig::default())
            .map_err(|err| format!("Failed to initialize libff engine: {err}"))?;
        Ok(Self::with_engine(engine))
    }

    /// Wraps an already-initialized `libff::Engine`.
    pub fn with_engine(engine: libff::Engine) -> Self {
        Self {
            engine,
            reservations: OutputReservations::default(),
            jobs: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Borrow the underlying `libff::Engine` directly for in-process Rust callers.
    pub fn engine(&self) -> &libff::Engine {
        &self.engine
    }

    /// Inspect runtime capabilities, detected GPU encoders (including Apple VideoToolbox),
    /// and platform host metadata.
    pub fn capabilities(&self) -> BridgeCapabilities {
        let hw = &self.engine.runtime().hardware;
        let mut supports_videotoolbox = false;
        let mut has_hardware_encoder = false;
        let hardware_devices = hw
            .devices
            .iter()
            .map(|dev| {
                let id = match dev.acceleration {
                    libff::HardwareAcceleration::Auto => "auto",
                    libff::HardwareAcceleration::Software => "software",
                    libff::HardwareAcceleration::Nvenc => "nvenc",
                    libff::HardwareAcceleration::Amf => "amf",
                    libff::HardwareAcceleration::MediaFoundation => "media_foundation",
                    libff::HardwareAcceleration::D3d11va => "d3d11va",
                    libff::HardwareAcceleration::Dxva2 => "dxva2",
                    libff::HardwareAcceleration::Vaapi => "vaapi",
                    libff::HardwareAcceleration::VideoToolbox => "videotoolbox",
                };
                if dev.available && dev.acceleration != libff::HardwareAcceleration::Software {
                    has_hardware_encoder = true;
                }
                if dev.available && dev.acceleration == libff::HardwareAcceleration::VideoToolbox {
                    supports_videotoolbox = true;
                }
                BridgeHardwareDevice {
                    id: id.into(),
                    name: dev.name.clone(),
                    available: dev.available,
                }
            })
            .collect();
        BridgeCapabilities {
            api_version: BRIDGE_API_VERSION,
            engine_version: env!("CARGO_PKG_VERSION").to_owned(),
            platform: PlatformKind::current(),
            hardware_devices,
            has_hardware_encoder,
            supports_videotoolbox,
            supports_live_preview: true,
            supports_mcp_presence: true,
        }
    }

    /// Dispatches a JSON-encoded [`BridgeCommand`] and returns a JSON-encoded [`BridgeResponse`].
    /// Designed for thin C-ABI / Swift / Kotlin FFI bridges with zero marshalling boilerplate.
    pub fn dispatch_json(&self, command_json: &str) -> String {
        let response = match serde_json::from_str::<BridgeCommand>(command_json) {
            Ok(cmd) => self.dispatch(cmd),
            Err(err) => BridgeResponse::err(format!("Invalid bridge command JSON: {err}")),
        };
        serde_json::to_string(&response).unwrap_or_else(|err| {
            format!(
                "{{\"api_version\":{BRIDGE_API_VERSION},\"ok\":false,\"error\":\"{}\"}}",
                err.to_string().replace('"', "\\\"")
            )
        })
    }

    /// Dispatches a strongly-typed [`BridgeCommand`].
    pub fn dispatch(&self, command: BridgeCommand) -> BridgeResponse {
        match command {
            BridgeCommand::GetCapabilities => BridgeResponse::ok(self.capabilities()),
            BridgeCommand::GetDesignSpec => BridgeResponse::ok(UiDesignSpec::canonical()),
            BridgeCommand::ListPresets { mode } => {
                let presets: Vec<Preset> = match mode {
                    Some(m) => builtin_presets(m),
                    None => [Mode::Media, Mode::Audio, Mode::Image, Mode::Pdf]
                        .into_iter()
                        .flat_map(builtin_presets)
                        .collect(),
                };
                BridgeResponse::ok(presets)
            }
            BridgeCommand::ProbeMedia { path } => {
                let cancel = Cancellation::default();
                match probe_native(&self.engine, Path::new(&path), &cancel) {
                    Ok(info) => BridgeResponse::ok(BridgeMediaInfo::from(info)),
                    Err(err) => BridgeResponse::err(err),
                }
            }
            BridgeCommand::PlanBatch { requests, options } => {
                let reqs: Vec<Request> = requests.into_iter().map(Into::into).collect();
                let protected: Vec<PathBuf> = reqs.iter().map(|r| r.input.clone()).collect();
                let opts = OutputOptions::from(options);
                let cancel = Cancellation::default();
                let planned = plan(reqs, &protected, &opts, &cancel);
                let entries: Vec<BridgePlanEntry> = planned
                    .entries
                    .into_iter()
                    .map(|(id, res)| match res {
                        Ok(item) => BridgePlanEntry {
                            id,
                            ok: true,
                            output: Some(item.output.display().to_string()),
                            error: None,
                        },
                        Err(err) => BridgePlanEntry {
                            id,
                            ok: false,
                            output: None,
                            error: Some(err),
                        },
                    })
                    .collect();
                BridgeResponse::ok(entries)
            }
            BridgeCommand::AnalyzeMedia { path, analysis } => self.run_analysis(&path, analysis),
            BridgeCommand::ComposeMedia { compose } => self.run_compose(compose),
            BridgeCommand::CancelJob { job_id } => {
                let cancelled = self.cancel_job(job_id);
                BridgeResponse::ok(serde_json::json!({
                    "job_id": job_id,
                    "cancelled": cancelled,
                }))
            }
            BridgeCommand::InspectMcpStatus => {
                let overview = inspect_mcp_overview(true);
                BridgeResponse::ok(overview)
            }
        }
    }

    /// Renders a live Before/After BGRA pixel pair directly in memory for native `CGImage` /
    /// `UIImage` / `NSImage` display without writing temporary image files.
    pub fn render_preview_pair(
        &self,
        path: &Path,
        timestamp: f64,
        max_edge: u32,
        settings: &Settings,
    ) -> crate::Result<BridgePreviewPair> {
        let cancel = Cancellation::default();
        let pair = render_preview_pair(
            &self.engine,
            path,
            timestamp,
            settings,
            max_edge,
            &cancel.libff_token(),
        )?;
        Ok(BridgePreviewPair {
            width: pair.filtered.width,
            height: pair.filtered.height,
            before_bgra: pair.raw.bgra,
            after_bgra: pair.filtered.bgra,
            timestamp: pair.filtered.timestamp_seconds,
            source_width: pair.raw.source_width,
            source_height: pair.raw.source_height,
        })
    }

    /// Executes a batch transcode job with cooperative cancellation and streaming [`BridgeEvent`]
    /// callbacks suitable for bridging into Swift `AsyncStream<BridgeEvent>` or Kotlin `Flow`.
    pub fn run_batch(
        &self,
        job_id: u64,
        requests: Vec<BridgeRequest>,
        options: BridgeOutputOptions,
        mut on_event: impl FnMut(BridgeEvent),
    ) -> crate::Result<()> {
        let cancel = Cancellation::default();
        {
            let mut guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
            if guard.contains_key(&job_id) {
                return Err(format!("Job {job_id} is already running"));
            }
            guard.insert(job_id, cancel.clone());
        }

        let _cleanup = JobGuard {
            jobs: self.jobs.clone(),
            job_id,
        };

        let reqs: Vec<Request> = requests.into_iter().map(Into::into).collect();
        let total_items = reqs.len();
        let protected: Vec<PathBuf> = reqs.iter().map(|r| r.input.clone()).collect();
        let opts = OutputOptions::from(options);
        let mut planned = plan(reqs, &protected, &opts, &cancel);
        let _reserved = self.reservations.reserve(&mut planned);

        on_event(BridgeEvent::JobStarted {
            job_id,
            total_items,
        });
        execute_native(planned, &self.engine, &cancel, |event| match event {
            Event::Started(item_id) => on_event(BridgeEvent::ItemStarted { job_id, item_id }),
            Event::Progress(item_id, progress) => on_event(BridgeEvent::ItemProgress {
                job_id,
                item_id,
                progress,
            }),
            Event::Finished(item_id, outcome) => on_event(BridgeEvent::ItemFinished {
                job_id,
                item_id,
                outcome: outcome.into(),
            }),
        });
        on_event(BridgeEvent::JobFinished { job_id });
        Ok(())
    }

    /// Requests cooperative cancellation of a running batch job by ID.
    pub fn cancel_job(&self, job_id: u64) -> bool {
        let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cancel) = guard.get(&job_id) {
            cancel.cancel();
            true
        } else {
            false
        }
    }

    /// Cancels all active jobs (e.g. on application termination / iOS background suspension).
    pub fn cancel_all(&self) {
        let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        for cancel in guard.values() {
            cancel.cancel();
        }
    }

    /// Returns IDs of currently active jobs.
    pub fn active_jobs(&self) -> Vec<u64> {
        let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        guard.keys().copied().collect()
    }

    fn run_analysis(&self, path: &str, analysis: BridgeAnalysisKind) -> BridgeResponse {
        let cancel = Cancellation::default();
        let tok = cancel.libff_token();
        let input = Path::new(path);
        match analysis {
            BridgeAnalysisKind::AutoCrop { timestamp } => {
                match detect_crop(&self.engine, input, timestamp, &tok) {
                    Ok(crop) => BridgeResponse::ok(crop),
                    Err(err) => BridgeResponse::err(err),
                }
            }
            BridgeAnalysisKind::Waveform { settings, bins } => {
                match analyze_audio_preview(&self.engine, input, &settings, bins, &tok) {
                    Ok(report) => BridgeResponse::ok(serde_json::json!({
                        "duration": report.duration_seconds,
                        "before_peaks": report.raw_peaks,
                        "after_peaks": report.filtered_peaks,
                        "before_rms_db": report.raw_rms_db,
                        "after_rms_db": report.filtered_rms_db,
                        "clipped": report.clipped,
                    })),
                    Err(err) => BridgeResponse::err(err),
                }
            }
            BridgeAnalysisKind::Silence {
                threshold_db,
                min_duration,
            } => match detect_silence(&self.engine, input, threshold_db, min_duration, &cancel) {
                Ok(report) => BridgeResponse::ok(SilenceAnalysisSummary::from(report)),
                Err(err) => BridgeResponse::err(err),
            },
        }
    }

    fn run_compose(&self, compose: BridgeComposeAction) -> BridgeResponse {
        let cancel = Cancellation::default();
        let settings_with_crf = |crf: Option<u8>, output: &Path| {
            let mut s = Settings::new(Mode::Media);
            if let Some(ext) = output.extension().and_then(|e| e.to_str()) {
                match ext.to_ascii_lowercase().as_str() {
                    "mkv" => s.format = Format::Mkv,
                    "mov" => s.format = Format::Mov,
                    "webm" => s.format = Format::Webm,
                    _ => {}
                }
            }
            if let Some(q) = crf {
                s.goal = Goal::Quality(q);
            }
            s
        };
        match compose {
            BridgeComposeAction::Concat {
                inputs,
                output,
                settings,
            } => {
                let paths: Vec<PathBuf> = inputs.into_iter().map(PathBuf::from).collect();
                match concat_files(
                    &self.engine,
                    &paths,
                    Path::new(&output),
                    &settings,
                    None,
                    None,
                    None,
                    &cancel,
                ) {
                    Ok(res) => BridgeResponse::ok(ComposeSummary::from(res)),
                    Err(err) => BridgeResponse::err(err),
                }
            }
            BridgeComposeAction::Split {
                input,
                output_dir,
                segment_seconds,
                max_mib,
                settings,
            } => {
                let mode = if let Some(mib) = max_mib {
                    SplitMode::MaxMib(mib)
                } else {
                    SplitMode::SegmentSeconds(segment_seconds.unwrap_or(60.0))
                };
                match split_media(
                    &self.engine,
                    Path::new(&input),
                    Path::new(&output_dir),
                    None,
                    mode,
                    &settings,
                    &cancel,
                ) {
                    Ok(list) => {
                        let out: Vec<SplitSummary> = list.into_iter().map(Into::into).collect();
                        BridgeResponse::ok(out)
                    }
                    Err(err) => BridgeResponse::err(err),
                }
            }
            BridgeComposeAction::TrimSegments {
                input,
                output,
                segments,
                remove,
                crf,
            } => {
                let mut parsed = Vec::with_capacity(segments.len());
                for (s, e) in segments {
                    match (parse_timestamp(&s), parse_timestamp(&e)) {
                        (Ok(sv), Ok(ev)) => parsed.push((sv, ev)),
                        (Err(err), _) | (_, Err(err)) => return BridgeResponse::err(err),
                    }
                }
                let out_path = Path::new(&output);
                let settings = settings_with_crf(crf, out_path);
                let (keep, drop_ranges) = if remove {
                    (Vec::new(), parsed)
                } else {
                    (parsed, Vec::new())
                };
                match trim_segments(
                    &self.engine,
                    Path::new(&input),
                    out_path,
                    keep,
                    drop_ranges,
                    &settings,
                    &cancel,
                ) {
                    Ok(res) => BridgeResponse::ok(ComposeSummary::from(res)),
                    Err(err) => BridgeResponse::err(err),
                }
            }
            BridgeComposeAction::Reverse { input, output, crf } => {
                let out_path = Path::new(&output);
                let settings = settings_with_crf(crf, out_path);
                match reverse_media(
                    &self.engine,
                    Path::new(&input),
                    out_path,
                    &settings,
                    60.0,
                    &cancel,
                ) {
                    Ok(res) => BridgeResponse::ok(ComposeSummary::from(res)),
                    Err(err) => BridgeResponse::err(err),
                }
            }
            BridgeComposeAction::StackVideos {
                first,
                second,
                output,
                vertical,
                crf,
            } => {
                let out_path = Path::new(&output);
                let settings = settings_with_crf(crf, out_path);
                let dir = if vertical {
                    libff::StackDirection::Vertical
                } else {
                    libff::StackDirection::Horizontal
                };
                match stack_videos(
                    &self.engine,
                    Path::new(&first),
                    Path::new(&second),
                    out_path,
                    dir,
                    None,
                    None,
                    libff::StackAudioSource::First,
                    &settings,
                    &cancel,
                ) {
                    Ok(res) => BridgeResponse::ok(ComposeSummary::from(res)),
                    Err(err) => BridgeResponse::err(err),
                }
            }
            BridgeComposeAction::ExtractFrames {
                input,
                output_dir,
                interval_seconds,
                max_frames,
            } => match extract_frames(
                &self.engine,
                Path::new(&input),
                Path::new(&output_dir),
                Format::Jpeg,
                90,
                None,
                None,
                Vec::new(),
                Some(interval_seconds),
                Some(max_frames),
                None,
                &cancel,
            ) {
                Ok(frames) => BridgeResponse::ok(frames),
                Err(err) => BridgeResponse::err(err),
            },
            BridgeComposeAction::ContactSheet {
                input,
                output,
                columns,
                rows,
                tile_width,
            } => {
                let out_path = Path::new(&output);
                let fmt = match out_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase)
                    .as_deref()
                {
                    Some("png") => Format::Png,
                    Some("webp") => Format::Webp,
                    _ => Format::Jpeg,
                };
                match contact_sheet(
                    &self.engine,
                    Path::new(&input),
                    out_path,
                    columns,
                    rows,
                    tile_width,
                    8,
                    fmt,
                    90,
                    &cancel,
                ) {
                    Ok(res) => BridgeResponse::ok(ComposeSummary::from(res)),
                    Err(err) => BridgeResponse::err(err),
                }
            }
            BridgeComposeAction::ImageAudioToVideo {
                image,
                audio,
                output,
                crf,
            } => {
                let out_path = Path::new(&output);
                let settings = settings_with_crf(crf, out_path);
                match image_audio_to_video(
                    &self.engine,
                    Path::new(&image),
                    Path::new(&audio),
                    out_path,
                    &settings,
                    &cancel,
                ) {
                    Ok(res) => BridgeResponse::ok(ComposeSummary::from(res)),
                    Err(err) => BridgeResponse::err(err),
                }
            }
            BridgeComposeAction::ImagesToVideo {
                images,
                output,
                audio,
                seconds_per_image,
                fps,
                crf,
            } => {
                let out_path = Path::new(&output);
                let settings = settings_with_crf(crf, out_path);
                let paths: Vec<PathBuf> = images.into_iter().map(PathBuf::from).collect();
                let audio_path = audio.map(PathBuf::from);
                match images_to_video(
                    &self.engine,
                    &paths,
                    out_path,
                    &settings,
                    seconds_per_image,
                    0.4,
                    None,
                    None,
                    fps,
                    AspectFitMode::PadBlur,
                    audio_path,
                    0.0,
                    false,
                    &cancel,
                ) {
                    Ok(res) => BridgeResponse::ok(ComposeSummary::from(res)),
                    Err(err) => BridgeResponse::err(err),
                }
            }
            BridgeComposeAction::ExtractSubtitle {
                input,
                output,
                stream_index,
            } => {
                let out_path = Path::new(&output);
                let fmt = match out_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase)
                    .as_deref()
                {
                    Some("ass") | Some("ssa") => libff::ExtractSubtitleFormat::Ass,
                    Some("vtt") => libff::ExtractSubtitleFormat::Webvtt,
                    _ => libff::ExtractSubtitleFormat::Srt,
                };
                match extract_subtitle(
                    &self.engine,
                    Path::new(&input),
                    out_path,
                    stream_index,
                    fmt,
                    &cancel,
                ) {
                    Ok(res) => BridgeResponse::ok(ComposeSummary::from(res)),
                    Err(err) => BridgeResponse::err(err),
                }
            }
        }
    }
}

struct JobGuard {
    jobs: Arc<Mutex<HashMap<u64, Cancellation>>>,
    job_id: u64,
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        let mut guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(&self.job_id);
    }
}

#[derive(Serialize)]
struct ComposeSummary {
    output: String,
    bytes: u64,
    duration: f64,
}

impl From<ComposeFileResult> for ComposeSummary {
    fn from(r: ComposeFileResult) -> Self {
        Self {
            output: r.output.display().to_string(),
            bytes: r.bytes,
            duration: r.duration_seconds,
        }
    }
}

#[derive(Serialize)]
struct SplitSummary {
    index: usize,
    output: String,
    bytes: u64,
    start: f64,
    end: f64,
}

impl From<SplitPartResult> for SplitSummary {
    fn from(r: SplitPartResult) -> Self {
        Self {
            index: r.index,
            output: r.output.display().to_string(),
            bytes: r.bytes,
            start: r.start_seconds,
            end: r.end_seconds,
        }
    }
}

#[derive(Serialize)]
struct SilenceAnalysisSummary {
    duration: f64,
    threshold_db: f32,
    min_duration: f64,
    silences: Vec<serde_json::Value>,
    speech_segments: Vec<serde_json::Value>,
}

impl From<SilenceAnalysisResult> for SilenceAnalysisSummary {
    fn from(r: SilenceAnalysisResult) -> Self {
        Self {
            duration: r.duration_seconds,
            threshold_db: r.threshold_db,
            min_duration: r.min_silence_seconds,
            silences: r
                .silences
                .into_iter()
                .map(|s| {
                    serde_json::json!({
                        "start": s.start_seconds,
                        "end": s.end_seconds,
                        "duration": s.duration_seconds
                    })
                })
                .collect(),
            speech_segments: r
                .speech_segments
                .into_iter()
                .map(|(start, end)| {
                    serde_json::json!({
                        "start": start,
                        "end": end,
                        "duration": (end - start).max(0.0)
                    })
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_capabilities_presets_and_design_tokens_round_trip() {
        let handle = PlatformEngineHandle::new().expect("engine handle");

        let cap_json = handle.dispatch_json(r#"{"cmd":"get_capabilities"}"#);
        let cap_resp: BridgeResponse = serde_json::from_str(&cap_json).unwrap();
        assert!(cap_resp.ok);
        assert_eq!(cap_resp.api_version, BRIDGE_API_VERSION);
        let caps: BridgeCapabilities = serde_json::from_value(cap_resp.data.unwrap()).unwrap();
        assert!(caps.supports_live_preview);
        assert!(!caps.hardware_devices.is_empty());

        let spec_json = handle.dispatch_json(r#"{"cmd":"get_design_spec"}"#);
        let spec_resp: BridgeResponse = serde_json::from_str(&spec_json).unwrap();
        assert!(spec_resp.ok);
        let spec: UiDesignSpec = serde_json::from_value(spec_resp.data.unwrap()).unwrap();
        assert_eq!(spec.design_system, "precision_studio");
        assert_eq!(spec.surfaces.len(), 6);
        assert!(
            spec.surfaces
                .iter()
                .any(|t| t.role == SurfaceRole::FloatingControl && t.apple_native_glass_eligible)
        );
        assert!(
            spec.surfaces
                .iter()
                .any(|t| t.role == SurfaceRole::ContentSurface && !t.apple_native_glass_eligible)
        );
        assert!(
            spec.surfaces
                .iter()
                .any(|t| t.role == SurfaceRole::ModalDialog && !t.apple_native_glass_eligible)
        );

        let legacy_spec_json = handle.dispatch_json(r#"{"cmd":"get_glass_design_spec"}"#);
        let legacy_spec_resp: BridgeResponse = serde_json::from_str(&legacy_spec_json).unwrap();
        assert!(legacy_spec_resp.ok);
        let legacy_spec: UiDesignSpec =
            serde_json::from_value(legacy_spec_resp.data.unwrap()).unwrap();
        assert_eq!(legacy_spec, spec);

        let presets_json = handle.dispatch_json(r#"{"cmd":"list_presets","mode":"media"}"#);
        let presets_resp: BridgeResponse = serde_json::from_str(&presets_json).unwrap();
        assert!(presets_resp.ok);
        let presets: Vec<Preset> = serde_json::from_value(presets_resp.data.unwrap()).unwrap();
        assert!(!presets.is_empty());
        assert!(presets.iter().all(|p| p.mode == Mode::Media));

        let mcp_json = handle.dispatch_json(r#"{"cmd":"inspect_mcp_status"}"#);
        let mcp_resp: BridgeResponse = serde_json::from_str(&mcp_json).unwrap();
        assert!(mcp_resp.ok);

        let bad_json = handle.dispatch_json(r#"{"cmd":"not_a_real_command"}"#);
        let bad_resp: BridgeResponse = serde_json::from_str(&bad_json).unwrap();
        assert!(!bad_resp.ok);
        assert!(bad_resp.error.is_some());

        let cancel_json = handle.dispatch_json(r#"{"cmd":"cancel_job","job_id":99999}"#);
        let cancel_resp: BridgeResponse = serde_json::from_str(&cancel_json).unwrap();
        assert!(cancel_resp.ok);
        assert_eq!(cancel_resp.data.unwrap()["cancelled"], false);
    }
}
