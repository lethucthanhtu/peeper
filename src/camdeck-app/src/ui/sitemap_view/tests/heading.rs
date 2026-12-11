//! The "which way does it look?" question: the card, the arrow on the map and the heading field.
//! Synthetic cameras only.

use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use camdeck_geo::{Estimate, Method, Source};
use camdeck_sitemap::build::{BuildMsg, BuildState, Question, QuestionInputs};

use super::{Rig, empty_site, key, rig, sent, solved, state_with, state_with_map};
use crate::state::AppState;

/// A solved map of two cameras whose open question asks which way "Gate" looks, guessing `deg`.
fn asking(deg: f32) -> AppState {
    let mut state = state_with(2);
    let site = solved(&mut state, 2);
    state.sitemap.site = Some(site);
    let inputs = QuestionInputs {
        headings: vec![(
            key(0),
            Estimate {
                value: deg,
                cov: 400.0,
                source: Source::Auto(Method::Transit),
            },
        )],
        ..QuestionInputs::default()
    };
    camdeck_sitemap::build::update(&mut state.sitemap.build, BuildMsg::Solved(inputs));
    assert!(matches!(
        state.sitemap.build.state(),
        BuildState::Asking(Question::CameraHeading { .. })
    ));
    state
}

/// The label of the heading arrow now ("Heading of Gate: 135 degrees, south-east").
fn arrow_label(rig: &Rig) -> String {
    rig.harness
        .get_all_by_role(Role::Slider)
        .find_map(|n| {
            n.accesskit_node()
                .label()
                .filter(|l| l.starts_with("Heading of"))
        })
        .unwrap_or_default()
}

fn press(rig: &mut Rig, key: egui::Key, shift: bool) {
    if shift {
        rig.harness.key_press_modifiers(egui::Modifiers::SHIFT, key);
    } else {
        rig.harness.key_press(key);
    }
    rig.harness.run();
}

#[test]
fn the_card_asks_which_way_the_camera_looks() {
    let rig = rig(asking(135.0), empty_site());
    assert!(
        rig.harness
            .query_by_label_contains("which way does Gate look")
            .is_some()
    );
    rig.harness
        .get_by_role_and_label(Role::Button, "Looks right");
    rig.harness.get_by_role_and_label(Role::Button, "Skip");
}

#[test]
fn the_card_has_no_height_buttons() {
    let rig = rig(asking(135.0), empty_site());
    assert!(
        rig.harness
            .query_by_role_and_label(Role::Button, "Yes")
            .is_none()
    );
}

#[test]
fn looks_right_sends_the_guess() {
    let mut rig = rig(asking(135.0), empty_site());
    rig.harness
        .get_by_role_and_label(Role::Button, "Looks right")
        .click();
    rig.harness.run();
    let sent = sent(&rig);
    assert!(
        sent.iter().any(|m| m.contains("Answer(Value(135.0))")),
        "{sent:?}"
    );
}

#[test]
fn skip_sends_a_skip() {
    let mut rig = rig(asking(135.0), empty_site());
    rig.harness
        .get_by_role_and_label(Role::Button, "Skip")
        .click();
    rig.harness.run();
    let sent = sent(&rig);
    assert!(sent.iter().any(|m| m.contains("Answer(Skip)")), "{sent:?}");
}

#[test]
fn the_arrow_is_a_slider_named_with_the_heading() {
    let rig = rig(asking(135.0), empty_site());
    rig.harness
        .get_by_role_and_label(Role::Slider, "Heading of Gate: 135 degrees, south-east");
}

#[test]
fn the_arrow_starts_at_the_guess_wrapped() {
    let rig = rig(asking(-90.0), empty_site());
    assert_eq!(arrow_label(&rig), "Heading of Gate: 270 degrees, west");
}

#[test]
fn arrow_keys_turn_the_focused_arrow_by_five() {
    let mut rig = rig(asking(135.0), empty_site());
    rig.harness.get_by_role(Role::Slider).focus();
    rig.harness.run();
    press(&mut rig, egui::Key::ArrowRight, false);
    assert_eq!(
        arrow_label(&rig),
        "Heading of Gate: 140 degrees, south-east"
    );
    press(&mut rig, egui::Key::ArrowLeft, false);
    press(&mut rig, egui::Key::ArrowLeft, false);
    assert_eq!(
        arrow_label(&rig),
        "Heading of Gate: 130 degrees, south-east"
    );
}

#[test]
fn shift_turns_by_fifteen() {
    let mut rig = rig(asking(135.0), empty_site());
    rig.harness.get_by_role(Role::Slider).focus();
    rig.harness.run();
    press(&mut rig, egui::Key::ArrowRight, true);
    assert_eq!(
        arrow_label(&rig),
        "Heading of Gate: 150 degrees, south-east"
    );
}

