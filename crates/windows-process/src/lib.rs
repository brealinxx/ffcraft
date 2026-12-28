//! Narrow safe API for suspended spawn, Job ownership, and whole-tree cleanup.
//! No completion port: parent exit and Job ActiveProcesses=0 are separate facts.
#![cfg(windows)]
mod tray;
mod user_path;
mod wasapi;
mod wic;
use std::{
    io,
    mem::{size_of, zeroed},
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{Child, Command, ExitStatus},
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};
pub use tray::{SystemTray, TrayAction};
pub use user_path::add_cli_to_user_path;
pub use wasapi::{WasapiClock, WasapiPlayer};
pub use wic::{WicDecodedImage, decode_wic_image_rgba, encode_wic_jxr_rgba};
use windows_sys::Win32::{
    Foundation::{ERROR_NO_MORE_FILES, HANDLE, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
        },
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
            QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
        },
        Threading::{
            CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
        },
    },
};

/// Install the executable's icon on the native window for Windows shell clients.
pub fn set_window_icons(window: raw_window_handle::WindowHandle<'_>) -> io::Result<()> {
    use windows_sys::Win32::{
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            WindowsAndMessaging::*,
        },
    };
    let raw_window_handle::RawWindowHandle::Win32(raw) = window.as_raw() else {
        return Err(io::Error::other("expected a Win32 window"));
    };
    let hwnd = raw.hwnd.get() as _;
    // SAFETY: the caller borrows the live window on the UI thread. Resource 1
    // belongs to this executable. LR_SHARED gives the icons process lifetime.
    unsafe {
        let module = GetModuleHandleW(null());
        if module.is_null() {
            return Err(io::Error::last_os_error());
        }
        let dpi = GetDpiForWindow(hwnd);
        for (kind, width, height) in [
            (ICON_SMALL, SM_CXSMICON, SM_CYSMICON),
            (ICON_BIG, SM_CXICON, SM_CYICON),
        ] {
            let icon = LoadImageW(
                module,
                std::ptr::without_provenance::<u16>(1),
                IMAGE_ICON,
                GetSystemMetricsForDpi(width, dpi),
                GetSystemMetricsForDpi(height, dpi),
                LR_SHARED,
            );
            if icon.is_null() {
                return Err(io::Error::last_os_error());
            }
            SendMessageW(hwnd, WM_SETICON, kind as usize, icon as isize);
        }
    }
    Ok(())
}

fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        Err(io::Error::last_os_error())
    } else {
        // SAFETY: caller passes a newly created, uniquely owned Win32 handle.
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    }
}

fn wide_path(path: &std::path::Path) -> io::Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;
    let mut units: Vec<_> = path.as_os_str().encode_wide().collect();
    if units.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    units.push(0);
    Ok(units)
}

fn reveal_file_on_current_sta(path: &[u16]) -> Result<i32, i32> {
    use windows_sys::Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize},
        UI::Shell::{SHOpenFolderAndSelectItems, SHParseDisplayName},
    };
    // SAFETY: all Shell COM calls and PIDL cleanup execute synchronously on this thread.
    unsafe {
        let init = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        if init == RPC_E_CHANGED_MODE {
            return Err(RPC_E_CHANGED_MODE);
        }
        if init < 0 {
            return Ok(init);
        }
        let mut item = null_mut();
        let mut status = SHParseDisplayName(path.as_ptr(), null_mut(), &mut item, 0, null_mut());
        if status >= 0 {
            status = SHOpenFolderAndSelectItems(item, 0, null(), 0);
            CoTaskMemFree(item.cast());
        }
        CoUninitialize();
        Ok(status)
    }
}

pub fn reveal_file(path: &std::path::Path) -> io::Result<()> {
    let path = wide_path(dunce::simplified(path))?;
    let status = match reveal_file_on_current_sta(&path) {
        Ok(status) => status,
        Err(_) => {
            // Current thread is already in MTA; delegate Shell selection to a dedicated STA thread.
            thread::Builder::new()
                .name("ffcraft-shell-sta".into())
                .spawn(move || reveal_file_on_current_sta(&path).unwrap_or_else(|e| e))?
                .join()
                .map_err(|_| io::Error::other("STA shell helper thread panicked"))?
        }
    };
    if status < 0 {
        Err(io::Error::from_raw_os_error(status))
    } else {
        Ok(())
    }
}

