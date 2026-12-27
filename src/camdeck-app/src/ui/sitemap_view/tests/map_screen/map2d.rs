//! The rebuilt 2D Map screen (map2d rebuild plan, lane A): the header and its Re-scan, the area
//! chips, and the empty, scanning and failed cards, in both languages. Synthetic cameras only.

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use super::super::{effects, key, state_with};
use super::{built_at, make_area, rig};
use crate::i18n::map::map2d;
use crate::i18n::map::predict;
use crate::i18n::map::predict_view;
use crate::i18n::{self, Key, Lang};
use crate::sitemap::SitemapMsg;
use crate::state::{AppState, Msg};

/// A build of two cameras that has looked at one of them.
pub(super) fn analysing() -> AppState {
    let mut state = state_with(2);
    effects(&mut state, SitemapMsg::StartBuild);
    for i in 0..2 {
        let frames = camdeck_sitemap::build::Frames::Day;
        effects(
            &mut state,
            SitemapMsg::Grabbed {
                cam: key(i),
                frames,
            },
        );
    }
    let analysis = Some(Box::new(crate::sitemap::CameraAnalysis::unmeasured(key(0))));
    effects(
        &mut state,
        SitemapMsg::Analysed {
            cam: key(0),
            analysis,
        },
    );
    state
}

/// A build that failed before any map was made.
pub(super) fn failed() -> AppState {
    let mut state = state_with(2);
    crate::state::update(&mut state, Msg::Sitemap(SitemapMsg::Failed("x".into())));
    state
}

#[test]
fn the_empty_map_says_how_it_is_built_with_no_scan_button_in_both_languages() {
    for lang in [Lang::En, Lang::Vi] {
        let state = state_with(2);
        i18n::set_lang(lang);
        let rig = rig(state);
        let h = &rig.harness;
        h.get_by_label(map2d::title_in(lang));
        h.get_by_label(map2d::subtitle_in(lang));
        h.get_by_label(map2d::empty_title_in(lang));
        h.get_by_label(map2d::how_title_in(lang));
        h.get_by_label(map2d::how_auto_in(lang));
        h.get_by_label(i18n::t(Key::SmEmptyHint));
        // No map yet: nothing to scan again, and no button that starts a scan by hand.
        assert!(
            h.query_by_role_and_label(Role::Button, map2d::rescan_in(lang))
                .is_none()
        );
        assert!(h.query_by_label(map2d::err_retry_in(lang)).is_none());
        assert!(rig.sent().iter().all(|m| !m.contains("StartBuild")));
    }
    assert_ne!(map2d::how_title_in(Lang::En), map2d::how_title_in(Lang::Vi));
}

#[test]
fn a_running_scan_names_its_progress_and_stop_cancels_it() {
    for lang in [Lang::En, Lang::Vi] {
        let state = analysing();
        i18n::set_lang(lang);
        let mut rig = rig(state);
        let h = &rig.harness;
        h.get_by_label(map2d::scan_title_in(lang));
        h.get_by_label(map2d::scan_canvas_in(lang));
        h.get_by_label(&map2d::scan_count_in(lang, 1, 2));
        let bar = h.get_by_role(Role::ProgressIndicator);
        assert_eq!(
            bar.accesskit_node().label(),
            Some(map2d::scan_bar_a11y(1, 2))
        );
        // Re-scan is not offered while a scan runs.
        assert!(
            h.query_by_role_and_label(Role::Button, map2d::rescan_in(lang))
                .is_none()
        );
        let stop = h.get_by_role_and_label(Role::Button, map2d::scan_stop_in(lang));
        assert!(stop.rect().height() >= 32.0 - 0.5, "{:?}", stop.rect());
        stop.click();
        rig.harness.run();
        let sent = rig.sent();
        assert!(sent.iter().any(|m| m.contains("CancelBuild")), "{sent:?}");
    }
}

