//! The rows of the open camera's card: position, heading, field of view and reach, each with its
//! value, how sure the map is, where that came from when the map knows, and only the taps that
//! do something. Synthetic cameras only.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use eframe::egui::{self, Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::{NodeT, Queryable};

use camdeck_geo::{Method, Source};
use camdeck_sitemap::pose::{CameraPose, PoseState};
use camdeck_sitemap::{View, ViewKey};

use super::{empty_site, key, rig, sent, state_with_map, swept};
use crate::i18n::{self, Lang};
use crate::state::{AppState, Msg};
use crate::ui::sitemap_view::ViewState;
use crate::ui::theme;

struct DraftRig {
    harness: egui_kittest::Harness<'static>,
    state: Rc<RefCell<AppState>>,
    memory: Rc<RefCell<ViewState>>,
    messages: Rc<RefCell<Vec<Msg>>>,
}

fn draft_rig(initial: AppState) -> DraftRig {
    i18n::set_lang(Lang::En);
    let state = Rc::new(RefCell::new(initial));
    let memory = Rc::new(RefCell::new(ViewState::default()));
    let messages = Rc::new(RefCell::new(Vec::new()));
    let (state_ui, memory_ui, messages_ui) =
        (Rc::clone(&state), Rc::clone(&memory), Rc::clone(&messages));
    let site = empty_site();
    let mut harness = egui_kittest::Harness::builder()
        .with_size(egui::vec2(900.0, 640.0))
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui(move |ui| {
            let sent =
                super::super::show(ui, &state_ui.borrow(), &mut memory_ui.borrow_mut(), &site);
            messages_ui.borrow_mut().extend(sent);
        });
    harness.run();
    DraftRig {
        harness,
        state,
        memory,
        messages,
    }
}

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
            p.hfov_deg.value = 76.4;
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
        sent(&fov).iter().any(|m| m.contains("CameraHfov(76.4)")),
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
fn an_out_of_range_stored_field_of_view_has_change_but_no_confirm() {
    let rig = rig(
        map(|p| {
            p.hfov_deg.value = 150.0;
            p.hfov_deg.source = Source::Default;
        }),
        empty_site(),
    );
    assert!(
        rig.harness
            .query_by_role_and_label(Role::Button, "Confirm field of view of Gate")
            .is_none()
    );
    assert!(
        rig.harness
            .query_by_role_and_label(Role::Button, "Change field of view of Gate")
            .is_some()
    );
}

fn open_number(harness: &mut egui_kittest::Harness<'static>, fact: &str) {
    harness
        .get_by_role_and_label(Role::Button, &format!("Change {fact} of Gate"))
        .scroll_to_me();
    harness
        .get_by_role_and_label(Role::Button, &format!("Change {fact} of Gate"))
        .click();
    harness.run();
    let label = match fact {
        "field of view" => "Field of view for Gate",
        "reach" => "Reach for Gate",
        _ => panic!("unknown camera fact"),
    };
    assert!(
        harness
            .get_by_role_and_label(Role::TextInput, label)
            .is_focused(),
        "Change focuses the number field"
    );
}

#[test]
fn confirming_while_change_is_open_cancels_the_draft_and_sends_one_exact_edit() {
    let mut rig = rig(
        map(|p| {
            p.hfov_deg.value = 76.4;
            p.hfov_deg.source = Source::Default;
        }),
        empty_site(),
    );
    open_number(&mut rig.harness, "field of view");
    replace_number(&mut rig.harness, "Field of view for Gate", "72.5");
    rig.harness
        .get_by_role_and_label(Role::Button, "Confirm field of view of Gate")
        .click();
    rig.harness.run();
    let edits: Vec<_> = sent(&rig)
        .into_iter()
        .filter(|m| m.contains("CameraHfov"))
        .collect();
    assert_eq!(edits.len(), 1, "{edits:?}");
    assert!(edits[0].contains("CameraHfov(76.4)"), "{edits:?}");
    assert!(
        rig.harness
            .query_by_role_and_label(Role::TextInput, "Field of view for Gate")
            .is_none()
    );
}

fn replace_number(harness: &mut egui_kittest::Harness<'static>, label: &str, value: &str) {
    harness
        .get_by_role_and_label(Role::TextInput, label)
        .focus();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    harness.key_press(Key::Backspace);
    harness.run();
    if !value.is_empty() {
        harness
            .get_by_role_and_label(Role::TextInput, label)
            .type_text(value);
        harness.run();
    }
}

