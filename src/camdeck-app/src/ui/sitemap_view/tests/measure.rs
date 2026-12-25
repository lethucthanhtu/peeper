//! "Measure turning range" in the side panel: the hint, the question, the progress with Cancel
//! and the result in plain words. Synthetic cameras only; nothing moves.

use std::cell::RefCell;
use std::rc::Rc;

use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use camdeck_core::ids::DeviceId;
use camdeck_sitemap::model::{PanRange, RangeSource};

use super::help::side_pane;
use super::place::scanning::STARTS;
use super::{dev, empty_site, key, live, state_with_map};
use crate::i18n::{self, map::pan_range as words};
use crate::pan_measure::{Failure, Phase};
use crate::state::pan_measure::{MeasureMsg, Outcome, Refusal, Running};
use crate::state::{AppState, Msg};
use crate::ui::sitemap_view::{ViewState, show};
use crate::ui::theme;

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

/// The built map of `state` where camera 0 can turn on its own.
fn rig(state: AppState) -> Rig {
    rig_with(state, vec![dev(0)])
}

/// The built map of `state` where the cameras `ptz` can turn on their own.
fn rig_with(state: AppState, ptz: Vec<DeviceId>) -> Rig {
    let msgs = Rc::new(RefCell::new(Vec::new()));
    let out = Rc::clone(&msgs);
    let mut mem = ViewState {
        ptz,
        ..ViewState::default()
    };
    let site = empty_site();
    let mut harness = egui_kittest::Harness::builder()
        .with_size(egui::vec2(900.0, 900.0))
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui(move |ui| {
            let sent = show(ui, &state, &mut mem, &site);
            out.borrow_mut().extend(sent);
        });
    harness.run();
    Rig { harness, msgs }
}

fn measured() -> PanRange {
    PanRange {
        left_limit: Some(-1.0),
        right_limit: Some(1.0),
        span_deg: Some(340.0),
        left_deg: Some(170.0),
        full_turn: false,
        source: RangeSource::Pictures,
    }
}

#[test]
fn an_unmeasured_camera_gets_the_hint_and_the_button_asks_first() {
    let state = state_with_map(2);
    let mut rig = rig(state);
    rig.harness.get_by_label(&words::unknown("Gate"));
    assert!(
        rig.harness
            .query_by_label(&words::unknown("Yard"))
            .is_none(),
        "a camera that cannot turn gets no hint"
    );
    rig.harness
        .get_by_role_and_label(Role::Button, words::measure_button())
        .click();
    rig.harness.run();
    let sent = rig.sent();
    assert_eq!(
        sent,
        vec![format!("{:?}", Msg::PanMeasure(MeasureMsg::Ask(dev(0))))]
    );
}

#[test]
fn the_question_warns_and_measure_starts() {
    let mut state = state_with_map(1);
    state.pan_measure.asking = Some(dev(0));
    let mut rig = rig(state);
    rig.harness.get_by_label(&words::ask("Gate"));
    rig.harness
        .get_by_role_and_label(Role::Button, words::measure_yes())
        .click();
    rig.harness.run();
    let sent = rig.sent();
    assert_eq!(
        sent,
        vec![format!("{:?}", Msg::PanMeasure(MeasureMsg::Start(dev(0))))]
    );
}

#[test]
fn a_question_cannot_start_while_the_map_is_read_only() {
    let mut state = state_with_map(1);
    state.sitemap.read_only = true;
    state.pan_measure.asking = Some(dev(0));
    let rig = rig(state);
    assert!(
        rig.harness
            .query_by_role_and_label(Role::Button, words::measure_yes())
            .is_none()
    );
    assert!(rig.sent().is_empty());
}

#[test]
fn a_scan_takes_away_the_question_and_the_button() {
    i18n::set_lang(i18n::Lang::En);
    for (what, start) in STARTS {
        for (asking, label) in [
            (Some(dev(0)), words::measure_yes()),
            (None, words::measure_button()),
        ] {
            let mut state = state_with_map(1);
            live(&mut state, 0);
            state.pan_measure.asking = asking;
            let state = Rc::new(RefCell::new(state));
            let mem = ViewState {
                ptz: vec![dev(0)],
                ..ViewState::default()
            };
            let mut rig = side_pane(&state, mem);
            let up = |rig: &super::Rig| {
                let button = rig.harness.query_by_role_and_label(Role::Button, label);
                button.is_some()
            };
            assert!(up(&rig), "{what}: {label}");
            start(&mut state.borrow_mut());
            rig.harness.run();
            assert!(!up(&rig), "{what}: {label}");
        }
    }
}

#[test]
fn a_running_measurement_shows_its_phase_and_cancel() {
    let mut state = state_with_map(1);
    state.pan_measure.running = Some(Running {
        device: dev(0),
        seq: 1,
        phase: Some(Phase::Right),
    });
    let mut rig = rig(state);
    rig.harness
        .get_by_label(&words::progress("Gate", Some(Phase::Right)));
    assert!(
        rig.harness
            .query_by_role_and_label(Role::Button, words::measure_button())
            .is_none(),
        "one camera at a time"
    );
    rig.harness
        .get_by_role_and_label(Role::Button, "Cancel")
        .click();
    rig.harness.run();
    let sent = rig.sent();
    assert_eq!(
        sent,
        vec![format!("{:?}", Msg::PanMeasure(MeasureMsg::Cancel))]
    );
}

#[test]
fn a_failed_measurement_says_why_in_the_panel() {
    let mut state = state_with_map(1);
    state.pan_measure.last = Some(Outcome::Failed {
        device: dev(0),
        failure: Failure::Blind,
    });
    let rig = rig(state);
    rig.harness
        .get_by_label(&words::failed("Gate", &Failure::Blind));
}

#[test]
fn a_refused_measurement_says_why_in_the_panel() {
    let mut state = state_with_map(1);
    state.pan_measure.last = Some(Outcome::Refused(Refusal::Recording));
    let rig = rig(state);
    rig.harness.get_by_label(words::refused(Refusal::Recording));
}

#[test]
fn a_result_stays_visible_when_no_turning_camera_is_on_the_map() {
    let mut state = state_with_map(1);
    state.pan_measure.last = Some(Outcome::Failed {
        device: dev(0),
        failure: Failure::Timeout,
    });
    let rig = rig_with(state, Vec::new());
    rig.harness
        .get_by_label(&words::failed("Gate", &Failure::Timeout));
}

#[test]
fn a_measured_range_is_said_in_plain_words() {
    let mut state = state_with_map(1);
    if let Some(site) = state.sitemap.site.as_mut() {
        assert!(site.set_range(key(0), measured()));
    }
    let rig = rig(state);
    rig.harness
        .get_by_label("Gate turns 340 degrees, left 170, right 170.");
}
