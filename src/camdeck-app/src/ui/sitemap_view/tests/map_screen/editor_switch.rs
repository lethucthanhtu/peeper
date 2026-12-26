use super::*;

#[test]
fn escape_right_after_a_number_editor_opened_still_belongs_to_the_heading_being_set() {
    let mut rig = rig(built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]));
    let change = "Change heading of Gate";
    rig.harness
        .get_by_role_and_label(Role::Button, change)
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, change)
        .click();
    rig.harness.run();
    assert!(
        rig.harness
            .query_by_label_contains("Click the map where Gate looks.")
            .is_some()
    );
    rig.harness.key_press(Key::Escape);
    rig.harness.step();
    assert!(!rig.sent().iter().any(|m| m.contains("CloseMap")));
    rig.harness.key_press(Key::Escape);
    rig.harness.step();
    assert!(rig.sent().iter().any(|m| m.contains("CloseMap")));
}

#[test]
fn opening_heading_ends_an_invalid_number_editor_and_keeps_escape_working() {
    let mut rig = unfocused_invalid_number();
    let change = "Change heading of Gate";
    rig.harness
        .get_by_role_and_label(Role::Button, change)
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, change)
        .click();
    rig.harness.run();
    assert!(
        rig.harness
            .query_by_role_and_label(Role::TextInput, GATE_VIEW)
            .is_none()
    );
    assert!(
        rig.harness
            .query_by_label_contains("Click the map where Gate looks.")
            .is_some(),
        "heading placement starts"
    );

    rig.harness.key_press(Key::Escape);
    rig.harness.run();
    assert!(
        rig.harness
            .query_by_label_contains("Click the map where Gate looks.")
            .is_none()
    );
    assert!(!rig.sent().iter().any(|m| m.contains("CloseMap")));
    rig.harness.key_press(Key::Escape);
    rig.harness.run();
    assert!(rig.sent().iter().any(|m| m.contains("CloseMap")));
}

#[test]
fn opening_heading_saves_a_valid_number_draft_once() {
    let mut rig = rig(built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]));
    rig.harness
        .get_by_role_and_label(Role::Button, "Change field of view of Gate")
        .click();
    rig.harness.run();
    let field = rig
        .harness
        .get_by_role_and_label(Role::TextInput, GATE_VIEW);
    field.focus();
    rig.harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::TextInput, GATE_VIEW)
        .type_text("72.5");
    rig.harness.run();

    let change = "Change heading of Gate";
    rig.harness
        .get_by_role_and_label(Role::Button, change)
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, change)
        .click();
    rig.harness.run();
    assert_eq!(
        rig.sent()
            .iter()
            .filter(|message| message.contains("CameraHfov(72.5)"))
            .count(),
        1
    );
}

#[test]
fn opening_a_number_editor_ends_heading_and_leaves_escape_ordered() {
    let mut rig = rig(built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]));
    let heading = "Change heading of Gate";
    rig.harness
        .get_by_role_and_label(Role::Button, heading)
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, heading)
        .click();
    rig.harness.run();
    assert!(
        rig.harness
            .query_by_label_contains("Click the map where Gate looks.")
            .is_some()
    );

    rig.harness
        .get_by_role_and_label(Role::Button, "Change field of view of Gate")
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, "Change field of view of Gate")
        .click();
    rig.harness.run();
    assert!(
        rig.harness
            .query_by_role_and_label(Role::TextInput, GATE_VIEW)
            .is_some()
    );
    assert!(
        rig.harness
            .query_by_label_contains("Click the map where Gate looks.")
            .is_none(),
        "heading placement ends before the number editor opens"
    );

    rig.harness.key_press(Key::Escape);
    rig.harness.run();
    assert!(
        rig.harness
            .query_by_role_and_label(Role::TextInput, GATE_VIEW)
            .is_none()
    );
    assert!(!rig.sent().iter().any(|m| m.contains("CloseMap")));
    rig.harness.key_press(Key::Escape);
    rig.harness.run();
    assert!(rig.sent().iter().any(|m| m.contains("CloseMap")));
}