#[test]
fn the_turned_heading_is_what_looks_right_sends() {
    let mut rig = rig(asking(135.0), empty_site());
    rig.harness.get_by_role(Role::Slider).focus();
    rig.harness.run();
    press(&mut rig, egui::Key::ArrowRight, true);
    rig.harness
        .get_by_role_and_label(Role::Button, "Looks right")
        .click();
    rig.harness.run();
    let sent = sent(&rig);
    assert!(
        sent.iter().any(|m| m.contains("Answer(Value(150.0))")),
        "{sent:?}"
    );
}

#[test]
fn the_arrow_wraps_past_north() {
    let mut rig = rig(asking(358.0), empty_site());
    rig.harness.get_by_role(Role::Slider).focus();
    rig.harness.run();
    press(&mut rig, egui::Key::ArrowRight, false);
    assert_eq!(arrow_label(&rig), "Heading of Gate: 3 degrees, north");
}

#[test]
fn a_screen_reader_can_turn_the_arrow() {
    let mut rig = rig(asking(135.0), empty_site());
    rig.harness.get_by_role(Role::Slider).increment_accesskit();
    rig.harness.run();
    assert_eq!(
        arrow_label(&rig),
        "Heading of Gate: 140 degrees, south-east"
    );
}

#[test]
fn dragging_the_head_turns_the_arrow_to_the_pointer() {
    let mut rig = rig(asking(90.0), empty_site());
    let head = rig.harness.get_by_role(Role::Slider).rect().center();
    // The camera sits 48 px from the head, on the left of it for a heading of 90 degrees.
    let camera = head - egui::vec2(48.0, 0.0);
    rig.harness.hover_at(head);
    rig.harness.run();
    rig.harness.drag_at(head);
    rig.harness.run_steps(2);
    // Straight below the camera is a heading of 180 degrees.
    let to = camera + egui::vec2(0.0, 60.0);
    rig.harness.hover_at(to);
    rig.harness.run_steps(3);
    assert_eq!(arrow_label(&rig), "Heading of Gate: 180 degrees, south");
    rig.harness.drop_at(to);
    rig.harness.run();
}

#[test]
fn no_arrow_without_a_heading_question() {
    let rig = rig(state_with_map(2), empty_site());
    assert!(rig.harness.query_by_role(Role::Slider).is_none());
}

#[test]
fn a_new_question_starts_from_its_own_guess() {
    let mut rig = rig(asking(135.0), empty_site());
    rig.harness.get_by_role(Role::Slider).focus();
    rig.harness.run();
    press(&mut rig, egui::Key::ArrowRight, true);
    assert_eq!(
        arrow_label(&rig),
        "Heading of Gate: 150 degrees, south-east"
    );
    // A fresh view with another guess does not inherit the turn.
    let fresh = self::rig(asking(20.0), empty_site());
    assert_eq!(arrow_label(&fresh), "Heading of Gate: 20 degrees, north");
}

/// A map whose cameras all face `yaw` degrees (as the app stores it, in [-180, 180)).
fn facing(yaw: f32) -> AppState {
    let mut state = state_with_map(2);
    if let Some(site) = state.sitemap.site.as_mut() {
        for pose in site.cameras.values_mut() {
            pose.yaw_deg.value = yaw;
        }
    }
    state
}

#[test]
fn the_heading_field_shows_whole_degrees_never_negative() {
    let rig = rig(facing(-90.0), empty_site());
    let field = rig.harness.get_by_label("Heading (degrees)");
    assert_eq!(field.value().as_deref(), Some("270"));
}

#[test]
fn the_heading_field_names_the_compass_point() {
    let rig = rig(facing(-90.0), empty_site());
    rig.harness.get_by_label("west");
}

#[test]
fn typing_a_heading_sends_the_owner_edit() {
    let mut rig = rig(facing(0.0), empty_site());
    rig.harness.get_by_label("Heading (degrees)").focus();
    rig.harness
        .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    rig.harness
        .get_by_label("Heading (degrees)")
        .type_text("200");
    rig.harness.key_press(egui::Key::Enter);
    rig.harness.run();
    let want = format!("{:?}", camdeck_sitemap::model::OwnerEdit::CameraYaw(200.0));
    let sent = sent(&rig);
    assert!(
        sent.iter()
            .any(|m| m.contains("Edit(") && m.contains(&want)),
        "{sent:?}"
    );
}

#[test]
fn leaving_the_heading_field_unchanged_sends_nothing() {
    let mut rig = rig(facing(-90.0), empty_site());
    rig.harness.get_by_label("Heading (degrees)").focus();
    rig.harness.run();
    rig.harness.key_press(egui::Key::Enter);
    rig.harness.run();
    let sent = sent(&rig);
    assert!(!sent.iter().any(|m| m.contains("CameraYaw")), "{sent:?}");
}

#[test]
fn the_map_stays_flat_while_the_heading_is_asked() {
    let rig = rig(asking(135.0), empty_site());
    assert!(
        rig.harness
            .query_by_role_and_label(Role::RadioButton, "3D")
            .is_none()
    );
    assert!(arrow_label(&rig).starts_with("Heading of Gate"));
}
