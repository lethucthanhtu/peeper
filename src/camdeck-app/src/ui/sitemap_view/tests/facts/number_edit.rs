//! Camera number editing, cancellation and lifecycle tests with real text input.

use super::*;
use eframe::egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::Queryable;

/// What leaving the editor saves, and where the focus goes.
mod leave;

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
    harness.run();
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
        super::super::effects(&mut state, crate::sitemap::SitemapMsg::StartBuild);
    }
    rig.harness.run();
    assert!(rig.memory.borrow().number_edit.is_none());
    {
        let mut state = rig.state.borrow_mut();
        super::super::effects(&mut state, crate::sitemap::SitemapMsg::CancelBuild);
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
        crate::ui::sitemap_view::shots::sweep::start(&mut state, super::super::dev(0));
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
fn a_draft_is_dropped_when_the_site_disappears() {
    let mut rig = draft_rig(map(|_| ()));
    open_number(&mut rig.harness, "field of view");
    replace_number(&mut rig.harness, "Field of view for Gate", "72.5");
    rig.state.borrow_mut().sitemap.site = None;
    rig.harness.run();
    assert!(rig.memory.borrow().number_edit.is_none());
    assert!(
        rig.messages.borrow().iter().all(|message| {
            !matches!(message, Msg::Sitemap(crate::sitemap::SitemapMsg::Edit(..)))
        }),
        "{:?}",
        rig.messages.borrow()
    );
}

#[test]
fn stop_editing_clears_a_number_draft() {
    let mut rig = draft_rig(map(|_| ()));
    open_number(&mut rig.harness, "field of view");
    assert!(rig.memory.borrow().number_edit.is_some());
    rig.memory.borrow_mut().stop_editing(&rig.harness.ctx);
    assert!(rig.memory.borrow().number_edit.is_none());
}

#[test]
fn selecting_another_canvas_camera_clears_the_number_draft() {
    let mut rig = draft_rig(map(|_| ()));
    open_number(&mut rig.harness, "field of view");
    let yard = super::super::camera_name(&rig.state.borrow(), 1);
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
fn accesskit_tray_selection_ends_the_number_draft_next_frame() {
    let mut rig = draft_rig(crate::ui::sitemap_view::tests::state_with_unlinked_map(2));
    open_number(&mut rig.harness, "field of view");
    replace_number(&mut rig.harness, "Field of view for Gate", "72.5");
    rig.harness
        .get_by_role_and_label(
            Role::Button,
            "Yard: Nothing links it to the other cameras yet",
        )
        .click_accesskit();
    rig.harness.run();
    rig.harness.get_by_role_and_label(Role::Heading, "Yard");
    assert!(rig.memory.borrow().number_edit.is_none());
    let messages = rig.messages.borrow();
    let edits: Vec<_> = messages
        .iter()
        .filter(|message| matches!(message, Msg::Sitemap(crate::sitemap::SitemapMsg::Edit(..))))
        .map(|message| format!("{message:?}"))
        .collect();
    assert_eq!(edits.len(), 1, "{edits:?}");
    assert!(edits[0].contains("CameraHfov(72.5)"));
}

#[test]
fn moving_the_selected_camera_to_the_tray_clears_its_number_draft() {
    let mut rig = draft_rig(super::super::state_with_map(3));
    let yard = super::super::camera_name(&rig.state.borrow(), 1);
    rig.harness
        .get_by_role_and_label(Role::Button, &yard)
        .click();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, "Change field of view of Yard")
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, "Change field of view of Yard")
        .click();
    rig.harness.run();
    assert!(rig.memory.borrow().number_edit.is_some());
    let unlinked = super::super::state_with_unlinked_map(3);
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
fn low_scale_keeps_the_owner_source_for_an_owner_set_reach() {
    let mut state = super::super::state_with_map(2);
    for (view, pose) in &mut state.sitemap.site.as_mut().expect("a map").cameras {
        if view.camera == super::super::key(0) {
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
