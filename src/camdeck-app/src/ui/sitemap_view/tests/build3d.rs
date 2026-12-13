//! The first 3D build on the Map screen: what the gate says, the start button and the reason it
//! is off, progress with Cancel, and the end of a run in plain words. Synthetic cameras only;
//! no helper runs, the view only draws a state and sends messages.

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use camdeck_pano::protocol::build3d::{FailReason, Resolution};

use super::{Rig, empty_site, rig, sent, state_with_map};
use crate::build3d::{
    Build3dError, Build3dMsg, Build3dState, Deferral, ProbeError, Profile, Readiness, Refusal,
};
use crate::i18n::map::build3d::{self as say, Word};
use crate::i18n::{self, Lang};
use crate::sitemap::{SitemapMsg, update};
use crate::state::AppState;

const START: &str = "Build 3D map";

fn profile() -> Profile {
    Profile {
        threads: 4,
        resolution: Resolution::Full,
    }
}

/// A map screen after the gate said `readiness`.
fn checked(readiness: Readiness) -> AppState {
    let mut state = state_with_map(2);
    update(
        &mut state,
        SitemapMsg::Build3d(Build3dMsg::Checked(Ok(readiness))),
    );
    state
}

fn ready() -> AppState {
    checked(Readiness::Ready(profile()))
}

fn in_state(mut state: AppState, to: Build3dState) -> AppState {
    state.sitemap.build3d.state = to;
    state
}

fn running(stage: &str, fraction: f32, eta_s: Option<u32>) -> Build3dState {
    Build3dState::Running {
        stage: stage.to_owned(),
        fraction,
        eta_s,
    }
}

fn failed(error: Build3dError) -> Build3dState {
    Build3dState::Failed {
        error,
        peak_memory_bytes: None,
    }
}

fn starts(rig: &Rig) -> usize {
    sent(rig)
        .iter()
        .filter(|m| m.contains("Build3d(Start)"))
        .count()
}

#[test]
fn before_the_gate_answers_the_section_says_it_is_looking_and_start_is_off() {
    let rig = rig(state_with_map(2), empty_site());
    rig.harness.get_by_label(say::t(Word::Checking));
    let start = rig.harness.get_by_role_and_label(Role::Button, START);
    assert!(start.accesskit_node().is_disabled());
}

#[test]
fn the_gate_is_asked_once_when_a_map_first_exists_and_not_before() {
    // No map yet: nothing to build from, so the gate is not asked.
    let mut state = super::state_with(2);
    let none = update(&mut state, SitemapMsg::Build3d(Build3dMsg::Cancel));
    assert!(none.is_empty(), "{none:?}");
    assert_eq!(state.sitemap.build3d.state, Build3dState::Unchecked);
    // The map arrives: the gate is asked, and only once.
    state.sitemap.site = state_with_map(2).sitemap.site;
    let first = update(&mut state, SitemapMsg::Build3d(Build3dMsg::Cancel));
    assert_eq!(
        format!("{first:?}").matches("Build3d(Check)").count(),
        1,
        "{first:?}"
    );
    assert_eq!(state.sitemap.build3d.state, Build3dState::Checking);
    let again = update(&mut state, SitemapMsg::Build3d(Build3dMsg::Cancel));
    assert!(again.is_empty(), "{again:?}");
}

#[test]
fn the_view_never_asks_the_gate_itself() {
    let rig = rig(state_with_map(2), empty_site());
    assert!(
        !sent(&rig).iter().any(|m| m.contains("Build3d(Check)")),
        "{:?}",
        sent(&rig)
    );
}

#[test]
fn a_ready_pc_can_start_and_the_button_sends_start() {
    let mut rig = rig(ready(), empty_site());
    rig.harness.get_by_label(say::t(Word::Ready));
    rig.harness.get_by_label(say::t(Word::Intro));
    let start = rig.harness.get_by_role_and_label(Role::Button, START);
    assert!(!start.accesskit_node().is_disabled());
    start.click_accesskit();
    rig.harness.run();
    assert_eq!(starts(&rig), 1, "{:?}", sent(&rig));
}

