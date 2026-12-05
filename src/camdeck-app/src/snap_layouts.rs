//! Windows 11 Snap Layouts flyout for the egui-drawn Maximize button of the frameless window.
//!
//! Windows shows the flyout only when `WM_NCHITTEST` answers `HTMAXBUTTON` over a button. The main
//! window is frameless and draws its own caption buttons, so this module subclasses the window
//! (the same way winit does for its own needs) and answers for the Maximize button's rect:
//!
//! - `WM_NCHITTEST` over the rect returns `HTMAXBUTTON`, which makes Windows show the flyout.
//! - Once the pointer is over a non-client hit-test result, egui receives no mouse events, so the
//!   hover and pressed state are tracked here ([`NonClientState`]) and drawn by the button.
//! - `WM_NCLBUTTONDOWN` (or `WM_NCLBUTTONDBLCLK`) then `WM_NCLBUTTONUP` over the button maximize
//!   or restore the window.
//! - While no rect is published (the system title bar is on) every message goes to Windows
//!   unchanged, so its own Maximize button works.
//!
//! The UI publishes the button's rect in physical pixels every frame with [`publish`], and
//! withdraws it with [`withdraw`] when the system title bar is on, since then Windows draws the
//! caption buttons itself. The hit-test arithmetic is plain functions ([`decode_point`],
//! [`hits_max_button`]) so it is tested without a window.

use std::cell::{Cell, RefCell};

use eframe::egui;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    HTMAXBUTTON, IsZoomed, SW_MAXIMIZE, SW_RESTORE, ShowWindow, WM_NCDESTROY, WM_NCHITTEST,
    WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE,
};

/// A rectangle in physical pixels, relative to the window's client area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PxRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PxRect {
    /// `rect` (egui points) scaled to physical pixels, rounded outwards to whole pixels: left and
    /// top down, right and bottom up, so the rect never loses a partly covered pixel.
    pub fn from_points(rect: egui::Rect, pixels_per_point: f32) -> Self {
        let scale = |v: f32| v * pixels_per_point;
        Self {
            left: scale(rect.left()).floor() as i32,
            top: scale(rect.top()).floor() as i32,
            right: scale(rect.right()).ceil() as i32,
            bottom: scale(rect.bottom()).ceil() as i32,
        }
    }

    fn is_empty(self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }
}

/// What the non-client messages of the Maximize button have recorded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NonClientState {
    /// The pointer is over the button.
    pub hovered: bool,
    /// The primary button went down on the button and has not come up yet.
    pub pressed: bool,
}

/// The `(x, y)` screen point packed in the `LPARAM` of a mouse message. Each half is a signed
/// 16-bit value (negative on monitors left of or above the primary one).
pub fn decode_point(lparam: isize) -> (i32, i32) {
    let x = i32::from((lparam & 0xFFFF) as u16 as i16);
    let y = i32::from(((lparam >> 16) & 0xFFFF) as u16 as i16);
    (x, y)
}

/// Whether the client-area point `(x, y)` is over the Maximize button. `top_inset` leaves the top
/// rows to the window's resize edge, so the button does not swallow the resize grip.
pub fn hits_max_button(point: (i32, i32), rect: PxRect, top_inset: i32) -> bool {
    !rect.is_empty()
        && point.0 >= rect.left
        && point.0 < rect.right
        && point.1 >= rect.top + top_inset
        && point.1 < rect.bottom
}

