//! Owner: T20a. Single-instance mutex and window activation (arch §6.1).
//!
//! The first CamDeck process for a given identity (`hash16`) takes the named mutex
//! `Local\CamDeck-<hash16>` and becomes the [`Instance::Primary`]. Any later process sees
//! `ERROR_ALREADY_EXISTS` and becomes [`Instance::Secondary`]; it calls [`signal_existing`]
//! and exits, and the primary brings its own window to the front.
//!
//! The primary's [`Guard`] owns a hidden **top-level** window of class `CamDeck-<hash16>`,
//! created on a dedicated thread that runs its own message loop. It is deliberately not an
//! `HWND_MESSAGE` window: `FindWindowW` cannot see message-only windows and they do not
//! receive the `WM_POWERBROADCAST` broadcast. The window procedure turns two messages into
//! [`ShellEvent`]s on a channel and then calls the wake callback set with [`Guard::set_wake`]:
//!
//! - [`WM_APP_ACTIVATE`] (posted by [`signal_existing`]) becomes [`ShellEvent::Activate`].
//! - `WM_POWERBROADCAST` with `PBT_APMRESUMEAUTOMATIC` becomes [`ShellEvent::Resumed`].
//! - [`WM_APP_NETWORK`] becomes [`ShellEvent::NetworkChanged`]. The thread registers
//!   `NotifyUnicastIpAddressChange`; its callback (on a system thread) posts that message when
//!   an IP address is added or becomes usable, so waiting tiles retry at once (ADR-0021).
//!
//! The secondary never calls `SetForegroundWindow` on another process.

use std::cell::RefCell;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use tracing::warn;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HANDLE, HINSTANCE, HWND,
    LPARAM, LRESULT, WPARAM,
};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::NetworkManagement::IpHelper::{
    CancelMibChangeNotify2, MIB_NOTIFICATION_TYPE, MIB_UNICASTIPADDRESS_ROW, MibAddInstance,
    MibParameterNotification, NotifyUnicastIpAddressChange,
};
use windows::Win32::Networking::WinSock::AF_UNSPEC;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GetMessageW, MB_ICONERROR,
    MB_OK, MSG, MessageBoxW, PBT_APMRESUMEAUTOMATIC, PostMessageW, PostQuitMessage, RegisterClassW,
    TranslateMessage, UnregisterClassW, WM_APP, WM_CLOSE, WM_DESTROY, WM_POWERBROADCAST, WNDCLASSW,
    WS_EX_TOOLWINDOW, WS_OVERLAPPED,
};
use windows::core::PCWSTR;

/// Custom window message that asks the primary instance to show its window.
pub const WM_APP_ACTIVATE: u32 = WM_APP + 1;
/// Custom window message: an IP address appeared, the network may be back.
pub const WM_APP_NETWORK: u32 = WM_APP + 2;

/// Something the shell (hidden window) noticed that the app must react to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellEvent {
    /// A second instance asked this one to come to the front.
    Activate,
    /// The PC resumed from sleep or hibernation.
    Resumed,
    /// An IP address was added or became usable: the network may be back.
    NetworkChanged,
}

/// Result of [`acquire`].
pub enum Instance {
    /// This process owns the single-instance mutex and the activation window.
    Primary(Guard),
    /// Another process already owns the mutex.
    Secondary,
}

/// Callback invoked on the window thread after each event is sent. It must not call
/// [`Guard::set_wake`] (the slot is locked while it runs).
type WakeFn = Box<dyn Fn() + Send>;
type WakeSlot = Arc<Mutex<Option<WakeFn>>>;
/// What the window thread reports to `acquire`: `(hwnd, hinstance)` as raw values, or why the
/// window could not be created.
type ReadyResult = Result<(isize, isize), String>;

thread_local! {
    // Only ever set on the window thread, whose message loop runs the wndproc.
    static EVENT_TX: RefCell<Option<Sender<ShellEvent>>> = const { RefCell::new(None) };
    static WAKE: RefCell<Option<WakeSlot>> = const { RefCell::new(None) };
}

