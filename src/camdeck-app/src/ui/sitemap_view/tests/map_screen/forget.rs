//! The "Forget learned paths" toolbar action: offered with story tracking on, asks in place, and
//! sends `ForgetLearned` only after Forget. Synthetic cameras only.

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use super::built_at;
use crate::i18n::map::map2d;
use crate::i18n::{self, Key};
use crate::state::AppState;

fn tracking(on: bool) -> AppState {
    let mut state = built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]);
    state.settings.detection.story_tracking = on;
    i18n::set_lang(i18n::Lang::En);
    state
}

fn forgot(sent: &[String]) -> bool {
    sent.iter().any(|m| m.contains("Sitemap(ForgetLearned)"))
}

#[test]
fn the_button_is_there_with_story_tracking_on_and_absent_with_it_off() {
    let on = super::rig(tracking(true));
    on.harness
        .get_by_role_and_label(Role::Button, map2d::forget());
    let off = super::rig(tracking(false));
    assert!(
        off.harness
            .query_by_role_and_label(Role::Button, map2d::forget())
            .is_none()
    );
}

#[test]
fn one_click_only_asks_and_sends_nothing() {
    let mut rig = super::rig(tracking(true));
    rig.harness
        .get_by_role_and_label(Role::Button, map2d::forget())
        .click();
    rig.harness.run();
    rig.harness.get_by_label(map2d::forget_ask());
    rig.harness
        .get_by_role_and_label(Role::Button, map2d::forget_yes());
    assert!(
        rig.harness
            .query_by_role_and_label(Role::Button, map2d::forget())
            .is_none(),
        "the question replaces the button"
    );
    assert!(!forgot(&rig.sent()), "{:?}", rig.sent());
}

#[test]
fn forget_sends_forget_learned_and_brings_the_button_back() {
    let mut rig = super::rig(tracking(true));
    rig.harness
        .get_by_role_and_label(Role::Button, map2d::forget())
        .click();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, map2d::forget_yes())
        .click();
    rig.harness.run();
    let sent = rig.sent();
    assert_eq!(
        sent.iter().filter(|m| m.contains("ForgetLearned")).count(),
        1
    );
    rig.harness
        .get_by_role_and_label(Role::Button, map2d::forget());
}

#[test]
fn cancel_sends_nothing() {
    let mut rig = super::rig(tracking(true));
    rig.harness
        .get_by_role_and_label(Role::Button, map2d::forget())
        .click();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::Cancel))
        .click();
    rig.harness.run();
    assert!(!forgot(&rig.sent()), "{:?}", rig.sent());
    rig.harness
        .get_by_role_and_label(Role::Button, map2d::forget());
}

#[test]
fn escape_is_cancel() {
    let mut rig = super::rig(tracking(true));
    rig.harness
        .get_by_role_and_label(Role::Button, map2d::forget())
        .click();
    rig.harness.run();
    rig.harness.key_press(eframe::egui::Key::Escape);
    rig.harness.run();
    assert!(!forgot(&rig.sent()), "{:?}", rig.sent());
    assert!(
        !rig.sent().iter().any(|m| m.contains("CloseMap")),
        "Escape answers the question, it does not close the map: {:?}",
        rig.sent()
    );
    rig.harness
        .get_by_role_and_label(Role::Button, map2d::forget());
}
