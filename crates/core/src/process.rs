use crate::Result;
#[cfg(unix)]
use command_group::CommandGroup;
use std::{
    ffi::OsString,
    io::Read,
    path::Path,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
#[derive(Clone, Default, Debug)]
pub struct Cancellation(Arc<AtomicBool>);
impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err("已取消 / Cancelled".into())
        } else {
            Ok(())
        }
    }
    pub fn libff_token(&self) -> crate::libff::CancellationToken {
        crate::libff::CancellationToken::from_flag(Arc::clone(&self.0))
    }
}
pub struct Output {
    pub stdout: String,
    pub stderr: String,
    pub success: bool,
    pub exit_code: Option<i32>,
}
const LIMIT: usize = 512 * 1024;

// Ownership is installed immediately after spawn and moved inside thread::scope,
// so unwinding kills writers BEFORE scope waits for the pipe reader threads.
struct ProcessOwner {
    #[cfg(unix)]
    child: command_group::GroupChild,
    #[cfg(windows)]
    child: ffcraft_windows_process::ProcessTree,
    cleaned: bool,
}
impl ProcessOwner {
    fn spawn(command: &mut Command) -> std::io::Result<Self> {
        #[cfg(unix)]
        let child = command.group_spawn()?;
        #[cfg(windows)]
        let child = ffcraft_windows_process::ProcessTree::spawn(command)?;
        Ok(Self {
            child,
            cleaned: false,
        })
    }
    fn inner(&mut self) -> &mut std::process::Child {
        #[cfg(unix)]
        {
            self.child.inner()
        }
        #[cfg(windows)]
        {
            self.child.inner_mut()
        }
    }
    fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        self.child.try_wait()
    }
    fn finish(&mut self) -> std::io::Result<()> {
        if self.cleaned {
            return Ok(());
        }
        #[cfg(windows)]
        self.child.finish()?;
        #[cfg(unix)]
        {
            let killed = self.child.kill();
            self.child.wait()?;
            // ESRCH means the process group already exited.
            if let Err(e) = killed
                && e.raw_os_error() != Some(3)
            {
                return Err(e);
            }
        }
        self.cleaned = true;
        Ok(())
    }
}
impl Drop for ProcessOwner {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}
fn drain(mut stream: impl Read, progress: Option<&AtomicU64>) -> std::io::Result<String> {
    let mut tail = Vec::new();
    let mut line = Vec::new();
    let mut buf = [0; 8192];
    loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            break;
        }
        tail.extend_from_slice(&buf[..n]);
        if tail.len() > LIMIT {
            tail.drain(..tail.len() - LIMIT);
        }
        if let Some(progress) = progress {
            for &b in &buf[..n] {
                if b == b'\n' {
                    if let Ok(text) = std::str::from_utf8(&line)
                        && let Some(v) = text.strip_prefix("out_time_us=")
                        && let Ok(v) = v.trim().parse()
                    {
                        progress.store(v, Ordering::Relaxed);
                    }
                    line.clear();
                } else if line.len() < 4096 {
                    line.push(b);
                }
            }
        }
    }
    Ok(String::from_utf8_lossy(&tail).into_owned())
}
type LineCallback = Arc<std::sync::Mutex<Box<dyn FnMut(bool, &str) + Send>>>;

fn drain_lines(
    mut stream: impl Read,
    is_stderr: bool,
    on_line: &LineCallback,
) -> std::io::Result<String> {
    let mut tail = Vec::new();
    let mut line = Vec::new();
    let mut buf = [0; 4096];
    loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            break;
        }
        tail.extend_from_slice(&buf[..n]);
        if tail.len() > LIMIT {
            tail.drain(..tail.len() - LIMIT);
        }
        for &b in &buf[..n] {
            if b == b'\n' {
                let text = String::from_utf8_lossy(&line);
                let trimmed = text.trim_end_matches('\r');
                if let Ok(mut cb) = on_line.lock() {
                    cb(is_stderr, trimmed);
                }
                line.clear();
            } else if line.len() < 8192 {
                line.push(b);
            }
        }
    }
    if !line.is_empty() {
        let text = String::from_utf8_lossy(&line);
        let trimmed = text.trim_end_matches('\r');
        if let Ok(mut cb) = on_line.lock() {
            cb(is_stderr, trimmed);
        }
    }
    Ok(String::from_utf8_lossy(&tail).into_owned())
}
/// Every invocation owns a process group/Windows Job. Pipes are drained concurrently
/// with bounded memory; cancellation/timeout kills the group before waiting/joining.
pub fn run(
    program: &Path,
    args: &[OsString],
    cancel: &Cancellation,
    timeout: Duration,
    progress: impl FnMut(f64),
) -> Result<Output> {
    run_checked(program, args, cancel, timeout, progress, |_| Ok(()))
}