/// Keeps the single-instance mutex and the hidden activation window alive.
///
/// Dropping it destroys the window, joins its thread, unregisters the class and releases the
/// mutex, so a new [`acquire`] with the same hash returns [`Instance::Primary`] again.
pub struct Guard {
    /// Raw `HANDLE` of the mutex; `None` when `CreateMutexW` failed (see [`acquire`]).
    mutex: Option<isize>,
    /// Raw `HWND` of the hidden window; 0 when it was never created. Handles are stored as
    /// integers because `HWND` and `HANDLE` are raw pointers and therefore not `Send`.
    hwnd: isize,
    /// Raw `HINSTANCE` used to register the class (needed to unregister it).
    hinstance: isize,
    /// Null-terminated UTF-16 class name `CamDeck-<hash16>`.
    class_name: Vec<u16>,
    thread: Option<JoinHandle<()>>,
    events_rx: Receiver<ShellEvent>,
    wake: WakeSlot,
}

impl Guard {
    /// The shell events received by the hidden window.
    ///
    /// `Receiver` is not `Clone`, so this lends the receiver; call `try_recv` on it
    /// repeatedly to drain pending events.
    pub fn events(&self) -> &Receiver<ShellEvent> {
        &self.events_rx
    }

    /// Sets the callback that runs (on the window thread) after each event has been sent,
    /// typically `ctx.request_repaint()` so the UI drains [`Guard::events`] promptly.
    /// Replaces any previous callback.
    pub fn set_wake(&self, f: Box<dyn Fn() + Send>) {
        match self.wake.lock() {
            Ok(mut slot) => *slot = Some(f),
            Err(poisoned) => *poisoned.into_inner() = Some(f),
        }
    }

    /// Registers the class and creates the window on a new thread, waits until it exists.
    fn start(hash16: &str, mutex: Option<isize>) -> Guard {
        let class_name = wide_null(&format!("CamDeck-{hash16}"));
        let (events_tx, events_rx) = mpsc::channel::<ShellEvent>();
        let wake: WakeSlot = Arc::new(Mutex::new(None));
        let (ready_tx, ready_rx) = mpsc::sync_channel::<ReadyResult>(1);

        let thread_class = class_name.clone();
        let thread_wake = Arc::clone(&wake);
        let spawned = thread::Builder::new()
            .name("camdeck-single-instance".to_owned())
            .spawn(move || window_thread(&thread_class, events_tx, thread_wake, &ready_tx));

        let (hwnd, hinstance, thread) = match spawned {
            Ok(handle) => match ready_rx.recv() {
                Ok(Ok((hwnd, hinstance))) => (hwnd, hinstance, Some(handle)),
                Ok(Err(reason)) => {
                    warn!("single-instance window not created: {reason}");
                    let _ = handle.join();
                    (0, 0, None)
                }
                Err(_) => {
                    warn!("single-instance window thread ended without a result");
                    let _ = handle.join();
                    (0, 0, None)
                }
            },
            Err(err) => {
                warn!("could not start single-instance window thread: {err}");
                (0, 0, None)
            }
        };

        Guard {
            mutex,
            hwnd,
            hinstance,
            class_name,
            thread,
            events_rx,
            wake,
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if self.hwnd != 0 {
            // SAFETY: `hwnd` was created by our window thread, which is still running its
            // message loop (we have not joined it yet). WM_CLOSE makes DefWindowProcW destroy
            // the window, which posts WM_DESTROY and ends the loop via PostQuitMessage.
            let posted = unsafe {
                PostMessageW(
                    Some(HWND(self.hwnd as *mut _)),
                    WM_CLOSE,
                    WPARAM(0),
                    LPARAM(0),
                )
            };
            if let Err(err) = posted {
                warn!("could not ask the single-instance window to close: {err}");
            }
        }
        // Without a window (creation failed) the thread is already gone, so this cannot hang.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if self.hwnd != 0 {
            // SAFETY: the window of this class was destroyed by the loop that we just joined,
            // and `hinstance` is the instance the class was registered with.
            let _ = unsafe {
                UnregisterClassW(
                    PCWSTR::from_raw(self.class_name.as_ptr()),
                    Some(HINSTANCE(self.hinstance as *mut _)),
                )
            };
        }
        if let Some(mutex) = self.mutex {
            // SAFETY: `mutex` is the handle returned by CreateMutexW in `acquire`; it is owned
            // by this Guard and closed exactly once, here.
            let _ = unsafe { CloseHandle(HANDLE(mutex as *mut _)) };
        }
    }
}