#[test]
fn clear_then_enter_or_blur_shows_an_error_without_saving() {
    for enter in [true, false] {
        let mut rig = rig(map(|_| ()), empty_site());
        open_number(&mut rig.harness, "field of view");
        let label = "Field of view for Gate";
        replace_number(&mut rig.harness, label, "");
        rig.harness
            .key_press(if enter { Key::Enter } else { Key::Tab });
        rig.harness.run();
        rig.harness
            .get_by_label("Enter a field of view from 20° to 130°.");
        let input = rig.harness.get_by_role_and_label(Role::TextInput, label);
        assert_eq!(
            input.accesskit_node().description(),
            Some("Enter a field of view from 20° to 130°.".to_owned())
        );
        assert!(
            !sent(&rig).iter().any(|m| m.contains("CameraHfov")),
            "{:?}",
            sent(&rig)
        );
    }
}

#[test]
fn invalid_text_and_out_of_range_text_show_the_same_accessible_error() {
    for value in ["abc", "300"] {
        let mut rig = rig(map(|_| ()), empty_site());
        open_number(&mut rig.harness, "field of view");
        replace_number(&mut rig.harness, "Field of view for Gate", value);
        rig.harness.key_press(Key::Tab);
        rig.harness.run();
        let expected = "Enter a field of view from 20° to 130°.";
        let input = rig
            .harness
            .get_by_role_and_label(Role::TextInput, "Field of view for Gate");
        assert_eq!(
            input.accesskit_node().description(),
            Some(expected.to_owned())
        );
        assert!(
            !sent(&rig).iter().any(|m| m.contains("CameraHfov")),
            "{value}: {:?}",
            sent(&rig)
        );
    }
}

#[test]
fn unchanged_number_closes_without_saving_on_enter_or_blur() {
    for key in [Key::Enter, Key::Tab] {
        let mut rig = rig(map(|_| ()), empty_site());
        open_number(&mut rig.harness, "field of view");
        rig.harness.key_press(key);
        rig.harness.run();
        assert!(
            rig.harness
                .query_by_role_and_label(Role::TextInput, "Field of view for Gate")
                .is_none()
        );
        assert!(
            !sent(&rig).iter().any(|m| m.contains("CameraHfov")),
            "{:?}",
            sent(&rig)
        );
    }
}

#[test]
fn comma_decimal_commits_both_camera_facts_from_real_text_events() {
    let mut fov = rig(map(|_| ()), empty_site());
    open_number(&mut fov.harness, "field of view");
    replace_number(&mut fov.harness, "Field of view for Gate", "72,5");
    fov.harness.key_press(Key::Enter);
    fov.harness.run();
    assert!(
        sent(&fov).iter().any(|m| m.contains("CameraHfov(72.5)")),
        "{:?}",
        sent(&fov)
    );

    let mut reach = rig(map(|_| ()), empty_site());
    open_number(&mut reach.harness, "reach");
    replace_number(&mut reach.harness, "Reach for Gate", "7,5");
    reach.harness.key_press(Key::Enter);
    reach.harness.run();
    assert!(
        sent(&reach).iter().any(|m| m.contains("CameraReach(7.5)")),
        "{:?}",
        sent(&reach)
    );
}

#[test]
fn escape_cancels_a_focused_or_invalid_number_without_saving() {
    for invalid in [false, true] {
        let mut rig = rig(map(|_| ()), empty_site());
        open_number(&mut rig.harness, "reach");
        if invalid {
            replace_number(&mut rig.harness, "Reach for Gate", "abc");
            rig.harness.key_press(Key::Tab);
            rig.harness.run();
            rig.harness.get_by_label("Enter a reach from 3 m to 30 m.");
        }
        rig.harness.key_press(Key::Escape);
        rig.harness.run();
        assert!(
            rig.harness
                .query_by_role_and_label(Role::TextInput, "Reach for Gate")
                .is_none()
        );
        assert!(
            !sent(&rig).iter().any(|m| m.contains("CameraReach")),
            "{:?}",
            sent(&rig)
        );
    }
}

#[test]
fn a_2d_build_clears_an_open_reach_draft_even_when_it_ends_at_low_scale() {
    let mut rig = draft_rig(map(|_| ()));
    open_number(&mut rig.harness, "reach");
    assert!(rig.memory.borrow().number_edit.is_some());
    {
        let mut state = rig.state.borrow_mut();
        super::effects(&mut state, crate::sitemap::SitemapMsg::StartBuild);
    }
    rig.harness.run();
    assert!(rig.memory.borrow().number_edit.is_none());
    {
        let mut state = rig.state.borrow_mut();
        super::effects(&mut state, crate::sitemap::SitemapMsg::CancelBuild);
        state.sitemap.site.as_mut().expect("a map").scale.cov = 100.0;
    }
    rig.harness.run();
    assert!(rig.memory.borrow().number_edit.is_none());
    assert!(
        rig.messages
            .borrow()
            .iter()
            .all(|m| !matches!(m, Msg::Sitemap(crate::sitemap::SitemapMsg::Edit(..))))
    );
    assert!(
        rig.harness
            .query_by_role_and_label(Role::TextInput, "Reach for Gate")
            .is_none()
    );
}

