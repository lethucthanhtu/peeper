use camdeck_app::sitemap::SitemapMsg;
use camdeck_app::state::{Msg, update};
use camdeck_sitemap::model::OwnerEdit;
use eframe::egui::accesskit::Role;
use eframe::egui::{self, Key};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::super::{Env, apply_msgs, setup_english_dark, whole_window};
use super::{WindowHs, built, step};

const CHANGE_FOV: &str = "Change field of view of Gate";
const CHANGE_REACH: &str = "Change reach of Gate";
const FOV: &str = "Field of view for Gate";
const REACH: &str = "Reach for Gate";

fn set_number(harness: &mut Harness<'_, WindowHs>, text: &str) {
    harness
        .get_by_role_and_label(Role::Button, CHANGE_FOV)
        .click_accesskit();
    step(harness);
    harness.get_by_role_and_label(Role::TextInput, FOV).focus();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, FOV)
        .type_text(text);
    step(harness);
}

fn close_outside_map(harness: &mut Harness<'_, WindowHs>) {
    let _ = update(&mut harness.state_mut().state, Msg::ToggleMap);
    harness.run();
}

fn reopen(harness: &mut Harness<'_, WindowHs>) {
    let _ = update(&mut harness.state_mut().state, Msg::OpenMap);
    step(harness);
}

#[test]
fn a_non_header_close_saves_a_valid_draft_once_and_clears_it_on_reopen() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = whole_window(&env, built(&env.data_dir));
    step(&mut harness);
    set_number(&mut harness, "72.5");

    close_outside_map(&mut harness);
    let edits: Vec<_> = harness
        .state()
        .msgs
        .iter()
        .filter(|msg| {
            matches!(
                msg,
                Msg::Sitemap(SitemapMsg::Edit(_, OwnerEdit::CameraHfov(value)))
                    if *value == 72.5
            )
        })
        .collect();
    assert_eq!(edits.len(), 1, "the valid draft is saved exactly once");
    apply_msgs(&mut harness);
    reopen(&mut harness);
    assert!(
        harness
            .query_by_role_and_label(Role::TextInput, FOV)
            .is_none(),
        "the closed editor must not reappear"
    );
    harness.key_press(Key::Escape);
    step(&mut harness);
    assert!(!harness.state().state.map_open, "Escape belongs to the Map");
}

#[test]
fn a_non_header_close_drops_an_invalid_draft_and_clears_it_on_reopen() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = whole_window(&env, built(&env.data_dir));
    step(&mut harness);
    set_number(&mut harness, "abc");

    close_outside_map(&mut harness);
    assert!(
        harness
            .state()
            .msgs
            .iter()
            .all(|msg| { !matches!(msg, Msg::Sitemap(SitemapMsg::Edit(_, _))) }),
        "invalid text is dropped without an edit"
    );
    apply_msgs(&mut harness);
    reopen(&mut harness);
    assert!(
        harness
            .query_by_role_and_label(Role::TextInput, FOV)
            .is_none(),
        "the invalid editor must not reappear"
    );
    assert!(harness.query_by_label_contains("must be").is_none());
}

#[test]
fn site_loss_ends_the_editor_so_the_next_escape_closes_the_map() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = whole_window(&env, built(&env.data_dir));
    step(&mut harness);
    set_number(&mut harness, "abc");

    let site = harness.state().state.sitemap.site.clone();
    harness.state_mut().state.sitemap.site = None;
    harness.run();
    harness.step();
    assert!(
        harness
            .query_by_role_and_label(Role::TextInput, FOV)
            .is_none(),
        "the editor ends while the site is gone"
    );
    harness.key_press(Key::Escape);
    step(&mut harness);
    assert!(
        !harness.state().state.map_open,
        "Escape closes the Map while the site is still gone"
    );
    harness.state_mut().state.sitemap.site = site;
}

#[test]
fn an_accesskit_confirm_of_the_other_fact_does_not_swallow_the_next_escape() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut state = built(&env.data_dir);
    state.sitemap.site.as_mut().expect("built map").scale.cov = 0.0025;
    let mut harness = whole_window(&env, state);
    step(&mut harness);
    set_number(&mut harness, "72.5");

    harness
        .get_by_role_and_label(Role::Button, "Confirm reach of Gate")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Confirm reach of Gate")
        .click_accesskit();
    harness.run();
    harness.step();
    assert!(
        harness
            .query_by_role_and_label(Role::TextInput, FOV)
            .is_none()
    );
    harness.key_press(Key::Escape);
    step(&mut harness);
    assert!(!harness.state().state.map_open, "Escape closes the Map");
}

#[test]
fn an_accesskit_change_of_the_other_fact_leaves_escape_for_the_new_editor() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut state = built(&env.data_dir);
    state.sitemap.site.as_mut().expect("built map").scale.cov = 0.0025;
    let mut harness = whole_window(&env, state);
    step(&mut harness);
    set_number(&mut harness, "72.5");

    let change_reach = harness.get_by_role_and_label(Role::Button, CHANGE_REACH);
    change_reach.scroll_to_me();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, CHANGE_REACH)
        .click_accesskit();
    harness.run();
    harness.step();
    assert!(
        harness
            .query_by_role_and_label(Role::TextInput, REACH)
            .is_some()
    );
    harness.key_press(Key::Escape);
    step(&mut harness);
    assert!(
        harness
            .query_by_role_and_label(Role::TextInput, REACH)
            .is_none(),
        "the first Escape closes the new editor"
    );
    assert!(harness.state().state.map_open);

    harness.key_press(Key::Escape);
    step(&mut harness);
    assert!(
        !harness.state().state.map_open,
        "the second Escape closes the Map"
    );
}

#[test]
fn an_unfocused_number_editor_gets_escape_before_the_new_area() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = whole_window(&env, built(&env.data_dir));
    step(&mut harness);
    set_number(&mut harness, "abc");
    harness.key_press(Key::Tab);
    step(&mut harness);

    harness
        .get_by_role_and_label(Role::Button, "New area")
        .click_accesskit();
    step(&mut harness);
    let focused = harness.ctx.memory(egui::Memory::focused);
    harness
        .ctx
        .memory_mut(|memory| memory.surrender_focus(focused.expect("new-area field focused")));
    step(&mut harness);

    harness.key_press(Key::Escape);
    step(&mut harness);
    assert!(
        harness
            .query_by_role_and_label(Role::TextInput, FOV)
            .is_none(),
        "the first Escape closes the invalid number editor"
    );
    assert!(
        harness
            .query_by_role_and_label(Role::TextInput, "New area")
            .is_some(),
        "the first Escape leaves New area open"
    );
    assert!(harness.state().state.map_open);

    harness.key_press(Key::Escape);
    step(&mut harness);
    assert!(
        harness
            .query_by_role_and_label(Role::TextInput, "New area")
            .is_none(),
        "the next Escape cancels New area"
    );
    assert!(harness.state().state.map_open);
}
