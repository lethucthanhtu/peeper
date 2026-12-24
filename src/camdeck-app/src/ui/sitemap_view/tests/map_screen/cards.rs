//! The side cards of the built 2D map (map2d rebuild plan, lane C): the summary, the open
//! camera, the tray and the low-confidence card, in both languages, with names that carry their
//! values. Synthetic cameras only.

use camdeck_geo::ConfidenceLabel;
use eframe::egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use super::super::{empty_site, rig, state_with_map, state_with_unlinked_map};
use crate::i18n::map::badge::{self, Word};
use crate::i18n::map::map2d_cards as say;
use crate::i18n::{self, Lang};
use crate::ui::sitemap_view::placed_line;

const BOTH: [Lang; 2] = [Lang::En, Lang::Vi];

#[test]
fn the_summary_counts_the_cameras_placed_and_each_level_in_both_languages() {
    for lang in BOTH {
        // Making a state sets the app's language, so choose it after.
        let state = state_with_unlinked_map(2);
        i18n::set_lang(lang);
        let rig = rig(state, empty_site());
        let h = &rig.harness;
        h.get_by_label(&say::placed_in(lang, 1, 2));
        h.get_by_label(&say::need_look_in(lang, 1));
        for (row, n) in [
            (say::good_rows_in(lang), 0),
            (say::fair_rows_in(lang), 1),
            (say::low_rows_in(lang), 1),
        ] {
            h.get_by_role_and_label(Role::Label, &say::count_a11y(row, n));
        }
    }
    i18n::set_lang(Lang::En);
}

#[test]
fn a_map_with_every_camera_placed_needs_no_look() {
    let rig = rig(state_with_map(2), empty_site());
    let h = &rig.harness;
    h.get_by_label(&say::placed(2, 2));
    assert!(h.query_by_label(&say::need_look(0)).is_none());
    h.get_by_label(&say::count_a11y(say::fair_rows(), 2));
}

#[test]
fn the_low_confidence_card_shows_only_when_the_map_is_unsure() {
    for lang in BOTH {
        // Making a state sets the app's language, so choose it after.
        let state = state_with_unlinked_map(2);
        i18n::set_lang(lang);
        let rig = rig(state, empty_site());
        rig.harness
            .get_by_role_and_label(Role::Heading, say::low_title_in(lang));
        // Only the camera the map starts at is on it, and its cone is dashed.
        rig.harness
            .get_by_label(&say::low_body_in(lang, true, &["Gate".to_owned()]));
    }
    // A measured scale (sure to within 1 %) makes the map sure, so the card goes away.
    let mut state = state_with_map(2);
    if let Some(site) = state.sitemap.site.as_mut() {
        site.scale.value = 1.0;
        site.scale.cov = 0.0001;
    }
    i18n::set_lang(Lang::En);
    let rig = rig(state, empty_site());
    assert!(rig.harness.query_by_label(say::low_title()).is_none());
}

#[test]
fn the_camera_card_names_each_fact_with_its_value_and_each_link_with_the_camera() {
    for lang in BOTH {
        // Making a state sets the app's language, so choose it after.
        let state = state_with_map(2);
        i18n::set_lang(lang);
        let rig = rig(state, empty_site());
        let h = &rig.harness;
        h.get_by_role_and_label(Role::Heading, "Gate");
        let position = badge::t_in(lang, Word::Position);
        let level = super::super::super::words::word(ConfidenceLabel::Fair);
        let value = badge::badge(level, Word::Default);
        h.get_by_role_and_label(Role::Label, &format!("{position}: {value}"));
        h.get_by_role_and_label(Role::Button, &badge::confirm_position("Gate"));
        h.get_by_role_and_label(Role::Button, &badge::change_position("Gate"));
    }
    i18n::set_lang(Lang::En);
}

#[test]
fn the_links_of_a_fact_share_one_line_with_its_pills() {
    for lang in BOTH {
        // Making a state sets the app's language, so choose it after.
        let state = state_with_map(2);
        i18n::set_lang(lang);
        let rig = rig(state, empty_site());
        let h = &rig.harness;
        let level = super::super::super::words::word(ConfidenceLabel::Fair);
        let value = badge::badge(level, Word::Default);
        let position = badge::t_in(lang, Word::Position);
        let whole = format!("{position}: {value}");
        let row = h.get_by_role_and_label(Role::Label, &whole);
        let names = [
            badge::confirm_position("Gate"),
            badge::change_position("Gate"),
        ];
        for name in &names {
            let link = h.get_by_role_and_label(Role::Button, name);
            // The pill line starts right under the label line; a wrapped link sits a pill lower.
            let below = link.rect().top() - row.rect().bottom();
            assert!((0.0..12.0).contains(&below), "{lang:?} {name}: {below}");
            assert!(link.rect().height() >= 32.0, "{lang:?} {name}");
        }
    }
    i18n::set_lang(Lang::En);
}

#[test]
fn confirming_a_position_sends_the_owner_edit() {
    let mut rig = rig(state_with_map(2), empty_site());
    let link = badge::confirm_position("Gate");
    rig.harness
        .get_by_role_and_label(Role::Button, &link)
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, &link)
        .click();
    rig.harness.run();
    let sent = super::super::sent(&rig);
    assert!(
        sent.iter().any(|m| m.contains("CameraPosition")),
        "{sent:?}"
    );
}

#[test]
fn the_tray_lists_only_the_cameras_nothing_links() {
    for lang in BOTH {
        // Making a state sets the app's language, so choose it after.
        let state = state_with_unlinked_map(3);
        i18n::set_lang(lang);
        let rig = rig(state, empty_site());
        let h = &rig.harness;
        h.get_by_label(badge::t_in(lang, Word::Tray));
        let unlinked = |name: &str| format!("{name}: {}", badge::t_in(lang, Word::NotLinked));
        h.get_by_role_and_label(Role::Button, &unlinked("Yard"));
        h.get_by_role_and_label(Role::Button, &unlinked("Shed"));
        // Gate is the camera the map is measured from: it is on the map, not in the tray.
        assert!(
            h.query_by_role_and_label(Role::Button, &unlinked("Gate"))
                .is_none()
        );
    }
    i18n::set_lang(Lang::En);
}

#[test]
fn the_placed_line_counts_like_the_summary_card() {
    for lang in BOTH {
        // Making a state sets the app's language, so choose it after.
        let state = state_with_unlinked_map(3);
        i18n::set_lang(lang);
        let site = state.sitemap.site.clone().expect("a built map");
        // Only Gate is on the map; the two others wait in the tray.
        let line = say::placed_in(lang, 1, 3);
        assert_eq!(placed_line(&site), Some(line.clone()));
        rig(state, empty_site()).harness.get_by_label(&line);
    }
    i18n::set_lang(Lang::En);
}

#[test]
fn a_map_with_no_camera_has_no_placed_line() {
    let mut site = state_with_map(2).sitemap.site.expect("a built map");
    site.cameras.clear();
    assert_eq!(placed_line(&site), None);
}
