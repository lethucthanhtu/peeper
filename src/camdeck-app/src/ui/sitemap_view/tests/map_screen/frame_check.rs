//! What the rendered frames of the automatic scan got wrong (ADR-0078): the promise on the empty
//! map, the area chips over a failed re-scan, and the bare "What happened" card. Synthetic
//! cameras only.

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use super::super::{effects, state_with};
use super::map2d::{failed, painted};
use super::{built_at, make_area, rig};
use crate::i18n::map::{map2d, map2d_sweep};
use crate::i18n::scan as text;
use crate::i18n::{self, Key, Lang};
use crate::sitemap::SitemapMsg;

/// The sentence of a failed scan that left no result, as the user must read it.
const NO_RESULT: [(Lang, &str); 2] = [
    (
        Lang::En,
        "No camera was placed on the map. Peeper has no details about each camera from this scan.",
    ),
    (
        Lang::Vi,
        "Chưa có camera nào được đặt lên bản đồ. Peeper không có chi tiết về từng camera trong lần quét này.",
    ),
];

/// The texts painted on the last frame.
fn texts(rig: &super::Rig) -> Vec<String> {
    painted(rig).into_iter().map(|(text, _)| text).collect()
}

#[test]
fn the_empty_map_says_that_cameras_may_turn_and_only_that_pictures_stay() {
    let said = [
        (
            Lang::En,
            ["may turn by themselves", "Pictures stay on this PC"],
            ["Nothing moves", "nothing leaves"],
        ),
        (
            Lang::Vi,
            ["có thể tự xoay", "Ảnh chụp ở lại máy này"],
            ["Không camera nào bị di chuyển", "không có gì rời khỏi"],
        ),
    ];
    for (lang, promises, stale) in said {
        let state = state_with(2);
        i18n::set_lang(lang);
        let screen = texts(&rig(state)).join("\n");
        for words in promises {
            assert!(screen.contains(words), "{lang:?} lacks {words:?}: {screen}");
        }
        for words in stale {
            assert!(!screen.contains(words), "{lang:?} says {words:?}");
        }
    }
}

#[test]
fn an_area_picked_over_a_failed_re_scan_can_be_let_go() {
    let mut state = built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]);
    make_area(&mut state, "Yard", &[0, 1]);
    effects(&mut state, SitemapMsg::StartBuild);
    effects(&mut state, SitemapMsg::Failed("x".into()));
    let mut rig = rig(state);
    // There are no chips over a failed re-scan, so the area is picked on the map itself.
    rig.harness
        .get_by_role_and_label(Role::Button, &i18n::map_area_a11y("Yard", 2))
        .click_accesskit();
    rig.harness.run();
    let rename = i18n::areas_rename_a11y("Yard");
    rig.harness.get_by_label(&rename);
    rig.harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::Close))
        .click();
    rig.harness.run();
    assert!(rig.harness.query_by_label(&rename).is_none());
}

#[test]
fn a_failed_scan_with_no_result_says_so_under_what_happened() {
    for (lang, no_result) in NO_RESULT {
        let state = failed();
        assert_eq!(state.sitemap.build.summary().total(), 0);
        i18n::set_lang(lang);
        let rig = rig(state);
        let screen = texts(&rig);
        for words in [map2d::what_happened_in(lang), no_result] {
            assert!(
                screen.iter().any(|t| t == words),
                "{lang:?} lacks {words:?}"
            );
        }
    }
}

#[test]
fn a_failed_scan_with_a_result_shows_only_the_result() {
    for (lang, no_result) in NO_RESULT {
        let mut state = failed();
        state.sitemap.retry.waiting = true;
        i18n::set_lang(lang);
        let rig = rig(state);
        rig.harness
            .get_by_role_and_label(Role::Button, i18n::t(Key::Cancel));
        let none = rig.harness.query_by_label(no_result);
        assert!(none.is_none(), "{lang:?}");
    }
}

#[test]
fn a_scan_that_fell_back_and_failed_shows_only_the_fallback() {
    for (lang, no_result) in NO_RESULT {
        i18n::set_lang(lang);
        let mut state = state_with(2);
        effects(&mut state, SitemapMsg::SweepThenBuild(Vec::new()));
        effects(&mut state, SitemapMsg::Failed("x".into()));
        let why = state.sitemap.sweep.note().expect("a fallback");
        let rig = rig(state);
        rig.harness.get_by_label(&text::sweep_fallback(why));
        let none = rig.harness.query_by_label(no_result);
        assert!(none.is_none(), "{lang:?}");
    }
}

#[test]
fn a_failed_scan_over_a_saved_map_says_the_old_map_is_shown() {
    for lang in [Lang::En, Lang::Vi] {
        let mut state = built_at([[0.0, 0.0], [2.0, 0.0], [4.0, 0.0]]);
        state.sitemap.build = Default::default();
        effects(&mut state, SitemapMsg::Failed("x".into()));
        i18n::set_lang(lang);
        let bare = texts(&rig(state)).join("\n");
        for words in [
            map2d::err_scan_stopped(),
            map2d::failed_title(),
            map2d_sweep::kept_after_failure(),
        ] {
            assert!(bare.contains(words), "{lang:?} lacks {words:?}: {bare}");
        }
        for words in [map2d::what_happened(), map2d::failed_body()] {
            assert!(!bare.contains(words), "{lang:?} says {words:?}");
        }
    }
    i18n::set_lang(Lang::En);
}

#[test]
fn a_failed_scan_over_a_saved_map_says_what_happened_when_it_knows() {
    let mut state = built_at([[0.0, 0.0], [2.0, 0.0], [4.0, 0.0]]);
    effects(&mut state, SitemapMsg::SweepThenBuild(Vec::new()));
    effects(&mut state, SitemapMsg::Failed("x".into()));
    let why = state.sitemap.sweep.note().expect("a fallback");
    let rig = rig(state);
    rig.harness.get_by_label(&text::sweep_fallback(why));
    let screen = texts(&rig);
    assert!(screen.iter().any(|t| t == map2d::what_happened()));
}
