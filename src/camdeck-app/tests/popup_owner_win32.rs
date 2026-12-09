//! Real Win32 windows against `popup_owner`: finding a popup by title and adopting it.
//!
//! Every test creates its own windows on its own thread (windows are thread-affine) with a unique
//! title, so tests running in parallel do not see each other's windows.
#![cfg(windows)]
#![allow(unsafe_code)]
// A test helper that cannot create its window has nothing left to check.
#![allow(clippy::expect_used)]

use std::sync::atomic::{AtomicUsize, Ordering};

use camdeck_app::popup_owner::{
    adopt, find_popup_hwnd, listed_in_alt_tab, place_above_owner, without_appwindow,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GW_HWNDPREV, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongW,
    IsWindow, SW_SHOWNOACTIVATE, SetWindowLongW, ShowWindow, WINDOW_EX_STYLE, WS_EX_APPWINDOW,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW,
};
use windows::core::PCWSTR;

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// A NUL-terminated UTF-16 string.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// A visible top-level window of the predefined STATIC class, shown without activation.
fn make_window(title: &str, ex: WINDOW_EX_STYLE) -> HWND {
    let title = wide(title);
    let class = wide("STATIC");
    // SAFETY: both strings are NUL-terminated and outlive the call; STATIC is a system class.
    let hwnd = unsafe {
        CreateWindowExW(
            ex,
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            100,
            100,
            300,
            200,
            None,
            None,
            None,
            None,
        )
    }
    .expect("create window");
    // SAFETY: `hwnd` was just created on this thread.
    let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
    hwnd
}

fn ex_style(hwnd: HWND) -> u32 {
    // SAFETY: reads the style of a live window.
    unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 }
}

fn raw(hwnd: HWND) -> isize {
    hwnd.0 as isize
}

/// A main window and an `APPWINDOW | TOPMOST` popup with a title unique to this test.
fn pair() -> (HWND, HWND, String) {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let title = format!("camdeck-test-popup-{}-{id}", std::process::id());
    let main = make_window(&format!("camdeck-test-main-{id}"), WINDOW_EX_STYLE(0));
    let popup = make_window(&title, WS_EX_APPWINDOW | WS_EX_TOPMOST);
    (main, popup, title)
}

#[test]
fn the_popup_is_found_by_title_among_the_thread_windows() {
    let (main, popup, title) = pair();
    assert_eq!(find_popup_hwnd(raw(main), &title, &[]), Some(raw(popup)));
    assert_eq!(
        find_popup_hwnd(raw(main), "camdeck-no-such-title", &[]),
        None
    );
    // SAFETY: both windows were created on this thread.
    unsafe {
        let _ = DestroyWindow(popup);
        let _ = DestroyWindow(main);
    }
}

#[test]
fn an_excluded_main_or_adopted_window_is_not_found() {
    let (main, popup, title) = pair();
    assert_eq!(find_popup_hwnd(raw(main), &title, &[raw(popup)]), None);
    assert_eq!(
        find_popup_hwnd(raw(popup), &title, &[]),
        None,
        "it is the main window"
    );
    // A window owned by some other window is not a popup of this main window.
    let other = make_window("camdeck-test-other-owner", WINDOW_EX_STYLE(0));
    assert!(adopt(raw(popup), raw(other)));
    assert_eq!(find_popup_hwnd(raw(main), &title, &[]), None);
    // SAFETY: both windows were created on this thread; the owned popup goes with `other`.
    unsafe {
        let _ = DestroyWindow(other);
        let _ = DestroyWindow(main);
    }
}

#[test]
fn two_windows_with_the_same_title_are_ambiguous() {
    let (main, popup, title) = pair();
    let twin = make_window(&title, WINDOW_EX_STYLE(0));
    assert_eq!(find_popup_hwnd(raw(main), &title, &[]), None);
    assert_eq!(
        find_popup_hwnd(raw(main), &title, &[raw(twin)]),
        Some(raw(popup))
    );
    // SAFETY: all three windows were created on this thread.
    unsafe {
        let _ = DestroyWindow(twin);
        let _ = DestroyWindow(popup);
        let _ = DestroyWindow(main);
    }
}

#[test]
fn adopting_makes_the_popup_owned_and_unlisted() {
    let (main, popup, _) = pair();
    assert!(ex_style(popup) & WS_EX_APPWINDOW.0 != 0, "winit-like start");
    assert!(adopt(raw(popup), raw(main)));

    // SAFETY: reads the owner of a live window.
    assert_eq!(unsafe { GetWindow(popup, GW_OWNER) }.ok(), Some(main));
    let ex = ex_style(popup);
    assert_eq!(ex & WS_EX_APPWINDOW.0, 0, "APPWINDOW cleared");
    assert_eq!(ex & WS_EX_TOOLWINDOW.0, 0, "TOOLWINDOW not set");
    assert_ne!(ex & WS_EX_TOPMOST.0, 0, "topmost is left alone");
    // SAFETY: reads the enabled state of a live window.
    let main_enabled = unsafe { IsWindowEnabled(main) }.as_bool();
    assert!(main_enabled, "the main window stays interactive");
    assert!(!listed_in_alt_tab(ex, true));

    // SAFETY: the main window was created on this thread.
    let _ = unsafe { DestroyWindow(main) };
}

#[test]
fn adopting_twice_is_harmless() {
    let (main, popup, _) = pair();
    assert!(adopt(raw(popup), raw(main)));
    assert!(adopt(raw(popup), raw(main)));
    // SAFETY: reads the owner of a live window.
    assert_eq!(unsafe { GetWindow(popup, GW_OWNER) }.ok(), Some(main));
    assert_eq!(ex_style(popup) & WS_EX_APPWINDOW.0, 0);
    // SAFETY: the main window was created on this thread.
    let _ = unsafe { DestroyWindow(main) };
}