#[test]
fn a_refused_pc_gets_the_plain_reason_and_cannot_start() {
    let state = checked(Readiness::Refused(Refusal::TooFewCpus { have: 2, need: 4 }));
    let mut rig = rig(state, empty_site());
    rig.harness
        .get_by_label("This PC has 2 processors; the 3D build needs 4.");
    let start = rig.harness.get_by_role_and_label(Role::Button, START);
    assert!(start.accesskit_node().is_disabled());
    assert_eq!(
        start.accesskit_node().description().as_deref(),
        Some("This PC has 2 processors; the 3D build needs 4.")
    );
    start.click_accesskit();
    rig.harness.run();
    assert_eq!(starts(&rig), 0, "{:?}", sent(&rig));
}

#[test]
fn a_pc_on_battery_is_asked_to_plug_in() {
    let state = checked(Readiness::Deferred(Deferral::OnBattery));
    let rig = rig(state, empty_site());
    rig.harness
        .get_by_label_contains("Plug it in to build the 3D map");
    let start = rig.harness.get_by_role_and_label(Role::Button, START);
    assert!(start.accesskit_node().is_disabled());
}

#[test]
fn a_pc_that_could_not_be_measured_is_not_offered_the_build() {
    let mut state = state_with_map(2);
    update(
        &mut state,
        SitemapMsg::Build3d(Build3dMsg::Checked(Err(ProbeError::Disk))),
    );
    let rig = rig(state, empty_site());
    rig.harness.get_by_label_contains("could not be measured");
    let start = rig.harness.get_by_role_and_label(Role::Button, START);
    assert!(start.accesskit_node().is_disabled());
}

#[test]
fn a_read_only_map_cannot_start() {
    let mut state = ready();
    state.sitemap.read_only = true;
    let mut rig = rig(state, empty_site());
    rig.harness
        .get_by_label(&say::blocker(crate::build3d::Blocker::ReadOnly));
    let start = rig.harness.get_by_role_and_label(Role::Button, START);
    assert!(start.accesskit_node().is_disabled());
    start.click_accesskit();
    rig.harness.run();
    assert_eq!(starts(&rig), 0);
}

#[test]
fn starting_shows_cancel_and_no_start() {
    let state = in_state(ready(), Build3dState::Starting);
    let mut rig = rig(state, empty_site());
    rig.harness.get_by_label(say::t(Word::Starting));
    assert!(rig.harness.query_by_label(START).is_none());
    rig.harness
        .get_by_role_and_label(Role::Button, say::t(Word::Cancel))
        .click_accesskit();
    rig.harness.run();
    assert!(
        sent(&rig).iter().any(|m| m.contains("Build3d(Cancel)")),
        "{:?}",
        sent(&rig)
    );
}

#[test]
fn a_running_build_shows_its_stage_progress_time_left_and_cancel() {
    let state = in_state(ready(), running("geometry", 0.4, Some(130)));
    let mut rig = rig(state, empty_site());
    rig.harness
        .get_by_label("Finding walls and buildings, 40 %");
    rig.harness.get_by_label("About 3 minutes left.");
    let bar = rig
        .harness
        .get_by_role_and_label(Role::ProgressIndicator, say::t(Word::ProgressName));
    assert_eq!(
        bar.accesskit_node().label().as_deref(),
        Some(say::t(Word::ProgressName))
    );
    rig.harness.get_by_label(say::t(Word::CancelHint));
    assert!(rig.harness.query_by_label(START).is_none());
    rig.harness
        .get_by_role_and_label(Role::Button, say::t(Word::Cancel))
        .click_accesskit();
    rig.harness.run();
    assert!(sent(&rig).iter().any(|m| m.contains("Build3d(Cancel)")));
}

