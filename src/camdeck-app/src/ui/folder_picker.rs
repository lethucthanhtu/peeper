//! A folder chooser that never blocks the window.
//!
//! The Windows folder dialog is modal: `Show` does not return until the user closes it. Calling
//! it on the UI thread would freeze every tile. So the dialog runs on its own short-lived worker
//! thread, and the UI only polls a channel once per frame.
//!
//! - [`FolderPicker`] is the seam: [`NativeFolderPicker`] opens the real dialog, tests plug in a
//!   fake that answers at once.
//! - [`PickSlot`] holds at most one pick in flight for one settings field. [`PickSlot::abandon`]
//!   forgets a pick whose answer is no longer wanted (Settings was closed and opened again).
//! - The dialog is owned by the window the user clicked Browse… in (see [`Owner`]), so it opens
//!   above that window even when the window is always on top, and the window waits for it.
//! - [`apply_to_field`] writes a picked folder into the field's text box.
//!
//! Privacy: nothing here logs a folder path, only error codes.

use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use eframe::egui;
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem,
    SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, IsWindow,
};
use windows::core::{HRESULT, HSTRING};

/// The window that owns a folder dialog: a raw `HWND` of this process. The dialog stays above it
/// and the window takes no input until the dialog closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Owner(isize);

impl Owner {
    fn hwnd(self) -> HWND {
        HWND(self.0 as *mut core::ffi::c_void)
    }
}

/// `raw` as an [`Owner`] when it is a live window of this process; anything else (no window, a
/// stale handle, another app's window) gives `None`, and the dialog opens without an owner.
#[allow(unsafe_code)] // read-only window queries; see the SAFETY note.
pub fn owner_if_ours(raw: isize) -> Option<Owner> {
    if raw == 0 {
        return None;
    }
    let owner = Owner(raw);
    let mut pid = 0u32;
    // SAFETY: these only read window state; a stale or invalid handle makes them return 0/false.
    let ours = unsafe {
        IsWindow(Some(owner.hwnd())).as_bool()
            && GetWindowThreadProcessId(owner.hwnd(), Some(&mut pid)) != 0
            && pid == GetCurrentProcessId()
    };
    ours.then_some(owner)
}

/// The window the user is working in right now, when it is one of ours. Browse… is clicked in
/// the Settings window, so on the click frame this is that window.
#[allow(unsafe_code)] // one read-only call; see the SAFETY note.
pub fn foreground_owner() -> Option<Owner> {
    // SAFETY: plain FFI call with no arguments; a null result is handled by `owner_if_ours`.
    let hwnd = unsafe { GetForegroundWindow() };
    owner_if_ours(hwnd.0 as isize)
}

/// A blocking folder chooser. Always call it from a worker thread (see [`PickSlot::start`]),
/// never from the UI thread.
pub trait FolderPicker: Send + Sync {
    /// Asks the user for a folder. `start` is the folder to open in (it may be `None`, or may not
    /// exist). `owner` is the window the dialog belongs to, if any. Returns `None` when the user
    /// cancels or the dialog cannot be shown.
    fn pick(&self, start: Option<&Path>, owner: Option<Owner>) -> Option<PathBuf>;
}

/// The real Windows folder dialog (`IFileOpenDialog` in folder mode).
#[derive(Clone, Copy, Debug, Default)]
pub struct NativeFolderPicker;

impl FolderPicker for NativeFolderPicker {
    #[allow(unsafe_code)] // COM init and teardown around the dialog; see the SAFETY notes below.
    fn pick(&self, start: Option<&Path>, owner: Option<Owner>) -> Option<PathBuf> {
        // COM must be set up on the thread that shows the dialog, and the dialog needs a
        // single-threaded apartment. This runs on a worker thread, so we own that setup.
        // SAFETY: plain FFI call with valid arguments; paired with `CoUninitialize` below only
        // when it succeeded.
        let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if init.is_err() {
            warn_code("CoInitializeEx", init);
            return None;
        }
        let result = show_dialog(start, owner);
        // SAFETY: balances the successful `CoInitializeEx` above on this same thread; every COM
        // object created in `show_dialog` was dropped when it returned.
        unsafe { CoUninitialize() };
        match result {
            Ok(path) => path,
            Err(err) => {
                if err.code() != HRESULT::from_win32(ERROR_CANCELLED.0) {
                    warn_code("folder dialog", err.code());
                }
                None
            }
        }
    }
}

