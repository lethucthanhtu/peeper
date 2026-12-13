//! Windows notification-area (system tray) icon and background close/startup logic.
//!
//! Pure decisions ([`decide_close`], [`command_from_menu_id`], [`mouse_action`],
//! [`plan_command`], [`MenuLabels`], [`menu_entries`]) live at module level without `unsafe`.
//! The thin Win32 `Shell_NotifyIconW` / `TrackPopupMenu` glue sits in [`win`] on its own
//! message-loop thread (`camdeck-tray`), so a popup menu never stalls the egui UI thread or the
//! single-instance activation window.

use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use camdeck_core::ids::DeviceId;
use camdeck_core::sync::lock;
use camdeck_media::session::StateKind;

use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};

/// Menu item IDs for the Win32 popup menu (non-zero because `TrackPopupMenu` returns 0 on cancel).
pub const MENU_OPEN: u16 = 1001;
pub const MENU_TOGGLE_ALERTS: u16 = 1002;
pub const MENU_QUIT: u16 = 1003;
pub const MENU_SNAPSHOT_ALL: u16 = 1004;
pub const MENU_OPEN_SETTINGS: u16 = 1005;
/// The greyed status line. It never reports a command.
pub const MENU_STATUS: u16 = 1006;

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
    /// "Notifications: On" / "Notifications: Off" menu item.
    ToggleAlerts,
    /// "Snapshot all cameras" menu item.
    SnapshotAll,
    /// "Open settings" menu item.
    OpenSettings,
    /// "Quit" menu item.
    Quit,
}

/// Maps a Win32 popup-menu item ID to a [`TrayCommand`].
pub fn command_from_menu_id(id: u16) -> Option<TrayCommand> {
    match id {
        MENU_OPEN => Some(TrayCommand::Open),
        MENU_TOGGLE_ALERTS => Some(TrayCommand::ToggleAlerts),
        MENU_SNAPSHOT_ALL => Some(TrayCommand::SnapshotAll),
        MENU_OPEN_SETTINGS => Some(TrayCommand::OpenSettings),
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
    /// The greyed status line ("3 cameras, 2 live"). `None` leaves it out.
    pub status: Option<String>,
    pub open: String,
    /// "Notifications: On" or "Notifications: Off": the state the toasts are in now.
    pub toggle_alerts: String,
    pub snapshot_all: String,
    pub open_settings: String,
    pub quit: String,
    /// "Snapshot all cameras" can run: at least one camera is live.
    pub can_snapshot: bool,
}

impl MenuLabels {
    /// Builds menu labels in the active UI language for the current alert switch state, without
    /// a status line. Use [`MenuLabels::for_state`] when the application state is at hand.
    pub fn current(alerts_enabled: bool) -> Self {
        Self {
            status: None,
            open: i18n::t(Key::TrayOpen).to_owned(),
            toggle_alerts: i18n::t(if alerts_enabled {
                Key::TrayAlertsOn
            } else {
                Key::TrayAlertsOff
            })
            .to_owned(),
            snapshot_all: i18n::t(Key::TraySnapshotAll).to_owned(),
            open_settings: i18n::t(Key::TrayOpenSettings).to_owned(),
            quit: i18n::t(Key::TrayQuit).to_owned(),
            can_snapshot: true,
        }
    }

    /// Builds the menu labels for the application as it is now: the status line counts the
    /// cameras and the live ones, and "Snapshot all" is greyed out when none is live.
    pub fn for_state(state: &AppState) -> Self {
        let live = live_cameras(state).len();
        Self {
            status: Some(i18n::tray_status(state.cameras.len(), live)),
            can_snapshot: live > 0,
            ..Self::current(state.settings.notifications.enabled)
        }
    }
}

/// The cameras whose picture is live now, in list order.
fn live_cameras(state: &AppState) -> Vec<DeviceId> {
    state
        .cameras
        .iter()
        .filter(|c| {
            state
                .tiles
                .get(&c.id)
                .is_some_and(|v| v.state == StateKind::Live)
        })
        .map(|c| c.id.clone())
        .collect()
}

/// One line of the tray context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    /// A text item. A greyed one cannot be chosen. The default one is drawn bold and is what a
    /// double-click does.
    Item {
        id: u16,
        label: String,
        enabled: bool,
        default: bool,
    },
    Separator,
}

