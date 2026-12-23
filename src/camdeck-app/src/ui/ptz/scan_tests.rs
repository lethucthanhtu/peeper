//! The scan entry, dialog and banner through the real widgets, on a made-up camera and a
//! simulated state. No camera is moved and nothing leaves the test.

use camdeck_config::model::{CameraConfig, Config, Layout};
use camdeck_config::paths::DataDir;
use camdeck_core::caps::{Capabilities, PtzCaps, StreamId};
use camdeck_core::frame::{DecodedFrame, TileSize};
use camdeck_core::ids::{DeviceId, PresetId, PresetKey, ProviderId};
use camdeck_core::traits::Preset;
use camdeck_media::path::TileView;
use eframe::egui::{self, Rect};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::{PtzState, scan, scan_dialog, show as show_ptz};
use crate::actions::Keymap;
use crate::i18n::{self, scan as words};
use camdeck_pano::manifest::{Outcome, ScanMode};

use crate::state::scan::{
    AbortReason, ConfigMode, ScanConfig, ScanEvent, ScanOrigin, ScanPhase, ScanPlan, ScanReport,
    plan,
};
use crate::state::{AppState, Msg, update};
use crate::ui::grid::OverlayCtx;
use crate::ui::modal::PopupManager;
use crate::ui::zoom::TileZoom;
use crate::ui::{TileSource, theme};

fn cam() -> DeviceId {
    DeviceId::lan("cam-1")
}

fn preset(id: &str, name: &str) -> Preset {
    Preset {
        id: PresetId::new(id),
        name: name.into(),
        position: None,
    }
}

/// One camera with positions Gate (1), Yard (2) and Shed (3).
fn state() -> AppState {
    let home = tempfile::tempdir().expect("tempdir");
    let dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    let mut cfg = Config::default();
    cfg.camera.push(CameraConfig::new(
        cam(),
        "Porch",
        ProviderId::lan(),
        PresetKey::new("generic"),
        "192.0.2.10",
    ));
    let mut st = AppState::new(&dir, &cfg, Layout::default());
    st.chosen.insert(cam(), StreamId::Sub);
    st.presets.insert(
        cam(),
        vec![
            preset("1", "Gate"),
            preset("2", "Yard"),
            preset("3", "Shed"),
        ],
    );
    st
}

fn ptz_caps(presets: bool) -> PtzCaps {
    PtzCaps {
        continuous: true,
        presets,
        ..PtzCaps::default()
    }
}

fn caps(presets: bool) -> Capabilities {
    Capabilities {
        ptz: Some(ptz_caps(presets)),
        ..Capabilities::default()
    }
}

/// The plan the dialog would build for the three positions.
fn a_plan() -> ScanPlan {
    let ids: Vec<PresetId> = ["1", "2", "3"].into_iter().map(PresetId::new).collect();
    let cfg = ScanConfig {
        presets: ids.clone(),
        home: ids[0].clone(),
        mode: ConfigMode::Presets { stops: ids },
        hfov_prior_deg: 60.0,
    };
    plan(&ptz_caps(true), &cfg).expect("plan")
}

/// A running, approved scan of the camera.
fn scanning() -> AppState {
    let mut st = state();
    crate::state::scan::make_scannable(&mut st, &cam());
    update(&mut st, Msg::Scan(ScanEvent::Approve));
    update(
        &mut st,
        Msg::Scan(ScanEvent::Start {
            device: cam(),
            plan: a_plan(),
            origin: ScanOrigin::Dialog,
        }),
    );
    assert!(st.scan.is_scanning(&cam()), "the scan runs");
    st
}

fn scan_msgs(msgs: &[Msg]) -> Vec<&ScanEvent> {
    msgs.iter()
        .filter_map(|m| match m {
            Msg::Scan(e) => Some(e),
            _ => None,
        })
        .collect()
}

// ---- the tile: entry and banner ----

struct TileHs {
    state: AppState,
    ptz: PtzState,
    msgs: Vec<Msg>,
}

fn tile_harness(state: AppState, caps: Capabilities, hovered: bool) -> Harness<'static, TileHs> {
    let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(560.0, 760.0));
    let tile = OverlayCtx {
        rect,
        slot: 0,
        hovered,
        selected: hovered,
        focused: false,
        reveal: if hovered { 1.0 } else { 0.0 },
        keyboard: true,
        video_rect: Some(rect),
        zoom: TileZoom::default(),
        video_click: None,
    };
    let hs = TileHs {
        state,
        ptz: PtzState::default(),
        msgs: Vec::new(),
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(560.0, 760.0))
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui_state(
            move |ui, hs: &mut TileHs| {
                let out = show_ptz(
                    ui,
                    &hs.state,
                    &cam(),
                    Some(&caps),
                    &tile,
                    &mut hs.ptz,
                    &Keymap::default(),
                );
                hs.msgs.extend(out);
            },
            hs,
        );
    h.run();
    h
}

fn open_presets(h: &mut Harness<'static, TileHs>) {
    h.get_by_role_and_label(egui::Role::ComboBox, i18n::ptz_preset())
        .click();
    h.run();
}

