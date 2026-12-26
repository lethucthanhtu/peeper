//! Ways out of the number editor: what each saves, for which camera, and where the focus goes.

use super::*;
use crate::ui::sitemap_view::tests::facts::{DraftRig, draft_rig, map};
use crate::ui::sitemap_view::tests::{
    Rig, applying_rig, camera_name, state_with_map, state_with_unlinked_map,
};
use eframe::egui::accesskit::Live;
use egui_kittest::Harness;

const VIEW: &str = "Field of view for Gate";
const REACH: &str = "Reach for Gate";
const VIEW_ERROR: &str = "Enter a field of view from 20° to 130°.";

/// Scrolls to the button `label` and clicks it with the pointer.
fn click(harness: &mut Harness<'static>, label: &str) {
    harness
        .get_by_role_and_label(Role::Button, label)
        .scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(Role::Button, label).click();
    harness.run();
}

fn focused(harness: &Harness<'static>, role: Role, label: &str) -> bool {
    harness.get_by_role_and_label(role, label).is_focused()
}

fn is_open(harness: &Harness<'static>, label: &str) -> bool {
    harness
        .query_by_role_and_label(Role::TextInput, label)
        .is_some()
}

/// The owner edits among `msgs`.
fn edits(msgs: &RefCell<Vec<Msg>>) -> Vec<String> {
    let msgs = msgs.borrow();
    let edits = msgs
        .iter()
        .filter(|m| matches!(m, Msg::Sitemap(crate::sitemap::SitemapMsg::Edit(..))));
    edits.map(|m| format!("{m:?}")).collect()
}

/// Asserts that `edits` is one field of view of 72.5 for Gate.
fn one_view_for_gate(edits: &[String]) {
    let expected = Msg::Sitemap(crate::sitemap::SitemapMsg::Edit(
        gate(),
        camdeck_sitemap::model::OwnerEdit::CameraHfov(72.5),
    ));
    assert_eq!(edits, [format!("{expected:?}")]);
}

/// The card of Gate with a guessed field of view, so that Confirm shows. Edits are applied.
fn guessed() -> Rig {
    applying_rig(
        map(|p| {
            p.hfov_deg.value = 76.4;
            p.hfov_deg.source = Source::Default;
        }),
        empty_site(),
    )
}

#[test]
fn tab_out_of_an_invalid_number_keeps_the_focus_where_it_went() {
    let mut rig = guessed();
    open_number(&mut rig.harness, "field of view");
    replace_number(&mut rig.harness, VIEW, "abc");
    rig.harness.key_press(Key::Tab);
    rig.harness.run();
    rig.harness.get_by_label(VIEW_ERROR);
    assert!(!focused(&rig.harness, Role::TextInput, VIEW));
    assert!(rig.harness.ctx.memory(|m| m.focused()).is_some());
    assert_eq!(edits(&rig.msgs), [""; 0]);
}

#[test]
fn a_number_error_is_announced_and_goes_when_the_text_changes() {
    let mut rig = guessed();
    open_number(&mut rig.harness, "field of view");
    replace_number(&mut rig.harness, VIEW, "abc");
    rig.harness.key_press(Key::Tab);
    rig.harness.run();
    let error = rig.harness.get_by_label(VIEW_ERROR);
    assert_eq!(error.accesskit_node().live(), Live::Assertive);
    let field = rig.harness.get_by_role_and_label(Role::TextInput, VIEW);
    field.focus();
    field.type_text("d");
    rig.harness.run();
    assert!(rig.harness.query_by_label(VIEW_ERROR).is_none());
}

#[test]
fn invalid_enter_keeps_the_editor_focused_without_saving() {
    let mut rig = guessed();
    open_number(&mut rig.harness, "field of view");
    replace_number(&mut rig.harness, VIEW, "abc");
    rig.harness.key_press(Key::Enter);
    rig.harness.step();
    rig.harness.get_by_label(VIEW_ERROR);
    assert!(focused(&rig.harness, Role::TextInput, VIEW));
    assert_eq!(edits(&rig.msgs), [""; 0]);
}

#[test]
fn opening_another_camera_saves_the_draft_once_for_its_own_camera() {
    for (state, other) in [
        (map(|_| ()), None),
        (
            state_with_unlinked_map(2),
            Some("Yard: Nothing links it to the other cameras yet"),
        ),
    ] {
        let mut rig = draft_rig(state);
        let on_canvas = camera_name(&rig.state.borrow(), 1);
        open_number(&mut rig.harness, "field of view");
        replace_number(&mut rig.harness, VIEW, "72.5");
        click(&mut rig.harness, other.unwrap_or(&on_canvas));
        rig.harness.get_by_role_and_label(Role::Heading, "Yard");
        one_view_for_gate(&edits(&rig.messages));
        assert!(rig.memory.borrow().number_edit.is_none());
    }
}