#[test]
fn a_stage_the_app_has_no_word_for_is_not_shown_by_its_code() {
    let state = in_state(ready(), running("zz_unknown_stage", 0.0, None));
    let rig = rig(state, empty_site());
    rig.harness.get_by_label("Building the 3D map, 0 %");
    assert!(
        rig.harness
            .query_by_label_contains("zz_unknown_stage")
            .is_none()
    );
}

#[test]
fn saving_the_result_shows_a_note_and_nothing_to_press() {
    let state = in_state(ready(), Build3dState::Installing);
    let rig = rig(state, empty_site());
    rig.harness.get_by_label(say::t(Word::Installing));
    assert!(rig.harness.query_by_label(say::t(Word::Cancel)).is_none());
    assert!(rig.harness.query_by_label(START).is_none());
}

#[test]
fn a_finished_build_says_so() {
    let state = in_state(
        ready(),
        Build3dState::Done {
            peak_memory_bytes: Some(4_000_000_000),
        },
    );
    let rig = rig(state, empty_site());
    rig.harness.get_by_label(say::t(Word::Done));
}

#[test]
fn a_failed_build_says_why_and_that_the_2d_map_is_unchanged() {
    for (error, text) in [
        (Build3dError::Missing, "not installed"),
        (Build3dError::Timeout, "took too long"),
        (Build3dError::Ended, "run out of memory"),
        (Build3dError::Stale, "changed meanwhile"),
        (Build3dError::Failed(Some(FailReason::Io)), "working files"),
    ] {
        let state = in_state(ready(), failed(error.clone()));
        let mut rig = rig(state, empty_site());
        let line = rig.harness.get_by_label_contains(say::t(Word::FailedLead));
        // A plain egui label keeps its text in the AccessKit value.
        let label = line.accesskit_node().value().unwrap_or_default();
        assert!(label.contains(text), "{error:?}: {label}");
        assert!(
            label.contains(say::t(Word::Unchanged)),
            "{error:?}: {label}"
        );
        // The owner can try again.
        let retry = rig
            .harness
            .get_by_role_and_label(Role::Button, say::t(Word::Retry));
        assert!(!retry.accesskit_node().is_disabled());
        retry.click_accesskit();
        rig.harness.run();
        assert_eq!(starts(&rig), 1, "{error:?}");
    }
}

#[test]
fn a_stop_the_owner_asked_for_is_not_called_a_failure_banner_but_keeps_the_progress() {
    let state = in_state(ready(), failed(Build3dError::Cancelled));
    let rig = rig(state, empty_site());
    rig.harness.get_by_label_contains("What is done is kept");
    rig.harness
        .get_by_role_and_label(Role::Button, say::t(Word::Retry));
}

#[test]
fn the_section_speaks_vietnamese_too() {
    let state = checked(Readiness::Refused(Refusal::TooFewCpus { have: 2, need: 4 }));
    let mut state = state;
    state.sitemap.build3d.state =
        Build3dState::Unavailable(Refusal::TooFewCpus { have: 2, need: 4 });
    i18n::set_lang(Lang::Vi);
    let rig = rig(state, empty_site());
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rig.harness.get_by_label(say::t_in(Lang::Vi, Word::Title));
        rig.harness
            .get_by_label("Máy tính này có 2 bộ xử lý; bản đồ 3D cần 4.");
        rig.harness
            .get_by_role_and_label(Role::Button, say::t_in(Lang::Vi, Word::Start));
    }));
    i18n::set_lang(Lang::En);
    assert!(outcome.is_ok());
}

#[test]
fn the_section_adds_no_idle_repaints_in_any_state() {
    let idle = std::time::Duration::MAX;
    for to in [
        Build3dState::Unchecked,
        Build3dState::Starting,
        running("site", 0.5, Some(60)),
        Build3dState::Installing,
        Build3dState::Done {
            peak_memory_bytes: None,
        },
        failed(Build3dError::Timeout),
    ] {
        let state = in_state(ready(), to.clone());
        assert_eq!(super::repaint_delay(&state, &empty_site()), idle, "{to:?}");
    }
}