/// Runs a subprocess under the same Job/process-group safety wrapper as [`run`],
/// optionally setting `working_dir` and streaming each stdout/stderr line as it arrives.
pub fn run_streaming(
    program: &Path,
    args: &[OsString],
    working_dir: Option<&Path>,
    cancel: &Cancellation,
    timeout: Duration,
    on_line: impl FnMut(bool, &str) + Send + 'static,
) -> Result<Output> {
    cancel.check()?;
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = working_dir
        && dir.is_dir()
    {
        command.current_dir(dir);
    }
    let mut child =
        ProcessOwner::spawn(&mut command).map_err(|e| format!("{}: {e}", program.display()))?;
    let stdout = child.inner().stdout.take().ok_or("Missing stdout")?;
    let stderr = child.inner().stderr.take().ok_or("Missing stderr")?;
    let callback: LineCallback = Arc::new(std::sync::Mutex::new(Box::new(on_line)));
    thread::scope(|scope| {
        let mut child = child;
        let out_cb = Arc::clone(&callback);
        let out = thread::Builder::new()
            .name("agent-stdout".into())
            .spawn_scoped(scope, move || drain_lines(stdout, false, &out_cb))
            .map_err(|e| e.to_string())?;
        let err_cb = Arc::clone(&callback);
        let err = thread::Builder::new()
            .name("agent-stderr".into())
            .spawn_scoped(scope, move || drain_lines(stderr, true, &err_cb))
            .map_err(|e| e.to_string())?;
        let start = Instant::now();
        let status = loop {
            if cancel.is_cancelled() || start.elapsed() >= timeout {
                let reason = if cancel.is_cancelled() {
                    "已取消 / Cancelled"
                } else {
                    "进程超时 / Process timed out"
                };
                break Err(match child.finish() {
                    Ok(()) => reason.to_owned(),
                    Err(e) => format!("{reason}; process cleanup: {e}"),
                });
            }
            match child.try_wait() {
                Ok(Some(status)) => {
                    break child
                        .finish()
                        .map(|_| status)
                        .map_err(|e| format!("Process cleanup: {e}"));
                }
                Ok(None) => {}
                Err(e) => {
                    break Err(format!("{e}; cleanup: {:?}", child.finish()));
                }
            }
            thread::sleep(Duration::from_millis(25));
        };
        drop(child);
        let stdout = out
            .join()
            .map_err(|_| "stdout reader panicked")?
            .map_err(|e| e.to_string())?;
        let stderr = err
            .join()
            .map_err(|_| "stderr reader panicked")?
            .map_err(|e| e.to_string())?;
        let status = status?;
        Ok(Output {
            stdout,
            stderr,
            success: status.success(),
            exit_code: status.code(),
        })
    })
}
fn run_checked(
    program: &Path,
    args: &[OsString],
    cancel: &Cancellation,
    timeout: Duration,
    mut progress: impl FnMut(f64),
    mut checkpoint: impl FnMut(&str) -> Result<()>,
) -> Result<Output> {
    cancel.check()?;
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child =
        ProcessOwner::spawn(&mut command).map_err(|e| format!("{}: {e}", program.display()))?;
    checkpoint("spawned")?;
    let stdout = child.inner().stdout.take().ok_or("Missing stdout")?;
    let stderr = child.inner().stderr.take().ok_or("Missing stderr")?;
    let clock = AtomicU64::new(0);
    thread::scope(|scope| {
        let mut child = child;
        let out = thread::Builder::new()
            .name("media-stdout".into())
            .spawn_scoped(scope, || drain(stdout, Some(&clock)))
            .map_err(|e| e.to_string())?;
        checkpoint("before-stderr-thread")?;
        let err = thread::Builder::new()
            .name("media-stderr".into())
            .spawn_scoped(scope, || drain(stderr, None))
            .map_err(|e| e.to_string())?;
        let start = Instant::now();
        let mut last = Instant::now();
        let status = loop {
            if cancel.is_cancelled() || start.elapsed() >= timeout {
                let reason = if cancel.is_cancelled() {
                    "已取消 / Cancelled"
                } else {
                    "进程超时 / Process timed out"
                };
                break Err(match child.finish() {
                    Ok(()) => reason.to_owned(),
                    Err(e) => format!("{reason}; process cleanup: {e}"),
                });
            }
            match child.try_wait() {
                Ok(Some(status)) => {
                    break child
                        .finish()
                        .map(|_| status)
                        .map_err(|e| format!("Process cleanup: {e}"));
                }
                Ok(None) => {}
                Err(e) => {
                    break Err(format!("{e}; cleanup: {:?}", child.finish()));
                }
            }
            if last.elapsed() >= Duration::from_millis(100) {
                progress(clock.load(Ordering::Relaxed) as f64 / 1_000_000.);
                last = Instant::now();
            }
            thread::sleep(Duration::from_millis(20));
        };
        // Even a failed explicit cleanup must release the kill-on-close Job
        // before waiting for pipe EOF; never keep its owner beyond reader joins.
        drop(child);
        let stdout = out
            .join()
            .map_err(|_| "stdout reader panicked")?
            .map_err(|e| e.to_string())?;
        let stderr = err
            .join()
            .map_err(|_| "stderr reader panicked")?
            .map_err(|e| e.to_string())?;
        let status = status?;
        Ok(Output {
            stdout,
            stderr,
            success: status.success(),
            exit_code: status.code(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn early_errors_stop_writers_before_scoped_reader_join() {
        #[cfg(windows)]
        let (program, args) = (
            std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                .join("System32/ping.exe"),
            vec!["-n".into(), "60".into(), "127.0.0.1".into()],
        );
        #[cfg(unix)]
        let (program, args) = (std::path::PathBuf::from("/bin/sleep"), vec!["60".into()]);
        for point in ["spawned", "before-stderr-thread"] {
            let start = Instant::now();
            let result = run_checked(
                &program,
                &args,
                &Cancellation::default(),
                Duration::from_secs(5),
                |_| {},
                |at| {
                    if at == point {
                        Err(format!("Injected {point} failure"))
                    } else {
                        Ok(())
                    }
                },
            );
            assert!(result.is_err());
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "reader joined before writer cleanup"
            );
        }
    }
}
