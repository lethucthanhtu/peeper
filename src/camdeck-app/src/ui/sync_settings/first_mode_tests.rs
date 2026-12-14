//! The Easy or Strict choice on the sign-in form: nothing picked, the Google button waits for a
//! pick, the radios are reachable by keyboard, and the pick goes into the sign-in message.

use egui::accesskit::{Role, Toggled};
use egui_kittest::kittest::{NodeT, Queryable};

use super::kittest_tests::open;
use super::*;
use crate::i18n::Lang;
use crate::i18n::sync_mode as words;

fn google_enabled(h: &egui_kittest::Harness<'static, super::kittest_tests::Hs>) -> bool {
    !h.get_by_role_and_label(Role::Button, i18n::t(Key::SyncSignInGoogle))
        .accesskit_node()
        .is_disabled()
}

fn toggled(h: &egui_kittest::Harness<'static, super::kittest_tests::Hs>, name: &str) -> bool {
    h.get_by_role_and_label(Role::RadioButton, name)
        .accesskit_node()
        .data()
        .toggled()
        == Some(Toggled::True)
}

#[test]
fn nothing_is_picked_and_the_google_button_waits_for_a_pick() {
    let mut h = open(|_| {});
    assert!(
        !toggled(&h, words::mode_easy_in(Lang::En))
            && !toggled(&h, words::mode_strict_in(Lang::En))
    );
    assert!(!google_enabled(&h), "no pick, no sign-in");
    h.get_by_role_and_label(Role::Button, i18n::t(Key::SyncSignInGoogle))
        .click();
    h.run();
    assert!(h.state().sent.is_empty(), "a disabled button sends nothing");
    // The costs and the line about an existing account are on screen before the button.
    let button = h
        .get_by_role_and_label(Role::Button, i18n::t(Key::SyncSignInGoogle))
        .rect();
    for line in [
        words::mode_choose_in(Lang::En),
        words::mode_easy_hint_in(Lang::En),
        words::mode_strict_hint_in(Lang::En),
        words::mode_strict_cost_in(Lang::En),
        words::mode_existing_keeps_in(Lang::En),
    ] {
        // The group carries the same words as the visible label, so pick the text node.
        let text = h.get_by_role_and_label(Role::Label, line);
        assert!(text.rect().top() < button.top(), "{line:?}");
    }
}

fn description(
    h: &egui_kittest::Harness<'static, super::kittest_tests::Hs>,
    role: Role,
    name: &str,
) -> Option<String> {
    h.get_by_role_and_label(role, name)
        .accesskit_node()
        .description()
}

#[test]
fn a_screen_reader_hears_each_cost_and_why_the_button_waits() {
    let mut h = open(|_| {});
    assert!(
        h.query_by(|n| n.role() == Role::RadioGroup
            && n.label().as_deref() == Some(words::mode_choose_in(Lang::En)))
            .is_some(),
        "the two radios sit in one labelled group"
    );
    let easy = description(&h, Role::RadioButton, words::mode_easy_in(Lang::En)).unwrap();
    assert!(
        easy.contains(words::mode_easy_hint_in(Lang::En)),
        "{easy:?}"
    );
    let strict = description(&h, Role::RadioButton, words::mode_strict_in(Lang::En)).unwrap();
    for line in [
        words::mode_strict_hint_in(Lang::En),
        words::mode_strict_cost_in(Lang::En),
    ] {
        assert!(strict.contains(line), "{strict:?}");
    }
    let google = i18n::t(Key::SyncSignInGoogle);
    assert_eq!(
        description(&h, Role::Button, google).as_deref(),
        Some(words::mode_pick_first_in(Lang::En))
    );
    h.get_by_role_and_label(Role::RadioButton, words::mode_easy_in(Lang::En))
        .click();
    h.run();
    assert_eq!(
        description(&h, Role::Button, google),
        None,
        "no reason once a mode is picked"
    );
}

#[test]
fn a_picked_mode_enables_the_button_and_goes_into_the_sign_in_message() {
    for (name, sent) in [
        (words::mode_strict_in(Lang::En), "SyncSignIn(Strict)"),
        (words::mode_easy_in(Lang::En), "SyncSignIn(Easy)"),
    ] {
        let mut h = open(|_| {});
        h.get_by_role_and_label(Role::RadioButton, name).click();
        h.run();
        assert!(toggled(&h, name), "{name} is picked");
        assert!(google_enabled(&h));
        h.get_by_role_and_label(Role::Button, i18n::t(Key::SyncSignInGoogle))
            .click();
        h.run();
        assert_eq!(h.state().sent, vec![sent.to_owned()]);
    }
}

#[test]
fn the_radios_are_reached_and_picked_with_the_keyboard() {
    let mut h = open(|_| {});
    let mut reached = false;
    for _ in 0..40 {
        h.key_press(egui::Key::Tab);
        h.run();
        let focused = h
            .query_by(|n| n.is_focused())
            .map(|n| n.accesskit_node().role());
        if focused == Some(Role::RadioButton)
            && h.get_by_role_and_label(Role::RadioButton, words::mode_easy_in(Lang::En))
                .accesskit_node()
                .is_focused()
        {
            reached = true;
            break;
        }
    }
    assert!(reached, "Tab reaches the Easy radio");
    h.key_press(egui::Key::Space);
    h.run();
    assert!(toggled(&h, words::mode_easy_in(Lang::En)), "Space picks it");
    assert!(google_enabled(&h));
}

#[test]
fn a_signed_in_account_shows_no_choice() {
    let h = open(|s| super::kittest_tests::keys_state(s, crate::sync_flow::KeyOutcome::Ready));
    assert!(h.query_by_label(words::mode_choose_in(Lang::En)).is_none());
    assert!(
        h.query_by_label(words::mode_existing_keeps_in(Lang::En))
            .is_none()
    );
}