#[test]
fn a_failed_scan_with_no_map_says_so_at_once_and_retry_builds_again() {
    for lang in [Lang::En, Lang::Vi] {
        let state = failed();
        i18n::set_lang(lang);
        let mut rig = rig(state);
        let h = &rig.harness;
        let alert = h.get_by_role(Role::Alert);
        assert_eq!(
            alert.accesskit_node().label(),
            Some(map2d::err_scan_stopped_in(lang).into())
        );
        h.get_by_label(map2d::failed_title_in(lang));
        h.get_by_label(map2d::failed_body_in(lang));
        h.get_by_label(map2d::what_happened_in(lang));
        h.get_by_role_and_label(Role::Button, map2d::err_retry_in(lang))
            .click();
        rig.harness.run();
        let sent = rig.sent();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(sent[0].contains("Sitemap(StartBuild)"), "{sent:?}");
    }
}

#[test]
fn a_built_map_offers_re_scan_and_one_chip_per_area_with_its_count() {
    let far = 40.0;
    for lang in [Lang::En, Lang::Vi] {
        let mut state = built_at([[0.0, 0.0], [2.0, 0.0], [far, far]]);
        make_area(&mut state, "Yard", &[0, 1]);
        i18n::set_lang(lang);
        let mut rig = rig(state);
        let h = &rig.harness;
        let name = map2d::zone_chip("Yard", 2);
        let chip = h.get_by_role_and_label(Role::Button, &name);
        assert!(chip.rect().height() >= 24.0, "{:?}", chip.rect());
        let rescan = h.get_by_role_and_label(Role::Button, map2d::rescan_in(lang));
        assert!(rescan.rect().height() >= 32.0 - 0.5, "{:?}", rescan.rect());
        rescan.click();
        rig.harness.run();
        let sent = rig.sent();
        assert!(
            sent.iter().any(|m| m.contains("Sitemap(StartBuild)")),
            "{sent:?}"
        );
    }
}

#[test]
fn a_chip_opens_the_same_rename_bar_as_the_zone() {
    let mut state = built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]);
    make_area(&mut state, "Yard", &[0, 1]);
    let mut rig = rig(state);
    rig.harness
        .get_by_role_and_label(Role::Button, &map2d::zone_chip("Yard", 2))
        .click();
    rig.harness.run();
    rig.harness.get_by_label(&i18n::areas_rename_a11y("Yard"));
}

#[test]
fn there_are_no_chips_before_a_map_is_built() {
    let rig = rig(state_with(2));
    let chip = map2d::zone_chip("Yard", 2);
    assert!(rig.harness.query_by_label(&chip).is_none());
}

#[test]
fn a_failed_re_scan_keeps_the_saved_map_without_its_chips() {
    let mut state = built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]);
    make_area(&mut state, "Yard", &[0, 1]);
    effects(&mut state, SitemapMsg::StartBuild);
    effects(&mut state, SitemapMsg::Failed("x".into()));
    assert!(state.sitemap.site.is_some());
    let rig = rig(state);
    let h = &rig.harness;
    let chip = map2d::zone_chip("Yard", 2);
    assert!(
        h.query_by_label(&chip).is_none(),
        "no chips after a failure"
    );
    // The saved map is still there, with its zones.
    h.get_by_role_and_label(Role::Button, &i18n::map_area_a11y("Yard", 2));
    // The banner offers Retry, so the header has no Re-scan of its own (mockup frame e-scan).
    h.get_by_role_and_label(Role::Button, map2d::err_retry());
}

#[test]
fn the_picked_chip_says_it_is_selected() {
    let mut state = built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]);
    make_area(&mut state, "Yard", &[0, 1]);
    let mut rig = rig(state);
    let name = map2d::zone_chip("Yard", 2);
    let selected = |rig: &super::Rig| {
        let chip = rig.harness.get_by_role_and_label(Role::Button, &name);
        chip.accesskit_node().is_selected()
    };
    assert_ne!(selected(&rig), Some(true));
    rig.harness
        .get_by_role_and_label(Role::Button, &name)
        .click();
    rig.harness.run();
    assert_eq!(selected(&rig), Some(true));
}

#[test]
fn an_area_chip_paints_its_name_and_a_muted_count_apart() {
    let mut state = built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]);
    make_area(&mut state, "Yard", &[0, 1]);
    let rig = rig(state);
    let words = painted(&rig);
    let ink = |text: &str| words.iter().find(|(t, _)| t == text).map(|(_, ink)| *ink);
    let pal = crate::ui::theme::palette();
    assert_eq!(ink("Yard"), Some(pal.text), "{words:?}");
    assert_eq!(ink(&i18n::areas_camera_count(2)), Some(pal.text_muted));
    assert_eq!(ink(&map2d::zone_chip("Yard", 2)), None, "no joined text");
}

