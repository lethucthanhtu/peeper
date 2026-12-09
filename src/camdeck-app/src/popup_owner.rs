//! Makes a popup window an owned window of the main window that Alt+Tab does not list.
//!
//! winit gives every unowned top-level window `WS_EX_APPWINDOW`, so each popup would show up as a
//! separate application in Alt+Tab. An owned window with `WS_EX_APPWINDOW` cleared is hidden from
//! Alt+Tab and the taskbar, stays above its owner, and is destroyed with it. See
//! `docs/research/popup-modality.md`.
//!
//! - [`find_popup_hwnd`] finds the Win32 handle of a popup by its title (egui hands out none).
//! - [`adopt`] sets the owner, clears `WS_EX_APPWINDOW` and installs a `WM_STYLECHANGING` subclass,
//!   so winit's later style rewrites cannot bring the flag back.
//!
//! Handles cross this API as `isize` (the raw `HWND` value), so callers need no `unsafe`. The two
//! style helpers are plain functions and are tested without a window.

#[cfg(windows)]
use crate::popup_a11y;
#[cfg(windows)]
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
#[cfg(windows)]
use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
#[cfg(windows)]
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, GW_HWNDPREV, GW_OWNER, GWL_EXSTYLE, GWLP_HWNDPARENT, GetWindow,
    GetWindowLongPtrW, GetWindowTextW, HWND_TOP, IsWindow, IsWindowVisible, STYLESTRUCT,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW,
    SetWindowPos, WM_GETOBJECT, WM_KILLFOCUS, WM_NCDESTROY, WM_SETFOCUS, WM_STYLECHANGING,
};

/// `WS_EX_APPWINDOW`: forces a top-level window onto the taskbar and into Alt+Tab.
const WS_EX_APPWINDOW: u32 = 0x0004_0000;
/// `WS_EX_TOOLWINDOW`: keeps a window out of the taskbar and Alt+Tab.
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;

/// `WS_EX_TOPMOST`: the window is pinned above every non-topmost window.
const WS_EX_TOPMOST: u32 = 0x0000_0008;

/// The extended window style `ex` with `WS_EX_APPWINDOW` cleared; every other bit is kept.
pub fn without_appwindow(ex: u32) -> u32 {
    ex & !WS_EX_APPWINDOW
}

/// Whether a freshly owned popup with extended style `ex` is put directly above its owner.
/// A topmost popup (the keep-on-top mode) is not: inserting it after the non-topmost owner
/// would take its topmost state away.
pub fn should_place_above_owner(ex: u32) -> bool {
    ex & WS_EX_TOPMOST == 0
}

/// Whether Alt+Tab lists a window with extended style `ex`: it is unowned or has
/// `WS_EX_APPWINDOW`, and it does not have `WS_EX_TOOLWINDOW`.
pub fn listed_in_alt_tab(ex: u32, has_owner: bool) -> bool {
    let app_window = ex & WS_EX_APPWINDOW != 0;
    let tool_window = ex & WS_EX_TOOLWINDOW != 0;
    (!has_owner || app_window) && !tool_window
}

/// The id of the subclass; it only has to differ from the other subclasses (the Snap Layouts hook
/// uses `0xCA3D_0001`) and match on removal.
#[cfg(windows)]
const SUBCLASS_ID: usize = 0xCA3D_0002;

#[cfg(windows)]
pub(crate) fn hwnd_of(raw: isize) -> HWND {
    HWND(raw as *mut core::ffi::c_void)
}

/// Whether `raw` is the handle of a live window.
#[cfg(windows)]
pub(crate) fn is_live_window(raw: isize) -> bool {
    // SAFETY: `IsWindow` only reads the handle and tolerates a stale or invalid one.
    raw != 0 && unsafe { IsWindow(Some(hwnd_of(raw))) }.as_bool()
}

/// Whether `raw` is the active window of the calling thread.
#[cfg(windows)]
pub(crate) fn is_active_window(raw: isize) -> bool {
    // SAFETY: `GetActiveWindow` takes no arguments and only reads the thread's input state.
    unsafe { GetActiveWindow() }.0 as isize == raw
}

