//! The rows of the open camera's card: position, heading, field of view and reach, each with its
//! value, how sure the map is, where that came from when the map knows, and only the taps that
//! do something. Synthetic cameras only.

use std::time::Instant;

use eframe::egui::{self, accesskit::Role};
use egui_kittest::kittest::{NodeT, Queryable};

use camdeck_geo::{Method, Source};
use camdeck_sitemap::pose::{CameraPose, PoseState};
use camdeck_sitemap::{View, ViewKey};

use super::{empty_site, key, rig, sent, state_with_map, swept};
use crate::i18n::{self, Lang};
use crate::state::AppState;

fn gate() -> ViewKey {
    ViewKey {
        camera: key(0),
        view: View::Home,
    }
}

/// A map with a measured scale, where `edit` set what the map holds about "Gate", the open card.
fn map(edit: impl FnOnce(&mut CameraPose)) -> AppState {
    let mut state = state_with_map(2);
    let site = state.sitemap.site.as_mut().expect("a built map");
    site.scale.cov = 0.0025;
    let pose = site.cameras.get_mut(&gate()).expect("Gate on the map");
    pose.height_m.cov = 0.01;
    edit(pose);
    // The tracked pose is a copy of the stored one: leave only the stored one to read.
    state.sitemap.poses.remove(&gate());
    state
}

/// Asserts that the card of `state` has a row named `en` in English and `vi` in Vietnamese.
fn row(state: impl Fn() -> AppState, en: &str, vi: &str) {
    for (lang, name) in [(Lang::En, en), (Lang::Vi, vi)] {
        // Making a state sets the app's language, so choose it after.
        let state = state();
        i18n::set_lang(lang);
        let rig = rig(state, empty_site());
        rig.harness.get_by_role_and_label(Role::Label, name);
    }
    i18n::set_lang(Lang::En);
}

#[test]
fn the_position_row_has_the_place_in_metres() {
    row(
        || map(|p| p.xy.value = [0.7, 5.3]),
        "Position: 0.7 ; 5.3 m · Fair · Default",
        "Vị trí: 0,7 ; 5,3 m · Vừa · Mặc định",
    );
}

#[test]
fn an_unsure_scale_gives_no_metres() {
    let state = state_with_map(2);
    let rig = rig(state, empty_site());
    rig.harness.get_by_label("Position: Fair · Default");
    rig.harness.get_by_label("Reach: Unsure · Low · Auto");
}

#[test]
fn the_owner_s_heading_is_100_percent() {
    let state = || {
        map(|p| {
            p.yaw_deg.value = 40.0;
            p.yaw_deg.source = Source::OwnerSet;
        })
    };
    row(
        state,
        "Heading: Facing up · 40° · 100% · Owner",
        "Hướng: Hướng lên · 40° · 100% · Chủ nhà",
    );
    let rig = rig(state(), empty_site());
    assert!(
        rig.harness
            .query_by_label_contains("Confirm heading")
            .is_none()
    );
}

/// The source chip and the level chip painted in the field of view row, in the language `lang`.
fn view_chips(source: Source, cov: f32, lang: Lang) -> [String; 2] {
    let state = map(|p| {
        p.hfov_deg.value = 90.0;
        p.hfov_deg.source = source;
        p.hfov_deg.cov = cov;
    });
    i18n::set_lang(lang);
    let rig = rig(state, empty_site());
    i18n::set_lang(Lang::En);
    let shapes = &rig.harness.output().shapes;
    let painted: Vec<&str> = shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text()),
            _ => None,
        })
        .collect();
    let sources = ["Owner", "Auto", "Chủ nhà", "Tự động"];
    let row = painted
        .iter()
        .position(|t| ["Field of view", "Góc nhìn"].contains(t))
        .expect("the row");
    let at = painted[row..].iter().position(|t| sources.contains(t));
    let at = row + at.expect("the source chip");
    [painted[at].to_owned(), painted[at + 1].to_owned()]
}

#[test]
fn only_the_owner_s_chip_is_painted_as_100_percent() {
    let auto = Source::Auto(Method::Transit);
    for (source, cov, en, vi) in [
        (
            Source::OwnerSet,
            0.0,
            ["Owner", "100%"],
            ["Chủ nhà", "100%"],
        ),
        (auto, 1.0, ["Auto", "Fair"], ["Tự động", "Vừa"]),
        (auto, 1.0e6, ["Auto", "Low"], ["Tự động", "Thấp"]),
    ] {
        assert_eq!(view_chips(source, cov, Lang::En), en);
        assert_eq!(view_chips(source, cov, Lang::Vi), vi);
    }
}

#[test]
fn a_guessed_heading_is_low() {
    row(
        || {
            map(|p| {
                p.yaw_deg.value = 90.0;
                p.yaw_deg.source = Source::Auto(Method::Transit);
            })
        },
        "Heading: Facing right · 90° · Low · Auto",
        "Hướng: Hướng phải · 90° · Thấp · Tự động",
    );
}

