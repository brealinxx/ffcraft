use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{Mode, Preset, Result, Settings};

pub const HANDOFF_FILENAME: &str = "mcp-handoff.json";
pub const HANDOFF_INBOX_DIR: &str = "handoff-inbox";
pub const DESKTOP_HEARTBEAT_FILENAME: &str = "desktop-heartbeat.json";
const DESKTOP_HEARTBEAT_TTL_MS: u64 = 4_500;

static HANDOFF_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct DesktopHeartbeat {
    pid: u32,
    updated_unix_ms: u64,
}

fn current_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Structured handoff payload written by `ffc mcp` (`workspace_handoff`) and consumed by
/// `FFCraft.exe` (via `--handoff <path>` or the live app-data inbox) so users can inspect
/// AI-prepared media jobs visually in the desktop workspace before processing.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceHandoff {
    pub version: u32,
    pub mode: Mode,
    pub files: Vec<PathBuf>,
    pub settings: Settings,
    #[serde(default)]
    pub output_directory: Option<PathBuf>,
    #[serde(default)]
    pub output_pattern: Option<String>,
    #[serde(default = "default_true")]
    pub auto_preview: bool,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub created_at_unix_ms: u64,
}

fn default_true() -> bool {
    true
}

impl WorkspaceHandoff {
    pub fn new(mode: Mode, files: Vec<PathBuf>, settings: Settings) -> Self {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        Self {
            version: 1,
            mode,
            files,
            settings,
            output_directory: None,
            output_pattern: None,
            auto_preview: true,
            note: String::new(),
            created_at_unix_ms: now_ms,
        }
    }

    pub fn write_atomic(&self, destination: &Path) -> Result<()> {
        let parent = destination
            .parent()
            .ok_or("Missing handoff parent directory")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let mut tmp = tempfile::Builder::new()
            .prefix(".handoff-")
            .suffix(".json")
            .tempfile_in(parent)
            .map_err(|e| e.to_string())?;
        tmp.as_file_mut()
            .write_all(&bytes)
            .and_then(|_| tmp.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        tmp.persist(destination).map_err(|e| e.error.to_string())?;
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self> {
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let handoff: Self =
            serde_json::from_slice(&bytes).map_err(|e| format!("Invalid handoff JSON: {e}"))?;
        if handoff.version != 1 {
            return Err(format!("Unsupported handoff version: {}", handoff.version));
        }
        handoff.settings.validate()?;
        Ok(handoff)
    }

    /// Resolve the shared FFCraft user data directory (respecting `FFCRAFT_APP_DATA`,
    /// with backwards-compatible fallback to `FFGUITOOL_APP_DATA`).
    pub fn app_data_dir() -> Result<PathBuf> {
        if let Some(dir) = std::env::var_os("FFCRAFT_APP_DATA")
            .filter(|v| !v.is_empty())
            .or_else(|| std::env::var_os("FFGUITOOL_APP_DATA").filter(|v| !v.is_empty()))
        {
            let path = PathBuf::from(dir);
            if !path.is_absolute() {
                return Err("FFCRAFT_APP_DATA must be an absolute path".into());
            }
            return Ok(path);
        }
        #[cfg(windows)]
        {
            let base = std::env::var_os("LOCALAPPDATA")
                .or_else(|| std::env::var_os("APPDATA"))
                .ok_or("Cannot resolve Windows AppData directory")?;
            let preferred = PathBuf::from(&base).join("FFCraft");
            if preferred.exists() {
                return Ok(preferred);
            }
            let legacy = PathBuf::from(&base).join("FFGUITool-Rust");
            if legacy.exists() {
                return Ok(legacy);
            }
            Ok(preferred)
        }
        #[cfg(not(windows))]
        {
            let base = std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
                .ok_or("Cannot resolve user data directory")?;
            let preferred = base.join("FFCraft");
            if preferred.exists() {
                return Ok(preferred);
            }
            let legacy = base.join("FFGUITool-Rust");
            if legacy.exists() {
                return Ok(legacy);
            }
            Ok(preferred)
        }
    }

    pub fn inbox_path() -> Result<PathBuf> {
        Ok(Self::app_data_dir()?.join(HANDOFF_FILENAME))
    }

    pub fn inbox_dir() -> Result<PathBuf> {
        Ok(Self::app_data_dir()?.join(HANDOFF_INBOX_DIR))
    }

    /// Atomically enqueue this handoff as a uniquely named JSON file inside `<app_data>/handoff-inbox/`
    /// so back-to-back MCP/CLI handoffs never overwrite or race-delete each other.
    pub fn enqueue(&self) -> Result<PathBuf> {
        let dir = Self::inbox_dir()?;
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let seq = HANDOFF_SEQ.fetch_add(1, Ordering::Relaxed);
        let filename = format!(
            "handoff-{:013}-{}-{:04}.json",
            current_unix_ms(),
            std::process::id(),
            seq
        );
        let dest = dir.join(filename);
        self.write_atomic(&dest)?;
        Ok(dest)
    }

    pub fn enqueue_activate_ping() -> Result<()> {
        let dir = Self::inbox_dir()?;
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut tmp = tempfile::Builder::new()
            .prefix(".activate-")
            .tempfile_in(&dir)
            .map_err(|e| e.to_string())?;
        tmp.as_file_mut()
            .write_all(b"1")
            .map_err(|e| e.to_string())?;
        tmp.persist(dir.join("activate.ping"))
            .map_err(|e| e.error.to_string())?;
        Ok(())
    }

    pub fn consume_activate_ping() -> bool {
        let Ok(dir) = Self::inbox_dir() else {
            return false;
        };
        let ping = dir.join("activate.ping");
        if ping.is_file() {
            let _ = fs::remove_file(ping);
            true
        } else {
            false
        }
    }

    /// Return ordered pending handoff JSON files (legacy `mcp-handoff.json` first, then queued inbox files).
    pub fn pending_inbox_files() -> Vec<PathBuf> {
        let mut out = Vec::new();
        if let Ok(legacy) = Self::inbox_path()
            && legacy.is_file()
        {
            out.push(legacy);
        }
        if let Ok(dir) = Self::inbox_dir()
            && let Ok(entries) = fs::read_dir(dir)
        {
            let mut queued: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
                        && p.is_file()
                })
                .collect();
            queued.sort();
            out.extend(queued);
        }
        out
    }

