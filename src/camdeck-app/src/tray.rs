//! Windows notification-area (system tray) icon and background close/startup logic.
//!
//! Pure decisions ([`decide_close`], [`command_from_menu_id`], [`mouse_action`],
//! [`dispatch_command`], [`MenuLabels`]) live at module level without `unsafe`. The thin Win32
//! `Shell_NotifyIconW` / `TrackPopupMenu` glue sits in [`win`] on its own message-loop thread
//! (`camdeck-tray`), so a popup menu never stalls the egui UI thread or the single-instance
//! activation window.

use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use camdeck_core::sync::lock;

use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};

/// Menu item IDs for the Win32 popup menu (non-zero because `TrackPopupMenu` returns 0 on cancel).
pub const MENU_OPEN: u16 = 1001;
pub const MENU_TOGGLE_ALERTS: u16 = 1002;
pub const MENU_QUIT: u16 = 1003;

/// Mouse message constants decoded from the tray callback's `lparam` low word.
pub const MSG_LBUTTONDBLCLK: u32 = 0x0203;
pub const MSG_RBUTTONUP: u32 = 0x0205;
pub const MSG_CONTEXTMENU: u32 = 0x007B;

/// Why the root viewport was asked to close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseRequest {
    /// The user closed the window (caption button, Alt+F4, taskbar close).
    WindowClose,
    /// An explicit quit from the tray menu, the update installer, or `--perf-report`.
    ExplicitQuit,
}

/// What the app should do with a close request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseAction {
    /// Cancel the close and hide the window to the notification area.
    HideToTray,
    /// Allow the window to close and exit the process.
    Quit,
}

/// Pure decision for a root-window close request. Without a tray icon (`tray_available` false,
/// for example when `Shell_NotifyIconW` failed) a hidden window could not be brought back, so
/// the close goes ahead.
pub fn decide_close(
    close_to_tray: bool,
    tray_available: bool,
    request: CloseRequest,
) -> CloseAction {
    match request {
        CloseRequest::ExplicitQuit => CloseAction::Quit,
        CloseRequest::WindowClose if close_to_tray && tray_available => CloseAction::HideToTray,
        CloseRequest::WindowClose => CloseAction::Quit,
    }
}

/// Whether the app starts hidden in the tray: only when asked to (`--minimized`) and a tray icon
/// exists to open it from; otherwise the window starts visible.
pub fn start_hidden(start_minimized: bool, tray_available: bool) -> bool {
    start_minimized && tray_available
}

/// Whether a secondary instance launch should ask the primary instance to show its window.
///
/// Launching with `--minimized` (for example from a duplicate sign-in entry) exits quietly instead
/// of popping up a hidden background instance.
pub fn secondary_should_activate(minimized_arg: bool) -> bool {
    !minimized_arg
}

/// User actions originating from the Windows tray icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayCommand {
    /// Double-click on the tray icon or "Open Peeper" menu item.
    Open,
    /// "Pause all alerts" / "Resume all alerts" menu item.
    ToggleAlerts,
    /// "Quit" menu item.
    Quit,
}

/// Maps a Win32 popup-menu item ID to a [`TrayCommand`].
pub fn command_from_menu_id(id: u16) -> Option<TrayCommand> {
    match id {
        MENU_OPEN => Some(TrayCommand::Open),
        MENU_TOGGLE_ALERTS => Some(TrayCommand::ToggleAlerts),
        MENU_QUIT => Some(TrayCommand::Quit),
        _ => None,
    }
}

/// What a Win32 tray callback mouse message means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayMouseAction {
    /// Open (restore and focus) the Peeper window.
    Open,
    /// Show the context menu at the cursor.
    ShowMenu,
    /// Ignore (hover, button down, etc.).
    Ignore,
}