#[test]
fn opening_another_camera_drops_an_invalid_draft() {
    let mut rig = draft_rig(map(|_| ()));
    let yard = camera_name(&rig.state.borrow(), 1);
    open_number(&mut rig.harness, "field of view");
    replace_number(&mut rig.harness, VIEW, "abc");
    click(&mut rig.harness, &yard);
    assert!(rig.memory.borrow().number_edit.is_none());
    assert_eq!(edits(&rig.messages), [""; 0]);
}

#[test]
fn change_of_another_fact_saves_the_draft_and_opens_a_separate_field() {
    let mut rig = guessed();
    open_number(&mut rig.harness, "field of view");
    let first = rig.harness.ctx.memory(|m| m.focused());
    replace_number(&mut rig.harness, VIEW, "72.5");
    open_number(&mut rig.harness, "reach");
    one_view_for_gate(&edits(&rig.msgs));
    assert!(!is_open(&rig.harness, VIEW));
    assert!(first.is_some());
    assert_ne!(first, rig.harness.ctx.memory(|m| m.focused()));
}

#[test]
fn confirm_of_another_fact_saves_the_draft_too() {
    // A screen reader presses the button without taking the focus out of the field.
    for screen_reader in [false, true] {
        let mut rig = guessed();
        open_number(&mut rig.harness, "field of view");
        replace_number(&mut rig.harness, VIEW, "72.5");
        let confirm = "Confirm reach of Gate";
        if screen_reader {
            rig.harness
                .get_by_role_and_label(Role::Button, confirm)
                .click_accesskit();
            rig.harness.run();
        } else {
            click(&mut rig.harness, confirm);
        }
        let (reach, view): (Vec<_>, Vec<_>) = edits(&rig.msgs)
            .into_iter()
            .partition(|m| m.contains("CameraReach"));
        one_view_for_gate(&view);
        assert_eq!(reach.len(), 1, "{reach:?}");
        assert!(!is_open(&rig.harness, VIEW));
    }
}

#[test]
fn change_of_the_same_fact_keeps_its_draft() {
    let mut rig = guessed();
    open_number(&mut rig.harness, "field of view");
    replace_number(&mut rig.harness, VIEW, "72.5");
    click(&mut rig.harness, "Change field of view of Gate");
    let field = rig.harness.get_by_role_and_label(Role::TextInput, VIEW);
    assert_eq!(field.value().as_deref(), Some("72.5"));
    assert!(field.is_focused());
    assert_eq!(edits(&rig.msgs), [""; 0]);
}

#[test]
fn enter_and_confirm_give_the_focus_back_to_change_when_confirm_is_gone() {
    for enter in [true, false] {
        let mut rig = guessed();
        open_number(&mut rig.harness, "field of view");
        replace_number(&mut rig.harness, VIEW, "72.5");
        if enter {
            rig.harness.key_press(Key::Enter);
            rig.harness.run();
        } else {
            click(&mut rig.harness, "Confirm field of view of Gate");
        }
        assert_eq!(edits(&rig.msgs).len(), 1);
        assert!(!is_open(&rig.harness, VIEW));
        assert!(
            rig.harness
                .query_by_role_and_label(Role::Button, "Confirm field of view of Gate")
                .is_none(),
            "the owner's value has nothing to confirm"
        );
        assert!(
            focused(&rig.harness, Role::Button, "Change field of view of Gate"),
            "enter: {enter}"
        );
    }
}

#[test]
fn tab_out_of_a_valid_number_saves_once_and_leaves_the_focus_alone() {
    let mut rig = guessed();
    open_number(&mut rig.harness, "field of view");
    replace_number(&mut rig.harness, VIEW, "72.5");
    rig.harness.key_press(Key::Tab);
    rig.harness.run();
    one_view_for_gate(&edits(&rig.msgs));
    assert!(!is_open(&rig.harness, VIEW));
    assert!(!focused(
        &rig.harness,
        Role::Button,
        "Change field of view of Gate"
    ));
}

