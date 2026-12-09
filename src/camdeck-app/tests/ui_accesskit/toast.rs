//! AccessKit name, role and focus tests for toasts (UX-63): each kind is a live region with the
//! message as its name, the close button and the optional action button are named buttons, and
//! Tab walks the action before the close button.

use std::path::PathBuf;

use camdeck_app::i18n::{self, Lang};
use camdeck_app::ui::toast::{Notice, ToastEvents, ToastHost, ToastKind};
use camdeck_app::ui::toast_action::ToastAction;
use eframe::egui;
use eframe::egui::accesskit::{Live, Role};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::common::{assert_every_interactive_node_is_named, count_role, tab_to};
use super::{install_app_look, setup_english_dark};

/// The toast host and what it reported, drawn frame by frame.
struct Hs {
    host: ToastHost,
    /// Toasts to send on the next frame.
    pending: Vec<Notice>,
    actions: Vec<ToastAction>,
}

/// A host showing `notices`, after one settled frame.
fn open_toasts(notices: Vec<Notice>) -> Harness<'static, Hs> {
    let mut harness = Harness::builder()
        .with_size(egui::vec2(720.0, 480.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut Hs| {
                for notice in hs.pending.drain(..) {
                    notice.send(ui.ctx());
                }
                let ToastEvents { actions, .. } = hs.host.show(ui.ctx(), &[]);
                hs.actions.extend(actions);
            },
            Hs {
                host: ToastHost::default(),
                pending: notices,
                actions: Vec::new(),
            },
        );
    harness.run();
    harness
}

/// A synthetic message per kind; the kind is the only thing that differs on the tree.
fn message(kind: ToastKind) -> &'static str {
    match kind {
        ToastKind::Info => "Synthetic info message",
        ToastKind::Success => "Synthetic success message",
        ToastKind::Warning => "Synthetic warning message",
        ToastKind::Error => "Synthetic error message",
    }
}

fn undo_action() -> ToastAction {
    ToastAction::OpenFolder {
        path: PathBuf::from("synthetic").join("folder"),
    }
}

#[test]
fn each_toast_kind_is_a_live_region_named_by_its_message() {
    let _restore = setup_english_dark();
    for kind in [
        ToastKind::Info,
        ToastKind::Success,
        ToastKind::Warning,
        ToastKind::Error,
    ] {
        let harness = open_toasts(vec![Notice::new(kind, message(kind))]);
        let (role, live) = if kind == ToastKind::Error {
            (Role::Alert, Live::Assertive)
        } else {
            (Role::Status, Live::Polite)
        };
        let region = harness.get_by_role_and_label(role, message(kind));
        assert_eq!(region.accesskit_node().live(), live, "{kind:?}");
    }
}

#[test]
fn a_plain_toast_has_one_named_close_button_and_nothing_else_to_press() {
    let _restore = setup_english_dark();
    for kind in [ToastKind::Info, ToastKind::Error] {
        let harness = open_toasts(vec![Notice::new(kind, message(kind))]);
        assert_every_interactive_node_is_named(&harness, &format!("{kind:?} toast"));
        assert_eq!(
            count_role(&harness, Role::Button),
            1,
            "{kind:?}: the close button is the only control"
        );
        let _ = harness.get_by_role_and_label(Role::Button, i18n::dismiss());
    }
}

#[test]
fn tab_reaches_the_close_button_and_enter_closes_the_toast() {
    let _restore = setup_english_dark();
    let mut harness = open_toasts(vec![Notice::new(
        ToastKind::Error,
        message(ToastKind::Error),
    )]);
    let stops = tab_to(&mut harness, Role::Button, i18n::dismiss(), 4);
    assert!(stops.is_ok(), "Tab never reached Dismiss: {stops:?}");
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(
        harness
            .query_by_role_and_label(Role::Alert, message(ToastKind::Error))
            .is_none(),
        "Enter on Dismiss closes the toast"
    );
}

#[test]
fn an_action_toast_names_its_button_and_tab_reaches_it_before_dismiss() {
    let _restore = setup_english_dark();
    let mut harness = open_toasts(vec![
        Notice::new(ToastKind::Success, message(ToastKind::Success))
            .with_action("Synthetic undo", undo_action()),
    ]);
    assert_every_interactive_node_is_named(&harness, "toast with an action");
    assert_eq!(count_role(&harness, Role::Button), 2, "action and dismiss");

    let stops = tab_to(&mut harness, Role::Button, "Synthetic undo", 4)
        .unwrap_or_else(|stops| panic!("Tab never reached the action: {stops:?}"));
    assert!(
        !stops.iter().any(|(_, name)| name == i18n::dismiss()),
        "the action comes before Dismiss in the tab order: {stops:?}"
    );
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(
        harness.state().actions,
        [undo_action()],
        "Enter on the action hands the action back"
    );
    assert!(
        harness
            .query_by_role_and_label(Role::Status, message(ToastKind::Success))
            .is_none(),
        "pressing the action closes the toast"
    );
}

#[test]
fn toast_buttons_keep_their_names_in_vietnamese() {
    let _restore = setup_english_dark();
    i18n::set_lang(Lang::Vi);
    let harness = open_toasts(vec![Notice::new(ToastKind::Info, message(ToastKind::Info))]);
    assert_every_interactive_node_is_named(&harness, "toast, Vietnamese");
    let _ = harness.get_by_role_and_label(Role::Button, i18n::dismiss());
}
