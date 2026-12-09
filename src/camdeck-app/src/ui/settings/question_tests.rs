//! Inline "are you sure?" questions never outlive the page they were asked on (QC-1 items 2-4).

use egui_kittest::kittest::Queryable;

use super::kittest_tests::{click_control_switch, open_agents};
use super::*;

fn control_question_shows(h: &egui_kittest::Harness<'static, kittest_tests::Hs>) -> bool {
    h.query_by_label(i18n::t(Key::SettingsMcpControlAsk))
        .is_some()
}

/// Clicks `section` in the tab list (the first node with its name; the page title comes later).
fn click_nav(h: &mut egui_kittest::Harness<'static, kittest_tests::Hs>, section: SettingsSection) {
    h.get_all_by_label(section.label())
        .next()
        .expect("the tab")
        .click();
    h.run();
}

#[test]
fn leaving_the_section_drops_the_agent_control_question() {
    let mut h = open_agents(false);
    click_control_switch(&mut h);
    assert!(control_question_shows(&h));
    click_nav(&mut h, SettingsSection::Appearance);
    click_nav(&mut h, SettingsSection::Advanced);
    assert!(
        !control_question_shows(&h),
        "back on Advanced, nothing is asked"
    );
    assert!(h.state().msgs.is_empty());
}

#[test]
fn reopening_settings_drops_the_agent_control_question() {
    let mut h = open_agents(false);
    click_control_switch(&mut h);
    assert!(control_question_shows(&h));
    h.state_mut().mem.request_focus();
    h.run();
    assert!(!control_question_shows(&h));
}

#[test]
fn clicking_the_open_section_keeps_its_question() {
    let mut h = open_agents(false);
    click_control_switch(&mut h);
    click_nav(&mut h, SettingsSection::Advanced);
    assert!(control_question_shows(&h));
}