// The published rect, the tracked state and the repaint hook. The window procedure runs on the
// thread that owns the window, which is the thread that draws the UI and calls `publish`, so the
// state is thread-local: no locking, and tests on other threads do not disturb each other.
thread_local! {
    static BUTTON: Cell<PxRect> = const { Cell::new(PxRect { left: 0, top: 0, right: 0, bottom: 0 }) };
    static TOP_INSET: Cell<i32> = const { Cell::new(0) };
    static STATE: Cell<NonClientState> = const { Cell::new(NonClientState { hovered: false, pressed: false }) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
    static REPAINT: RefCell<Option<egui::Context>> = const { RefCell::new(None) };
}

/// The id of the subclass; any fixed value will do, it only has to match on removal.
const SUBCLASS_ID: usize = 0xCA3D_0001;

/// Tells the window procedure where the Maximize button is now. `top_inset` (physical pixels) is
/// the strip along the top that stays a resize edge; pass 0 when the window is maximized.
pub fn publish(rect: PxRect, top_inset: i32) {
    BUTTON.set(rect);
    TOP_INSET.set(top_inset);
}

/// The rect last given to [`publish`] (empty after [`withdraw`]).
pub fn published() -> PxRect {
    BUTTON.get()
}

/// Withdraws the button: the window procedure answers nothing for it, and the tracked state resets.
pub fn withdraw() {
    publish(PxRect::default(), 0);
    STATE.set(NonClientState::default());
}

/// The hover and pressed state of the Maximize button from the non-client messages.
pub fn non_client_state() -> NonClientState {
    STATE.get()
}

fn update_state(change: impl FnOnce(&mut NonClientState)) {
    let before = STATE.get();
    let mut after = before;
    change(&mut after);
    if after != before {
        STATE.set(after);
        REPAINT.with_borrow(|ctx| {
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }
}

/// Subclasses the window `hwnd` (once per thread). `ctx` is repainted when the hover or pressed
/// state changes, since egui hears nothing of the pointer over a non-client area.
pub fn install(hwnd: isize, ctx: &egui::Context) {
    if INSTALLED.replace(true) {
        return;
    }
    REPAINT.with_borrow_mut(|slot| *slot = Some(ctx.clone()));
    let hwnd = HWND(hwnd as *mut core::ffi::c_void);
    // SAFETY: `hwnd` is the live main window handle, taken from the eframe frame on the UI
    // thread that owns it; `subclass_proc` has the SUBCLASSPROC signature and stays valid for
    // the life of the process. The subclass is removed again on WM_NCDESTROY.
    let ok = unsafe { SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, 0) };
    if !ok.as_bool() {
        tracing::warn!("could not hook the window for the Snap Layouts flyout");
    }
}

/// [`install`] for the window of `frame`, when it is a Win32 window.
pub fn install_for(frame: &eframe::Frame, ctx: &egui::Context) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if INSTALLED.get() {
        return;
    }
    if let Ok(handle) = frame.window_handle()
        && let RawWindowHandle::Win32(win) = handle.as_raw()
    {
        install(win.hwnd.get(), ctx);
    }
}

/// How far the top resize edge reaches into the Maximize button, in physical pixels: the
/// resize border in points scaled up, and none when the window is maximized (it cannot resize).
pub fn top_inset(border_points: f32, pixels_per_point: f32, maximized: bool) -> i32 {
    if maximized {
        0
    } else {
        (border_points * pixels_per_point).ceil() as i32
    }
}

/// Asks Windows to send `WM_NCMOUSELEAVE` once the pointer leaves the non-client area.
fn track_leave(hwnd: HWND) {
    if TRACKING.replace(true) {
        return;
    }
    let mut event = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE | TME_NONCLIENT,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    // SAFETY: `event` is a fully initialised TRACKMOUSEEVENT with the right `cbSize`; the call
    // only reads it for the duration of the call.
    if unsafe { TrackMouseEvent(&mut event) }.is_err() {
        TRACKING.set(false);
    }
}

/// Whether the screen point in `lparam` is over the published Maximize button of `hwnd`.
fn over_button(hwnd: HWND, lparam: LPARAM) -> bool {
    let rect = published();
    if rect.is_empty() {
        return false;
    }
    let (x, y) = decode_point(lparam.0);
    let mut point = POINT { x, y };
    // SAFETY: `point` is a valid POINT and `hwnd` is the window this procedure runs for.
    if !unsafe { ScreenToClient(hwnd, &mut point) }.as_bool() {
        return false;
    }
    hits_max_button((point.x, point.y), rect, TOP_INSET.get())
}

/// What the window procedure does with a message after [`on_message`] has updated the state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reply {
    /// Hand the message to Windows.
    Default,
    /// Hand it to Windows and ask for `WM_NCMOUSELEAVE`.
    DefaultAndTrackLeave,
    /// Answer it here, so Windows runs no caption-button tracking loop of its own.
    Swallow,
    /// Answer it here and maximize or restore the window.
    SwallowAndToggle,
}