/// Takes the single-instance mutex `Local\CamDeck-<hash16>` and, when this process is the
/// first, creates the hidden activation window before returning (so [`signal_existing`]
/// called right afterwards by another process finds it).
///
/// If `CreateMutexW` itself fails (not "already exists"), we cannot tell whether another
/// instance runs. Refusing to start would lock the user out of the app over an exotic OS
/// error, so we log a warning and return `Primary` with a guard that has no mutex but still
/// creates the window. Two instances may then coexist, which is the lesser evil.
pub fn acquire(hash16: &str) -> Instance {
    let name = wide_null(&format!("Local\\CamDeck-{hash16}"));
    // SAFETY: `name` is a valid null-terminated UTF-16 string that outlives the call; no
    // security attributes are passed and the mutex is not initially owned.
    let created = unsafe { CreateMutexW(None, false, PCWSTR::from_raw(name.as_ptr())) };

    let mutex = match created {
        Ok(handle) => {
            // SAFETY: reads the thread's last error, set by the CreateMutexW call right above
            // (the windows wrapper does not touch it on success).
            let last_error = unsafe { GetLastError() };
            if last_error == ERROR_ALREADY_EXISTS {
                // SAFETY: `handle` is a valid handle we just received and do not use again.
                let _ = unsafe { CloseHandle(handle) };
                return Instance::Secondary;
            }
            Some(handle.0 as isize)
        }
        Err(err) => {
            warn!("single-instance mutex could not be created ({err}); continuing as primary");
            None
        }
    };
    Instance::Primary(Guard::start(hash16, mutex))
}

/// Asks the primary instance (if any) to show its window. Returns `true` when the activation
/// message was posted. Never calls `SetForegroundWindow`.
pub fn signal_existing(hash16: &str) -> bool {
    let class_name = wide_null(&format!("CamDeck-{hash16}"));
    // SAFETY: `class_name` is a valid null-terminated UTF-16 string that outlives the call; a
    // null window name matches any title.
    let found = unsafe { FindWindowW(PCWSTR::from_raw(class_name.as_ptr()), PCWSTR::null()) };
    let Ok(hwnd) = found else {
        return false;
    };
    // SAFETY: `hwnd` was just returned by FindWindowW; PostMessageW only queues a message and
    // fails cleanly if the window has meanwhile gone away.
    unsafe { PostMessageW(Some(hwnd), WM_APP_ACTIVATE, WPARAM(0), LPARAM(0)) }.is_ok()
}

/// Shows a modal error message box (OK button, error icon) and waits for it to be closed.
pub fn message_box_error(title: &str, text: &str) {
    let title = wide_null(title);
    let text = wide_null(text);
    // SAFETY: both buffers are valid null-terminated UTF-16 strings that outlive the call;
    // there is no owner window.
    let _ = unsafe {
        MessageBoxW(
            None,
            PCWSTR::from_raw(text.as_ptr()),
            PCWSTR::from_raw(title.as_ptr()),
            MB_OK | MB_ICONERROR,
        )
    };
}

/// Primary language ID of Vietnamese in Windows `LANGID` (`LANG_VIETNAMESE = 0x2a`).
const LANG_VIETNAMESE: u16 = 0x002a;
const PRIMARY_LANG_MASK: u16 = 0x03ff;