#[test]
fn a_ptz_scan_clears_an_open_reach_draft_before_the_scale_turns_low() {
    let mut rig = draft_rig(map(|_| ()));
    open_number(&mut rig.harness, "reach");
    {
        let mut state = rig.state.borrow_mut();
        crate::ui::sitemap_view::shots::sweep::start(&mut state, super::dev(0));
    }
    rig.harness.run();
    assert!(rig.memory.borrow().number_edit.is_none());
    {
        let mut state = rig.state.borrow_mut();
        state.sitemap.sweep = Default::default();
        state.sitemap.site.as_mut().expect("a map").scale.cov = 100.0;
    }
    rig.harness.run();
    assert!(rig.memory.borrow().number_edit.is_none());
    assert!(
        rig.messages
            .borrow()
            .iter()
            .all(|m| !matches!(m, Msg::Sitemap(crate::sitemap::SitemapMsg::Edit(..))))
    );
    assert!(
        rig.harness
            .query_by_role_and_label(Role::TextInput, "Reach for Gate")
            .is_none()
    );
}

#[test]
fn selecting_another_canvas_camera_clears_the_number_draft() {
    let mut rig = draft_rig(map(|_| ()));
    open_number(&mut rig.harness, "field of view");
    let yard = super::camera_name(&rig.state.borrow(), 1);
    rig.harness
        .get_by_role_and_label(Role::Button, &yard)
        .click();
    rig.harness.run();
    assert!(rig.memory.borrow().number_edit.is_none());
    assert!(
        rig.messages
            .borrow()
            .iter()
            .all(|m| !matches!(m, Msg::Sitemap(crate::sitemap::SitemapMsg::Edit(..))))
    );
    assert!(
        rig.harness
            .query_by_role_and_label(Role::TextInput, "Field of view for Gate")
            .is_none()
    );
}

#[test]
fn moving_the_selected_camera_to_the_tray_clears_its_number_draft() {
    let mut rig = draft_rig(state_with_map(3));
    let yard = super::camera_name(&rig.state.borrow(), 1);
    rig.harness
        .get_by_role_and_label(Role::Button, &yard)
        .click();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, "Change field of view of Yard")
        .click();
    rig.harness.run();
    assert!(rig.memory.borrow().number_edit.is_some());
    let unlinked = super::state_with_unlinked_map(3);
    rig.state.borrow_mut().sitemap.site = unlinked.sitemap.site;
    rig.harness.run();
    assert!(rig.memory.borrow().number_edit.is_none());
    assert!(
        rig.messages
            .borrow()
            .iter()
            .all(|m| !matches!(m, Msg::Sitemap(crate::sitemap::SitemapMsg::Edit(..))))
    );
    assert!(
        rig.harness
            .query_by_role_and_label(Role::TextInput, "Field of view for Yard")
            .is_none()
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
fn low_scale_keeps_the_owner_source_for_an_owner_set_reach() {
    let mut state = state_with_map(2);
    for (view, pose) in &mut state.sitemap.site.as_mut().expect("a map").cameras {
        if view.camera == key(0) {
            pose.reach_set_m = Some(14.0);
        }
    }
    let rig = rig(state, empty_site());
    let reach_labels: Vec<_> = rig
        .harness
        .query_all_by_label_contains("Reach:")
        .filter_map(|node| node.accesskit_node().label())
        .collect();
    assert_eq!(reach_labels, ["Reach: Unsure · Low · Owner"]);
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
fn a_3d_build_does_not_disable_camera_fact_editing() {
    let mut state = map(|_| ());
    state.sitemap.build3d.state = crate::build3d::Build3dState::Running {
        stage: "demo".to_owned(),
        fraction: 0.5,
        eta_s: None,
    };
    let mut rig = rig(state, empty_site());
    open_number(&mut rig.harness, "field of view");
    assert!(
        rig.harness
            .query_by_role_and_label(Role::TextInput, "Field of view for Gate")
            .is_some()
    );
}

#[test]
fn read_only_text_is_not_shown_during_a_scan() {
    let mut state = map(|_| ());
    super::effects(&mut state, crate::sitemap::SitemapMsg::StartBuild);
    state.sitemap.read_only = true;
    let rig = rig(state, empty_site());
    assert!(
        rig.harness
            .query_by_label("The map is read-only.")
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