/// Decodes the mouse message (`lparam` low word) delivered to the tray callback.
pub fn mouse_action(msg: u32) -> TrayMouseAction {
    match msg {
        MSG_LBUTTONDBLCLK => TrayMouseAction::Open,
        MSG_RBUTTONUP | MSG_CONTEXTMENU => TrayMouseAction::ShowMenu,
        _ => TrayMouseAction::Ignore,
    }
}

/// Labels rendered in the tray context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuLabels {
    pub open: String,
    pub toggle_alerts: String,
    pub quit: String,
}

impl MenuLabels {
    /// Builds menu labels in the active UI language for the current alert switch state.
    pub fn current(alerts_enabled: bool) -> Self {
        Self {
            open: i18n::t(Key::TrayOpen).to_owned(),
            toggle_alerts: i18n::t(if alerts_enabled {
                Key::TrayPauseAlerts
            } else {
                Key::TrayResumeAlerts
            })
            .to_owned(),
            quit: i18n::t(Key::TrayQuit).to_owned(),
        }
    }
}

/// Outcome of dispatching a [`TrayCommand`] in pure logic.
#[derive(Debug)]
pub enum TrayOutcome {
    /// Dispatch a normal app reducer message.
    AppMsg(Box<Msg>),
    /// Quit Peeper unconditionally (bypasses close-to-tray).
    Quit,
}

/// Pure dispatch for a [`TrayCommand`] given the current [`AppState`].
pub fn dispatch_command(state: &AppState, cmd: TrayCommand) -> TrayOutcome {
    match cmd {
        TrayCommand::Open => TrayOutcome::AppMsg(Box::new(Msg::ShellActivate)),
        TrayCommand::ToggleAlerts => {
            let mut cfg = state.settings.notifications.clone();
            cfg.enabled = !cfg.enabled;
            TrayOutcome::AppMsg(Box::new(Msg::SetNotificationConfig(cfg)))
        }
        TrayCommand::Quit => TrayOutcome::Quit,
    }
}

/// Live handle to the Windows notification-area icon.
///
/// Dropping it removes the icon (`NIM_DELETE`), destroys its hidden window, and joins the
/// message-loop thread.
pub struct TrayIcon {
    inner: win::TrayHandle,
    labels: Arc<Mutex<MenuLabels>>,
}

impl TrayIcon {
    /// Creates the tray icon on its own message-loop thread.
    ///
    /// `wake` is called after each [`TrayCommand`] is queued so the UI thread wakes and processes
    /// it even while the window is hidden.
    pub fn spawn(alerts_enabled: bool, wake: Box<dyn Fn() + Send>) -> Result<TrayIcon, String> {
        let labels = Arc::new(Mutex::new(MenuLabels::current(alerts_enabled)));
        let inner = win::TrayHandle::start(Arc::clone(&labels), wake)?;
        Ok(TrayIcon { inner, labels })
    }

    /// Pending commands triggered from the tray icon or its context menu.
    pub fn commands(&self) -> &Receiver<TrayCommand> {
        self.inner.commands()
    }

    /// Refreshes the menu labels (language or alerts paused/resumed state).
    pub fn set_labels(&self, labels: MenuLabels) {
        let mut slot = lock(&self.labels);
        if *slot != labels {
            *slot = labels;
        }
    }
}

/// Marks a freshly created, still-hidden window as minimised (`WS_MINIMIZE`) so eframe skips the
/// initial paint and `window.set_visible(true)` when Peeper starts with `--minimized`.
pub fn minimize_hidden_window(window: &impl raw_window_handle::HasWindowHandle) {
    win::minimize_hidden_window(window);
}

