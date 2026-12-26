use chrono::Local;
use std::{
    collections::VecDeque,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

#[cfg(test)]
fn isolated_test_subdir(base: PathBuf) -> PathBuf {
    static NEXT_TEST_SLOT: AtomicU64 = AtomicU64::new(1);
    thread_local! {
        static THREAD_SLOT: u64 = NEXT_TEST_SLOT.fetch_add(1, Ordering::Relaxed);
    }
    let slot = THREAD_SLOT.with(|s| *s);
    base.join(format!("unit-{}-{slot}", std::process::id()))
}

pub(crate) fn data_dir() -> io::Result<PathBuf> {
    let path = match std::env::var_os("FFCRAFT_APP_DATA")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("FFGUITOOL_APP_DATA").filter(|v| !v.is_empty()))
    {
        Some(path) => PathBuf::from(path),
        None if cfg!(test) => return Err(io::Error::other("Test data directory not configured")),
        None => {
            let base = dirs::data_local_dir()
                .ok_or_else(|| io::Error::other("Application data directory unavailable"))?;
            let preferred = base.join("FFCraft");
            let legacy = base.join("FFGUITool-Rust");
            if !preferred.exists() && legacy.exists() {
                legacy
            } else {
                preferred
            }
        }
    };
    if !path.is_absolute() {
        return Err(io::Error::other(
            "Expected an absolute application data directory",
        ));
    }
    #[cfg(test)]
    let path = isolated_test_subdir(path);
    Ok(path)
}

pub(crate) fn logs_dir() -> io::Result<PathBuf> {
    Ok(data_dir()?.join("logs"))
}

pub(crate) fn save_preference(name: &str, bytes: &[u8]) -> io::Result<()> {
    let dir = data_dir()?;
    fs::create_dir_all(&dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
    tmp.write_all(bytes)?;
    tmp.persist(dir.join(name))?;
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LogRetention {
    Days1,
    Days3,
    #[default]
    Days7,
    Days30,
    Days90,
    Forever,
}

impl LogRetention {
    pub(crate) const ALL: [Self; 6] = [
        Self::Days1,
        Self::Days3,
        Self::Days7,
        Self::Days30,
        Self::Days90,
        Self::Forever,
    ];

    pub(crate) fn as_key(self) -> &'static str {
        match self {
            Self::Days1 => "1d",
            Self::Days3 => "3d",
            Self::Days7 => "7d",
            Self::Days30 => "30d",
            Self::Days90 => "90d",
            Self::Forever => "never",
        }
    }

    pub(crate) fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "1d" | "1" => Self::Days1,
            "3d" | "3" => Self::Days3,
            "7d" | "7" => Self::Days7,
            "30d" | "30" => Self::Days30,
            "90d" | "90" => Self::Days90,
            "never" | "forever" | "0" | "off" => Self::Forever,
            _ => Self::Days7,
        }
    }

    pub(crate) fn seconds(self) -> u64 {
        match self {
            Self::Days1 => 24 * 3600,
            Self::Days3 => 3 * 24 * 3600,
            Self::Days7 => 7 * 24 * 3600,
            Self::Days30 => 30 * 24 * 3600,
            Self::Days90 => 90 * 24 * 3600,
            Self::Forever => 0,
        }
    }

    pub(crate) fn label(self, english: bool) -> &'static str {
        match (self, english) {
            (Self::Days1, false) => "1 天",
            (Self::Days3, false) => "3 天",
            (Self::Days7, false) => "7 天",
            (Self::Days30, false) => "30 天",
            (Self::Days90, false) => "90 天",
            (Self::Forever, false) => "永久",
            (Self::Days1, true) => "1d",
            (Self::Days3, true) => "3d",
            (Self::Days7, true) => "7d",
            (Self::Days30, true) => "30d",
            (Self::Days90, true) => "90d",
            (Self::Forever, true) => "Never",
        }
    }

    pub(crate) fn description(self, english: bool) -> &'static str {
        match (self, english) {
            (Self::Days1, false) => "自动删除 1 天前的旧日志。",
            (Self::Days3, false) => "自动删除 3 天前的旧日志。",
            (Self::Days7, false) => "自动删除 7 天前的旧日志。",
            (Self::Days30, false) => "自动删除 30 天前的旧日志。",
            (Self::Days90, false) => "自动删除 90 天前的旧日志。",
            (Self::Forever, false) => "已关闭自动删除，日志将永久保留直到手动清理。",
            (Self::Days1, true) => "Logs older than 1 day are deleted automatically.",
            (Self::Days3, true) => "Logs older than 3 days are deleted automatically.",
            (Self::Days7, true) => "Logs older than 7 days are deleted automatically.",
            (Self::Days30, true) => "Logs older than 30 days are deleted automatically.",
            (Self::Days90, true) => "Logs older than 90 days are deleted automatically.",
            (Self::Forever, true) => "Auto-delete is off; logs are kept until manually deleted.",
        }
    }

    pub(crate) fn load() -> Self {
        data_dir()
            .ok()
            .and_then(|dir| fs::read_to_string(dir.join("log-retention")).ok())
            .map(|raw| Self::parse(&raw))
            .unwrap_or_default()
    }
}