/// Returns `true` when the current Windows UI display language is Vietnamese.
pub fn system_ui_language_is_vietnamese() -> bool {
    // SAFETY: `GetUserDefaultUILanguage` takes no parameters and has no preconditions.
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    (lang_id & PRIMARY_LANG_MASK) == LANG_VIETNAMESE
}

/// Reads Windows' `AppsUseLightTheme` registry value (`Some(true)` = light, `Some(false)` = dark,
/// `None` if unreadable).
pub fn system_uses_light_theme() -> Option<bool> {
    read_hkcu_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    )
    .map(|v| v != 0)
}

/// Reads the Windows accent colour the user picked in Settings, as `[r, g, b]`, or `None` when
/// neither registry value can be read. `AccentColorMenu` holds `0xAABBGGRR`; the DWM
/// `ColorizationColor` is the fallback and holds `0xAARRGGBB`. A `None` may be a transient read
/// failure, so the caller keeps the last colour it got and falls back to blue only before the
/// first successful read.
pub fn system_accent_colour() -> Option<[u8; 3]> {
    if let Some(abgr) = read_hkcu_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent",
        "AccentColorMenu",
    ) {
        return Some([abgr as u8, (abgr >> 8) as u8, (abgr >> 16) as u8]);
    }
    read_hkcu_dword(r"Software\Microsoft\Windows\DWM", "ColorizationColor")
        .map(|argb| [(argb >> 16) as u8, (argb >> 8) as u8, argb as u8])
}

/// Reads one `REG_DWORD` under `HKEY_CURRENT_USER`; `None` when the key or value is missing.
fn read_hkcu_dword(subkey: &str, value_name: &str) -> Option<u32> {
    let subkey = wide_null(subkey);
    let value_name = wide_null(value_name);
    let mut data: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    // SAFETY: `subkey` and `value_name` are valid null-terminated UTF-16 strings; `data` is
    // a writable 4-byte buffer whose byte length is passed in `size`, matching `RRF_RT_REG_DWORD`.
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR::from_raw(subkey.as_ptr()),
            PCWSTR::from_raw(value_name.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut data as *mut u32).cast()),
            Some(&mut size),
        )
    };
    (err == ERROR_SUCCESS).then_some(data)
}

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Body of the window thread: register the class, create the hidden top-level window, report
/// back, then pump messages until `WM_QUIT`.
fn window_thread(
    class_name: &[u16],
    events_tx: Sender<ShellEvent>,
    wake: WakeSlot,
    ready_tx: &SyncSender<ReadyResult>,
) {
    EVENT_TX.with(|tx| *tx.borrow_mut() = Some(events_tx));
    WAKE.with(|slot| *slot.borrow_mut() = Some(wake));

    // SAFETY: a null module name asks for the handle of the current executable.
    let hinstance: HINSTANCE = match unsafe { GetModuleHandleW(PCWSTR::null()) } {
        Ok(module) => module.into(),
        Err(err) => {
            let _ = ready_tx.send(Err(format!("GetModuleHandleW failed: {err}")));
            return;
        }
    };

    let class = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: hinstance,
        lpszClassName: PCWSTR::from_raw(class_name.as_ptr()),
        ..Default::default()
    };
    // SAFETY: `class` is fully initialised; `class_name` is null-terminated and outlives the
    // call, and `wndproc` is a 'static function with the required signature.
    if unsafe { RegisterClassW(&class) } == 0 {
        let _ = ready_tx.send(Err(format!("RegisterClassW failed: {}", last_os_error())));
        return;
    }

    // SAFETY: `class_name` is null-terminated and outlives the call. No parent (so the window
    // is top-level, not message-only) and no WS_VISIBLE (so it stays hidden); the tool-window
    // style keeps it out of the taskbar and Alt+Tab even if shown by accident.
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
            // SAFETY: the class was registered above with this instance and has no windows.
            let _ =
                unsafe { UnregisterClassW(PCWSTR::from_raw(class_name.as_ptr()), Some(hinstance)) };
            let _ = ready_tx.send(Err(format!("CreateWindowExW failed: {err}")));
            return;
        }
    };
    if ready_tx
        .send(Ok((hwnd.0 as isize, hinstance.0 as isize)))
        .is_err()
    {
        // `acquire` is gone, so nobody will ever close this window; tear it down ourselves.
        // SAFETY: `hwnd` was created on this thread.
        let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }

    let mut network = HANDLE::default();
    // SAFETY: the callback is a 'static fn; the context is the window handle as an integer,
    // never dereferenced. The registration is cancelled below, before the window is gone.
    let err = unsafe {
        NotifyUnicastIpAddressChange(
            AF_UNSPEC,
            Some(on_address_change),
            Some(hwnd.0 as *const core::ffi::c_void),
            false,
            &mut network,
        )
    };
    if err != ERROR_SUCCESS {
        warn!("network change notification not registered: {err:?}");
        network = HANDLE::default();
    }

    let mut msg = MSG::default();
    loop {
        // SAFETY: `msg` is a valid, writable MSG; a null window filter receives every message
        // of this thread, whose only window is ours.
        let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if got.0 <= 0 {
            break; // 0 = WM_QUIT, -1 = error
        }
        // SAFETY: `msg` was just filled in by GetMessageW.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    if !network.is_invalid() {
        // SAFETY: `network` came from NotifyUnicastIpAddressChange above; this waits for a
        // running callback to finish, so none posts to the window after it is destroyed.
        let _ = unsafe { CancelMibChangeNotify2(network) };
    }
}