#[test]
fn prediction_switch_is_named_and_sends_the_saved_config_change() {
    let mut rig = rig(built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]));
    let switch = rig
        .harness
        .get_by_role_and_label(Role::Switch, predict_view::switch());
    assert_eq!(
        switch.accesskit_node().toggled(),
        Some(eframe::egui::accesskit::Toggled::True)
    );
    switch.click();
    rig.harness.run();
    let sent = rig.sent();
    assert!(
        sent.iter()
            .any(|message| message.contains("prediction: false")),
        "{sent:?}"
    );
}

#[test]
fn prediction_off_is_visible_and_its_info_popover_returns_focus_after_escape() {
    let mut state = built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]);
    state.settings.detection.story_tracking = true;
    state.settings.map.prediction = false;
    let mut rig = rig(state);
    rig.harness.get_by_label(predict::off());

    let info = rig
        .harness
        .get_by_role_and_label(Role::Button, predict_view::about());
    info.click();
    rig.harness.run();
    rig.harness.get_by_label(predict_view::panel_body());

    rig.harness.key_press(eframe::egui::Key::Escape);
    rig.harness.run();
    assert!(
        rig.harness
            .query_by_label(predict_view::panel_body())
            .is_none(),
        "Escape closes only the prediction popover"
    );
    assert!(
        rig.harness
            .get_by_role_and_label(Role::Button, predict_view::about())
            .is_focused(),
        "Escape returns focus to the info button"
    );
    rig.harness.get_by_label(map2d::title());
    let sent = rig.sent();
    assert!(!sent.iter().any(|m| m.contains("CloseMap")), "{sent:?}");
}

#[test]
fn a_second_click_on_the_info_button_closes_its_popover_and_keeps_the_focus() {
    let mut rig = rig(built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]));
    for open in [true, false, true] {
        let info = rig
            .harness
            .get_by_role_and_label(Role::Button, predict_view::about());
        info.click();
        rig.harness.run();
        let body = rig.harness.query_by_label(predict_view::panel_body());
        assert_eq!(body.is_some(), open);
        if !open {
            let info = rig
                .harness
                .get_by_role_and_label(Role::Button, predict_view::about());
            assert!(info.is_focused(), "closing returns the focus to the button");
        }
    }
}

/// A key press is no click outside the popover, so only the button itself can close it.
#[test]
fn the_keyboard_opens_and_closes_the_info_popover() {
    let mut rig = rig(built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]));
    rig.harness
        .get_by_role_and_label(Role::Button, predict_view::about())
        .focus();
    rig.harness.run();
    for open in [true, false, true] {
        rig.harness.key_press(eframe::egui::Key::Enter);
        rig.harness.run();
        let body = rig.harness.query_by_label(predict_view::panel_body());
        assert_eq!(body.is_some(), open);
    }
}

#[test]
fn the_area_chips_stay_while_the_prediction_is_on() {
    let mut state = built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]);
    make_area(&mut state, "Yard", &[0, 1]);
    state.settings.detection.story_tracking = true;
    for on in [true, false] {
        state.settings.map.prediction = on;
        let rig = rig(state.clone());
        assert_eq!(
            rig.harness.query_by_label(predict::off()).is_none(),
            on,
            "the switch drives the layer"
        );
        rig.harness.get_by_label(&map2d::zone_chip("Yard", 2));
    }
}

/// The texts painted on the last frame, each with its colour.
pub(super) fn painted(rig: &super::Rig) -> Vec<(String, eframe::egui::Color32)> {
    let shapes = &rig.harness.output().shapes;
    let texts = shapes.iter().filter_map(|s| match &s.shape {
        eframe::egui::Shape::Text(t) => {
            let section = t.galley.job.sections.first();
            let ink = section.map_or(t.fallback_color, |s| s.format.color);
            Some((t.galley.text().to_owned(), ink))
        }
        _ => None,
    });
    texts.collect()
}
