use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::{Result, WorkspaceHandoff};

pub const MCP_SESSIONS_DIR: &str = "mcp-sessions";
pub const MCP_EVENTS_FILENAME: &str = "mcp-events.jsonl";
const MCP_EVENTS_MAX_LINES: usize = 150;
/// Consider a session stale if it has missed heartbeats for longer than this window.
pub const MCP_SESSION_STALE_MS: u64 = 10_000;
/// Remove leftover dead session files older than this threshold.
const MCP_SESSION_GC_MS: u64 = 60_000;
const HEARTBEAT_INTERVAL_MS: u64 = 2_500;

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpSessionState {
    Initializing,
    Connected,
    Busy,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct McpSessionRecord {
    pub version: u32,
    pub pid: u32,
    pub state: McpSessionState,
    #[serde(default)]
    pub client_name: String,
    #[serde(default)]
    pub client_version: String,
    #[serde(default)]
    pub protocol_version: String,
    pub started_at_unix_ms: u64,
    pub last_heartbeat_unix_ms: u64,
    pub last_activity_unix_ms: u64,
    #[serde(default)]
    pub active_tool: Option<String>,
    #[serde(default)]
    pub calls_completed: u64,
}

impl McpSessionRecord {
    pub fn display_client(&self) -> String {
        let name = self.client_name.trim();
        if name.is_empty() {
            format!("MCP #{}", self.pid)
        } else {
            name.to_owned()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct McpClientConfigStatus {
    pub id: &'static str,
    pub name_zh: &'static str,
    pub name_en: &'static str,
    pub config_path: PathBuf,
    pub configured: bool,
    pub configured_command: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum McpConnectionSummary {
    /// At least one live MCP session is currently running a tool.
    Busy,
    /// One or more live MCP sessions are connected & idle.
    Connected,
    /// `ffc` is present and at least one AI client config has `ffcraft` registered, awaiting launch.
    Standby,
    /// `ffc` is present, no active sessions and no detected client configs yet.
    Disconnected,
    /// `ffc` executable is missing beside the desktop binary.
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct McpOverview {
    pub summary: McpConnectionSummary,
    pub cli_available: bool,
    pub sessions: Vec<McpSessionRecord>,
    pub clients: Vec<McpClientConfigStatus>,
}

impl Default for McpOverview {
    fn default() -> Self {
        Self {
            summary: McpConnectionSummary::Disconnected,
            cli_available: false,
            sessions: Vec::new(),
            clients: Vec::new(),
        }
    }
}

impl McpOverview {
    pub fn active_tool(&self) -> Option<&str> {
        self.sessions.iter().find_map(|s| s.active_tool.as_deref())
    }

    pub fn configured_client_count(&self) -> usize {
        self.clients.iter().filter(|c| c.configured).count()
    }

    /// Compare only fields rendered in the UI, ignoring heartbeat/activity timestamps that tick
    /// every few seconds so the desktop window does not repaint needlessly while idle.
    pub fn ui_eq(&self, other: &Self) -> bool {
        self.summary == other.summary
            && self.cli_available == other.cli_available
            && self.clients == other.clients
            && self.sessions.len() == other.sessions.len()
            && self.sessions.iter().zip(&other.sessions).all(|(a, b)| {
                a.pid == b.pid
                    && a.state == b.state
                    && a.client_name == b.client_name
                    && a.client_version == b.client_version
                    && a.protocol_version == b.protocol_version
                    && a.active_tool == b.active_tool
                    && a.calls_completed == b.calls_completed
            })
    }
}

pub fn sessions_dir() -> Result<PathBuf> {
    Ok(WorkspaceHandoff::app_data_dir()?.join(MCP_SESSIONS_DIR))
}

fn write_record_atomic(path: &Path, record: &McpSessionRecord) -> Result<()> {
    let parent = path
        .parent()
        .ok_or("Missing MCP sessions parent directory")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec(record).map_err(|e| e.to_string())?;
    let mut tmp = tempfile::Builder::new()
        .prefix(".session-")
        .suffix(".json")
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?;
    tmp.as_file_mut()
        .write_all(&bytes)
        .map_err(|e| e.to_string())?;
    tmp.persist(path).map_err(|e| e.error.to_string())?;
    Ok(())
}

/// RAII session presence + heartbeat guard owned by `ffc mcp`.
/// Automatically publishes live connection / tool execution status and cleans up on drop.
pub struct McpSessionGuard {
    path: PathBuf,
    record: Arc<Mutex<McpSessionRecord>>,
    stop: Arc<AtomicBool>,
    heartbeat: Option<JoinHandle<()>>,
}

impl McpSessionGuard {
    pub fn start() -> Option<Self> {
        let dir = sessions_dir().ok()?;
        let pid = std::process::id();
        let path = dir.join(format!("session-{pid}.json"));
        let now = now_unix_ms();
        let initial = McpSessionRecord {
            version: 1,
            pid,
            state: McpSessionState::Initializing,
            client_name: String::new(),
            client_version: String::new(),
            protocol_version: String::new(),
            started_at_unix_ms: now,
            last_heartbeat_unix_ms: now,
            last_activity_unix_ms: now,
            active_tool: None,
            calls_completed: 0,
        };
        let _ = write_record_atomic(&path, &initial);
        let record = Arc::new(Mutex::new(initial));
        let stop = Arc::new(AtomicBool::new(false));

        let hb_path = path.clone();
        let hb_rec = Arc::clone(&record);
        let hb_stop = Arc::clone(&stop);
        let heartbeat = thread::Builder::new()
            .name("mcp-heartbeat".into())
            .spawn(move || {
                while !hb_stop.load(Ordering::Relaxed) {
                    for _ in 0..25 {
                        if hb_stop.load(Ordering::Relaxed) {
                            return;
                        }
                        thread::sleep(Duration::from_millis(HEARTBEAT_INTERVAL_MS / 25));
                    }
                    if hb_stop.load(Ordering::Relaxed) {
                        return;
                    }
                    let Ok(mut guard) = hb_rec.lock() else {
                        return;
                    };
                    guard.last_heartbeat_unix_ms = now_unix_ms();
                    let _ = write_record_atomic(&hb_path, &guard);
                }
            })
            .ok();

        Some(Self {
            path,
            record,
            stop,
            heartbeat,
        })
    }

    pub fn mark_connected(&self, client_name: &str, client_version: &str, protocol_version: &str) {
        self.update(|rec| {
            rec.state = McpSessionState::Connected;
            if !client_name.trim().is_empty() {
                rec.client_name = client_name.trim().to_owned();
            }
            if !client_version.trim().is_empty() {
                rec.client_version = client_version.trim().to_owned();
            }
            rec.protocol_version = protocol_version.to_owned();
            rec.last_activity_unix_ms = now_unix_ms();
        });
    }

    pub fn begin_tool(&self, tool_name: &str) {
        self.update(|rec| {
            rec.state = McpSessionState::Busy;
            rec.active_tool = Some(tool_name.to_owned());
            rec.last_activity_unix_ms = now_unix_ms();
        });
    }

    pub fn end_tool(&self) {
        self.update(|rec| {
            rec.state = McpSessionState::Connected;
            rec.active_tool = None;
            rec.calls_completed = rec.calls_completed.saturating_add(1);
            rec.last_activity_unix_ms = now_unix_ms();
        });
    }

    pub fn touch(&self) {
        self.update(|rec| {
            rec.last_activity_unix_ms = now_unix_ms();
        });
    }

    pub fn client_name(&self) -> String {
        self.record
            .lock()
            .map(|r| r.display_client())
            .unwrap_or_else(|_| "MCP".into())
    }

    fn update(&self, f: impl FnOnce(&mut McpSessionRecord)) {
        let Ok(mut guard) = self.record.lock() else {
            return;
        };
        f(&mut guard);
        guard.last_heartbeat_unix_ms = now_unix_ms();
        let _ = write_record_atomic(&self.path, &guard);
    }
}

impl Drop for McpSessionGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.heartbeat.take() {
            let _ = handle.join();
        }
        let _ = fs::remove_file(&self.path);
    }
}

fn check_client_config(
    id: &'static str,
    name_zh: &'static str,
    name_en: &'static str,
    config_path: PathBuf,
) -> McpClientConfigStatus {
    let mut configured = false;
    let mut configured_command = None;
    if let Ok(raw) = fs::read_to_string(&config_path) {
        let trimmed = raw.trim().trim_start_matches('\u{feff}');
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed)
            && let Some(entry) = val
                .get("mcpServers")
                .or_else(|| val.get("servers"))
                .and_then(|s| s.get("ffcraft").or_else(|| s.get("ffguitool")))
        {
            configured = true;
            configured_command = entry
                .get("command")
                .and_then(|v| v.as_str())
                .map(str::to_owned);
        }
    }
    McpClientConfigStatus {
        id,
        name_zh,
        name_en,
        config_path,
        configured,
        configured_command,
    }
}

pub fn known_client_configs() -> Vec<McpClientConfigStatus> {
    let mut list = Vec::new();
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
            list.push(check_client_config(
                "claude",
                "Claude Desktop",
                "Claude Desktop",
                appdata.join("Claude").join("claude_desktop_config.json"),
            ));
        }
        if let Some(home) = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
        {
            list.push(check_client_config(
                "cursor",
                "Cursor",
                "Cursor",
                home.join(".cursor").join("mcp.json"),
            ));
            list.push(check_client_config(
                "windsurf",
                "Windsurf",
                "Windsurf",
                home.join(".codeium")
                    .join("windsurf")
                    .join("mcp_config.json"),
            ));
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            list.push(check_client_config(
                "claude",
                "Claude Desktop",
                "Claude Desktop",
                home.join(".config")
                    .join("Claude")
                    .join("claude_desktop_config.json"),
            ));
            list.push(check_client_config(
                "cursor",
                "Cursor",
                "Cursor",
                home.join(".cursor").join("mcp.json"),
            ));
            list.push(check_client_config(
                "windsurf",
                "Windsurf",
                "Windsurf",
                home.join(".codeium")
                    .join("windsurf")
                    .join("mcp_config.json"),
            ));
        }
    }
    list
}

/// Inspect active MCP sessions (with stale-heartbeat filtering) and local AI client configs.
pub fn inspect_mcp_overview(cli_available: bool) -> McpOverview {
    let now = now_unix_ms();
    let mut sessions = Vec::new();
    if let Ok(dir) = sessions_dir()
        && let Ok(entries) = fs::read_dir(&dir)
    {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            // Skip atomic temp files like `.session-*.json`.
            if !name.starts_with("session-") || !name.ends_with(".json") {
                continue;
            }
            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            let Ok(rec) = serde_json::from_slice::<McpSessionRecord>(&bytes) else {
                continue;
            };
            let age = now.saturating_sub(rec.last_heartbeat_unix_ms);
            if age <= MCP_SESSION_STALE_MS {
                sessions.push(rec);
            } else if age >= MCP_SESSION_GC_MS {
                let _ = fs::remove_file(&path);
            }
        }
    }
    sessions.sort_by_key(|s| s.started_at_unix_ms);

    let clients = known_client_configs();
    let any_busy = sessions
        .iter()
        .any(|s| s.state == McpSessionState::Busy || s.active_tool.is_some());
    let summary = if any_busy {
        McpConnectionSummary::Busy
    } else if !sessions.is_empty() {
        McpConnectionSummary::Connected
    } else if !cli_available {
        McpConnectionSummary::Unavailable
    } else if clients.iter().any(|c| c.configured) {
        McpConnectionSummary::Standby
    } else {
        McpConnectionSummary::Disconnected
    };

    McpOverview {
        summary,
        cli_available,
        sessions,
        clients,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct McpEventRecord {
    pub timestamp_unix_ms: u64,
    pub client: String,
    pub tool: String,
    pub ok: bool,
    pub duration_ms: u64,
    pub summary: String,
    #[serde(default)]
    pub output_preview: String,
}

pub fn mcp_events_path() -> Result<PathBuf> {
    Ok(WorkspaceHandoff::app_data_dir()?.join(MCP_EVENTS_FILENAME))
}

/// Append an MCP tool/protocol event to `<app_data_dir>/mcp-events.jsonl` and keep only the
/// latest `MCP_EVENTS_MAX_LINES` entries so the desktop console can display live MCP activity.
pub fn record_mcp_event(
    client: &str,
    tool: &str,
    ok: bool,
    duration_ms: u64,
    summary: &str,
    output_preview: &str,
) {
    let Ok(path) = mcp_events_path() else {
        return;
    };
    let Some(parent) = path.parent() else {
        return;
    };
    let _ = fs::create_dir_all(parent);
    let truncated_preview: String = output_preview.chars().take(240).collect();
    let rec = McpEventRecord {
        timestamp_unix_ms: now_unix_ms(),
        client: client.trim().to_owned(),
        tool: tool.trim().to_owned(),
        ok,
        duration_ms,
        summary: summary.chars().take(180).collect(),
        output_preview: truncated_preview,
    };
    let Ok(line) = serde_json::to_string(&rec) else {
        return;
    };
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{line}");
    }
    // Trim occasionally when the file grows beyond ~64 KiB so normal appends avoid re-reading.
    if fs::metadata(&path).is_ok_and(|m| m.len() > 64 * 1024)
        && let Ok(raw) = fs::read_to_string(&path)
    {
        let lines: Vec<&str> = raw.lines().filter(|l| !l.trim().is_empty()).collect();
        if lines.len() > MCP_EVENTS_MAX_LINES + 40 {
            let keep = &lines[lines.len() - MCP_EVENTS_MAX_LINES..];
            let trimmed = format!("{}\n", keep.join("\n"));
            if let Ok(mut tmp) = tempfile::Builder::new()
                .prefix(".mcp-events-")
                .suffix(".jsonl")
                .tempfile_in(parent)
                && tmp.as_file_mut().write_all(trimmed.as_bytes()).is_ok()
            {
                let _ = tmp.persist(&path);
            }
        }
    }
}

/// Read the most recent `limit` MCP events in reverse-chronological (newest first) or chronological order.
pub fn read_recent_mcp_events(limit: usize) -> Vec<McpEventRecord> {
    let Ok(path) = mcp_events_path() else {
        return Vec::new();
    };
    let Ok(raw) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut parsed: Vec<McpEventRecord> = raw
        .lines()
        .filter_map(|line| serde_json::from_str::<McpEventRecord>(line).ok())
        .collect();
    if parsed.len() > limit {
        parsed.drain(0..(parsed.len() - limit));
    }
    parsed
}

pub fn clear_mcp_events() -> Result<()> {
    let path = mcp_events_path()?;
    if path.exists() {
        fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_record_roundtrip_and_display() {
        let rec = McpSessionRecord {
            version: 1,
            pid: 42,
            state: McpSessionState::Connected,
            client_name: "Cursor".into(),
            client_version: "1.0".into(),
            protocol_version: "2025-06-18".into(),
            started_at_unix_ms: 100,
            last_heartbeat_unix_ms: 200,
            last_activity_unix_ms: 200,
            active_tool: None,
            calls_completed: 3,
        };
        let json = serde_json::to_string(&rec).unwrap();
        let back: McpSessionRecord = serde_json::from_str(&json).unwrap();
        assert_eq!(back, rec);
        assert_eq!(back.display_client(), "Cursor");
    }
}
