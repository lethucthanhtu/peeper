//! PTZ cameras on the Map screen while no map is built (ADR-0078): no sweep option, a screen that
//! only tells it is open and leaves every move to the app, a plain retry after a failed build,
//! and the progress while a sweep runs. Synthetic cameras only.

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

use super::{dev, live, state_with};
use crate::i18n::map::map2d;
use crate::i18n::{self, scan as words};
use crate::state::scan::{ConfigMode, ScanConfig, ScanEvent, ScanPlan, plan};
use crate::state::{AppState, Msg};
use crate::ui::TileSource;
use crate::ui::grid::GridMemory;
use crate::ui::map::sketch::Map2dState;
use crate::ui::sitemap_view::ViewState;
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

pub(super) fn preset(id: &str) -> Preset {
    Preset {
        id: PresetId::new(id),
        name: format!("Spot {id}"),
        position: None,
    }
}

/// Two cameras; only the first has saved positions, so only it can be swept.
pub(super) fn state() -> AppState {
    let mut st = state_with(2);
    st.presets.insert(dev(0), vec![preset("1"), preset("2")]);
    st
}

struct Rig {
    harness: egui_kittest::Harness<'static>,
    msgs: Rc<RefCell<Vec<Msg>>>,
}

impl Rig {
    /// What the screen sent, without its `MapShown`: this state never changes, so the screen
    /// tells that it is open on every frame.
    fn sent(&self) -> Vec<String> {
        self.msgs
            .borrow()
            .iter()
            .filter(|m| !super::is_shown(m))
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
const BUILD: &str = "Build map from cameras";

/// Whether any sent message would move a camera: a scan, a sweep or a PTZ command.
fn moves_a_camera(sent: &[String]) -> bool {
    sent.iter()
        .any(|m| m.contains("Scan(") || m.contains("SweepThenBuild") || m.contains("Ptz("))
}

/// A sweep plan over the two saved positions of camera 0.
pub(super) fn a_plan() -> ScanPlan {
    let caps = PtzCaps {
        continuous: true,
        presets: true,
        ..PtzCaps::default()
    };
    let cfg = ScanConfig {
        presets: vec![PresetId::new("1"), PresetId::new("2")],
        home: PresetId::new("1"),
        mode: ConfigMode::Presets {
            stops: vec![PresetId::new("2")],
        },
        hfov_prior_deg: 60.0,
    };
    plan(&caps, &cfg).expect("a plan")
}

#[test]
fn the_map_screen_offers_no_sweep_and_no_build_button() {
    let rig = rig(state(), true);
    assert!(
        rig.harness
            .query_by_role_and_label(Role::CheckBox, OPTION)
            .is_none()
    );
    assert!(
        rig.harness
            .query_by_role_and_label(Role::Button, BUILD)
            .is_none()
    );
    assert!(rig.sent().is_empty(), "{:?}", rig.sent());
}

#[test]
fn a_live_ptz_camera_sends_map_shown_and_a_plain_build_and_nothing_that_moves_a_camera() {
    let mut st = state();
    crate::state::scan::make_scannable(&mut st, &dev(0));
    live(&mut st, 0);
    let rig = rig(st, true);
    let sent = rig.sent();
    assert!(rig.msgs.borrow().first().is_some_and(super::is_shown));
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("Sitemap(StartBuild)"), "{sent:?}");
    assert!(!moves_a_camera(&sent), "{sent:?}");
}

#[test]
fn after_a_failed_build_the_retry_is_a_plain_build() {
    let mut st = state();
    crate::state::scan::make_scannable(&mut st, &dev(0));
    crate::state::update(
        &mut st,
        Msg::Sitemap(crate::sitemap::SitemapMsg::Failed("x".into())),
    );
    let mut rig = rig(st, true);
    assert!(
        rig.harness
            .query_by_role_and_label(Role::CheckBox, OPTION)
            .is_none()
    );
    // The failure banner's Retry (map2d rebuild plan, lane A: frame e-scan).
    rig.harness
        .get_by_role_and_label(Role::Button, map2d::err_retry())
        .click();
    rig.harness.run();
    let sent = rig.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("Sitemap(StartBuild)"), "{sent:?}");
}

#[test]
fn while_the_sweep_runs_the_screen_says_which_camera_and_stop_ends_it() {
    let mut st = state();
    crate::state::scan::make_scannable(&mut st, &dev(0));
    crate::state::update(&mut st, Msg::Scan(ScanEvent::Approve));
    crate::state::update(
        &mut st,
        Msg::Sitemap(crate::sitemap::SitemapMsg::SweepThenBuild(vec![(
            dev(0),
            a_plan(),
        )])),
    );
    assert!(st.sitemap.sweep.is_active());
    let mut rig = rig(st, true);
    rig.harness.get_by_label(words::sweep_title());
    rig.harness.get_by_label("Sweeping Gate, camera 1 of 1...");
    rig.harness
        .get_by_role_and_label(Role::Button, map2d::scan_stop())
        .click();
    rig.harness.run();
    let sent = rig.sent();
    assert!(sent.iter().any(|m| m.contains("CancelBuild")), "{sent:?}");
}