/// The menu to show, top to bottom: the status line, then the actions, then Quit. Pure, so the
/// layout is tested without a Win32 menu.
pub fn menu_entries(labels: &MenuLabels) -> Vec<MenuEntry> {
    let item = |id: u16, label: &str, enabled: bool, default: bool| MenuEntry::Item {
        id,
        label: label.to_owned(),
        enabled,
        default,
    };
    let mut entries = Vec::new();
    if let Some(status) = &labels.status {
        entries.push(item(MENU_STATUS, status, false, false));
        entries.push(MenuEntry::Separator);
    }
    entries.push(item(MENU_OPEN, &labels.open, true, true));
    entries.push(item(
        MENU_SNAPSHOT_ALL,
        &labels.snapshot_all,
        labels.can_snapshot,
        false,
    ));
    entries.push(item(MENU_OPEN_SETTINGS, &labels.open_settings, true, false));
    entries.push(item(MENU_TOGGLE_ALERTS, &labels.toggle_alerts, true, false));
    entries.push(MenuEntry::Separator);
    entries.push(item(MENU_QUIT, &labels.quit, true, false));
    entries
}

/// What the app does with one [`TrayCommand`].
#[derive(Debug, Default)]
pub struct TrayPlan {
    /// Messages for the reducer, in order.
    pub msgs: Vec<Msg>,
    /// Quit Peeper unconditionally (bypasses close-to-tray).
    pub quit: bool,
}