pub fn rename_noreplace(source: &std::path::Path, target: &std::path::Path) -> io::Result<()> {
    let source = wide_path(source)?;
    let target = wide_path(target)?;
    // SAFETY: both buffers are live and NUL-terminated. Without REPLACE_EXISTING,
    // the filesystem rejects a conflicting destination atomically.
    check(unsafe {
        windows_sys::Win32::Storage::FileSystem::MoveFileExW(source.as_ptr(), target.as_ptr(), 0)
    })
}
fn check(value: i32) -> io::Result<()> {
    if value == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub struct ProcessTree {
    child: Child,
    job: OwnedHandle,
    cleaned: bool,
}
impl ProcessTree {
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        Self::spawn_at(command, |_, _| Ok(()))
    }
    // Hook is private and monomorphized away in production. Tests inject errors
    // at the actual ownership transitions, with real Job/Child handles.
    fn spawn_at(
        command: &mut Command,
        mut checkpoint: impl FnMut(&str, Option<u32>) -> io::Result<()>,
    ) -> io::Result<Self> {
        // SAFETY: null security/name arguments request a private unnamed Job.
        let job = owned(unsafe { CreateJobObjectW(null(), null()) })?;
        checkpoint("job-created", None)?;
        // SAFETY: this Win32 structure is valid when zero-initialized.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: job is owned; pointer/length describe the live limits structure.
        check(unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                &limits as *const _ as _,
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        })?;
        command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
        let child = command.spawn()?;
        // Install ownership before any fallible assign/resume operation.
        let mut tree = Self {
            child,
            job,
            cleaned: false,
        };
        let setup = (|| {
            checkpoint("child-created", Some(tree.child.id()))?;
            // SAFETY: both handles remain owned and the child is suspended.
            check(unsafe {
                AssignProcessToJobObject(tree.job.as_raw_handle(), tree.child.as_raw_handle())
            })?;
            checkpoint("assigned", Some(tree.child.id()))?;
            tree.resume()?;
            checkpoint("resumed", Some(tree.child.id()))
        })();
        if let Err(error) = setup {
            let cleanup = tree.finish();
            return Err(io::Error::other(format!("{error}; cleanup: {cleanup:?}")));
        }
        Ok(tree)
    }
    fn resume(&self) -> io::Result<()> {
        // SAFETY: snapshot creation has no pointer arguments; owner closes it.
        let snapshot = owned(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) })?;
        // SAFETY: zero is valid for all fields; dwSize is set before the API call.
        let mut entry: THREADENTRY32 = unsafe { zeroed() };
        entry.dwSize = size_of::<THREADENTRY32>() as u32;
        // SAFETY: valid owned snapshot and writable entry with correct size.
        check(unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) })?;
        loop {
            if entry.th32OwnerProcessID == self.child.id() {
                // The initial thread is the only child thread before first resume.
                // SAFETY: thread id comes from a live snapshot, handle is owned below.
                let handle =
                    owned(unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) })?;
                // SAFETY: handle has THREAD_SUSPEND_RESUME access.
                if unsafe { ResumeThread(handle.as_raw_handle()) } == u32::MAX {
                    return Err(io::Error::last_os_error());
                }
                return Ok(());
            }
            // SAFETY: same valid snapshot and writable entry as above.
            if unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) } == 0 {
                let error = io::Error::last_os_error();
                return Err(
                    if error.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                        io::Error::other("Suspended child thread not found")
                    } else {
                        error
                    },
                );
            }
        }
    }
    pub fn inner_mut(&mut self) -> &mut Child {
        &mut self.child
    }
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }
    fn active(&self) -> io::Result<u32> {
        // SAFETY: structure accepts zero initialization.
        let mut accounting: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { zeroed() };
        // SAFETY: Job is owned, buffer and byte size match the requested class.
        check(unsafe {
            QueryInformationJobObject(
                self.job.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                &mut accounting as *mut _ as _,
                size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                null_mut(),
            )
        })?;
        Ok(accounting.ActiveProcesses)
    }
    pub fn finish(&mut self) -> io::Result<()> {
        self.finish_checked(Duration::from_secs(10), |_| Ok(()))
    }
    fn finish_checked(
        &mut self,
        timeout: Duration,
        mut checkpoint: impl FnMut(&str) -> io::Result<()>,
    ) -> io::Result<()> {
        if self.cleaned {
            return Ok(());
        }
        // The same deadline covers parent AND descendants, including termination
        // errors. Never call an unbounded Child::wait before reaching Job Drop.
        let start = Instant::now();
        let mut errors = Vec::new();
        let job_result = checkpoint("terminate-job").and_then(|()| {
            // SAFETY: private owned Job; handle remains valid until this owner drops.
            check(unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) })
        });
        if let Err(e) = job_result {
            errors.push(format!("Job termination: {e}"));
        }
        // Even a failed initial status query must not skip direct-child cleanup.
        let already_exited = match self.child.try_wait() {
            Ok(status) => status.is_some(),
            Err(e) => {
                errors.push(format!("Initial child status: {e}"));
                false
            }
        };
        if !already_exited
            && let Err(e) = checkpoint("terminate-child").and_then(|()| self.child.kill())
        {
            errors.push(format!("Child termination: {e}"));
        }
        loop {
            let exited = match self.child.try_wait() {
                Ok(status) => status.is_some(),
                Err(e) => {
                    errors.push(format!("Child status: {e}"));
                    break;
                }
            };
            let active = match self.active() {
                Ok(active) => active,
                Err(e) => {
                    errors.push(format!("Job status: {e}"));
                    break;
                }
            };
            if exited && active == 0 {
                self.cleaned = true;
                break;
            }
            if start.elapsed() >= timeout {
                errors
                    .push("Cleanup deadline exceeded; complete exit could not be confirmed".into());
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(io::Error::other(errors.join("; ")))
        }
    }
}
impl Drop for ProcessTree {
    fn drop(&mut self) {
        // Last handle also has KILL_ON_JOB_CLOSE. Normal paths report finish errors.
        let _ = self.finish();
    }
}