enum LogCommand {
    Entry(String),
    PruneNow,
}

pub(crate) struct ActivityLog {
    pub(crate) recent: VecDeque<String>,
    pub(crate) path: Option<PathBuf>,
    pub(crate) error: Arc<OnceLock<String>>,
    sender: Option<mpsc::Sender<LogCommand>>,
    writer: Option<thread::JoinHandle<()>>,
    pub(crate) detailed: bool,
    pub(crate) retention: LogRetention,
    retention_secs: Arc<AtomicU64>,
    day: chrono::NaiveDate,
}

// Both the previous release and the current writer use this tempfile pattern.
fn owned_log(path: &Path) -> bool {
    let Some(name) = path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|s| s.strip_prefix("activity-"))
        .and_then(|s| s.strip_suffix(".log"))
    else {
        return false;
    };
    let parts: Vec<_> = name.split('-').collect();
    matches!(parts.as_slice(), [day, time, suffix] if day.len() == 8 && time.len() == 6
        && day.bytes().chain(time.bytes()).all(|b| b.is_ascii_digit())
        && suffix.len() == 6 && suffix.bytes().all(|b| b.is_ascii_alphanumeric()))
}

pub(crate) fn log_files() -> io::Result<Vec<PathBuf>> {
    let dir = logs_dir()?;
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file() && owned_log(&entry.path()) {
            files.push(entry.path());
        }
    }
    files.sort_unstable_by(|a, b| b.cmp(a));
    Ok(files)
}

fn remove_log(path: &Path) -> io::Result<()> {
    if path.parent() != Some(logs_dir()?.as_path())
        || !owned_log(path)
        || !fs::symlink_metadata(path)?.is_file()
    {
        return Err(io::Error::other("Invalid activity log"));
    }
    fs::remove_file(path)
}

