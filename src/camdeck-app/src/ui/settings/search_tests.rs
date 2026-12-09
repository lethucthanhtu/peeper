//! Tests of the Settings search box (UX-11): the index, the filter and the jump to a tab.

use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use super::kittest_tests::{Hs, open};
use super::search::{INDEX, find};
use super::*;
use crate::i18n::Lang;

fn hit(section: SettingsSection, key: Key) -> bool {
    INDEX.contains(&(section, key))
}

/// Types `text` into the search box of an open Settings harness and redraws.
fn type_query(h: &mut egui_kittest::Harness<'static, Hs>, text: &str) {
    let hint = i18n::t(Key::SettingsSearchHint);
    let field = h.get_by_role_and_label(Role::TextInput, hint);
    field.focus();
    field.type_text(text);
    h.run();
}

#[test]
fn the_index_lists_each_setting_once_with_a_real_label_in_both_languages() {
    assert!(INDEX.len() >= 30, "the index covers the pages");
    for (i, entry) in INDEX.iter().enumerate() {
        assert!(!INDEX[..i].contains(entry), "{entry:?} is listed twice");
        for lang in [Lang::En, Lang::Vi] {
            assert!(
                !i18n::tr(lang, entry.1).trim().is_empty(),
                "{entry:?} has no text in {lang:?}"
            );
        }
    }
    for section in SettingsSection::ALL {
        assert!(
            INDEX.iter().any(|(s, _)| *s == section),
            "{section:?} has no searchable row"
        );
    }
}

#[test]
fn the_moved_rows_are_found_under_their_new_tabs() {
    assert!(hit(SettingsSection::Video, Key::SettingsEco));
    assert!(hit(SettingsSection::Video, Key::SettingsMuteWhileTalking));
    assert!(hit(SettingsSection::Storage, Key::SettingsDataDir));
    assert!(hit(SettingsSection::Advanced, Key::SettingsMcpControl));
}

#[test]
fn find_matches_any_case_and_every_word() {
    crate::i18n::set_lang(Lang::En);
    assert!(find("").is_empty());
    assert!(find("   ").is_empty());
    assert!(find("zzzz").is_empty());
    assert_eq!(find("ECO"), find("eco"));
    assert!(find("eco").contains(&(SettingsSection::Video, Key::SettingsEco)));
    // Words may come in any order and match across the tab name and the row name.
    let mute = find("talking video mute");
    assert_eq!(
        mute,
        vec![(SettingsSection::Video, Key::SettingsMuteWhileTalking)]
    );
    let log = find("level log");
    assert_eq!(
        log,
        vec![(SettingsSection::Advanced, Key::SettingsLogLevel)]
    );
}

#[test]
fn find_searches_the_tab_name_so_a_tab_lists_its_rows() {
    crate::i18n::set_lang(Lang::En);
    let rows = find("start-up");
    assert!(rows.iter().all(|(s, _)| *s == SettingsSection::Startup));
    assert!(rows.contains(&(SettingsSection::Startup, Key::SettingsRunOnStartup)));
}

#[test]
fn find_follows_the_language() {
    crate::i18n::set_lang(Lang::Vi);
    let vi = find(i18n::t(Key::SettingsEco));
    crate::i18n::set_lang(Lang::En);
    assert!(vi.contains(&(SettingsSection::Video, Key::SettingsEco)));
}

#[test]
fn the_search_box_is_the_first_stop_of_the_tab_list_and_has_a_name() {
    let h = open(SettingsSection::Appearance, |_| {});
    let field = h.get_by_role_and_label(Role::TextInput, i18n::t(Key::SettingsSearchHint));
    let tab = h.get_by_role_and_label(Role::Tab, SettingsSection::Appearance.label());
    assert!(
        field.rect().top() < tab.rect().top(),
        "the box sits above the tabs"
    );
}

#[test]
fn typing_lists_matching_rows_from_other_tabs_and_hides_the_page() {
    let mut h = open(SettingsSection::Appearance, |_| {});
    type_query(&mut h, "eco");
    let title = h.get_by_role_and_label(Role::Heading, i18n::t(Key::SettingsSearchResults));
    assert_eq!(title.accesskit_node().data().level(), Some(1));
    let _ = h.get_by_role_and_label(Role::Button, i18n::t(Key::SettingsEco));
    assert!(
        h.query_by_role_and_label(Role::Switch, i18n::t(Key::SettingsSystemTitleBar))
            .is_none(),
        "the Appearance page is replaced by the results"
    );
    assert_eq!(h.state().mem.section, SettingsSection::Appearance);
}

#[test]
fn clicking_a_result_jumps_to_its_tab_and_clears_the_search() {
    let mut h = open(SettingsSection::Appearance, |_| {});
    type_query(&mut h, "eco");
    h.get_by_role_and_label(Role::Button, i18n::t(Key::SettingsEco))
        .click();
    h.run();
    assert_eq!(h.state().mem.section, SettingsSection::Video);
    assert!(h.state().mem.search.query.is_empty());
    let _ = h.get_by_role_and_label(Role::Switch, i18n::t(Key::SettingsEco));
    let _ = h.get_by_role_and_label(Role::Heading, i18n::t(Key::SettingsVideo));
}

#[test]
fn enter_jumps_to_the_first_result() {
    let mut h = open(SettingsSection::Appearance, |_| {});
    type_query(&mut h, "data folder");
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(h.state().mem.section, SettingsSection::Storage);
    assert!(h.state().mem.search.query.is_empty());
}

#[test]
fn a_search_with_no_match_says_so() {
    let mut h = open(SettingsSection::Appearance, |_| {});
    type_query(&mut h, "zzzz");
    let none = i18n::t(Key::SettingsSearchNone);
    assert!(
        h.query_by_label(none).is_some() || h.query_by_value(none).is_some(),
        "the empty result is explained"
    );
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(
        h.state().mem.section,
        SettingsSection::Appearance,
        "Enter with nothing found stays put"
    );
}

#[test]
fn clearing_the_box_brings_the_page_back() {
    let mut h = open(SettingsSection::Appearance, |_| {});
    type_query(&mut h, "eco");
    h.state_mut().mem.search.query.clear();
    h.run();
    let _ = h.get_by_role_and_label(Role::Heading, i18n::t(Key::SettingsAppearance));
    let _ = h.get_by_role_and_label(Role::Switch, i18n::t(Key::SettingsSystemTitleBar));
}