#[cfg(test)]
pub(crate) static TEST_HANDLE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetExitCodeProcess, GetProcessHandleCount, OpenProcess,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    fn handles() -> u32 {
        let mut count = 0;
        assert_ne!(
            // SAFETY: pseudo-handle is valid and count is a writable u32.
            unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) },
            0
        );
        count
    }
    #[test]
    fn creation_failures_reap_real_suspended_or_resumed_child_and_handles() {
        let _lock = crate::TEST_HANDLE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let executable = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32/ping.exe");
        // Isolate Rust/Windows' first std::process spawn initialization from
        // the Job layer. This warmup uses NO ProcessTree or Job APIs.
        let cold = handles();
        let status = Command::new(&executable)
            .args(["-n", "1", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        let before = handles();
        eprintln!("Plain std spawn initialization: {cold} -> {before}");
        for stage in ["job-created", "child-created", "assigned", "resumed"] {
            for _ in 0..3 {
                let mut command = Command::new(&executable);
                command
                    .args(["-n", "60", "127.0.0.1"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                let mut process = None;
                let result = ProcessTree::spawn_at(&mut command, |at, pid| {
                    if at == stage {
                        if let Some(pid) = pid {
                            // SAFETY: pid is our just-created child. Query handle is owned.
                            process = Some(owned(unsafe {
                                OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid)
                            })?);
                        }
                        return Err(io::Error::other(format!("Injected {stage} failure")));
                    }
                    Ok(())
                });
                assert!(result.is_err());
                if let Some(process) = process {
                    let mut code = 0;
                    assert_ne!(
                        // SAFETY: process is retained for this assertion; code is writable.
                        unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut code) },
                        0
                    );
                    assert_ne!(code, 259, "child remained STILL_ACTIVE at {stage}");
                }
                let after = handles();
                eprintln!("After {stage}: {after}");
                assert_eq!(after, before, "handle leak at {stage}");
            }
        }
        let mut missing = Command::new("ffcraft-no-such-test-program-96b6.exe");
        assert!(ProcessTree::spawn(&mut missing).is_err());
        let after = handles();
        assert_eq!(after, before, "Job/thread/process handles leaked");
        let mut command = Command::new(&executable);
        command
            .args(["-n", "60", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut tree = ProcessTree::spawn(&mut command).unwrap();
        let start = Instant::now();
        let failure = tree
            .finish_checked(Duration::from_millis(50), |operation| {
                Err(io::Error::other(format!("Injected {operation} denial")))
            })
            .unwrap_err()
            .to_string();
        assert!(start.elapsed() < Duration::from_secs(1));
        assert!(
            failure.contains("terminate-job")
                && failure.contains("terminate-child")
                && failure.contains("deadline")
        );
        assert!(
            tree.child.try_wait().unwrap().is_none(),
            "fixture should remain alive until real cleanup"
        );
        tree.finish().unwrap();
        assert_eq!(tree.active().unwrap(), 0);
        drop(tree);
        assert_eq!(handles(), before);
    }
}