/// Whether an address notification may mean the network came back: a new address, or one
/// whose state changed (a DHCP address turning usable). A removed address never does.
fn network_may_be_back(kind: MIB_NOTIFICATION_TYPE) -> bool {
    kind == MibAddInstance || kind == MibParameterNotification
}

/// Runs on a system thread for each unicast address change.
unsafe extern "system" fn on_address_change(
    context: *const core::ffi::c_void,
    _row: *const MIB_UNICASTIPADDRESS_ROW,
    kind: MIB_NOTIFICATION_TYPE,
) {
    if !network_may_be_back(kind) {
        return;
    }
    // SAFETY: `context` is our window handle; PostMessageW only queues a message and fails
    // cleanly when the window is gone.
    let _ = unsafe {
        PostMessageW(
            Some(HWND(context as *mut _)),
            WM_APP_NETWORK,
            WPARAM(0),
            LPARAM(0),
        )
    };
}

fn last_os_error() -> String {
    // SAFETY: reads the calling thread's last error; no preconditions.
    format!("{:?}", unsafe { GetLastError() })
}

/// Sends `event` to the channel stored for this (window) thread, then runs the wake callback.
fn publish(event: ShellEvent) {
    EVENT_TX.with(|tx| {
        if let Some(tx) = tx.borrow().as_ref() {
            // The receiver is gone only while the Guard is being dropped.
            let _ = tx.send(event);
        }
    });
    WAKE.with(|slot| {
        let slot = slot.borrow();
        let Some(slot) = slot.as_ref() else {
            return;
        };
        let wake = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(wake) = wake.as_ref() {
            wake();
        }
    });
}