#[test]
fn a_camera_that_moved_has_no_heading_to_confirm() {
    let state = || {
        let mut state = map(|_| {});
        let moving = PoseState::Settling {
            since: Instant::now(),
            expect: None,
        };
        state.sitemap.poses.insert(gate(), moving);
        state
    };
    row(state, "Heading: Unsure", "Hướng: Chưa rõ");
    let rig = rig(state(), empty_site());
    assert!(
        rig.harness
            .query_by_label_contains("Confirm heading")
            .is_none()
    );
}

#[test]
fn confirming_a_heading_keeps_it_as_the_owner_s() {
    let state = map(|p| {
        p.yaw_deg.value = 90.0;
        p.yaw_deg.source = Source::Auto(Method::Transit);
    });
    let mut rig = rig(state, empty_site());
    let link = "Confirm heading of Gate";
    rig.harness
        .get_by_role_and_label(Role::Button, link)
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, link)
        .click();
    rig.harness.run();
    let sent = sent(&rig);
    assert!(
        sent.iter().any(|m| m.contains("CameraYaw(90.0)")),
        "{sent:?}"
    );
}

#[test]
fn confirming_field_of_view_and_reach_sends_the_values_on_the_card() {
    let mut fov = rig(
        map(|p| {
            p.hfov_deg.value = 76.0;
            p.hfov_deg.source = Source::Default;
        }),
        empty_site(),
    );
    let confirm_fov = "Confirm field of view of Gate";
    fov.harness
        .get_by_role_and_label(Role::Button, confirm_fov)
        .click();
    fov.harness.run();
    assert!(
        sent(&fov).iter().any(|m| m.contains("CameraHfov(76.0)")),
        "{:?}",
        sent(&fov)
    );

    let state = map(|p| {
        p.hfov_deg.value = 76.0;
        p.hfov_deg.cov = 1.0;
    });
    let expected =
        crate::sitemap::reach_m(&state.sitemap.site.as_ref().expect("a map").cameras[&gate()]);
    let mut reach = rig(state, empty_site());
    let confirm_reach = "Confirm reach of Gate";
    reach
        .harness
        .get_by_role_and_label(Role::Button, confirm_reach)
        .click();
    reach.harness.run();
    assert!(
        sent(&reach)
            .iter()
            .any(|m| m.contains(&format!("CameraReach({expected:.1})"))),
        "{:?}",
        sent(&reach)
    );
}

#[test]
fn a_changed_field_of_view_commits_but_escape_and_bad_values_do_not() {
    let mut changed = rig(map(|_| ()), empty_site());
    changed
        .harness
        .get_by_role_and_label(Role::Button, "Change field of view of Gate")
        .click();
    changed.harness.run();
    let input = changed
        .harness
        .get_by_role_and_label(Role::TextInput, "Field of view for Gate");
    input.focus();
    input.set_text_value_accesskit("72");
    changed.harness.run();
    changed.harness.key_press(egui::Key::Tab);
    changed.harness.run();
    assert!(
        sent(&changed)
            .iter()
            .any(|m| m.contains("CameraHfov(72.0)")),
        "{:?}",
        sent(&changed)
    );

    let mut escaped = rig(map(|_| ()), empty_site());
    escaped
        .harness
        .get_by_role_and_label(Role::Button, "Change reach of Gate")
        .click();
    escaped.harness.run();
    let input = escaped
        .harness
        .get_by_role_and_label(Role::TextInput, "Reach for Gate");
    input.focus();
    input.set_text_value_accesskit("14");
    escaped.harness.key_press(egui::Key::Escape);
    escaped.harness.run();
    assert!(
        !sent(&escaped).iter().any(|m| m.contains("CameraReach")),
        "{:?}",
        sent(&escaped)
    );

    let mut bad = rig(map(|_| ()), empty_site());
    bad.harness
        .get_by_role_and_label(Role::Button, "Change field of view of Gate")
        .click();
    bad.harness.run();
    let input = bad
        .harness
        .get_by_role_and_label(Role::TextInput, "Field of view for Gate");
    input.focus();
    input.set_text_value_accesskit("300");
    bad.harness.run();
    bad.harness.key_press(egui::Key::Tab);
    bad.harness.run();
    bad.harness
        .get_by_label("Enter a field of view from 20° to 130°.");
    assert!(
        !sent(&bad).iter().any(|m| m.contains("CameraHfov")),
        "{:?}",
        sent(&bad)
    );
}

#[test]
fn the_field_of_view_row_is_never_good_without_the_owner() {
    row(
        || {
            map(|p| {
                p.hfov_deg.value = 76.0;
                p.hfov_deg.cov = 1.0;
                p.hfov_deg.source = Source::Default;
            })
        },
        "Field of view: 76° · Fair · Default",
        "Góc nhìn: 76° · Vừa · Mặc định",
    );
}