/// Builds and shows the dialog. `Ok(None)` is not used: cancel comes back as an error with
/// `ERROR_CANCELLED`, which the caller maps to `None`.
#[allow(unsafe_code)] // COM calls only; the one unsafe block carries its SAFETY note.
fn show_dialog(
    start: Option<&Path>,
    owner: Option<Owner>,
) -> windows::core::Result<Option<PathBuf>> {
    // SAFETY: COM is initialised on this thread by the caller; the interface pointers are owned
    // by the `windows` wrappers and released when they drop.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let options = dialog.GetOptions()?;
        dialog.SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        if let Some(dir) = start.filter(|dir| dir.is_dir()) {
            // A start folder is a nicety: if the shell cannot resolve it, open in the default place.
            let wide = HSTRING::from(dir.as_os_str());
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&wide, None) {
                let _ = dialog.SetFolder(&item);
            }
        }
        // With an owner the dialog opens above it (also above an always-on-top Settings window)
        // and cannot get lost behind it. Without one, Windows places it as a normal top window.
        dialog.Show(owner.map(Owner::hwnd))?;
        let item = dialog.GetResult()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = name.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(name.0.cast_const().cast()));
        Ok(path)
    }
}

/// Logs a COM failure by its code only; never a path.
fn warn_code(what: &str, code: HRESULT) {
    tracing::warn!(code = format_args!("{:#010x}", code.0), "{what} failed");
}

/// What a finished pick turned out to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickOutcome {
    /// The user chose this folder.
    Picked(PathBuf),
    /// The user cancelled, the dialog failed, or the worker thread died.
    Cancelled,
}

/// One folder pick in flight for one settings field. The default is idle.
#[derive(Default)]
pub struct PickSlot {
    rx: Option<Receiver<Option<PathBuf>>>,
}

impl fmt::Debug for PickSlot {
    /// Shows only whether a pick is running, never a path.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = if self.busy() { "busy" } else { "idle" };
        f.debug_tuple("PickSlot").field(&state).finish()
    }
}

impl PickSlot {
    /// True while a dialog is open and its answer has not been taken yet.
    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }

    /// Opens the picker on a worker thread named `camdeck-folder-picker`, opening in `start`.
    /// When the user answers, the result is sent back and `ctx.request_repaint()` wakes the UI so
    /// the next frame can [`poll`](Self::poll) it. Ignored while a pick is already in flight.
    /// Call it on the frame of the Browse… click: the window in front then owns the dialog.
    pub fn start(
        &mut self,
        picker: Arc<dyn FolderPicker>,
        start: Option<PathBuf>,
        ctx: &egui::Context,
    ) {
        self.start_owned(picker, start, foreground_owner(), ctx);
    }

    /// Like [`start`](Self::start), with the owner window given.
    pub fn start_owned(
        &mut self,
        picker: Arc<dyn FolderPicker>,
        start: Option<PathBuf>,
        owner: Option<Owner>,
        ctx: &egui::Context,
    ) {
        if self.busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("camdeck-folder-picker".to_owned())
            .spawn(move || {
                // A panicking picker must still wake the UI, so catch it and report "cancelled".
                let picked =
                    panic::catch_unwind(AssertUnwindSafe(|| picker.pick(start.as_deref(), owner)))
                        .unwrap_or(None);
                // The receiver is gone only if the slot was dropped; nobody is waiting then.
                let _ = tx.send(picked);
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => self.rx = Some(rx),
            Err(err) => tracing::warn!(error = %err, "could not start the folder picker thread"),
        }
    }

    /// Forgets the pick in flight: the slot is idle at once and its answer, if one still comes, is
    /// dropped. The dialog itself stays open until the user closes it; nothing waits for it.
    pub fn abandon(&mut self) {
        self.rx = None;
    }

    /// Checks for an answer without waiting. Returns it once, after which the slot is idle again.
    /// A worker that died without answering counts as [`PickOutcome::Cancelled`].
    pub fn poll(&mut self) -> Option<PickOutcome> {
        let rx = self.rx.as_ref()?;
        let outcome = match rx.try_recv() {
            Ok(Some(path)) => PickOutcome::Picked(path),
            Ok(None) | Err(TryRecvError::Disconnected) => PickOutcome::Cancelled,
            Err(TryRecvError::Empty) => return None,
        };
        self.rx = None;
        Some(outcome)
    }
}