#[test]
fn a_later_style_rewrite_cannot_bring_appwindow_back() {
    let (main, popup, _) = pair();
    assert!(adopt(raw(popup), raw(main)));
    let ex = ex_style(popup);
    // SAFETY: writes the style of a live window of this thread, as winit does on a later update.
    unsafe { SetWindowLongW(popup, GWL_EXSTYLE, (ex | WS_EX_APPWINDOW.0) as i32) };
    let after = ex_style(popup);
    assert_eq!(after & WS_EX_APPWINDOW.0, 0, "the subclass strips it again");
    assert_eq!(after, without_appwindow(after));
    // SAFETY: the main window was created on this thread.
    let _ = unsafe { DestroyWindow(main) };
}

#[test]
fn destroying_the_main_window_destroys_the_owned_popup() {
    let (main, popup, _) = pair();
    assert!(adopt(raw(popup), raw(main)));
    // SAFETY: the main window was created on this thread; an owner takes its owned windows along.
    unsafe {
        let _ = DestroyWindow(main);
        assert!(!IsWindow(Some(popup)).as_bool());
    }
}

#[test]
fn adopting_a_dead_or_null_window_fails() {
    let (main, popup, _) = pair();
    assert!(!adopt(0, raw(main)));
    assert!(!adopt(raw(popup), 0));
    assert!(!adopt(raw(main), raw(main)));
    // SAFETY: both windows were created on this thread.
    unsafe {
        let _ = DestroyWindow(popup);
        assert!(!adopt(raw(popup), raw(main)));
        let _ = DestroyWindow(main);
    }
}

#[test]
fn an_already_owned_popup_is_found_and_adopted_again() {
    // After a title-bar change the popup window survives with its owner; it must be found again.
    let (main, popup, title) = pair();
    assert!(adopt(raw(popup), raw(main)));
    assert_eq!(find_popup_hwnd(raw(main), &title, &[]), Some(raw(popup)));
    assert!(
        adopt(raw(popup), raw(main)),
        "adopting twice still reports owned"
    );
    assert!(!listed_in_alt_tab(ex_style(popup), true));
    // SAFETY: the main window was created on this thread; the owned popup goes with it.
    let _ = unsafe { DestroyWindow(main) };
}

#[test]
fn a_destroyed_popup_is_not_adopted_again() {
    let (main, popup, _title) = pair();
    assert!(adopt(raw(popup), raw(main)));
    // SAFETY: the popup was created on this thread.
    let _ = unsafe { DestroyWindow(popup) };
    assert!(!adopt(raw(popup), raw(main)));
    // SAFETY: the main window was created on this thread.
    let _ = unsafe { DestroyWindow(main) };
}

#[test]
fn a_new_popup_under_its_owner_is_placed_directly_above_it() {
    // The popup is created first, so the main window (created later) is above it; owning does
    // not reorder, placing does.
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let popup = make_window(&format!("camdeck-test-under-popup-{id}"), WS_EX_APPWINDOW);
    let main = make_window(&format!("camdeck-test-under-main-{id}"), WINDOW_EX_STYLE(0));
    assert!(adopt(raw(popup), raw(main)));
    assert!(place_above_owner(raw(popup), raw(main)));
    // SAFETY: reads the z-order neighbour of a live window; the previous window is the one above.
    assert_eq!(unsafe { GetWindow(main, GW_HWNDPREV) }.ok(), Some(popup));
    // SAFETY: the main window was created on this thread; the owned popup goes with it.
    let _ = unsafe { DestroyWindow(main) };
}

#[test]
fn a_topmost_popup_is_not_placed_and_stays_topmost() {
    let (main, popup, _) = pair();
    assert!(adopt(raw(popup), raw(main)));
    assert!(!place_above_owner(raw(popup), raw(main)));
    assert_ne!(ex_style(popup) & WS_EX_TOPMOST.0, 0, "still topmost");
    assert!(!place_above_owner(0, raw(main)));
    assert!(!place_above_owner(raw(popup), 0));
    // SAFETY: the main window was created on this thread; the owned popup goes with it.
    let _ = unsafe { DestroyWindow(main) };
}

/// QC review 1, blocker 2: a second popup goes above the first, not between it and the owner,
/// and a popup that is already above its owner is left where it is.
#[test]
fn a_second_popup_is_placed_above_the_first_and_stays_there() {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    // Created first, so both popups start below the main window.
    let second = make_window(&format!("camdeck-test-second-{id}"), WS_EX_APPWINDOW);
    let first = make_window(&format!("camdeck-test-first-{id}"), WS_EX_APPWINDOW);
    let main = make_window(&format!("camdeck-test-two-main-{id}"), WINDOW_EX_STYLE(0));
    assert!(adopt(raw(first), raw(main)));
    assert!(place_above_owner(raw(first), raw(main)));
    assert!(adopt(raw(second), raw(main)));
    assert!(place_above_owner(raw(second), raw(main)));
    // SAFETY: reads z-order neighbours of live windows; the previous window is the one above.
    let above = |w: HWND| unsafe { GetWindow(w, GW_HWNDPREV) }.ok();
    assert_eq!(
        above(main),
        Some(first),
        "the first popup stays on the owner"
    );
    assert_eq!(above(first), Some(second), "the newer popup goes on top");
    assert!(place_above_owner(raw(second), raw(main)), "already above");
    assert!(place_above_owner(raw(first), raw(main)), "already above");
    assert_eq!(above(first), Some(second), "placing again reorders nothing");
    assert_eq!(above(main), Some(first));
    // SAFETY: the main window was created on this thread; the owned popups go with it.
    let _ = unsafe { DestroyWindow(main) };
}