#[test]
fn a_click_on_nothing_saves_a_valid_number_and_takes_no_focus() {
    let mut rig = guessed();
    open_number(&mut rig.harness, "field of view");
    replace_number(&mut rig.harness, VIEW, "72.5");
    // The label above the field: text, nothing that can take the focus.
    rig.harness.get_by_role_and_label(Role::Label, VIEW).click();
    rig.harness.run();
    one_view_for_gate(&edits(&rig.msgs));
    assert_eq!(rig.harness.ctx.memory(|m| m.focused()), None);
}

#[test]
fn a_different_card_action_saves_the_valid_number_draft() {
    let mut rig = guessed();
    open_number(&mut rig.harness, "field of view");
    replace_number(&mut rig.harness, VIEW, "72.5");
    rig.harness
        .get_by_role_and_label(Role::Button, "Move Gate on the map")
        .click_accesskit();
    rig.harness.run();
    one_view_for_gate(&edits(&rig.msgs));
    assert!(!is_open(&rig.harness, VIEW));
}

#[test]
fn leaving_the_map_saves_one_valid_draft_for_its_camera() {
    let mut rig = draft_rig(map(|pose| {
        pose.hfov_deg.value = 76.4;
        pose.hfov_deg.source = Source::Default;
    }));
    open_number(&mut rig.harness, "field of view");
    replace_number(&mut rig.harness, VIEW, "72.5");
    let msg = crate::ui::sitemap_view::leave(
        &rig.harness.ctx,
        &rig.state.borrow(),
        &mut rig.memory.borrow_mut(),
    );
    assert!(matches!(
        msg.as_slice(),
        [Msg::Sitemap(crate::sitemap::SitemapMsg::Edit(
            view,
            camdeck_sitemap::model::OwnerEdit::CameraHfov(value)
        ))] if view == &gate() && *value == 72.5
    ));
    assert!(rig.memory.borrow().number_edit.is_none());
}

#[test]
fn leaving_the_map_drops_invalid_or_read_only_drafts() {
    for read_only in [false, true] {
        let mut rig: DraftRig = draft_rig(map(|pose| {
            pose.hfov_deg.value = 76.4;
            pose.hfov_deg.source = Source::Default;
        }));
        open_number(&mut rig.harness, "field of view");
        replace_number(
            &mut rig.harness,
            VIEW,
            if read_only { "72.5" } else { "abc" },
        );
        if read_only {
            rig.state.borrow_mut().sitemap.read_only = true;
        }
        let msg = crate::ui::sitemap_view::leave(
            &rig.harness.ctx,
            &rig.state.borrow(),
            &mut rig.memory.borrow_mut(),
        );
        assert!(msg.is_empty());
        assert!(rig.memory.borrow().number_edit.is_none());
    }
}

#[test]
fn a_scale_that_turns_low_discards_a_reach_draft_on_an_editable_map() {
    let mut rig = draft_rig(map(|_| ()));
    open_number(&mut rig.harness, "reach");
    replace_number(&mut rig.harness, REACH, "9");
    {
        let mut state = rig.state.borrow_mut();
        state.sitemap.site.as_mut().expect("a map").scale.cov = 100.0;
        assert!(state.sitemap.editable());
    }
    rig.harness.run();
    assert!(rig.memory.borrow().number_edit.is_none());
    assert!(!is_open(&rig.harness, REACH));
    assert_eq!(edits(&rig.messages), [""; 0]);
}

#[test]
fn escape_for_an_open_dialog_keeps_the_draft_and_the_focus() {
    let mut rig = draft_rig(state_with_map(2));
    open_number(&mut rig.harness, "field of view");
    replace_number(&mut rig.harness, VIEW, "72.5");
    rig.state.borrow_mut().dialogs.open = Some(crate::state::Dialog::About);
    rig.harness.key_press(Key::Escape);
    rig.harness.run();
    assert!(focused(&rig.harness, Role::TextInput, VIEW));
    assert_eq!(edits(&rig.messages), [""; 0]);
}

#[test]
fn the_wheel_can_scroll_a_focused_number_away() {
    let mut rig = guessed();
    open_number(&mut rig.harness, "field of view");
    let rect = |rig: &Rig| {
        rig.harness
            .get_by_role_and_label(Role::TextInput, VIEW)
            .rect()
    };
    let before = rect(&rig);
    rig.harness.hover_at(before.center());
    rig.harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, 60.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    });
    rig.harness.run();
    assert!(focused(&rig.harness, Role::TextInput, VIEW));
    assert!(
        rect(&rig).top() > before.top() + 20.0,
        "{before:?} -> {:?}",
        rect(&rig)
    );
}