/// Pure plan for a [`TrayCommand`] given the current [`AppState`].
///
/// "Open settings" first brings the window back (it may be hidden in the tray) and then opens the
/// page; when a dialog is already open it only brings the window back, so the dialog and what
/// was typed in it stay. "Snapshot all" takes one snapshot per live camera; while the window is
/// `hidden` they go as one batch that ends with a Windows toast, since no in-app toast shows.
pub fn plan_command(state: &AppState, cmd: TrayCommand, hidden: bool) -> TrayPlan {
    let msgs = match cmd {
        TrayCommand::Open => vec![Msg::ShellActivate],
        TrayCommand::ToggleAlerts => {
            let mut cfg = state.settings.notifications.clone();
            cfg.enabled = !cfg.enabled;
            vec![Msg::SetNotificationConfig(cfg)]
        }
        TrayCommand::SnapshotAll => {
            let live = live_cameras(state);
            if live.is_empty() {
                Vec::new()
            } else if hidden {
                vec![Msg::SnapshotBatch(live)]
            } else {
                live.into_iter().map(Msg::Snapshot).collect()
            }
        }
        TrayCommand::OpenSettings if state.dialogs.open.is_some() => vec![Msg::ShellActivate],
        TrayCommand::OpenSettings => vec![Msg::ShellActivate, Msg::OpenSettings],
        TrayCommand::Quit => {
            return TrayPlan {
                msgs: Vec::new(),
                quit: true,
            };
        }
    };
    TrayPlan { msgs, quit: false }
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
        HICON, HMENU, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, LoadIconW, LoadImageW,
        MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
        RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON, SetForegroundWindow, SetMenuDefaultItem,
        SetWindowLongW, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
        TranslateMessage, UnregisterClassW, WM_APP, WM_CLOSE, WM_DESTROY, WM_NULL, WNDCLASSW,
        WS_EX_TOOLWINDOW, WS_MINIMIZE, WS_OVERLAPPED,
    };
    use windows::core::PCWSTR;

    use camdeck_core::sync::lock;

    use super::{
        MenuEntry, MenuLabels, TrayCommand, TrayMouseAction, command_from_menu_id, menu_entries,
        mouse_action,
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

    /// Adds one [`MenuEntry`] to the popup menu.
    fn append_entry(hmenu: HMENU, entry: &MenuEntry) {
        match entry {
            MenuEntry::Separator => {
                // SAFETY: `hmenu` is a valid menu handle; a separator takes no text.
                let _ = unsafe { AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null()) };
            }
            MenuEntry::Item {
                id,
                label,
                enabled,
                default,
            } => {
                let text = wide_null(label);
                let flags = if *enabled {
                    MF_STRING
                } else {
                    MF_STRING | MF_GRAYED
                };
                // SAFETY: `hmenu` is a valid menu handle and `text` is NUL-terminated UTF-16 that
                // outlives the call (the menu copies it).
                unsafe {
                    let _ = AppendMenuW(
                        hmenu,
                        flags,
                        usize::from(*id),
                        PCWSTR::from_raw(text.as_ptr()),
                    );
                    if *default {
                        let _ = SetMenuDefaultItem(hmenu, u32::from(*id), 0);
                    }
                }
            }
        }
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

        for entry in menu_entries(&labels) {
            append_entry(hmenu, &entry);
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

    use camdeck_core::caps::StreamId;
    use camdeck_media::path::TileView;
    use camdeck_media::session::StateKind::{Live, Opening, Reconnecting};

    use super::*;
    use crate::i18n::{self, Lang};
    use crate::ui::shell::tests::state_with;

    /// A state with one camera per entry, each with a tile in that state. Returns the camera ids.
    fn state_with_cameras(kinds: &[StateKind]) -> (AppState, Vec<DeviceId>) {
        let ids: Vec<DeviceId> = (0..kinds.len())
            .map(|i| DeviceId::lan(&format!("cam-{i}")))
            .collect();
        let cams: Vec<(&DeviceId, &str)> = ids.iter().map(|id| (id, "Camera")).collect();
        let mut st = state_with(&cams, false);
        for (id, kind) in ids.iter().zip(kinds) {
            st.tiles.insert(
                id.clone(),
                TileView {
                    state: *kind,
                    path: None,
                    decoder: None,
                    hint: None,
                    stream: StreamId::Main,
                    retry: None,
                },
            );
        }
        (st, ids)
    }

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
        assert_eq!(
            command_from_menu_id(MENU_SNAPSHOT_ALL),
            Some(TrayCommand::SnapshotAll)
        );
        assert_eq!(
            command_from_menu_id(MENU_OPEN_SETTINGS),
            Some(TrayCommand::OpenSettings)
        );
        assert_eq!(command_from_menu_id(MENU_QUIT), Some(TrayCommand::Quit));
        assert_eq!(command_from_menu_id(0), None);
        assert_eq!(command_from_menu_id(9999), None);
        assert_eq!(
            command_from_menu_id(MENU_STATUS),
            None,
            "the status line is not a command"
        );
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
    fn tray_command_plan_maps_open_toggle_alerts_and_quit() {
        let st_on = test_state(true);
        let plan = plan_command(&st_on, TrayCommand::Open, false);
        assert!(matches!(plan.msgs.as_slice(), [Msg::ShellActivate]));
        assert!(!plan.quit);

        let plan = plan_command(&st_on, TrayCommand::ToggleAlerts, false);
        match plan.msgs.as_slice() {
            [Msg::SetNotificationConfig(cfg)] => {
                assert!(!cfg.enabled, "toggles enabled from true to false");
            }
            other => panic!("unexpected msgs: {other:?}"),
        }

        let plan = plan_command(&st_on, TrayCommand::Quit, false);
        assert!(plan.quit && plan.msgs.is_empty());

        match plan_command(&test_state(false), TrayCommand::ToggleAlerts, false)
            .msgs
            .as_slice()
        {
            [Msg::SetNotificationConfig(cfg)] => {
                assert!(cfg.enabled, "toggles enabled from false to true");
            }
            other => panic!("unexpected msgs: {other:?}"),
        }
    }

    #[test]
    fn open_settings_brings_the_window_back_before_opening_the_page() {
        let plan = plan_command(&test_state(true), TrayCommand::OpenSettings, false);
        assert!(
            matches!(
                plan.msgs.as_slice(),
                [Msg::ShellActivate, Msg::OpenSettings]
            ),
            "{:?}",
            plan.msgs
        );
    }

    #[test]
    fn snapshot_all_takes_one_snapshot_per_live_camera_and_skips_the_rest() {
        let (st, live) = state_with_cameras(&[Live, Opening, Live, Reconnecting]);
        let plan = plan_command(&st, TrayCommand::SnapshotAll, false);
        let got: Vec<&DeviceId> = plan
            .msgs
            .iter()
            .map(|m| match m {
                Msg::Snapshot(id) => id,
                other => panic!("unexpected msg: {other:?}"),
            })
            .collect();
        assert_eq!(got, [&live[0], &live[2]]);
        assert!(!plan.quit);

        let (st, _) = state_with_cameras(&[Opening]);
        assert!(
            plan_command(&st, TrayCommand::SnapshotAll, false)
                .msgs
                .is_empty()
        );
    }

    #[test]
    fn snapshot_all_while_hidden_goes_as_one_batch_of_the_live_cameras() {
        let (st, live) = state_with_cameras(&[Live, Opening, Live]);
        let plan = plan_command(&st, TrayCommand::SnapshotAll, true);
        match plan.msgs.as_slice() {
            [Msg::SnapshotBatch(ids)] => {
                assert_eq!(ids.as_slice(), [live[0].clone(), live[2].clone()])
            }
            other => panic!("unexpected msgs: {other:?}"),
        }
        let (st, _) = state_with_cameras(&[Opening]);
        assert!(
            plan_command(&st, TrayCommand::SnapshotAll, true)
                .msgs
                .is_empty()
        );
    }

    #[test]
    fn open_settings_keeps_a_dialog_that_is_already_open() {
        let mut st = test_state(true);
        st.dialogs.open = Some(crate::state::Dialog::About);
        let plan = plan_command(&st, TrayCommand::OpenSettings, false);
        assert!(
            matches!(plan.msgs.as_slice(), [Msg::ShellActivate]),
            "{:?}",
            plan.msgs
        );
    }

    // ---- the menu model ----

    fn items(entries: &[MenuEntry]) -> Vec<(u16, &str, bool, bool)> {
        entries
            .iter()
            .filter_map(|e| match e {
                MenuEntry::Item {
                    id,
                    label,
                    enabled,
                    default,
                } => Some((*id, label.as_str(), *enabled, *default)),
                MenuEntry::Separator => None,
            })
            .collect()
    }

    #[test]
    fn the_menu_starts_with_a_greyed_status_line_then_the_actions_then_quit() {
        i18n::set_lang(Lang::En);
        let (st, _) = state_with_cameras(&[Live, Opening, Live]);
        let entries = menu_entries(&MenuLabels::for_state(&st));
        assert_eq!(
            items(&entries),
            [
                (MENU_STATUS, "3 cameras, 2 live", false, false),
                (MENU_OPEN, "Open Peeper", true, true),
                (MENU_SNAPSHOT_ALL, "Snapshot all cameras", true, false),
                (MENU_OPEN_SETTINGS, "Open settings", true, false),
                (MENU_TOGGLE_ALERTS, "Notifications: On", true, false),
                (MENU_QUIT, "Quit", true, false),
            ]
        );
        assert_eq!(entries[1], MenuEntry::Separator, "a line under the status");
        assert_eq!(
            entries[entries.len() - 2],
            MenuEntry::Separator,
            "a line above Quit"
        );
    }

    #[test]
    fn snapshot_all_is_greyed_out_when_no_camera_is_live() {
        i18n::set_lang(Lang::En);
        let (st, _) = state_with_cameras(&[Opening]);
        let labels = MenuLabels::for_state(&st);
        assert_eq!(labels.status.as_deref(), Some("1 camera, 0 live"));
        let entries = menu_entries(&labels);
        let snap = items(&entries)
            .into_iter()
            .find(|i| i.0 == MENU_SNAPSHOT_ALL)
            .expect("the item is still listed");
        assert!(!snap.2, "greyed out, not hidden");

        let none = MenuLabels::for_state(&test_state(true));
        assert_eq!(none.status.as_deref(), Some("No cameras"));
        assert!(!none.can_snapshot);
    }

    #[test]
    fn a_menu_without_a_status_has_no_status_line() {
        let entries = menu_entries(&MenuLabels::current(true));
        assert!(items(&entries).iter().all(|i| i.0 != MENU_STATUS));
        assert_eq!(
            entries
                .first()
                .map(|e| matches!(e, MenuEntry::Item { id, .. } if *id == MENU_OPEN)),
            Some(true)
        );
    }

    #[test]
    fn only_the_open_item_is_the_default_and_every_item_has_its_own_id() {
        let entries = menu_entries(&MenuLabels::for_state(&test_state(true)));
        let list = items(&entries);
        let defaults: Vec<u16> = list.iter().filter(|i| i.3).map(|i| i.0).collect();
        assert_eq!(defaults, [MENU_OPEN]);
        let mut ids: Vec<u16> = list.iter().map(|i| i.0).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), list.len());
        for (id, _, enabled, _) in list {
            assert_eq!(
                command_from_menu_id(id).is_some(),
                id != MENU_STATUS,
                "{id}"
            );
            if id == MENU_STATUS {
                assert!(!enabled);
            }
        }
    }

    #[test]
    fn menu_labels_follow_alert_state_and_language() {
        i18n::set_lang(Lang::En);
        let en_on = MenuLabels::current(true);
        assert_eq!(en_on.open, "Open Peeper");
        assert_eq!(en_on.toggle_alerts, "Notifications: On");
        assert_eq!(en_on.quit, "Quit");

        let en_off = MenuLabels::current(false);
        assert_eq!(en_off.toggle_alerts, "Notifications: Off");

        i18n::set_lang(Lang::Vi);
        let vi_on = MenuLabels::current(true);
        assert_eq!(vi_on.open, "Mở Peeper");
        assert_ne!(vi_on.toggle_alerts, en_on.toggle_alerts);
        let vi_off = MenuLabels::current(false);
        assert_ne!(vi_on.toggle_alerts, vi_off.toggle_alerts);
        assert_ne!(vi_on.snapshot_all, en_on.snapshot_all);
        i18n::set_lang(Lang::En);
    }
}
