//! Persistent, multi-session FFCraft AI chat history with retention-based auto-pruning.
//!
//! Stored atomically in `<FFCRAFT_APP_DATA>/ai-chat-history.json` (seamlessly migrating legacy
//! flat `Vec<AiChatMessage>` files on first load) and pruned according to the user's
//! FFCraft AI retention setting (`<FFCRAFT_APP_DATA>/ai-chat-retention`, falling back to the
//! shared activity log retention preference).

use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::activity::{LogRetention, data_dir, save_preference};

const HISTORY_FILE: &str = "ai-chat-history.json";
const RETENTION_FILE: &str = "ai-chat-retention";
const STORE_VERSION: u32 = 2;
const MAX_STORED_SESSIONS: usize = 80;
const MAX_MESSAGES_PER_SESSION: usize = 200;
const MAX_PROCESS_LINES: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AiChatRole {
    User,
    Agent,
    System,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct AiMcpEventSnapshot {
    pub(crate) timestamp_unix_ms: u64,
    pub(crate) client: String,
    pub(crate) tool: String,
    pub(crate) ok: bool,
    pub(crate) duration_ms: u64,
    pub(crate) summary: String,
    pub(crate) output_preview: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct AiTaskTrace {
    pub(crate) agent_id: String,
    pub(crate) agent_name: String,
    pub(crate) duration_ms: u64,
    pub(crate) input_files: Vec<PathBuf>,
    pub(crate) output_files: Vec<PathBuf>,
    /// Cached byte sizes corresponding to `output_files`, collected off the UI thread.
    pub(crate) output_file_sizes: Vec<u64>,
    pub(crate) mcp_tools: Vec<String>,
    pub(crate) summary: String,
    /// Captured live stdout/stderr & command execution steps shown inside the collapsible
    /// "Detailed analysis process" panel.
    pub(crate) process_lines: Vec<String>,
    /// Snapshot of MCP / tool events observed during this run so history remains traceable.
    pub(crate) mcp_events: Vec<AiMcpEventSnapshot>,
}

impl AiTaskTrace {
    pub(crate) fn has_details(&self) -> bool {
        !self.process_lines.is_empty()
            || !self.mcp_events.is_empty()
            || !self.mcp_tools.is_empty()
            || !self.input_files.is_empty()
            || !self.summary.is_empty()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct AiChatMessage {
    pub(crate) id: u64,
    pub(crate) timestamp_unix_ms: u64,
    pub(crate) role: AiChatRole,
    pub(crate) author: String,
    pub(crate) text: String,
    pub(crate) ok: bool,
    pub(crate) trace: Option<AiTaskTrace>,
    /// Files explicitly attached or mentioned with this user turn.
    pub(crate) attachments: Vec<PathBuf>,
}

impl Default for AiChatMessage {
    fn default() -> Self {
        Self {
            id: 0,
            timestamp_unix_ms: now_unix_ms(),
            role: AiChatRole::System,
            author: String::new(),
            text: String::new(),
            ok: true,
            trace: None,
            attachments: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct AiChatSession {
    pub(crate) id: u64,
    pub(crate) title: String,
    pub(crate) created_at_unix_ms: u64,
    pub(crate) updated_at_unix_ms: u64,
    pub(crate) pinned: bool,
    pub(crate) agent_id: Option<String>,
    pub(crate) messages: Vec<AiChatMessage>,
}

impl Default for AiChatSession {
    fn default() -> Self {
        let now = now_unix_ms();
        Self {
            id: 1,
            title: String::new(),
            created_at_unix_ms: now,
            updated_at_unix_ms: now,
            pinned: false,
            agent_id: None,
            messages: Vec::new(),
        }
    }
}

impl AiChatSession {
    pub(crate) fn display_title(&self, english: bool) -> String {
        let trimmed = self.title.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
        if let Some(first_user) = self.messages.iter().find(|m| m.role == AiChatRole::User) {
            let derived = auto_title_from_prompt(&first_user.text);
            if !derived.is_empty() {
                return derived;
            }
        }
        if english {
            "New conversation".to_owned()
        } else {
            "新对话".to_owned()
        }
    }

    pub(crate) fn all_output_files(&self) -> Vec<(PathBuf, Option<u64>)> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for msg in self.messages.iter().rev() {
            if let Some(trace) = &msg.trace {
                for (idx, path) in trace.output_files.iter().enumerate() {
                    let key = lexical_path_key(path);
                    if seen.insert(key) {
                        let bytes = trace.output_file_sizes.get(idx).copied().filter(|&b| b > 0);
                        out.push((path.clone(), bytes));
                    }
                }
            }
        }
        out
    }

    pub(crate) fn all_mcp_tools(&self) -> Vec<String> {
        let mut out = Vec::new();
        for msg in self.messages.iter().rev() {
            if let Some(trace) = &msg.trace {
                for tool in &trace.mcp_tools {
                    if !tool.is_empty() && !out.contains(tool) {
                        out.push(tool.clone());
                    }
                }
            }
        }
        out
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct AiChatStore {
    pub(crate) version: u32,
    pub(crate) active_session_id: u64,
    pub(crate) next_session_id: u64,
    pub(crate) next_msg_id: u64,
    pub(crate) sessions: Vec<AiChatSession>,
}

impl Default for AiChatStore {
    fn default() -> Self {
        let now = now_unix_ms();
        Self {
            version: STORE_VERSION,
            active_session_id: 1,
            next_session_id: 2,
            next_msg_id: 1,
            sessions: vec![AiChatSession {
                id: 1,
                title: String::new(),
                created_at_unix_ms: now,
                updated_at_unix_ms: now,
                pinned: false,
                agent_id: None,
                messages: Vec::new(),
            }],
        }
    }
}

impl AiChatStore {
    pub(crate) fn ensure_valid(&mut self) {
        if self.sessions.is_empty() {
            let now = now_unix_ms();
            let id = self.next_session_id.max(1);
            self.next_session_id = id.saturating_add(1);
            self.sessions.push(AiChatSession {
                id,
                title: String::new(),
                created_at_unix_ms: now,
                updated_at_unix_ms: now,
                pinned: false,
                agent_id: None,
                messages: Vec::new(),
            });
            self.active_session_id = id;
        }
        if !self.sessions.iter().any(|s| s.id == self.active_session_id) {
            self.active_session_id = self.sessions[0].id;
        }
        let max_sid = self.sessions.iter().map(|s| s.id).max().unwrap_or(0);
        if self.next_session_id <= max_sid {
            self.next_session_id = max_sid.saturating_add(1);
        }
        let max_mid = self
            .sessions
            .iter()
            .flat_map(|s| s.messages.iter().map(|m| m.id))
            .max()
            .unwrap_or(0);
        if self.next_msg_id <= max_mid {
            self.next_msg_id = max_mid.saturating_add(1);
        }
        self.version = STORE_VERSION;
    }

    pub(crate) fn active_session(&self) -> &AiChatSession {
        self.sessions
            .iter()
            .find(|s| s.id == self.active_session_id)
            .unwrap_or(&self.sessions[0])
    }

    pub(crate) fn active_session_mut(&mut self) -> &mut AiChatSession {
        let active_id = self.active_session_id;
        let idx = self
            .sessions
            .iter()
            .position(|s| s.id == active_id)
            .unwrap_or(0);
        &mut self.sessions[idx]
    }

    pub(crate) fn session_mut(&mut self, session_id: u64) -> Option<&mut AiChatSession> {
        self.sessions.iter_mut().find(|s| s.id == session_id)
    }

    pub(crate) fn create_session(&mut self, agent_id: Option<String>) -> u64 {
        // Reuse an already-empty active session if it's unpinned and unnamed so repeated clicks
        // on "New conversation" don't spam blank entries.
        if let Some(active) = self
            .sessions
            .iter_mut()
            .find(|s| s.id == self.active_session_id)
            && active.messages.is_empty()
            && active.title.trim().is_empty()
            && !active.pinned
        {
            active.updated_at_unix_ms = now_unix_ms();
            active.agent_id = agent_id;
            return active.id;
        }
        let id = self.next_session_id.max(1);
        self.next_session_id = id.saturating_add(1);
        let now = now_unix_ms();
        self.sessions.insert(
            0,
            AiChatSession {
                id,
                title: String::new(),
                created_at_unix_ms: now,
                updated_at_unix_ms: now,
                pinned: false,
                agent_id,
                messages: Vec::new(),
            },
        );
        self.active_session_id = id;
        id
    }

    pub(crate) fn delete_session(&mut self, session_id: u64) -> bool {
        let before = self.sessions.len();
        self.sessions.retain(|s| s.id != session_id);
        let removed = self.sessions.len() != before;
        self.ensure_valid();
        removed
    }

    pub(crate) fn push_message(&mut self, session_id: u64, mut msg: AiChatMessage) -> u64 {
        let id = self.next_msg_id.max(1);
        self.next_msg_id = id.saturating_add(1);
        msg.id = id;
        if msg.timestamp_unix_ms == 0 {
            msg.timestamp_unix_ms = now_unix_ms();
        }
        if let Some(trace) = msg.trace.as_mut()
            && trace.process_lines.len() > MAX_PROCESS_LINES
        {
            let excess = trace.process_lines.len() - MAX_PROCESS_LINES;
            trace.process_lines.drain(0..excess);
        }
        let now = msg.timestamp_unix_ms;
        if let Some(session) = self.session_mut(session_id) {
            if session.title.trim().is_empty() && msg.role == AiChatRole::User {
                session.title = auto_title_from_prompt(&msg.text);
            }
            session.updated_at_unix_ms = now;
            session.messages.push(msg);
            if session.messages.len() > MAX_MESSAGES_PER_SESSION {
                let excess = session.messages.len() - MAX_MESSAGES_PER_SESSION;
                session.messages.drain(0..excess);
            }
        }
        id
    }

    pub(crate) fn total_messages(&self) -> usize {
        self.sessions.iter().map(|s| s.messages.len()).sum()
    }
}

pub(crate) fn auto_title_from_prompt(prompt: &str) -> String {
    let first_line = prompt
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let cleaned = first_line.trim_start_matches('/').trim();
    if cleaned.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = cleaned.chars().collect();
    if chars.len() <= 26 {
        cleaned.to_owned()
    } else {
        let prefix: String = chars.into_iter().take(25).collect();
        format!("{prefix}…")
    }
}

pub(crate) fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn format_timestamp(ts_ms: u64) -> String {
    let secs = (ts_ms / 1000) as i64;
    chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0)
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

pub(crate) fn format_duration(duration_ms: u64, english: bool) -> String {
    let total_secs = duration_ms as f64 / 1000.0;
    if total_secs < 60.0 {
        if english {
            format!("{total_secs:.1}s")
        } else {
            format!("{total_secs:.1} 秒")
        }
    } else {
        let mins = duration_ms / 60_000;
        let secs = (duration_ms % 60_000) / 1000;
        if english {
            format!("{mins}m {secs}s")
        } else {
            format!("{mins} 分 {secs} 秒")
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum SessionTimeGroup {
    Pinned,
    Today,
    Yesterday,
    Last7Days,
    Older,
}

impl SessionTimeGroup {
    pub(crate) fn label(self, english: bool) -> &'static str {
        match (self, english) {
            (Self::Pinned, false) => "置顶对话",
            (Self::Today, false) => "今天",
            (Self::Yesterday, false) => "昨天",
            (Self::Last7Days, false) => "最近 7 天",
            (Self::Older, false) => "更早",
            (Self::Pinned, true) => "Pinned",
            (Self::Today, true) => "Today",
            (Self::Yesterday, true) => "Yesterday",
            (Self::Last7Days, true) => "Previous 7 Days",
            (Self::Older, true) => "Older",
        }
    }
}

pub(crate) fn session_time_group(session: &AiChatSession, now_ms: u64) -> SessionTimeGroup {
    if session.pinned {
        return SessionTimeGroup::Pinned;
    }
    let ts_secs = (session.updated_at_unix_ms / 1000) as i64;
    let now_secs = (now_ms / 1000) as i64;
    let Some(dt) = chrono::DateTime::<chrono::Utc>::from_timestamp(ts_secs, 0)
        .map(|d| d.with_timezone(&chrono::Local).date_naive())
    else {
        return SessionTimeGroup::Today;
    };
    let Some(today) = chrono::DateTime::<chrono::Utc>::from_timestamp(now_secs, 0)
        .map(|d| d.with_timezone(&chrono::Local).date_naive())
    else {
        return SessionTimeGroup::Today;
    };
    let days = today.signed_duration_since(dt).num_days();
    if days <= 0 {
        SessionTimeGroup::Today
    } else if days == 1 {
        SessionTimeGroup::Yesterday
    } else if days <= 7 {
        SessionTimeGroup::Last7Days
    } else {
        SessionTimeGroup::Older
    }
}

pub(crate) fn history_path() -> io::Result<PathBuf> {
    Ok(data_dir()?.join(HISTORY_FILE))
}

/// Loads FFCraft AI chat retention preference (`ai-chat-retention`), falling back to the
/// activity log retention preference for existing users.
pub(crate) fn load_retention() -> LogRetention {
    data_dir()
        .ok()
        .and_then(|dir| fs::read_to_string(dir.join(RETENTION_FILE)).ok())
        .map(|raw| LogRetention::parse(&raw))
        .unwrap_or_else(LogRetention::load)
}

pub(crate) fn save_retention(retention: LogRetention) -> io::Result<()> {
    save_preference(RETENTION_FILE, retention.as_key().as_bytes())
}

/// Loads persisted multi-session store (auto-migrating legacy `Vec<AiChatMessage>` files)
/// and prunes expired messages/sessions older than `retention`.
pub(crate) fn load_and_prune(retention: LogRetention) -> AiChatStore {
    let Ok(path) = history_path() else {
        return AiChatStore::default();
    };
    let Ok(bytes) = fs::read(&path) else {
        return AiChatStore::default();
    };
    let mut store = if let Ok(store) = serde_json::from_slice::<AiChatStore>(&bytes) {
        store
    } else if let Ok(legacy_msgs) = serde_json::from_slice::<Vec<AiChatMessage>>(&bytes) {
        migrate_legacy_messages(legacy_msgs)
    } else {
        AiChatStore::default()
    };
    store.ensure_valid();
    let removed = prune_store(&mut store, retention, now_unix_ms());
    if removed > 0 {
        let _ = save_store(&store);
    }
    store
}

fn migrate_legacy_messages(legacy_msgs: Vec<AiChatMessage>) -> AiChatStore {
    if legacy_msgs.is_empty() {
        return AiChatStore::default();
    }
    let created = legacy_msgs
        .first()
        .map(|m| m.timestamp_unix_ms)
        .filter(|&ts| ts > 0)
        .unwrap_or_else(now_unix_ms);
    let updated = legacy_msgs
        .last()
        .map(|m| m.timestamp_unix_ms)
        .filter(|&ts| ts > 0)
        .unwrap_or(created);
    let title = legacy_msgs
        .iter()
        .find(|m| m.role == AiChatRole::User)
        .map(|m| auto_title_from_prompt(&m.text))
        .unwrap_or_default();
    let next_msg_id = legacy_msgs
        .iter()
        .map(|m| m.id)
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    let mut store = AiChatStore {
        version: STORE_VERSION,
        active_session_id: 1,
        next_session_id: 2,
        next_msg_id,
        sessions: vec![AiChatSession {
            id: 1,
            title,
            created_at_unix_ms: created,
            updated_at_unix_ms: updated,
            pinned: false,
            agent_id: None,
            messages: legacy_msgs,
        }],
    };
    store.ensure_valid();
    store
}

pub(crate) fn prune_store(store: &mut AiChatStore, retention: LogRetention, now_ms: u64) -> usize {
    let before_msgs = store.total_messages();
    let before_sessions = store.sessions.len();
    let keep_secs = retention.seconds();
    if keep_secs > 0 {
        let cutoff = now_ms.saturating_sub(keep_secs.saturating_mul(1000));
        for session in &mut store.sessions {
            if session.pinned {
                continue;
            }
            session
                .messages
                .retain(|m| m.timestamp_unix_ms == 0 || m.timestamp_unix_ms >= cutoff);
        }
        let active_id = store.active_session_id;
        store.sessions.retain(|s| {
            s.pinned
                || s.id == active_id
                || !s.messages.is_empty()
                || s.updated_at_unix_ms >= cutoff
        });
    }
    for session in &mut store.sessions {
        if session.messages.len() > MAX_MESSAGES_PER_SESSION {
            let excess = session.messages.len() - MAX_MESSAGES_PER_SESSION;
            session.messages.drain(0..excess);
        }
    }
    if store.sessions.len() > MAX_STORED_SESSIONS {
        let active_id = store.active_session_id;
        store.sessions.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| (b.id == active_id).cmp(&(a.id == active_id)))
                .then_with(|| b.updated_at_unix_ms.cmp(&a.updated_at_unix_ms))
        });
        store.sessions.truncate(MAX_STORED_SESSIONS);
    }
    store.ensure_valid();
    before_msgs.saturating_sub(store.total_messages())
        + before_sessions.saturating_sub(store.sessions.len())
}

pub(crate) fn save_store(store: &AiChatStore) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(store).map_err(io::Error::other)?;
    save_preference(HISTORY_FILE, &bytes)
}

/// Separate clean user-facing answer from verbose execution logs/stderr so the main message
/// stays readable while full step-by-step details stay inside the collapsible trace section.
pub(crate) fn split_agent_reply_and_process(
    stdout: &str,
    stderr: &str,
    summary: &str,
    live_lines: &[String],
    ok: bool,
) -> (String, Vec<String>) {
    let mut process_lines: Vec<String> = live_lines
        .iter()
        .map(|l| l.trim_end().to_owned())
        .filter(|l| !l.is_empty())
        .collect();

    if process_lines.is_empty() {
        for line in stderr.lines().map(str::trim_end).filter(|l| !l.is_empty()) {
            process_lines.push(format!("[stderr] {line}"));
        }
    } else if !stderr.trim().is_empty() && !process_lines.iter().any(|l| l.starts_with("[stderr]"))
    {
        for line in stderr.lines().map(str::trim_end).filter(|l| !l.is_empty()) {
            process_lines.push(format!("[stderr] {line}"));
        }
    }

    let trimmed_out = stdout.trim();
    let trimmed_err = stderr.trim();
    let mut reply = if !trimmed_out.is_empty() {
        // If stdout looks like raw JSONL or huge CLI trace (> 1800 chars with many JSON/log lines),
        // keep a concise summary in the main body and preserve full output in process_lines.
        let line_count = trimmed_out.lines().count();
        let json_like_lines = trimmed_out
            .lines()
            .filter(|l| {
                let t = l.trim();
                t.starts_with('{') && t.ends_with('}')
            })
            .count();
        if ok && line_count >= 6 && json_like_lines * 2 >= line_count {
            if process_lines.is_empty() {
                process_lines = trimmed_out.lines().map(str::to_owned).collect();
            }
            summary.to_owned()
        } else {
            trimmed_out.to_owned()
        }
    } else if !trimmed_err.is_empty() {
        trimmed_err.to_owned()
    } else {
        summary.to_owned()
    };

    if reply.chars().count() > 4000 {
        if process_lines.is_empty() {
            process_lines = reply.lines().map(str::to_owned).collect();
        }
        let clipped: String = reply.chars().take(4000).collect();
        reply = format!("{clipped}\n…");
    }

    if process_lines.len() > MAX_PROCESS_LINES {
        let excess = process_lines.len() - MAX_PROCESS_LINES;
        process_lines.drain(0..excess);
    }

    (reply, process_lines)
}

/// Extracts real existing file paths mentioned in agent stdout/stderr or MCP event previews,
/// excluding source inputs so we can surface clickable output-file jump actions.
pub(crate) fn extract_existing_output_paths(texts: &[&str], inputs: &[PathBuf]) -> Vec<PathBuf> {
    let input_keys: BTreeSet<String> = inputs.iter().map(|p| normalize_key(p)).collect();
    let mut seen = BTreeSet::new();
    let mut results = Vec::new();

    for text in texts {
        for raw_candidate in scan_path_candidates(text) {
            let trimmed = raw_candidate.trim().trim_matches(|c: char| {
                matches!(
                    c,
                    '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | '。' | '，'
                )
            });
            if trimmed.len() < 4 {
                continue;
            }
            let path = PathBuf::from(trimmed);
            if !path.is_absolute() || !path.is_file() {
                continue;
            }
            let key = normalize_key(&path);
            if input_keys.contains(&key) || !seen.insert(key) {
                continue;
            }
            results.push(path);
            if results.len() >= 12 {
                return results;
            }
        }
    }
    results
}

fn lexical_path_key(path: &Path) -> String {
    path.to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('/', "\\")
        .to_ascii_lowercase()
}

fn normalize_key(path: &Path) -> String {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    canonical
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_ascii_lowercase()
}

fn scan_path_candidates(text: &str) -> Vec<String> {
    let mut out = Vec::new();

    // 1. Quoted strings (handles paths containing spaces and JSON `"output": "C:\\..."`)
    for quote in ['"', '`', '\''] {
        let mut iter = text.split(quote);
        let _ = iter.next();
        while let Some(seg) = iter.next() {
            let unescaped = if quote == '"' {
                seg.replace(r"\\", r"\")
            } else {
                seg.to_owned()
            };
            if looks_like_absolute_path(&unescaped) {
                out.push(unescaped);
            }
            let _ = iter.next();
        }
    }

    // 2. Whitespace-delimited tokens (handles bare paths like `→ F:\out\clip.mp4`)
    for token in text.split_whitespace() {
        let cleaned = token
            .trim_start_matches("output:")
            .trim_start_matches("Output:")
            .trim_start_matches("->")
            .trim_start_matches('→');
        if looks_like_absolute_path(cleaned) {
            out.push(cleaned.to_owned());
        }
    }

    // 3. Line-tail absolute Windows paths with spaces after arrows / colons (e.g. `输出：F:\My Folder\a.mp4`)
    for line in text.lines() {
        let bytes = line.as_bytes();
        for idx in 0..bytes.len().saturating_sub(2) {
            if bytes[idx].is_ascii_alphabetic()
                && bytes[idx + 1] == b':'
                && (bytes[idx + 2] == b'\\' || bytes[idx + 2] == b'/')
                && (idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric())
                && line.is_char_boundary(idx)
            {
                out.push(line[idx..].trim().to_owned());
                break;
            }
        }
    }

    out
}

fn looks_like_absolute_path(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
    {
        return true;
    }
    s.starts_with(r"\\") || (s.starts_with('/') && s.len() > 3 && !s.starts_with("//"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prune_store_drops_expired_messages_and_preserves_pinned_and_recent() {
        let now = 10_000_000_000_u64;
        let old = now - 3 * 24 * 3600 * 1000;
        let recent = now - 3600 * 1000;
        let mut store = AiChatStore {
            version: STORE_VERSION,
            active_session_id: 1,
            next_session_id: 3,
            next_msg_id: 4,
            sessions: vec![
                AiChatSession {
                    id: 1,
                    title: "Recent".into(),
                    created_at_unix_ms: old,
                    updated_at_unix_ms: recent,
                    pinned: false,
                    agent_id: None,
                    messages: vec![
                        AiChatMessage {
                            id: 1,
                            timestamp_unix_ms: old,
                            role: AiChatRole::User,
                            author: "You".into(),
                            text: "old".into(),
                            ok: true,
                            trace: None,
                            attachments: Vec::new(),
                        },
                        AiChatMessage {
                            id: 2,
                            timestamp_unix_ms: recent,
                            role: AiChatRole::Agent,
                            author: "Codex".into(),
                            text: "recent".into(),
                            ok: true,
                            trace: None,
                            attachments: Vec::new(),
                        },
                    ],
                },
                AiChatSession {
                    id: 2,
                    title: "Pinned old".into(),
                    created_at_unix_ms: old,
                    updated_at_unix_ms: old,
                    pinned: true,
                    agent_id: None,
                    messages: vec![AiChatMessage {
                        id: 3,
                        timestamp_unix_ms: old,
                        role: AiChatRole::User,
                        author: "You".into(),
                        text: "keep me".into(),
                        ok: true,
                        trace: None,
                        attachments: Vec::new(),
                    }],
                },
            ],
        };
        let removed = prune_store(&mut store, LogRetention::Days1, now);
        assert_eq!(removed, 1);
        assert_eq!(store.sessions.len(), 2);
        assert_eq!(store.sessions[0].messages.len(), 1);
        assert_eq!(store.sessions[0].messages[0].id, 2);
        assert_eq!(store.sessions[1].messages.len(), 1);
    }

    #[test]
    fn legacy_messages_migrate_into_multi_session_store() {
        let legacy = vec![AiChatMessage {
            id: 7,
            timestamp_unix_ms: 1_700_000_000_000,
            role: AiChatRole::User,
            author: "我".into(),
            text: "压到 20MB 发微信".into(),
            ok: true,
            trace: None,
            attachments: Vec::new(),
        }];
        let store = migrate_legacy_messages(legacy);
        assert_eq!(store.sessions.len(), 1);
        assert_eq!(store.active_session_id, 1);
        assert_eq!(store.next_msg_id, 8);
        assert_eq!(store.sessions[0].title, "压到 20MB 发微信");
    }

    #[test]
    fn extract_existing_output_paths_finds_generated_files_and_skips_inputs() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("source.mp4");
        let output = dir.path().join("result final.mp4");
        fs::write(&input, b"src").unwrap();
        fs::write(&output, b"dst").unwrap();
        let json_escaped = output.display().to_string().replace('\\', r"\\");
        let log = format!(
            "Processed \"{}\" -> \"{}\" (also raw: {})",
            input.display(),
            json_escaped,
            output.display()
        );
        let found = extract_existing_output_paths(&[&log], &[input]);
        assert_eq!(found.len(), 1);
        assert_eq!(normalize_key(&found[0]), normalize_key(&output));
    }
}