#[test]
fn the_entry_in_the_presets_popup_opens_the_dialog() {
    let mut h = tile_harness(state(), caps(true), true);
    open_presets(&mut h);
    h.get_by_role_and_label(egui::Role::MenuItem, words::scan_entry())
        .click();
    h.run();
    let sent = scan_msgs(&h.state().msgs);
    assert!(
        matches!(sent.as_slice(), [ScanEvent::OpenDialog(d)] if *d == cam()),
        "{sent:?}"
    );
}

#[test]
fn the_entry_is_hidden_when_the_camera_cannot_be_scanned() {
    let st = state();
    let ready = caps(true);
    assert_eq!(
        scan::entry(&st, &cam(), Some(&ready), 3),
        Some(scan::Entry::Ready)
    );
    // No presets: the camera cannot park, so there is no Presets popup to put the entry in.
    assert_eq!(scan::entry(&st, &cam(), Some(&caps(false)), 3), None);
    assert_eq!(
        scan::entry(&st, &cam(), Some(&Capabilities::default()), 3),
        None
    );
    assert_eq!(scan::entry(&st, &cam(), None, 3), None);
    let h = tile_harness(st, caps(false), true);
    assert!(
        h.query_by_role_and_label(egui::Role::ComboBox, i18n::ptz_preset())
            .is_none()
    );
}

#[test]
fn the_entry_is_hidden_when_one_position_cannot_make_a_scan() {
    let mut st = state();
    st.presets.insert(cam(), vec![preset("1", "Gate")]);
    let no_sweep = Capabilities {
        ptz: Some(PtzCaps {
            continuous: false,
            presets: true,
            ..PtzCaps::default()
        }),
        ..Capabilities::default()
    };
    let mut h = tile_harness(st, no_sweep, true);
    open_presets(&mut h);
    assert!(
        h.query_by_role_and_label(egui::Role::MenuItem, words::scan_entry())
            .is_none()
    );
}

#[test]
fn the_banner_shows_while_scanning_even_with_the_chrome_hidden() {
    let h = tile_harness(scanning(), caps(true), false);
    h.get_by_label(words::scan_banner());
    h.get_by_role_and_label(egui::Role::Button, words::scan_stop());
    h.get_by_label_contains(words::scan_phase(ScanPhase::Moving));
    assert!(
        h.query_by_role_and_label(egui::Role::ComboBox, i18n::ptz_preset())
            .is_none(),
        "the chrome is hidden"
    );
}

#[test]
fn no_banner_without_a_scan() {
    let h = tile_harness(state(), caps(true), true);
    assert!(h.query_by_label(words::scan_banner()).is_none());
}

#[test]
fn stop_on_the_banner_sends_stop() {
    let mut h = tile_harness(scanning(), caps(true), false);
    h.get_by_role_and_label(egui::Role::Button, words::scan_stop())
        .click();
    h.run();
    let sent = scan_msgs(&h.state().msgs);
    assert!(matches!(sent.as_slice(), [ScanEvent::Stop]), "{sent:?}");
}

// ---- the dialog ----

/// A tile source that only knows the camera's capabilities.
struct Tiles(Capabilities);

impl TileSource for Tiles {
    fn view(&self, _id: &DeviceId) -> Option<TileView> {
        None
    }
    fn take_frame(&self, _id: &DeviceId) -> Option<DecodedFrame> {
        None
    }
    fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
    fn set_target(&self, _id: &DeviceId, _size: TileSize) {}
    fn capabilities(&self, _id: &DeviceId) -> Option<Capabilities> {
        Some(self.0.clone())
    }
}

struct DialogHs {
    state: AppState,
    popups: PopupManager,
    sent: Vec<ScanEvent>,
}

/// The dialog open on the camera. The messages it sends reach the state, like in the app.
fn dialog_harness() -> Harness<'static, DialogHs> {
    let mut st = state();
    crate::state::scan::make_scannable(&mut st, &cam());
    update(&mut st, Msg::Scan(ScanEvent::OpenDialog(cam())));
    let tiles = Tiles(caps(true));
    let hs = DialogHs {
        state: st,
        popups: PopupManager::default(),
        sent: Vec::new(),
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(640.0, 760.0))
        .allow_missing_glyphs()
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui_state(
            move |ui, hs: &mut DialogHs| {
                let out = scan_dialog::show(ui.ctx(), &hs.state, &tiles, &mut hs.popups);
                for msg in out {
                    if let Msg::Scan(event) = msg {
                        hs.sent.push(event.clone());
                        update(&mut hs.state, Msg::Scan(event));
                    }
                }
            },
            hs,
        );
    h.run();
    h
}

fn is_disabled(h: &Harness<'static, DialogHs>, label: &str) -> bool {
    h.get_by_role_and_label(egui::Role::Button, label)
        .accesskit_node()
        .is_disabled()
}

