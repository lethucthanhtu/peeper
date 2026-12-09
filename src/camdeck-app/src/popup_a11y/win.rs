//! The Windows UI Automation side of popup accessibility.
//!
//! One `accesskit_windows::Adapter` per popup window, kept in a registry that belongs to the UI
//! thread (the adapter is not `Send`, and every popup window lives on that thread). The popup's
//! window procedure forwards `WM_GETOBJECT` and the focus messages to [`handle_wm_getobject`] and
//! [`focus_changed`] (see `popup_owner`); the egui plugin delivers trees through
//! [`WinPlatform`].
//!
//! AccessKit's own `SubclassingAdapter` is not used: it refuses windows that are already visible
//! and would clash with the subclass that `popup_owner` already installs.
//!
//! Raising an event or answering `WM_GETOBJECT` can re-enter the window procedure. Events are
//! raised after the registry borrow ends; `WM_GETOBJECT` needs the adapter itself, so a call that
//! arrives while the registry is borrowed is a no-op instead of a panic (see `with_layers`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use accesskit_windows::{Adapter, LPARAM, LRESULT, WPARAM};
use eframe::egui::accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};

use super::{A11yLink, A11yPlatform};
use crate::popup_owner;

/// A popup window's adapter and the mailbox its requests go to.
struct Layer {
    adapter: Adapter,
    link: Arc<A11yLink>,
}

thread_local! {
    /// The layers of this thread's popup windows, by raw window handle.
    static LAYERS: RefCell<HashMap<isize, Layer>> = RefCell::new(HashMap::new());
}

/// Runs `f` on the registry, unless it is already borrowed further up the stack: UI Automation
/// can re-enter the window procedure while a layer is in use, and a panic there would cross the
/// FFI boundary. A re-entrant call is a no-op (`None`).
fn with_layers<R>(f: impl FnOnce(&mut HashMap<isize, Layer>) -> Option<R>) -> Option<R> {
    LAYERS.with(|cell| {
        cell.try_borrow_mut()
            .ok()
            .and_then(|mut layers| f(&mut layers))
    })
}

/// Runs `f` on the layer of the window `hwnd`, if it has one. The registry is borrowed only for
/// the duration of `f`.
fn with_layer<R>(hwnd: isize, f: impl FnOnce(&mut Layer) -> Option<R>) -> Option<R> {
    with_layers(|layers| layers.get_mut(&hwnd).and_then(f))
}

/// Forwards screen-reader actions (click, focus, ...) to the popup's mailbox.
struct LinkActions(Arc<A11yLink>);

impl ActionHandler for LinkActions {
    fn do_action(&mut self, request: ActionRequest) {
        self.0.push_action(request);
    }
}

/// Answers the first `WM_GETOBJECT` of a window: no tree yet, so ask the popup for one. The
/// adapter answers with a placeholder and takes the real tree from the next update.
struct LinkActivation(Arc<A11yLink>);

impl ActivationHandler for LinkActivation {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.0.request_activation();
        None
    }
}

/// The UI Automation layer of popup windows.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct WinPlatform;

impl A11yPlatform for WinPlatform {
    fn attach(&self, hwnd: isize, link: Arc<A11yLink>) -> bool {
        if !popup_owner::is_live_window(hwnd) {
            return false;
        }
        let focused = popup_owner::is_active_window(hwnd);
        let adapter = Adapter::new(
            popup_owner::hwnd_of(hwnd),
            focused,
            LinkActions(Arc::clone(&link)),
        );
        // `Some(old layer or none)` when stored; `None` only on a re-entrant call.
        let stored = with_layers(|layers| Some(layers.insert(hwnd, Layer { adapter, link })));
        stored.is_some()
    }

    fn update(&self, hwnd: isize, tree: TreeUpdate) {
        let events = with_layer(hwnd, |layer| layer.adapter.update_if_active(|| tree));
        if let Some(events) = events {
            events.raise();
        }
    }

    fn detach(&self, hwnd: isize) {
        forget(hwnd);
    }
}

/// Answers `WM_GETOBJECT` for the popup window `hwnd`; `None` when the window has no layer (or
/// the request is not for its client area), so the caller passes the message on.
pub(crate) fn handle_wm_getobject(hwnd: isize, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    let answer = with_layer(hwnd, |layer| {
        let mut activation = LinkActivation(Arc::clone(&layer.link));
        layer
            .adapter
            .handle_wm_getobject(wparam, lparam, &mut activation)
    });
    answer.map(Into::into)
}

/// Tells the layer of `hwnd` that its window gained or lost the keyboard focus.
pub(crate) fn focus_changed(hwnd: isize, focused: bool) {
    let events = with_layer(hwnd, |layer| {
        layer.adapter.update_window_focus_state(focused)
    });
    if let Some(events) = events {
        events.raise();
    }
}

/// Drops the layer of `hwnd`, if any. Also called when the window is destroyed.
pub(crate) fn forget(hwnd: isize) {
    let removed = with_layers(|layers| layers.remove(&hwnd));
    drop(removed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_made_while_the_registry_is_borrowed_is_a_no_op_not_a_panic() {
        // UI Automation can re-enter the window procedure while a layer is in use.
        LAYERS.with_borrow_mut(|_| {
            assert!(handle_wm_getobject(0x7fff_fff2, WPARAM(0), LPARAM(0)).is_none());
            focus_changed(0x7fff_fff2, true);
            forget(0x7fff_fff2);
        });
    }

    #[test]
    fn a_handle_that_is_not_a_window_gets_no_layer() {
        let link = Arc::new(A11yLink::new(|| {}));
        assert!(!WinPlatform.attach(0x7fff_fff1, link));
        assert!(handle_wm_getobject(0x7fff_fff1, WPARAM(0), LPARAM(0)).is_none());
        // No layer: the other entry points are no-ops.
        focus_changed(0x7fff_fff1, true);
        forget(0x7fff_fff1);
    }
}
