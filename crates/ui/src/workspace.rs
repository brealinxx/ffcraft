//! Windows-first trial workspace; media work runs on an owned background thread.
use ffcraft_core::{
    self as core, Audio, Cancellation, Event, Format, Goal, ImportEvent, MediaInfo, Mode, Outcome,
    OutputOptions, Request, Settings,
};
use gpui_kit::component::{
    ThemeMode,
    input::{InputEvent, InputState, TextareaState},
};
use gpui_kit::{
    AppContext, ClipboardItem, Context, Entity, FocusHandle, Focusable as _, KeyBinding,
    PathPromptOptions, Subscription, Task, UniformListScrollHandle, Window,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    fs,
    hash::{Hash, Hasher},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::Duration,
};
gpui_kit::actions!(
    trial,
    [
        ImportFiles,
        StartBatch,
        CancelWork,
        NextFocus,
        PreviousFocus,
        FocusParamSearch
    ]
);
#[derive(Clone, Debug)]
enum RowState {
    Ready,
    Queued,
    Running,
    Finished(Outcome),
}
struct Row {
    mode: Mode,
    geometry: view::CardGeometry,
    id: u64,
    input: PathBuf,
    thumbnail: Option<PathBuf>,
    info: MediaInfo,
    scope: u64,
    folder: Option<PathBuf>,
    included: bool,
    state: RowState,
    progress: f64,
}
#[allow(clippy::large_enum_variant)]
enum Message {
    Import(ImportEvent),
    Thumbnail(PathBuf, tempfile::TempPath),
    Renamed(PathBuf, core::Result<PathBuf>),
    Execution(u64, Event),
    Notice(String),
}
const VALUE: usize = 0;
const HEIGHT: usize = 1;
const FPS: usize = 2;
const AUDIO: usize = 3;
const PNG: usize = 4;
const OUTPUT: usize = 5;
const PATTERN: usize = 6;
const TRIM_START: usize = 7;
const TRIM_END: usize = 8;
const IMAGE_TARGET: usize = 9;
const WIDTH: usize = 10;
const CROP_TOP: usize = 11;
const CROP_BOTTOM: usize = 12;
const CROP_LEFT: usize = 13;
const CROP_RIGHT: usize = 14;
const BRIGHTNESS: usize = 15;
const CONTRAST: usize = 16;
const SATURATION: usize = 17;
const AUDIO_GAIN: usize = 18;
const ENCODER_PROFILE: usize = 19;
const EXTRA_OPTIONS: usize = 20;
const PDF_PAGES: usize = 21;
const PDF_PAGES_PER_FILE: usize = 22;
const PDF_DPI: usize = 23;
const PDF_QUALITY: usize = 24;
const PDF_MARGIN: usize = 25;
const PDF_WATERMARK: usize = 26;
const PDF_MAX_DIM: usize = 27;
const SPEED: usize = 28;
const AUDIO_FADE_IN: usize = 29;
const AUDIO_FADE_OUT: usize = 30;
const WM_OPACITY: usize = 31;
const WM_SCALE: usize = 32;
const WM_MARGIN: usize = 33;
const SUB_FONT_SIZE: usize = 34;
const SUB_MARGIN_V: usize = 35;
const ICON_RADIUS: usize = 36;
const ICON_PADDING: usize = 37;
const ICON_SIZES: usize = 38;
const ALPHA_DILATE: usize = 39;
const AUDIO_SAMPLE_RATE: usize = 40;
const AUDIO_HIGHPASS: usize = 41;
const LUT_INTENSITY: usize = 42;
const AUDIO_DELAY_MS: usize = 43;
const AUDIO_SILENCE_DB: usize = 44;
const VIDEO_FADE_IN: usize = 45;
const VIDEO_FADE_OUT: usize = 46;
const TEXT_WM_TEXT: usize = 47;
const TEXT_WM_FONT_SIZE: usize = 48;
const TEXT_WM_COLOR: usize = 49;
const TEXT_WM_OPACITY: usize = 50;
const TEXT_WM_MARGIN: usize = 51;
const EXT_AUDIO_VOL: usize = 52;
const FIELD_COUNT: usize = 53;