#[allow(unsafe_code)]
mod win {
    use std::cell::RefCell;
    use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
    use std::sync::{Arc, Mutex};
    use std::thread::{self, JoinHandle};

    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use tracing::warn;
    use windows::Win32::Foundation::{
        GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
        DispatchMessageW, GWL_STYLE, GetCursorPos, GetMessageW, GetSystemMetrics, GetWindowLongW,
        HICON, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, LoadIconW, LoadImageW, MF_SEPARATOR,
        MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
        SM_CXSMICON, SM_CYSMICON, SetForegroundWindow, SetMenuDefaultItem, SetWindowLongW,
        TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage,
        UnregisterClassW, WM_APP, WM_CLOSE, WM_DESTROY, WM_NULL, WNDCLASSW, WS_EX_TOOLWINDOW,
        WS_MINIMIZE, WS_OVERLAPPED,
    };
    use windows::core::PCWSTR;

    use camdeck_core::sync::lock;

    use super::{
        MENU_OPEN, MENU_QUIT, MENU_TOGGLE_ALERTS, MenuLabels, TrayCommand, TrayMouseAction,
        command_from_menu_id, mouse_action,
    };
    use crate::brand::APP_NAME;

    /// Custom message posted by the shell when the user interacts with our tray icon.
    const WM_APP_TRAY: u32 = WM_APP + 10;
    /// Fixed tray icon ID within our hidden window.
    const ICON_ID: u32 = 1;
    /// Resource ID embedded by `build.rs` (`1 ICON ".../peeper.ico"`).
    const ICON_RESOURCE_ID: usize = 1;

    type WakeFn = Box<dyn Fn() + Send>;
    type ReadyResult = Result<(isize, isize), String>;

    struct ThreadState {
        cmd_tx: Sender<TrayCommand>,
        wake: WakeFn,
        labels: Arc<Mutex<MenuLabels>>,
        taskbar_created: u32,
        icon: Option<(HICON, bool)>,
    }

    thread_local! {
        // Set only on the dedicated tray thread while its message loop runs.
        static STATE: RefCell<Option<ThreadState>> = const { RefCell::new(None) };
    }

    pub(super) struct TrayHandle {
        hwnd: isize,
        hinstance: isize,
        class_name: Vec<u16>,
        thread: Option<JoinHandle<()>>,
        cmd_rx: Receiver<TrayCommand>,
    }

    impl TrayHandle {
        pub(super) fn start(
            labels: Arc<Mutex<MenuLabels>>,
            wake: WakeFn,
        ) -> Result<TrayHandle, String> {
            let class_name = wide_null(&format!("PeeperTray-{}", uuid::Uuid::new_v4().simple()));
            let (cmd_tx, cmd_rx) = mpsc::channel::<TrayCommand>();
            let (ready_tx, ready_rx) = mpsc::sync_channel::<ReadyResult>(1);

            let thread_class = class_name.clone();
            let thread = thread::Builder::new()
                .name("camdeck-tray".to_owned())
                .spawn(move || tray_thread(&thread_class, cmd_tx, wake, labels, &ready_tx))
                .map_err(|e| format!("could not start tray thread: {e}"))?;

            match ready_rx.recv() {
                Ok(Ok((hwnd, hinstance))) => Ok(TrayHandle {
                    hwnd,
                    hinstance,
                    class_name,
                    thread: Some(thread),
                    cmd_rx,
                }),
                Ok(Err(reason)) => {
                    let _ = thread.join();
                    Err(reason)
                }
                Err(_) => {
                    let _ = thread.join();
                    Err("tray thread ended without a result".to_owned())
                }
            }
        }

        pub(super) fn commands(&self) -> &Receiver<TrayCommand> {
            &self.cmd_rx
        }
    }

    impl Drop for TrayHandle {
        fn drop(&mut self) {
            if self.hwnd != 0 {
                // SAFETY: `hwnd` was created by our tray thread, which is still pumping messages.
                // `WM_CLOSE` causes `DefWindowProcW` to destroy the window, which removes the tray
                // icon in `WM_DESTROY` and exits the loop via `PostQuitMessage`.
                let posted = unsafe {
                    PostMessageW(
                        Some(HWND(self.hwnd as *mut _)),
                        WM_CLOSE,
                        WPARAM(0),
                        LPARAM(0),
                    )
                };
                if let Err(err) = posted {
                    warn!("could not ask tray window to close: {err}");
                }
            }
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
            if self.hwnd != 0 {
                // SAFETY: the window of this class was destroyed before the thread joined, and
                // `hinstance` is the instance it was registered with.
                let _ = unsafe {
                    UnregisterClassW(
                        PCWSTR::from_raw(self.class_name.as_ptr()),
                        Some(HINSTANCE(self.hinstance as *mut _)),
                    )
                };
            }
        }
    }

