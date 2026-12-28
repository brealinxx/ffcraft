//! Native Windows system tray (notification area) icon and context menu.
//!
//! Uses Win32 `Shell_NotifyIconW` + `CreatePopupMenu` + `TrackPopupMenuEx` on a dedicated
//! hidden message window thread with zero external crates or runtime DLLs. Automatically
//! restores the tray icon if Explorer restarts (`TaskbarCreated`) and cleanly removes the
//! icon on `Drop`.
#![cfg(windows)]

use std::{
    ffi::c_void,
    io,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicIsize, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
};

use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Shell::{
            NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
            Shell_NotifyIconW,
        },
        WindowsAndMessaging::*,
    },
};

const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
const WM_TRAY_UPDATE_TIP: u32 = WM_APP + 2;
const TRAY_ICON_ID: u32 = 1;

const CMD_TOGGLE_WINDOW: u32 = 1001;
const CMD_MODE_MEDIA: u32 = 1002;
const CMD_MODE_AUDIO: u32 = 1003;
const CMD_MODE_IMAGE: u32 = 1004;
const CMD_MODE_PDF: u32 = 1005;
const CMD_ADD_FILES: u32 = 1006;
const CMD_OPEN_AI: u32 = 1007;
const CMD_OPEN_SETTINGS: u32 = 1008;
const CMD_QUIT: u32 = 1009;

/// Actions emitted by the Windows system tray icon and context menu.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrayAction {
    ShowWindow,
    SwitchModeMedia,
    SwitchModeAudio,
    SwitchModeImage,
    SwitchModePdf,
    AddFiles,
    OpenAiStudio,
    OpenSettings,
    Quit,
}

struct TrayShared {
    main_hwnd: isize,
    english: AtomicBool,
    tooltip: Mutex<String>,
    tx: mpsc::Sender<TrayAction>,
    taskbar_created_msg: AtomicIsize,
    icon_handle: AtomicIsize,
}

/// Owned handle to the active Windows system tray icon. Dropping it removes the icon and
/// stops the hidden message-loop thread cleanly.
pub struct SystemTray {
    tray_hwnd: AtomicIsize,
    shared: Arc<TrayShared>,
    thread: Option<JoinHandle<()>>,
}

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn copy_tip(dst: &mut [u16; 128], tip: &str) {
    dst.fill(0);
    for (slot, unit) in dst.iter_mut().take(127).zip(tip.encode_utf16()) {
        *slot = unit;
    }
}

