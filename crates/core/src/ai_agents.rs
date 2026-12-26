//! Local AI Agent discovery & natural-language media task execution bridged to FFCraft MCP/CLI.
//!
//! Safety boundary: discovery ONLY checks whether official CLI executables exist on `PATH` /
//! standard install locations and whether their public config directories exist (`.exists()`).
//! It NEVER reads credential files, API keys, tokens, or secrets.

use std::{
    ffi::OsString,
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};

use serde_json::json;

use crate::{Cancellation, Mode, Result, WorkspaceHandoff, process};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiAgentKind {
    Codex,
    ClaudeCode,
    Gemini,
    Kimi,
    Doubao,
    Qwen,
    OpenCode,
    Builtin,
}

impl AiAgentKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::ClaudeCode => "claude",
            Self::Gemini => "gemini",
            Self::Kimi => "kimi",
            Self::Doubao => "doubao",
            Self::Qwen => "qwen",
            Self::OpenCode => "opencode",
            Self::Builtin => "builtin",
        }
    }

    pub fn name(self, english: bool) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::ClaudeCode => "Claude Code",
            Self::Gemini => "Gemini CLI",
            Self::Kimi => "Kimi CLI",
            Self::Doubao => {
                if english {
                    "Doubao CLI"
                } else {
                    "豆包 CLI"
                }
            }
            Self::Qwen => "Qwen Code",
            Self::OpenCode => "OpenCode",
            Self::Builtin => {
                if english {
                    "FFCraft Quick"
                } else {
                    "FFCraft 快捷直达"
                }
            }
        }
    }

    pub fn provider(self) -> &'static str {
        match self {
            Self::Codex => "OpenAI",
            Self::ClaudeCode => "Anthropic",
            Self::Gemini => "Google",
            Self::Kimi => "Moonshot",
            Self::Doubao => "ByteDance",
            Self::Qwen => "Alibaba",
            Self::OpenCode => "OpenCode",
            Self::Builtin => "Local",
        }
    }

    pub fn supports_auto_mcp(self) -> bool {
        matches!(self, Self::Codex | Self::ClaudeCode | Self::Kimi)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiAgentStatus {
    /// Executable found and its official local profile/config directory exists.
    Configured,
    /// Executable found on the machine.
    Installed,
    /// Built-in local intent runner (always ready when `ffc` is present).
    BuiltinReady,
    /// Not detected on this machine.
    NotFound,
}

impl AiAgentStatus {
    pub fn is_available(self) -> bool {
        matches!(
            self,
            Self::Configured | Self::Installed | Self::BuiltinReady
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetectedAiAgent {
    pub kind: AiAgentKind,
    pub executable: Option<PathBuf>,
    pub status: AiAgentStatus,
    pub mcp_auto_attach: bool,
    pub detail_zh: String,
    pub detail_en: String,
}

impl DetectedAiAgent {
    pub fn is_available(&self) -> bool {
        self.status.is_available()
    }
}

#[derive(Clone, Debug)]
pub struct AiMediaTaskContext {
    pub user_prompt: String,
    pub conversation_history: Vec<(String, String)>,
    pub selected_files: Vec<PathBuf>,
    pub queue_files: Vec<PathBuf>,
    pub active_mode: Mode,
    pub output_directory: Option<PathBuf>,
    pub ffc_executable: Option<PathBuf>,
    pub english: bool,
}

#[derive(Clone, Debug)]
pub struct AiAgentRunOutcome {
    pub success: bool,
    pub exit_code: Option<i32>,
    pub summary: String,
    pub stdout: String,
    pub stderr: String,
}

fn user_home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

fn candidate_bin_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(path_var) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path_var));
    }
    if let Some(home) = user_home_dir() {
        dirs.push(home.join(".local").join("bin"));
        dirs.push(home.join(".cargo").join("bin"));
        dirs.push(home.join(".bun").join("bin"));
        dirs.push(home.join(".volta").join("bin"));
        dirs.push(home.join(".npm-global").join("bin"));
    }
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
            dirs.push(appdata.join("npm"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            dirs.push(
                local
                    .join("Programs")
                    .join("OpenAI")
                    .join("Codex")
                    .join("bin"),
            );
            dirs.push(local.join("Programs").join("claude-code"));
            dirs.push(local.join("Programs").join("Trae").join("bin"));
            dirs.push(local.join("Programs").join("Doubao").join("bin"));
        }
    }
    dirs
}