/// Remove expired activity logs strictly excluding the currently active log file.
pub(crate) fn prune_logs_secs(
    retention_secs: u64,
    active_path: Option<&Path>,
) -> io::Result<usize> {
    if retention_secs == 0 {
        return Ok(0);
    }
    let retention = Duration::from_secs(retention_secs);
    let mut removed = 0usize;
    for path in log_files()? {
        if active_path.is_some_and(|active| active == path.as_path()) {
            continue;
        }
        if fs::metadata(&path)?
            .modified()?
            .elapsed()
            .is_ok_and(|age| age >= retention)
        {
            match remove_log(&path) {
                Ok(()) => removed += 1,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
    }
    Ok(removed)
}

impl ActivityLog {
    pub(crate) fn new() -> Self {
        let retention = LogRetention::load();
        let retention_secs = Arc::new(AtomicU64::new(retention.seconds()));
        let mut log = Self {
            recent: VecDeque::new(),
            path: None,
            error: Default::default(),
            sender: None,
            writer: None,
            day: Local::now().date_naive(),
            detailed: data_dir()
                .ok()
                .and_then(|dir| fs::read_to_string(dir.join("log-mode")).ok())
                .as_deref()
                == Some("detailed"),
            retention,
            retention_secs: Arc::clone(&retention_secs),
        };
        let open = || -> io::Result<_> {
            let dir = logs_dir()?;
            fs::create_dir_all(&dir)?;
            let prefix = Local::now().format("activity-%Y%m%d-%H%M%S-").to_string();
            let file = tempfile::Builder::new()
                .prefix(&prefix)
                .suffix(".log")
                .tempfile_in(dir)?;
            Ok(file.keep()?)
        };
        match open() {
            Ok((file, path)) => {
                drop(file);
                let writer_path = path.clone();
                let (sender, receiver) = mpsc::channel::<LogCommand>();
                let error = log.error.clone();
                log.writer = Some(thread::spawn(move || {
                    let interval = Duration::from_secs(3600);
                    let mut next_cleanup = Instant::now();
                    loop {
                        if Instant::now() >= next_cleanup {
                            let secs = retention_secs.load(Ordering::Relaxed);
                            if let Err(e) = prune_logs_secs(secs, Some(&writer_path)) {
                                let _ = error.set(e.to_string());
                            }
                            next_cleanup = Instant::now() + interval;
                        }
                        match receiver
                            .recv_timeout(next_cleanup.saturating_duration_since(Instant::now()))
                        {
                            Ok(LogCommand::Entry(entry)) => {
                                if let Err(e) = fs::OpenOptions::new()
                                    .append(true)
                                    .create(true)
                                    .open(&writer_path)
                                    .and_then(|mut file| writeln!(file, "{entry}"))
                                {
                                    let _ = error.set(e.to_string());
                                    break;
                                }
                            }
                            Ok(LogCommand::PruneNow) => {
                                let secs = retention_secs.load(Ordering::Relaxed);
                                if let Err(e) = prune_logs_secs(secs, Some(&writer_path)) {
                                    let _ = error.set(e.to_string());
                                }
                                next_cleanup = Instant::now() + interval;
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => continue,
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    }
                }));
                log.path = Some(path);
                log.sender = Some(sender);
            }
            Err(e) => {
                let _ = log.error.set(e.to_string());
            }
        }
        log
    }

    /// Update retention preference and wake the background writer thread to prune expired logs
    /// without blocking the UI thread or colliding with background pruning.
    pub(crate) fn set_retention(&mut self, retention: LogRetention) -> io::Result<()> {
        save_preference("log-retention", retention.as_key().as_bytes())?;
        self.retention = retention;
        self.retention_secs
            .store(retention.seconds(), Ordering::Relaxed);
        if let Some(sender) = &self.sender {
            let _ = sender.send(LogCommand::PruneNow);
        }
        Ok(())
    }

    pub(crate) fn record(&mut self, message: String) {
        if self.day != Local::now().date_naive() {
            *self = Self::new();
        }
        let entry = format!("{}  {}", Local::now().format("%H:%M:%S"), message);
        if let Some(sender) = &self.sender {
            let _ = sender.send(LogCommand::Entry(entry.clone()));
        }
        self.recent.push_front(entry);
        self.recent.truncate(100);
    }

    /// Rotate to a fresh active log when `path` is currently active, returning the old writer to join off the UI thread.
    pub(crate) fn rotate_if_active(
        &mut self,
        path: &Path,
    ) -> io::Result<Option<thread::JoinHandle<()>>> {
        if self.path.as_deref() != Some(path) {
            return Ok(None);
        }
        let new = Self::new();
        if new.path.is_none() {
            return Err(io::Error::other(
                new.error.get().cloned().unwrap_or_default(),
            ));
        }
        let mut old = std::mem::replace(self, new);
        old.sender.take();
        Ok(old.writer.take())
    }

    /// Rotate to a fresh active log and return the old writer handle + paths to delete off the UI thread.
    pub(crate) fn rotate_for_clear_all(
        &mut self,
    ) -> io::Result<(Option<thread::JoinHandle<()>>, Option<PathBuf>)> {
        let new = Self::new();
        if new.path.is_none() {
            return Err(io::Error::other(
                new.error.get().cloned().unwrap_or_default(),
            ));
        }
        let keep = new.path.clone();
        let mut old = std::mem::replace(self, new);
        old.sender.take();
        let old_writer = old.writer.take();
        self.recent.clear();
        Ok((old_writer, keep))
    }
}

pub(crate) fn delete_log_off_thread(
    old_writer: Option<thread::JoinHandle<()>>,
    path: &Path,
) -> io::Result<Vec<PathBuf>> {
    if let Some(writer) = old_writer {
        let _ = writer.join();
    }
    remove_log(path)?;
    log_files()
}

pub(crate) fn clear_logs_except(
    old_writer: Option<thread::JoinHandle<()>>,
    keep: Option<PathBuf>,
) -> io::Result<usize> {
    if let Some(writer) = old_writer {
        let _ = writer.join();
    }
    let existing = log_files()?;
    let mut removed = 0usize;
    for path in existing {
        if keep.as_deref() == Some(path.as_path()) {
            continue;
        }
        if remove_log(&path).is_ok() {
            removed += 1;
        }
    }
    Ok(removed)
}

impl Drop for ActivityLog {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_retention_parse_and_roundtrip() {
        for r in LogRetention::ALL {
            assert_eq!(LogRetention::parse(r.as_key()), r);
        }
        assert_eq!(LogRetention::parse("unknown"), LogRetention::Days7);
        assert_eq!(LogRetention::Forever.seconds(), 0);
        assert_eq!(LogRetention::Days30.seconds(), 30 * 24 * 3600);
    }
}