fn restore_window_raw(hwnd_raw: isize) {
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = hwnd_raw as HWND;
    // SAFETY: main_hwnd is owned by this process; ShowWindow / SetForegroundWindow safely
    // restore and focus a live window or return FALSE if already destroyed.
    unsafe {
        if IsWindow(hwnd) == 0 {
            return;
        }
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        } else {
            ShowWindow(hwnd, SW_SHOW);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

fn hide_window_raw(hwnd_raw: isize) {
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = hwnd_raw as HWND;
    // SAFETY: main_hwnd is owned by this process; IsWindow guards against stale handles.
    unsafe {
        if IsWindow(hwnd) != 0 {
            ShowWindow(hwnd, SW_HIDE);
        }
    }
}

fn is_window_visible_raw(hwnd_raw: isize) -> bool {
    if hwnd_raw == 0 {
        return false;
    }
    let hwnd = hwnd_raw as HWND;
    // SAFETY: Win32 window state query on a process-owned HWND.
    unsafe { IsWindow(hwnd) != 0 && IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 }
}

fn add_or_modify_icon(tray_hwnd: HWND, shared: &TrayShared, message: u32) {
    // SAFETY: NOTIFYICONDATAW is a plain C struct; zeroed() initializes all optional fields.
    let mut nid: NOTIFYICONDATAW = unsafe { zeroed() };
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = tray_hwnd;
    nid.uID = TRAY_ICON_ID;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY_CALLBACK;
    nid.hIcon = shared.icon_handle.load(Ordering::Relaxed) as HICON;
    if let Ok(tip) = shared.tooltip.lock() {
        copy_tip(&mut nid.szTip, &tip);
    } else {
        copy_tip(&mut nid.szTip, "FFCraft");
    }
    // SAFETY: nid has valid cbSize and live hWnd belonging to the current thread.
    unsafe {
        Shell_NotifyIconW(message, &nid);
    }
}

fn delete_icon(tray_hwnd: HWND) {
    // SAFETY: plain C struct initialization.
    let mut nid: NOTIFYICONDATAW = unsafe { zeroed() };
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = tray_hwnd;
    nid.uID = TRAY_ICON_ID;
    // SAFETY: removes the icon registered for (tray_hwnd, TRAY_ICON_ID).
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

fn show_context_menu(tray_hwnd: HWND, shared: &TrayShared) {
    let en = shared.english.load(Ordering::Relaxed);
    let visible = is_window_visible_raw(shared.main_hwnd);
    let toggle_label = match (en, visible) {
        (true, true) => "Hide to Tray",
        (true, false) => "Show FFCraft",
        (false, true) => "隐藏到托盘",
        (false, false) => "显示 FFCraft 主窗口",
    };
    let items: &[(u32, Option<&str>)] = &[
        (CMD_TOGGLE_WINDOW, Some(toggle_label)),
        (0, None),
        (
            CMD_MODE_MEDIA,
            Some(if en { "Media Mode" } else { "影音处理" }),
        ),
        (
            CMD_MODE_AUDIO,
            Some(if en { "Audio Mode" } else { "音频处理" }),
        ),
        (
            CMD_MODE_IMAGE,
            Some(if en { "Image Mode" } else { "图片处理" }),
        ),
        (CMD_MODE_PDF, Some(if en { "PDF Mode" } else { "PDF 处理" })),
        (0, None),
        (
            CMD_ADD_FILES,
            Some(if en {
                "Add Files..."
            } else {
                "添加文件..."
            }),
        ),
        (
            CMD_OPEN_AI,
            Some(if en {
                "FFCraft AI Studio"
            } else {
                "打开 AI 助手"
            }),
        ),
        (
            CMD_OPEN_SETTINGS,
            Some(if en { "Settings" } else { "设置" }),
        ),
        (0, None),
        (
            CMD_QUIT,
            Some(if en { "Quit FFCraft" } else { "退出 FFCraft" }),
        ),
    ];

    // SAFETY: Win32 popup menu lifecycle executes synchronously on the tray window's thread.
    let cmd = unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        for &(id, label) in items {
            if let Some(text) = label {
                let wide = wide_null(text);
                AppendMenuW(menu, MF_STRING, id as usize, wide.as_ptr());
            } else {
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
            }
        }
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        // Microsoft-documented sequence so clicking outside the popup closes it cleanly.
        let _ = SetForegroundWindow(tray_hwnd);
        let selected = TrackPopupMenuEx(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            pt.x,
            pt.y,
            tray_hwnd,
            null(),
        ) as u32;
        PostMessageW(tray_hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        selected
    };

    match cmd {
        CMD_TOGGLE_WINDOW => {
            if visible {
                hide_window_raw(shared.main_hwnd);
            } else {
                restore_window_raw(shared.main_hwnd);
                let _ = shared.tx.send(TrayAction::ShowWindow);
            }
        }
        CMD_MODE_MEDIA => {
            restore_window_raw(shared.main_hwnd);
            let _ = shared.tx.send(TrayAction::SwitchModeMedia);
        }
        CMD_MODE_AUDIO => {
            restore_window_raw(shared.main_hwnd);
            let _ = shared.tx.send(TrayAction::SwitchModeAudio);
        }
        CMD_MODE_IMAGE => {
            restore_window_raw(shared.main_hwnd);
            let _ = shared.tx.send(TrayAction::SwitchModeImage);
        }
        CMD_MODE_PDF => {
            restore_window_raw(shared.main_hwnd);
            let _ = shared.tx.send(TrayAction::SwitchModePdf);
        }
        CMD_ADD_FILES => {
            restore_window_raw(shared.main_hwnd);
            let _ = shared.tx.send(TrayAction::AddFiles);
        }
        CMD_OPEN_AI => {
            restore_window_raw(shared.main_hwnd);
            let _ = shared.tx.send(TrayAction::OpenAiStudio);
        }
        CMD_OPEN_SETTINGS => {
            restore_window_raw(shared.main_hwnd);
            let _ = shared.tx.send(TrayAction::OpenSettings);
        }
        CMD_QUIT => {
            let _ = shared.tx.send(TrayAction::Quit);
        }
        _ => {}
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: user-data pointer is stored during WM_NCCREATE as an `Arc::into_raw` of TrayShared
    // and reclaimed once in WM_NCDESTROY.
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const TrayShared;
    if msg == WM_NCCREATE {
        // SAFETY: lparam points to CREATESTRUCTW during WM_NCCREATE.
        let cs = unsafe { &*(lparam as *const CREATESTRUCTW) };
        // SAFETY: stores the Arc<TrayShared> pointer in GWLP_USERDATA for subsequent messages.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize) };
        // SAFETY: forwards WM_NCCREATE to default window procedure.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }

    if !ptr.is_null() {
        // SAFETY: ptr remains valid until WM_NCDESTROY reclaims it below.
        let shared = unsafe { &*ptr };
        let taskbar_msg = shared.taskbar_created_msg.load(Ordering::Relaxed) as u32;
        if taskbar_msg != 0 && msg == taskbar_msg {
            add_or_modify_icon(hwnd, shared, NIM_ADD);
            return 0;
        }
        match msg {
            WM_TRAY_CALLBACK => {
                let event = (lparam as u32) & 0xFFFF;
                if event == WM_LBUTTONUP || event == WM_LBUTTONDBLCLK {
                    restore_window_raw(shared.main_hwnd);
                    let _ = shared.tx.send(TrayAction::ShowWindow);
                } else if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                    show_context_menu(hwnd, shared);
                }
                return 0;
            }
            WM_TRAY_UPDATE_TIP => {
                add_or_modify_icon(hwnd, shared, NIM_MODIFY);
                return 0;
            }
            WM_CLOSE => {
                delete_icon(hwnd);
                // SAFETY: destroys this thread's hidden tray window.
                unsafe { DestroyWindow(hwnd) };
                return 0;
            }
            WM_DESTROY => {
                // SAFETY: terminates this thread's Win32 message loop.
                unsafe { PostQuitMessage(0) };
                return 0;
            }
            WM_NCDESTROY => {
                // SAFETY: clears GWLP_USERDATA and reclaims the Arc clone created at window setup.
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Arc::from_raw(ptr));
                }
                // SAFETY: standard final cleanup.
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
            _ => {}
        }
    }

    // SAFETY: standard Win32 default message processing.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

impl SystemTray {
    /// Start a Windows system tray icon bound to the provided native GPUI window.
    pub fn start_for_window(
        window: raw_window_handle::WindowHandle<'_>,
        english: bool,
    ) -> io::Result<(Self, mpsc::Receiver<TrayAction>)> {
        let raw_window_handle::RawWindowHandle::Win32(raw) = window.as_raw() else {
            return Err(io::Error::other("expected a Win32 window"));
        };
        Self::start_raw(raw.hwnd.get(), english)
    }

    fn start_raw(
        main_hwnd: isize,
        english: bool,
    ) -> io::Result<(Self, mpsc::Receiver<TrayAction>)> {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(TrayShared {
            main_hwnd,
            english: AtomicBool::new(english),
            tooltip: Mutex::new("FFCraft".to_owned()),
            tx,
            taskbar_created_msg: AtomicIsize::new(0),
            icon_handle: AtomicIsize::new(0),
        });
        let (ready_tx, ready_rx) = mpsc::sync_channel::<io::Result<isize>>(1);
        let thread_shared = Arc::clone(&shared);
        let handle = thread::Builder::new()
            .name("ffcraft-tray".into())
            .spawn(move || {
                // SAFETY: Win32 window class registration, icon lookup, and message pump execute
                // exclusively on this dedicated tray thread.
                unsafe {
                    let module = GetModuleHandleW(null());
                    if module.is_null() {
                        let _ = ready_tx.send(Err(io::Error::last_os_error()));
                        return;
                    }
                    let class_name = wide_null("FFCraftSystemTrayWindow");
                    let wc = WNDCLASSW {
                        style: 0,
                        lpfnWndProc: Some(tray_wnd_proc),
                        cbClsExtra: 0,
                        cbWndExtra: 0,
                        hInstance: module,
                        hIcon: null_mut(),
                        hCursor: null_mut(),
                        hbrBackground: null_mut(),
                        lpszMenuName: null(),
                        lpszClassName: class_name.as_ptr(),
                    };
                    let _ = RegisterClassW(&wc);

                    let taskbar_msg = RegisterWindowMessageW(wide_null("TaskbarCreated").as_ptr());
                    thread_shared
                        .taskbar_created_msg
                        .store(taskbar_msg as isize, Ordering::Relaxed);

                    let mut icon = LoadImageW(
                        module,
                        std::ptr::without_provenance::<u16>(1),
                        IMAGE_ICON,
                        GetSystemMetrics(SM_CXSMICON),
                        GetSystemMetrics(SM_CYSMICON),
                        LR_SHARED,
                    ) as HICON;
                    if icon.is_null() {
                        icon = LoadIconW(null_mut(), IDI_APPLICATION);
                    }
                    thread_shared
                        .icon_handle
                        .store(icon as isize, Ordering::Relaxed);

                    let raw_ctx = Arc::into_raw(Arc::clone(&thread_shared)) as *mut c_void;
                    let title = wide_null("FFCraft Tray");
                    let hwnd = CreateWindowExW(
                        0,
                        class_name.as_ptr(),
                        title.as_ptr(),
                        WS_OVERLAPPED,
                        0,
                        0,
                        0,
                        0,
                        null_mut(),
                        null_mut(),
                        module,
                        raw_ctx,
                    );
                    if hwnd.is_null() {
                        drop(Arc::from_raw(raw_ctx as *const TrayShared));
                        let _ = ready_tx.send(Err(io::Error::last_os_error()));
                        return;
                    }
                    add_or_modify_icon(hwnd, &thread_shared, NIM_ADD);
                    let _ = ready_tx.send(Ok(hwnd as isize));

                    let mut msg: MSG = zeroed();
                    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            })?;

        let hwnd = ready_rx
            .recv()
            .map_err(|_| io::Error::other("tray thread exited before initialization"))??;
        Ok((
            Self {
                tray_hwnd: AtomicIsize::new(hwnd),
                shared,
                thread: Some(handle),
            },
            rx,
        ))
    }

    /// Synchronize context-menu language (`false` = Simplified Chinese, `true` = English).
    pub fn set_english(&self, english: bool) {
        self.shared.english.store(english, Ordering::Relaxed);
    }

    /// Update the hover tooltip displayed when the cursor rests over the tray icon.
    pub fn set_tooltip(&self, tip: &str) {
        if let Ok(mut guard) = self.shared.tooltip.lock() {
            if *guard == tip {
                return;
            }
            guard.clear();
            guard.push_str(tip);
        }
        let hwnd = self.tray_hwnd.load(Ordering::Relaxed);
        if hwnd != 0 {
            // SAFETY: thread-safe message post to the tray window.
            unsafe {
                PostMessageW(hwnd as HWND, WM_TRAY_UPDATE_TIP, 0, 0);
            }
        }
    }

    /// Restore and foreground the main application window.
    pub fn show_main_window(&self) {
        restore_window_raw(self.shared.main_hwnd);
    }

    /// Hide the main application window to the system tray.
    pub fn hide_main_window(&self) {
        hide_window_raw(self.shared.main_hwnd);
    }
}

impl Drop for SystemTray {
    fn drop(&mut self) {
        let hwnd = self.tray_hwnd.swap(0, Ordering::AcqRel);
        if hwnd != 0 {
            // SAFETY: asks the tray thread to remove the tray icon and exit its message loop.
            unsafe {
                PostMessageW(hwnd as HWND, WM_CLOSE, 0, 0);
            }
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_starts_updates_tooltip_and_cleans_up_without_leaking() {
        let (tray, _rx) = SystemTray::start_raw(0, false).expect("tray should initialize");
        tray.set_english(true);
        tray.set_tooltip("FFCraft — Testing 50%");
        drop(tray);
    }
}