/// The new button state and the reply for a non-client mouse message. `on_button` is whether the
/// hit-test code in `wparam` is `HTMAXBUTTON`; `active` is whether a rect is published. Plain
/// data in and out, so the message handling is tested without a window.
fn on_message(
    msg: u32,
    on_button: bool,
    active: bool,
    state: NonClientState,
) -> (NonClientState, Reply) {
    if msg == WM_NCMOUSELEAVE {
        return (NonClientState::default(), Reply::Default);
    }
    if !active {
        return (state, Reply::Default);
    }
    match msg {
        WM_NCMOUSEMOVE if on_button => (
            NonClientState {
                hovered: true,
                ..state
            },
            Reply::DefaultAndTrackLeave,
        ),
        // Moving off the button cancels a press, as a native caption button does.
        WM_NCMOUSEMOVE => (NonClientState::default(), Reply::Default),
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if on_button => (
            NonClientState {
                pressed: true,
                ..state
            },
            Reply::Swallow,
        ),
        WM_NCLBUTTONUP if on_button => {
            let reply = if state.pressed {
                Reply::SwallowAndToggle
            } else {
                Reply::Swallow
            };
            (
                NonClientState {
                    pressed: false,
                    ..state
                },
                reply,
            )
        }
        _ => (state, Reply::Default),
    }
}

