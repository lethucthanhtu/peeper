//! "Sweep PTZ cameras first" on the Map screen: the checkbox, the approval text, the messages
//! that Build map sends, and the progress while the sweep runs. Synthetic cameras only.

use std::cell::RefCell;
use std::rc::Rc;

use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use camdeck_core::caps::{Capabilities, PtzCaps};
use camdeck_core::frame::{DecodedFrame, TileSize};
use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::traits::Preset;
use camdeck_media::path::TileView;

use super::{dev, state_with};
use crate::i18n::{self, scan as words};
use crate::state::scan::ScanEvent;
use crate::state::{AppState, Msg};
use crate::ui::TileSource;
use crate::ui::grid::GridMemory;
use crate::ui::map::sketch::Map2dState;
use crate::ui::sitemap_view::{ViewState, sweep};
use crate::ui::theme;

/// Every camera reports pan, tilt and saved positions; no live video.
struct PtzTiles(bool);

impl TileSource for PtzTiles {
    fn view(&self, _id: &DeviceId) -> Option<TileView> {
        None
    }
    fn take_frame(&self, _id: &DeviceId) -> Option<DecodedFrame> {
        None
    }
    fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
    fn set_target(&self, _id: &DeviceId, _size: TileSize) {}
    fn capabilities(&self, _id: &DeviceId) -> Option<Capabilities> {
        self.0.then(|| Capabilities {
            ptz: Some(PtzCaps {
                continuous: true,
                presets: true,
                ..PtzCaps::default()
            }),
            ..Capabilities::default()
        })
    }
}

fn preset(id: &str) -> Preset {
    Preset {
        id: PresetId::new(id),
        name: format!("Spot {id}"),
        position: None,
    }
}

/// Two cameras; only the first has saved positions, so only it can be swept.
fn state() -> AppState {
    let mut st = state_with(2);
    st.presets.insert(dev(0), vec![preset("1"), preset("2")]);
    st
}

struct Rig {
    harness: egui_kittest::Harness<'static>,
    msgs: Rc<RefCell<Vec<Msg>>>,
}

impl Rig {
    fn sent(&self) -> Vec<String> {
        self.msgs
            .borrow()
            .iter()
            .map(|m| format!("{m:?}"))
            .collect()
    }
}

/// The Map screen of `state` with cameras that report PTZ when `ptz` is true.
fn rig(state: AppState, ptz: bool) -> Rig {
    let msgs = Rc::new(RefCell::new(Vec::new()));
    let out = Rc::clone(&msgs);
    let mut sketch = Map2dState::default();
    let mut site = ViewState::default();
    let mut grid = GridMemory::default();
    let mut harness = egui_kittest::Harness::builder()
        .with_size(egui::vec2(1100.0, 820.0))
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
            crate::ui::map::install(ctx);
        })
        .build_ui(move |ui| {
            let sent = crate::ui::map::show(
                ui,
                &state,
                &PtzTiles(ptz),
                &mut sketch,
                &mut site,
                &mut grid,
            );
            out.borrow_mut().extend(sent);
        });
    harness.run();
    Rig { harness, msgs }
}

const OPTION: &str = "Sweep PTZ cameras first";

#[test]
fn the_option_shows_unticked_and_a_plain_build_sends_a_plain_start() {
    let mut rig = rig(state(), true);
    rig.harness.get_by_role_and_label(Role::CheckBox, OPTION);
    assert!(
        rig.harness
            .query_by_label(words::scan_approval_title())
            .is_none(),
        "the approval text waits for the tick"
    );
    rig.harness
        .get_by_role_and_label(Role::Button, "Build map from cameras")
        .click();
    rig.harness.run();
    let sent = rig.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("Sitemap(StartBuild)"), "{sent:?}");
}

#[test]
fn ticking_shows_the_approval_and_build_sends_approve_then_the_sweep() {
    let mut rig = rig(state(), true);
    rig.harness
        .get_by_role_and_label(Role::CheckBox, OPTION)
        .click();
    rig.harness.run();
    rig.harness.get_by_label(words::scan_approval_title());
    rig.harness.get_by_label(words::sweep_consent());
    rig.harness
        .get_by_role_and_label(Role::Button, "Build map from cameras")
        .click();
    rig.harness.run();
    let sent = rig.sent();
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(sent[0].contains("Scan(Approve)"), "{sent:?}");
    assert!(sent[1].contains("SweepThenBuild"), "{sent:?}");
    assert!(sent[1].contains("synthetic-cam-0"), "{sent:?}");
    assert!(
        !sent[1].contains("synthetic-cam-1"),
        "a camera with no saved positions is not swept: {sent:?}"
    );
}

#[test]
fn an_already_approved_session_is_not_asked_again() {
    let mut st = state();
    crate::state::update(&mut st, Msg::Scan(ScanEvent::Approve));
    assert!(st.scan.approved);
    let mut rig = rig(st, true);
    rig.harness
        .get_by_role_and_label(Role::CheckBox, OPTION)
        .click();
    rig.harness.run();
    assert!(
        rig.harness
            .query_by_label(words::scan_approval_title())
            .is_none()
    );
    rig.harness
        .get_by_role_and_label(Role::Button, "Build map from cameras")
        .click();
    rig.harness.run();
    let sent = rig.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("SweepThenBuild"), "{sent:?}");
}

#[test]
fn without_a_scannable_camera_the_option_is_not_offered() {
    let mut rig = rig(state(), false);
    assert!(
        rig.harness
            .query_by_role_and_label(Role::CheckBox, OPTION)
            .is_none()
    );
    rig.harness
        .get_by_role_and_label(Role::Button, "Build map from cameras")
        .click();
    rig.harness.run();
    let sent = rig.sent();
    assert!(sent[0].contains("Sitemap(StartBuild)"), "{sent:?}");
}

#[test]
fn while_the_sweep_runs_the_screen_says_which_camera_and_cancel_stops_it() {
    let mut st = state();
    crate::state::scan::make_scannable(&mut st, &dev(0));
    let plans = sweep::offer(&st, &PtzTiles(true)).plans;
    assert_eq!(plans.len(), 1);
    crate::state::update(&mut st, Msg::Scan(ScanEvent::Approve));
    crate::state::update(
        &mut st,
        Msg::Sitemap(crate::sitemap::SitemapMsg::SweepThenBuild(plans)),
    );
    assert!(st.sitemap.sweep.is_active());
    let mut rig = rig(st, true);
    rig.harness.get_by_label(words::sweep_title());
    rig.harness.get_by_label("Sweeping camera 1 of 1...");
    rig.harness
        .get_by_role_and_label(Role::Button, i18n::t(i18n::Key::Cancel))
        .click();
    rig.harness.run();
    let sent = rig.sent();
    assert!(sent.iter().any(|m| m.contains("CancelBuild")), "{sent:?}");
}

#[test]
fn after_a_failed_build_the_option_and_its_consent_are_shown_again() {
    let mut st = state();
    crate::state::update(
        &mut st,
        Msg::Sitemap(crate::sitemap::SitemapMsg::Failed("x".into())),
    );
    let mut rig = rig(st, true);
    rig.harness
        .get_by_role_and_label(Role::CheckBox, OPTION)
        .click();
    rig.harness.run();
    rig.harness.get_by_label(words::sweep_consent());
    rig.harness
        .get_by_role_and_label(Role::Button, "Build map from cameras")
        .click();
    rig.harness.run();
    let sent = rig.sent();
    assert!(
        sent.iter().any(|m| m.contains("SweepThenBuild")),
        "{sent:?}"
    );
}
