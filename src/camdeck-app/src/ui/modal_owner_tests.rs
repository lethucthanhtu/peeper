//! The popup manager against a fake window layer: who owns a new popup window, where it is put,
//! and when the main window gets the focus back (ADR-0048). No window is created.

use std::cell::RefCell;

use super::*;

/// The main window every test popup is owned by.
const MAIN: isize = 100;

/// One window call made by the manager.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Call {
    SetOwner(isize, isize),
    PlaceAbove(isize, isize),
    Reactivate(isize),
}

/// A window layer that finds windows by title in a fixed table and records every call.
#[derive(Default)]
struct FakeOs {
    windows: Vec<(&'static str, isize)>,
    calls: RefCell<Vec<Call>>,
}

impl FakeOs {
    fn with(windows: &[(&'static str, isize)]) -> Self {
        Self {
            windows: windows.to_vec(),
            calls: RefCell::default(),
        }
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.borrow().clone()
    }
}

impl PopupOs for FakeOs {
    fn find_popup(&self, _main: isize, title: &str, exclude: &[isize]) -> Option<isize> {
        self.windows
            .iter()
            .find(|(t, h)| *t == title && !exclude.contains(h))
            .map(|(_, h)| *h)
    }

    fn set_owner(&self, popup: isize, main: isize) -> bool {
        self.calls.borrow_mut().push(Call::SetOwner(popup, main));
        true
    }

    fn place_above_owner(&self, popup: isize, main: isize) {
        self.calls.borrow_mut().push(Call::PlaceAbove(popup, main));
    }

    fn reactivate_owner(&self, main: isize) {
        self.calls.borrow_mut().push(Call::Reactivate(main));
    }
}

/// Draws the popup `kind` titled `title` in the current frame, as `show_window` does.
fn draw(mgr: &mut PopupManager, kind: &str, title: &str) {
    mgr.ensure_active(
        kind,
        None,
        Vec2::new(720.0, 540.0),
        Vec2::new(540.0, 400.0),
        InitialAnchor::CenterParent,
    );
    let _ = mgr.window_level(kind, title);
}

/// A manager with a main window, plus an egui context to run frames on.
fn setup() -> (PopupManager, egui::Context) {
    let mut mgr = PopupManager::default();
    mgr.set_main_hwnd(Some(MAIN));
    (mgr, egui::Context::default())
}

/// Runs one frame: `drawn` lists the popups drawn (kind, title). Returns the viewport commands
/// sent to the main window.
fn frame(
    mgr: &mut PopupManager,
    ctx: &egui::Context,
    os: &FakeOs,
    drawn: &[(&str, &str)],
) -> Vec<egui::ViewportCommand> {
    mgr.begin_frame(&BTreeMap::new(), false, false);
    for (kind, title) in drawn {
        draw(mgr, kind, title);
    }
    let out = ctx.run_logic(&egui::RawInput::default(), |ctx| {
        let _ = mgr.end_frame_with(ctx, os);
    });
    out.viewport_commands
        .get(&egui::ViewportId::ROOT)
        .cloned()
        .unwrap_or_default()
}

#[test]
fn a_new_popup_window_is_owned_by_the_main_window_once() {
    let (mut mgr, ctx) = setup();
    let os = FakeOs::with(&[("Bridges", 7)]);
    for _ in 0..4 {
        frame(&mut mgr, &ctx, &os, &[("bridges", "Bridges")]);
    }
    assert_eq!(
        os.calls(),
        [Call::SetOwner(7, MAIN), Call::PlaceAbove(7, MAIN)],
        "the owner is set once, on the frame the window is found, and never again"
    );
    assert!(mgr.is_adopted("bridges"));
}

#[test]
fn every_new_popup_window_gets_its_own_owner_call() {
    let (mut mgr, ctx) = setup();
    let os = FakeOs::with(&[("Settings", 3), ("Bridges", 7)]);
    frame(&mut mgr, &ctx, &os, &[("settings", "Settings")]);
    frame(
        &mut mgr,
        &ctx,
        &os,
        &[("settings", "Settings"), ("bridges", "Bridges")],
    );
    let owners: Vec<Call> = os
        .calls()
        .into_iter()
        .filter(|c| matches!(c, Call::SetOwner(..)))
        .collect();
    assert_eq!(owners, [Call::SetOwner(3, MAIN), Call::SetOwner(7, MAIN)]);
}

#[test]
fn a_popup_without_a_window_yet_is_not_owned_or_placed() {
    let (mut mgr, ctx) = setup();
    let os = FakeOs::default();
    frame(&mut mgr, &ctx, &os, &[("bridges", "Bridges")]);
    assert!(os.calls().is_empty());
    assert!(!mgr.is_adopted("bridges"));
}

#[test]
fn switching_from_one_popup_to_another_does_not_raise_the_main_window() {
    // Settings > Manage: Settings stops being drawn while the bridges manager opens, in one frame.
    let (mut mgr, ctx) = setup();
    let os = FakeOs::with(&[("Settings", 3), ("Bridges", 7)]);
    frame(&mut mgr, &ctx, &os, &[("settings", "Settings")]);
    let cmds = frame(&mut mgr, &ctx, &os, &[("bridges", "Bridges")]);

    assert!(
        !os.calls().contains(&Call::Reactivate(MAIN)),
        "the main window must not be brought over the new popup: {:?}",
        os.calls()
    );
    assert!(!cmds.contains(&egui::ViewportCommand::Focus), "{cmds:?}");
    assert!(os.calls().contains(&Call::SetOwner(7, MAIN)));
    assert!(os.calls().contains(&Call::PlaceAbove(7, MAIN)));
}

#[test]
fn closing_the_last_popup_hands_the_focus_to_the_main_window() {
    let (mut mgr, ctx) = setup();
    let os = FakeOs::with(&[("Bridges", 7)]);
    frame(&mut mgr, &ctx, &os, &[("bridges", "Bridges")]);
    let cmds = frame(&mut mgr, &ctx, &os, &[]);
    assert_eq!(os.calls().last(), Some(&Call::Reactivate(MAIN)));
    assert!(cmds.contains(&egui::ViewportCommand::Focus), "{cmds:?}");
    assert!(!cmds.contains(&egui::ViewportCommand::Minimized(true)));
}

#[test]
fn hiding_to_the_tray_closes_the_popups_without_a_handoff() {
    let (mut mgr, ctx) = setup();
    let os = FakeOs::with(&[("Bridges", 7)]);
    frame(&mut mgr, &ctx, &os, &[("bridges", "Bridges")]);
    mgr.suppress_handoff();
    let cmds = frame(&mut mgr, &ctx, &os, &[]);
    assert!(!os.calls().contains(&Call::Reactivate(MAIN)));
    assert!(!cmds.contains(&egui::ViewportCommand::Focus));
}

#[test]
fn a_re_verified_window_keeps_its_place() {
    // A title-bar change checks every popup again: the owner is re-applied, the z-order is not.
    let (mut mgr, ctx) = setup();
    let os = FakeOs::with(&[("Bridges", 7)]);
    frame(&mut mgr, &ctx, &os, &[("bridges", "Bridges")]);
    mgr.begin_frame(&BTreeMap::new(), true, false);
    draw(&mut mgr, "bridges", "Bridges");
    let _ = ctx.run_logic(&egui::RawInput::default(), |ctx| {
        let _ = mgr.end_frame_with(ctx, &os);
    });
    assert_eq!(
        os.calls(),
        [
            Call::SetOwner(7, MAIN),
            Call::PlaceAbove(7, MAIN),
            Call::SetOwner(7, MAIN)
        ]
    );
}

mod screen_reader {
    //! Every adopted popup window gets its own screen-reader layer, and loses it on close
    //! (ADR-0065).

    use super::*;
    use crate::popup_a11y::PopupA11y;
    use crate::popup_a11y::test_support::{Call as A11yCall, Fake};

    fn context_with(fake: &Fake) -> egui::Context {
        let ctx = egui::Context::default();
        ctx.add_plugin(PopupA11y::new(fake.clone()));
        ctx
    }

    #[test]
    fn a_popup_kind_has_its_own_stable_viewport_id() {
        assert_eq!(popup_viewport_id("bridges"), popup_viewport_id("bridges"));
        assert_ne!(popup_viewport_id("bridges"), popup_viewport_id("settings"));
        assert_ne!(popup_viewport_id("bridges"), egui::ViewportId::ROOT);
    }

    #[test]
    fn an_adopted_popup_window_gets_one_layer() {
        let (mut mgr, _) = setup();
        let fake = Fake::default();
        let ctx = context_with(&fake);
        let os = FakeOs::with(&[("Bridges", 7)]);
        for _ in 0..3 {
            frame(&mut mgr, &ctx, &os, &[("bridges", "Bridges")]);
        }
        assert_eq!(
            fake.calls(),
            [A11yCall::Attach(7)],
            "attached once, not per frame"
        );
    }

    #[test]
    fn a_popup_waiting_for_its_window_has_no_layer() {
        let (mut mgr, _) = setup();
        let fake = Fake::default();
        let ctx = context_with(&fake);
        frame(
            &mut mgr,
            &ctx,
            &FakeOs::default(),
            &[("bridges", "Bridges")],
        );
        assert!(fake.calls().is_empty());
    }

    #[test]
    fn each_popup_window_gets_its_own_layer() {
        let (mut mgr, _) = setup();
        let fake = Fake::default();
        let ctx = context_with(&fake);
        let os = FakeOs::with(&[("Settings", 3), ("Bridges", 7)]);
        frame(
            &mut mgr,
            &ctx,
            &os,
            &[("settings", "Settings"), ("bridges", "Bridges")],
        );
        let mut calls = fake.calls();
        calls.sort_by_key(|c| format!("{c:?}"));
        assert_eq!(calls, [A11yCall::Attach(3), A11yCall::Attach(7)]);
    }

    #[test]
    fn closing_the_popup_drops_its_layer() {
        let (mut mgr, _) = setup();
        let fake = Fake::default();
        let ctx = context_with(&fake);
        let os = FakeOs::with(&[("Bridges", 7)]);
        frame(&mut mgr, &ctx, &os, &[("bridges", "Bridges")]);
        let _ = fake.calls();
        frame(&mut mgr, &ctx, &os, &[]);
        assert_eq!(fake.calls(), [A11yCall::Detach(7)]);
    }
}
