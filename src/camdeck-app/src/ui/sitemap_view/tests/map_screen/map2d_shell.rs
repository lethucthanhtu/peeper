//! The shell of the rebuilt 2D Map screen against its mockup: the header row, the toolbar
//! buttons, the empty headline and the scanning card. Synthetic cameras only.

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use super::super::{effects, state_with};
use super::built_at;
use super::map2d::{analysing, failed};
use crate::i18n::map::map2d;
use crate::i18n::{self, Key, Lang};
use crate::sitemap::SitemapMsg;
use crate::state::AppState;

/// The area actions the header draws next to the toolbar on a built map.
const AREA_ACTIONS: [Key; 3] = [Key::MapNewArea, Key::MapManageAreas, Key::MapBackToGrid];

/// A built map whose re-scan failed: the saved map stays on screen.
fn failed_over_map() -> AppState {
    let mut state = built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]);
    effects(&mut state, SitemapMsg::StartBuild);
    effects(&mut state, SitemapMsg::Failed("x".into()));
    state
}

#[test]
fn the_header_has_only_its_title_while_there_is_no_map_or_a_scan_failed() {
    for (frame, state) in [
        ("empty", state_with(2)),
        ("scanning", analysing()),
        ("failed", failed()),
        ("failed over map", failed_over_map()),
    ] {
        let rig = super::rig(state);
        let h = &rig.harness;
        h.get_by_label(map2d::title());
        for key in AREA_ACTIONS {
            assert!(
                h.query_by_role_and_label(Role::Button, i18n::t(key))
                    .is_none(),
                "{frame}: {key:?}"
            );
        }
        assert!(
            h.query_by_role_and_label(Role::Button, map2d::rescan())
                .is_none(),
            "{frame}: Re-scan"
        );
    }
}

#[test]
fn a_failed_re_scan_offers_retry_in_its_banner_instead_of_re_scan() {
    let mut rig = super::rig(failed_over_map());
    rig.harness
        .get_by_role_and_label(Role::Button, map2d::err_retry())
        .click();
    rig.harness.run();
    let sent = rig.sent();
    assert!(
        sent.iter().any(|m| m.contains("Sitemap(StartBuild)")),
        "{sent:?}"
    );
}

#[test]
fn a_built_map_keeps_its_area_actions_and_re_scan_at_32_px() {
    let rig = super::rig(built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]));
    let h = &rig.harness;
    for key in AREA_ACTIONS {
        h.get_by_role_and_label(Role::Button, i18n::t(key));
    }
    let rescan = h.get_by_role_and_label(Role::Button, map2d::rescan());
    let height = rescan.rect().height();
    assert!((height - 32.0).abs() <= 0.5, "{:?}", rescan.rect());
}

#[test]
fn the_type_sizes_step_from_card_title_to_header_title_to_empty_headline() {
    let rig = super::rig(state_with(2));
    let h = &rig.harness;
    let height = |words: &str| h.get_by_label(words).rect().height();
    let card = height(map2d::how_title());
    let header = height(map2d::title());
    let headline = height(map2d::empty_title());
    // 14 px, 16 px and 20 px text: each line is taller than the one before.
    assert!(
        card < header && header < headline,
        "{card} {header} {headline}"
    );
}

#[test]
fn the_empty_text_wraps_within_420_px() {
    for lang in [Lang::En, Lang::Vi] {
        let state = state_with(2);
        i18n::set_lang(lang);
        let rig = super::rig(state);
        let body = rig.harness.get_by_label(i18n::t(Key::SmEmptyBody));
        assert!(body.rect().width() <= 420.0 + 0.5, "{:?}", body.rect());
    }
}

#[test]
fn the_scanning_card_reads_count_and_percent_over_a_10_px_bar_and_a_32_px_stop() {
    for lang in [Lang::En, Lang::Vi] {
        let state = analysing();
        i18n::set_lang(lang);
        let rig = super::rig(state);
        let h = &rig.harness;
        let count_words = map2d::scan_count_in(lang, 1, 2);
        let count = h.get_by_label(&count_words);
        let percent = h.get_by_label("50%");
        let bar = h.get_by_role(Role::ProgressIndicator);
        assert!(
            (bar.rect().height() - 10.0).abs() <= 0.5,
            "{:?}",
            bar.rect()
        );
        // The count and the percent share the row above the bar.
        assert!(count.rect().max.y <= bar.rect().min.y, "{:?}", count.rect());
        assert!(percent.rect().min.x > count.rect().max.x);
        let stop = h.get_by_role_and_label(Role::Button, map2d::scan_stop_in(lang));
        assert!(
            (stop.rect().height() - 32.0).abs() <= 0.5,
            "{:?}",
            stop.rect()
        );
    }
}