#[test]
fn owner_set_field_of_view_and_reach_are_good_and_need_no_confirmation() {
    let state = || {
        map(|p| {
            p.hfov_deg.value = 76.0;
            p.hfov_deg.source = Source::OwnerSet;
            p.reach_set_m = Some(14.0);
        })
    };
    row(
        state,
        "Field of view: 76° · 100% · Owner",
        "Góc nhìn: 76° · 100% · Chủ nhà",
    );
    row(
        state,
        "Reach: 14 m · 100% · Owner",
        "Tầm nhìn: 14 m · 100% · Chủ nhà",
    );
    let rig = rig(state(), empty_site());
    assert!(
        rig.harness
            .query_by_label_contains("Confirm field of view")
            .is_none()
    );
    assert!(
        rig.harness
            .query_by_label_contains("Confirm reach")
            .is_none()
    );
}

#[test]
fn the_reach_row_says_the_app_worked_it_out() {
    let state = || {
        map(|p| {
            p.hfov_deg.value = 76.0;
            p.hfov_deg.cov = 1.0;
        })
    };
    let made = state();
    let site = made.sitemap.site.as_ref().expect("a built map");
    let metres = crate::sitemap::reach_m(&site.cameras[&gate()]);
    i18n::set_lang(Lang::En);
    let en = super::super::words::num(metres);
    row(
        state,
        &format!("Reach: {en} m · Fair · Auto"),
        &format!("Tầm nhìn: {} m · Vừa · Tự động", en.replace('.', ",")),
    );
}

#[test]
fn low_scale_hides_reach_value_and_actions() {
    let rig = rig(state_with_map(2), empty_site());
    rig.harness.get_by_label("Reach: Unsure · Low · Auto");
    assert!(
        rig.harness
            .query_by_label_contains("Confirm reach")
            .is_none()
    );
    assert!(
        rig.harness
            .query_by_label_contains("Change reach")
            .is_none()
    );
}

#[test]
fn read_only_map_hides_field_of_view_and_reach_actions() {
    let mut state = map(|_| {});
    state.sitemap.read_only = true;
    let rig = rig(state, empty_site());
    for label in [
        "Confirm field of view of Gate",
        "Change field of view of Gate",
        "Confirm reach of Gate",
        "Change reach of Gate",
    ] {
        assert!(
            rig.harness
                .get_by_role_and_label(Role::Button, label)
                .accesskit_node()
                .is_disabled(),
            "{label} should be disabled"
        );
    }
}

#[test]
fn why_a_fact_is_this_sure_is_a_description_not_more_text() {
    let rig = rig(map(|p| p.xy.value = [0.7, 5.3]), empty_site());
    let h = &rig.harness;
    let why = "The map is measured from this camera.";
    assert!(h.query_by_label(why).is_none(), "not printed in the card");
    let row = h.get_by_role_and_label(Role::Label, "Position: 0.7 ; 5.3 m · Fair · Default");
    assert_eq!(
        row.accesskit_node().data().description(),
        Some(why),
        "still there for a screen reader"
    );
}

#[test]
fn only_a_camera_that_can_turn_says_ptz_in_its_title() {
    use camdeck_core::caps::PtzCaps;
    let turning = |caps| {
        let mut state = map(|_| ());
        state.sitemap.ptz_caps.insert(super::dev(0), caps);
        rig(state, empty_site())
    };
    let presets = PtzCaps {
        presets: true,
        ..PtzCaps::default()
    };
    let is_title = |rig: &super::Rig, name| {
        let title = rig.harness.query_by_role_and_label(Role::Heading, name);
        title.is_some()
    };
    assert!(is_title(&turning(presets), "Gate · PTZ"));
    assert!(is_title(&turning(PtzCaps::default()), "Gate"));
    // Yard can turn, and the card is about Gate.
    let mut state = map(|_| ());
    state.sitemap.ptz_caps.insert(super::dev(1), presets);
    assert!(is_title(&rig(state, empty_site()), "Gate"));
}

#[test]
fn a_camera_that_turns_says_how_far() {
    row(
        || swept(map(|_| ()), 0, 1.0),
        "Turning range: about 90° · Good · Auto",
        "Phạm vi xoay: khoảng 90° · Tốt · Tự động",
    );
    row(
        || swept(map(|_| ()), 0, 0.7),
        "Turning range: about 90° · Fair · Auto",
        "Phạm vi xoay: khoảng 90° · Vừa · Tự động",
    );
}

#[test]
fn a_turning_range_no_scan_measured_well_is_unknown() {
    let unscanned = || {
        let mut state = swept(map(|_| ()), 0, 1.0);
        let site = state.sitemap.site.as_mut().expect("a built map");
        site.reach.clear();
        state
    };
    let (en, vi) = ("Turning range: unknown", "Phạm vi xoay: chưa rõ");
    row(unscanned, en, vi);
    row(|| swept(map(|_| ()), 0, 0.3), en, vi);
}

#[test]
fn a_camera_that_cannot_turn_has_no_turning_range() {
    let mut state = swept(map(|_| ()), 0, 1.0);
    state.sitemap.ptz_caps.clear();
    let rig = rig(state, empty_site());
    assert!(
        rig.harness
            .query_by_label_contains("Turning range")
            .is_none()
    );
}