/// Window procedure of the hidden window; runs on the window thread.
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_APP_ACTIVATE => {
            publish(ShellEvent::Activate);
            LRESULT(0)
        }
        WM_APP_NETWORK => {
            publish(ShellEvent::NetworkChanged);
            LRESULT(0)
        }
        WM_POWERBROADCAST if wparam.0 == PBT_APMRESUMEAUTOMATIC as usize => {
            publish(ShellEvent::Resumed);
            LRESULT(1) // TRUE: the broadcast was handled
        }
        WM_DESTROY => {
            // SAFETY: plain Win32 call on the window thread; no preconditions.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: forwards the exact arguments we were called with.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn random_hash() -> String {
        uuid::Uuid::new_v4().simple().to_string()[..16].to_owned()
    }

    fn primary(hash: &str) -> Guard {
        match acquire(hash) {
            Instance::Primary(guard) => guard,
            Instance::Secondary => panic!("expected the first acquire to be primary"),
        }
    }

    #[test]
    fn second_acquire_is_secondary_and_signals() {
        let hash = random_hash();
        let guard = primary(&hash);

        assert!(matches!(acquire(&hash), Instance::Secondary));
        assert!(signal_existing(&hash));
        assert_eq!(
            guard.events().recv_timeout(Duration::from_secs(1)),
            Ok(ShellEvent::Activate)
        );
    }

    #[test]
    fn signal_without_primary_is_false() {
        assert!(!signal_existing(&random_hash()));
    }

    #[test]
    fn dropping_guard_releases_the_instance() {
        let hash = random_hash();
        drop(primary(&hash));

        assert!(!signal_existing(&hash), "window must be gone after drop");
        let again = primary(&hash);
        drop(again);
    }

    #[test]
    fn wake_runs_after_event_is_sent() {
        let hash = random_hash();
        let guard = primary(&hash);
        let (tx, rx) = mpsc::channel::<()>();
        guard.set_wake(Box::new(move || {
            let _ = tx.send(());
        }));

        assert!(signal_existing(&hash));
        rx.recv_timeout(Duration::from_secs(1))
            .expect("wake callback ran");
        assert_eq!(guard.events().try_recv(), Ok(ShellEvent::Activate));
    }

    #[test]
    fn only_new_or_changed_addresses_mean_the_network_may_be_back() {
        use windows::Win32::NetworkManagement::IpHelper::{
            MibDeleteInstance, MibInitialNotification,
        };
        assert!(network_may_be_back(MibAddInstance));
        assert!(network_may_be_back(MibParameterNotification));
        assert!(!network_may_be_back(MibDeleteInstance));
        assert!(!network_may_be_back(MibInitialNotification));
    }

    #[test]
    fn network_message_becomes_network_changed_event() {
        let hash = random_hash();
        let guard = primary(&hash);
        let class_name = wide_null(&format!("CamDeck-{hash}"));
        // SAFETY: valid null-terminated class name; the window was created by `primary`.
        let hwnd = unsafe { FindWindowW(PCWSTR::from_raw(class_name.as_ptr()), PCWSTR::null()) }
            .expect("window is visible to FindWindowW");
        // SAFETY: `hwnd` was just found and belongs to this process.
        unsafe { PostMessageW(Some(hwnd), WM_APP_NETWORK, WPARAM(0), LPARAM(0)) }
            .expect("post network message");
        assert_eq!(
            guard.events().recv_timeout(Duration::from_secs(1)),
            Ok(ShellEvent::NetworkChanged)
        );
    }

    #[test]
    fn resume_broadcast_becomes_resumed_event() {
        let hash = random_hash();
        let guard = primary(&hash);
        let class_name = wide_null(&format!("CamDeck-{hash}"));
        // SAFETY: valid null-terminated class name; the window was created by `primary`.
        let hwnd = unsafe { FindWindowW(PCWSTR::from_raw(class_name.as_ptr()), PCWSTR::null()) }
            .expect("window is visible to FindWindowW");
        // SAFETY: `hwnd` was just found and belongs to this process.
        unsafe {
            PostMessageW(
                Some(hwnd),
                WM_POWERBROADCAST,
                WPARAM(PBT_APMRESUMEAUTOMATIC as usize),
                LPARAM(0),
            )
        }
        .expect("post resume message");

        assert_eq!(
            guard.events().recv_timeout(Duration::from_secs(1)),
            Ok(ShellEvent::Resumed)
        );
    }
}