/// The window procedure of the subclass.
unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        WM_NCHITTEST if over_button(hwnd, lparam) => return LRESULT(HTMAXBUTTON as isize),
        WM_NCMOUSEMOVE | WM_NCMOUSELEAVE | WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK
        | WM_NCLBUTTONUP => {
            if msg == WM_NCMOUSELEAVE {
                TRACKING.set(false);
            }
            let on_button = wparam.0 == HTMAXBUTTON as usize;
            let active = !published().is_empty();
            let (state, reply) = on_message(msg, on_button, active, non_client_state());
            update_state(|s| *s = state);
            match reply {
                Reply::Default => {}
                Reply::DefaultAndTrackLeave => track_leave(hwnd),
                Reply::Swallow => return LRESULT(0),
                Reply::SwallowAndToggle => {
                    // SAFETY: `hwnd` is the window this procedure runs for.
                    let cmd = if unsafe { IsZoomed(hwnd) }.as_bool() {
                        SW_RESTORE
                    } else {
                        SW_MAXIMIZE
                    };
                    // SAFETY: as above; ShowWindow only changes the window's show state.
                    let _ = unsafe { ShowWindow(hwnd, cmd) };
                    return LRESULT(0);
                }
            }
        }
        WM_NCDESTROY => {
            // SAFETY: removes the subclass installed by `install` with the same proc and id.
            let _ = unsafe { RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID) };
        }
        _ => {}
    }
    // SAFETY: forwards the unchanged message to the next procedure in the subclass chain.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECT: PxRect = PxRect {
        left: 1000,
        top: 0,
        right: 1046,
        bottom: 44,
    };

    #[test]
    fn a_packed_point_decodes_with_negative_halves() {
        assert_eq!(decode_point((20 << 16) | 10), (10, 20));
        // -5 and -7 as 16-bit halves, as on a monitor left of and above the primary one.
        let packed = ((-7_i32 as u16 as isize) << 16) | (-5_i32 as u16 as isize);
        assert_eq!(decode_point(packed), (-5, -7));
        assert_eq!(decode_point(0), (0, 0));
    }

    #[test]
    fn the_button_rect_scales_to_physical_pixels() {
        let points = egui::Rect::from_min_size(egui::pos2(500.0, 0.0), egui::vec2(46.0, 44.0));
        let px = PxRect::from_points(points, 1.5);
        assert_eq!(
            px,
            PxRect {
                left: 750,
                top: 0,
                right: 819,
                bottom: 66
            }
        );
        assert_eq!(PxRect::from_points(points, 1.0).right, 546);
        // At 125 % the edges fall inside pixels: the rect grows outwards to cover them.
        let odd = egui::Rect::from_min_max(egui::pos2(500.3, 0.3), egui::pos2(546.3, 44.3));
        assert_eq!(
            PxRect::from_points(odd, 1.25),
            PxRect {
                left: 625,
                top: 0,
                right: 683,
                bottom: 56
            }
        );
    }

    const IDLE: NonClientState = NonClientState {
        hovered: false,
        pressed: false,
    };
    const HOVER: NonClientState = NonClientState {
        hovered: true,
        pressed: false,
    };
    const PRESSED: NonClientState = NonClientState {
        hovered: true,
        pressed: true,
    };

    #[test]
    fn with_no_published_button_windows_gets_every_message() {
        // The system title bar is on: its own Maximize button must work, so nothing is swallowed.
        for msg in [
            WM_NCMOUSEMOVE,
            WM_NCLBUTTONDOWN,
            WM_NCLBUTTONDBLCLK,
            WM_NCLBUTTONUP,
        ] {
            assert_eq!(
                on_message(msg, true, false, IDLE),
                (IDLE, Reply::Default),
                "message {msg:#x}"
            );
        }
        assert_eq!(
            on_message(WM_NCMOUSELEAVE, false, false, PRESSED),
            (IDLE, Reply::Default)
        );
    }

    #[test]
    fn a_click_on_the_button_toggles_once() {
        let (s, r) = on_message(WM_NCMOUSEMOVE, true, true, IDLE);
        assert_eq!((s, r), (HOVER, Reply::DefaultAndTrackLeave));
        let (s, r) = on_message(WM_NCLBUTTONDOWN, true, true, s);
        assert_eq!((s, r), (PRESSED, Reply::Swallow));
        let (s, r) = on_message(WM_NCLBUTTONUP, true, true, s);
        assert_eq!((s, r), (HOVER, Reply::SwallowAndToggle));
        // A stray button-up with no press first does nothing.
        assert_eq!(
            on_message(WM_NCLBUTTONUP, true, true, s),
            (HOVER, Reply::Swallow)
        );
    }

    #[test]
    fn a_double_click_toggles_twice_like_the_native_button() {
        let mut state = HOVER;
        let mut toggles = 0;
        for msg in [
            WM_NCLBUTTONDOWN,
            WM_NCLBUTTONUP,
            WM_NCLBUTTONDBLCLK,
            WM_NCLBUTTONUP,
        ] {
            let (s, r) = on_message(msg, true, true, state);
            assert_ne!(r, Reply::Default, "message {msg:#x} reaches Windows");
            toggles += usize::from(r == Reply::SwallowAndToggle);
            state = s;
        }
        assert_eq!(toggles, 2);
    }

    #[test]
    fn moving_off_the_button_cancels_the_press() {
        let (s, r) = on_message(WM_NCMOUSEMOVE, false, true, PRESSED);
        assert_eq!((s, r), (IDLE, Reply::Default));
        // Releasing back over the button after that does not toggle.
        let (_, r) = on_message(WM_NCLBUTTONUP, true, true, s);
        assert_eq!(r, Reply::Swallow);
    }

    #[test]
    fn clicks_elsewhere_in_the_caption_go_to_windows() {
        assert_eq!(
            on_message(WM_NCLBUTTONDOWN, false, true, HOVER),
            (HOVER, Reply::Default)
        );
        assert_eq!(
            on_message(WM_NCLBUTTONUP, false, true, HOVER),
            (HOVER, Reply::Default)
        );
    }

    #[test]
    fn only_points_inside_the_button_hit_it() {
        assert!(hits_max_button((1000, 20), RECT, 0));
        assert!(hits_max_button((1045, 43), RECT, 0));
        assert!(!hits_max_button((999, 20), RECT, 0), "left of it");
        assert!(
            !hits_max_button((1046, 20), RECT, 0),
            "right edge is outside"
        );
        assert!(!hits_max_button((1020, 44), RECT, 0), "below the bar");
        assert!(!hits_max_button((1020, -1), RECT, 0), "above the window");
    }

    #[test]
    fn the_top_rows_stay_a_resize_edge() {
        assert!(!hits_max_button((1020, 3), RECT, 6));
        assert!(!hits_max_button((1020, 5), RECT, 6));
        assert!(hits_max_button((1020, 6), RECT, 6));
        assert!(
            hits_max_button((1020, 3), RECT, 0),
            "no inset when maximized"
        );
    }

    #[test]
    fn the_resize_inset_scales_and_vanishes_when_maximized() {
        assert_eq!(top_inset(6.0, 1.0, false), 6);
        assert_eq!(top_inset(6.0, 1.25, false), 8);
        assert_eq!(top_inset(6.0, 2.0, false), 12);
        assert_eq!(top_inset(6.0, 2.0, true), 0);
    }

    #[test]
    fn an_empty_or_withdrawn_button_hits_nothing() {
        assert!(!hits_max_button((0, 0), PxRect::default(), 0));
        let flat = PxRect {
            left: 10,
            top: 5,
            right: 10,
            bottom: 40,
        };
        assert!(!hits_max_button((10, 20), flat, 0));
    }

    #[test]
    fn publishing_and_withdrawing_round_trip() {
        publish(RECT, 6);
        assert_eq!(published(), RECT);
        assert_eq!(TOP_INSET.get(), 6);
        update_state(|s| {
            s.hovered = true;
            s.pressed = true;
        });
        assert_eq!(
            non_client_state(),
            NonClientState {
                hovered: true,
                pressed: true
            }
        );
        withdraw();
        assert_eq!(published(), PxRect::default());
        assert_eq!(non_client_state(), NonClientState::default());
    }
}
