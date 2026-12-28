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
const STORE_VERSION: u32 = 3;
const MAX_STORED_SESSIONS: usize = 80;
const MAX_MESSAGES_PER_SESSION: usize = 200;
const MAX_PROCESS_LINES: usize = 200;

pub(crate) const AI_GROUP_COLORS: &[&str] = &["blue", "emerald", "amber", "violet", "rose", "cyan"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct AiChatGroup {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) color_tag: String,
    pub(crate) collapsed: bool,
    pub(crate) sort_order: i32,
}

impl Default for AiChatGroup {
    fn default() -> Self {
        Self {
            id: 1,
            name: String::new(),
            color_tag: "blue".to_owned(),
            collapsed: false,
            sort_order: 0,
        }
    }
}

impl AiChatGroup {
    pub(crate) fn display_name(&self, english: bool) -> String {
        let trimmed = self.name.trim();
        if !trimmed.is_empty() {
            trimmed.to_owned()
        } else if english {
            "Untitled group".to_owned()
        } else {
            "未命名分组".to_owned()
        }
    }
}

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
    pub(crate) group_id: Option<u64>,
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
            group_id: None,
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
    pub(crate) next_group_id: u64,
    pub(crate) groups: Vec<AiChatGroup>,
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
            next_group_id: 1,
            groups: Vec::new(),
            sessions: vec![AiChatSession {
                id: 1,
                title: String::new(),
                created_at_unix_ms: now,
                updated_at_unix_ms: now,
                pinned: false,
                agent_id: None,
                group_id: None,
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
                group_id: None,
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
        let max_gid = self.groups.iter().map(|g| g.id).max().unwrap_or(0);
        if self.next_group_id <= max_gid {
            self.next_group_id = max_gid.saturating_add(1);
        }
        let valid_group_ids: BTreeSet<u64> = self.groups.iter().map(|g| g.id).collect();
        for session in &mut self.sessions {
            if let Some(gid) = session.group_id
                && !valid_group_ids.contains(&gid)
            {
                session.group_id = None;
            }
        }
        self.groups.sort_by_key(|g| (g.sort_order, g.id));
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

    pub(crate) fn create_session_in_group(
        &mut self,
        agent_id: Option<String>,
        group_id: Option<u64>,
    ) -> u64 {
        let valid_group = group_id.filter(|gid| self.groups.iter().any(|g| g.id == *gid));
        // Reuse an already-empty active session if it's in the same group, unpinned, and unnamed.
        if let Some(active) = self
            .sessions
            .iter_mut()
            .find(|s| s.id == self.active_session_id)
            && active.messages.is_empty()
            && active.title.trim().is_empty()
            && !active.pinned
            && active.group_id == valid_group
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
                group_id: valid_group,
                messages: Vec::new(),
            },
        );
        if let Some(gid) = valid_group
            && let Some(group) = self.groups.iter_mut().find(|g| g.id == gid)
        {
            group.collapsed = false;
        }
        self.active_session_id = id;
        id
    }

    pub(crate) fn create_group(&mut self, name: String, color_tag: Option<String>) -> u64 {
        let id = self.next_group_id.max(1);
        self.next_group_id = id.saturating_add(1);
        let next_order = self
            .groups
            .iter()
            .map(|g| g.sort_order)
            .max()
            .unwrap_or(-1)
            .saturating_add(1);
        let color = color_tag.unwrap_or_else(|| {
            AI_GROUP_COLORS[(self.groups.len()) % AI_GROUP_COLORS.len()].to_owned()
        });
        self.groups.push(AiChatGroup {
            id,
            name: name.trim().to_owned(),
            color_tag: color,
            collapsed: false,
            sort_order: next_order,
        });
        id
    }

    pub(crate) fn rename_group(&mut self, group_id: u64, name: String) -> bool {
        if let Some(group) = self.groups.iter_mut().find(|g| g.id == group_id) {
            group.name = name.trim().to_owned();
            true
        } else {
            false
        }
    }

    pub(crate) fn cycle_group_color(&mut self, group_id: u64) -> bool {
        if let Some(group) = self.groups.iter_mut().find(|g| g.id == group_id) {
            let cur = AI_GROUP_COLORS
                .iter()
                .position(|c| *c == group.color_tag.as_str())
                .unwrap_or(0);
            group.color_tag = AI_GROUP_COLORS[(cur + 1) % AI_GROUP_COLORS.len()].to_owned();
            true
        } else {
            false
        }
    }

    pub(crate) fn toggle_group_collapsed(&mut self, group_id: u64) -> bool {
        if let Some(group) = self.groups.iter_mut().find(|g| g.id == group_id) {
            group.collapsed = !group.collapsed;
            true
        } else {
            false
        }
    }

    /// Removes the group while safely falling back all member conversations to ungrouped (`None`).
    pub(crate) fn delete_group(&mut self, group_id: u64) -> bool {
        let before = self.groups.len();
        self.groups.retain(|g| g.id != group_id);
        let removed = self.groups.len() != before;
        if removed {
            for session in &mut self.sessions {
                if session.group_id == Some(group_id) {
                    session.group_id = None;
                }
            }
        }
        removed
    }

    pub(crate) fn move_session_to_group(&mut self, session_id: u64, group_id: Option<u64>) -> bool {
        let valid_group = group_id.filter(|gid| self.groups.iter().any(|g| g.id == *gid));
        if let Some(session) = self.session_mut(session_id) {
            session.group_id = valid_group;
            if let Some(gid) = valid_group
                && let Some(group) = self.groups.iter_mut().find(|g| g.id == gid)
            {
                group.collapsed = false;
            }
            true
        } else {
            false
        }
    }

    /// Truncates a session starting at (and including) `from_msg_id` so an edited user turn can
    /// cleanly replace its previous run and subsequent messages.
    pub(crate) fn truncate_session_from_message(&mut self, session_id: u64, from_msg_id: u64) {
        if let Some(session) = self.session_mut(session_id)
            && let Some(pos) = session.messages.iter().position(|m| m.id == from_msg_id)
        {
            session.messages.truncate(pos);
        }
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
        next_group_id: 1,
        groups: Vec::new(),
        sessions: vec![AiChatSession {
            id: 1,
            title,
            created_at_unix_ms: created,
            updated_at_unix_ms: updated,
            pinned: false,
            agent_id: None,
            group_id: None,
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

#[derive(Clone, Debug)]
pub(crate) struct RecommendedSettingsSync {
    pub(crate) mode: ffcraft_core::Mode,
    pub(crate) settings: ffcraft_core::Settings,
    pub(crate) summary_tags: Vec<String>,
}

/// Parses recommended encoding/processing parameters from an AI reply and its execution trace
/// (`ffc` flags, JSON snippets, or clear parameter recommendations like CRF/H.265/1080p/fps/bitrate)
/// so the user can sync them into the right-side Inspector with one click for further fine-tuning.
pub(crate) fn extract_recommended_settings(
    text: &str,
    trace: Option<&AiTaskTrace>,
    current_mode: ffcraft_core::Mode,
    base: &ffcraft_core::Settings,
) -> Option<RecommendedSettingsSync> {
    use ffcraft_core::{
        AspectRatio, Audio, AudioCodec, Deinterlace, Denoise, Format, Goal, HardwareAccel, Mode,
        Settings, Sharpen, VideoCodec,
    };

    let mut combined = String::from(text);
    if let Some(tr) = trace {
        if !tr.summary.is_empty() {
            combined.push('\n');
            combined.push_str(&tr.summary);
        }
        for line in &tr.process_lines {
            combined.push('\n');
            combined.push_str(line);
        }
        for ev in &tr.mcp_events {
            if !ev.summary.is_empty() {
                combined.push('\n');
                combined.push_str(&ev.summary);
            }
        }
    }

    let mut s = base.clone();
    let mut target_mode = current_mode;
    let mut tags: Vec<String> = Vec::new();
    let push_tag = |tags: &mut Vec<String>, tag: String| {
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    };

    // Detect if the recommendation clearly targets video/media while the workspace is currently in
    // Image/PDF mode (so `--codec h265 --crf 24 --fps 30` syncs smoothly into Media mode).
    let lower_preview = combined.to_ascii_lowercase();
    let mentions_video = lower_preview.contains("--codec")
        || lower_preview.contains("--video-codec")
        || lower_preview.contains("--fps")
        || lower_preview.contains("h.265")
        || lower_preview.contains("h265")
        || lower_preview.contains("hevc")
        || lower_preview.contains("h.264")
        || lower_preview.contains("h264")
        || lower_preview.contains("vp9")
        || lower_preview.contains("av1")
        || lower_preview.contains("crf")
        || lower_preview.contains(".mp4")
        || lower_preview.contains(".mkv")
        || lower_preview.contains(".webm");
    if mentions_video && matches!(target_mode, Mode::Image | Mode::Pdf) {
        target_mode = Mode::Media;
        s = Settings::new(Mode::Media);
    }

    // 1. Parse `--flag value` / `--flag=value` tokens (from ffc CLI preview or agent output).
    let raw_tokens: Vec<String> = combined
        .split(|c: char| c.is_whitespace() || matches!(c, '`' | '"' | '\'' | ',' | ';' | '(' | ')'))
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect();

    let mut i = 0usize;
    while i < raw_tokens.len() {
        let tok = raw_tokens[i].as_str();
        let (flag, inline_val) = if let Some((k, v)) = tok.split_once('=') {
            (k, Some(v))
        } else {
            (tok, None)
        };
        let next_val =
            || -> Option<&str> { inline_val.or_else(|| raw_tokens.get(i + 1).map(String::as_str)) };
        let consume_next = |idx: &mut usize| {
            if inline_val.is_none() {
                *idx += 1;
            }
        };

        match flag {
            "--format" | "-f" => {
                if let Some(v) = next_val() {
                    let parsed = match v.to_ascii_lowercase().as_str() {
                        "mp4" => Some(Format::Mp4),
                        "mkv" => Some(Format::Mkv),
                        "mov" => Some(Format::Mov),
                        "avi" => Some(Format::Avi),
                        "webm" => Some(Format::Webm),
                        "gif" => Some(Format::Gif),
                        "m4a" => Some(Format::M4a),
                        "mp3" => Some(Format::Mp3),
                        "aac" => Some(Format::Aac),
                        "wav" => Some(Format::Wav),
                        "flac" => Some(Format::Flac),
                        "ogg" => Some(Format::Ogg),
                        "opus" => Some(Format::Opus),
                        "jpg" | "jpeg" => Some(Format::Jpeg),
                        "png" => Some(Format::Png),
                        "webp" => Some(Format::Webp),
                        "avif" => Some(Format::Avif),
                        "jxr" | "wdp" | "hdp" => Some(Format::Jxr),
                        "ico" => Some(Format::Ico),
                        "icns" => Some(Format::Icns),
                        "bmp" => Some(Format::Bmp),
                        "tiff" | "tif" => Some(Format::Tiff),
                        "tga" => Some(Format::Tga),
                        "qoi" => Some(Format::Qoi),
                        "dds" => Some(Format::Dds),
                        "ktx2" => Some(Format::Ktx2),
                        _ => None,
                    };
                    if let Some(fmt) = parsed {
                        target_mode = if fmt.audio_only() && current_mode == Mode::Audio {
                            Mode::Audio
                        } else {
                            fmt.mode()
                        };
                        if target_mode != current_mode {
                            s = Settings::new(target_mode);
                        }
                        s.format = fmt;
                        if fmt.audio_only() {
                            s.goal = Goal::AudioBitrate;
                        } else if fmt.mode() == Mode::Image && !matches!(s.goal, Goal::Quality(_)) {
                            s.goal = Goal::Quality(80);
                        }
                        push_tag(&mut tags, fmt.extension().to_uppercase());
                        consume_next(&mut i);
                    }
                }
            }
            "--codec" | "--video-codec" => {
                if let Some(v) = next_val() {
                    let parsed = match v.to_ascii_lowercase().as_str() {
                        "h264" | "x264" | "libx264" | "avc" => Some((VideoCodec::H264, "H.264")),
                        "h265" | "hevc" | "x265" | "libx265" => Some((VideoCodec::H265, "H.265")),
                        "vp9" | "libvpx-vp9" => Some((VideoCodec::Vp9, "VP9")),
                        "av1" | "libaom-av1" | "svtav1" => Some((VideoCodec::Av1, "AV1")),
                        _ => None,
                    };
                    if let Some((codec, label)) = parsed {
                        s.codec = codec;
                        push_tag(&mut tags, label.into());
                        consume_next(&mut i);
                    }
                }
            }
            "--crf" | "--quality" => {
                if let Some(v) = next_val().and_then(|v| v.parse::<u8>().ok()) {
                    let max_q = if s.format.mode() == Mode::Image {
                        100
                    } else {
                        51
                    };
                    if v <= max_q && (s.format.mode() != Mode::Image || v >= 1) {
                        s.goal = Goal::Quality(v);
                        push_tag(
                            &mut tags,
                            if s.format.mode() == Mode::Image {
                                format!("Q{v}")
                            } else {
                                format!("CRF {v}")
                            },
                        );
                        consume_next(&mut i);
                    }
                }
            }
            "--bitrate" => {
                if let Some(v) = next_val()
                    .map(|s| s.trim_end_matches(|c: char| !c.is_ascii_digit()))
                    .and_then(|v| v.parse::<u32>().ok())
                    && (16..=200_000).contains(&v)
                {
                    s.goal = Goal::Bitrate(v);
                    push_tag(&mut tags, format!("{v} kb/s"));
                    consume_next(&mut i);
                }
            }
            "--target-mib" | "--target-mb" => {
                if let Some(v) = next_val().and_then(|v| v.parse::<f64>().ok())
                    && v.is_finite()
                    && (0.01..=100_000.0).contains(&v)
                {
                    s.goal = Goal::TargetMiB(v);
                    push_tag(&mut tags, format!("{v:.1} MiB"));
                    consume_next(&mut i);
                }
            }
            "--max-height" | "--height" => {
                if let Some(v) = next_val().and_then(|v| v.parse::<u32>().ok())
                    && v <= 8192
                    && v != 1
                {
                    s.max_height = v;
                    push_tag(&mut tags, format!("{v}p"));
                    consume_next(&mut i);
                }
            }
            "--max-width" | "--width" => {
                if let Some(v) = next_val().and_then(|v| v.parse::<u32>().ok())
                    && v <= 15360
                    && v != 1
                {
                    s.max_width = v;
                    push_tag(&mut tags, format!("W≤{v}"));
                    consume_next(&mut i);
                }
            }
            "--fps" => {
                if let Some(v) = next_val().and_then(|v| v.parse::<u32>().ok())
                    && v <= 120
                {
                    s.fps = v;
                    if v > 0 {
                        push_tag(&mut tags, format!("{v} fps"));
                    }
                    consume_next(&mut i);
                }
            }
            "--speed" => {
                if let Some(v) = next_val()
                    .map(|s| s.trim_end_matches(['x', 'X', '×']))
                    .and_then(|v| v.parse::<f64>().ok())
                    && (0.25..=4.0).contains(&v)
                {
                    s.speed = v;
                    push_tag(&mut tags, format!("{v:.2}×"));
                    consume_next(&mut i);
                }
            }
            "--audio-kbps" | "--audio-bitrate" => {
                if let Some(v) = next_val()
                    .map(|s| s.trim_end_matches(|c: char| !c.is_ascii_digit()))
                    .and_then(|v| v.parse::<u32>().ok())
                    && (16..=512).contains(&v)
                {
                    s.audio_kbps = v;
                    push_tag(&mut tags, format!("{v}k audio"));
                    consume_next(&mut i);
                }
            }
            "--audio-sample-rate" | "--sample-rate" => {
                if let Some(v) = next_val().and_then(|v| v.parse::<u32>().ok())
                    && [
                        8000, 11025, 16000, 22050, 24000, 32000, 44100, 48000, 88200, 96000,
                        176400, 192000,
                    ]
                    .contains(&v)
                {
                    s.audio_sample_rate = v;
                    push_tag(&mut tags, format!("{v}Hz"));
                    consume_next(&mut i);
                }
            }
            "--audio-highpass" | "--highpass" => {
                if let Some(v) = next_val().and_then(|v| v.parse::<u32>().ok())
                    && (v == 0 || (20..=2000).contains(&v))
                {
                    s.audio_highpass_hz = v;
                    if v > 0 {
                        push_tag(&mut tags, format!("HPF {v}Hz"));
                    }
                    consume_next(&mut i);
                }
            }
            "--audio-delay-ms" => {
                if let Some(v) = next_val().and_then(|v| v.parse::<i32>().ok())
                    && (-10_000..=10_000).contains(&v)
                {
                    s.audio_delay_ms = v;
                    push_tag(&mut tags, format!("A/V {v:+}ms"));
                    consume_next(&mut i);
                }
            }
            "--hw-accel" | "--hw" => {
                if let Some(v) = next_val() {
                    let parsed = match v.to_ascii_lowercase().as_str() {
                        "auto" => Some((HardwareAccel::Auto, "Auto GPU")),
                        "nvenc" => Some((HardwareAccel::Nvenc, "NVENC")),
                        "amf" => Some((HardwareAccel::Amf, "AMF")),
                        "mf" | "mediafoundation" => Some((HardwareAccel::MediaFoundation, "GPU")),
                        "cpu" | "software" => Some((HardwareAccel::Software, "CPU")),
                        _ => None,
                    };
                    if let Some((hw, label)) = parsed {
                        s.hw_accel = hw;
                        push_tag(&mut tags, label.into());
                        consume_next(&mut i);
                    }
                }
            }
            "--denoise" => {
                if let Some(v) = next_val() {
                    let parsed = match v.to_ascii_lowercase().as_str() {
                        "light" => Some(Denoise::Light),
                        "medium" => Some(Denoise::Medium),
                        "strong" => Some(Denoise::Strong),
                        _ => None,
                    };
                    if let Some(d) = parsed {
                        s.denoise = d;
                        push_tag(&mut tags, "Denoise".into());
                        consume_next(&mut i);
                    }
                }
            }
            "--sharpen" => {
                if let Some(v) = next_val() {
                    let parsed = match v.to_ascii_lowercase().as_str() {
                        "light" => Some(Sharpen::Light),
                        "medium" => Some(Sharpen::Medium),
                        "strong" => Some(Sharpen::Strong),
                        "adaptive" | "cas" => Some(Sharpen::Adaptive),
                        _ => None,
                    };
                    if let Some(sh) = parsed {
                        s.sharpen = sh;
                        push_tag(&mut tags, "Sharpen".into());
                        consume_next(&mut i);
                    }
                }
            }
            "--deinterlace" => {
                s.deinterlace = Deinterlace::Default;
                push_tag(&mut tags, "Deinterlace".into());
            }
            "--deband" => {
                s.deband = true;
                push_tag(&mut tags, "Deband".into());
            }
            "--grayscale" => {
                s.grayscale = true;
                push_tag(&mut tags, "Grayscale".into());
            }
            "--ten-bit" | "--10bit" => {
                s.ten_bit = true;
                s.hw_accel = HardwareAccel::Software;
                push_tag(&mut tags, "10-bit".into());
            }
            "--two-pass" => {
                s.two_pass = true;
                push_tag(&mut tags, "2-pass".into());
            }
            "--stream-copy" | "--copy" => {
                s.stream_copy = true;
                push_tag(&mut tags, "Stream copy".into());
            }
            "--auto-crop" => {
                s.auto_crop = true;
                push_tag(&mut tags, "Auto crop".into());
            }
            "--audio-normalize" | "--loudnorm" => {
                s.audio_normalize = true;
                push_tag(&mut tags, "Loudnorm".into());
            }
            "--audio-compress" => {
                s.audio_compress = true;
                push_tag(&mut tags, "Compressor".into());
            }
            "--trim-silence" => {
                s.audio_trim_silence = true;
                push_tag(&mut tags, "Trim silence".into());
            }
            "--audio-fade-in" => {
                if let Some(v) = next_val().and_then(|v| v.parse::<f64>().ok())
                    && (0.0..=600.0).contains(&v)
                {
                    s.audio_fade_in = v;
                    push_tag(&mut tags, format!("Audio fade-in {v}s"));
                    consume_next(&mut i);
                }
            }
            "--audio-fade-out" => {
                if let Some(v) = next_val().and_then(|v| v.parse::<f64>().ok())
                    && (0.0..=600.0).contains(&v)
                {
                    s.audio_fade_out = v;
                    push_tag(&mut tags, format!("Audio fade-out {v}s"));
                    consume_next(&mut i);
                }
            }
            "--video-fade-in" => {
                if let Some(v) = next_val().and_then(|v| v.parse::<f64>().ok())
                    && (0.0..=600.0).contains(&v)
                {
                    s.video_fade_in = v;
                    push_tag(&mut tags, format!("Video fade-in {v}s"));
                    consume_next(&mut i);
                }
            }
            "--video-fade-out" => {
                if let Some(v) = next_val().and_then(|v| v.parse::<f64>().ok())
                    && (0.0..=600.0).contains(&v)
                {
                    s.video_fade_out = v;
                    push_tag(&mut tags, format!("Video fade-out {v}s"));
                    consume_next(&mut i);
                }
            }
            "--aspect-ratio" | "--aspect" => {
                if let Some(v) = next_val() {
                    let parsed = match v {
                        "16:9" => Some(AspectRatio::Ratio16x9),
                        "9:16" => Some(AspectRatio::Ratio9x16),
                        "1:1" => Some(AspectRatio::Ratio1x1),
                        "4:3" => Some(AspectRatio::Ratio4x3),
                        "4:5" => Some(AspectRatio::Ratio4x5),
                        "21:9" => Some(AspectRatio::Ratio21x9),
                        _ => None,
                    };
                    if let Some(ar) = parsed {
                        s.aspect_ratio = ar;
                        push_tag(&mut tags, v.to_owned());
                        consume_next(&mut i);
                    }
                }
            }
            "--audio-codec" => {
                if let Some(v) = next_val() {
                    let parsed = match v.to_ascii_lowercase().as_str() {
                        "aac" => Some(AudioCodec::Aac),
                        "opus" => Some(AudioCodec::Opus),
                        "mp3" => Some(AudioCodec::Mp3),
                        "flac" => Some(AudioCodec::Flac),
                        _ => None,
                    };
                    if let Some(ac) = parsed {
                        s.audio_codec = ac;
                        push_tag(&mut tags, v.to_uppercase());
                        consume_next(&mut i);
                    }
                }
            }
            "--no-audio" | "--remove-audio" => {
                s.audio = Audio::Remove;
                push_tag(&mut tags, "No audio".into());
            }
            _ => {}
        }
        i += 1;
    }

    // 2. Natural-language fallback when the AI recommends parameters in prose (e.g. "建议 H.265 + CRF 24 + 1080p + 30fps").
    let lower = combined.to_ascii_lowercase();
    if tags.is_empty() {
        if lower.contains("h.265") || lower.contains("h265") || lower.contains("hevc") {
            s.codec = VideoCodec::H265;
            push_tag(&mut tags, "H.265".into());
        } else if lower.contains("av1") {
            s.codec = VideoCodec::Av1;
            push_tag(&mut tags, "AV1".into());
        } else if lower.contains("vp9") {
            s.codec = VideoCodec::Vp9;
            push_tag(&mut tags, "VP9".into());
        } else if lower.contains("h.264") || lower.contains("h264") {
            s.codec = VideoCodec::H264;
            push_tag(&mut tags, "H.264".into());
        }
        if let Some(pos) = lower.find("crf") {
            let after = &lower[pos + 3..];
            let sep_len = after
                .chars()
                .take_while(|c| matches!(c, ' ' | ':' | '=' | '~'))
                .count();
            if sep_len <= 6 {
                let digits: String = after
                    .chars()
                    .skip(sep_len)
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(q) = digits.parse::<u8>()
                    && q <= 51
                    && s.format.mode() == Mode::Media
                    && !s.format.audio_only()
                {
                    s.goal = Goal::Quality(q);
                    push_tag(&mut tags, format!("CRF {q}"));
                }
            }
        }
        for (needle, h) in [
            ("2160p", 2160u32),
            ("1440p", 1440),
            ("1080p", 1080),
            ("720p", 720),
            ("480p", 480),
        ] {
            if lower.contains(needle) && !s.format.audio_only() {
                s.max_height = h;
                push_tag(&mut tags, needle.into());
                break;
            }
        }
        for (needle, fps) in [
            ("60fps", 60u32),
            ("60 fps", 60),
            ("30fps", 30),
            ("30 fps", 30),
            ("24fps", 24),
            ("24 fps", 24),
        ] {
            if lower.contains(needle) && s.format.mode() == Mode::Media && !s.format.audio_only() {
                s.fps = fps;
                push_tag(&mut tags, format!("{fps} fps"));
                break;
            }
        }
        if lower.contains("10-bit") || lower.contains("10bit") {
            s.ten_bit = true;
            s.hw_accel = HardwareAccel::Software;
            push_tag(&mut tags, "10-bit".into());
        }
        if lower.contains("nvenc") {
            s.hw_accel = HardwareAccel::Nvenc;
            s.ten_bit = false;
            push_tag(&mut tags, "NVENC".into());
        }
        if lower.contains("loudnorm") || text.contains("响度归一") {
            s.audio_normalize = true;
            push_tag(&mut tags, "Loudnorm".into());
        }
    }

    if tags.is_empty() || (target_mode == current_mode && s == *base) {
        return None;
    }

    // Reconcile minor incompatibilities so the synced settings always pass validation cleanly.
    if s.two_pass && !s.supports_two_pass() {
        s.two_pass = false;
    }
    if s.audio == Audio::Copy && (s.speed - 1.0).abs() > 0.005 {
        s.audio = Audio::Transcode;
    }
    if s.stream_copy && s.has_video_filters() {
        s.stream_copy = false;
    }
    if s.validate().is_err() {
        return None;
    }
    if target_mode == current_mode && s == *base {
        return None;
    }
    Some(RecommendedSettingsSync {
        mode: target_mode,
        settings: s,
        summary_tags: tags,
    })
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
            next_group_id: 1,
            groups: Vec::new(),
            sessions: vec![
                AiChatSession {
                    id: 1,
                    title: "Recent".into(),
                    created_at_unix_ms: old,
                    updated_at_unix_ms: recent,
                    pinned: false,
                    agent_id: None,
                    group_id: None,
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
                    group_id: None,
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
    fn v2_store_migrates_seamlessly_and_group_delete_preserves_sessions() {
        let v2_json = r#"{
            "version": 2,
            "active_session_id": 1,
            "next_session_id": 2,
            "next_msg_id": 2,
            "sessions": [{
                "id": 1,
                "title": "Legacy chat",
                "created_at_unix_ms": 1700000000000,
                "updated_at_unix_ms": 1700000000000,
                "pinned": false,
                "agent_id": null,
                "messages": []
            }]
        }"#;
        let mut store: AiChatStore = serde_json::from_str(v2_json).unwrap();
        store.ensure_valid();
        assert_eq!(store.version, STORE_VERSION);
        assert!(store.groups.is_empty());
        assert_eq!(store.sessions[0].group_id, None);

        let gid = store.create_group("短视频批处理".into(), None);
        assert!(store.move_session_to_group(1, Some(gid)));
        assert_eq!(store.sessions[0].group_id, Some(gid));

        let sid2 = store.create_session_in_group(None, Some(gid));
        assert_eq!(
            store
                .sessions
                .iter()
                .find(|s| s.id == sid2)
                .unwrap()
                .group_id,
            Some(gid)
        );

        assert!(store.delete_group(gid));
        assert!(store.groups.is_empty());
        assert_eq!(store.sessions.len(), 2);
        assert!(store.sessions.iter().all(|s| s.group_id.is_none()));
    }

    #[test]
    fn extract_recommended_settings_parses_cli_and_prose() {
        let base = ffcraft_core::Settings::new(ffcraft_core::Mode::Media);
        let parsed = extract_recommended_settings(
            "建议使用 `ffc convert in.mp4 --codec h265 --crf 24 --max-height 1080 --fps 30 --speed 1.5 --audio-normalize`",
            None,
            ffcraft_core::Mode::Media,
            &base,
        )
        .expect("should extract cli params");
        assert_eq!(parsed.settings.codec, ffcraft_core::VideoCodec::H265);
        assert_eq!(parsed.settings.goal, ffcraft_core::Goal::Quality(24));
        assert_eq!(parsed.settings.max_height, 1080);
        assert_eq!(parsed.settings.fps, 30);
        assert!((parsed.settings.speed - 1.5).abs() < 1e-6);
        assert!(parsed.settings.audio_normalize);

        let prose = extract_recommended_settings(
            "推荐直接转 H.265，CRF 22，导出 720p 60fps 并开启 10-bit",
            None,
            ffcraft_core::Mode::Media,
            &base,
        )
        .expect("should extract prose params");
        assert_eq!(prose.settings.codec, ffcraft_core::VideoCodec::H265);
        assert_eq!(prose.settings.goal, ffcraft_core::Goal::Quality(22));
        assert_eq!(prose.settings.max_height, 720);
        assert_eq!(prose.settings.fps, 60);
        assert!(prose.settings.ten_bit);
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