    pub(super) fn minimize_hidden_window(window: &impl HasWindowHandle) {
        let Ok(handle) = window.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(win32) = handle.as_raw() else {
            return;
        };
        let hwnd = HWND(win32.hwnd.get() as *mut _);
        // SAFETY: `hwnd` is the root winit window created just before `run_native`'s creator
        // closure runs, still hidden (no `WS_VISIBLE`). Adding `WS_MINIMIZE` causes `IsIconic`
        // to return true without showing the window or taskbar button.
        unsafe {
            let style = GetWindowLongW(hwnd, GWL_STYLE);
            let _ = SetWindowLongW(hwnd, GWL_STYLE, style | (WS_MINIMIZE.0 as i32));
        }
    }

    fn wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn load_tray_icon(hinstance: HINSTANCE) -> Option<(HICON, bool)> {
        // SAFETY: `GetSystemMetrics` has no preconditions.
        let cx = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
        // SAFETY: `GetSystemMetrics` has no preconditions.
        let cy = unsafe { GetSystemMetrics(SM_CYSMICON) }.max(16);
        // SAFETY: `ICON_RESOURCE_ID` is a standard Win32 integer resource identifier (`MAKEINTRESOURCEW(1)`).
        if let Ok(handle) = unsafe {
            LoadImageW(
                Some(hinstance),
                PCWSTR::from_raw(ICON_RESOURCE_ID as *const u16),
                IMAGE_ICON,
                cx,
                cy,
                LR_DEFAULTCOLOR,
            )
        } && !handle.is_invalid()
        {
            return Some((HICON(handle.0), true));
        }
        // Fallback when running under a test binary that did not embed resource #1.
        // SAFETY: `IDI_APPLICATION` is a built-in shared system icon identifier.
        unsafe { LoadIconW(None, IDI_APPLICATION) }
            .ok()
            .map(|h| (h, false))
    }