fn find_executable(names: &[&str], search_dirs: &[PathBuf]) -> Option<PathBuf> {
    #[cfg(windows)]
    const EXTS: &[&str] = &["exe", "cmd", "bat"];
    #[cfg(not(windows))]
    const EXTS: &[&str] = &[""];

    for dir in search_dirs {
        if !dir.is_dir() {
            continue;
        }
        for name in names {
            for ext in EXTS {
                let file_name = if ext.is_empty() {
                    (*name).to_owned()
                } else {
                    format!("{name}.{ext}")
                };
                let candidate = dir.join(&file_name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
            // Also check extensionless binary on Windows (e.g. git-bash/shim) only after exe/cmd/bat
            #[cfg(windows)]
            {
                let bare = dir.join(name);
                if bare.is_file() {
                    return Some(bare);
                }
            }
        }
    }
    None
}

/// Checks only whether an agent's official config directory exists on disk.
/// Never reads file contents or credentials.
fn has_profile_dir(home: Option<&Path>, rel_paths: &[&[&str]]) -> bool {
    let Some(home) = home else {
        return false;
    };
    rel_paths.iter().any(|segments| {
        let mut p = home.to_path_buf();
        for seg in *segments {
            p.push(seg);
        }
        p.exists()
    })
}

struct AgentSpec {
    kind: AiAgentKind,
    commands: &'static [&'static str],
    profile_dirs: &'static [&'static [&'static str]],
}

const AGENT_SPECS: &[AgentSpec] = &[
    AgentSpec {
        kind: AiAgentKind::Codex,
        commands: &["codex"],
        profile_dirs: &[&[".codex"]],
    },
    AgentSpec {
        kind: AiAgentKind::ClaudeCode,
        commands: &["claude"],
        profile_dirs: &[&[".claude"], &[".claude.json"]],
    },
    AgentSpec {
        kind: AiAgentKind::Gemini,
        commands: &["gemini"],
        profile_dirs: &[&[".gemini"]],
    },
    AgentSpec {
        kind: AiAgentKind::Kimi,
        commands: &["kimi", "kimi-cli"],
        profile_dirs: &[&[".kimi"]],
    },
    AgentSpec {
        kind: AiAgentKind::Doubao,
        commands: &["doubao", "coze", "trae"],
        profile_dirs: &[&[".doubao"], &[".trae"], &[".coze"]],
    },
    AgentSpec {
        kind: AiAgentKind::Qwen,
        commands: &["qwen"],
        profile_dirs: &[&[".qwen"]],
    },
    AgentSpec {
        kind: AiAgentKind::OpenCode,
        commands: &["opencode"],
        profile_dirs: &[&[".config", "opencode"], &[".opencode"]],
    },
];

/// Discover locally installed/configured AI CLI agents without inspecting any secret contents.
pub fn detect_local_ai_agents(ffc_executable: Option<&Path>) -> Vec<DetectedAiAgent> {
    let dirs = candidate_bin_dirs();
    let home = user_home_dir();
    let mut agents = Vec::with_capacity(AGENT_SPECS.len() + 1);

    for spec in AGENT_SPECS {
        let exe = find_executable(spec.commands, &dirs);
        let has_profile = has_profile_dir(home.as_deref(), spec.profile_dirs);
        let (status, detail_zh, detail_en) = match (&exe, has_profile) {
            (Some(_), true) => (
                AiAgentStatus::Configured,
                if spec.kind.supports_auto_mcp() {
                    "已就绪 · 自动挂载 FFCraft MCP".to_owned()
                } else {
                    "已就绪 · 可调用本地 ffc / MCP".to_owned()
                },
                if spec.kind.supports_auto_mcp() {
                    "Ready · auto-attaches FFCraft MCP".to_owned()
                } else {
                    "Ready · invokes local ffc / MCP".to_owned()
                },
            ),
            (Some(_), false) => (
                AiAgentStatus::Installed,
                "已检测到 CLI（使用当前登录态运行）".to_owned(),
                "CLI detected (uses local sign-in)".to_owned(),
            ),
            (None, _) => (
                AiAgentStatus::NotFound,
                "未在本机 PATH 中检测到".to_owned(),
                "Not found in local PATH".to_owned(),
            ),
        };
        agents.push(DetectedAiAgent {
            kind: spec.kind,
            executable: exe,
            status,
            mcp_auto_attach: spec.kind.supports_auto_mcp(),
            detail_zh,
            detail_en,
        });
    }

    // Always append FFCraft built-in direct intent runner as zero-dependency fallback.
    let cli_ok = ffc_executable.is_some_and(Path::is_file);
    agents.push(DetectedAiAgent {
        kind: AiAgentKind::Builtin,
        executable: ffc_executable.map(Path::to_path_buf),
        status: if cli_ok {
            AiAgentStatus::BuiltinReady
        } else {
            AiAgentStatus::NotFound
        },
        mcp_auto_attach: false,
        detail_zh: if cli_ok {
            "免外部模型 · 本地快速解析常用媒体口令".to_owned()
        } else {
            "缺少同目录 ffc 可执行文件".to_owned()
        },
        detail_en: if cli_ok {
            "Offline quick parser for common media requests".to_owned()
        } else {
            "Missing sibling ffc executable".to_owned()
        },
    });

    // Sort: Configured first, then Installed, then BuiltinReady, then NotFound (preserving relative order).
    agents.sort_by_key(|a| match a.status {
        AiAgentStatus::Configured => 0,
        AiAgentStatus::Installed => 1,
        AiAgentStatus::BuiltinReady => 2,
        AiAgentStatus::NotFound => 3,
    });
    agents
}

/// Locate the optional standalone `ffcraft-mcp` binary (FFCraft Pro) without linking it.
///
/// Lookup order:
/// 1. `FFCRAFT_MCP_EXE` environment variable
/// 2. Sibling next to `hint` (e.g. `FFCraft.exe` or `ffc.exe`)
/// 3. Sibling next to current executable
/// 4. Local PATH / common user bin directories
pub fn find_mcp_server_executable(hint: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("FFCRAFT_MCP_EXE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    {
        return Some(p);
    }
    let bin_name = format!("ffcraft-mcp{}", std::env::consts::EXE_SUFFIX);
    if let Some(base) = hint {
        let candidate = base.with_file_name(&bin_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let candidate = exe.with_file_name(&bin_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let dirs = candidate_bin_dirs();
    find_executable(&["ffcraft-mcp"], &dirs)
}

/// Write a standalone MCP server JSON bridge config inside FFCraft's app data dir
/// so Claude Code / Kimi CLI can connect directly to the standalone `ffcraft-mcp` binary
/// without touching user global configs.
pub fn write_mcp_bridge_config(mcp_exe: &Path) -> Result<PathBuf> {
    let dir = WorkspaceHandoff::app_data_dir()?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("ai-mcp-bridge.json");
    let payload = json!({
        "mcpServers": {
            "ffcraft": {
                "command": mcp_exe.to_string_lossy(),
                "args": []
            }
        }
    });
    let bytes = serde_json::to_vec_pretty(&payload).map_err(|e| e.to_string())?;
    let mut tmp = tempfile::Builder::new()
        .prefix(".ai-mcp-bridge-")
        .suffix(".json")
        .tempfile_in(&dir)
        .map_err(|e| e.to_string())?;
    tmp.as_file_mut()
        .write_all(&bytes)
        .map_err(|e| e.to_string())?;
    tmp.persist(&path).map_err(|e| e.error.to_string())?;
    Ok(path)
}

fn clean_display_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        stripped.to_owned()
    } else {
        raw.into_owned()
    }
}

pub fn build_media_agent_prompt(ctx: &AiMediaTaskContext) -> String {
    let mut lines = Vec::new();
    lines.push("You are running inside the FFCraft desktop media studio assistant.".to_owned());
    lines.push(
        "Goal: fulfill the user's media processing request safely using FFCraft's MCP tools (`media_probe`, `media_scan_dir`, `media_plan`, `media_convert`, `media_compose`, `media_preview_analyze`, `preset_manage`, `workspace_handoff`)."
            .to_owned(),
    );
    if let Some(ffc) = ctx.ffc_executable.as_deref() {
        lines.push(format!(
            "If MCP tools are unavailable in this CLI session, invoke the local FFCraft CLI directly: \"{}\" (supports probe, convert, concat, split, frames, contact-sheet, slideshow, cut, reverse, stack, extract-subtitle, pdf, handoff).",
            clean_display_path(ffc)
        ));
    }
    lines.push(
        "Rules: Never overwrite source files. If the user asks to preview or adjust settings visually, call `workspace_handoff`. Reply concisely in the user's language with the exact output file path(s) and key metrics."
            .to_owned(),
    );

    let mode_name = match ctx.active_mode {
        Mode::Media => "Video / Media",
        Mode::Audio => "Audio",
        Mode::Image => "Image",
        Mode::Pdf => "PDF",
    };
    lines.push(format!("Active FFCraft workspace mode: {mode_name}"));

    if !ctx.selected_files.is_empty() {
        lines.push("Selected workspace input file(s):".to_owned());
        for p in ctx.selected_files.iter().take(20) {
            lines.push(format!("  - {}", clean_display_path(p)));
        }
    } else if !ctx.queue_files.is_empty() {
        lines.push("Workspace queue file(s):".to_owned());
        for p in ctx.queue_files.iter().take(20) {
            lines.push(format!("  - {}", clean_display_path(p)));
        }
    } else {
        lines.push("Workspace queue is currently empty (check if the user specified a path in their request).".to_owned());
    }

    if let Some(out_dir) = ctx.output_directory.as_deref() {
        lines.push(format!(
            "Preferred output directory: {}",
            clean_display_path(out_dir)
        ));
    }

    if !ctx.conversation_history.is_empty() {
        lines.push(String::new());
        lines.push("Recent conversation context in this thread:".to_owned());
        for (role, content) in ctx.conversation_history.iter().rev().take(6).rev() {
            let compact: String = content.trim().chars().take(480).collect();
            if !compact.is_empty() {
                lines.push(format!("  [{role}] {compact}"));
            }
        }
    }

    lines.push(String::new());
    lines.push("User request:".to_owned());
    lines.push(ctx.user_prompt.trim().to_owned());
    lines.join("\n")
}

/// Escape a path as a TOML basic string literal for `codex -c key=value`.
fn toml_string_literal(s: &str) -> String {
    let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

/// Safely resolve a standard npm `.cmd` shim (e.g. `%APPDATA%\npm\gemini.cmd`) directly into
/// `(node_exe, entry_script)` so we never pass user prompts or paths through `cmd.exe /C`.
#[cfg(windows)]
fn resolve_windows_npm_cmd_shim(shim: &Path) -> Option<(PathBuf, PathBuf)> {
    let shim_dir = shim.parent()?;
    let raw = fs::read_to_string(shim).ok()?;
    // Standard npm shims embed a relative script path such as `"%dp0%\node_modules\...\cli.js"`
    // or `"%_prog%" "%dp0%\node_modules\...\index.mjs" %*`.
    let mut entry_rel: Option<String> = None;
    for token in raw.split('"') {
        let trimmed = token.trim();
        let rel = trimmed
            .strip_prefix("%dp0%\\")
            .or_else(|| trimmed.strip_prefix("%~dp0"))
            .or_else(|| trimmed.strip_prefix("%dp0%/"));
        if let Some(rel) = rel {
            let clean = rel.trim_start_matches(['\\', '/']);
            let lower = clean.to_ascii_lowercase();
            if lower.ends_with(".js") || lower.ends_with(".mjs") || lower.ends_with(".cjs") {
                entry_rel = Some(clean.to_owned());
                break;
            }
        }
    }
    let entry_path = shim_dir.join(entry_rel?);
    if !entry_path.is_file() {
        return None;
    }
    // Prefer a sibling `node.exe`, otherwise locate `node.exe` in PATH / standard Node install dirs.
    let sibling_node = shim_dir.join("node.exe");
    let node_exe = if sibling_node.is_file() {
        sibling_node
    } else {
        let mut dirs = candidate_bin_dirs();
        if let Some(pf) = std::env::var_os("ProgramFiles").map(PathBuf::from) {
            dirs.push(pf.join("nodejs"));
        }
        find_executable(&["node"], &dirs)?
    };
    Some((node_exe, entry_path))
}

/// Build `(program, args, working_dir)` for executing a non-interactive local AI Agent command.
///
/// `mcp_exe` should point to the standalone `ffcraft-mcp` binary (FFCraft Pro) when installed.
pub fn build_agent_command(
    agent: &DetectedAiAgent,
    full_prompt: &str,
    mcp_exe: Option<&Path>,
    bridge_config: Option<&Path>,
    working_dir: Option<&Path>,
) -> Result<(PathBuf, Vec<OsString>, Option<PathBuf>)> {
    let exe = agent
        .executable
        .clone()
        .ok_or_else(|| format!("{} executable not found", agent.kind.name(true)))?;

    let mut raw_args: Vec<OsString> = Vec::new();
    match agent.kind {
        AiAgentKind::Codex => {
            raw_args.push("exec".into());
            raw_args.push("--skip-git-repo-check".into());
            raw_args.push("--color".into());
            raw_args.push("never".into());
            raw_args.push("--ephemeral".into());
            if let Some(dir) = working_dir
                && dir.is_dir()
            {
                raw_args.push("-C".into());
                raw_args.push(dir.as_os_str().to_owned());
            }
            if let Some(mcp_bin) = mcp_exe {
                let clean = clean_display_path(mcp_bin);
                raw_args.push("-c".into());
                raw_args.push(
                    format!(
                        "mcp_servers.ffcraft.command={}",
                        toml_string_literal(&clean)
                    )
                    .into(),
                );
                raw_args.push("-c".into());
                raw_args.push("mcp_servers.ffcraft.args=[]".into());
            }
            raw_args.push(full_prompt.into());
        }
        AiAgentKind::ClaudeCode => {
            raw_args.push("-p".into());
            raw_args.push(full_prompt.into());
            raw_args.push("--output-format".into());
            raw_args.push("text".into());
            if let Some(cfg) = bridge_config {
                raw_args.push("--mcp-config".into());
                raw_args.push(cfg.as_os_str().to_owned());
                raw_args.push("--allowedTools".into());
                raw_args.push("mcp__ffcraft__*".into());
            }
        }
        AiAgentKind::Gemini => {
            raw_args.push("-p".into());
            raw_args.push(full_prompt.into());
        }
        AiAgentKind::Kimi => {
            raw_args.push("--print".into());
            if let Some(cfg) = bridge_config {
                raw_args.push("--mcp-config-file".into());
                raw_args.push(cfg.as_os_str().to_owned());
            }
            raw_args.push("-p".into());
            raw_args.push(full_prompt.into());
        }
        AiAgentKind::Doubao | AiAgentKind::Qwen => {
            raw_args.push("-p".into());
            raw_args.push(full_prompt.into());
        }
        AiAgentKind::OpenCode => {
            raw_args.push("run".into());
            raw_args.push(full_prompt.into());
        }
        AiAgentKind::Builtin => {
            return Err("Builtin agent uses direct intent execution".to_owned());
        }
    }

    // Never pass multi-line user prompts through `cmd.exe /C` (prevents shell metacharacter
    // injection and newline truncation). Resolve npm `.cmd` shims directly to `node.exe <entry.js>`.
    #[cfg(windows)]
    {
        let is_batch = exe
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"));
        if is_batch {
            let (node_exe, entry_js) = resolve_windows_npm_cmd_shim(&exe).ok_or_else(|| {
                format!(
                    "Unsupported Windows batch wrapper '{}': install the native .exe or Node npm shim so prompts run safely without cmd.exe.",
                    exe.display()
                )
            })?;
            let mut node_args = Vec::with_capacity(raw_args.len() + 1);
            node_args.push(entry_js.into_os_string());
            node_args.extend(raw_args);
            return Ok((node_exe, node_args, working_dir.map(Path::to_path_buf)));
        }
    }

    Ok((exe, raw_args, working_dir.map(Path::to_path_buf)))
}

/// Parse common Chinese/English spoken media instructions into one or more per-file `ffc` CLI
/// command argument lists matching `apps/cli/src/job.rs` exactly.
pub fn parse_builtin_ffc_args(ctx: &AiMediaTaskContext) -> Result<Vec<Vec<OsString>>> {
    let text = ctx.user_prompt.trim();
    if text.is_empty() {
        return Err(if ctx.english {
            "Please describe how you want to process the media."
        } else {
            "请先输入你想如何处理媒体文件。"
        }
        .to_owned());
    }
    let targets: Vec<&PathBuf> = if !ctx.selected_files.is_empty() {
        ctx.selected_files.iter().collect()
    } else {
        ctx.queue_files.iter().collect()
    };
    if targets.is_empty() {
        return Err(if ctx.english {
            "No input files in the workspace yet. Drop or add files first."
        } else {
            "工作区还没有输入文件，请先拖入或添加文件。"
        }
        .to_owned());
    }

    let lower = text.to_lowercase();

    // Probe / inspect intent (one `ffc probe <file>` invocation per file)
    if lower.contains("信息")
        || lower.contains("查看")
        || lower.contains("分析")
        || lower.contains("probe")
        || lower.contains("inspect")
        || lower.contains("info")
    {
        return Ok(targets
            .into_iter()
            .map(|f| vec!["probe".into(), f.as_os_str().to_owned()])
            .collect());
    }

    // Build shared `ffc convert <file> [flags...]` options verified against `apps/cli/src/job.rs`
    let mut flags: Vec<OsString> = Vec::new();

    // Format detection
    let format = if lower.contains("gif") || lower.contains("动图") {
        Some("gif")
    } else if lower.contains("mp3") {
        Some("mp3")
    } else if lower.contains("wav") || lower.contains("无损音频") {
        Some("wav")
    } else if lower.contains("flac") {
        Some("flac")
    } else if lower.contains("m4a") || lower.contains("提取音频") || lower.contains("extract audio")
    {
        Some("m4a")
    } else if lower.contains("webp") {
        Some("webp")
    } else if lower.contains("jpg") || lower.contains("jpeg") {
        Some("jpg")
    } else if lower.contains("png") {
        Some("png")
    } else if lower.contains("mkv") {
        Some("mkv")
    } else if lower.contains("webm") {
        Some("webm")
    } else if lower.contains("mp4") {
        Some("mp4")
    } else {
        None
    };
    if let Some(fmt) = format {
        flags.push("--format".into());
        flags.push(fmt.into());
    }

    // Target MiB extraction (e.g. "20mb", "20m", "20 mib", "压到15M")
    if let Some(mib) = extract_number_before_units(&lower, &["mib", "mb", "兆", "m"]) {
        flags.push("--target-mib".into());
        flags.push(format!("{mib}").into());
    } else if lower.contains("微信") || lower.contains("wechat") || lower.contains("discord") {
        flags.push("--target-mib".into());
        flags.push("20".into());
    }

    // Resolution cap (e.g. 1080p, 720p, 480p)
    if lower.contains("1080p") || lower.contains("1080") {
        flags.push("--max-height".into());
        flags.push("1080".into());
    } else if lower.contains("720p") || lower.contains("720") {
        flags.push("--max-height".into());
        flags.push("720".into());
    } else if lower.contains("480p") || lower.contains("480") {
        flags.push("--max-height".into());
        flags.push("480".into());
    }

    // Aspect ratio (`--aspect` & `--aspect-mode` per apps/cli/src/job.rs)
    if lower.contains("9:16")
        || lower.contains("竖屏")
        || lower.contains("抖音")
        || lower.contains("小红书")
    {
        flags.push("--aspect".into());
        flags.push("9:16".into());
        if lower.contains("模糊") || lower.contains("blur") {
            flags.push("--aspect-mode".into());
            flags.push("pad_blur".into());
        }
    } else if lower.contains("16:9") || lower.contains("横屏") {
        flags.push("--aspect".into());
        flags.push("16:9".into());
    } else if lower.contains("1:1") || lower.contains("正方形") || lower.contains("方形") {
        flags.push("--aspect".into());
        flags.push("1:1".into());
    }

    // Mute / remove audio (`--audio remove` per apps/cli/src/job.rs)
    if lower.contains("静音")
        || lower.contains("去掉声音")
        || lower.contains("去声音")
        || lower.contains("mute")
    {
        flags.push("--audio".into());
        flags.push("remove".into());
    }

    // Audio processing flags
    if lower.contains("响度") || lower.contains("loudnorm") || lower.contains("均衡") {
        flags.push("--normalize".into());
    }
    if lower.contains("消除人声") || lower.contains("伴奏") || lower.contains("remove vocals")
    {
        flags.push("--remove-vocals".into());
    }
    if lower.contains("清除元数据") || lower.contains("隐私") || lower.contains("strip metadata")
    {
        flags.push("--clear-metadata".into());
    }

    // Auto-crop black bars
    if lower.contains("去黑边") || lower.contains("黑边") || lower.contains("auto crop") {
        flags.push("--auto-crop".into());
    }

    // Speed
    if let Some(speed) = extract_number_before_units(&lower, &["倍速", "倍", "x"])
        && (0.25..=4.0).contains(&speed)
    {
        flags.push("--speed".into());
        flags.push(format!("{speed}").into());
    }

    if let Some(out_dir) = ctx.output_directory.as_deref() {
        flags.push("--out-dir".into());
        flags.push(out_dir.as_os_str().to_owned());
    }

    Ok(targets
        .into_iter()
        .map(|f| {
            let mut cmd = Vec::with_capacity(flags.len() + 2);
            cmd.push("convert".into());
            cmd.push(f.as_os_str().to_owned());
            cmd.extend(flags.iter().cloned());
            cmd
        })
        .collect())
}

fn extract_number_before_units(text: &str, units: &[&str]) -> Option<f64> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    for (idx, &(byte_pos, ch)) in chars.iter().enumerate() {
        if !ch.is_ascii_digit() {
            continue;
        }
        let mut end = idx;
        let mut seen_dot = false;
        while end < chars.len() {
            let c = chars[end].1;
            if c.is_ascii_digit() {
                end += 1;
            } else if c == '.' && !seen_dot {
                seen_dot = true;
                end += 1;
            } else {
                break;
            }
        }
        let end_byte = if end < chars.len() {
            chars[end].0
        } else {
            text.len()
        };
        let rest = text[end_byte..].trim_start();
        let matched = units.iter().any(|u| {
            if let Some(after) = rest.strip_prefix(u) {
                // Avoid matching single-letter 'm' inside words like "mp4" or "mp3"
                if *u == "m" || *u == "x" {
                    after.is_empty()
                        || !after
                            .chars()
                            .next()
                            .is_some_and(|c| c.is_ascii_alphanumeric())
                } else {
                    true
                }
            } else {
                false
            }
        });
        if matched
            && let Ok(val) = text[byte_pos..end_byte].parse::<f64>()
            && val > 0.0
        {
            return Some(val);
        }
    }
    None
}

/// Execute a natural-language media task using the selected local AI agent (or built-in direct runner).
pub fn run_ai_media_task(
    agent: &DetectedAiAgent,
    ctx: &AiMediaTaskContext,
    cancel: &Cancellation,
    on_line: impl FnMut(bool, &str) + Send + 'static,
) -> Result<AiAgentRunOutcome> {
    let working_dir = ctx
        .selected_files
        .first()
        .or_else(|| ctx.queue_files.first())
        .and_then(|p| p.parent())
        .map(Path::to_path_buf);

    if agent.kind == AiAgentKind::Builtin {
        let ffc = ctx
            .ffc_executable
            .as_deref()
            .filter(|p| p.is_file())
            .ok_or_else(|| {
                if ctx.english {
                    "ffc executable not found beside desktop app".to_owned()
                } else {
                    "未找到同目录下的 ffc 可执行文件".to_owned()
                }
            })?;
        let commands = parse_builtin_ffc_args(ctx)?;
        let total = commands.len();
        let shared_cb = std::sync::Arc::new(std::sync::Mutex::new(on_line));
        let mut combined_out = Vec::new();
        let mut combined_err = Vec::new();
        let mut all_ok = true;
        let mut last_code = Some(0);
        for (idx, args) in commands.into_iter().enumerate() {
            cancel.check()?;
            let preview = args
                .iter()
                .map(|a| a.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" ");
            if let Ok(mut cb) = shared_cb.lock() {
                cb(false, &format!("[{}/{total}] $ ffc {preview}", idx + 1));
            }
            let cb_ref = std::sync::Arc::clone(&shared_cb);
            let step_started = std::time::Instant::now();
            let out = process::run_streaming(
                ffc,
                &args,
                working_dir.as_deref(),
                cancel,
                Duration::from_secs(600),
                move |is_err, line| {
                    if let Ok(mut cb) = cb_ref.lock() {
                        cb(is_err, line);
                    }
                },
            )?;
            let step_ms = step_started.elapsed().as_millis() as u64;
            let tool_name = args
                .first()
                .map(|a| format!("ffc.{}", a.to_string_lossy()))
                .unwrap_or_else(|| "ffc.convert".to_owned());
            let step_preview = if !out.stdout.trim().is_empty() {
                out.stdout.trim()
            } else if !out.stderr.trim().is_empty() {
                out.stderr.trim()
            } else {
                preview.as_str()
            };
            crate::record_mcp_event(
                "FFCraft AI (Quick)",
                &tool_name,
                out.success,
                step_ms,
                &format!("ffc {preview}"),
                step_preview,
            );
            if !out.stdout.trim().is_empty() {
                combined_out.push(out.stdout.trim().to_owned());
            }
            if !out.stderr.trim().is_empty() {
                combined_err.push(out.stderr.trim().to_owned());
            }
            last_code = out.exit_code;
            if !out.success {
                all_ok = false;
                break;
            }
        }
        let summary = if all_ok {
            if ctx.english {
                format!("Completed {total} file(s) via FFCraft Quick")
            } else {
                format!("已通过 FFCraft 快捷直达完成 {total} 个文件处理")
            }
        } else if ctx.english {
            format!("Failed (exit {last_code:?})")
        } else {
            format!("执行失败（退出码 {last_code:?}）")
        };
        return Ok(AiAgentRunOutcome {
            success: all_ok,
            exit_code: last_code,
            summary,
            stdout: combined_out.join("\n"),
            stderr: combined_err.join("\n"),
        });
    }

    let mcp_exe = find_mcp_server_executable(ctx.ffc_executable.as_deref());
    let bridge_config = mcp_exe
        .as_deref()
        .and_then(|mcp| write_mcp_bridge_config(mcp).ok());

    let full_prompt = build_media_agent_prompt(ctx);
    let (program, args, cwd) = build_agent_command(
        agent,
        &full_prompt,
        mcp_exe.as_deref(),
        bridge_config.as_deref(),
        working_dir.as_deref(),
    )?;

    let started_unix_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let run_started = std::time::Instant::now();
    let out = process::run_streaming(
        &program,
        &args,
        cwd.as_deref(),
        cancel,
        Duration::from_secs(600),
        on_line,
    )?;
    let elapsed_ms = run_started.elapsed().as_millis() as u64;

    let summary = if out.success {
        if ctx.english {
            format!("{} completed the task", agent.kind.name(true))
        } else {
            format!("{} 已完成媒体处理", agent.kind.name(false))
        }
    } else if ctx.english {
        format!("{} exited with {:?}", agent.kind.name(true), out.exit_code)
    } else {
        format!(
            "{} 执行结束（退出码 {:?}）",
            agent.kind.name(false),
            out.exit_code
        )
    };

    // Ensure every FFCraft AI execution has at least one visible trace entry in MCP logs even
    // when the external agent answered directly or invoked `ffc` CLI instead of stdio MCP.
    let had_mcp_event = crate::read_recent_mcp_events(20)
        .iter()
        .any(|ev| ev.timestamp_unix_ms >= started_unix_ms.saturating_sub(1000));
    if !had_mcp_event {
        let preview = if !out.stdout.trim().is_empty() {
            out.stdout.trim()
        } else {
            out.stderr.trim()
        };
        crate::record_mcp_event(
            agent.kind.name(ctx.english),
            "ai_agent_exec",
            out.success,
            elapsed_ms,
            &summary,
            preview,
        );
    }

    Ok(AiAgentRunOutcome {
        success: out.success,
        exit_code: out.exit_code,
        summary,
        stdout: out.stdout,
        stderr: out.stderr,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_command_attaches_ffcraft_mcp_server() {
        let agent = DetectedAiAgent {
            kind: AiAgentKind::Codex,
            executable: Some(PathBuf::from(r"C:\Tools\codex.exe")),
            status: AiAgentStatus::Configured,
            mcp_auto_attach: true,
            detail_zh: String::new(),
            detail_en: String::new(),
        };
        let mcp_bin = PathBuf::from(r"C:\FFCraft\ffcraft-mcp.exe");
        let (prog, args, _) =
            build_agent_command(&agent, "compress video", Some(&mcp_bin), None, None).unwrap();
        assert_eq!(prog, PathBuf::from(r"C:\Tools\codex.exe"));
        let joined: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(joined.contains(&"exec".to_owned()));
        assert!(joined.contains(&"--skip-git-repo-check".to_owned()));
        assert!(
            joined
                .iter()
                .any(|a| a.starts_with("mcp_servers.ffcraft.command="))
        );
        assert!(joined.iter().any(|a| a == "mcp_servers.ffcraft.args=[]"));
    }

    #[test]
    fn claude_command_attaches_mcp_bridge_json() {
        let agent = DetectedAiAgent {
            kind: AiAgentKind::ClaudeCode,
            executable: Some(PathBuf::from(r"C:\Tools\claude.exe")),
            status: AiAgentStatus::Configured,
            mcp_auto_attach: true,
            detail_zh: String::new(),
            detail_en: String::new(),
        };
        let bridge = PathBuf::from(r"C:\AppData\ai-mcp-bridge.json");
        let (prog, args, _) =
            build_agent_command(&agent, "make gif", None, Some(&bridge), None).unwrap();
        assert_eq!(prog, PathBuf::from(r"C:\Tools\claude.exe"));
        let joined: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(joined.contains(&"-p".to_owned()));
        assert!(joined.contains(&"--mcp-config".to_owned()));
        assert!(joined.contains(&"mcp__ffcraft__*".to_owned()));
    }

    #[test]
    fn builtin_parser_handles_spoken_zh_and_en_requests() {
        let ctx = AiMediaTaskContext {
            user_prompt: "帮我压缩到15MB，转9:16竖屏模糊背景并且静音".into(),
            conversation_history: Vec::new(),
            selected_files: vec![
                PathBuf::from(r"D:\clip1.mp4"),
                PathBuf::from(r"D:\clip2.mp4"),
            ],
            queue_files: vec![],
            active_mode: Mode::Media,
            output_directory: Some(PathBuf::from(r"D:\out")),
            ffc_executable: None,
            english: false,
        };
        let commands = parse_builtin_ffc_args(&ctx).unwrap();
        assert_eq!(commands.len(), 2);
        let strs: Vec<String> = commands[0]
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(strs[0], "convert");
        assert_eq!(strs[1], r"D:\clip1.mp4");
        assert!(strs.contains(&"--target-mib".to_owned()));
        assert!(strs.contains(&"15".to_owned()));
        assert!(strs.contains(&"--aspect".to_owned()));
        assert!(strs.contains(&"9:16".to_owned()));
        assert!(strs.contains(&"--aspect-mode".to_owned()));
        assert!(strs.contains(&"pad_blur".to_owned()));
        assert!(strs.contains(&"--audio".to_owned()));
        assert!(strs.contains(&"remove".to_owned()));
        assert!(strs.contains(&"--out-dir".to_owned()));
        assert!(strs.contains(&r"D:\out".to_owned()));
    }

    #[cfg(windows)]
    #[test]
    fn windows_cmd_shim_resolves_node_directly_without_cmd_exe() {
        let dir = tempfile::tempdir().unwrap();
        let node_fake = dir.path().join("node.exe");
        fs::write(&node_fake, b"").unwrap();
        let entry = dir
            .path()
            .join("node_modules")
            .join("gemini")
            .join("cli.js");
        fs::create_dir_all(entry.parent().unwrap()).unwrap();
        fs::write(&entry, b"// entry").unwrap();
        let shim = dir.path().join("gemini.cmd");
        fs::write(
            &shim,
            "@ECHO off\r\n\"%dp0%\\node.exe\" \"%dp0%\\node_modules\\gemini\\cli.js\" %*\r\n",
        )
        .unwrap();
        let agent = DetectedAiAgent {
            kind: AiAgentKind::Gemini,
            executable: Some(shim),
            status: AiAgentStatus::Configured,
            mcp_auto_attach: false,
            detail_zh: String::new(),
            detail_en: String::new(),
        };
        let (prog, args, _) =
            build_agent_command(&agent, "line1\nline2 & calc.exe", None, None, None).unwrap();
        assert_eq!(prog, node_fake);
        assert_eq!(PathBuf::from(&args[0]), entry);
        assert_eq!(args[1], "-p");
        assert_eq!(args[2], "line1\nline2 & calc.exe");

        // Unknown non-npm `.bat` must be rejected rather than falling back to cmd.exe /C.
        let raw_bat = dir.path().join("unknown.bat");
        fs::write(&raw_bat, "@echo off\r\necho hello\r\n").unwrap();
        let bad_agent = DetectedAiAgent {
            executable: Some(raw_bat),
            ..agent
        };
        assert!(build_agent_command(&bad_agent, "test", None, None, None).is_err());
    }

    #[test]
    fn number_extractor_ignores_mp4_as_megabytes() {
        assert_eq!(
            extract_number_before_units("convert to mp4", &["mib", "mb", "m"]),
            None
        );
        assert_eq!(
            extract_number_before_units("压到 20mb mp4", &["mib", "mb", "m"]),
            Some(20.0)
        );
        assert_eq!(
            extract_number_before_units("2倍速播放", &["倍速", "倍", "x"]),
            Some(2.0)
        );
    }
}