/// What [`find_popup_hwnd`] looks for and what it has found so far.
#[cfg(windows)]
struct Search<'a> {
    main: isize,
    title: Vec<u16>,
    exclude: &'a [isize],
    found: Vec<isize>,
}

/// `EnumThreadWindows` callback: records the visible window whose title matches and that is
/// unowned or already owned by the main window (a popup adopted before, found again).
#[cfg(windows)]
unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
    // SAFETY: `lparam` is the `&mut Search` that `find_popup_hwnd` passed to `EnumThreadWindows`;
    // it outlives the enumeration, which runs synchronously on the calling thread.
    let search = unsafe { &mut *(lparam.0 as *mut Search<'_>) };
    let raw = hwnd.0 as isize;
    // SAFETY: `hwnd` is a window handle that the enumeration has just handed out.
    let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
    // SAFETY: as above; a window without an owner is the `Err` case (or a null handle).
    let owner = match unsafe { GetWindow(hwnd, GW_OWNER) } {
        Ok(owner) => owner.0 as isize,
        Err(_) => 0,
    };
    let candidate = owner == 0 || owner == search.main;
    if visible && candidate && raw != search.main && !search.exclude.contains(&raw) {
        // One slot more than the wanted title, so a longer title cannot be cut down to a match.
        let mut buf = vec![0_u16; search.title.len() + 2];
        // SAFETY: `buf` is a writable buffer and its length is passed to the call.
        let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
        if len > 0 && buf[..len as usize] == search.title[..] {
            search.found.push(raw);
        }
    }
    true.into()
}

/// The visible top-level window of the current thread titled `title` that is unowned or owned
/// by `main`, and is neither `main` nor in `exclude`. `None` unless exactly one window matches.
#[cfg(windows)]
pub fn find_popup_hwnd(main: isize, title: &str, exclude: &[isize]) -> Option<isize> {
    use windows::Win32::System::Threading::GetCurrentThreadId;
    let mut search = Search {
        main,
        title: title.encode_utf16().collect(),
        exclude,
        found: Vec::new(),
    };
    // SAFETY: `collect` has the WNDENUMPROC signature; `search` lives across the synchronous call
    // and is only reached through the pointer in `lparam`.
    let _ = unsafe {
        EnumThreadWindows(
            GetCurrentThreadId(),
            Some(collect),
            LPARAM(&mut search as *mut Search<'_> as isize),
        )
    };
    match search.found[..] {
        [only] => Some(only),
        _ => None,
    }
}

/// The popup subclass procedure: strips `WS_EX_APPWINDOW` from every extended-style change.
#[cfg(windows)]
unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        // `wparam` is GWL_EXSTYLE or GWL_STYLE (a negative index); compare the low 32 bits.
        WM_STYLECHANGING if wparam.0 as u32 as i32 == GWL_EXSTYLE.0 && lparam.0 != 0 => {
            // SAFETY: for WM_STYLECHANGING `lparam` points to a STYLESTRUCT that is valid and
            // writable for the duration of the message.
            let styles = unsafe { &mut *(lparam.0 as *mut STYLESTRUCT) };
            styles.styleNew = without_appwindow(styles.styleNew);
        }
        // The popup's screen-reader layer (`popup_a11y`) answers UI Automation; windows without a
        // layer fall through to the default handling.
        WM_GETOBJECT => {
            if let Some(answer) =
                popup_a11y::win::handle_wm_getobject(hwnd.0 as isize, wparam, lparam)
            {
                return answer;
            }
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            popup_a11y::win::focus_changed(hwnd.0 as isize, msg == WM_SETFOCUS)
        }
        WM_NCDESTROY => {
            popup_a11y::win::forget(hwnd.0 as isize);
            // SAFETY: removes the subclass installed by `adopt` with the same proc and id.
            let _ = unsafe { RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID) };
        }
        _ => {}
    }
    // SAFETY: forwards the (possibly adjusted) message to the next procedure in the chain.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Makes `popup` an owned window of `main` with `WS_EX_APPWINDOW` cleared, and keeps it cleared.