/// Applies a finished pick to a folder text field. A picked folder replaces the text (in its
/// display form) and returns `true`; a cancel leaves the text alone and returns `false`.
pub fn apply_to_field(input: &mut String, outcome: PickOutcome) -> bool {
    match outcome {
        PickOutcome::Picked(path) => {
            *input = path.display().to_string();
            true
        }
        PickOutcome::Cancelled => false,
    }
}

/// The picker the app uses by default: the real Windows dialog.
pub fn native() -> Arc<dyn FolderPicker> {
    Arc::new(NativeFolderPicker)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use super::*;

    /// Answers at once with a fixed result and records the start folder it was given.
    struct Fake(Option<PathBuf>);

    impl FolderPicker for Fake {
        fn pick(&self, _start: Option<&Path>, _owner: Option<Owner>) -> Option<PathBuf> {
            self.0.clone()
        }
    }

    /// Blocks until released, so a test can observe the "in flight" state.
    struct Gated {
        open: Arc<AtomicBool>,
        answer: PathBuf,
    }

    impl FolderPicker for Gated {
        fn pick(&self, _start: Option<&Path>, _owner: Option<Owner>) -> Option<PathBuf> {
            while !self.open.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(2));
            }
            Some(self.answer.clone())
        }
    }

    struct Panics;

    impl FolderPicker for Panics {
        fn pick(&self, _start: Option<&Path>, _owner: Option<Owner>) -> Option<PathBuf> {
            panic!("picker blew up (expected in this test)");
        }
    }

    /// Polls until an outcome arrives, failing the test after about two seconds.
    fn wait(slot: &mut PickSlot) -> PickOutcome {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if let Some(outcome) = slot.poll() {
                return outcome;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no outcome within 2 s");
    }

    #[test]
    fn a_picked_folder_comes_back_as_picked() {
        let mut slot = PickSlot::default();
        let picker = Arc::new(Fake(Some(PathBuf::from(r"D:\Clips"))));
        slot.start(picker, None, &egui::Context::default());
        assert_eq!(
            wait(&mut slot),
            PickOutcome::Picked(PathBuf::from(r"D:\Clips"))
        );
    }

    #[test]
    fn a_cancelled_dialog_comes_back_as_cancelled() {
        let mut slot = PickSlot::default();
        slot.start(Arc::new(Fake(None)), None, &egui::Context::default());
        assert_eq!(wait(&mut slot), PickOutcome::Cancelled);
    }

    #[test]
    fn the_slot_is_idle_before_and_after_and_busy_in_between() {
        let mut slot = PickSlot::default();
        assert!(!slot.busy());
        assert_eq!(slot.poll(), None);

        let open = Arc::new(AtomicBool::new(false));
        let picker = Arc::new(Gated {
            open: open.clone(),
            answer: PathBuf::from("X:/a"),
        });
        slot.start(picker, None, &egui::Context::default());
        assert!(slot.busy());
        assert_eq!(slot.poll(), None, "no answer while the dialog is open");
        assert!(slot.busy());

        open.store(true, Ordering::SeqCst);
        assert_eq!(wait(&mut slot), PickOutcome::Picked(PathBuf::from("X:/a")));
        assert!(!slot.busy());
        assert_eq!(slot.poll(), None, "an outcome is delivered only once");
    }

    #[test]
    fn a_second_start_while_busy_is_ignored() {
        let mut slot = PickSlot::default();
        let ctx = egui::Context::default();
        let open = Arc::new(AtomicBool::new(false));
        let first = Arc::new(Gated {
            open: open.clone(),
            answer: PathBuf::from("X:/first"),
        });
        slot.start(first, None, &ctx);
        slot.start(Arc::new(Fake(Some(PathBuf::from("X:/second")))), None, &ctx);

        open.store(true, Ordering::SeqCst);
        assert_eq!(
            wait(&mut slot),
            PickOutcome::Picked(PathBuf::from("X:/first"))
        );
        assert_eq!(
            slot.poll(),
            None,
            "the ignored second pick never produces an outcome"
        );
    }

    #[test]
    fn a_panicking_picker_counts_as_cancelled() {
        let mut slot = PickSlot::default();
        slot.start(Arc::new(Panics), None, &egui::Context::default());
        assert_eq!(wait(&mut slot), PickOutcome::Cancelled);
        assert!(!slot.busy());
    }

    #[test]
    fn the_start_folder_reaches_the_picker() {
        struct Echo;
        impl FolderPicker for Echo {
            fn pick(&self, start: Option<&Path>, _owner: Option<Owner>) -> Option<PathBuf> {
                start.map(Path::to_path_buf)
            }
        }
        let mut slot = PickSlot::default();
        slot.start(
            Arc::new(Echo),
            Some(PathBuf::from("E:/start")),
            &egui::Context::default(),
        );
        assert_eq!(
            wait(&mut slot),
            PickOutcome::Picked(PathBuf::from("E:/start"))
        );
    }

    #[test]
    fn the_owner_window_reaches_the_picker() {
        /// Answers with a path that encodes the owner it was given.
        struct OwnerEcho;
        impl FolderPicker for OwnerEcho {
            fn pick(&self, _start: Option<&Path>, owner: Option<Owner>) -> Option<PathBuf> {
                owner.map(|o| PathBuf::from(format!("owner-{}", o.0)))
            }
        }
        let mut slot = PickSlot::default();
        slot.start_owned(
            Arc::new(OwnerEcho),
            None,
            Some(Owner(42)),
            &egui::Context::default(),
        );
        assert_eq!(
            wait(&mut slot),
            PickOutcome::Picked(PathBuf::from("owner-42"))
        );
    }

    #[test]
    fn only_a_live_window_of_this_process_can_own_the_dialog() {
        assert_eq!(owner_if_ours(0), None, "no window");
        assert_eq!(owner_if_ours(1), None, "not a window handle");
    }

    #[test]
    fn abandon_frees_the_slot_and_drops_the_late_answer() {
        let mut slot = PickSlot::default();
        let open = Arc::new(AtomicBool::new(false));
        let picker = Arc::new(Gated {
            open: open.clone(),
            answer: PathBuf::from("X:/late"),
        });
        slot.start(picker, None, &egui::Context::default());
        assert!(slot.busy());

        slot.abandon();
        assert!(!slot.busy(), "the user can browse again");
        open.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(slot.poll(), None, "the abandoned answer is never delivered");

        // A new pick after abandoning works as usual.
        slot.start(
            Arc::new(Fake(Some(PathBuf::from("X:/new")))),
            None,
            &egui::Context::default(),
        );
        assert_eq!(
            wait(&mut slot),
            PickOutcome::Picked(PathBuf::from("X:/new"))
        );
    }

    #[test]
    fn apply_picked_replaces_the_text() {
        let mut input = String::from("old");
        let changed = apply_to_field(&mut input, PickOutcome::Picked(PathBuf::from(r"D:\Clips")));
        assert!(changed);
        assert_eq!(input, r"D:\Clips");
    }

    #[test]
    fn apply_cancelled_keeps_the_text() {
        let mut input = String::from("old");
        assert!(!apply_to_field(&mut input, PickOutcome::Cancelled));
        assert_eq!(input, "old");
    }

    #[test]
    fn debug_output_never_shows_a_path() {
        let mut slot = PickSlot::default();
        assert_eq!(format!("{slot:?}"), "PickSlot(\"idle\")");
        let open = Arc::new(AtomicBool::new(false));
        let picker = Arc::new(Gated {
            open: open.clone(),
            answer: PathBuf::from("X:/secret"),
        });
        slot.start(
            picker,
            Some(PathBuf::from("X:/secret")),
            &egui::Context::default(),
        );
        assert_eq!(format!("{slot:?}"), "PickSlot(\"busy\")");
        open.store(true, Ordering::SeqCst);
        let _ = wait(&mut slot);
    }
}