#[derive(Clone, Copy, Debug)]
struct ParamSearchEntry {
    label_zh: &'static str,
    label_en: &'static str,
    keywords: &'static str,
    mode: Option<Mode>,
    tab: ParamTab,
    section: Option<&'static str>,
    field: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConsoleTab {
    FftCommand,
    McpLog,
    Terminal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TerminalLineKind {
    Command,
    Output,
    Success,
    Error,
    Info,
}

#[derive(Clone, Debug)]
struct TerminalLine {
    kind: TerminalLineKind,
    text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ParamTab {
    General,
    Picture,
    Filters,
    Video,
    Audio,
}
static NEXT_THUMBNAIL_ID: AtomicU64 = AtomicU64::new(1);

fn create_video_thumbnail(
    engine: &core::libff::Engine,
    input: &std::path::Path,
    cancel: &Cancellation,
) -> Option<tempfile::TempPath> {
    cancel.check().ok()?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    input.to_string_lossy().hash(&mut hasher);
    let serial = NEXT_THUMBNAIL_ID.fetch_add(1, Ordering::Relaxed);
    let output = std::env::temp_dir().join(format!(
        "ffcraft-thumbnail-{}-{}-{:016x}.jpg",
        std::process::id(),
        serial,
        hasher.finish()
    ));
    let options = core::libff::TranscodeOptions {
        output_format: core::libff::OutputFormat::Jpeg,
        audio_mode: core::libff::AudioMode::Remove,
        copy_audio: false,
        max_height: Some(320),
        max_width: Some(320),
        crf: 80,
        ..Default::default()
    };
    let task = engine.transcode(input, &output, options).ok()?;
    task.wait_with(|| cancel.is_cancelled(), |_| {})
        .ok()
        .and_then(|result| tempfile::TempPath::try_from_path(result.output).ok())
}

fn create_pdf_thumbnail(
    engine: &core::libff::Engine,
    input: &std::path::Path,
    cancel: &Cancellation,
) -> Option<tempfile::TempPath> {
    cancel.check().ok()?;
    let png_bytes = engine.render_pdf_thumbnail_png(input, 1, 320).ok()?;
    cancel.check().ok()?;
    let mut tmp = tempfile::Builder::new()
        .prefix("ffcraft-pdf-thumb-")
        .suffix(".png")
        .tempfile_in(std::env::temp_dir())
        .ok()?;
    std::io::Write::write_all(&mut tmp, &png_bytes).ok()?;
    Some(tmp.into_temp_path())
}

fn create_image_thumbnail(
    engine: &core::libff::Engine,
    input: &std::path::Path,
    cancel: &Cancellation,
) -> Option<tempfile::TempPath> {
    cancel.check().ok()?;
    core::ensure_platform_image_decoders();
    let tmp = tempfile::Builder::new()
        .prefix("ffcraft-img-thumb-")
        .suffix(".png")
        .tempfile_in(std::env::temp_dir())
        .ok()?
        .into_temp_path();
    let opts = core::libff::RasterImageOptions {
        format: core::libff::RasterFormat::Png,
        png_level: 2,
        max_width: Some(256),
        max_height: Some(256),
        overwrite: true,
        ..Default::default()
    };
    if core::libff::convert_raster_image(input, &tmp, &opts, &cancel.libff_token(), &|_| {}).is_ok()
    {
        return Some(tmp);
    }
    // Fallback to FFmpeg preview decoder for formats decoded by libavcodec (HEIC, JXL, JP2, EXR, HDR, PSD, APNG).
    let mut pass = Settings::new(Mode::Media);
    pass.format = Format::Mp4;
    let pair =
        core::render_preview_pair(engine, input, 0.0, &pass, 256, &cancel.libff_token()).ok()?;
    let bmp = preview::bmp_bytes_from_bgra(pair.raw.width, pair.raw.height, &pair.raw.bgra)?;
    let mut bmp_tmp = tempfile::Builder::new()
        .prefix("ffcraft-img-thumb-")
        .suffix(".bmp")
        .tempfile_in(std::env::temp_dir())
        .ok()?;
    std::io::Write::write_all(&mut bmp_tmp, &bmp).ok()?;
    Some(bmp_tmp.into_temp_path())
}

fn cleanup_thumbnail(row: &Row) {
    if let Some(thumbnail) = &row.thumbnail
        && thumbnail != &row.input
    {
        let _ = fs::remove_file(thumbnail);
    }
}

const QUEUE_SLOT_HEIGHT: f32 = 120.;

#[derive(Clone, Copy)]
struct RowShift {
    distance: gpui_kit::Pixels,
    started: std::time::Instant,
}

impl RowShift {
    fn sample(self, now: std::time::Instant, reduced: bool) -> (gpui_kit::Pixels, f32) {
        let duration = if reduced { 0.150 } else { 0.160 };
        let t = (now.saturating_duration_since(self.started).as_secs_f32() / duration).min(1.);
        let eased = t * t * (3. - 2. * t);
        if reduced {
            (gpui_kit::px(0.), 0.65 + 0.35 * eased)
        } else {
            (self.distance * (1. - eased), 1.)
        }
    }
}

struct BatchReport {
    expected: usize,
    started: std::time::Instant,
    elapsed: Duration,
    results: Vec<(PathBuf, Outcome)>,
}

impl BatchReport {
    fn counts(&self) -> (usize, usize, usize) {
        let mut counts = (0, 0, 0);
        for (_, result) in &self.results {
            match result {
                Outcome::Completed { .. } => counts.0 += 1,
                Outcome::Failed(_) => counts.1 += 1,
                Outcome::Cancelled => counts.2 += 1,
            }
        }
        counts
    }
    fn summary(&self, english: bool) -> String {
        let (done, failed, cancelled) = self.counts();
        if english {
            format!("{done} completed · {failed} failed · {cancelled} cancelled")
        } else {
            format!("已完成 {done} · 失败 {failed} · 已中断 {cancelled}")
        }
    }
}

struct PendingRun {
    id: u64,
    requests: Vec<Request>,
    protected: Vec<PathBuf>,
    options: OutputOptions,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum QueueSort {
    Imported,
    Name,
    Size,
    Type,
}

impl gpui_kit::component::select::SelectItem for QueueSort {
    type Value = Self;
    fn title(&self) -> gpui_kit::SharedString {
        let (zh, en) = match self {
            Self::Imported => ("导入顺序", "Import order"),
            Self::Name => ("文件名称", "File name"),
            Self::Size => ("大小（大到小）", "Size (largest first)"),
            Self::Type => ("文件类型", "File type"),
        };
        if &*gpui_kit::component::locale() == "en" {
            en
        } else {
            zh
        }
        .into()
    }
    fn value(&self) -> &Self {
        self
    }
}

#[derive(Default)]
struct UiMessage {
    original: String,
    english: Option<String>,
}
impl UiMessage {
    fn translated(zh: impl Into<String>, en: impl Into<String>) -> Self {
        Self {
            original: zh.into(),
            english: Some(en.into()),
        }
    }
    fn text(&self, english: bool) -> &str {
        if english {
            self.english.as_deref().unwrap_or(&self.original)
        } else {
            &self.original
        }
    }
}
impl From<String> for UiMessage {
    fn from(original: String) -> Self {
        Self {
            original,
            english: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum DetailTab {
    #[default]
    Overview,
    Metadata,
}

pub(super) struct MetadataInspectorState {
    pub(super) target_id: Option<u64>,
    pub(super) loading: bool,
    pub(super) report: Option<core::libff::MetadataReport>,
    pub(super) error: Option<String>,
    pub(super) selected_ids: std::collections::BTreeSet<String>,
    pub(super) preserve_orientation: bool,
    pub(super) preserve_icc: bool,
    pub(super) scrubbing: bool,
    pub(super) scrub_result: Option<core::libff::MetadataStripResult>,
    pub(super) scrub_error: Option<String>,
    pub(super) inspect_cancel: Option<Cancellation>,
    pub(super) scrub_cancel: Option<Cancellation>,
    pub(super) task: Option<Task<()>>,
    pub(super) scrub_task: Option<Task<()>>,
}

impl Default for MetadataInspectorState {
    fn default() -> Self {
        Self {
            target_id: None,
            loading: false,
            report: None,
            error: None,
            selected_ids: std::collections::BTreeSet::new(),
            preserve_orientation: true,
            preserve_icc: true,
            scrubbing: false,
            scrub_result: None,
            scrub_error: None,
            inspect_cancel: None,
            scrub_cancel: None,
            task: None,
            scrub_task: None,
        }
    }
}

pub(super) use crate::ai_history::{
    AiChatMessage, AiChatRole, AiChatSession, AiChatStore, AiMcpEventSnapshot, AiTaskTrace,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AiInspectorTab {
    Summary,
    McpLog,
}

#[derive(Clone, Debug)]
pub(super) struct AiPathSuggestion {
    pub(super) label: String,
    pub(super) detail: String,
    pub(super) insert_text: String,
    pub(super) is_dir: bool,
    pub(super) is_command: bool,
}

type AiMarkdownViewCache =
    HashMap<(u64, u64), (String, Entity<gpui_kit::component::text::TextViewState>)>;

pub(super) struct AiAssistantState {
    pub(super) agents: Vec<core::DetectedAiAgent>,
    pub(super) selected_agent: core::AiAgentKind,
    pub(super) agent_menu_open: bool,
    pub(super) prompt_input: Entity<TextareaState>,
    pub(super) store: AiChatStore,
    pub(super) chat_retention: crate::activity::LogRetention,
    pub(super) sidebar_open: bool,
    pub(super) inspector_open: bool,
    pub(super) inspector_tab: AiInspectorTab,
    pub(super) sidebar_search_open: bool,
    pub(super) sidebar_search_input: Entity<InputState>,
    pub(super) group_filter: Option<Option<u64>>,
    pub(super) renaming_session_id: Option<u64>,
    pub(super) rename_session_input: Entity<InputState>,
    pub(super) renaming_group_id: Option<u64>,
    pub(super) rename_group_input: Entity<InputState>,
    pub(super) moving_session_id: Option<u64>,
    pub(super) editing_user_msg_id: Option<u64>,
    pub(super) synced_msg_id: Option<u64>,
    pub(super) synced_feedback_task: Option<Task<()>>,
    pub(super) shimmer_phase: std::cell::Cell<f32>,
    pub(super) shimmer_last_tick: std::cell::Cell<Option<std::time::Instant>>,
    pub(super) expanded_traces: HashSet<u64>,
    pub(super) live_trace_expanded: bool,
    pub(super) expanded_mcp_event: Option<(u64, usize)>,
    pub(super) copied_msg_id: Option<u64>,
    pub(super) copied_feedback_task: Option<Task<()>>,
    pub(super) markdown_views: std::cell::RefCell<AiMarkdownViewCache>,
    pub(super) chat_scroll_to_bottom_pending: std::cell::Cell<bool>,
    pub(super) selection_scope: gpui_kit::base::TextSelectionScopeId,
    pub(super) attached_files: Vec<PathBuf>,
    pub(super) attached_exit_snapshot: Vec<PathBuf>,
    pub(super) picker_open: bool,
    pub(super) picker_trigger: char,
    pub(super) picker_token_start: usize,
    pub(super) picker_items: Vec<AiPathSuggestion>,
    pub(super) picker_exit_items: Vec<AiPathSuggestion>,
    pub(super) picker_cursor: usize,
    /// Set when the keyboard cursor moved so the next frame scrolls it into view (one-shot,
    /// so mouse-wheel scrolling inside the picker is never fought).
    pub(super) picker_scroll_pending: std::cell::Cell<bool>,
    pub(super) cached_drive_roots: Vec<PathBuf>,
    pub(super) picker_fs_task: Option<Task<()>>,
    pub(super) session_switched_at: std::time::Instant,
    pub(super) inspector_tab_started: std::time::Instant,
    pub(super) inspector_tab_dir: i8,
    pub(super) running: bool,
    pub(super) active_run_session_id: Option<u64>,
    pub(super) run_started_at: Option<std::time::Instant>,
    pub(super) probing: bool,
    pub(super) live_lines: Arc<Mutex<Vec<String>>>,
    pub(super) cancel: Option<Cancellation>,
    pub(super) run_task: Option<Task<()>>,
    pub(super) probe_task: Option<Task<()>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ImageSizeUnit {
    #[default]
    Kb,
    Mb,
}

impl ImageSizeUnit {
    pub(super) fn to_kib(self, value: f64) -> f64 {
        match self {
            Self::Kb => value,
            Self::Mb => value * 1024.0,
        }
    }

    pub(super) fn format_from_kib(self, kib: f64) -> String {
        if !kib.is_finite() || kib <= 0.0 {
            return "0".to_owned();
        }
        let val = match self {
            Self::Kb => kib,
            Self::Mb => kib / 1024.0,
        };
        let s = format!("{val:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Kb => "KB",
            Self::Mb => "MB",
        }
    }
}

pub struct TrialWorkspace {
    focus: FocusHandle,
    theme_override: Option<ThemeMode>,
    activity: crate::activity::ActivityLog,
    pending_drops: Option<Vec<PathBuf>>,
    english: bool,
    mode: Mode,
    mode_started: std::time::Instant,
    mode_direction: i8,
    param_tab: ParamTab,
    image_target_unit: ImageSizeUnit,
    custom_presets: Vec<core::Preset>,
    hardware_summary: String,
    has_hardware_encoder: bool,
    hardware_support: core::libff::HardwareSupport,
    cached_desktop_exe: Option<PathBuf>,
    cached_cli_path: Option<PathBuf>,
    mcp_overview: core::McpOverview,
    mcp_events: Vec<core::McpEventRecord>,
    ai_assistant: AiAssistantState,
    file_drag_seen_at: Option<std::time::Instant>,
    file_drag_started_at: std::time::Instant,
    details_landing_echo: Option<(u64, std::time::Instant)>,
    console_tab: ConsoleTab,
    terminal_input: Entity<InputState>,
    terminal_lines: VecDeque<TerminalLine>,
    terminal_history: Vec<String>,
    terminal_running: bool,
    terminal_cancel: Option<Cancellation>,
    #[cfg(windows)]
    system_tray: Option<ffcraft_windows_process::SystemTray>,
    #[cfg(windows)]
    tray_poll_task: Option<Task<()>>,
    expanded_sections: HashSet<&'static str>,
    settings_spin: u32,
    console_open: bool,
    cli_expanded: bool,
    workflow_collapsed: bool,
    workflow_width: std::rc::Rc<std::cell::Cell<gpui_kit::Pixels>>,
    workbench_width: std::rc::Rc<std::cell::Cell<gpui_kit::Pixels>>,
    defaults: HashMap<Mode, Settings>,
    rows: Vec<Row>,
    settings: BTreeMap<u64, Settings>,
    selected: Option<u64>,
    multi_selected: HashSet<u64>,
    selection_anchor: Option<u64>,
    target_switched: std::time::Instant,
    queue_scroll: UniformListScrollHandle,
    queue_scroll_offsets: HashMap<Mode, gpui_kit::Point<gpui_kit::Pixels>>,
    queue_search: Entity<InputState>,
    param_search: Entity<InputState>,
    name_input: Entity<InputState>,
    preset_name_input: Entity<InputState>,
    preset_note_input: Entity<InputState>,
    editing_preset_id: Option<String>,
    preset_error: Option<String>,
    preview: preview::PreviewState,
    editing_name: Option<u64>,
    name_error: Option<String>,
    applied_search: String,
    search_delay: Option<Task<()>>,
    failed_only: bool,
    queue_sort: QueueSort,
    options: crate::task_options::DesktopOptions,
    reports: BTreeMap<u64, BatchReport>,
    completed_runs: VecDeque<u64>,
    report_queue: VecDeque<u64>,
    suspended_sheet: Option<view::WorkspaceSheet>,
    details: Option<view::DetailsMotion>,
    detail_tab: DetailTab,
    detail_tab_started: std::time::Instant,
    detail_tab_dir: i8,
    meta_inspector: MetadataInspectorState,
    sheet: Option<view::WorkspaceSheet>,
    row_shifts: HashMap<u64, RowShift>,
    next_id: u64,
    run_serial: u64,
    row_runs: HashMap<u64, u64>,
    running: HashMap<u64, Cancellation>,
    pending: VecDeque<PendingRun>,
    run_limit: usize,
    outputs: core::execute::OutputReservations,
    run_started: std::time::Instant,
    folder_scopes: HashMap<(PathBuf, Mode), u64>,
    generated: HashSet<PathBuf>,
    libff_engine: Option<core::libff::Engine>,
    media_cache: core::media::MediaInfoCache,
    fields: [Entity<InputState>; FIELD_COUNT],
    invalid_fields: [bool; FIELD_COUNT],
    field_errors: [Option<String>; FIELD_COUNT],
    editor_error: Option<String>,
    loading: bool,
    operation: Option<Cancellation>,
    prompt_task: Option<Task<()>>,
    copy_feedback: Option<Task<()>>,
    closing: bool,
    import_seed: Settings,
    imported: usize,
    skipped: usize,
    notice: UiMessage,
    libff_backend: String,
    _handoff_watcher: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}
impl TrialWorkspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let saved_english = crate::activity::data_dir()
            .ok()
            .and_then(|dir| fs::read_to_string(dir.join("language")).ok())
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("en"));
        gpui_kit::component::set_locale(if saved_english { "en" } else { "zh-CN" });
        let theme_override = crate::activity::data_dir()
            .ok()
            .and_then(|dir| fs::read_to_string(dir.join("theme")).ok())
            .and_then(|value| match value.trim() {
                "dark" => Some(ThemeMode::Dark),
                "light" => Some(ThemeMode::Light),
                _ => None,
            });
        crate::design_tokens::apply(
            theme_override.unwrap_or_else(|| window.appearance().into()),
            window,
            cx,
        );
        cx.bind_keys([
            KeyBinding::new("ctrl-o", ImportFiles, Some("TrialWorkspace")),
            KeyBinding::new("cmd-o", ImportFiles, Some("TrialWorkspace")),
            KeyBinding::new("ctrl-enter", StartBatch, Some("TrialWorkspace")),
            KeyBinding::new("cmd-enter", StartBatch, Some("TrialWorkspace")),
            KeyBinding::new("ctrl-k", FocusParamSearch, Some("TrialWorkspace")),
            KeyBinding::new("cmd-k", FocusParamSearch, Some("TrialWorkspace")),
            KeyBinding::new("escape", CancelWork, Some("TrialWorkspace")),
            KeyBinding::new("tab", NextFocus, Some("TrialWorkspace")),
            KeyBinding::new("shift-tab", PreviousFocus, Some("TrialWorkspace")),
        ]);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let fields = std::array::from_fn(|_| cx.new(|cx| InputState::new(window, cx)));
        let mut subscriptions: Vec<_> = fields
            .iter()
            .map(|input| {
                cx.subscribe_in(input, window, |this, _, event, _, cx| {
                    if matches!(event, InputEvent::Change) && !this.loading {
                        this.apply_editor(cx);
                        cx.notify();
                    } else if matches!(event, InputEvent::Focus | InputEvent::Blur) {
                        cx.notify();
                    }
                })
            })
            .collect();
        subscriptions.push(cx.observe_window_appearance(window, |this, window, cx| {
            if this.theme_override.is_none() {
                crate::design_tokens::apply(window.appearance().into(), window, cx);
                crate::design_tokens::apply_typography(&this.options, cx);
            }
        }));
        let options = crate::task_options::DesktopOptions::load();
        crate::design_tokens::apply_typography(&options, cx);
        let queue_search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索文件"));
        let param_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(if saved_english {
                "Find parameter… (Ctrl+K)"
            } else {
                "快速定位参数… (Ctrl+K)"
            })
        });
        subscriptions.push(
            cx.subscribe_in(
                &param_search,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => {
                        let q = this.param_search.read(cx).value().to_string();
                        if let Some(first) = this.param_search_matches(&q).into_iter().next() {
                            this.jump_to_param_search_entry(first, window, cx);
                        }
                    }
                    InputEvent::Change | InputEvent::Focus | InputEvent::Blur => {
                        cx.notify();
                    }
                },
            ),
        );
        let name_input = cx.new(|cx| InputState::new(window, cx));
        let preset_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入预设名称 / Preset name"));
        let preset_note_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("可选备注 / Optional note"));
        let terminal_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("输入 ffc 命令或 help / Type ffc command or help...")
        });
        let ai_prompt_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 5)
                .submit_on_enter(true)
                .placeholder(
                    "使用 FFCraft AI 处理媒体，@ 文件，/ 指令 · Ask FFCraft AI (Shift+Enter 换行)",
                )
        });
        let ai_sidebar_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索对话 / Search chats"));
        let ai_rename_session_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("对话标题 / Chat title"));
        let ai_rename_group_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("分组名称 / Group name"));
        subscriptions.push(cx.subscribe_in(
            &ai_prompt_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    this.update_ai_path_picker(cx);
                    cx.notify();
                }
                InputEvent::PressEnter { shift, .. } => {
                    if *shift {
                        return;
                    }
                    if this.ai_assistant.picker_open && !this.ai_assistant.picker_items.is_empty() {
                        let cursor = this
                            .ai_assistant
                            .picker_cursor
                            .min(this.ai_assistant.picker_items.len() - 1);
                        this.accept_ai_path_suggestion(cursor, window, cx);
                    } else {
                        this.submit_ai_prompt(window, cx);
                    }
                }
                InputEvent::Focus | InputEvent::Blur => {
                    cx.notify();
                }
            },
        ));
        subscriptions.push(
            cx.subscribe(&ai_sidebar_search_input, |_this, _, event, cx| {
                if matches!(
                    event,
                    InputEvent::Change | InputEvent::Focus | InputEvent::Blur
                ) {
                    cx.notify();
                }
            }),
        );
        subscriptions.push(cx.subscribe_in(
            &ai_rename_session_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.commit_rename_ai_session(window, cx),
                InputEvent::Blur => {
                    this.cancel_rename_ai_session(cx);
                }
                InputEvent::Change => cx.notify(),
                InputEvent::Focus => {}
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &ai_rename_group_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.commit_rename_ai_group(window, cx),
                InputEvent::Blur => {
                    this.cancel_rename_ai_group(cx);
                }
                InputEvent::Change => cx.notify(),
                InputEvent::Focus => {}
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &terminal_input,
            window,
            |this, input, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let cmd = input.read(cx).value().to_string();
                    this.run_terminal_command(cmd, window, cx);
                } else if matches!(event, InputEvent::Focus | InputEvent::Blur) {
                    cx.notify();
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &preset_name_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.submit_preset_form(window, cx),
                InputEvent::Change => {
                    this.preset_error = None;
                    cx.notify();
                }
                _ => {}
            },
        ));
        subscriptions.push(
            cx.subscribe_in(
                &name_input,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.submit_name(window, cx),
                    InputEvent::Blur if !this.busy() => {
                        this.editing_name = None;
                        cx.notify();
                    }
                    InputEvent::Change => {
                        this.name_error = None;
                        cx.notify();
                    }
                    _ => {}
                },
            ),
        );
        subscriptions.push(cx.subscribe(&queue_search, |this, search, event, cx| {
            if matches!(event, InputEvent::Change) {
                let query = search.read(cx).value().trim().to_lowercase();
                this.search_delay = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(200))
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        this.applied_search = query;
                        cx.notify();
                    });
                }));
            } else if matches!(event, InputEvent::Focus | InputEvent::Blur) {
                cx.notify();
            }
        }));
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| {
                this.stop_preview_workers(Some(window));
                if let Some(cancel) = this.terminal_cancel.take() {
                    cancel.cancel();
                }
                if let Some(cancel) = this.ai_assistant.cancel.take() {
                    cancel.cancel();
                }
                if this.work_in_flight() || this.prompt_task.is_some() {
                    this.closing = true;
                    this.cancel_workers();
                    cx.notify();
                    false
                } else {
                    #[cfg(windows)]
                    {
                        this.tray_poll_task = None;
                        this.system_tray = None;
                    }
                    true
                }
            })
            .unwrap_or(true)
        });
        let weak = cx.weak_entity();
        let host = window.window_handle();
        cx.on_system_notification_response(move |response, app| {
            if let Some(run) = response
                .tag
                .strip_prefix("libff-run-")
                .and_then(|s| s.parse::<u64>().ok())
            {
                let _ = host.update(app, |_, window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        if this
                            .reports
                            .get(&run)
                            .is_some_and(|r| r.results.len() == r.expected)
                            && !this.closing
                        {
                            cx.activate(true);
                            window.activate_window();
                            this.open_report(run, window, cx);
                        }
                    });
                });
            }
        });
        let edition = match std::env::var("FFCRAFT_EDITION")
            .ok()
            .filter(|v| !v.is_empty())
            .or_else(|| {
                std::env::var("FFGUITOOL_EDITION")
                    .ok()
                    .filter(|v| !v.is_empty())
            })
            .as_deref()
        {
            Some("free") => core::libff::Edition::Free,
            _ => core::libff::Edition::Pro,
        };
        let config = core::libff::EngineConfig {
            edition,
            ..core::libff::EngineConfig::default()
        };
        core::ensure_platform_image_decoders();
        let activity = crate::activity::ActivityLog::new();
        let ai_chat_retention = crate::ai_history::load_retention();
        let persisted_ai_store = crate::ai_history::load_and_prune(ai_chat_retention);
        let cached_desktop_exe = std::env::current_exe()
            .ok()
            .map(|p| core::strip_windows_verbatim(&p));
        let cached_cli_path = Self::cli_executable_path();
        let past_instant = cx.background_executor().now() - Duration::from_secs(10);
        let mut this = Self {
            focus,
            theme_override,
            pending_drops: None,
            activity,
            english: saved_english,
            mode: Mode::Media,
            mode_started: cx.background_executor().now() - Duration::from_secs(1),
            mode_direction: 1,
            param_tab: ParamTab::General,
            image_target_unit: ImageSizeUnit::Kb,
            custom_presets: crate::activity::data_dir()
                .ok()
                .and_then(|dir| fs::read(dir.join("presets.json")).ok())
                .and_then(|bytes| serde_json::from_slice::<Vec<core::Preset>>(&bytes).ok())
                .unwrap_or_default(),
            hardware_summary: "Software".into(),
            has_hardware_encoder: false,
            hardware_support: core::libff::HardwareSupport::software_only(),
            cached_desktop_exe,
            cached_cli_path: cached_cli_path.clone(),
            mcp_overview: core::inspect_mcp_overview(cached_cli_path.is_some()),
            mcp_events: Vec::new(),
            ai_assistant: AiAssistantState {
                agents: Vec::new(),
                selected_agent: core::AiAgentKind::Builtin,
                agent_menu_open: false,
                prompt_input: ai_prompt_input,
                store: persisted_ai_store,
                chat_retention: ai_chat_retention,
                sidebar_open: true,
                inspector_open: true,
                inspector_tab: AiInspectorTab::Summary,
                sidebar_search_open: false,
                sidebar_search_input: ai_sidebar_search_input,
                group_filter: None,
                renaming_session_id: None,
                rename_session_input: ai_rename_session_input,
                renaming_group_id: None,
                rename_group_input: ai_rename_group_input,
                moving_session_id: None,
                editing_user_msg_id: None,
                synced_msg_id: None,
                synced_feedback_task: None,
                shimmer_phase: std::cell::Cell::new(0.08),
                shimmer_last_tick: std::cell::Cell::new(None),
                expanded_traces: HashSet::new(),
                live_trace_expanded: false,
                expanded_mcp_event: None,
                copied_msg_id: None,
                copied_feedback_task: None,
                markdown_views: std::cell::RefCell::new(HashMap::new()),
                chat_scroll_to_bottom_pending: std::cell::Cell::new(false),
                selection_scope: gpui_kit::base::TextSelectionScopeId::new(),
                attached_files: Vec::new(),
                attached_exit_snapshot: Vec::new(),
                picker_open: false,
                picker_trigger: '@',
                picker_token_start: 0,
                picker_items: Vec::new(),
                picker_exit_items: Vec::new(),
                picker_cursor: 0,
                picker_scroll_pending: std::cell::Cell::new(false),
                cached_drive_roots: Vec::new(),
                picker_fs_task: None,
                session_switched_at: past_instant,
                inspector_tab_started: past_instant,
                inspector_tab_dir: 1,
                running: false,
                active_run_session_id: None,
                run_started_at: None,
                probing: false,
                live_lines: Arc::new(Mutex::new(Vec::new())),
                cancel: None,
                run_task: None,
                probe_task: None,
            },
            file_drag_seen_at: None,
            file_drag_started_at: cx.background_executor().now() - Duration::from_secs(10),
            details_landing_echo: None,
            console_tab: ConsoleTab::FftCommand,
            terminal_input,
            terminal_lines: VecDeque::from([TerminalLine {
                kind: TerminalLineKind::Info,
                text: "FFCraft Console · help | status | mcp | presets | pdf info <file> | convert ...".into(),
            }]),
            terminal_history: Vec::new(),
            terminal_running: false,
            terminal_cancel: None,
            #[cfg(windows)]
            system_tray: None,
            #[cfg(windows)]
            tray_poll_task: None,
            expanded_sections: HashSet::new(),
            settings_spin: 0,
            console_open: false,
            cli_expanded: false,
            rows: Vec::new(),
            workflow_collapsed: true,
            workflow_width: std::rc::Rc::new(std::cell::Cell::new(
                crate::design_tokens::scaled_px(128.),
            )),
            workbench_width: std::rc::Rc::new(std::cell::Cell::new(gpui_kit::px(920.))),
            defaults: [Mode::Media, Mode::Audio, Mode::Image, Mode::Pdf]
                .into_iter()
                .map(|m| (m, Settings::new(m)))
                .collect(),
            settings: BTreeMap::new(),
            selected: None,
            multi_selected: HashSet::new(),
            selection_anchor: None,
            target_switched: cx.background_executor().now() - Duration::from_secs(1),
            queue_scroll: UniformListScrollHandle::new(),
            queue_scroll_offsets: HashMap::new(),
            queue_search,
            param_search,
            name_input,
            preset_name_input,
            preset_note_input,
            editing_preset_id: None,
            preset_error: None,
            preview: preview::PreviewState::default(),
            editing_name: None,
            name_error: None,
            applied_search: String::new(),
            search_delay: None,
            failed_only: false,
            queue_sort: QueueSort::Imported,
            options,
            reports: Default::default(),
            completed_runs: Default::default(),
            report_queue: Default::default(),
            suspended_sheet: None,
            details: None,
            detail_tab: DetailTab::Overview,
            detail_tab_started: cx.background_executor().now() - Duration::from_secs(1),
            detail_tab_dir: 1,
            meta_inspector: MetadataInspectorState::default(),
            sheet: None,
            row_shifts: HashMap::new(),
            next_id: 2,
            run_serial: 0,
            row_runs: Default::default(),
            running: Default::default(),
            pending: Default::default(),
            run_limit: config.performance.max_concurrent_tasks.get(),
            outputs: Default::default(),
            run_started: cx.background_executor().now(),
            folder_scopes: HashMap::new(),
            generated: HashSet::new(),
            libff_engine: None,
            media_cache: Default::default(),
            fields,
            invalid_fields: [false; FIELD_COUNT],
            field_errors: std::array::from_fn(|_| None),
            editor_error: None,
            loading: false,
            operation: None,
            prompt_task: None,
            copy_feedback: None,
            closing: false,
            import_seed: Settings::new(Mode::Media),
            imported: 0,
            skipped: 0,
            notice: UiMessage::default(),
            libff_backend: String::new(),
            _handoff_watcher: None,
            _subscriptions: subscriptions,
        };
        #[cfg(not(test))]
        {
            this.refresh_ai_agents_async(cx);
            let weak_handoff = cx.weak_entity();
            this._handoff_watcher = Some(cx.spawn_in(window, async move |_, cx| {
                let mut tick: u64 = 4; // Trigger immediate async MCP status & events load on first tick.
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(300))
                        .await;
                    tick = tick.wrapping_add(1);
                    if weak_handoff.upgrade().is_none() {
                        break;
                    }
                    // Refresh live MCP connection status, events, and desktop single-instance heartbeat every ~1.5s off UI thread.
                    if tick.is_multiple_of(5) {
                        let (overview, events) = cx
                            .background_executor()
                            .spawn(async move {
                                core::WorkspaceHandoff::touch_desktop_heartbeat();
                                (Self::probe_mcp_overview(), core::read_recent_mcp_events(60))
                            })
                            .await;
                        let alive = cx
                            .update(|_, cx| {
                                weak_handoff
                                    .update(cx, |this, cx| {
                                        let mut changed = false;
                                        if !this.mcp_overview.ui_eq(&overview) {
                                            this.mcp_overview = overview;
                                            changed = true;
                                        }
                                        if this.mcp_events != events {
                                            this.mcp_events = events;
                                            changed = true;
                                        }
                                        if changed {
                                            cx.notify();
                                        }
                                    })
                                    .is_ok()
                            })
                            .unwrap_or(false);
                        if !alive {
                            break;
                        }
                    }
                    let (activate_ping, pending_files) = cx
                        .background_executor()
                        .spawn(async move {
                            (
                                core::WorkspaceHandoff::consume_activate_ping(),
                                core::WorkspaceHandoff::pending_inbox_files(),
                            )
                        })
                        .await;
                    if activate_ping {
                        let _ = cx.update(|window, cx| {
                            cx.activate(true);
                            window.activate_window();
                        });
                    }
                    if pending_files.is_empty() {
                        continue;
                    }
                    let can_accept = cx
                        .update(|_, cx| weak_handoff.upgrade().is_some_and(|e| !e.read(cx).busy()))
                        .unwrap_or(false);
                    if !can_accept {
                        continue;
                    }
                    for candidate in pending_files {
                        let claimed_handoff = cx
                            .background_executor()
                            .spawn(async move {
                                let claimed = core::WorkspaceHandoff::claim_inbox_file(&candidate)?;
                                let parsed = core::WorkspaceHandoff::load(&claimed).ok();
                                let _ = fs::remove_file(&claimed);
                                parsed
                            })
                            .await;
                        let Some(handoff) = claimed_handoff else {
                            continue;
                        };
                        let alive = cx
                            .update(|window, cx| {
                                weak_handoff
                                    .update(cx, |this, cx| {
                                        if this.busy() {
                                            let _ = handoff.enqueue();
                                            return;
                                        }
                                        cx.activate(true);
                                        window.activate_window();
                                        this.apply_handoff(handoff, window, cx);
                                    })
                                    .is_ok()
                            })
                            .unwrap_or(false);
                        if !alive {
                            break;
                        }
                        break;
                    }
                }
            }));
        }
        this.activity.record(format!(
            "系统 / System · {} {} · CPU threads: {} · FFCraft {} · libff slots: {}",
            std::env::consts::OS,
            std::env::consts::ARCH,
            thread::available_parallelism()
                .map(|n| n.to_string())
                .unwrap_or_else(|_| "?".into()),
            env!("CARGO_PKG_VERSION"),
            this.run_limit
        ));
        match core::libff::Engine::new(config) {
            Ok(engine) => {
                let runtime = engine.runtime();
                this.libff_backend = runtime.backend;
                this.has_hardware_encoder = runtime.hardware.has_hardware_encoder();
                this.hardware_summary = runtime.hardware.summary();
                this.hardware_support = runtime.hardware.clone();
                this.activity.record(format!(
                    "libff · {} · hw: {} · {}",
                    this.libff_backend,
                    this.hardware_summary,
                    runtime
                        .ffmpeg_versions
                        .into_iter()
                        .map(|(name, version)| format!("{name} {version}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
                this.libff_engine = Some(engine);
            }
            Err(error) => {
                this.libff_backend = format!("unavailable: {error}");
                this.activity
                    .record(format!("libff · {}", this.libff_backend));
            }
        }
        let defaults = crate::activity::data_dir()
            .ok()
            .and_then(|dir| fs::read(dir.join("output.json")).ok())
            .and_then(|bytes| serde_json::from_slice::<[String; 2]>(&bytes).ok());
        let [directory, pattern] =
            defaults.unwrap_or_else(|| [String::new(), OutputOptions::default().pattern]);
        this.set_field(OUTPUT, directory, window, cx);
        this.set_field(PATTERN, pattern, window, cx);
        this.sync_input_placeholders(window, cx);
        this.load_editor(window, cx);
        this
    }

    pub(super) fn sync_input_placeholders(&self, window: &mut Window, cx: &mut Context<Self>) {
        let q = self.text("搜索文件", "Search files");
        self.queue_search
            .update(cx, |input, cx| input.set_placeholder(q, window, cx));
        let ps = self.text("快速定位参数… (Ctrl+K)", "Find parameter… (Ctrl+K)");
        self.param_search
            .update(cx, |input, cx| input.set_placeholder(ps, window, cx));
        let pn = self.text("输入预设名称", "Preset name");
        self.preset_name_input
            .update(cx, |input, cx| input.set_placeholder(pn, window, cx));
        let pnote = self.text("可选备注", "Optional note");
        self.preset_note_input
            .update(cx, |input, cx| input.set_placeholder(pnote, window, cx));
        let term = self.text("输入 ffc 命令或 help…", "Type ffc command or help...");
        self.terminal_input
            .update(cx, |input, cx| input.set_placeholder(term, window, cx));
        let ai_prompt = self.text(
            "描述媒体处理需求，@ 引用文件，/ 快捷指令（Shift+Enter 换行）",
            "Describe a media task, @ to mention files, / for commands (Shift+Enter for newline)",
        );
        self.ai_assistant
            .prompt_input
            .update(cx, |input, cx| input.set_placeholder(ai_prompt, window, cx));
        let ai_search = self.text("搜索历史对话", "Search conversations");
        self.ai_assistant
            .sidebar_search_input
            .update(cx, |input, cx| input.set_placeholder(ai_search, window, cx));
        let ai_rename = self.text("输入对话标题", "Conversation title");
        self.ai_assistant
            .rename_session_input
            .update(cx, |input, cx| input.set_placeholder(ai_rename, window, cx));
        let ai_grp_rename = self.text("输入分组名称", "Group name");
        self.ai_assistant
            .rename_group_input
            .update(cx, |input, cx| {
                input.set_placeholder(ai_grp_rename, window, cx)
            });
    }

    pub fn libff_backend(&self) -> &str {
        &self.libff_backend
    }

    pub(in crate::workspace) fn cli_executable_path() -> Option<PathBuf> {
        let desktop = core::strip_windows_verbatim(&std::env::current_exe().ok()?);
        for name in ["ffc", "ffcraft-cli", "fft"] {
            let cli = desktop.with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX));
            if cli.is_file() {
                return Some(cli);
            }
        }
        None
    }

    #[cfg(not(test))]
    pub(in crate::workspace) fn probe_mcp_overview() -> core::McpOverview {
        let cli_available = Self::cli_executable_path().is_some();
        core::inspect_mcp_overview(cli_available)
    }

    pub(in crate::workspace) fn refresh_mcp_overview(&mut self, cx: &mut Context<Self>) {
        let cli_available = self.cached_cli_path.is_some();
        let weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let overview = cx
                .background_executor()
                .spawn(async move { core::inspect_mcp_overview(cli_available) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if !this.mcp_overview.ui_eq(&overview) {
                    this.mcp_overview = overview;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn set_theme(&mut self, mode: Option<ThemeMode>, window: &mut Window, cx: &mut Context<Self>) {
        self.theme_override = mode;
        crate::design_tokens::apply(
            mode.unwrap_or_else(|| window.appearance().into()),
            window,
            cx,
        );
        crate::design_tokens::apply_typography(&self.options, cx);
        if let Err(error) = crate::activity::save_preference(
            "theme",
            mode.as_ref().map_or("system", ThemeMode::name).as_bytes(),
        ) {
            self.notice = UiMessage::translated(
                format!("主题保存失败：{error}"),
                format!("Could not save theme: {error}"),
            );
            self.activity
                .record(self.notice.text(self.english).to_owned());
        }
        cx.notify();
    }
    fn text(&self, zh: &'static str, en: &'static str) -> &'static str {
        if self.english { en } else { zh }
    }
    fn footer_status(&self) -> String {
        if self.closing {
            self.text("正在取消并等待退出…", "Cancelling before closing…")
                .into()
        } else if !self.running.is_empty() {
            let active: Vec<_> = self
                .rows
                .iter()
                .filter(|r| self.row_runs.contains_key(&r.id))
                .collect();
            if active.is_empty() {
                self.text("后台处理中…", "Working…").into()
            } else {
                let pct = (active.iter().map(|r| r.progress).sum::<f64>() / active.len() as f64
                    * 100.)
                    .clamp(0., 100.);
                format!(
                    "{} · {:.0}% ({} {})",
                    self.text("处理中", "Processing"),
                    pct,
                    active.len(),
                    self.text("项进行中", "active")
                )
            }
        } else if self.work_in_flight() {
            self.text("后台处理中…", "Working…").into()
        } else if !self.notice.text(self.english).is_empty() {
            self.notice.text(self.english).chars().take(90).collect()
        } else {
            let rows: Vec<_> = self.rows.iter().filter(|r| r.mode == self.mode).collect();
            let finished = rows
                .iter()
                .filter(|r| matches!(r.state, RowState::Finished(_)))
                .count();
            format!(
                "{} {finished}/{}",
                self.text("已结束", "Finished"),
                rows.len()
            )
        }
    }
    fn busy(&self) -> bool {
        self.closing || self.operation.is_some() || self.prompt_task.is_some()
    }
    fn work_in_flight(&self) -> bool {
        self.operation.is_some()
            || !self.running.is_empty()
            || !self.pending.is_empty()
            || self.ai_assistant.running
            || self.terminal_running
    }
    fn source_in_use(&self, path: &std::path::Path) -> bool {
        self.rows
            .iter()
            .any(|r| r.input == path && self.row_runs.contains_key(&r.id))
    }
    fn edit_name(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let Some(stem) = self
            .rows
            .iter()
            .find(|r| r.id == id && !self.source_in_use(&r.input))
            .and_then(|r| r.input.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
        else {
            return;
        };
        self.editing_name = Some(id);
        self.name_error = None;
        self.name_input.update(cx, |input, cx| {
            input.set_value(stem, window, cx);
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        cx.notify();
    }
    fn submit_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let Some(row) = self.rows.iter().find(|r| Some(r.id) == self.editing_name) else {
            return;
        };
        if self.source_in_use(&row.input) {
            return;
        }
        let old = row.input.clone();
        let stem = self.name_input.read(cx).value().to_string();
        let cancel = Cancellation::default();
        self.operation = Some(cancel.clone());
        let (sender, receiver) = mpsc::sync_channel(1);
        let worker = thread::spawn(move || {
            let result = cancel
                .check()
                .and_then(|()| core::rename_source(&old, &stem));
            let _ = sender.send(Message::Renamed(old, result));
        });
        self.watch(None, receiver, worker, window, cx);
        cx.notify();
    }
    fn apply_rename(&mut self, old: PathBuf, new: PathBuf) {
        for row in &mut self.rows {
            if row.input == old {
                if row.thumbnail.as_ref() == Some(&old) {
                    row.thumbnail = Some(new.clone());
                }
                row.input = new.clone();
            }
            if let RowState::Finished(Outcome::Completed { output, .. }) = &mut row.state
                && *output == old
            {
                *output = new.clone();
            }
        }
        if self.generated.remove(&old) {
            self.generated.insert(new);
        }
        self.editing_name = None;
        self.name_error = None;
    }
    fn scope(&self) -> Option<u64> {
        self.selected
            .and_then(|id| self.rows.iter().find(|r| r.id == id))
            .map(|r| r.scope)
    }
    fn current(&self) -> &Settings {
        match self.scope() {
            Some(scope) => &self.settings[&scope],
            None => &self.defaults[&self.mode],
        }
    }
    fn current_mut(&mut self) -> &mut Settings {
        match self.scope() {
            Some(scope) => self.settings.get_mut(&scope).unwrap(),
            None => self.defaults.get_mut(&self.mode).unwrap(),
        }
    }
    fn value(&self, index: usize, cx: &Context<Self>) -> String {
        self.fields[index].read(cx).value().to_string()
    }
    fn set_field(
        &mut self,
        index: usize,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.fields[index].read(cx).value().as_ref() == value {
            return;
        }
        self.fields[index].update(cx, |s, cx| s.set_value(value, window, cx));
    }
    fn load_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.loading = true;
        let s = self.current().clone();
        let value = match s.goal {
            Goal::AudioBitrate => s.audio_kbps.to_string(),
            Goal::Quality(v) => v.to_string(),
            Goal::Bitrate(v) => v.to_string(),
            Goal::TargetMiB(v) => v.to_string(),
            Goal::SourcePercent(v) => v.to_string(),
        };
        for (index, value) in [
            (VALUE, value),
            (HEIGHT, s.max_height.to_string()),
            (WIDTH, s.max_width.to_string()),
            (FPS, s.fps.to_string()),
            (AUDIO, s.audio_kbps.to_string()),
            (PNG, s.png_level.to_string()),
            (
                IMAGE_TARGET,
                self.image_target_unit.format_from_kib(s.image_target_kib),
            ),
            (TRIM_START, s.trim_start.to_string()),
            (
                TRIM_END,
                s.trim_end.map(|v| v.to_string()).unwrap_or_default(),
            ),
            (CROP_TOP, s.crop.top.to_string()),
            (CROP_BOTTOM, s.crop.bottom.to_string()),
            (CROP_LEFT, s.crop.left.to_string()),
            (CROP_RIGHT, s.crop.right.to_string()),
            (BRIGHTNESS, format!("{:.2}", s.brightness)),
            (CONTRAST, format!("{:.2}", s.contrast)),
            (SATURATION, format!("{:.2}", s.saturation)),
            (AUDIO_GAIN, format!("{:.1}", s.audio_gain_db)),
            (ENCODER_PROFILE, s.encoder_profile.clone()),
            (EXTRA_OPTIONS, s.extra_options.clone()),
            (PDF_PAGES, s.pdf.page_range.clone()),
            (PDF_PAGES_PER_FILE, s.pdf.pages_per_file.to_string()),
            (PDF_DPI, s.pdf.dpi.to_string()),
            (PDF_QUALITY, s.pdf.jpeg_quality.to_string()),
            (PDF_MARGIN, format!("{:.0}", s.pdf.margin_pt)),
            (PDF_WATERMARK, s.pdf.watermark_text.clone()),
            (PDF_MAX_DIM, s.pdf.max_image_dim.to_string()),
            (
                SPEED,
                format!("{:.2}", s.speed)
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_owned(),
            ),
            (
                AUDIO_FADE_IN,
                format!("{:.2}", s.audio_fade_in)
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_owned(),
            ),
            (
                AUDIO_FADE_OUT,
                format!("{:.2}", s.audio_fade_out)
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_owned(),
            ),
            (
                WM_OPACITY,
                format!("{}", (s.watermark_opacity * 100.0).round() as u32),
            ),
            (WM_SCALE, s.watermark_scale_percent.to_string()),
            (WM_MARGIN, s.watermark_margin_px.to_string()),
            (SUB_FONT_SIZE, s.subtitle_font_size.to_string()),
            (SUB_MARGIN_V, s.subtitle_margin_v.to_string()),
            (ICON_RADIUS, s.icon.corner_radius_percent.to_string()),
            (ICON_PADDING, s.icon.padding_percent.to_string()),
            (
                ICON_SIZES,
                s.icon
                    .sizes
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(","),
            ),
            (ALPHA_DILATE, s.texture.alpha_dilation_px.to_string()),
            (AUDIO_SAMPLE_RATE, s.audio_sample_rate.to_string()),
            (AUDIO_HIGHPASS, s.audio_highpass_hz.to_string()),
            (
                LUT_INTENSITY,
                format!("{}", (s.lut_intensity * 100.0).round() as u32),
            ),
            (AUDIO_DELAY_MS, s.audio_delay_ms.to_string()),
            (
                AUDIO_SILENCE_DB,
                format!("{:.1}", s.audio_silence_threshold_db)
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_owned(),
            ),
            (
                VIDEO_FADE_IN,
                format!("{:.2}", s.video_fade_in)
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_owned(),
            ),
            (
                VIDEO_FADE_OUT,
                format!("{:.2}", s.video_fade_out)
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_owned(),
            ),
            (TEXT_WM_TEXT, s.text_watermark.clone()),
            (TEXT_WM_FONT_SIZE, s.text_watermark_font_size.to_string()),
            (TEXT_WM_COLOR, s.text_watermark_color.clone()),
            (
                TEXT_WM_OPACITY,
                format!("{}", (s.text_watermark_opacity * 100.0).round() as u32),
            ),
            (TEXT_WM_MARGIN, s.text_watermark_margin_px.to_string()),
            (
                EXT_AUDIO_VOL,
                format!("{:.1}", s.external_audio_volume_db)
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_owned(),
            ),
        ] {
            self.set_field(index, value, window, cx);
        }
        self.loading = false;
        // Reset per-scope parameter invalid flags while re-validating global OUTPUT & PATTERN
        // so switching files/modes or clicking chips never silently clears an invalid global field.
        self.invalid_fields = [false; FIELD_COUNT];
        self.field_errors = std::array::from_fn(|_| None);
        let mut global_err: Option<String> = None;
        let output = self.value(OUTPUT, cx);
        if !output.trim().is_empty() && !PathBuf::from(&output).is_absolute() {
            let msg = "输出目录必须为绝对路径 / Output folder must be an absolute path".to_owned();
            self.invalid_fields[OUTPUT] = true;
            self.field_errors[OUTPUT] = Some(msg.clone());
            global_err = Some(msg);
        }
        if let Err(e) =
            core::output_name(std::path::Path::new("sample"), &self.value(PATTERN, cx), &s)
        {
            self.invalid_fields[PATTERN] = true;
            self.field_errors[PATTERN] = Some(e.clone());
            if global_err.is_none() {
                global_err = Some(e);
            }
        }
        self.editor_error = global_err;
    }

    pub(super) fn is_field_invalid(&self, index: usize) -> bool {
        self.invalid_fields.get(index).copied().unwrap_or(false)
    }

    pub(super) fn field_label_text(&self, index: usize) -> &'static str {
        match index {
            VALUE => self.text("质量 / 码率 / 目标值", "Quality / Bitrate / Target"),
            HEIGHT => self.text("最大高度", "Max height"),
            WIDTH => self.text("最大宽度", "Max width"),
            FPS => self.text("帧率 (FPS)", "Frame rate (FPS)"),
            AUDIO => self.text("音频码率", "Audio bitrate"),
            PNG => self.text("PNG 压缩等级", "PNG compression level"),
            OUTPUT => self.text("输出目录", "Output directory"),
            PATTERN => self.text("输出命名模板", "Output naming template"),
            TRIM_START => self.text("裁剪起点", "Trim start"),
            TRIM_END => self.text("裁剪终点", "Trim end"),
            IMAGE_TARGET => self.text("图片体积上限", "Image size limit"),
            CROP_TOP => self.text("上裁剪", "Crop top"),
            CROP_BOTTOM => self.text("下裁剪", "Crop bottom"),
            CROP_LEFT => self.text("左裁剪", "Crop left"),
            CROP_RIGHT => self.text("右裁剪", "Crop right"),
            BRIGHTNESS => self.text("亮度", "Brightness"),
            CONTRAST => self.text("对比度", "Contrast"),
            SATURATION => self.text("饱和度", "Saturation"),
            AUDIO_GAIN => self.text("音量增益", "Audio gain"),
            ENCODER_PROFILE => self.text("编码器配置 (Profile)", "Encoder profile"),
            EXTRA_OPTIONS => self.text("额外编码参数", "Extra encoder options"),
            PDF_PAGES => self.text("PDF 页码范围", "PDF page range"),
            PDF_PAGES_PER_FILE => self.text("PDF 每份页数", "PDF pages per file"),
            PDF_DPI => self.text("PDF 渲染 DPI", "PDF render DPI"),
            PDF_QUALITY => self.text("PDF 图像质量", "PDF image quality"),
            PDF_MARGIN => self.text("PDF 页边距", "PDF margin"),
            PDF_WATERMARK => self.text("PDF 水印文字", "PDF watermark text"),
            PDF_MAX_DIM => self.text("PDF 图片最大边长", "PDF max image dimension"),
            SPEED => self.text("播放倍速", "Playback speed"),
            AUDIO_FADE_IN => self.text("音频淡入", "Audio fade-in"),
            AUDIO_FADE_OUT => self.text("音频淡出", "Audio fade-out"),
            WM_OPACITY => self.text("图片水印不透明度", "Watermark opacity"),
            WM_SCALE => self.text("图片水印宽度比例", "Watermark scale"),
            WM_MARGIN => self.text("图片水印边距", "Watermark margin"),
            SUB_FONT_SIZE => self.text("字幕烧录字号", "Subtitle font size"),
            SUB_MARGIN_V => self.text("字幕底部边距", "Subtitle bottom margin"),
            ICON_RADIUS => self.text("图标圆角百分比", "Icon corner radius"),
            ICON_PADDING => self.text("图标内边距留白", "Icon padding"),
            ICON_SIZES => self.text("自定义图标尺寸", "Custom icon sizes"),
            ALPHA_DILATE => self.text("Alpha 边缘扩色", "Alpha edge dilation"),
            AUDIO_SAMPLE_RATE => self.text("音频采样率", "Audio sample rate"),
            AUDIO_HIGHPASS => self.text("高通滤波频率", "Highpass frequency"),
            LUT_INTENSITY => self.text("3D LUT 强度", "3D LUT intensity"),
            AUDIO_DELAY_MS => self.text("音频偏移校正", "Audio sync delay"),
            AUDIO_SILENCE_DB => self.text("静音裁剪阈值", "Silence threshold"),
            VIDEO_FADE_IN => self.text("画面淡入", "Video fade-in"),
            VIDEO_FADE_OUT => self.text("画面淡出", "Video fade-out"),
            TEXT_WM_TEXT => self.text("纯文字水印内容", "Text watermark"),
            TEXT_WM_FONT_SIZE => self.text("文字水印字号", "Text watermark size"),
            TEXT_WM_COLOR => self.text("文字水印颜色", "Text watermark color"),
            TEXT_WM_OPACITY => self.text("文字水印透明度", "Text watermark opacity"),
            TEXT_WM_MARGIN => self.text("文字水印边距", "Text watermark margin"),
            EXT_AUDIO_VOL => self.text("外挂音轨音量", "External audio gain"),
            _ => self.text("处理参数", "Parameter"),
        }
    }

    pub(super) fn invalid_field_entries(&self) -> Vec<(usize, &'static str, String)> {
        let mut items = Vec::new();
        for idx in 0..FIELD_COUNT {
            if self.invalid_fields[idx] {
                let reason = self.field_errors[idx]
                    .clone()
                    .or_else(|| self.editor_error.clone())
                    .unwrap_or_else(|| self.text("输入值无效", "Invalid value").to_owned());
                items.push((idx, self.field_label_text(idx), reason));
            }
        }
        items
    }

    pub(super) fn failed_rows_in_mode(&self) -> Vec<(u64, String, String)> {
        self.rows
            .iter()
            .filter(|r| r.mode == self.mode)
            .filter_map(|r| {
                let RowState::Finished(Outcome::Failed(err)) = &r.state else {
                    return None;
                };
                let name = r
                    .input
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                Some((r.id, name, err.clone()))
            })
            .collect()
    }

    pub(super) fn locate_invalid_field(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_sheet(cx);
        match index {
            OUTPUT | PATTERN => {
                self.expanded_sections.insert("sec-output-settings");
            }
            HEIGHT | WIDTH | CROP_TOP | CROP_BOTTOM | CROP_LEFT | CROP_RIGHT => {
                if self.mode == Mode::Media {
                    self.param_tab = ParamTab::Picture;
                } else if self.mode == Mode::Image {
                    self.expanded_sections.insert("sec-image-picture");
                }
            }
            BRIGHTNESS | CONTRAST | SATURATION | WM_OPACITY | WM_SCALE | WM_MARGIN
            | VIDEO_FADE_IN | VIDEO_FADE_OUT | TEXT_WM_TEXT | TEXT_WM_FONT_SIZE | TEXT_WM_COLOR
            | TEXT_WM_OPACITY | TEXT_WM_MARGIN => {
                if self.mode == Mode::Media {
                    self.param_tab = ParamTab::Filters;
                } else if self.mode == Mode::Image {
                    self.expanded_sections.insert("sec-image-filters");
                }
            }
            LUT_INTENSITY => {
                if self.mode == Mode::Media {
                    self.param_tab = ParamTab::General;
                    self.expanded_sections.insert("sec-media-pro");
                }
            }
            ICON_RADIUS | ICON_PADDING => {
                self.expanded_sections.insert("sec-icon-style");
            }
            ALPHA_DILATE => {
                self.expanded_sections.insert("sec-image-pro");
            }
            FPS | ENCODER_PROFILE | EXTRA_OPTIONS => {
                if self.mode == Mode::Media {
                    self.param_tab = ParamTab::Video;
                }
            }
            AUDIO | AUDIO_SAMPLE_RATE | SUB_FONT_SIZE | SUB_MARGIN_V | EXT_AUDIO_VOL => {
                if self.mode == Mode::Media && !self.current().format.audio_only() {
                    self.param_tab = ParamTab::Audio;
                } else if self.mode == Mode::Audio {
                    self.expanded_sections.insert("sec-audio-advanced");
                }
            }
            AUDIO_GAIN | AUDIO_FADE_IN | AUDIO_FADE_OUT | AUDIO_HIGHPASS | AUDIO_DELAY_MS
            | AUDIO_SILENCE_DB => {
                if self.mode == Mode::Media && !self.current().format.audio_only() {
                    self.param_tab = ParamTab::Audio;
                } else {
                    self.expanded_sections.insert("sec-audio-enhance");
                }
            }
            TRIM_START | TRIM_END | SPEED => {
                if self.mode == Mode::Media {
                    self.param_tab = ParamTab::General;
                    self.expanded_sections.insert("sec-media-trim");
                } else if self.mode == Mode::Audio {
                    self.expanded_sections.insert("sec-audio-trim");
                }
            }
            IMAGE_TARGET | ICON_SIZES => {}
            PDF_PAGES | PDF_PAGES_PER_FILE | PDF_DPI | PDF_QUALITY | PDF_MARGIN | PDF_WATERMARK
            | PDF_MAX_DIM => {
                self.expanded_sections.insert("sec-pdf-advanced");
            }
            VALUE | PNG if self.mode == Mode::Media => {
                self.param_tab = ParamTab::General;
            }
            _ => {}
        }
        if let Some(field) = self.fields.get(index) {
            field.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        }
        cx.notify();
    }

    pub(super) fn locate_failed_row(
        &mut self,
        row_id: u64,
        open_detail: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_sheet(cx);
        let (_, visible) = self.filtered_queue();
        if let Some(pos) = visible.iter().position(|&idx| self.rows[idx].id == row_id) {
            self.queue_scroll
                .scroll_to_item(pos, gpui_kit::ScrollStrategy::Center);
        } else if self.failed_only || !self.applied_search.is_empty() {
            self.applied_search.clear();
            self.failed_only = false;
            self.queue_search.update(cx, |input, cx| {
                input.set_value(String::new(), window, cx);
            });
        }
        if self.editor_error.is_none() {
            self.select(row_id, window, cx);
        } else {
            self.set_selected(Some(row_id), cx);
        }
        if open_detail {
            self.open_details(row_id, window, cx);
        }
        cx.notify();
    }

    pub(super) fn is_section_expanded(&self, key: &'static str) -> bool {
        self.expanded_sections.contains(key)
    }

    pub(super) fn toggle_section(&mut self, key: &'static str, cx: &mut Context<Self>) {
        if !self.expanded_sections.remove(key) {
            self.expanded_sections.insert(key);
        }
        cx.notify();
    }

    pub(super) fn section_for_param_key(&self, key: &'static str) -> Option<&'static str> {
        match key {
            "codec" | "hw_accel" | "stream_copy" | "web_optimize" | "colorspace_bt709" => {
                Some("sec-media-codec")
            }
            "vfr_to_cfr" | "alpha_split" | "hdr_tonemap" | "builtin_look" | "lut_path"
            | "lut_intensity" | "encoder_preset" | "encoder_tune" | "ten_bit"
            | "encoder_profile" | "extra_options"
                if self.mode == Mode::Media =>
            {
                Some("sec-media-pro")
            }
            "trim" | "speed" | "clear_metadata" | "keep_chapters" => match self.mode {
                Mode::Image => Some("sec-image-opts"),
                Mode::Audio => Some("sec-audio-trim"),
                Mode::Pdf => Some("sec-pdf-advanced"),
                Mode::Media => Some("sec-media-trim"),
            },
            "dimensions" | "orientation" | "crop" | "auto_crop" | "aspect_ratio"
                if self.mode == Mode::Image =>
            {
                Some("sec-image-picture")
            }
            "sharpen" | "grayscale" | "color_eq" if self.mode == Mode::Image => {
                Some("sec-image-filters")
            }
            "icon_style" if self.mode == Mode::Image => Some("sec-icon-style"),
            "image_bg_color" | "texture_ops" | "gpu_texture" if self.mode == Mode::Image => {
                Some("sec-image-pro")
            }
            "audio_codec" | "audio_mixdown" | "audio_sample_rate" | "audio_bit_depth"
            | "preserve_cover_art"
                if matches!(self.mode, Mode::Audio | Mode::Media) =>
            {
                Some("sec-audio-advanced")
            }
            "audio_gain"
            | "audio_normalize"
            | "audio_compress"
            | "audio_remove_vocals"
            | "audio_delay_ms"
            | "audio_fade"
            | "audio_trim_silence"
            | "audio_highpass"
                if matches!(self.mode, Mode::Audio | Mode::Media) =>
            {
                Some("sec-audio-enhance")
            }
            "pdf_max_dim" | "pdf_page_layout" if self.mode == Mode::Pdf => Some("sec-pdf-advanced"),
            _ => None,
        }
    }

    pub(super) fn focus_param_search(
        &mut self,
        _: &FocusParamSearch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sheet.is_some() {
            return;
        }
        self.param_search.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        cx.notify();
    }

    fn param_search_matches(&self, raw_query: &str) -> Vec<ParamSearchEntry> {
        let q = raw_query.trim().to_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        const ENTRIES: &[ParamSearchEntry] = &[
            ParamSearchEntry {
                label_zh: "播放倍速 (0.25–4.0×)",
                label_en: "Playback speed (0.25–4.0×)",
                keywords: "倍速 变速 speed fast slow 2x 0.5x",
                mode: None,
                tab: ParamTab::General,
                section: Some("sec-media-trim"),
                field: Some(SPEED),
            },
            ParamSearchEntry {
                label_zh: "片段裁剪 (起点 / 终点)",
                label_en: "Trim start / end",
                keywords: "裁剪 剪辑 起点 终点 trim cut start end",
                mode: None,
                tab: ParamTab::General,
                section: Some("sec-media-trim"),
                field: Some(TRIM_START),
            },
            ParamSearchEntry {
                label_zh: "流复制 (转封装) / 编码器 / GPU",
                label_en: "Stream copy / Codec / GPU accel",
                keywords: "流复制 转封装 编码器 硬件加速 stream copy remux codec h264 h265 hevc av1 vp9 nvenc amf gpu",
                mode: Some(Mode::Media),
                tab: ParamTab::General,
                section: Some("sec-media-codec"),
                field: None,
            },
            ParamSearchEntry {
                label_zh: "3D LUT (.cube) 与强度",
                label_en: "3D LUT (.cube) & intensity",
                keywords: "lut cube 调色 强度 风格 透明 hdr tonemap cfr vfr alpha split",
                mode: Some(Mode::Media),
                tab: ParamTab::General,
                section: Some("sec-media-pro"),
                field: Some(LUT_INTENSITY),
            },
            ParamSearchEntry {
                label_zh: "自动去黑边 / 手动裁切画面",
                label_en: "Auto-crop black bars / Crop margins",
                keywords: "去黑边 自动裁切 裁剪 画面 crop auto black bars aspect 画幅 旋转 缩放 分辨率",
                mode: None,
                tab: ParamTab::Picture,
                section: Some("sec-image-picture"),
                field: Some(CROP_TOP),
            },
            ParamSearchEntry {
                label_zh: "画面淡入 / 淡出",
                label_en: "Video fade in / fade out",
                keywords: "画面淡入 淡出 渐变 黑场 video fade in out",
                mode: Some(Mode::Media),
                tab: ParamTab::Filters,
                section: None,
                field: Some(VIDEO_FADE_IN),
            },
            ParamSearchEntry {
                label_zh: "图片水印 / 不透明度 / 边距",
                label_en: "Image watermark / opacity / margin",
                keywords: "图片水印 logo 水印 透明度 比例 边距 watermark opacity scale margin",
                mode: Some(Mode::Media),
                tab: ParamTab::Filters,
                section: None,
                field: Some(WM_OPACITY),
            },
            ParamSearchEntry {
                label_zh: "纯文字水印 (位置 / 字号 / 颜色)",
                label_en: "Text watermark (pos / size / color)",
                keywords: "文字水印 纯文字 水印 字号 颜色 text watermark font color",
                mode: Some(Mode::Media),
                tab: ParamTab::Filters,
                section: None,
                field: Some(TEXT_WM_TEXT),
            },
            ParamSearchEntry {
                label_zh: "降噪 / 锐化 / 去隔行 / 去色带 / 调色",
                label_en: "Denoise / Sharpen / Deinterlace / Deband / Color EQ",
                keywords: "降噪 锐化 去隔行 去色带 亮度 对比度 饱和度 黑白 denoise sharpen deinterlace deband eq grayscale",
                mode: None,
                tab: ParamTab::Filters,
                section: Some("sec-image-filters"),
                field: Some(BRIGHTNESS),
            },
            ParamSearchEntry {
                label_zh: "10-bit 色深 / 编码预设 / Tune / 高级参数",
                label_en: "10-bit / Encoder preset / Tune / Extra args",
                keywords: "10-bit 10bit 色深 编码速度 preset tune profile extra x264 x265",
                mode: Some(Mode::Media),
                tab: ParamTab::Video,
                section: None,
                field: Some(ENCODER_PROFILE),
            },
            ParamSearchEntry {
                label_zh: "音频淡入 / 淡出",
                label_en: "Audio fade in / fade out",
                keywords: "音频淡入 淡出 淡入淡出 audio fade in out",
                mode: None,
                tab: ParamTab::Audio,
                section: Some("sec-audio-enhance"),
                field: Some(AUDIO_FADE_IN),
            },
            ParamSearchEntry {
                label_zh: "音频偏移校正 (声画同步 ms)",
                label_en: "Audio sync delay (ms)",
                keywords: "偏移 延迟 声画同步 delay offset sync ms av",
                mode: None,
                tab: ParamTab::Audio,
                section: Some("sec-audio-enhance"),
                field: Some(AUDIO_DELAY_MS),
            },
            ParamSearchEntry {
                label_zh: "静音裁剪与阈值 (dB)",
                label_en: "Trim silence & threshold (dB)",
                keywords: "静音 阈值 裁剪 silence trim threshold db",
                mode: None,
                tab: ParamTab::Audio,
                section: Some("sec-audio-enhance"),
                field: Some(AUDIO_SILENCE_DB),
            },
            ParamSearchEntry {
                label_zh: "高通滤波 (低切 Hz) / 响度归一 / 压缩",
                label_en: "Highpass filter (Hz) / Loudnorm / Compressor",
                keywords: "高通 低切 风噪 闷声 响度 归一 压缩 消除人声 highpass hpf hz loudnorm normalize compress vocal",
                mode: None,
                tab: ParamTab::Audio,
                section: Some("sec-audio-enhance"),
                field: Some(AUDIO_HIGHPASS),
            },
            ParamSearchEntry {
                label_zh: "采样率 (Hz) / 声道混音 / 音频码率",
                label_en: "Sample rate (Hz) / Mixdown / Audio bitrate",
                keywords: "采样率 声道 立体声 单声道 码率 sample rate hz 44100 48000 96000 mixdown stereo mono",
                mode: None,
                tab: ParamTab::Audio,
                section: Some("sec-audio-advanced"),
                field: Some(AUDIO_SAMPLE_RATE),
            },
            ParamSearchEntry {
                label_zh: "外挂音轨 (替换 / 混音 / 音量)",
                label_en: "External audio track (replace / mix)",
                keywords: "外挂音轨 配乐 背景音乐 替换 混音 bgm external audio replace mix loop",
                mode: Some(Mode::Media),
                tab: ParamTab::Audio,
                section: None,
                field: Some(EXT_AUDIO_VOL),
            },
            ParamSearchEntry {
                label_zh: "外挂硬字幕 / 软封装字幕 / 字号与边距",
                label_en: "Subtitles burn-in / soft embed / font & margin",
                keywords: "字幕 硬字幕 软字幕 烧录 封装 字号 边距 subtitle srt ass burn embed font margin mkv",
                mode: Some(Mode::Media),
                tab: ParamTab::Audio,
                section: None,
                field: Some(SUB_FONT_SIZE),
            },
            ParamSearchEntry {
                label_zh: "图标尺寸 / 圆角 / 内边距 (ICO / ICNS)",
                label_en: "Icon sizes / corner radius / padding",
                keywords: "图标 圆角 留白 内边距 尺寸 ico icns icon radius padding sizes squircle",
                mode: Some(Mode::Image),
                tab: ParamTab::General,
                section: Some("sec-icon-style"),
                field: Some(ICON_RADIUS),
            },
            ParamSearchEntry {
                label_zh: "Alpha 边缘扩色 / POT / 法线 / GPU 纹理",
                label_en: "Alpha dilation / POT / Normal / GPU texture",
                keywords: "扩色 贴图 纹理 法线 预乘 alpha dilate dilation bleed pot normal dds ktx2 bc1 bc3 mipmap",
                mode: Some(Mode::Image),
                tab: ParamTab::General,
                section: Some("sec-image-pro"),
                field: Some(ALPHA_DILATE),
            },
        ];

        ENTRIES
            .iter()
            .copied()
            .filter(|entry| {
                if let Some(req_mode) = entry.mode
                    && req_mode != self.mode
                {
                    return false;
                }
                if self.mode == Mode::Image && matches!(entry.tab, ParamTab::Audio) {
                    return false;
                }
                if self.mode == Mode::Audio
                    && matches!(
                        entry.tab,
                        ParamTab::Picture | ParamTab::Filters | ParamTab::Video
                    )
                {
                    return false;
                }
                entry.label_zh.to_lowercase().contains(&q)
                    || entry.label_en.to_lowercase().contains(&q)
                    || entry.keywords.contains(&q)
            })
            .take(8)
            .collect()
    }

    fn jump_to_param_search_entry(
        &mut self,
        entry: ParamSearchEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode == Mode::Media
            && !self.current().format.audio_only()
            && self.current().format != Format::Gif
        {
            self.param_tab = entry.tab;
        }
        if let Some(sec) = entry.section {
            let resolved = if sec == "sec-media-trim" && self.mode == Mode::Audio {
                "sec-audio-trim"
            } else {
                sec
            };
            self.expanded_sections.insert(resolved);
        }
        self.param_search
            .update(cx, |input, cx| input.set_value("", window, cx));
        if let Some(idx) = entry.field
            && let Some(field) = self.fields.get(idx)
        {
            field.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        }
        cx.notify();
    }

    fn apply_editor(&mut self, cx: &mut Context<Self>) {
        if self.operation.is_some() {
            return;
        }
        let english = self.english;
        let tr = |zh: &str, en: &str| -> String {
            if english {
                en.to_owned()
            } else {
                zh.to_owned()
            }
        };
        let mut invalid = [false; FIELD_COUNT];
        let mut field_errors: [Option<String>; FIELD_COUNT] = std::array::from_fn(|_| None);
        let mut first_error: Option<String> = None;
        let mut record_err = |field: Option<usize>, msg: String| {
            if let Some(idx) = field
                && idx < FIELD_COUNT
            {
                invalid[idx] = true;
                if field_errors[idx].is_none() {
                    field_errors[idx] = Some(msg.clone());
                }
            }
            if first_error.is_none() {
                first_error = Some(msg);
            }
        };

        let mut s = self.current().clone();
        let parse_u32 = |i: usize,
                         zh_label: &str,
                         en_label: &str|
         -> std::result::Result<u32, (usize, String)> {
            self.value(i, cx).trim().parse::<u32>().map_err(|_| {
                (
                    i,
                    if english {
                        format!("{en_label}: enter a valid integer")
                    } else {
                        format!("{zh_label}：请输入有效整数")
                    },
                )
            })
        };
        let parse_f32 = |i: usize,
                         zh_label: &str,
                         en_label: &str|
         -> std::result::Result<f32, (usize, String)> {
            self.value(i, cx).trim().parse::<f32>().map_err(|_| {
                (
                    i,
                    if english {
                        format!("{en_label}: enter a valid number")
                    } else {
                        format!("{zh_label}：请输入有效数值")
                    },
                )
            })
        };

        if s.format == Format::Pdf {
            s.pdf.page_range = self.value(PDF_PAGES, cx).trim().to_owned();
            if !s.pdf.page_range.is_empty()
                && let Err(err) = core::libff::parse_page_range(&s.pdf.page_range, 100_000)
            {
                record_err(Some(PDF_PAGES), err.to_string());
            }
            s.pdf.watermark_text = self.value(PDF_WATERMARK, cx).trim().to_owned();
            match parse_u32(PDF_PAGES_PER_FILE, "每份页数", "Pages per file") {
                Ok(v) if (1..=10_000).contains(&v) => s.pdf.pages_per_file = v as usize,
                Ok(_) => record_err(
                    Some(PDF_PAGES_PER_FILE),
                    tr("每份页数范围 1–10000", "Pages per file must be 1–10000"),
                ),
                Err((i, m)) => record_err(Some(i), m),
            }
            match parse_u32(PDF_DPI, "渲染 DPI", "Render DPI") {
                Ok(v) if (36..=600).contains(&v) => s.pdf.dpi = v,
                Ok(_) => record_err(Some(PDF_DPI), tr("DPI 范围 36–600", "DPI must be 36–600")),
                Err((i, m)) => record_err(Some(i), m),
            }
            match parse_u32(PDF_QUALITY, "图片质量", "Image quality") {
                Ok(v) if (10..=100).contains(&v) => s.pdf.jpeg_quality = v as u8,
                Ok(_) => record_err(
                    Some(PDF_QUALITY),
                    tr("图片质量范围 10–100", "Quality must be 10–100"),
                ),
                Err((i, m)) => record_err(Some(i), m),
            }
            match parse_f32(PDF_MARGIN, "页边距", "Margin") {
                Ok(v) if v.is_finite() && (0.0..=200.0).contains(&v) => s.pdf.margin_pt = v,
                Ok(_) => record_err(
                    Some(PDF_MARGIN),
                    tr("页边距范围 0–200 pt", "Margin must be 0–200 pt"),
                ),
                Err((i, m)) => record_err(Some(i), m),
            }
            match parse_u32(PDF_MAX_DIM, "图片最大边长", "Max image dimension") {
                Ok(v) if v == 0 || (128..=16_000).contains(&v) => s.pdf.max_image_dim = v,
                Ok(_) => record_err(
                    Some(PDF_MAX_DIM),
                    tr(
                        "最大边长应为 0 或 128–16000",
                        "Max dim must be 0 or 128–16000",
                    ),
                ),
                Err((i, m)) => record_err(Some(i), m),
            }
            if s.pdf.action == core::PdfAction::DeletePages && s.pdf.page_range.is_empty() {
                record_err(
                    Some(PDF_PAGES),
                    tr(
                        "请填写要删除的页码（如 2, 4-6）",
                        "Enter pages to delete (e.g. 2, 4-6)",
                    ),
                );
            }
            if s.pdf.action == core::PdfAction::Watermark
                && s.pdf.watermark_text.is_empty()
                && !s.pdf.page_numbers
                && !s.clear_metadata
            {
                record_err(
                    Some(PDF_WATERMARK),
                    tr(
                        "请输入水印文字或勾选页码",
                        "Enter watermark text or enable page numbers",
                    ),
                );
            }
        } else {
            if !s.format.audio_only() && !s.stream_copy {
                if !matches!(s.format, Format::Png | Format::Gif) {
                    match s.goal {
                        Goal::AudioBitrate => {
                            record_err(
                                Some(VALUE),
                                tr(
                                    "音频码率模式不适用于视频",
                                    "Audio-only bitrate goal is invalid for video",
                                ),
                            );
                        }
                        Goal::Quality(_) => match parse_u32(VALUE, "质量", "Quality") {
                            Ok(v) => {
                                let max_q = if s.format.mode() == Mode::Image {
                                    100
                                } else {
                                    51
                                };
                                let min_q = if s.format.mode() == Mode::Image { 1 } else { 0 };
                                if (min_q..=max_q).contains(&v) {
                                    s.goal = Goal::Quality(v as u8);
                                } else {
                                    record_err(
                                        Some(VALUE),
                                        if english {
                                            format!("Quality must be {min_q}–{max_q}")
                                        } else {
                                            format!("质量范围应为 {min_q}–{max_q}")
                                        },
                                    );
                                }
                            }
                            Err((i, m)) => record_err(Some(i), m),
                        },
                        Goal::Bitrate(_) => match parse_u32(VALUE, "码率", "Bitrate") {
                            Ok(v) if (16..=200_000).contains(&v) => s.goal = Goal::Bitrate(v),
                            Ok(_) => record_err(
                                Some(VALUE),
                                tr("码率范围 16–200000 kb/s", "Bitrate must be 16–200000 kb/s"),
                            ),
                            Err((i, m)) => record_err(Some(i), m),
                        },
                        Goal::SourcePercent(_) => match parse_u32(VALUE, "占比", "Relative size")
                        {
                            Ok(v) if (1..=100).contains(&v) => {
                                s.goal = Goal::SourcePercent(v as u8)
                            }
                            Ok(_) => record_err(
                                Some(VALUE),
                                tr("相对占比范围 1–100%", "Relative ratio must be 1–100%"),
                            ),
                            Err((i, m)) => record_err(Some(i), m),
                        },
                        Goal::TargetMiB(_) => match self.value(VALUE, cx).trim().parse::<f64>() {
                            Ok(v) if v.is_finite() && (0.01..=1_000_000.).contains(&v) => {
                                s.goal = Goal::TargetMiB(v);
                            }
                            _ => record_err(
                                Some(VALUE),
                                tr(
                                    "目标体积范围 0.01–1000000 MiB",
                                    "Target size must be 0.01–1000000 MiB",
                                ),
                            ),
                        },
                    }
                }
                match parse_u32(HEIGHT, "最大高度", "Max height") {
                    Ok(v) if v == 0 || (2..=8192).contains(&v) => s.max_height = v,
                    Ok(_) => record_err(
                        Some(HEIGHT),
                        tr("最大高度应为 0 或 2–8192", "Max height must be 0 or 2–8192"),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                match parse_u32(WIDTH, "最大宽度", "Max width") {
                    Ok(v) if v == 0 || (2..=15360).contains(&v) => s.max_width = v,
                    Ok(_) => record_err(
                        Some(WIDTH),
                        tr(
                            "最大宽度应为 0 或 2–15360",
                            "Max width must be 0 or 2–15360",
                        ),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                for (idx, target, zh_l, en_l) in [
                    (CROP_TOP, &mut s.crop.top, "上裁剪", "Top crop"),
                    (CROP_BOTTOM, &mut s.crop.bottom, "下裁剪", "Bottom crop"),
                    (CROP_LEFT, &mut s.crop.left, "左裁剪", "Left crop"),
                    (CROP_RIGHT, &mut s.crop.right, "右裁剪", "Right crop"),
                ] {
                    match parse_u32(idx, zh_l, en_l) {
                        Ok(v) if v <= 4096 => *target = v,
                        Ok(_) => record_err(
                            Some(idx),
                            if english {
                                format!("{en_l} max is 4096 px")
                            } else {
                                format!("{zh_l} 上限 4096 px")
                            },
                        ),
                        Err((i, m)) => record_err(Some(i), m),
                    }
                }
                match parse_f32(BRIGHTNESS, "亮度", "Brightness") {
                    Ok(v) if v.is_finite() && (-0.5..=0.5).contains(&v) => s.brightness = v,
                    Ok(_) => record_err(
                        Some(BRIGHTNESS),
                        tr("亮度范围 -0.5–0.5", "Brightness must be -0.5..0.5"),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                match parse_f32(CONTRAST, "对比度", "Contrast") {
                    Ok(v) if v.is_finite() && (0.5..=2.0).contains(&v) => s.contrast = v,
                    Ok(_) => record_err(
                        Some(CONTRAST),
                        tr("对比度范围 0.5–2.0", "Contrast must be 0.5..2.0"),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                match parse_f32(SATURATION, "饱和度", "Saturation") {
                    Ok(v) if v.is_finite() && (0.0..=2.0).contains(&v) => s.saturation = v,
                    Ok(_) => record_err(
                        Some(SATURATION),
                        tr("饱和度范围 0.0–2.0", "Saturation must be 0.0..2.0"),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
            }
            if s.format.mode() == Mode::Media && !s.format.audio_only() && !s.stream_copy {
                match parse_u32(FPS, "帧率", "Frame rate") {
                    Ok(v) if v <= 120 => s.fps = v,
                    Ok(_) => record_err(
                        Some(FPS),
                        tr("帧率上限 120 fps", "Frame rate max is 120 fps"),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                s.encoder_profile = self.value(ENCODER_PROFILE, cx).trim().to_owned();
                s.extra_options = self.value(EXTRA_OPTIONS, cx).trim().to_owned();

                match parse_u32(WM_OPACITY, "水印不透明度", "Watermark opacity") {
                    Ok(v) if (5..=100).contains(&v) => s.watermark_opacity = v as f32 / 100.0,
                    Ok(_) => record_err(
                        Some(WM_OPACITY),
                        tr("水印不透明度 5–100%", "Watermark opacity must be 5–100%"),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                match parse_u32(WM_SCALE, "水印宽度比例", "Watermark scale") {
                    Ok(v) if (5..=80).contains(&v) => s.watermark_scale_percent = v,
                    Ok(_) => record_err(
                        Some(WM_SCALE),
                        tr("水印比例范围 5–80%", "Watermark scale must be 5–80%"),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                match parse_u32(WM_MARGIN, "水印边距", "Watermark margin") {
                    Ok(v) if v <= 512 => s.watermark_margin_px = v,
                    Ok(_) => record_err(
                        Some(WM_MARGIN),
                        tr("水印边距上限 512 px", "Watermark margin max is 512 px"),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                match parse_u32(SUB_FONT_SIZE, "字幕字号", "Subtitle font size") {
                    Ok(v) if v == 0 || (10..=120).contains(&v) => s.subtitle_font_size = v,
                    Ok(_) => record_err(
                        Some(SUB_FONT_SIZE),
                        tr(
                            "字幕字号应为 0 或 10–120 px",
                            "Subtitle font size must be 0 or 10–120 px",
                        ),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                match parse_u32(SUB_MARGIN_V, "字幕底边距", "Subtitle bottom margin") {
                    Ok(v) if v <= 512 => s.subtitle_margin_v = v,
                    Ok(_) => record_err(
                        Some(SUB_MARGIN_V),
                        tr("字幕底边距上限 512 px", "Subtitle margin max is 512 px"),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                match parse_u32(LUT_INTENSITY, "LUT 强度", "LUT intensity") {
                    Ok(v) if v <= 100 => s.lut_intensity = v as f32 / 100.0,
                    Ok(_) => record_err(
                        Some(LUT_INTENSITY),
                        tr("LUT 强度范围 0–100%", "LUT intensity must be 0–100%"),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                match self.value(VIDEO_FADE_IN, cx).trim().parse::<f64>() {
                    Ok(v) if v.is_finite() && (0.0..=600.0).contains(&v) => s.video_fade_in = v,
                    _ => record_err(
                        Some(VIDEO_FADE_IN),
                        tr("画面淡入范围 0–600 秒", "Video fade-in must be 0–600 s"),
                    ),
                }
                match self.value(VIDEO_FADE_OUT, cx).trim().parse::<f64>() {
                    Ok(v) if v.is_finite() && (0.0..=600.0).contains(&v) => s.video_fade_out = v,
                    _ => record_err(
                        Some(VIDEO_FADE_OUT),
                        tr("画面淡出范围 0–600 秒", "Video fade-out must be 0–600 s"),
                    ),
                }
                s.text_watermark = self.value(TEXT_WM_TEXT, cx).trim().to_owned();
                match parse_u32(TEXT_WM_FONT_SIZE, "文字水印字号", "Text watermark size") {
                    Ok(v) if (10..=240).contains(&v) => s.text_watermark_font_size = v,
                    Ok(_) => record_err(
                        Some(TEXT_WM_FONT_SIZE),
                        tr(
                            "文字水印字号 10–240 px",
                            "Text watermark font size must be 10–240 px",
                        ),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                let twm_col = self.value(TEXT_WM_COLOR, cx).trim().to_owned();
                if twm_col.is_empty() || core::libff::parse_hex_rgb(&twm_col).is_some() {
                    s.text_watermark_color = if twm_col.is_empty() {
                        "#FFFFFF".to_owned()
                    } else {
                        twm_col
                    };
                } else {
                    record_err(
                        Some(TEXT_WM_COLOR),
                        tr("颜色格式应为 #RRGGBB", "Color must be #RRGGBB"),
                    );
                }
                match parse_u32(TEXT_WM_OPACITY, "文字水印透明度", "Text watermark opacity")
                {
                    Ok(v) if (5..=100).contains(&v) => s.text_watermark_opacity = v as f32 / 100.0,
                    Ok(_) => record_err(
                        Some(TEXT_WM_OPACITY),
                        tr("文字透明度 5–100%", "Text opacity must be 5–100%"),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                match parse_u32(TEXT_WM_MARGIN, "文字水印边距", "Text watermark margin") {
                    Ok(v) if v <= 512 => s.text_watermark_margin_px = v,
                    Ok(_) => record_err(
                        Some(TEXT_WM_MARGIN),
                        tr("文字水印边距上限 512 px", "Text margin max is 512 px"),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                match parse_f32(EXT_AUDIO_VOL, "外挂音轨音量", "External audio volume") {
                    Ok(v) if v.is_finite() && (-40.0..=20.0).contains(&v) => {
                        s.external_audio_volume_db = v
                    }
                    Ok(_) => record_err(
                        Some(EXT_AUDIO_VOL),
                        tr(
                            "外挂音轨音量 -40–+20 dB",
                            "External audio volume must be -40..+20 dB",
                        ),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
            }
            if s.format.mode() == Mode::Media {
                if !s.stream_copy {
                    match self.value(SPEED, cx).trim().parse::<f64>() {
                        Ok(v) if v.is_finite() && (0.25..=4.0).contains(&v) => s.speed = v,
                        _ => record_err(
                            Some(SPEED),
                            tr("播放倍速范围 0.25–4.0×", "Speed must be 0.25–4.0×"),
                        ),
                    }
                }
                match self.value(AUDIO_FADE_IN, cx).trim().parse::<f64>() {
                    Ok(v) if v.is_finite() && (0.0..=600.0).contains(&v) => s.audio_fade_in = v,
                    _ => record_err(
                        Some(AUDIO_FADE_IN),
                        tr("音频淡入范围 0–600 秒", "Audio fade-in must be 0–600 s"),
                    ),
                }
                match self.value(AUDIO_FADE_OUT, cx).trim().parse::<f64>() {
                    Ok(v) if v.is_finite() && (0.0..=600.0).contains(&v) => s.audio_fade_out = v,
                    _ => record_err(
                        Some(AUDIO_FADE_OUT),
                        tr("音频淡出范围 0–600 秒", "Audio fade-out must be 0–600 s"),
                    ),
                }
                match parse_u32(AUDIO_SAMPLE_RATE, "音频采样率", "Sample rate") {
                    Ok(v)
                        if v == 0
                            || [
                                8000, 11025, 16000, 22050, 24000, 32000, 44100, 48000, 88200,
                                96000, 176400, 192000,
                            ]
                            .contains(&v) =>
                    {
                        s.audio_sample_rate = v
                    }
                    Ok(_) => record_err(
                        Some(AUDIO_SAMPLE_RATE),
                        tr(
                            "采样率需为 0 或标准值 (8000–192000 Hz)",
                            "Use 0 or standard sample rate (8000–192000 Hz)",
                        ),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                match parse_u32(AUDIO_HIGHPASS, "高通滤波频率", "Highpass Hz") {
                    Ok(v) if v == 0 || (20..=2000).contains(&v) => s.audio_highpass_hz = v,
                    Ok(_) => record_err(
                        Some(AUDIO_HIGHPASS),
                        tr(
                            "高通频率应为 0 或 20–2000 Hz",
                            "Highpass must be 0 or 20–2000 Hz",
                        ),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                match self.value(AUDIO_DELAY_MS, cx).trim().parse::<i32>() {
                    Ok(v) if (-10_000..=10_000).contains(&v) => s.audio_delay_ms = v,
                    _ => record_err(
                        Some(AUDIO_DELAY_MS),
                        tr(
                            "音频偏移范围 -10000–+10000 ms",
                            "Audio delay must be -10000..+10000 ms",
                        ),
                    ),
                }
                match parse_f32(AUDIO_SILENCE_DB, "静音阈值", "Silence threshold") {
                    Ok(v) if v.is_finite() && (-80.0..=-5.0).contains(&v) => {
                        s.audio_silence_threshold_db = v
                    }
                    Ok(_) => record_err(
                        Some(AUDIO_SILENCE_DB),
                        tr(
                            "静音阈值范围 -80–-5 dB",
                            "Silence threshold must be -80..-5 dB",
                        ),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                match parse_u32(AUDIO, "音频码率", "Audio bitrate") {
                    Ok(v) if (16..=512).contains(&v) => {
                        let effective_mp3 = s.format == Format::Mp3
                            || (s.audio == Audio::Transcode
                                && s.audio_codec == core::AudioCodec::Mp3);
                        if effective_mp3
                            && ![
                                16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256,
                                320,
                            ]
                            .contains(&v)
                        {
                            record_err(
                                Some(AUDIO),
                                tr(
                                    "MP3 需标准码率（最高 320 kb/s）",
                                    "Use a standard MP3 bitrate (up to 320 kb/s)",
                                ),
                            );
                        } else {
                            s.audio_kbps = v;
                        }
                    }
                    Ok(_) => record_err(
                        Some(AUDIO),
                        tr(
                            "音频码率范围 16–512 kb/s",
                            "Audio bitrate must be 16–512 kb/s",
                        ),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                match parse_f32(AUDIO_GAIN, "音量增益", "Audio gain") {
                    Ok(v) if v.is_finite() && (-20.0..=20.0).contains(&v) => s.audio_gain_db = v,
                    Ok(_) => record_err(
                        Some(AUDIO_GAIN),
                        tr("增益范围 -20–+20 dB", "Gain must be -20..+20 dB"),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                let invalid_time = || tr("无效时间格式", "Invalid time format");
                let parse_time = |index: usize| -> core::Result<f64> {
                    let text = self.value(index, cx);
                    let parts: Vec<_> = text.trim().split(':').collect();
                    if parts.len() > 3 {
                        return Err(invalid_time());
                    }
                    parts.into_iter().try_fold(0., |sum, part| {
                        let value = part
                            .replace(',', ".")
                            .parse::<f64>()
                            .map_err(|_| invalid_time())?;
                        if value < 0. || !value.is_finite() {
                            return Err(invalid_time());
                        }
                        Ok(sum * 60. + value)
                    })
                };
                if self.value(TRIM_START, cx).trim().is_empty() {
                    s.trim_start = 0.;
                } else {
                    match parse_time(TRIM_START) {
                        Ok(v) => s.trim_start = v,
                        Err(m) => record_err(Some(TRIM_START), m),
                    }
                }
                if self.value(TRIM_END, cx).trim().is_empty() {
                    s.trim_end = None;
                } else {
                    match parse_time(TRIM_END) {
                        Ok(v) if v > s.trim_start => s.trim_end = Some(v),
                        Ok(_) => {
                            let msg = tr("裁剪终点必须晚于起点", "Trim end must be after start");
                            record_err(Some(TRIM_START), msg.clone());
                            record_err(Some(TRIM_END), msg);
                        }
                        Err(m) => record_err(Some(TRIM_END), m),
                    }
                }
            }
            if s.format == Format::Png {
                match parse_u32(PNG, "PNG 压缩等级", "PNG compression level") {
                    Ok(v) if v <= 9 => s.png_level = v as u8,
                    Ok(_) => record_err(
                        Some(PNG),
                        tr("PNG 压缩等级 0–9", "PNG compression level must be 0–9"),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
            }
            if s.format.mode() == Mode::Image {
                let raw_target = self.value(IMAGE_TARGET, cx);
                let trimmed = raw_target.trim();
                let parsed_target = if trimmed.is_empty() {
                    Ok(0.0)
                } else {
                    trimmed.parse::<f64>()
                };
                match parsed_target {
                    Ok(v) if v.is_finite() && v >= 0. => {
                        let prev = s.image_target_kib;
                        let kib = self.image_target_unit.to_kib(v);
                        s.image_target_kib = kib;
                        // On lossless formats, auto-enable resize when user first sets a size
                        // target so auto-compression can reliably hit the requested size.
                        let is_lossless = matches!(
                            s.format,
                            Format::Png | Format::Bmp | Format::Tiff | Format::Tga | Format::Qoi
                        ) || (s.format == Format::Webp && s.webp_lossless);
                        if prev <= 0.0 && kib > 0.0 && is_lossless {
                            s.allow_image_resize = true;
                        }
                    }
                    _ => record_err(
                        Some(IMAGE_TARGET),
                        match self.image_target_unit {
                            ImageSizeUnit::Kb => tr(
                                "图片目标体积需 >= 0 KB",
                                "Image target size must be >= 0 KB",
                            ),
                            ImageSizeUnit::Mb => tr(
                                "图片目标体积需 >= 0 MB",
                                "Image target size must be >= 0 MB",
                            ),
                        },
                    ),
                }
                match parse_u32(ALPHA_DILATE, "Alpha 扩色", "Alpha dilation") {
                    Ok(v) if v <= 16 => s.texture.alpha_dilation_px = v as u8,
                    Ok(_) => record_err(
                        Some(ALPHA_DILATE),
                        tr("Alpha 扩色范围 0–16 px", "Alpha dilation must be 0–16 px"),
                    ),
                    Err((i, m)) => record_err(Some(i), m),
                }
                if s.format.is_icon_pack() {
                    match parse_u32(ICON_RADIUS, "图标圆角", "Icon radius") {
                        Ok(v) if v <= 50 => s.icon.corner_radius_percent = v as u8,
                        Ok(_) => record_err(
                            Some(ICON_RADIUS),
                            tr("图标圆角范围 0–50%", "Icon corner radius must be 0–50%"),
                        ),
                        Err((i, m)) => record_err(Some(i), m),
                    }
                    match parse_u32(ICON_PADDING, "图标留白", "Icon padding") {
                        Ok(v) if v <= 30 => s.icon.padding_percent = v as u8,
                        Ok(_) => record_err(
                            Some(ICON_PADDING),
                            tr("图标留白范围 0–30%", "Icon padding must be 0–30%"),
                        ),
                        Err((i, m)) => record_err(Some(i), m),
                    }
                    let raw_sizes = self.value(ICON_SIZES, cx);
                    let trimmed = raw_sizes.trim();
                    if trimmed.is_empty() {
                        s.icon.sizes.clear();
                    } else {
                        let max_sz = if s.format == Format::Icns { 1024 } else { 256 };
                        let mut parsed = Vec::new();
                        let mut sizes_ok = true;
                        for part in trimmed.split([',', '，', ' ', ';']) {
                            let p = part.trim();
                            if p.is_empty() {
                                continue;
                            }
                            match p.parse::<u32>() {
                                Ok(v) if (16..=max_sz).contains(&v) => {
                                    if !parsed.contains(&v) {
                                        parsed.push(v);
                                    }
                                }
                                _ => {
                                    sizes_ok = false;
                                    break;
                                }
                            }
                        }
                        if sizes_ok && !parsed.is_empty() {
                            parsed.sort_unstable();
                            s.icon.sizes = parsed;
                        } else {
                            record_err(
                                Some(ICON_SIZES),
                                if english {
                                    format!(
                                        "Icon sizes: comma-separated 16–{max_sz} px (e.g. 16,32,48,256)"
                                    )
                                } else {
                                    format!(
                                        "图标尺寸需为逗号分隔的 16–{max_sz} 像素值（如 16,32,48,256）"
                                    )
                                },
                            );
                        }
                    }
                }
            }
        }

        let output = self.value(OUTPUT, cx);
        if !output.trim().is_empty() && !PathBuf::from(&output).is_absolute() {
            record_err(
                Some(OUTPUT),
                tr(
                    "输出目录必须为绝对路径",
                    "Output folder must be an absolute path",
                ),
            );
        }
        if let Err(e) =
            core::output_name(std::path::Path::new("sample"), &self.value(PATTERN, cx), &s)
        {
            record_err(Some(PATTERN), e);
        }
        drop(record_err);
        if first_error.is_none()
            && let Err(e) = s.validate()
        {
            first_error = Some(e);
        }

        self.invalid_fields = invalid;
        self.field_errors = field_errors;
        if let Some(err) = first_error {
            self.editor_error = Some(err);
        } else {
            *self.current_mut() = s;
            self.editor_error = None;
        }
    }
    fn set_selected(&mut self, next: Option<u64>, cx: &gpui_kit::App) {
        if self.selected != next {
            self.selected = next;
            self.target_switched = cx.background_executor().now();
        }
    }

    fn select(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.apply_editor(cx);
        if self.editor_error.is_some() {
            return;
        }
        self.set_selected(Some(id), cx);
        self.load_editor(window, cx);
        cx.notify();
    }
    pub fn is_english(&self) -> bool {
        self.english
    }

    #[cfg(windows)]
    pub fn attach_system_tray(
        &mut self,
        tray: ffcraft_windows_process::SystemTray,
        rx: mpsc::Receiver<ffcraft_windows_process::TrayAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.system_tray = Some(tray);
        let task = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                let mut actions = Vec::new();
                let mut disconnected = false;
                loop {
                    match rx.try_recv() {
                        Ok(act) => actions.push(act),
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                }
                let updated = this.update_in(cx, |this, window, cx| {
                    if let Some(tray) = &this.system_tray {
                        tray.set_english(this.english);
                        let tip = if this.work_in_flight() {
                            let active = this
                                .rows
                                .iter()
                                .filter(|r| matches!(r.state, RowState::Running))
                                .count();
                            let pct = this
                                .rows
                                .iter()
                                .find(|r| matches!(r.state, RowState::Running))
                                .map(|r| (r.progress * 100.0).round() as u32)
                                .unwrap_or(0);
                            if this.english {
                                format!("FFCraft — Processing ({active} active, {pct}%)")
                            } else {
                                format!("FFCraft — 处理中（{active} 项，{pct}%）")
                            }
                        } else {
                            "FFCraft".to_owned()
                        };
                        tray.set_tooltip(&tip);
                    }
                    for action in actions {
                        use ffcraft_windows_process::TrayAction;
                        match action {
                            TrayAction::ShowWindow => {
                                cx.activate(true);
                                window.activate_window();
                            }
                            TrayAction::SwitchModeMedia => {
                                this.dismiss_sheet(cx);
                                this.change_mode(Mode::Media, window, cx);
                                cx.activate(true);
                                window.activate_window();
                            }
                            TrayAction::SwitchModeAudio => {
                                this.dismiss_sheet(cx);
                                this.change_mode(Mode::Audio, window, cx);
                                cx.activate(true);
                                window.activate_window();
                            }
                            TrayAction::SwitchModeImage => {
                                this.dismiss_sheet(cx);
                                this.change_mode(Mode::Image, window, cx);
                                cx.activate(true);
                                window.activate_window();
                            }
                            TrayAction::SwitchModePdf => {
                                this.dismiss_sheet(cx);
                                this.change_mode(Mode::Pdf, window, cx);
                                cx.activate(true);
                                window.activate_window();
                            }
                            TrayAction::AddFiles => {
                                cx.activate(true);
                                window.activate_window();
                                this.import_files(&ImportFiles, window, cx);
                            }
                            TrayAction::OpenAiStudio => {
                                cx.activate(true);
                                window.activate_window();
                                this.open_ai_assistant(window, cx);
                            }
                            TrayAction::OpenSettings => {
                                cx.activate(true);
                                window.activate_window();
                                this.open_settings(window, cx);
                            }
                            TrayAction::Quit => {
                                this.stop_preview_workers(Some(window));
                                if let Some(cancel) = this.terminal_cancel.take() {
                                    cancel.cancel();
                                }
                                if let Some(cancel) = this.ai_assistant.cancel.take() {
                                    cancel.cancel();
                                }
                                if this.work_in_flight() || this.prompt_task.is_some() {
                                    if let Some(tray) = &this.system_tray {
                                        tray.show_main_window();
                                    }
                                    cx.activate(true);
                                    window.activate_window();
                                    this.closing = true;
                                    this.cancel_workers();
                                    cx.notify();
                                } else {
                                    this.tray_poll_task = None;
                                    this.system_tray = None;
                                    window.remove_window();
                                    return;
                                }
                            }
                        }
                    }
                });
                if updated.is_err() || disconnected {
                    break;
                }
            }
        });
        self.tray_poll_task = Some(task);
    }

    pub fn apply_handoff_path(
        &mut self,
        path: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(windows)]
        if let Some(tray) = &self.system_tray {
            tray.show_main_window();
        }
        if core::WorkspaceHandoff::is_managed_inbox_file(path) {
            if let Some(claimed) = core::WorkspaceHandoff::claim_inbox_file(path) {
                let loaded = core::WorkspaceHandoff::load(&claimed);
                let _ = fs::remove_file(&claimed);
                if let Ok(handoff) = loaded {
                    self.apply_handoff(handoff, window, cx);
                }
            }
        } else if let Ok(handoff) = core::WorkspaceHandoff::load(path) {
            self.apply_handoff(handoff, window, cx);
        }
    }

    pub fn apply_handoff(
        &mut self,
        handoff: core::WorkspaceHandoff,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy() {
            return;
        }
        if self.mode != handoff.mode {
            let old_offset = self.queue_scroll.0.borrow().base_handle.offset();
            self.queue_scroll_offsets.insert(self.mode, old_offset);
            self.mode_direction = if Self::mode_order(handoff.mode) > Self::mode_order(self.mode) {
                1
            } else {
                -1
            };
            self.mode_started = cx.background_executor().now();
            self.mode = handoff.mode;
            let restored = self
                .queue_scroll_offsets
                .get(&handoff.mode)
                .copied()
                .unwrap_or_default();
            self.queue_scroll
                .0
                .borrow()
                .base_handle
                .set_offset(restored);
        }
        self.defaults.insert(handoff.mode, handoff.settings.clone());
        if let Some(dir) = handoff.output_directory {
            self.set_field(OUTPUT, core::display_path(&dir), window, cx);
        }
        if let Some(pattern) = handoff.output_pattern {
            self.set_field(PATTERN, pattern, window, cx);
        }
        if handoff.auto_preview {
            self.preview.expanded = true;
        }

        // Update any handed-off files already present in the queue and select the first match;
        // clear selection before importing new files so `begin_import` seeds from `handoff.settings`.
        let mut to_import = Vec::new();
        let mut matched_row_id = None;
        for path in handoff.files {
            let path = core::strip_windows_verbatim(&path);
            let canonical = core::canonicalize_clean(&path).unwrap_or_else(|_| path.clone());
            if let Some(row) = self.rows.iter().find(|r| {
                r.mode == handoff.mode
                    && (r.input == path
                        || core::canonicalize_clean(&r.input).unwrap_or_else(|_| r.input.clone())
                            == canonical)
            }) {
                self.settings.insert(row.scope, handoff.settings.clone());
                if matched_row_id.is_none() {
                    matched_row_id = Some(row.id);
                }
            } else {
                to_import.push(path);
            }
        }
        self.set_selected(
            if to_import.is_empty() {
                matched_row_id
            } else {
                None
            },
            cx,
        );
        self.load_editor(window, cx);
        let note = handoff.note.trim().to_owned();
        if !to_import.is_empty() {
            self.begin_import(to_import, window, cx);
        }
        self.notice = if note.is_empty() {
            UiMessage::translated(
                "已接收来自 AI / MCP 的工作区任务，可直接查看预览并点击开始处理",
                "Loaded AI / MCP workspace handoff — inspect the preview and click Start when ready",
            )
        } else {
            UiMessage::translated(
                format!("AI / MCP 移交：{note}"),
                format!("AI / MCP handoff: {note}"),
            )
        };
        cx.notify();
    }

    fn pick_aux_file(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.busy() || self.prompt_task.is_some() {
            return;
        }
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        self.prompt_task = Some(cx.spawn_in(window, async move |workspace, cx| {
            let result = selection.await;
            let _ = workspace.update_in(cx, |this, window, cx| {
                this.prompt_task = None;
                if let Ok(Ok(Some(paths))) = result
                    && let Some(path) = paths.into_iter().next()
                {
                    apply(this, path, window, cx);
                }
                cx.notify();
            });
        }));
    }

    fn mode_order(mode: Mode) -> i8 {
        match mode {
            Mode::Media => 0,
            Mode::Audio => 1,
            Mode::Image => 2,
            Mode::Pdf => 3,
        }
    }

    fn change_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() || self.mode == mode {
            return;
        }
        self.apply_editor(cx);
        if self.editor_error.is_some() {
            return;
        }
        gpui_kit::base::apply_system_reduce_motion(cx);
        let old_offset = self.queue_scroll.0.borrow().base_handle.offset();
        self.queue_scroll_offsets.insert(self.mode, old_offset);
        self.mode_direction = if Self::mode_order(mode) > Self::mode_order(self.mode) {
            1
        } else {
            -1
        };
        self.mode_started = cx.background_executor().now();
        self.mode = mode;
        self.multi_selected.clear();
        self.selection_anchor = None;
        let restored = self
            .queue_scroll_offsets
            .get(&mode)
            .copied()
            .unwrap_or_default();
        self.queue_scroll
            .0
            .borrow()
            .base_handle
            .set_offset(restored);
        let next_sel = self.rows.iter().find(|r| r.mode == mode).map(|r| r.id);
        self.set_selected(next_sel, cx);
        self.load_editor(window, cx);
        cx.notify();
    }
    fn change_format(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        // Temporarily stash `subtitle_embed_path` if switching to/from MKV so switching formats
        // to resolve an MKV-only soft-subtitle error is never blocked by pre-switch validation.
        let stashed_embed = if !self.current().subtitle_embed_path.trim().is_empty() {
            Some(std::mem::take(&mut self.current_mut().subtitle_embed_path))
        } else {
            None
        };
        self.apply_editor(cx);
        if self.editor_error.is_some() {
            if let Some(embed) = stashed_embed {
                self.current_mut().subtitle_embed_path = embed;
            }
            return;
        }
        let s = self.current_mut();
        s.format = format;
        if format == Format::Mkv
            && let Some(embed) = stashed_embed
        {
            s.subtitle_embed_path = embed;
        }
        if format.audio_only() || format == Format::Gif {
            s.stream_copy = false;
            s.external_audio_path.clear();
        }
        if format != Format::Mkv {
            s.subtitle_embed_path.clear();
        }
        if format.audio_only() {
            s.max_height = 0;
            s.max_width = 0;
            s.fps = 0;
            s.crop = core::Crop::default();
            s.auto_crop = false;
            s.aspect_ratio = core::AspectRatio::Original;
            s.rotation = core::Rotation::None;
            s.flip_h = false;
            s.flip_v = false;
            s.deinterlace = core::Deinterlace::Off;
            s.denoise = core::Denoise::Off;
            s.sharpen = core::Sharpen::Off;
            s.deband = false;
            s.grayscale = false;
            s.brightness = 0.;
            s.contrast = 1.;
            s.saturation = 1.;
            s.blur_region = None;
            s.video_fade_in = 0.;
            s.video_fade_out = 0.;
            s.watermark_path.clear();
            s.text_watermark.clear();
            s.subtitle_burn_in.clear();
            s.subtitles = core::Subtitles::None;
            s.alpha_split = core::libff::AlphaSplitMode::None;
            s.vfr_to_cfr = false;
            s.hdr_tonemap = core::libff::HdrToneMap::Off;
            s.builtin_look = core::libff::BuiltinLook::None;
            s.lut_path.clear();
            s.audio = Audio::Transcode;
            s.goal = Goal::AudioBitrate;
        } else if s.goal == Goal::AudioBitrate || format == Format::Gif {
            s.goal = Goal::Quality(23);
        }
        s.two_pass &= s.supports_two_pass();
        self.load_editor(window, cx);
        cx.notify();
    }
    fn available_presets(&self) -> Vec<core::Preset> {
        let mut presets: Vec<core::Preset> = self
            .custom_presets
            .iter()
            .filter(|p| p.mode == self.mode)
            .cloned()
            .collect();
        presets.extend(core::builtin_presets(self.mode));
        presets
    }
    fn persist_custom_presets(&self) {
        if let Ok(bytes) = serde_json::to_vec_pretty(&self.custom_presets) {
            let _ = crate::activity::save_preference("presets.json", &bytes);
        }
    }
    fn apply_preset(&mut self, preset: core::Preset, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        *self.current_mut() = preset.settings.clone();
        self.load_editor(window, cx);
        self.notice = UiMessage::translated(
            format!("已应用预设：{}", preset.name_zh),
            format!("Applied preset: {}", preset.name_en),
        );
        cx.notify();
    }
    fn suggested_preset_name(&self) -> String {
        let s = self.current();
        let fmt = s.format.extension().to_uppercase();
        let detail = if s.stream_copy {
            self.text("转封装", "Remux").to_owned()
        } else if s.max_height > 0 {
            format!("{}p", s.max_height)
        } else {
            match s.goal {
                Goal::Quality(q) => format!("Q{q}"),
                Goal::Bitrate(k) => format!("{k}k"),
                Goal::TargetMiB(m) => format!("{m}MiB"),
                Goal::SourcePercent(p) => format!("{p}%"),
                Goal::AudioBitrate => format!("{}k", s.audio_kbps),
            }
        };
        if self.english {
            format!("My {fmt} {detail}")
        } else {
            format!("我的 {fmt} {detail}")
        }
    }
    fn open_preset_manager(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.apply_editor(cx);
        if self.editor_error.is_some() {
            return;
        }
        self.editing_preset_id = None;
        self.preset_error = None;
        let suggested = self.suggested_preset_name();
        self.preset_name_input.update(cx, |input, cx| {
            input.set_value(suggested, window, cx);
        });
        self.preset_note_input.update(cx, |input, cx| {
            input.set_value(String::new(), window, cx);
        });
        self.show_presets_sheet(window, cx);
    }
    fn begin_rename_preset(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preset) = self.custom_presets.iter().find(|p| p.id == id).cloned() else {
            return;
        };
        self.editing_preset_id = Some(id);
        self.preset_error = None;
        let name = preset.label(self.english).to_owned();
        let note = preset.description(self.english).to_owned();
        self.preset_name_input.update(cx, |input, cx| {
            input.set_value(name, window, cx);
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.preset_note_input.update(cx, |input, cx| {
            input.set_value(note, window, cx);
        });
        cx.notify();
    }
    fn cancel_rename_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_preset_id = None;
        self.preset_error = None;
        let suggested = self.suggested_preset_name();
        self.preset_name_input.update(cx, |input, cx| {
            input.set_value(suggested, window, cx);
        });
        self.preset_note_input.update(cx, |input, cx| {
            input.set_value(String::new(), window, cx);
        });
        cx.notify();
    }
    fn submit_preset_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let name = self.preset_name_input.read(cx).value().trim().to_owned();
        let note = self.preset_note_input.read(cx).value().trim().to_owned();
        if name.is_empty() {
            self.preset_error = Some(
                self.text("请输入预设名称", "Please enter a preset name")
                    .to_owned(),
            );
            cx.notify();
            return;
        }
        if name.chars().count() > 48 {
            self.preset_error = Some(
                self.text("预设名称最多 48 个字符", "Preset name max 48 characters")
                    .to_owned(),
            );
            cx.notify();
            return;
        }
        let duplicate = self.custom_presets.iter().any(|p| {
            p.mode == self.mode
                && self.editing_preset_id.as_deref() != Some(p.id.as_str())
                && (p.name_zh.eq_ignore_ascii_case(&name) || p.name_en.eq_ignore_ascii_case(&name))
        });
        if duplicate {
            self.preset_error = Some(
                self.text(
                    "已存在同名自定义预设",
                    "A custom preset with this name already exists",
                )
                .to_owned(),
            );
            cx.notify();
            return;
        }
        if let Some(edit_id) = self.editing_preset_id.take() {
            if let Some(preset) = self.custom_presets.iter_mut().find(|p| p.id == edit_id) {
                preset.name_zh = name.clone();
                preset.name_en = name.clone();
                if !note.is_empty() {
                    preset.description_zh = note.clone();
                    preset.description_en = note;
                }
            }
            self.persist_custom_presets();
            self.notice = UiMessage::translated(
                format!("已重命名预设：{name}"),
                format!("Renamed preset: {name}"),
            );
        } else {
            self.apply_editor(cx);
            if self.editor_error.is_some() {
                self.preset_error = self.editor_error.clone();
                cx.notify();
                return;
            }
            let s = self.current().clone();
            let fmt = s.format.extension().to_uppercase();
            let desc_zh = if note.is_empty() {
                format!("自定义 {fmt} 参数方案")
            } else {
                note.clone()
            };
            let desc_en = if note.is_empty() {
                format!("Custom {fmt} preset")
            } else {
                note
            };
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            let preset = core::Preset {
                id: format!("custom-{}-{stamp}", self.mode as u8),
                name_zh: name.clone(),
                name_en: name.clone(),
                description_zh: desc_zh,
                description_en: desc_en,
                mode: self.mode,
                builtin: false,
                settings: s,
            };
            self.custom_presets.push(preset);
            self.persist_custom_presets();
            self.notice = UiMessage::translated(
                format!("已保存预设：{name}"),
                format!("Saved preset: {name}"),
            );
        }
        self.preset_error = None;
        let suggested = self.suggested_preset_name();
        self.preset_name_input.update(cx, |input, cx| {
            input.set_value(suggested, window, cx);
        });
        self.preset_note_input.update(cx, |input, cx| {
            input.set_value(String::new(), window, cx);
        });
        cx.notify();
    }
    fn update_custom_preset_settings(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.apply_editor(cx);
        if self.editor_error.is_some() {
            self.preset_error = self.editor_error.clone();
            cx.notify();
            return;
        }
        let s = self.current().clone();
        if let Some(preset) = self.custom_presets.iter_mut().find(|p| p.id == id) {
            preset.settings = s;
            let name = preset.label(self.english).to_owned();
            self.persist_custom_presets();
            self.notice = UiMessage::translated(
                format!("已用当前参数更新预设：{name}"),
                format!("Updated preset with current settings: {name}"),
            );
        }
        cx.notify();
    }
    fn delete_custom_preset(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        if let Some(pos) = self.custom_presets.iter().position(|p| p.id == id) {
            let removed = self.custom_presets.remove(pos);
            if self.editing_preset_id.as_deref() == Some(id) {
                self.editing_preset_id = None;
            }
            self.persist_custom_presets();
            let name = removed.label(self.english).to_owned();
            self.notice = UiMessage::translated(
                format!("已删除预设：{name}"),
                format!("Deleted preset: {name}"),
            );
        }
        cx.notify();
    }
    fn reset_current_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        *self.current_mut() = Settings::new(self.mode);
        self.load_editor(window, cx);
        self.notice = UiMessage::translated("已重置为默认参数", "Reset to default parameters");
        cx.notify();
    }
    fn toggle_row_included(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.busy() || self.row_runs.contains_key(&id) {
            return;
        }
        if let Some(row) = self.rows.iter_mut().find(|r| r.id == id) {
            row.included = !row.included;
            cx.notify();
        }
    }

    fn handle_row_click(
        &mut self,
        id: u64,
        modifiers: gpui_kit::Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editing_name == Some(id) {
            return;
        }
        if modifiers.control || modifiers.platform {
            if self.multi_selected.is_empty()
                && let Some(prev) = self.selected
            {
                self.multi_selected.insert(prev);
            }
            if !self.multi_selected.remove(&id) {
                self.multi_selected.insert(id);
            }
            self.selection_anchor = Some(id);
            self.select(id, window, cx);
        } else if modifiers.shift {
            let visible_ids: Vec<u64> = self
                .filtered_queue()
                .1
                .into_iter()
                .map(|i| self.rows[i].id)
                .collect();
            let anchor = self.selection_anchor.or(self.selected).unwrap_or(id);
            if let (Some(a), Some(b)) = (
                visible_ids.iter().position(|&x| x == anchor),
                visible_ids.iter().position(|&x| x == id),
            ) {
                let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                self.multi_selected.clear();
                for &rid in &visible_ids[lo..=hi] {
                    self.multi_selected.insert(rid);
                }
            } else {
                self.multi_selected.insert(id);
            }
            self.select(id, window, cx);
        } else {
            self.multi_selected.clear();
            self.multi_selected.insert(id);
            self.selection_anchor = Some(id);
            self.select(id, window, cx);
        }
    }

    fn clear_multi_selection(&mut self, cx: &mut Context<Self>) {
        self.multi_selected.clear();
        if let Some(sel) = self.selected {
            self.multi_selected.insert(sel);
        }
        cx.notify();
    }

    fn multi_selected_ids_in_mode(&self) -> Vec<u64> {
        self.rows
            .iter()
            .filter(|r| r.mode == self.mode && self.multi_selected.contains(&r.id))
            .map(|r| r.id)
            .collect()
    }

    fn apply_settings_to_multi_selected(&mut self, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.apply_editor(cx);
        if self.editor_error.is_some() {
            return;
        }
        let settings = self.current().clone();
        let mut count = 0usize;
        for row in &self.rows {
            if row.mode == self.mode && self.multi_selected.contains(&row.id) {
                self.settings.insert(row.scope, settings.clone());
                count += 1;
            }
        }
        if count > 0 {
            self.notice = UiMessage::translated(
                format!("已将当前参数复制到 {count} 个选中文件"),
                format!("Copied settings to {count} selected file(s)"),
            );
            cx.notify();
        }
    }

    fn remove_multi_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let targets: HashSet<u64> = self.multi_selected_ids_in_mode().into_iter().collect();
        if targets.is_empty() {
            return;
        }
        let mut removed = 0usize;
        self.rows.retain(|r| {
            let drop_row = targets.contains(&r.id) && !self.row_runs.contains_key(&r.id);
            if drop_row {
                cleanup_thumbnail(r);
                removed += 1;
            }
            !drop_row
        });
        self.multi_selected.clear();
        self.selection_anchor = None;
        if self
            .selected
            .is_some_and(|id| !self.rows.iter().any(|r| r.id == id))
        {
            let next_sel = self.rows.iter().find(|r| r.mode == self.mode).map(|r| r.id);
            self.set_selected(next_sel, cx);
        }
        self.prune();
        self.load_editor(window, cx);
        if removed > 0 {
            self.notice = UiMessage::translated(
                format!("已移除 {removed} 个选中文件"),
                format!("Removed {removed} selected file(s)"),
            );
        }
        cx.notify();
    }

    fn reorder_row(&mut self, dragged_id: u64, target_id: u64, cx: &mut Context<Self>) {
        if self.busy() || dragged_id == target_id {
            return;
        }
        let Some(from_idx) = self
            .rows
            .iter()
            .position(|r| r.id == dragged_id && r.mode == self.mode)
        else {
            return;
        };
        let Some(to_idx) = self
            .rows
            .iter()
            .position(|r| r.id == target_id && r.mode == self.mode)
        else {
            return;
        };
        let item = self.rows.remove(from_idx);
        let insert_idx = to_idx.min(self.rows.len());
        self.rows.insert(insert_idx, item);
        self.queue_sort = QueueSort::Imported;
        cx.notify();
    }

    fn move_row_by(&mut self, id: u64, delta: isize, cx: &mut Context<Self>) {
        if self.busy() || delta == 0 {
            return;
        }
        let mode_indices: Vec<usize> = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| (r.mode == self.mode).then_some(i))
            .collect();
        let Some(pos) = mode_indices
            .iter()
            .position(|&row_idx| self.rows[row_idx].id == id)
        else {
            return;
        };
        let target_pos = pos as isize + delta;
        if target_pos < 0 || target_pos as usize >= mode_indices.len() {
            return;
        }
        self.rows
            .swap(mode_indices[pos], mode_indices[target_pos as usize]);
        self.queue_sort = QueueSort::Imported;
        cx.notify();
    }
    fn toggle_select_all(&mut self, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let all_selected = self
            .rows
            .iter()
            .filter(|r| r.mode == self.mode)
            .all(|r| r.included);
        let next = !all_selected;
        for row in &mut self.rows {
            if row.mode == self.mode && !self.row_runs.contains_key(&row.id) {
                row.included = next;
            }
        }
        cx.notify();
    }
    fn remove_finished(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.rows.retain(|r| {
            let remove = r.mode == self.mode
                && !self.row_runs.contains_key(&r.id)
                && matches!(r.state, RowState::Finished(Outcome::Completed { .. }));
            if remove {
                cleanup_thumbnail(r);
            }
            !remove
        });
        if self
            .selected
            .is_some_and(|id| !self.rows.iter().any(|r| r.id == id))
        {
            let next_sel = self.rows.iter().find(|r| r.mode == self.mode).map(|r| r.id);
            self.set_selected(next_sel, cx);
        }
        self.prune();
        self.load_editor(window, cx);
        cx.notify();
    }
    fn change_goal(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.apply_editor(cx);
        if self.editor_error.is_some() {
            return;
        }
        let goal = match index {
            0 => Goal::Quality(23),
            1 => Goal::Bitrate(2000),
            2 => Goal::TargetMiB(10.),
            _ => Goal::SourcePercent(70),
        };
        let settings = self.current_mut();
        settings.goal = goal;
        settings.two_pass &= settings.supports_two_pass();
        self.load_editor(window, cx);
        cx.notify();
    }
    fn import_files(&mut self, _: &ImportFiles, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt(false, false, window, cx);
    }
    fn prompt(
        &mut self,
        directories: bool,
        output: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy() {
            return;
        }
        self.apply_editor(cx);
        if self.editor_error.is_some() {
            return;
        }
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: !directories,
            directories,
            multiple: !output,
            prompt: Some(self.text("选择路径", "Choose paths").into()),
        });
        self.prompt_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = receiver.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.prompt_task = None;
                if this.closing {
                    if !this.work_in_flight() {
                        window.remove_window();
                    }
                    return;
                }
                match result {
                    Ok(Ok(Some(paths))) if output => {
                        if let Some(path) = paths.first() {
                            this.set_field(OUTPUT, core::display_path(path), window, cx);
                            this.apply_editor(cx);
                        }
                    }
                    Ok(Ok(Some(paths))) => this.begin_import(paths, window, cx),
                    Ok(Ok(None)) => {}
                    other => {
                        this.notice = UiMessage::translated(
                            format!("选择失败：{other:?}"),
                            format!("Dialog failed: {other:?}"),
                        )
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn can_drop_files(&self) -> bool {
        self.editor_error.is_none()
            && !self.closing
            && (!self.busy() || self.pending_drops.is_some())
    }
    fn accept_drop(
        &mut self,
        paths: &gpui_kit::ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.file_drag_seen_at = None;
        let dropped = paths.paths();
        if dropped.is_empty() {
            cx.notify();
            return;
        }
        // When FFCraft AI is open, always attach dropped files directly to the active
        // AI session context so dragging works seamlessly even if the background editor has a
        // validation notice, while also syncing them into the workspace queue when allowed.
        if self.sheet.as_ref().is_some_and(|s| s.is_ai_assistant()) {
            self.attach_ai_files(dropped, cx);
        }
        if !self.can_drop_files() {
            cx.notify();
            return;
        }
        if let Some(pending) = &mut self.pending_drops {
            pending.extend_from_slice(dropped);
        } else {
            self.apply_editor(cx);
            if self.editor_error.is_none() {
                self.begin_import(dropped.to_vec(), window, cx);
            }
        }
    }
    fn mode_display_name(mode: Mode) -> (&'static str, &'static str) {
        match mode {
            Mode::Media => ("影音处理", "Media"),
            Mode::Audio => ("音频处理", "Audio"),
            Mode::Image => ("图片处理", "Image"),
            Mode::Pdf => ("PDF 处理", "PDF"),
        }
    }

    fn begin_import(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if self.operation.is_some() {
            return;
        }
        // Smart mode detection for dropped / picked files:
        // If none of the provided files match the current mode, automatically switch to the
        // matching processing mode (e.g. dropping `.png`/`.jxr` in Media mode -> Image mode,
        // dropping `.pdf` -> PDF mode, dropping `.mp4` in Image mode -> Media mode) so dragging
        // valid media files never feels unresponsive.
        let mut any_matches_current = false;
        let mut inferred_counts = [0usize; 4]; // [Media, Audio, Image, Pdf]
        let mut first_inferred: Option<Mode> = None;
        let mut other_mode_files = 0usize;
        for p in &paths {
            let matches_here = if p.is_dir() {
                core::infer_mode_for_path(p).is_some_and(|m| {
                    m == self.mode
                        || (self.mode == Mode::Pdf && m == Mode::Image)
                        || (self.mode == Mode::Audio && m == Mode::Media)
                        || (self.mode == Mode::Media && m == Mode::Audio)
                })
            } else {
                core::is_supported_in_mode(p, self.mode)
            };
            if matches_here {
                any_matches_current = true;
            } else if let Some(m) = core::infer_mode_for_path(p) {
                other_mode_files += 1;
                first_inferred.get_or_insert(m);
                let idx = match m {
                    Mode::Media => 0,
                    Mode::Audio => 1,
                    Mode::Image => 2,
                    Mode::Pdf => 3,
                };
                inferred_counts[idx] += 1;
            }
        }

        let mut switch_notice: Option<UiMessage> = None;
        if !any_matches_current {
            let max_count = inferred_counts.iter().copied().max().unwrap_or(0);
            if max_count == 0 {
                self.notice = UiMessage::translated(
                    "不支持的文件格式（支持视频、音频、图片及 PDF）",
                    "Unsupported file type (supports video, audio, image, and PDF)",
                );
                cx.notify();
                return;
            }
            let modes = [Mode::Media, Mode::Audio, Mode::Image, Mode::Pdf];
            let target_mode = first_inferred
                .filter(|&m| {
                    let idx = match m {
                        Mode::Media => 0,
                        Mode::Audio => 1,
                        Mode::Image => 2,
                        Mode::Pdf => 3,
                    };
                    inferred_counts[idx] == max_count
                })
                .unwrap_or_else(|| {
                    inferred_counts
                        .iter()
                        .enumerate()
                        .max_by_key(|&(_, c)| *c)
                        .map(|(i, _)| modes[i])
                        .unwrap_or(self.mode)
                });
            if target_mode != self.mode {
                self.change_mode(target_mode, window, cx);
                let (zh, en) = Self::mode_display_name(target_mode);
                let extra = other_mode_files.saturating_sub(max_count);
                switch_notice = Some(if extra > 0 {
                    UiMessage::translated(
                        format!(
                            "已自动切换至「{zh}」模式并导入（另有 {extra} 个其他类型文件需在对应模式处理）"
                        ),
                        format!(
                            "Auto-switched to {en} mode ({extra} file(s) of another type skipped)"
                        ),
                    )
                } else {
                    UiMessage::translated(
                        format!("已根据拖入文件自动切换至「{zh}」模式"),
                        format!("Auto-switched to {en} mode for dropped files"),
                    )
                });
            }
        } else if other_mode_files > 0 {
            let other_mode = first_inferred.unwrap_or(Mode::Media);
            let (zh, en) = Self::mode_display_name(other_mode);
            switch_notice = Some(UiMessage::translated(
                format!("已导入当前模式文件；另有 {other_mode_files} 个文件属于「{zh}」模式"),
                format!(
                    "Imported matching files; {other_mode_files} other file(s) belong to {en} mode"
                ),
            ));
        }

        self.import_seed = self.current().clone();
        self.imported = 0;
        self.skipped = 0;
        self.notice = switch_notice.unwrap_or_default();
        let mode = self.mode;
        let cache = self.media_cache.clone();
        let Some(engine) = self.libff_engine.clone() else {
            self.notice =
                UiMessage::translated("libff 媒体后端不可用", "libff media backend unavailable");
            cx.notify();
            return;
        };
        let cancel = Cancellation::default();
        self.operation = Some(cancel.clone());
        self.pending_drops = Some(Vec::new());
        let (sender, receiver) = mpsc::sync_channel(128);
        let worker = thread::spawn(move || {
            let result = cache.discover_native(paths, mode, &engine, &cancel, |event| {
                #[derive(Clone, Copy)]
                enum ThumbKind {
                    Video,
                    Pdf,
                    Image,
                }
                let thumbnail_req = match &event {
                    ImportEvent::File { path, info, .. }
                        if mode == Mode::Media && info.has_video =>
                    {
                        Some((path.clone(), ThumbKind::Video))
                    }
                    ImportEvent::File { path, info, .. } if mode == Mode::Pdf && info.is_pdf => {
                        Some((path.clone(), ThumbKind::Pdf))
                    }
                    ImportEvent::File { path, info, .. }
                        if mode == Mode::Image || (mode == Mode::Pdf && !info.is_pdf) =>
                    {
                        Some((path.clone(), ThumbKind::Image))
                    }
                    _ => None,
                };
                let _ = sender.send(Message::Import(event));
                if let Some((input, kind)) = thumbnail_req {
                    let thumb = match kind {
                        ThumbKind::Pdf => create_pdf_thumbnail(&engine, &input, &cancel),
                        ThumbKind::Video => create_video_thumbnail(&engine, &input, &cancel),
                        ThumbKind::Image => create_image_thumbnail(&engine, &input, &cancel),
                    };
                    if let Some(thumbnail) = thumb {
                        let _ = sender.send(Message::Thumbnail(input, thumbnail));
                    }
                }
            });
            if let Err(e) = result {
                let _ = sender.send(Message::Notice(e));
            }
        });
        self.watch(None, receiver, worker, window, cx);
    }
    fn accept_import(&mut self, event: ImportEvent) {
        // Cancellation also rejects already-buffered discovery messages.
        if self
            .operation
            .as_ref()
            .is_some_and(Cancellation::is_cancelled)
        {
            return;
        }
        match event {
            ImportEvent::Skipped(reason) => {
                self.skipped += 1;
                self.activity.record(format!("跳过 / Skipped · {reason}"));
                self.notice = reason.into();
            }
            ImportEvent::File { path, root, info } => {
                if (root.is_some() && self.generated.contains(&path))
                    || self
                        .rows
                        .iter()
                        .any(|r| r.mode == self.mode && r.input == path)
                {
                    self.skipped += 1;
                    return;
                }
                let id = self.next_id;
                self.next_id += 1;
                let scope = if let Some(root) = &root {
                    *self
                        .folder_scopes
                        .entry((root.clone(), self.mode))
                        .or_insert(id)
                } else {
                    id
                };
                self.settings.entry(scope).or_insert_with(|| {
                    let mut s = self.import_seed.clone();
                    if self.mode == Mode::Media && !s.format.audio_only() && !info.has_video {
                        s.format = Format::M4a;
                        s.max_height = 0;
                        s.fps = 0;
                        s.goal = Goal::AudioBitrate;
                        s.audio = Audio::Transcode;
                    }
                    s
                });
                if self.activity.detailed {
                    self.activity.record(format!(
                        "导入 / Imported #{id} · {} · {}×{} · {:.2} s · {} B · {} / {}",
                        path.display(),
                        info.width,
                        info.height,
                        info.duration,
                        info.bytes,
                        info.video_codec,
                        info.audio_codec
                    ));
                }
                self.rows.push(Row {
                    mode: self.mode,
                    geometry: Default::default(),
                    id,
                    input: path,
                    thumbnail: None,
                    info,
                    scope,
                    folder: root,
                    included: true,
                    state: RowState::Ready,
                    progress: 0.,
                });
                self.imported += 1;
            }
        }
    }
    fn update_options(
        &mut self,
        change: impl FnOnce(&mut crate::task_options::DesktopOptions),
        cx: &mut Context<Self>,
    ) -> std::io::Result<()> {
        let mut next = self.options.clone();
        change(&mut next);
        next.save()?;
        if self.options.scale != next.scale || self.options.font != next.font {
            crate::design_tokens::apply_typography(&next, cx);
            cx.refresh_windows();
        }
        self.options = next;
        cx.notify();
        Ok(())
    }
    fn start(&mut self, _: &StartBatch, window: &mut Window, cx: &mut Context<Self>) {
        self.prepare_run(|_| true, self.options.confirm, window, cx);
    }
    fn apply_to_all(&mut self, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.apply_editor(cx);
        if self.editor_error.is_some() {
            return;
        }
        let Some(source) = self
            .rows
            .iter()
            .find(|r| Some(r.id) == self.selected && r.folder.is_none())
        else {
            return;
        };
        let settings = self.current().clone();
        let mut count = 0;
        for row in &self.rows {
            if row.id != source.id && row.folder.is_none() && row.mode == self.mode {
                self.settings.insert(row.scope, settings.clone());
                count += 1;
            }
        }
        self.notice = UiMessage::translated(
            format!("已将参数应用到 {count} 个文件"),
            format!("Applied settings to {count} files"),
        );
        cx.notify();
    }
    fn start_matching(
        &mut self,
        matches: impl Fn(&Row) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare_run(matches, false, window, cx);
    }
    fn prepare_run(
        &mut self,
        matches: impl Fn(&Row) -> bool,
        confirm: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy() || self.sheet.is_some() {
            return;
        }
        self.apply_editor(cx);
        if self.editor_error.is_some() {
            return;
        }
        let requests: Vec<_> = self
            .rows
            .iter()
            .filter(|r| {
                r.included
                    && r.mode == self.mode
                    && matches(r)
                    && !self.row_runs.contains_key(&r.id)
            })
            .map(|r| Request {
                id: r.id,
                input: r.input.clone(),
                settings: self.settings[&r.scope].clone(),
            })
            .collect();
        if requests.is_empty() {
            self.notice = if self.row_runs.is_empty() {
                UiMessage::translated("请先导入文件", "Import files first")
            } else {
                UiMessage::translated("没有可追加的文件", "No additional files to process")
            };
            cx.notify();
            return;
        }
        if self.libff_engine.is_none() {
            self.notice =
                UiMessage::translated("libff 媒体后端不可用", "libff media backend unavailable");
            cx.notify();
            return;
        }
        self.run_serial += 1;
        let run = self.run_serial;
        let protected = self
            .rows
            .iter()
            .map(|r| r.input.clone())
            .collect::<Vec<_>>();
        let directory = self.value(OUTPUT, cx);
        let options = OutputOptions {
            directory: if directory.is_empty() {
                None
            } else {
                Some(directory.into())
            },
            pattern: self.value(PATTERN, cx),
        };
        self.notice = UiMessage::default();
        gpui_kit::base::apply_system_reduce_motion(cx);
        let batch = PendingRun {
            id: run,
            requests,
            protected,
            options,
        };
        if confirm {
            self.review_batch(batch, window, cx);
        } else {
            self.submit_batch(batch, window, cx);
        }
        cx.notify();
    }

    fn submit_batch(&mut self, batch: PendingRun, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        if self.running.is_empty() {
            self.run_started = now;
        }
        let run = batch.id;
        self.reports.insert(
            run,
            BatchReport {
                expected: batch.requests.len(),
                started: std::time::Instant::now(),
                elapsed: Duration::ZERO,
                results: Vec::new(),
            },
        );
        for request in &batch.requests {
            self.row_runs.insert(request.id, run);
            if self.activity.detailed {
                self.activity.record(format!(
                    "排队 / Queued {run}#{} · {} · {:?}",
                    request.id,
                    request.input.display(),
                    request.settings
                ));
            }
        }
        for row in &mut self.rows {
            if self.row_runs.get(&row.id) == Some(&run) {
                row.state = RowState::Queued;
                row.progress = 0.;
            }
        }
        self.pending.push_back(batch);
        self.dispatch(window, cx);
        cx.notify();
    }
    fn dispatch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while self.running.len() < self.run_limit {
            let Some(batch) = self.pending.pop_front() else {
                break;
            };
            let engine = self
                .libff_engine
                .as_ref()
                .expect("engine validated at submission")
                .clone();
            let run = batch.id;
            let cancel = Cancellation::default();
            self.running.insert(run, cancel.clone());
            let outputs = self.outputs.clone();
            let (sender, receiver) = mpsc::sync_channel(128);
            let worker = thread::spawn(move || {
                let mut plan =
                    core::plan(batch.requests, &batch.protected, &batch.options, &cancel);
                let _reservation = outputs.reserve(&mut plan);
                core::execute_native(plan, &engine, &cancel, |event| {
                    let _ = sender.send(Message::Execution(run, event));
                });
            });
            self.watch(Some(run), receiver, worker, window, cx);
        }
    }
    fn cancel_workers(&mut self) {
        self.pending_drops = None;
        for cancel in self
            .operation
            .iter()
            .chain(self.running.values())
            .chain(self.terminal_cancel.iter())
            .chain(self.ai_assistant.cancel.iter())
        {
            cancel.cancel();
        }
        while let Some(batch) = self.pending.pop_front() {
            for r in batch.requests {
                self.apply_event(batch.id, Event::Finished(r.id, Outcome::Cancelled));
            }
        }
    }
    fn cancel(&mut self, _: &CancelWork, _: &mut Window, cx: &mut Context<Self>) {
        self.cancel_workers();
        self.announce_reports(cx);
        cx.notify();
    }
    fn apply_event(&mut self, run: u64, event: Event) {
        let id = match &event {
            Event::Started(id) | Event::Progress(id, _) | Event::Finished(id, _) => *id,
        };
        if self.row_runs.get(&id) != Some(&run) {
            return;
        }
        if let Some(row) = self.rows.iter_mut().find(|r| r.id == id) {
            if matches!(row.state, RowState::Finished(_)) {
                return;
            }
            match event {
                Event::Started(_) => {
                    self.activity.record(format!(
                        "开始 / Started {run}#{id} · {}",
                        row.input.display()
                    ));
                    row.state = RowState::Running;
                    row.progress = 0.;
                }
                Event::Progress(_, value) => {
                    if matches!(row.state, RowState::Running) {
                        row.progress = value;
                    }
                }
                Event::Finished(_, outcome) => {
                    let result = match &outcome {
                        Outcome::Completed {
                            output,
                            bytes,
                            warning,
                        } => {
                            let warning = warning
                                .as_deref()
                                .map(|w| format!(" · 警告 / Warning: {w}"))
                                .unwrap_or_default();
                            format!(
                                "完成 / Completed · {} · {bytes} B{warning}",
                                output.display()
                            )
                        }
                        Outcome::Failed(error) => format!("失败 / Failed · {error}"),
                        Outcome::Cancelled => "已取消 / Cancelled".into(),
                    };
                    self.activity
                        .record(format!("{run}#{id} · {} · {result}", row.input.display()));
                    self.row_runs.remove(&id);
                    if let Outcome::Completed { output, .. } = &outcome {
                        self.generated.insert(output.clone());
                        row.progress = 1.;
                    }
                    if let Some(report) = self.reports.get_mut(&run) {
                        report.results.push((row.input.clone(), outcome.clone()));
                        if report.results.len() == report.expected {
                            report.elapsed = report.started.elapsed();
                            self.completed_runs.push_back(run);
                        }
                    }
                    row.state = RowState::Finished(outcome);
                }
            }
        }
    }
    fn watch(
        &mut self,
        run: Option<u64>,
        receiver: Receiver<Message>,
        worker: thread::JoinHandle<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let mut worker = Some(worker);
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let done = worker.as_ref().is_some_and(|w| w.is_finished());
                let failed = done && worker.take().unwrap().join().is_err();
                let events: Vec<_> = if done {
                    receiver.try_iter().collect()
                } else {
                    receiver.try_iter().take(128).collect()
                };
                if this
                    .update_in(cx, |this, window, cx| {
                        for event in events {
                            match event {
                                Message::Import(e) => this.accept_import(e),
                                Message::Renamed(old, result) => match result {
                                    Ok(new) => this.apply_rename(old, new),
                                    Err(error) => {
                                        this.notice = error.clone().into();
                                        this.name_error = Some(error);
                                    }
                                },
                                Message::Thumbnail(input, thumbnail) => {
                                    if let Some(row) = this
                                        .rows
                                        .iter_mut()
                                        .find(|r| r.mode == this.mode && r.input == input)
                                        && let Ok(path) = thumbnail.keep()
                                    {
                                        cleanup_thumbnail(row);
                                        row.thumbnail = Some(path);
                                    }
                                }
                                Message::Execution(run, e) => this.apply_event(run, e),
                                Message::Notice(e) => {
                                    this.activity.record(e.clone());
                                    this.notice = e.into();
                                }
                            }
                        }
                        if done {
                            if failed {
                                this.notice = UiMessage::translated(
                                    "后台任务异常",
                                    "Background worker failed",
                                );
                                this.activity
                                    .record(this.notice.text(this.english).to_owned());
                            }
                            if let Some(run) = run {
                                this.running.remove(&run);
                                // A panicking worker may never have sent its remaining terminal events.
                                let unfinished: Vec<_> = this
                                    .row_runs
                                    .iter()
                                    .filter_map(|(&id, &owner)| (owner == run).then_some(id))
                                    .collect();
                                for id in unfinished {
                                    this.apply_event(
                                        run,
                                        Event::Finished(
                                            id,
                                            Outcome::Failed(
                                                "后台任务异常 / Background worker failed".into(),
                                            ),
                                        ),
                                    );
                                }
                                this.dispatch(window, cx);
                            } else {
                                this.operation = None;
                                if let Some(paths) = this.pending_drops.take()
                                    && !paths.is_empty()
                                {
                                    this.begin_import(paths, window, cx);
                                }
                            }
                            if this.selected.is_none() {
                                let next_sel =
                                    this.rows.iter().find(|r| r.mode == this.mode).map(|r| r.id);
                                this.set_selected(next_sel, cx);
                                this.load_editor(window, cx);
                            }
                            if this.closing && !this.work_in_flight() && this.prompt_task.is_none()
                            {
                                window.remove_window();
                            }
                        }
                        this.announce_reports(cx);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
                if done {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
    fn preview(&self, cx: &Context<Self>) -> String {
        let s = self.current();
        let dir_text = self.value(OUTPUT, cx);
        let out_dir = (!dir_text.trim().is_empty()).then(|| PathBuf::from(dir_text.trim()));
        let pattern = self.value(PATTERN, cx);

        // Multi-input PDF merge / images-to-pdf preview lists all checked inputs in queue order.
        if self.mode == Mode::Pdf && s.pdf.action.combines_multiple_inputs() {
            let checked: Vec<&Row> = self
                .rows
                .iter()
                .filter(|r| r.mode == Mode::Pdf && r.included)
                .collect();
            if checked.len() >= 2 {
                let quote_arg = |raw: &str| -> String {
                    let needs_quote = raw.is_empty()
                        || raw.chars().any(|c| {
                            c.is_whitespace() || matches!(c, '\'' | '"' | ';' | '&' | '|' | '$')
                        });
                    if needs_quote {
                        format!("\"{}\"", raw.replace('"', "\\\""))
                    } else {
                        raw.to_owned()
                    }
                };
                let mut parts = vec![
                    "ffc".to_owned(),
                    "pdf".to_owned(),
                    s.pdf.action.as_str().to_owned(),
                ];
                for row in &checked {
                    parts.push(quote_arg(&core::display_path(&row.input)));
                }
                if let Some(dir) = &out_dir {
                    parts.push("--out-dir".into());
                    parts.push(quote_arg(&core::display_path(dir)));
                }
                if s.pdf.action == core::PdfAction::FromImages {
                    let sz = match s.pdf.page_size {
                        core::libff::PdfPageSize::FitImage => "fit",
                        core::libff::PdfPageSize::A4 => "a4",
                        core::libff::PdfPageSize::Letter => "letter",
                    };
                    parts.push("--page-size".into());
                    parts.push(sz.into());
                    let ori = match s.pdf.orientation {
                        core::libff::PdfOrientation::Auto => "auto",
                        core::libff::PdfOrientation::Portrait => "portrait",
                        core::libff::PdfOrientation::Landscape => "landscape",
                    };
                    if ori != "auto" {
                        parts.push("--orientation".into());
                        parts.push(ori.into());
                    }
                    if s.pdf.margin_pt > 0.0 {
                        parts.push("--margin".into());
                        parts.push(format!("{:.0}", s.pdf.margin_pt));
                    }
                    parts.push("--quality".into());
                    parts.push(s.pdf.jpeg_quality.to_string());
                }
                if s.clear_metadata {
                    parts.push("--clear-metadata".into());
                }
                return parts.join(" ");
            }
        }

        let Some(row) = self
            .selected
            .and_then(|id| self.rows.iter().find(|r| r.id == id))
        else {
            return self
                .text(
                    "选择队列文件以查看 ffc 命令结构（或切到「终端」直接运行命令）",
                    "Select a queued file to inspect the ffc command (or switch to Terminal)",
                )
                .into();
        };
        core::fft_command_preview(&row.input, out_dir.as_deref(), &pattern, s).unwrap_or_else(|e| e)
    }

    fn push_terminal_line(&mut self, kind: TerminalLineKind, text: impl Into<String>) {
        self.terminal_lines.push_back(TerminalLine {
            kind,
            text: text.into(),
        });
        while self.terminal_lines.len() > 200 {
            self.terminal_lines.pop_front();
        }
    }

    pub(super) fn detected_external_agent_count(&self) -> usize {
        self.ai_assistant
            .agents
            .iter()
            .filter(|a| a.kind != core::AiAgentKind::Builtin && a.is_available())
            .count()
    }

    pub(super) fn open_ai_assistant(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ai_assistant.agent_menu_open = false;
        self.ai_assistant.picker_open = false;
        self.ai_assistant.renaming_session_id = None;
        gpui_kit::base::TextSelection::clear(window, cx);
        self.prune_ai_chat_history(cx);
        if self.ai_assistant.agents.is_empty() && !self.ai_assistant.probing {
            self.refresh_ai_agents_async(cx);
        }
        self.refresh_mcp_overview(cx);
        self.refresh_mcp_events_async(cx);
        self.show_ai_assistant_sheet(window, cx);
        self.ai_assistant.chat_scroll_to_bottom_pending.set(true);
        self.ai_assistant
            .prompt_input
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
    }

    pub(super) fn set_ai_chat_retention(
        &mut self,
        retention: crate::activity::LogRetention,
        cx: &mut Context<Self>,
    ) -> std::io::Result<()> {
        crate::ai_history::save_retention(retention)?;
        self.ai_assistant.chat_retention = retention;
        self.prune_ai_chat_history(cx);
        cx.notify();
        Ok(())
    }

    pub(super) fn save_ai_store_async(&self, cx: &mut Context<Self>) {
        #[cfg(test)]
        {
            let _ = cx;
            let _ = crate::ai_history::save_store(&self.ai_assistant.store);
        }
        #[cfg(not(test))]
        {
            let snapshot = self.ai_assistant.store.clone();
            cx.background_executor()
                .spawn(async move {
                    let _ = crate::ai_history::save_store(&snapshot);
                })
                .detach();
        }
    }

    pub(super) fn new_ai_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target_group = match self.ai_assistant.group_filter {
            Some(Some(gid)) => Some(gid),
            _ => None,
        };
        self.new_ai_session_in_group(target_group, window, cx);
    }

    pub(super) fn new_ai_session_in_group(
        &mut self,
        group_id: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let agent_id = Some(self.ai_assistant.selected_agent.id().to_owned());
        self.ai_assistant
            .store
            .create_session_in_group(agent_id, group_id);
        self.ai_assistant.renaming_session_id = None;
        self.ai_assistant.renaming_group_id = None;
        self.ai_assistant.moving_session_id = None;
        self.ai_assistant.editing_user_msg_id = None;
        self.close_ai_path_picker(cx);
        self.ai_assistant.agent_menu_open = false;
        self.ai_assistant.session_switched_at = cx.background_executor().now();
        self.save_ai_store_async(cx);
        self.ai_assistant.chat_scroll_to_bottom_pending.set(true);
        self.ai_assistant
            .prompt_input
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
        cx.notify();
    }

    pub(super) fn create_ai_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let default_name = if self.english {
            format!("Project {}", self.ai_assistant.store.groups.len() + 1)
        } else {
            format!("项目组 {}", self.ai_assistant.store.groups.len() + 1)
        };
        let gid = self.ai_assistant.store.create_group(default_name, None);
        self.ai_assistant.group_filter = None;
        self.ai_assistant.moving_session_id = None;
        self.save_ai_store_async(cx);
        self.begin_rename_ai_group(gid, window, cx);
    }

    pub(super) fn create_ai_group_and_move_session(
        &mut self,
        session_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let default_name = if self.english {
            format!("Project {}", self.ai_assistant.store.groups.len() + 1)
        } else {
            format!("项目组 {}", self.ai_assistant.store.groups.len() + 1)
        };
        let gid = self.ai_assistant.store.create_group(default_name, None);
        self.ai_assistant
            .store
            .move_session_to_group(session_id, Some(gid));
        self.ai_assistant.group_filter = None;
        self.ai_assistant.moving_session_id = None;
        self.save_ai_store_async(cx);
        self.begin_rename_ai_group(gid, window, cx);
    }

    pub(super) fn begin_rename_ai_group(
        &mut self,
        group_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(group) = self
            .ai_assistant
            .store
            .groups
            .iter()
            .find(|g| g.id == group_id)
        else {
            return;
        };
        let current_name = group.display_name(self.english);
        self.ai_assistant.sidebar_open = true;
        if window.viewport_size().width < gpui_kit::px(1020.) {
            self.ai_assistant.inspector_open = false;
        }
        self.ai_assistant.renaming_session_id = None;
        self.ai_assistant.moving_session_id = None;
        self.ai_assistant.renaming_group_id = Some(group_id);
        self.ai_assistant
            .rename_group_input
            .update(cx, |input, cx| input.set_value(current_name, window, cx));
        self.ai_assistant
            .rename_group_input
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
        cx.notify();
    }

    pub(super) fn commit_rename_ai_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group_id) = self.ai_assistant.renaming_group_id.take() else {
            return;
        };
        let next_name = self
            .ai_assistant
            .rename_group_input
            .read(cx)
            .value()
            .trim()
            .to_owned();
        if !next_name.is_empty() && self.ai_assistant.store.rename_group(group_id, next_name) {
            self.save_ai_store_async(cx);
        }
        self.ai_assistant
            .prompt_input
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
        cx.notify();
    }

    pub(super) fn cancel_rename_ai_group(&mut self, cx: &mut Context<Self>) {
        if self.ai_assistant.renaming_group_id.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn toggle_ai_group_collapsed(&mut self, group_id: u64, cx: &mut Context<Self>) {
        if self.ai_assistant.store.toggle_group_collapsed(group_id) {
            self.save_ai_store_async(cx);
            cx.notify();
        }
    }

    pub(super) fn cycle_ai_group_color(&mut self, group_id: u64, cx: &mut Context<Self>) {
        if self.ai_assistant.store.cycle_group_color(group_id) {
            self.save_ai_store_async(cx);
            cx.notify();
        }
    }

    pub(super) fn delete_ai_group(&mut self, group_id: u64, cx: &mut Context<Self>) {
        if self.ai_assistant.renaming_group_id == Some(group_id) {
            self.ai_assistant.renaming_group_id = None;
        }
        if self.ai_assistant.group_filter == Some(Some(group_id)) {
            self.ai_assistant.group_filter = None;
        }
        if self.ai_assistant.store.delete_group(group_id) {
            self.save_ai_store_async(cx);
            self.notice = UiMessage::translated(
                "已删除分组，组内对话已保留并归入未分组",
                "Group deleted; conversations safely moved to Ungrouped",
            );
            cx.notify();
        }
    }

    pub(super) fn toggle_ai_move_session_menu(&mut self, session_id: u64, cx: &mut Context<Self>) {
        if self.ai_assistant.moving_session_id == Some(session_id) {
            self.ai_assistant.moving_session_id = None;
        } else {
            self.ai_assistant.moving_session_id = Some(session_id);
        }
        cx.notify();
    }

    pub(super) fn close_ai_move_session_menu(&mut self, cx: &mut Context<Self>) {
        if self.ai_assistant.moving_session_id.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn move_ai_session_to_group(
        &mut self,
        session_id: u64,
        group_id: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        self.ai_assistant.moving_session_id = None;
        if self
            .ai_assistant
            .store
            .move_session_to_group(session_id, group_id)
        {
            self.save_ai_store_async(cx);
            cx.notify();
        }
    }

    pub(super) fn set_ai_group_filter(
        &mut self,
        filter: Option<Option<u64>>,
        cx: &mut Context<Self>,
    ) {
        self.ai_assistant.group_filter = filter;
        self.ai_assistant.moving_session_id = None;
        cx.notify();
    }

    pub(super) fn begin_edit_ai_user_message(
        &mut self,
        msg_id: u64,
        text: String,
        attachments: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ai_assistant.running {
            return;
        }
        self.ai_assistant.editing_user_msg_id = Some(msg_id);
        for path in attachments {
            if !self.ai_assistant.attached_files.contains(&path) {
                self.ai_assistant.attached_files.push(path);
            }
        }
        self.ai_assistant
            .prompt_input
            .update(cx, |input, cx| input.set_value(text, window, cx));
        self.ai_assistant
            .prompt_input
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
        cx.notify();
    }

    pub(super) fn cancel_edit_ai_user_message(&mut self, cx: &mut Context<Self>) {
        if self.ai_assistant.editing_user_msg_id.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn handle_ai_composer_paste(
        &mut self,
        clipboard: &ClipboardItem,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.ai_assistant.running {
            return false;
        }
        let mut pasted_paths: Vec<PathBuf> = Vec::new();
        for entry in &clipboard.entries {
            match entry {
                gpui_kit::ClipboardEntry::ExternalPaths(ext) => {
                    for p in ext.paths() {
                        if p.exists() && !pasted_paths.contains(p) {
                            pasted_paths.push(p.clone());
                        }
                    }
                }
                gpui_kit::ClipboardEntry::Image(img) => {
                    if !img.bytes.is_empty()
                        && let Ok(dir) = crate::activity::data_dir()
                    {
                        let clip_dir = dir.join("ai-clipboard");
                        if fs::create_dir_all(&clip_dir).is_ok() {
                            let ext = match img.format {
                                gpui_kit::ImageFormat::Png => "png",
                                gpui_kit::ImageFormat::Jpeg => "jpg",
                                gpui_kit::ImageFormat::Webp => "webp",
                                gpui_kit::ImageFormat::Gif => "gif",
                                gpui_kit::ImageFormat::Svg => "svg",
                                gpui_kit::ImageFormat::Bmp => "bmp",
                                _ => "png",
                            };
                            let ts = crate::ai_history::now_unix_ms();
                            let out_path =
                                clip_dir.join(format!("clipboard-{ts}-{}.{ext}", img.id));
                            if fs::write(&out_path, &img.bytes).is_ok() {
                                pasted_paths.push(out_path);
                            }
                        }
                    }
                }
                gpui_kit::ClipboardEntry::String(s) => {
                    if !pasted_paths.is_empty() {
                        continue;
                    }
                    let lines: Vec<&str> = s
                        .text()
                        .lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .collect();
                    if !lines.is_empty() && lines.len() <= 24 {
                        let resolved: Vec<PathBuf> = lines
                            .iter()
                            .map(|l| l.trim_matches(|c| matches!(c, '"' | '\'')))
                            .map(PathBuf::from)
                            .filter(|p| p.is_absolute() && p.is_file())
                            .collect();
                        if resolved.len() == lines.len() {
                            pasted_paths.extend(resolved);
                        }
                    }
                }
            }
        }
        if pasted_paths.is_empty() {
            return false;
        }
        self.attach_ai_files(&pasted_paths, cx);
        true
    }

    pub(super) fn sync_ai_recommended_settings(
        &mut self,
        msg_id: u64,
        sync: crate::ai_history::RecommendedSettingsSync,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy() {
            self.notice = UiMessage::translated(
                "当前有批处理正在运行，完成后再同步参数",
                "Batch is running; sync parameters after it finishes",
            );
            cx.notify();
            return;
        }
        if self.mode != sync.mode {
            let old_offset = self.queue_scroll.0.borrow().base_handle.offset();
            self.queue_scroll_offsets.insert(self.mode, old_offset);
            self.mode_direction = if Self::mode_order(sync.mode) > Self::mode_order(self.mode) {
                1
            } else {
                -1
            };
            self.mode_started = cx.background_executor().now();
            self.mode = sync.mode;
            self.param_tab = ParamTab::General;
            self.multi_selected.clear();
            self.selection_anchor = None;
            let restored = self
                .queue_scroll_offsets
                .get(&sync.mode)
                .copied()
                .unwrap_or_default();
            self.queue_scroll
                .0
                .borrow()
                .base_handle
                .set_offset(restored);
            let next_sel = self.rows.iter().find(|r| r.mode == sync.mode).map(|r| r.id);
            self.set_selected(next_sel, cx);
        }
        *self.current_mut() = sync.settings;
        self.load_editor(window, cx);
        self.ai_assistant.synced_msg_id = Some(msg_id);
        let tags = sync.summary_tags.join(" · ");
        self.notice = UiMessage::translated(
            format!("已填入参数检验器（可微调）：{tags}"),
            format!("Synced to Inspector for fine-tuning: {tags}"),
        );
        self.ai_assistant.synced_feedback_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2200))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.ai_assistant.synced_msg_id == Some(msg_id) {
                    this.ai_assistant.synced_msg_id = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub(super) fn select_ai_session(
        &mut self,
        session_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ai_assistant.store.active_session_id == session_id {
            return;
        }
        if !self
            .ai_assistant
            .store
            .sessions
            .iter()
            .any(|s| s.id == session_id)
        {
            return;
        }
        self.ai_assistant.store.active_session_id = session_id;
        self.ai_assistant.renaming_session_id = None;
        self.ai_assistant.renaming_group_id = None;
        self.ai_assistant.moving_session_id = None;
        self.ai_assistant.editing_user_msg_id = None;
        self.close_ai_path_picker(cx);
        self.ai_assistant.agent_menu_open = false;
        self.ai_assistant.session_switched_at = cx.background_executor().now();
        self.save_ai_store_async(cx);
        self.ai_assistant.chat_scroll_to_bottom_pending.set(true);
        self.ai_assistant
            .prompt_input
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
        cx.notify();
    }

    pub(super) fn delete_ai_session(&mut self, session_id: u64, cx: &mut Context<Self>) {
        if self.ai_assistant.running && self.ai_assistant.active_run_session_id == Some(session_id)
        {
            return;
        }
        if self.ai_assistant.renaming_session_id == Some(session_id) {
            self.ai_assistant.renaming_session_id = None;
        }
        if self.ai_assistant.moving_session_id == Some(session_id) {
            self.ai_assistant.moving_session_id = None;
        }
        if self.ai_assistant.store.active_session_id == session_id {
            self.ai_assistant.editing_user_msg_id = None;
        }
        if self.ai_assistant.store.delete_session(session_id) {
            self.ai_assistant
                .markdown_views
                .borrow_mut()
                .retain(|&(sid, _), _| sid != session_id);
            self.save_ai_store_async(cx);
            cx.notify();
        }
    }

    pub(super) fn toggle_pin_ai_session(&mut self, session_id: u64, cx: &mut Context<Self>) {
        if let Some(session) = self.ai_assistant.store.session_mut(session_id) {
            session.pinned = !session.pinned;
            self.save_ai_store_async(cx);
            cx.notify();
        }
    }

    pub(super) fn begin_rename_ai_session(
        &mut self,
        session_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self
            .ai_assistant
            .store
            .sessions
            .iter()
            .find(|s| s.id == session_id)
        else {
            return;
        };
        let current_title = session.display_title(self.english);
        // Ensure the sidebar row hosting `rename_session_input` is mounted and not filtered out.
        self.ai_assistant.sidebar_open = true;
        if window.viewport_size().width < gpui_kit::px(1020.) {
            self.ai_assistant.inspector_open = false;
        }
        if self.ai_assistant.sidebar_search_open
            && !self
                .ai_assistant
                .sidebar_search_input
                .read(cx)
                .value()
                .trim()
                .is_empty()
        {
            self.ai_assistant
                .sidebar_search_input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.ai_assistant.renaming_session_id = Some(session_id);
        self.ai_assistant
            .rename_session_input
            .update(cx, |input, cx| input.set_value(current_title, window, cx));
        self.ai_assistant
            .rename_session_input
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
        cx.notify();
    }

    pub(super) fn commit_rename_ai_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session_id) = self.ai_assistant.renaming_session_id.take() else {
            return;
        };
        let next_title = self
            .ai_assistant
            .rename_session_input
            .read(cx)
            .value()
            .trim()
            .to_owned();
        if let Some(session) = self.ai_assistant.store.session_mut(session_id) {
            session.title = next_title;
            self.save_ai_store_async(cx);
        }
        self.ai_assistant
            .prompt_input
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
        cx.notify();
    }

    pub(super) fn cancel_rename_ai_session(&mut self, cx: &mut Context<Self>) {
        if self.ai_assistant.renaming_session_id.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn clear_all_ai_sessions(&mut self, cx: &mut Context<Self>) -> bool {
        if self.ai_assistant.running {
            return false;
        }
        self.ai_assistant.store = AiChatStore::default();
        self.ai_assistant.expanded_traces.clear();
        self.ai_assistant.markdown_views.borrow_mut().clear();
        self.ai_assistant.renaming_session_id = None;
        let _ = crate::ai_history::save_store(&self.ai_assistant.store);
        cx.notify();
        true
    }

    pub(super) fn toggle_ai_trace(&mut self, msg_id: u64, cx: &mut Context<Self>) {
        if !self.ai_assistant.expanded_traces.remove(&msg_id) {
            self.ai_assistant.expanded_traces.insert(msg_id);
        }
        cx.notify();
    }

    pub(super) fn toggle_ai_live_trace(&mut self, cx: &mut Context<Self>) {
        self.ai_assistant.live_trace_expanded = !self.ai_assistant.live_trace_expanded;
        cx.notify();
    }

    pub(super) fn toggle_ai_sidebar(&mut self, cx: &mut Context<Self>) {
        self.ai_assistant.sidebar_open = !self.ai_assistant.sidebar_open;
        cx.notify();
    }

    pub(super) fn toggle_ai_inspector(&mut self, cx: &mut Context<Self>) {
        self.ai_assistant.inspector_open = !self.ai_assistant.inspector_open;
        if self.ai_assistant.inspector_open {
            self.refresh_mcp_overview(cx);
            self.refresh_mcp_events_async(cx);
        }
        cx.notify();
    }

    pub(super) fn set_ai_inspector_tab(&mut self, tab: AiInspectorTab, cx: &mut Context<Self>) {
        self.ai_assistant.inspector_open = true;
        if self.ai_assistant.inspector_tab != tab {
            self.ai_assistant.inspector_tab_dir =
                if tab == AiInspectorTab::McpLog { 1 } else { -1 };
            self.ai_assistant.inspector_tab_started = cx.background_executor().now();
            self.ai_assistant.inspector_tab = tab;
        }
        if tab == AiInspectorTab::McpLog {
            self.refresh_mcp_overview(cx);
            self.refresh_mcp_events_async(cx);
        }
        cx.notify();
    }

    pub(super) fn open_ai_mcp_logs(&mut self, cx: &mut Context<Self>) {
        self.ai_assistant.inspector_open = true;
        if self.ai_assistant.inspector_tab != AiInspectorTab::McpLog {
            self.ai_assistant.inspector_tab_dir = 1;
            self.ai_assistant.inspector_tab_started = cx.background_executor().now();
            self.ai_assistant.inspector_tab = AiInspectorTab::McpLog;
        }
        self.refresh_mcp_overview(cx);
        self.refresh_mcp_events_async(cx);
        cx.notify();
    }

    pub(super) fn toggle_ai_sidebar_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ai_assistant.sidebar_search_open = !self.ai_assistant.sidebar_search_open;
        if self.ai_assistant.sidebar_search_open {
            self.ai_assistant.sidebar_open = true;
            self.ai_assistant
                .sidebar_search_input
                .read(cx)
                .focus_handle(cx)
                .focus(window, cx);
        } else {
            self.ai_assistant
                .sidebar_search_input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        cx.notify();
    }

    pub(super) fn toggle_ai_mcp_event_detail(
        &mut self,
        ts: u64,
        idx: usize,
        cx: &mut Context<Self>,
    ) {
        let key = (ts, idx);
        if self.ai_assistant.expanded_mcp_event == Some(key) {
            self.ai_assistant.expanded_mcp_event = None;
        } else {
            self.ai_assistant.expanded_mcp_event = Some(key);
        }
        cx.notify();
    }

    pub(super) fn copy_ai_message(&mut self, msg_id: u64, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.ai_assistant.copied_msg_id = Some(msg_id);
        self.ai_assistant.copied_feedback_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1600))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.ai_assistant.copied_msg_id == Some(msg_id) {
                    this.ai_assistant.copied_msg_id = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub(super) fn retry_ai_prompt(
        &mut self,
        prompt: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ai_assistant.running || prompt.trim().is_empty() {
            return;
        }
        self.ai_assistant
            .prompt_input
            .update(cx, |input, cx| input.set_value(prompt, window, cx));
        self.submit_ai_prompt(window, cx);
    }

    pub(super) fn insert_ai_file_mention(
        &mut self,
        path: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());
        let mention = Self::format_mention_name(&name);
        let cur = self.ai_assistant.prompt_input.read(cx).value().to_string();
        let next = if cur.is_empty() || cur.ends_with(' ') || cur.ends_with('\n') {
            format!("{cur}{mention}")
        } else {
            format!("{cur} {mention}")
        };
        self.ai_assistant
            .prompt_input
            .update(cx, |input, cx| input.set_value(next, window, cx));
        self.ai_assistant
            .prompt_input
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
        cx.notify();
    }

    pub(super) fn pick_ai_attach_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ai_assistant.running || self.prompt_task.is_some() {
            return;
        }
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        self.prompt_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = selection.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.prompt_task = None;
                if let Ok(Ok(Some(paths))) = result {
                    this.attach_ai_files(&paths, cx);
                }
                if this.sheet.as_ref().is_some_and(|s| s.is_ai_assistant())
                    && this.ai_assistant.renaming_session_id.is_none()
                {
                    this.ai_assistant
                        .prompt_input
                        .read(cx)
                        .focus_handle(cx)
                        .focus(window, cx);
                }
            });
        }));
    }

    pub(super) fn refresh_ai_agents_async(&mut self, cx: &mut Context<Self>) {
        #[cfg(test)]
        {
            self.ai_assistant.probing = false;
            if self.ai_assistant.agents.is_empty() {
                self.ai_assistant.agents = vec![core::DetectedAiAgent {
                    kind: core::AiAgentKind::Builtin,
                    executable: None,
                    status: core::AiAgentStatus::BuiltinReady,
                    mcp_auto_attach: false,
                    detail_zh: String::new(),
                    detail_en: String::new(),
                }];
            }
            cx.notify();
        }
        #[cfg(not(test))]
        {
            if self.ai_assistant.probing {
                return;
            }
            self.ai_assistant.probing = true;
            let cli_exe = self.cached_cli_path.clone();
            let weak = cx.weak_entity();
            self.ai_assistant.probe_task = Some(cx.spawn(async move |_, cx| {
                let (agents, drive_roots) = cx
                    .background_executor()
                    .spawn(async move {
                        let agents = core::detect_local_ai_agents(cli_exe.as_deref());
                        let mut drives = Vec::new();
                        #[cfg(windows)]
                        {
                            for letter in ['C', 'D', 'E', 'F', 'G'] {
                                let root = PathBuf::from(format!("{letter}:\\"));
                                if root.is_dir() {
                                    drives.push(root);
                                }
                            }
                        }
                        (agents, drives)
                    })
                    .await;
                let _ = weak.update(cx, |this, cx| {
                    this.ai_assistant.probing = false;
                    this.ai_assistant.cached_drive_roots = drive_roots;
                    let current_ok = agents
                        .iter()
                        .any(|a| a.kind == this.ai_assistant.selected_agent && a.is_available());
                    let should_upgrade = !current_ok
                        || (this.ai_assistant.selected_agent == core::AiAgentKind::Builtin
                            && agents
                                .iter()
                                .any(|a| a.kind != core::AiAgentKind::Builtin && a.is_available()));
                    if should_upgrade && let Some(best) = agents.iter().find(|a| a.is_available()) {
                        this.ai_assistant.selected_agent = best.kind;
                    }
                    this.ai_assistant.agents = agents;
                    cx.notify();
                });
            }));
            cx.notify();
        }
    }

    pub(super) fn select_ai_agent(&mut self, kind: core::AiAgentKind, cx: &mut Context<Self>) {
        if self
            .ai_assistant
            .agents
            .iter()
            .any(|a| a.kind == kind && a.is_available())
        {
            self.ai_assistant.selected_agent = kind;
            self.ai_assistant.agent_menu_open = false;
            cx.notify();
        }
    }

    pub(super) fn toggle_ai_agent_menu(&mut self, cx: &mut Context<Self>) {
        if self.ai_assistant.running {
            return;
        }
        self.ai_assistant.agent_menu_open = !self.ai_assistant.agent_menu_open;
        cx.notify();
    }

    pub(super) fn close_ai_agent_menu(&mut self, cx: &mut Context<Self>) {
        if self.ai_assistant.agent_menu_open {
            self.ai_assistant.agent_menu_open = false;
            cx.notify();
        }
    }

    fn push_ai_message(&mut self, session_id: u64, msg: AiChatMessage) {
        self.ai_assistant.store.push_message(session_id, msg);
        crate::ai_history::prune_store(
            &mut self.ai_assistant.store,
            self.ai_assistant.chat_retention,
            crate::ai_history::now_unix_ms(),
        );
        let _ = crate::ai_history::save_store(&self.ai_assistant.store);
        if self.ai_assistant.store.active_session_id == session_id {
            self.ai_assistant.chat_scroll_to_bottom_pending.set(true);
        }
    }

    pub(super) fn prune_ai_chat_history(&mut self, cx: &mut Context<Self>) {
        let removed = crate::ai_history::prune_store(
            &mut self.ai_assistant.store,
            self.ai_assistant.chat_retention,
            crate::ai_history::now_unix_ms(),
        );
        if removed > 0 {
            let _ = crate::ai_history::save_store(&self.ai_assistant.store);
            cx.notify();
        }
    }

    pub(super) fn attach_ai_files(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let mut added = 0usize;
        for path in paths {
            if !self.ai_assistant.attached_files.contains(path) {
                self.ai_assistant.attached_files.push(path.clone());
                added += 1;
            }
        }
        if added > 0 {
            self.notice = UiMessage::translated(
                format!("已添加 {added} 个文件到 FFCraft AI 上下文"),
                format!("Attached {added} file(s) to FFCraft AI"),
            );
            cx.notify();
        }
    }

    pub(super) fn remove_ai_attached_file(&mut self, path: &PathBuf, cx: &mut Context<Self>) {
        let prev = self.ai_assistant.attached_files.clone();
        self.ai_assistant.attached_files.retain(|p| p != path);
        if self.ai_assistant.attached_files.is_empty() && !prev.is_empty() {
            self.ai_assistant.attached_exit_snapshot = prev;
        }
        cx.notify();
    }

    pub(super) fn import_ai_output_to_workspace(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !path.exists() {
            self.notice = UiMessage::translated(
                "目标文件已不存在或已被移动",
                "Output file no longer exists on disk",
            );
            cx.notify();
            return;
        }
        self.dismiss_sheet(cx);
        if let Some(existing) = self.rows.iter().find(|r| r.input == path) {
            let mode = existing.mode;
            let row_id = existing.id;
            if self.mode != mode {
                self.change_mode(mode, window, cx);
            }
            self.select(row_id, window, cx);
            return;
        }
        self.begin_import(vec![path], window, cx);
    }

    pub(super) fn update_ai_path_picker(&mut self, cx: &mut Context<Self>) {
        let value = self.ai_assistant.prompt_input.read(cx).value().to_string();
        let Some((trigger, token_start, query)) = Self::detect_ai_picker_token(&value) else {
            self.ai_assistant.picker_fs_task = None;
            if !self.ai_assistant.picker_items.is_empty() {
                self.ai_assistant.picker_exit_items = self.ai_assistant.picker_items.clone();
            }
            self.ai_assistant.picker_open = false;
            self.ai_assistant.picker_items.clear();
            self.ai_assistant.picker_cursor = 0;
            return;
        };
        #[cfg(not(test))]
        if trigger == '@' && Self::looks_like_fs_query(&query) {
            let query_owned = query.clone();
            let weak = cx.weak_entity();
            self.ai_assistant.picker_fs_task = Some(cx.spawn(async move |_, cx| {
                let items = cx
                    .background_executor()
                    .spawn(async move { Self::scan_fs_picker_suggestions(&query_owned) })
                    .await;
                let _ = weak.update(cx, |this, cx| {
                    let current = this.ai_assistant.prompt_input.read(cx).value().to_string();
                    if Self::detect_ai_picker_token(&current)
                        .is_some_and(|(t, s, q)| t == trigger && s == token_start && q == query)
                    {
                        this.apply_ai_picker_items(trigger, token_start, items);
                        cx.notify();
                    }
                });
            }));
            return;
        }
        self.ai_assistant.picker_fs_task = None;
        let items = self.build_ai_picker_suggestions(trigger, &query);
        self.apply_ai_picker_items(trigger, token_start, items);
    }

    fn apply_ai_picker_items(
        &mut self,
        trigger: char,
        token_start: usize,
        items: Vec<AiPathSuggestion>,
    ) {
        if items.is_empty() && !self.ai_assistant.picker_items.is_empty() {
            self.ai_assistant.picker_exit_items = self.ai_assistant.picker_items.clone();
        }
        let token_changed = !self.ai_assistant.picker_open
            || self.ai_assistant.picker_trigger != trigger
            || self.ai_assistant.picker_token_start != token_start
            || self.ai_assistant.picker_items.len() != items.len()
            || self
                .ai_assistant
                .picker_items
                .iter()
                .zip(&items)
                .any(|(a, b)| a.insert_text != b.insert_text);
        self.ai_assistant.picker_trigger = trigger;
        self.ai_assistant.picker_token_start = token_start;
        self.ai_assistant.picker_open = !items.is_empty();
        self.ai_assistant.picker_items = items;
        if token_changed || self.ai_assistant.picker_cursor >= self.ai_assistant.picker_items.len()
        {
            self.ai_assistant.picker_cursor = 0;
            self.ai_assistant.picker_scroll_pending.set(true);
        }
    }

    pub(super) fn close_ai_path_picker(&mut self, cx: &mut Context<Self>) {
        self.ai_assistant.picker_fs_task = None;
        if self.ai_assistant.picker_open {
            if !self.ai_assistant.picker_items.is_empty() {
                self.ai_assistant.picker_exit_items = self.ai_assistant.picker_items.clone();
            }
            self.ai_assistant.picker_open = false;
            self.ai_assistant.picker_items.clear();
            self.ai_assistant.picker_cursor = 0;
            cx.notify();
        }
    }

    pub(super) fn ai_picker_has_items(&self) -> bool {
        self.ai_assistant.picker_open && !self.ai_assistant.picker_items.is_empty()
    }

    pub(super) fn move_ai_picker_cursor(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.ai_assistant.picker_items.len();
        if !self.ai_assistant.picker_open || len == 0 {
            return;
        }
        let next = (self.ai_assistant.picker_cursor as isize + delta).rem_euclid(len as isize);
        self.ai_assistant.picker_cursor = next as usize;
        self.ai_assistant.picker_scroll_pending.set(true);
        cx.notify();
    }

    pub(super) fn accept_ai_path_suggestion(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.ai_assistant.picker_items.get(index).cloned() else {
            return;
        };
        if item.is_command && item.insert_text == "/clear" {
            self.ai_assistant
                .prompt_input
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.close_ai_path_picker(cx);
            self.clear_ai_chat(cx);
            return;
        }
        if item.is_command && item.insert_text == "/new" {
            self.ai_assistant
                .prompt_input
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.close_ai_path_picker(cx);
            self.new_ai_session(window, cx);
            return;
        }
        let current = self.ai_assistant.prompt_input.read(cx).value().to_string();
        let start = self.ai_assistant.picker_token_start.min(current.len());
        let prefix = if current.is_char_boundary(start) {
            &current[..start]
        } else {
            ""
        };
        let next_value = format!("{prefix}{}", item.insert_text);
        self.ai_assistant
            .prompt_input
            .update(cx, |input, cx| input.set_value(next_value, window, cx));
        self.ai_assistant
            .prompt_input
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
        if item.is_dir {
            self.update_ai_path_picker(cx);
        } else {
            self.close_ai_path_picker(cx);
        }
        cx.notify();
    }

    fn detect_ai_picker_token(text: &str) -> Option<(char, usize, String)> {
        if text.is_empty() {
            return None;
        }
        // Locate the last `@` or `/` preceded by start-of-string or whitespace.
        let mut found: Option<(char, usize)> = None;
        let mut prev_is_boundary = true;
        for (idx, ch) in text.char_indices() {
            if prev_is_boundary && (ch == '@' || ch == '/') {
                found = Some((ch, idx));
            }
            prev_is_boundary = ch.is_whitespace();
        }
        let (trigger, start) = found?;
        let raw_query = &text[start + trigger.len_utf8()..];
        // Once a quoted path has been closed (`@"..." `), stop showing the picker.
        if let Some(after_quote) = raw_query.strip_prefix('"') {
            if after_quote.contains('"') {
                return None;
            }
            return Some((trigger, start, after_quote.to_owned()));
        }
        // For unquoted queries, stop if the user typed a trailing space (finished token),
        // unless they are clearly typing a Windows path with spaces like `@C:\Program Files\`.
        let looks_like_fs = Self::looks_like_fs_query(raw_query);
        if !looks_like_fs && raw_query.chars().any(char::is_whitespace) {
            return None;
        }
        Some((trigger, start, raw_query.to_owned()))
    }

    fn looks_like_fs_query(query: &str) -> bool {
        let b = query.as_bytes();
        query.starts_with('~')
            || query.starts_with("./")
            || query.starts_with(r".\")
            || query.contains('\\')
            || query.contains('/')
            || (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
    }

    fn format_at_insertion(path: &std::path::Path, is_dir: bool) -> String {
        let raw = path.display().to_string();
        if is_dir {
            let sep = if raw.ends_with('\\') || raw.ends_with('/') {
                ""
            } else {
                std::path::MAIN_SEPARATOR_STR
            };
            format!("@{raw}{sep}")
        } else if raw.contains(' ') {
            format!("@\"{raw}\" ")
        } else {
            format!("@{raw} ")
        }
    }

    /// Ranks `candidate` against a lowercase `query` like a terminal completion menu:
    /// `0` prefix, `1` substring, `2` in-order subsequence (fuzzy). `None` = no match.
    fn ai_match_rank(candidate: &str, query: &str) -> Option<u8> {
        if query.is_empty() {
            return Some(0);
        }
        let candidate = candidate.to_lowercase();
        if candidate.starts_with(query) {
            return Some(0);
        }
        if candidate.contains(query) {
            return Some(1);
        }
        let mut chars = candidate.chars();
        query
            .chars()
            .all(|q| chars.by_ref().any(|c| c == q))
            .then_some(2)
    }

    fn format_mention_name(name: &str) -> String {
        if name.chars().any(char::is_whitespace) {
            format!("@\"{name}\" ")
        } else {
            format!("@{name} ")
        }
    }

    fn build_ai_picker_suggestions(&self, trigger: char, query: &str) -> Vec<AiPathSuggestion> {
        let english = self.english;
        let mut out = Vec::new();
        let query_lower = query.to_lowercase();

        if trigger == '/' && !Self::looks_like_fs_query(query) {
            let commands: &[(&str, &str, &str, &str)] = &[
                (
                    "/compress",
                    "压到 20MB 内",
                    "Compress under 20MB",
                    if english {
                        "Compress selected media under 20MB for WeChat/Discord "
                    } else {
                        "把选中媒体压到 20MB 内方便发微信 "
                    },
                ),
                (
                    "/alpha-split",
                    "透明视频转左彩右灰 MP4",
                    "Alpha video to color|alpha MP4",
                    if english {
                        "Convert alpha video to Left-Color/Right-Alpha MP4 "
                    } else {
                        "转为左彩右灰透明通道 MP4 "
                    },
                ),
                (
                    "/qc",
                    "媒体 QC 体检",
                    "Media QC audit",
                    if english {
                        "Run Media QC audit on selected files and report issues "
                    } else {
                        "对选中文件执行专业媒体 QC 体检并报告问题 "
                    },
                ),
                (
                    "/dds",
                    "导出 DDS (BC3) 贴图",
                    "Export DDS (BC3) texture",
                    if english {
                        "Align POT and export DDS BC3 texture with mipmaps "
                    } else {
                        "对齐 2 的幂次并导出带 Mipmap 的 DDS (BC3) 贴图 "
                    },
                ),
                (
                    "/icon-pack",
                    "生成全平台 App 图标包",
                    "Cross-platform App Icon Pack",
                    if english {
                        "Generate full cross-platform App Icon Pack (Win/macOS/iOS/Android/Web) "
                    } else {
                        "一键生成全平台 App 图标包（Win/macOS/iOS/Android/Web） "
                    },
                ),
                (
                    "/loop",
                    "无缝循环音频 WAV",
                    "Seamless loop WAV",
                    if english {
                        "Make a seamless looping WAV with 1.5s crossfade "
                    } else {
                        "制作 1.5 秒等功率淡入淡出的无缝循环 WAV 音频 "
                    },
                ),
                ("/new", "新建对话", "New conversation", "/new"),
                (
                    "/clear",
                    "清空当前对话",
                    "Clear current conversation",
                    "/clear",
                ),
            ];
            let mut ranked: Vec<(u8, usize, AiPathSuggestion)> = Vec::new();
            for (order, &(cmd, zh, en, insert)) in commands.iter().enumerate() {
                let detail = if english { en } else { zh };
                let rank = Self::ai_match_rank(cmd.trim_start_matches('/'), &query_lower)
                    .or_else(|| Self::ai_match_rank(detail, &query_lower).map(|r| r + 3));
                if let Some(rank) = rank {
                    ranked.push((
                        rank,
                        order,
                        AiPathSuggestion {
                            label: cmd.to_owned(),
                            detail: detail.to_owned(),
                            insert_text: insert.to_owned(),
                            is_dir: false,
                            is_command: true,
                        },
                    ));
                }
            }
            ranked.sort_by_key(|(rank, order, _)| (*rank, *order));
            out.extend(ranked.into_iter().map(|(_, _, item)| item));
            return out;
        }

        // Filesystem browsing when user types a path prefix (`@F:\`, `@C:\Users\`, `@~/`, etc.)
        if Self::looks_like_fs_query(query) {
            return Self::scan_fs_picker_suggestions(query);
        }

        // Default `@` picker: imported media first (current workflow, then others), then
        // explicitly attached files, then quick folders & drives for browsing.
        let mut seen = HashSet::new();
        let mut ranked: Vec<(u8, u8, usize, AiPathSuggestion)> = Vec::new();
        let queued = self
            .rows
            .iter()
            .filter(|r| r.mode == self.mode)
            .chain(self.rows.iter().filter(|r| r.mode != self.mode))
            .map(|r| (0u8, &r.input))
            .chain(self.ai_assistant.attached_files.iter().map(|p| (1u8, p)));
        for (order, (group, path)) in queued.enumerate() {
            if !seen.insert(path.clone()) {
                continue;
            }
            let name = path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| path.display().to_string());
            let Some(rank) = Self::ai_match_rank(&name, &query_lower) else {
                continue;
            };
            let folder = path
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            ranked.push((
                rank,
                group,
                order,
                AiPathSuggestion {
                    insert_text: Self::format_mention_name(&name),
                    label: name,
                    detail: folder,
                    is_dir: false,
                    is_command: false,
                },
            ));
        }
        ranked.sort_by_key(|(rank, group, order, _)| (*rank, *group, *order));
        out.extend(ranked.into_iter().take(30).map(|(_, _, _, item)| item));
        for (label, dir) in self.quick_user_dirs(english) {
            if Self::ai_match_rank(&label, &query_lower).is_some() {
                let full = dir.display().to_string();
                out.push(AiPathSuggestion {
                    detail: if full == label { String::new() } else { full },
                    label,
                    insert_text: Self::format_at_insertion(&dir, true),
                    is_dir: true,
                    is_command: false,
                });
            }
        }
        out
    }

    fn scan_fs_picker_suggestions(query: &str) -> Vec<AiPathSuggestion> {
        let mut out = Vec::new();
        let expanded = if let Some(rest) = query.strip_prefix('~') {
            dirs::home_dir()
                .map(|home| {
                    let rest = rest.trim_start_matches(['\\', '/']);
                    if rest.is_empty() {
                        home.display().to_string() + std::path::MAIN_SEPARATOR_STR
                    } else {
                        home.join(rest).display().to_string()
                    }
                })
                .unwrap_or_else(|| query.to_owned())
        } else {
            query.to_owned()
        };
        let ends_with_sep = expanded.ends_with('\\') || expanded.ends_with('/');
        let candidate = PathBuf::from(&expanded);
        let (dir_to_read, name_filter) =
            if candidate.is_dir() && (ends_with_sep || expanded.len() <= 3) {
                (candidate, String::new())
            } else {
                let parent = candidate
                    .parent()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("."));
                let filter = candidate
                    .file_name()
                    .map(|n| n.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                (parent, filter)
            };
        if let Ok(entries) = fs::read_dir(&dir_to_read) {
            let mut found: Vec<(bool, u8, AiPathSuggestion)> = Vec::new();
            for entry in entries.flatten().take(400) {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') && !name_filter.starts_with('.') {
                    continue;
                }
                let Some(rank) = Self::ai_match_rank(&name, &name_filter) else {
                    continue;
                };
                let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
                found.push((
                    !is_dir,
                    rank,
                    AiPathSuggestion {
                        label: if is_dir {
                            format!("{name}{}", std::path::MAIN_SEPARATOR)
                        } else {
                            name
                        },
                        detail: String::new(),
                        insert_text: Self::format_at_insertion(&path, is_dir),
                        is_dir,
                        is_command: false,
                    },
                ));
            }
            found.sort_by(|a, b| {
                (a.0, a.1)
                    .cmp(&(b.0, b.1))
                    .then_with(|| a.2.label.to_lowercase().cmp(&b.2.label.to_lowercase()))
            });
            out.extend(found.into_iter().take(40).map(|(_, _, item)| item));
        }
        out
    }

    fn quick_user_dirs(&self, english: bool) -> Vec<(String, PathBuf)> {
        let mut out = Vec::new();
        // Known user folder paths come straight from OS environment/known-folder tables in memory
        // without blocking the UI thread on synchronous filesystem or disconnected drive `stat` calls.
        let candidates: &[(&str, &str, Option<PathBuf>)] = &[
            ("桌面", "Desktop", dirs::desktop_dir()),
            ("下载", "Downloads", dirs::download_dir()),
            ("视频", "Videos", dirs::video_dir()),
            ("图片", "Pictures", dirs::picture_dir()),
            ("文档", "Documents", dirs::document_dir()),
        ];
        for (zh, en, maybe) in candidates {
            if let Some(dir) = maybe {
                out.push((
                    format!(
                        "{}{}",
                        if english { en } else { zh },
                        std::path::MAIN_SEPARATOR
                    ),
                    dir.clone(),
                ));
            }
        }
        for root in &self.ai_assistant.cached_drive_roots {
            out.push((root.display().to_string(), root.clone()));
        }
        out
    }

    /// Resolves `@mentions` in a prompt: absolute/relative paths that exist on disk, or bare
    /// file names of media already imported into the workspace queue (`@clip.mp4`).
    fn resolve_prompt_mentions(&self, prompt: &str) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut rest = prompt;
        while let Some(pos) = rest.find('@') {
            let after = &rest[pos + 1..];
            let (raw, advance) = if let Some(quoted) = after.strip_prefix('"') {
                if let Some(end) = quoted.find('"') {
                    (&quoted[..end], end + 2)
                } else {
                    (quoted, quoted.len() + 1)
                }
            } else {
                let end = after.find(char::is_whitespace).unwrap_or(after.len());
                (&after[..end], end)
            };
            let cleaned = raw.trim().trim_matches('"');
            if !cleaned.is_empty() {
                let p = PathBuf::from(cleaned);
                let resolved = if p.exists() {
                    Some(p)
                } else {
                    self.rows
                        .iter()
                        .find(|r| {
                            r.input
                                .file_name()
                                .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(cleaned))
                        })
                        .map(|r| r.input.clone())
                };
                if let Some(p) = resolved
                    && !out.contains(&p)
                {
                    out.push(p);
                }
            }
            rest = &after[advance.min(after.len())..];
        }
        out
    }

    pub(super) fn apply_ai_suggestion(
        &mut self,
        prompt: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_ai_path_picker(cx);
        self.ai_assistant
            .prompt_input
            .update(cx, |input, cx| input.set_value(prompt, window, cx));
        self.ai_assistant
            .prompt_input
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
        cx.notify();
    }

    pub(super) fn clear_ai_chat(&mut self, cx: &mut Context<Self>) {
        if self.ai_assistant.running {
            return;
        }
        let active_sid = self.ai_assistant.store.active_session_id;
        let session = self.ai_assistant.store.active_session_mut();
        session.messages.clear();
        session.title.clear();
        self.ai_assistant
            .markdown_views
            .borrow_mut()
            .retain(|&(sid, _), _| sid != active_sid);
        if let Ok(mut lines) = self.ai_assistant.live_lines.lock() {
            lines.clear();
        }
        let _ = crate::ai_history::save_store(&self.ai_assistant.store);
        cx.notify();
    }

    pub(super) fn cancel_ai_task(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.ai_assistant.cancel.take() {
            cancel.cancel();
        }
        if self.ai_assistant.running {
            let target_session = self
                .ai_assistant
                .active_run_session_id
                .unwrap_or(self.ai_assistant.store.active_session_id);
            let text = self
                .text("正在终止当前 AI 任务…", "Stopping active AI task…")
                .into();
            self.push_ai_message(
                target_session,
                AiChatMessage {
                    id: 0,
                    timestamp_unix_ms: crate::ai_history::now_unix_ms(),
                    role: AiChatRole::System,
                    author: "FFCraft AI".into(),
                    text,
                    ok: true,
                    trace: None,
                    attachments: Vec::new(),
                },
            );
            cx.notify();
        }
    }

    pub(super) fn submit_ai_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ai_assistant.running {
            return;
        }
        self.ai_assistant.picker_open = false;
        let prompt = self
            .ai_assistant
            .prompt_input
            .read(cx)
            .value()
            .trim()
            .to_owned();
        if prompt.is_empty() {
            return;
        }
        if prompt == "/clear" {
            self.ai_assistant
                .prompt_input
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.clear_ai_chat(cx);
            return;
        }
        if prompt == "/new" {
            self.ai_assistant
                .prompt_input
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.new_ai_session(window, cx);
            return;
        }

        let session_id = self.ai_assistant.store.active_session_id;
        if let Some(edit_msg_id) = self.ai_assistant.editing_user_msg_id.take() {
            self.ai_assistant
                .store
                .truncate_session_from_message(session_id, edit_msg_id);
            self.ai_assistant
                .markdown_views
                .borrow_mut()
                .retain(|&(sid, _), _| sid != session_id);
        }
        let mut conversation_history: Vec<(String, String)> = self
            .ai_assistant
            .store
            .active_session()
            .messages
            .iter()
            .rev()
            .filter(|m| matches!(m.role, AiChatRole::User | AiChatRole::Agent))
            .take(6)
            .map(|m| {
                let role = match m.role {
                    AiChatRole::User => "User".to_owned(),
                    AiChatRole::Agent => "Assistant".to_owned(),
                    AiChatRole::System => "System".to_owned(),
                };
                (role, m.text.clone())
            })
            .collect();
        conversation_history.reverse();

        let agent = self
            .ai_assistant
            .agents
            .iter()
            .find(|a| a.kind == self.ai_assistant.selected_agent && a.is_available())
            .or_else(|| self.ai_assistant.agents.iter().find(|a| a.is_available()))
            .cloned()
            .unwrap_or_else(|| core::DetectedAiAgent {
                kind: core::AiAgentKind::Builtin,
                executable: Self::cli_executable_path(),
                status: if Self::cli_executable_path().is_some() {
                    core::AiAgentStatus::BuiltinReady
                } else {
                    core::AiAgentStatus::NotFound
                },
                mcp_auto_attach: false,
                detail_zh: String::new(),
                detail_en: String::new(),
            });

        self.ai_assistant
            .prompt_input
            .update(cx, |input, cx| input.set_value("", window, cx));

        // Combine explicit `@path` mentions + dropped/attached files + workspace selection.
        let mut explicit_attachments: Vec<PathBuf> = self.resolve_prompt_mentions(&prompt);
        for p in &self.ai_assistant.attached_files {
            if !explicit_attachments.contains(p) {
                explicit_attachments.push(p.clone());
            }
        }
        let mut selected_files = explicit_attachments.clone();
        if selected_files.is_empty() {
            if let Some(sel_id) = self.selected {
                let included_in_mode: Vec<PathBuf> = self
                    .rows
                    .iter()
                    .filter(|r| r.mode == self.mode && r.included)
                    .map(|r| r.input.clone())
                    .collect();
                if included_in_mode.len() > 1 {
                    selected_files = included_in_mode;
                } else {
                    selected_files = self
                        .rows
                        .iter()
                        .find(|r| r.id == sel_id)
                        .map(|r| vec![r.input.clone()])
                        .unwrap_or(included_in_mode);
                }
            } else {
                selected_files = self
                    .rows
                    .iter()
                    .filter(|r| r.mode == self.mode && r.included)
                    .map(|r| r.input.clone())
                    .collect();
            }
        }
        let queue_files: Vec<PathBuf> = self
            .rows
            .iter()
            .filter(|r| r.mode == self.mode)
            .map(|r| r.input.clone())
            .collect();

        let out_raw = self.value(OUTPUT, cx);
        let output_directory = (!out_raw.trim().is_empty()).then(|| PathBuf::from(out_raw.trim()));

        let user_author = self.text("我", "You").into();
        self.push_ai_message(
            session_id,
            AiChatMessage {
                id: 0,
                timestamp_unix_ms: crate::ai_history::now_unix_ms(),
                role: AiChatRole::User,
                author: user_author,
                text: prompt.clone(),
                ok: true,
                trace: None,
                attachments: explicit_attachments,
            },
        );

        let live_lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let live_seq = Arc::new(AtomicU64::new(0));
        self.ai_assistant.live_lines = Arc::clone(&live_lines);
        self.ai_assistant.live_trace_expanded = false;
        let cancel = Cancellation::default();
        self.ai_assistant.cancel = Some(cancel.clone());
        self.ai_assistant.running = true;
        self.ai_assistant.active_run_session_id = Some(session_id);
        self.ai_assistant.run_started_at = Some(std::time::Instant::now());
        if self.running.is_empty() {
            self.run_started = cx.background_executor().now();
        }
        cx.notify();

        let trace_inputs = selected_files.clone();
        let started_unix_ms = crate::ai_history::now_unix_ms();
        let started_instant = std::time::Instant::now();
        let task_ctx = core::AiMediaTaskContext {
            user_prompt: prompt,
            conversation_history,
            selected_files,
            queue_files,
            active_mode: self.mode,
            output_directory,
            ffc_executable: Self::cli_executable_path(),
            english: self.english,
        };
        let agent_id = agent.kind.id().to_owned();
        let agent_name = agent.kind.name(self.english).to_owned();
        let weak = cx.weak_entity();
        let live_for_worker = Arc::clone(&live_lines);
        let live_for_snapshot = Arc::clone(&live_lines);
        let seq_for_worker = Arc::clone(&live_seq);
        let seq_for_poller = Arc::clone(&live_seq);
        let running_flag = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let running_for_poller = Arc::clone(&running_flag);

        struct ResetRunningOnDrop(Arc<std::sync::atomic::AtomicBool>);
        impl Drop for ResetRunningOnDrop {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }

        // Periodic UI refresh while agent is streaming output lines or timer ticks.
        // Kept owned inside `run_task` and guarded by `cancel` so it never leaks if dropped.
        let weak_poll = cx.weak_entity();
        let cancel_for_poller = cancel.clone();
        let poller_task = cx.spawn(async move |_, cx| {
            let mut last_seq = 0u64;
            let mut tick = 0u64;
            while running_for_poller.load(Ordering::Acquire) && !cancel_for_poller.is_cancelled() {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                tick = tick.wrapping_add(1);
                let cur_seq = seq_for_poller.load(Ordering::Acquire);
                if cur_seq != last_seq || tick.is_multiple_of(8) {
                    last_seq = cur_seq;
                    if weak_poll.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }
        });

        self.ai_assistant.run_task = Some(cx.spawn_in(window, async move |_, cx| {
            let _poller_guard = poller_task;
            let (result, trace) = cx
                .background_executor()
                .spawn(async move {
                    let _guard = ResetRunningOnDrop(running_flag);
                    let res =
                        core::run_ai_media_task(&agent, &task_ctx, &cancel, move |is_err, line| {
                            let trimmed = line.trim_end();
                            if trimmed.is_empty() {
                                return;
                            }
                            if let Ok(mut buf) = live_for_worker.lock() {
                                let prefix = if is_err { "[stderr] " } else { "" };
                                buf.push(format!("{prefix}{trimmed}"));
                                if buf.len() > 200 {
                                    let excess = buf.len() - 200;
                                    buf.drain(0..excess);
                                }
                            }
                            seq_for_worker.fetch_add(1, Ordering::Release);
                        });
                    let duration_ms = started_instant.elapsed().as_millis() as u64;
                    let captured_live: Vec<String> = live_for_snapshot
                        .lock()
                        .map(|buf| buf.clone())
                        .unwrap_or_default();
                    let recent_events = core::read_recent_mcp_events(60);
                    let mut mcp_tools = Vec::new();
                    let mut mcp_snapshots = Vec::new();
                    let mut event_blobs = Vec::new();
                    for ev in &recent_events {
                        if ev.timestamp_unix_ms >= started_unix_ms.saturating_sub(1500) {
                            if !ev.tool.is_empty() && !mcp_tools.contains(&ev.tool) {
                                mcp_tools.push(ev.tool.clone());
                            }
                            if !ev.summary.is_empty() {
                                event_blobs.push(ev.summary.as_str());
                            }
                            if !ev.output_preview.is_empty() {
                                event_blobs.push(ev.output_preview.as_str());
                            }
                            mcp_snapshots.push(AiMcpEventSnapshot {
                                timestamp_unix_ms: ev.timestamp_unix_ms,
                                client: ev.client.clone(),
                                tool: ev.tool.clone(),
                                ok: ev.ok,
                                duration_ms: ev.duration_ms,
                                summary: ev.summary.clone(),
                                output_preview: ev.output_preview.clone(),
                            });
                        }
                    }
                    let (output_files, summary, process_lines) = match &res {
                        Ok(outcome) => {
                            let mut scan_texts: Vec<&str> =
                                vec![outcome.stdout.as_str(), outcome.stderr.as_str()];
                            scan_texts.extend(event_blobs);
                            let outputs = crate::ai_history::extract_existing_output_paths(
                                &scan_texts,
                                &trace_inputs,
                            );
                            let (_, proc_lines) = crate::ai_history::split_agent_reply_and_process(
                                &outcome.stdout,
                                &outcome.stderr,
                                &outcome.summary,
                                &captured_live,
                                outcome.success,
                            );
                            (outputs, outcome.summary.clone(), proc_lines)
                        }
                        Err(err) => (Vec::new(), err.clone(), captured_live),
                    };
                    let output_file_sizes: Vec<u64> = output_files
                        .iter()
                        .map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0))
                        .collect();
                    let trace = AiTaskTrace {
                        agent_id,
                        agent_name: agent_name.clone(),
                        duration_ms,
                        input_files: trace_inputs,
                        output_files,
                        output_file_sizes,
                        mcp_tools,
                        summary,
                        process_lines,
                        mcp_events: mcp_snapshots,
                    };
                    (res, trace)
                })
                .await;

            let _ = cx.update(|window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.ai_assistant.running = false;
                    this.ai_assistant.active_run_session_id = None;
                    this.ai_assistant.run_started_at = None;
                    this.ai_assistant.cancel = None;
                    this.ai_assistant.run_task = None;
                    let author = trace.agent_name.clone();
                    match result {
                        Ok(outcome) => {
                            let (body, _) = crate::ai_history::split_agent_reply_and_process(
                                &outcome.stdout,
                                &outcome.stderr,
                                &outcome.summary,
                                &trace.process_lines,
                                outcome.success,
                            );
                            this.activity.record(format!(
                                "FFCraft AI/{} ({:.1}s) · {} · outputs: {}",
                                author,
                                trace.duration_ms as f64 / 1000.0,
                                outcome.summary,
                                trace.output_files.len()
                            ));
                            this.push_ai_message(
                                session_id,
                                AiChatMessage {
                                    id: 0,
                                    timestamp_unix_ms: crate::ai_history::now_unix_ms(),
                                    role: AiChatRole::Agent,
                                    author,
                                    text: body,
                                    ok: outcome.success,
                                    trace: Some(trace),
                                    attachments: Vec::new(),
                                },
                            );
                            this.notice = UiMessage::from(outcome.summary);
                        }
                        Err(err) => {
                            this.activity
                                .record(format!("FFCraft AI/{author} failed: {err}"));
                            this.push_ai_message(
                                session_id,
                                AiChatMessage {
                                    id: 0,
                                    timestamp_unix_ms: crate::ai_history::now_unix_ms(),
                                    role: AiChatRole::Agent,
                                    author,
                                    text: err,
                                    ok: false,
                                    trace: Some(trace),
                                    attachments: Vec::new(),
                                },
                            );
                        }
                    }
                    if let Ok(mut buf) = this.ai_assistant.live_lines.lock() {
                        buf.clear();
                    }
                    if this.closing && !this.work_in_flight() && this.prompt_task.is_none() {
                        window.remove_window();
                        return;
                    }
                    this.refresh_mcp_overview(cx);
                    this.refresh_mcp_events_async(cx);
                    let search_focused = this
                        .ai_assistant
                        .sidebar_search_input
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window);
                    if this.sheet.as_ref().is_some_and(|s| s.is_ai_assistant())
                        && this.ai_assistant.renaming_session_id.is_none()
                        && !search_focused
                    {
                        this.ai_assistant
                            .prompt_input
                            .read(cx)
                            .focus_handle(cx)
                            .focus(window, cx);
                    }
                    cx.notify();
                });
            });
        }));
    }

    pub(super) fn fill_terminal_with_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cmd = self.preview(cx);
        if cmd.starts_with("ffc ") {
            self.console_open = true;
            self.console_tab = ConsoleTab::Terminal;
            self.terminal_input
                .update(cx, |input, cx| input.set_value(cmd, window, cx));
            cx.notify();
        }
    }

    pub(super) fn refresh_mcp_events_async(&mut self, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let events = cx
                .background_executor()
                .spawn(async move { core::read_recent_mcp_events(60) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                #[cfg(test)]
                if events.is_empty() && !this.mcp_events.is_empty() {
                    return;
                }
                this.mcp_events = events;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn clear_mcp_events_async(&mut self, cx: &mut Context<Self>) {
        self.mcp_events.clear();
        cx.notify();
        cx.background_executor()
            .spawn(async move {
                let _ = core::clear_mcp_events();
            })
            .detach();
    }

    pub(super) fn stop_terminal_command(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.terminal_cancel.take() {
            cancel.cancel();
            self.push_terminal_line(
                TerminalLineKind::Info,
                self.text("正在终止命令…", "Stopping command…"),
            );
            cx.notify();
        }
    }

    pub(super) fn run_terminal_command(
        &mut self,
        raw: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let trimmed = raw.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        self.console_open = true;
        self.terminal_input
            .update(cx, |input, cx| input.set_value(String::new(), window, cx));
        self.terminal_history.push(trimmed.clone());
        self.push_terminal_line(TerminalLineKind::Command, format!("ffc> {trimmed}"));

        let tokens = split_console_args(&trimmed);
        if tokens.is_empty() {
            cx.notify();
            return;
        }
        let head = tokens[0].to_ascii_lowercase();
        match head.as_str() {
            "clear" | "cls" => {
                self.terminal_lines.clear();
                cx.notify();
                return;
            }
            "help" | "?" => {
                for line in [
                    self.text("内置快捷命令：", "Built-in console commands:"),
                    "  help              显示帮助 / Show help",
                    "  clear             清空终端输出 / Clear console",
                    "  status            查看队列、硬件与 MCP 状态 / Workspace & MCP status",
                    "  mcp               查看最近 MCP 调用日志 / Recent MCP events",
                    "  <ffc subcommand>  执行 ffc CLI (presets / capabilities / probe <f> / pdf info <f> / convert ...)",
                ] {
                    self.push_terminal_line(TerminalLineKind::Info, line);
                }
                cx.notify();
                return;
            }
            "status" => {
                let mode_count = self.rows.iter().filter(|r| r.mode == self.mode).count();
                let checked = self
                    .rows
                    .iter()
                    .filter(|r| r.mode == self.mode && r.included)
                    .count();
                self.push_terminal_line(
                    TerminalLineKind::Success,
                    format!(
                        "Mode: {:?} | Queue: {checked}/{mode_count} | Backend: {} | HW: {} | MCP: {:?} ({} sessions)",
                        self.mode,
                        self.libff_backend,
                        self.hardware_summary,
                        self.mcp_overview.summary,
                        self.mcp_overview.sessions.len()
                    ),
                );
                cx.notify();
                return;
            }
            "mcp" => {
                let weak = cx.weak_entity();
                cx.spawn(async move |_, cx| {
                    let events = cx
                        .background_executor()
                        .spawn(async move { core::read_recent_mcp_events(12) })
                        .await;
                    let _ = weak.update(cx, |this, cx| {
                        if events.is_empty() {
                            this.push_terminal_line(
                                TerminalLineKind::Info,
                                this.text("暂无 MCP 调用记录。", "No MCP events recorded yet."),
                            );
                        } else {
                            for ev in events {
                                let status = if ev.ok { "OK" } else { "ERR" };
                                this.push_terminal_line(
                                    if ev.ok {
                                        TerminalLineKind::Success
                                    } else {
                                        TerminalLineKind::Error
                                    },
                                    format!(
                                        "[{status}] {} · {} · {}",
                                        ev.client, ev.tool, ev.summary
                                    ),
                                );
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
                cx.notify();
                return;
            }
            _ => {}
        }

        if self.terminal_running {
            self.push_terminal_line(
                TerminalLineKind::Error,
                self.text(
                    "已有命令正在执行，请稍候或点击「停止」…",
                    "Another command is still running; wait or click Stop…",
                ),
            );
            cx.notify();
            return;
        }

        let Some(cli_exe) = Self::cli_executable_path() else {
            self.push_terminal_line(
                TerminalLineKind::Error,
                self.text(
                    "未找到 ffc.exe（请确认位于程序同目录）",
                    "ffc executable not found beside desktop app",
                ),
            );
            cx.notify();
            return;
        };

        let cli_args: Vec<std::ffi::OsString> = if tokens[0].eq_ignore_ascii_case("ffc")
            || tokens[0].eq_ignore_ascii_case("ffcraft")
            || tokens[0].eq_ignore_ascii_case("ffcraft-cli")
            || tokens[0].eq_ignore_ascii_case("fft")
            || tokens[0].eq_ignore_ascii_case("ffguitool-cli")
        {
            tokens[1..].iter().map(Into::into).collect()
        } else {
            tokens.iter().map(Into::into).collect()
        };
        if cli_args
            .first()
            .is_some_and(|a| a.to_string_lossy().eq_ignore_ascii_case("mcp"))
        {
            self.push_terminal_line(
                TerminalLineKind::Error,
                self.text(
                    "MCP 服务由独立商业组件 `ffcraft-mcp` (FFCraft Pro) 提供，请由 Codex / Claude / Cursor 客户端启动 `ffcraft-mcp`。",
                    "MCP Server is provided by the standalone `ffcraft-mcp` (FFCraft Pro) binary; launch it from an MCP client.",
                ),
            );
            cx.notify();
            return;
        }

        let cancel = Cancellation::default();
        self.terminal_cancel = Some(cancel.clone());
        self.terminal_running = true;
        cx.notify();

        let weak = cx.weak_entity();
        cx.spawn_in(window, async move |_, cx| {
            let output = cx
                .background_executor()
                .spawn(async move {
                    core::process::run(
                        &cli_exe,
                        &cli_args,
                        &cancel,
                        Duration::from_secs(120),
                        |_| {},
                    )
                })
                .await;
            let _ = cx.update(|window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.terminal_running = false;
                    this.terminal_cancel = None;
                    match output {
                        Ok(out) => {
                            let mut emitted = false;
                            for line in out.stdout.lines().take(60) {
                                let t = line.trim_end();
                                if !t.is_empty() {
                                    this.push_terminal_line(
                                        if out.success {
                                            TerminalLineKind::Output
                                        } else {
                                            TerminalLineKind::Error
                                        },
                                        t,
                                    );
                                    emitted = true;
                                }
                            }
                            for line in out.stderr.lines().take(30) {
                                let t = line.trim_end();
                                if !t.is_empty() {
                                    this.push_terminal_line(TerminalLineKind::Error, t);
                                    emitted = true;
                                }
                            }
                            if !emitted {
                                this.push_terminal_line(
                                    if out.success {
                                        TerminalLineKind::Success
                                    } else {
                                        TerminalLineKind::Error
                                    },
                                    format!("exit {:?}", out.exit_code),
                                );
                            }
                        }
                        Err(e) => {
                            this.push_terminal_line(TerminalLineKind::Error, e);
                        }
                    }
                    if this.closing && !this.work_in_flight() {
                        window.remove_window();
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }
    fn copy_preview(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.preview(cx)));
        self.copy_feedback = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1600))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.copy_feedback = None;
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.rows.retain(|r| {
            let keep = r.mode != self.mode || self.row_runs.contains_key(&r.id);
            if !keep {
                cleanup_thumbnail(r);
            }
            keep
        });
        let next_sel = self.rows.iter().find(|r| r.mode == self.mode).map(|r| r.id);
        self.set_selected(next_sel, cx);
        self.prune();
        self.load_editor(window, cx);
        cx.notify();
    }
    fn remove(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() || self.row_runs.contains_key(&id) {
            return;
        }
        gpui_kit::base::apply_system_reduce_motion(cx);
        let now = cx.background_executor().now();
        let ids: Vec<_> = self
            .filtered_queue()
            .1
            .into_iter()
            .map(|i| self.rows[i].id)
            .collect();
        let Some(removed) = ids.iter().position(|candidate| *candidate == id) else {
            return;
        };
        let next_neighbor = ids
            .get(removed + 1)
            .copied()
            .or_else(|| removed.checked_sub(1).and_then(|i| ids.get(i).copied()));
        let scroll = self.queue_scroll.0.borrow().base_handle.clone();
        let height = gpui_kit::px(QUEUE_SLOT_HEIGHT);
        let viewport = scroll.bounds().size.height;
        let old_scroll = scroll.offset().y;
        let new_scroll =
            old_scroll.max((viewport - height * (ids.len() - 1)).min(gpui_kit::px(0.)));
        let previous = std::mem::take(&mut self.row_shifts);
        for (index, survivor) in ids.into_iter().enumerate() {
            if survivor == id {
                continue;
            }
            let old_y = old_scroll + height * index;
            let new_y = new_scroll + height * (index - usize::from(index > removed));
            if new_y + height <= gpui_kit::px(0.) || new_y >= viewport {
                continue;
            }
            let carry = previous
                .get(&survivor)
                .map(|s| s.sample(now, cx.reduce_motion()).0)
                .unwrap_or_default();
            let distance = old_y + carry - new_y;
            if distance != gpui_kit::px(0.) {
                self.row_shifts.insert(
                    survivor,
                    RowShift {
                        distance,
                        started: now,
                    },
                );
            }
        }
        if let Some(row) = self.rows.iter().find(|r| r.id == id) {
            cleanup_thumbnail(row);
        }
        self.rows.retain(|r| r.id != id);
        if self.selected == Some(id) {
            let fallback = next_neighbor
                .filter(|nid| self.rows.iter().any(|r| r.id == *nid))
                .or_else(|| self.rows.iter().find(|r| r.mode == self.mode).map(|r| r.id));
            self.set_selected(fallback, cx);
        }
        self.prune();
        self.load_editor(window, cx);
        cx.notify();
    }
    fn prune(&mut self) {
        self.settings
            .retain(|id, _| self.rows.iter().any(|r| r.scope == *id));
        self.folder_scopes
            .retain(|_, scope| self.settings.contains_key(scope));
        self.multi_selected
            .retain(|id| self.rows.iter().any(|r| r.id == *id));
    }

    pub(super) fn inspect_row_metadata(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self
            .rows
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.input.clone())
        else {
            return;
        };
        if self.meta_inspector.target_id == Some(id)
            && (self.meta_inspector.loading || self.meta_inspector.report.is_some())
        {
            return;
        }
        let Some(engine) = self.libff_engine.clone() else {
            self.meta_inspector.target_id = Some(id);
            self.meta_inspector.loading = false;
            self.meta_inspector.error = Some(
                self.text("媒体引擎未初始化", "Media engine unavailable")
                    .into(),
            );
            return;
        };
        if let Some(c) = self.meta_inspector.inspect_cancel.take() {
            c.cancel();
        }
        if let Some(c) = self.meta_inspector.scrub_cancel.take() {
            c.cancel();
        }
        self.meta_inspector.task = None;
        self.meta_inspector.scrub_task = None;
        self.meta_inspector.scrubbing = false;
        self.meta_inspector.target_id = Some(id);
        self.meta_inspector.loading = true;
        self.meta_inspector.report = None;
        self.meta_inspector.error = None;
        self.meta_inspector.selected_ids.clear();
        self.meta_inspector.scrub_result = None;
        self.meta_inspector.scrub_error = None;
        self.meta_inspector.preserve_orientation = true;
        self.meta_inspector.preserve_icc = true;

        let cancel = Cancellation::default();
        let cancel_bg = cancel.clone();
        self.meta_inspector.inspect_cancel = Some(cancel);

        self.meta_inspector.task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { core::inspect_metadata(&engine, &path, &cancel_bg) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.meta_inspector.target_id != Some(id) {
                    return;
                }
                this.meta_inspector.loading = false;
                this.meta_inspector.inspect_cancel = None;
                match res {
                    Ok(report) => {
                        let mut selected = std::collections::BTreeSet::new();
                        for entry in &report.entries {
                            if entry.removable && entry.risk != core::libff::PrivacyRisk::Safe {
                                selected.insert(entry.id.clone());
                            }
                        }
                        this.meta_inspector.selected_ids = selected;
                        this.meta_inspector.report = Some(report);
                        this.meta_inspector.error = None;
                    }
                    Err(err) => {
                        this.meta_inspector.error = Some(err);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn cancel_meta_inspector_tasks(&mut self) {
        if let Some(c) = self.meta_inspector.inspect_cancel.take() {
            c.cancel();
        }
        if let Some(c) = self.meta_inspector.scrub_cancel.take() {
            c.cancel();
        }
        self.meta_inspector.task = None;
        self.meta_inspector.scrub_task = None;
        self.meta_inspector.loading = false;
        self.meta_inspector.scrubbing = false;
    }

    pub(super) fn scrub_row_metadata_lossless(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.meta_inspector.scrubbing {
            return;
        }
        let Some(input) = self
            .rows
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.input.clone())
        else {
            return;
        };
        let Some(engine) = self.libff_engine.clone() else {
            return;
        };
        let selected_ids: Vec<String> = self.meta_inspector.selected_ids.iter().cloned().collect();
        if selected_ids.is_empty() {
            self.meta_inspector.scrub_error = Some(
                self.text(
                    "请先勾选至少一项需要清除的元数据",
                    "Select at least one metadata tag to remove",
                )
                .into(),
            );
            cx.notify();
            return;
        }
        let out_dir_raw = self.value(OUTPUT, cx);
        let out_dir = (!out_dir_raw.trim().is_empty()).then(|| PathBuf::from(out_dir_raw.trim()));
        let opts = core::libff::MetadataStripOptions {
            remove_all: false,
            categories: Vec::new(),
            entry_ids: selected_ids,
            preserve_orientation: self.meta_inspector.preserve_orientation,
            preserve_icc_profile: self.meta_inspector.preserve_icc,
            overwrite: false,
        };
        let cancel = Cancellation::default();
        let cancel_bg = cancel.clone();
        self.meta_inspector.scrub_cancel = Some(cancel);
        self.meta_inspector.scrubbing = true;
        self.meta_inspector.scrub_result = None;
        self.meta_inspector.scrub_error = None;
        cx.notify();

        self.meta_inspector.scrub_task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    let out_path = core::default_clean_output_path(&input, out_dir.as_deref())?;
                    core::strip_metadata(&engine, &input, &out_path, opts, &cancel_bg)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.meta_inspector.target_id != Some(id) {
                    return;
                }
                this.meta_inspector.scrubbing = false;
                this.meta_inspector.scrub_cancel = None;
                match res {
                    Ok(ok) => {
                        this.meta_inspector.scrub_result = Some(ok);
                        this.meta_inspector.scrub_error = None;
                    }
                    Err(err) => {
                        this.meta_inspector.scrub_error = Some(err);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn apply_selected_metadata_to_settings(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(report) = self
            .meta_inspector
            .report
            .as_ref()
            .filter(|_| self.meta_inspector.target_id == Some(id))
        else {
            return;
        };
        let Some((row_scope, row_mode)) = self
            .rows
            .iter()
            .find(|r| r.id == id)
            .map(|r| (r.scope, r.mode))
        else {
            return;
        };
        let preserve_orientation = self.meta_inspector.preserve_orientation;
        let preserve_icc = self.meta_inspector.preserve_icc;
        let removable_total = report.entries.iter().filter(|e| e.removable).count();
        let selected_keys: Vec<String> = report
            .entries
            .iter()
            .filter(|e| {
                self.meta_inspector.selected_ids.contains(&e.id)
                    && !(preserve_orientation && e.id.ends_with(":ifd0:0x0112"))
                    && !(preserve_icc
                        && matches!(e.id.as_str(), "jpeg:icc" | "png:iccp" | "webp:iccp"))
            })
            .map(|e| e.key.clone())
            .collect();
        let selected_count = selected_keys.len();

        let fallback = self
            .defaults
            .get(&row_mode)
            .cloned()
            .unwrap_or_else(|| Settings::new(row_mode));
        let cur = self.settings.entry(row_scope).or_insert(fallback);
        cur.preserve_orientation = preserve_orientation;
        cur.preserve_icc_profile = preserve_icc;
        cur.metadata_strip_categories.clear();
        if removable_total > 0
            && selected_count >= removable_total
            && !preserve_orientation
            && !preserve_icc
        {
            cur.clear_metadata = true;
            cur.metadata_strip_keys.clear();
        } else {
            cur.clear_metadata = false;
            cur.metadata_strip_keys = selected_keys;
        }
        self.notice = UiMessage::translated(
            "已将勾选的元数据脱敏规则应用到该文件处理参数",
            "Applied selected metadata scrub rules to this file's settings",
        );
        cx.notify();
    }

    fn format_professional_report(&self, row: &Row) -> String {
        let info = &row.info;
        let mut out = String::new();
        out.push_str("=== FFCraft MediaInfo & Metadata Report ===\n");
        out.push_str(&format!("File: {}\n", core::display_path(&row.input)));
        out.push_str(&format!("Size: {} bytes\n", info.bytes));
        if !info.format_name.is_empty() {
            out.push_str(&format!(
                "Format: {} ({})\n",
                info.format_name, info.format_long_name
            ));
        }
        if info.is_pdf {
            out.push_str(&format!(
                "PDF: v{} · {} pages · {}×{} pt · {} embedded images\n",
                info.pdf_version, info.pdf_pages, info.width, info.height, info.pdf_embedded_images
            ));
        } else {
            if info.duration > 0.0 {
                out.push_str(&format!("Duration: {:.3} s\n", info.duration));
            }
            if info.overall_bit_rate > 0 {
                out.push_str(&format!(
                    "Overall Bitrate: {:.0} kb/s\n",
                    info.overall_bit_rate as f64 / 1000.0
                ));
            }
            if info.has_video {
                out.push_str(&format!(
                    "Video/Image: {} · {}×{} · {:.3} fps · pix_fmt={} ({}-bit) · color={}/{}/{}\n",
                    info.video_codec,
                    info.width,
                    info.height,
                    info.fps,
                    if info.video_pixel_format.is_empty() {
                        "-"
                    } else {
                        &info.video_pixel_format
                    },
                    info.video_bit_depth,
                    if info.video_color_space.is_empty() {
                        "-"
                    } else {
                        &info.video_color_space
                    },
                    if info.video_color_primaries.is_empty() {
                        "-"
                    } else {
                        &info.video_color_primaries
                    },
                    if info.video_color_transfer.is_empty() {
                        "-"
                    } else {
                        &info.video_color_transfer
                    }
                ));
            }
            for tr in &info.audio_tracks {
                out.push_str(&format!(
                    "Audio #{}: {} · {} ch ({}) · {} Hz · {} · {:.0} kb/s · lang={}\n",
                    tr.index,
                    tr.codec,
                    tr.channels,
                    tr.channel_layout.as_deref().unwrap_or("-"),
                    tr.sample_rate,
                    tr.sample_format.as_deref().unwrap_or("-"),
                    tr.bit_rate as f64 / 1000.0,
                    tr.language.as_deref().unwrap_or("-")
                ));
            }
            for st in &info.subtitle_tracks {
                out.push_str(&format!(
                    "Subtitle #{}: {} · lang={} · title={}\n",
                    st.index,
                    st.codec,
                    st.language.as_deref().unwrap_or("-"),
                    st.title.as_deref().unwrap_or("-")
                ));
            }
            if !info.chapters.is_empty() {
                out.push_str(&format!("Chapters ({}):\n", info.chapters.len()));
                for (idx, ch) in info.chapters.iter().enumerate() {
                    out.push_str(&format!(
                        "  #{}: {:.2}s - {:.2}s  {}\n",
                        idx + 1,
                        ch.start_seconds,
                        ch.end_seconds,
                        ch.title
                    ));
                }
            }
        }
        if let Some(meta) = self
            .meta_inspector
            .report
            .as_ref()
            .filter(|_| self.meta_inspector.target_id == Some(row.id))
        {
            out.push_str(&format!(
                "\n--- Metadata ({} tags, {} sensitive, GPS={}) ---\n",
                meta.entries.len(),
                meta.sensitive_count,
                meta.has_gps
            ));
            for e in &meta.entries {
                out.push_str(&format!(
                    "[{}] {} ({}) = {}\n",
                    e.source, e.key, e.label_en, e.value
                ));
            }
        }
        out
    }
}
impl Drop for TrialWorkspace {
    fn drop(&mut self) {
        self.stop_preview_workers(None);
        self.cancel_meta_inspector_tasks();
        self.cleanup_test_clip();
        self.cancel_workers();
        for row in &self.rows {
            cleanup_thumbnail(row);
        }
    }
}

fn split_console_args(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            if c == '\\' && q == '"' && chars.peek() == Some(&'"') {
                current.push('"');
                chars.next();
            } else if c == q {
                quote = None;
            } else {
                current.push(c);
            }
        } else if c == '"' || c == '\'' {
            quote = Some(c);
        } else if c.is_whitespace() {
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
        } else {
            current.push(c);
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// If another live `FFCraft.exe` window is already running for the current `FFCRAFT_APP_DATA`,
/// forward any `--handoff` file into its inbox queue, send a foreground activation ping, and return `true`.
pub fn forward_to_running_instance_if_alive(handoff_path: Option<&std::path::Path>) -> bool {
    if !core::WorkspaceHandoff::is_other_desktop_instance_alive() {
        return false;
    }
    if let Some(path) = handoff_path
        && !core::WorkspaceHandoff::is_managed_inbox_file(path)
        && let Ok(handoff) = core::WorkspaceHandoff::load(path)
    {
        let _ = handoff.enqueue();
    }
    let _ = core::WorkspaceHandoff::enqueue_activate_ping();
    true
}

pub fn mark_desktop_instance_started() {
    core::WorkspaceHandoff::touch_desktop_heartbeat();
}

pub fn mark_desktop_instance_stopped() {
    core::WorkspaceHandoff::clear_desktop_heartbeat();
}

#[path = "workspace_preview.rs"]
mod preview;
#[cfg(test)]
#[path = "workspace_tests.rs"]
mod tests;
#[path = "workspace_view.rs"]
mod view;