    /// Atomically claim a pending inbox file by renaming it to a `.claimed` sibling before reading/removing.
    pub fn claim_inbox_file(path: &Path) -> Option<PathBuf> {
        let seq = HANDOFF_SEQ.fetch_add(1, Ordering::Relaxed);
        let claimed = path.with_extension(format!("claimed-{}-{seq}", std::process::id()));
        fs::rename(path, &claimed).ok().map(|()| claimed)
    }

    pub fn is_managed_inbox_file(path: &Path) -> bool {
        if let Ok(legacy) = Self::inbox_path()
            && (path == legacy || path.canonicalize().ok() == legacy.canonicalize().ok())
        {
            return true;
        }
        if let Ok(dir) = Self::inbox_dir()
            && let Some(parent) = path.parent()
            && (parent == dir || parent.canonicalize().ok() == dir.canonicalize().ok())
        {
            return true;
        }
        false
    }

    pub fn touch_desktop_heartbeat() {
        let Ok(dir) = Self::app_data_dir() else {
            return;
        };
        if fs::create_dir_all(&dir).is_err() {
            return;
        }
        let hb = DesktopHeartbeat {
            pid: std::process::id(),
            updated_unix_ms: current_unix_ms(),
        };
        let Ok(bytes) = serde_json::to_vec(&hb) else {
            return;
        };
        if let Ok(mut tmp) = tempfile::Builder::new()
            .prefix(".hb-")
            .suffix(".json")
            .tempfile_in(&dir)
            && tmp.as_file_mut().write_all(&bytes).is_ok()
        {
            let _ = tmp.persist(dir.join(DESKTOP_HEARTBEAT_FILENAME));
        }
    }

    pub fn clear_desktop_heartbeat() {
        let Ok(dir) = Self::app_data_dir() else {
            return;
        };
        let path = dir.join(DESKTOP_HEARTBEAT_FILENAME);
        if let Ok(bytes) = fs::read(&path)
            && let Ok(hb) = serde_json::from_slice::<DesktopHeartbeat>(&bytes)
            && hb.pid == std::process::id()
        {
            let _ = fs::remove_file(path);
        }
    }

    pub fn is_desktop_instance_alive() -> bool {
        Self::read_fresh_heartbeat().is_some()
    }

    pub fn is_other_desktop_instance_alive() -> bool {
        Self::read_fresh_heartbeat().is_some_and(|hb| hb.pid != std::process::id())
    }

    fn read_fresh_heartbeat() -> Option<DesktopHeartbeat> {
        let dir = Self::app_data_dir().ok()?;
        let bytes = fs::read(dir.join(DESKTOP_HEARTBEAT_FILENAME)).ok()?;
        let hb: DesktopHeartbeat = serde_json::from_slice(&bytes).ok()?;
        if hb.pid == 0
            || current_unix_ms().saturating_sub(hb.updated_unix_ms) > DESKTOP_HEARTBEAT_TTL_MS
        {
            None
        } else {
            Some(hb)
        }
    }

    pub fn save_custom_presets(presets: &[Preset]) -> Result<()> {
        let dir = Self::app_data_dir()?;
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec_pretty(presets).map_err(|e| e.to_string())?;
        let mut tmp = tempfile::Builder::new()
            .prefix(".presets-")
            .suffix(".json")
            .tempfile_in(&dir)
            .map_err(|e| e.to_string())?;
        tmp.as_file_mut()
            .write_all(&bytes)
            .and_then(|_| tmp.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        tmp.persist(dir.join("presets.json"))
            .map_err(|e| e.error.to_string())?;
        Ok(())
    }
}