    fn make_nid(hwnd: HWND, icon: Option<HICON>) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: ICON_ID,
            uFlags: NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_APP_TRAY,
            ..Default::default()
        };
        if let Some(hicon) = icon {
            nid.uFlags |= NIF_ICON;
            nid.hIcon = hicon;
        }
        for (dst, src) in nid.szTip.iter_mut().zip(APP_NAME.encode_utf16()) {
            *dst = src;
        }
        nid
    }

    fn add_icon(hwnd: HWND, icon: Option<HICON>) -> bool {
        let nid = make_nid(hwnd, icon);
        // SAFETY: `nid` has a valid `cbSize`, valid `hwnd` owned by this thread, and NUL-terminated `szTip`.
        unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool()
    }

    fn remove_icon(hwnd: HWND) {
        let nid = make_nid(hwnd, None);
        // SAFETY: `nid` identifies the icon added for `hwnd` with `ICON_ID`.
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
    }

    fn send_cmd(cmd: TrayCommand) {
        STATE.with(|cell| {
            let borrow = cell.borrow();
            let Some(st) = borrow.as_ref() else {
                return;
            };
            if st.cmd_tx.send(cmd).is_ok() {
                (st.wake)();
            }
        });
    }

    fn show_context_menu(hwnd: HWND) {
        let labels = STATE.with(|cell| cell.borrow().as_ref().map(|st| lock(&st.labels).clone()));
        let Some(labels) = labels else {
            return;
        };

        // SAFETY: `CreatePopupMenu` has no preconditions; the returned menu is destroyed below.
        let Ok(hmenu) = (unsafe { CreatePopupMenu() }) else {
            return;
        };

        let open_w = wide_null(&labels.open);
        let alerts_w = wide_null(&labels.toggle_alerts);
        let quit_w = wide_null(&labels.quit);

        // SAFETY: `hmenu` is a valid menu handle and every label buffer is NUL-terminated UTF-16.
        unsafe {
            let _ = AppendMenuW(
                hmenu,
                MF_STRING,
                MENU_OPEN as usize,
                PCWSTR::from_raw(open_w.as_ptr()),
            );
            let _ = SetMenuDefaultItem(hmenu, u32::from(MENU_OPEN), 0);
            let _ = AppendMenuW(
                hmenu,
                MF_STRING,
                MENU_TOGGLE_ALERTS as usize,
                PCWSTR::from_raw(alerts_w.as_ptr()),
            );
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(
                hmenu,
                MF_STRING,
                MENU_QUIT as usize,
                PCWSTR::from_raw(quit_w.as_ptr()),
            );
        }

        let mut pt = POINT::default();
        // SAFETY: `pt` is a valid writable `POINT`.
        let _ = unsafe { GetCursorPos(&mut pt) };
        // KB135788: make the hidden window foreground before `TrackPopupMenu` and post `WM_NULL`
        // afterwards so clicking outside dismisses the popup menu immediately.
        // SAFETY: `hwnd` is our thread's hidden window and `hmenu` is valid.
        let chosen = unsafe {
            let _ = SetForegroundWindow(hwnd);
            let ret = TrackPopupMenu(
                hmenu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                pt.x,
                pt.y,
                None,
                hwnd,
                None,
            );
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(hmenu);
            ret.0
        };

        if chosen > 0
            && let Ok(id) = u16::try_from(chosen)
            && let Some(cmd) = command_from_menu_id(id)
        {
            send_cmd(cmd);
        }
    }

    fn tray_thread(
        class_name: &[u16],
        cmd_tx: Sender<TrayCommand>,
        wake: WakeFn,
        labels: Arc<Mutex<MenuLabels>>,
        ready_tx: &SyncSender<ReadyResult>,
    ) {
        // SAFETY: a null module name asks for the handle of the current executable.
        let hinstance: HINSTANCE = match unsafe { GetModuleHandleW(PCWSTR::null()) } {
            Ok(module) => module.into(),
            Err(err) => {
                let _ = ready_tx.send(Err(format!("GetModuleHandleW failed: {err}")));
                return;
            }
        };

        let taskbar_msg_name = wide_null("TaskbarCreated");
        // SAFETY: `taskbar_msg_name` is a valid NUL-terminated UTF-16 string.
        let taskbar_created =
            unsafe { RegisterWindowMessageW(PCWSTR::from_raw(taskbar_msg_name.as_ptr())) };
        let icon = load_tray_icon(hinstance);

        STATE.with(|cell| {
            *cell.borrow_mut() = Some(ThreadState {
                cmd_tx,
                wake,
                labels,
                taskbar_created,
                icon,
            });
        });

        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinstance,
            lpszClassName: PCWSTR::from_raw(class_name.as_ptr()),
            ..Default::default()
        };
        // SAFETY: `class` is fully initialised and `class_name` outlives the call.
        if unsafe { RegisterClassW(&class) } == 0 {
            clear_thread_state();
            let _ = ready_tx.send(Err("RegisterClassW failed for tray window".to_owned()));
            return;
        }

        // Top-level (not `HWND_MESSAGE`) so Windows delivers the `TaskbarCreated` broadcast if
        // Explorer restarts; no `WS_VISIBLE` and `WS_EX_TOOLWINDOW` keep it invisible.
        // SAFETY: `class_name` is registered with `hinstance` and outlives the call.
        let created = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                PCWSTR::from_raw(class_name.as_ptr()),
                PCWSTR::null(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(hinstance),
                None,
            )
        };
        let hwnd = match created {
            Ok(hwnd) => hwnd,
            Err(err) => {
                // SAFETY: the class was registered above with no live windows.
                let _ = unsafe {
                    UnregisterClassW(PCWSTR::from_raw(class_name.as_ptr()), Some(hinstance))
                };
                clear_thread_state();
                let _ = ready_tx.send(Err(format!("CreateWindowExW failed: {err}")));
                return;
            }
        };

        let hicon = icon.map(|(h, _)| h);
        if !add_icon(hwnd, hicon) {
            // SAFETY: reads the thread's last Win32 error immediately after `Shell_NotifyIconW`.
            let err = unsafe { GetLastError() };
            warn!(
                ?err,
                has_icon = hicon.is_some(),
                "Shell_NotifyIconW(NIM_ADD) returned false"
            );
        }

        if ready_tx
            .send(Ok((hwnd.0 as isize, hinstance.0 as isize)))
            .is_err()
        {
            // SAFETY: `hwnd` was created on this thread.
            let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }

        let mut msg = MSG::default();
        loop {
            // SAFETY: `msg` is a valid writable `MSG` struct; null filter pumps all thread messages.
            let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
            if got.0 <= 0 {
                break;
            }
            // SAFETY: `msg` was just populated by `GetMessageW`.
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        clear_thread_state();
    }

    fn clear_thread_state() {
        STATE.with(|cell| {
            if let Some(st) = cell.borrow_mut().take()
                && let Some((hicon, owned)) = st.icon
                && owned
            {
                // SAFETY: `hicon` was loaded exclusively by `LoadImageW` without `LR_SHARED`.
                let _ = unsafe { DestroyIcon(hicon) };
            }
        });
    }

    unsafe extern "system" fn wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_APP_TRAY {
            let mouse_msg = (lparam.0 & 0xFFFF) as u32;
            match mouse_action(mouse_msg) {
                TrayMouseAction::Open => send_cmd(TrayCommand::Open),
                TrayMouseAction::ShowMenu => show_context_menu(hwnd),
                TrayMouseAction::Ignore => {}
            }
            return LRESULT(0);
        }
        if msg == WM_DESTROY {
            remove_icon(hwnd);
            // SAFETY: plain Win32 call on the tray thread.
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        let readd = STATE.with(|cell| {
            cell.borrow().as_ref().and_then(|st| {
                (st.taskbar_created != 0 && msg == st.taskbar_created)
                    .then(|| st.icon.map(|(h, _)| h))
            })
        });
        if let Some(hicon) = readd {
            let _ = add_icon(hwnd, hicon);
            return LRESULT(0);
        }
        // SAFETY: forwards the exact arguments received.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use camdeck_config::model::{Config, Layout};
    use camdeck_config::paths::DataDir;

    use super::*;
    use crate::i18n::{self, Lang};

    fn test_state(alerts_enabled: bool) -> AppState {
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let mut cfg = Config::default();
        cfg.notifications.enabled = alerts_enabled;
        AppState::new(&dir, &cfg, Layout::default())
    }

    #[test]
    fn close_request_decision_covers_all_setting_and_kind_combinations() {
        use CloseAction::{HideToTray, Quit};
        use CloseRequest::{ExplicitQuit, WindowClose};
        for (to_tray, tray, req, want) in [
            (false, true, WindowClose, Quit),
            (true, true, WindowClose, HideToTray),
            (false, true, ExplicitQuit, Quit),
            (true, true, ExplicitQuit, Quit),
            // Regression: without a tray icon the window was hidden with no way back.
            (true, false, WindowClose, Quit),
            (false, false, WindowClose, Quit),
            (true, false, ExplicitQuit, Quit),
        ] {
            assert_eq!(
                decide_close(to_tray, tray, req),
                want,
                "{to_tray} {tray} {req:?}"
            );
        }
    }

    #[test]
    fn the_app_starts_hidden_only_with_a_tray_icon_to_open_it_from() {
        assert!(start_hidden(true, true));
        assert!(!start_hidden(true, false), "no tray: start visible");
        assert!(!start_hidden(false, true));
        assert!(!start_hidden(false, false));
    }

    #[test]
    fn secondary_launch_activates_only_without_minimized_flag() {
        assert!(secondary_should_activate(false));
        assert!(!secondary_should_activate(true));
    }

    #[test]
    fn menu_ids_map_to_tray_commands() {
        assert_eq!(command_from_menu_id(MENU_OPEN), Some(TrayCommand::Open));
        assert_eq!(
            command_from_menu_id(MENU_TOGGLE_ALERTS),
            Some(TrayCommand::ToggleAlerts)
        );
        assert_eq!(command_from_menu_id(MENU_QUIT), Some(TrayCommand::Quit));
        assert_eq!(command_from_menu_id(0), None);
        assert_eq!(command_from_menu_id(9999), None);
    }

    #[test]
    fn mouse_messages_decode_double_click_and_context_menu() {
        assert_eq!(mouse_action(MSG_LBUTTONDBLCLK), TrayMouseAction::Open);
        assert_eq!(mouse_action(MSG_RBUTTONUP), TrayMouseAction::ShowMenu);
        assert_eq!(mouse_action(MSG_CONTEXTMENU), TrayMouseAction::ShowMenu);
        assert_eq!(mouse_action(0x0200), TrayMouseAction::Ignore); // WM_MOUSEMOVE
        assert_eq!(mouse_action(0x0201), TrayMouseAction::Ignore); // WM_LBUTTONDOWN
    }

    #[test]
    fn tray_command_dispatch_maps_open_toggle_alerts_and_quit() {
        let st_on = test_state(true);
        assert!(matches!(
            dispatch_command(&st_on, TrayCommand::Open),
            TrayOutcome::AppMsg(msg) if matches!(*msg, Msg::ShellActivate)
        ));
        match dispatch_command(&st_on, TrayCommand::ToggleAlerts) {
            TrayOutcome::AppMsg(msg) => match *msg {
                Msg::SetNotificationConfig(cfg) => {
                    assert!(!cfg.enabled, "toggles enabled from true to false");
                }
                other => panic!("unexpected msg: {other:?}"),
            },
            other => panic!("unexpected outcome: {other:?}"),
        }
        assert!(matches!(
            dispatch_command(&st_on, TrayCommand::Quit),
            TrayOutcome::Quit
        ));

        let st_off = test_state(false);
        match dispatch_command(&st_off, TrayCommand::ToggleAlerts) {
            TrayOutcome::AppMsg(msg) => match *msg {
                Msg::SetNotificationConfig(cfg) => {
                    assert!(cfg.enabled, "toggles enabled from false to true");
                }
                other => panic!("unexpected msg: {other:?}"),
            },
            other => panic!("unexpected outcome: {other:?}"),
        }
    }

    #[test]
    fn menu_labels_follow_alert_state_and_language() {
        i18n::set_lang(Lang::En);
        let en_on = MenuLabels::current(true);
        assert_eq!(en_on.open, "Open Peeper");
        assert_eq!(en_on.toggle_alerts, "Pause all alerts");
        assert_eq!(en_on.quit, "Quit");

        let en_off = MenuLabels::current(false);
        assert_eq!(en_off.toggle_alerts, "Resume all alerts");

        i18n::set_lang(Lang::Vi);
        let vi_on = MenuLabels::current(true);
        assert_eq!(vi_on.open, "Mở Peeper");
        assert_ne!(vi_on.toggle_alerts, en_on.toggle_alerts);
        let vi_off = MenuLabels::current(false);
        assert_ne!(vi_on.toggle_alerts, vi_off.toggle_alerts);
    }
}