/// Call it on the thread that owns `popup`. Does not touch the topmost state. Safe to call twice.
/// Returns whether the popup is now owned by `main` and subclassed.
#[cfg(windows)]
pub fn adopt(popup: isize, main: isize) -> bool {
    if popup == 0 || main == 0 || popup == main {
        return false;
    }
    let (popup, main) = (hwnd_of(popup), hwnd_of(main));
    // SAFETY: both handles are only read by the call, which tolerates a stale handle (false).
    if !unsafe { IsWindow(Some(popup)) }.as_bool() || !unsafe { IsWindow(Some(main)) }.as_bool() {
        return false;
    }
    // SAFETY: `popup` is a live window of this thread; `subclass_proc` has the SUBCLASSPROC
    // signature and stays valid for the life of the process. The subclass removes itself on
    // WM_NCDESTROY. Installing the same proc and id again only updates the existing entry.
    if !unsafe { SetWindowSubclass(popup, Some(subclass_proc), SUBCLASS_ID, 0) }.as_bool() {
        tracing::warn!("could not hook the popup window");
        return false;
    }
    // SAFETY: GWLP_HWNDPARENT on a top-level window sets its owner; `main` is a live window.
    unsafe { SetWindowLongPtrW(popup, GWLP_HWNDPARENT, main.0 as isize) };
    // SAFETY: reads the extended style of the live window `popup`.
    let ex = unsafe { GetWindowLongPtrW(popup, GWL_EXSTYLE) } as u32;
    // SAFETY: writes the extended style of `popup`; the subclass strips APPWINDOW here as well.
    unsafe { SetWindowLongPtrW(popup, GWL_EXSTYLE, without_appwindow(ex) as isize) };
    // SAFETY: applies the style change without moving, sizing, reordering or activating.
    let _ = unsafe {
        SetWindowPos(
            popup,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        )
    };
    // SAFETY: reads the owner of the live window `popup`.
    let owner = unsafe { GetWindow(popup, GW_OWNER) };
    owner.is_ok_and(|owner| owner == main)
}

/// The most windows [`place_above_owner`] walks up the z-order; real desktops have far fewer.
#[cfg(windows)]
const MAX_Z_WALK: usize = 4096;