#[test]
fn the_dialog_shows_the_choices_the_summary_and_the_approval() {
    let h = dialog_harness();
    assert!(h.get_all_by_label(words::scan_title()).count() >= 1);
    h.get_by_label_contains("Gate");
    h.get_by_label_contains("Yard");
    h.get_by_role_and_label(egui::Role::ComboBox, words::scan_home());
    h.get_by_label_contains(words::scan_approval_manual());
    h.get_by_role_and_label(egui::Role::Button, words::scan_approve());
    let cost = a_plan().summary();
    h.get_by_label_contains(&words::scan_summary(cost.moves, cost.secs, 1));
}

#[test]
fn start_is_disabled_until_the_scan_is_approved() {
    let h = dialog_harness();
    assert!(is_disabled(&h, words::scan_start()));
}

#[test]
fn approving_sends_approve_and_unlocks_start() {
    let mut h = dialog_harness();
    h.get_by_role_and_label(egui::Role::Button, words::scan_approve())
        .click();
    h.run();
    let sent: Vec<&ScanEvent> = h.state().sent.iter().collect();
    assert!(matches!(sent.as_slice(), [ScanEvent::Approve]), "{sent:?}");
    assert!(!is_disabled(&h, words::scan_start()));
    assert!(
        h.query_by_role_and_label(egui::Role::Button, words::scan_approve())
            .is_none(),
        "the approval is asked once"
    );
}

#[test]
fn start_sends_the_plan_of_the_choices() {
    let mut h = dialog_harness();
    h.get_by_role_and_label(egui::Role::Button, words::scan_approve())
        .click();
    h.run();
    h.get_by_role_and_label(egui::Role::Button, words::scan_start())
        .click();
    h.run();
    let sent: Vec<&ScanEvent> = h.state().sent.iter().collect();
    let started = sent.iter().find_map(|e| match e {
        ScanEvent::Start {
            device,
            plan,
            origin,
        } => Some((device, plan, *origin)),
        _ => None,
    });
    let (device, started, origin) = started.expect("a Start was sent");
    assert_eq!(*device, cam());
    assert_eq!(started.summary(), a_plan().summary());
    assert_eq!(origin, ScanOrigin::Dialog);
    assert!(h.state().state.scan.is_scanning(&cam()), "the scan began");
}

#[test]
fn cancel_closes_the_dialog() {
    let mut h = dialog_harness();
    h.get_by_role_and_label(egui::Role::Button, i18n::cancel())
        .click();
    h.run();
    let sent: Vec<&ScanEvent> = h.state().sent.iter().collect();
    assert!(
        matches!(sent.as_slice(), [ScanEvent::CloseDialog]),
        "{sent:?}"
    );
    assert!(h.state().state.scan.dialog.is_none());
}

#[test]
fn unticking_every_position_leaves_start_disabled_even_when_approved() {
    let mut h = dialog_harness();
    h.get_by_role_and_label(egui::Role::Button, words::scan_approve())
        .click();
    h.run();
    for name in ["Gate", "Yard", "Shed"] {
        h.get_by_label_contains(name).click();
        h.run();
    }
    assert!(is_disabled(&h, words::scan_start()));
}

/// The last scan of [`cam`], stopped, with the given park result and whether the camera
/// answered the return-home command.
fn stopped_report(parked: Option<bool>, home_answered: bool) -> ScanReport {
    ScanReport {
        device: cam(),
        mode: ScanMode::Preset,
        outcome: Outcome::Aborted,
        abort_reason: Some(AbortReason::Stopped),
        failure: None,
        home_preset: 1,
        frames: Vec::new(),
        skipped_steps: Vec::new(),
        stitch: None,
        moves: 2,
        park_skipped: false,
        parked,
        home_answered,
        budget_cut: false,
    }
}

/// The two park lines the dialog shows, in order: "may not be home", "could not be checked".
fn park_lines_with(parked: Option<bool>, home_answered: bool) -> (bool, bool) {
    let mut h = dialog_harness();
    h.state_mut().state.scan.last_report = Some(stopped_report(parked, home_answered));
    h.run();
    (
        status_shown(&h, words::scan_park_failed()),
        status_shown(&h, words::scan_park_unchecked()),
    )
}

#[test]
fn a_failed_park_warns_that_the_camera_may_not_be_home() {
    assert_eq!(park_lines_with(Some(false), true), (true, false));
    assert_eq!(park_lines_with(Some(false), false), (true, false));
}

#[test]
fn a_park_confirmed_by_a_picture_shows_no_park_line() {
    assert_eq!(park_lines_with(Some(true), true), (false, false));
}

#[test]
fn an_answered_park_that_was_not_checked_says_so() {
    assert_eq!(park_lines_with(None, true), (false, true));
}

#[test]
fn an_unanswered_park_with_no_result_shows_no_park_line() {
    assert_eq!(park_lines_with(None, false), (false, false));
}

/// A status line carries its text as the node value, after the word for its severity.
fn status_shown(h: &Harness<'static, DialogHs>, text: &str) -> bool {
    h.query_by(|n| {
        n.role() == egui::accesskit::Role::Status && n.value().is_some_and(|v| v.contains(text))
    })
    .is_some()
}