/// Puts the owned `popup` above its owner `main` and above the popups `main` already owns, in
/// the z-order, without activating it.
///
/// Setting the owner does not reorder windows, so a popup that was created while another window
/// (the main window) was brought forward would stay behind its owner. Stacking it on top of the
/// owner's run of popups fixes that without raising it over other applications, and the newest
/// popup is not hidden behind an older one. A popup that is already above its owner is left where
/// it is: the user may have ordered the popups. Does nothing for a popup that is topmost (see
/// [`should_place_above_owner`]) or for a stale handle. Returns whether the popup ends up above
/// its owner.
#[cfg(windows)]
pub fn place_above_owner(popup: isize, main: isize) -> bool {
    if popup == 0 || main == 0 || popup == main {
        return false;
    }
    let (popup, main) = (hwnd_of(popup), hwnd_of(main));
    // SAFETY: both handles are only read by the call, which tolerates a stale handle (false).
    if !unsafe { IsWindow(Some(popup)) }.as_bool() || !unsafe { IsWindow(Some(main)) }.as_bool() {
        return false;
    }
    // SAFETY: reads the extended style of the live window `popup`.
    let ex = unsafe { GetWindowLongPtrW(popup, GWL_EXSTYLE) } as u32;
    if !should_place_above_owner(ex) {
        return false;
    }
    // SAFETY: reads the z-order neighbour of a live window; a stale one ends the walk.
    let above = |w: HWND| unsafe { GetWindow(w, GW_HWNDPREV) }.ok();
    // SAFETY: reads the owner of a live window.
    let owned = |w: HWND| unsafe { GetWindow(w, GW_OWNER) }.ok() == Some(main);
    // Walk up from `main`: `top` ends as the highest of the popups stacked right on it.
    let (mut top, mut run, mut next) = (main, true, above(main));
    for _ in 0..MAX_Z_WALK {
        let Some(w) = next else { break };
        if w == popup {
            return true;
        }
        run = run && owned(w);
        if run {
            top = w;
        }
        next = above(w);
    }
    // `SetWindowPos` puts a window *below* its insert-after window, so the popup goes after the
    // window directly above `top`. With none, or a topmost one, `top` is the highest
    // non-topmost window and `HWND_TOP` lands the popup right above it.
    let after = above(top)
        // SAFETY: reads the extended style of a live window.
        .filter(|&w| should_place_above_owner(unsafe { GetWindowLongPtrW(w, GWL_EXSTYLE) } as u32))
        .unwrap_or(HWND_TOP);
    // SAFETY: reorders `popup` right above `main` without moving, sizing or activating it.
    let moved = unsafe {
        SetWindowPos(
            popup,
            Some(after),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
    };
    moved.is_ok()
}

/// Brings the main window forward after a popup closed: restores it if it is minimised,
/// otherwise makes it the foreground window. Does nothing for a stale handle, or when the
/// main window is hidden to the tray.
#[cfg(windows)]
pub fn reactivate_owner(main: isize) {
    use windows::Win32::UI::WindowsAndMessaging::{
        IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    let hwnd = hwnd_of(main);
    // SAFETY: the calls only read or change the show state of `hwnd`; a stale handle fails.
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool()
            || !IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool()
        {
            return;
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

#[cfg(not(windows))]
pub fn reactivate_owner(_main: isize) {}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: u32 = WS_EX_APPWINDOW;
    const TOOL: u32 = WS_EX_TOOLWINDOW;
    const TOPMOST: u32 = 0x0000_0008;
    const WINDOW_EDGE: u32 = 0x0000_0100;

    #[test]
    fn appwindow_is_cleared_and_other_bits_stay() {
        let ex = APP | TOPMOST | WINDOW_EDGE;
        assert_eq!(without_appwindow(ex), TOPMOST | WINDOW_EDGE);
        assert_eq!(without_appwindow(APP), 0);
    }

    #[test]
    fn clearing_appwindow_twice_changes_nothing() {
        let once = without_appwindow(APP | TOOL);
        assert_eq!(once, TOOL);
        assert_eq!(without_appwindow(once), once);
        assert_eq!(without_appwindow(0), 0);
    }

    #[test]
    fn alt_tab_lists_unowned_windows_and_owned_appwindows() {
        // (ex, has_owner, listed)
        let table = [
            (0, false, true),
            (APP, false, true),
            (0, true, false),
            (APP, true, true),
            (TOPMOST, true, false),
        ];
        for (ex, owned, listed) in table {
            assert_eq!(
                listed_in_alt_tab(ex, owned),
                listed,
                "ex {ex:#x} owned {owned}"
            );
        }
    }

    #[test]
    fn a_toolwindow_is_never_listed() {
        for (ex, owned) in [
            (TOOL, false),
            (TOOL | APP, false),
            (TOOL, true),
            (TOOL | APP, true),
        ] {
            assert!(!listed_in_alt_tab(ex, owned), "ex {ex:#x} owned {owned}");
        }
    }

    #[test]
    fn only_a_non_topmost_popup_is_placed_above_its_owner() {
        assert!(should_place_above_owner(0));
        assert!(should_place_above_owner(APP | TOOL | WINDOW_EDGE));
        assert!(!should_place_above_owner(TOPMOST));
        assert!(!should_place_above_owner(APP | TOPMOST));
    }

    #[test]
    fn an_adopted_popup_style_is_not_listed() {
        // A winit popup (APPWINDOW | TOPMOST) after adoption: owned, flag cleared.
        let ex = without_appwindow(APP | TOPMOST);
        assert!(!listed_in_alt_tab(ex, true));
    }
}
