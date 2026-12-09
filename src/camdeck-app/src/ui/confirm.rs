//! The inline "are you sure?" question every settings page uses before a destructive action
//! (UI DNA §3.7): the question in words, read out when it appears, then Cancel first in Tab order
//! and focused when it opens (so Enter is the safe answer), then a solid danger button. Esc is
//! Cancel, Cancel wins over the danger button in the same frame, and either answer sends the focus
//! back to what opened the question.

use eframe::egui::{self, RichText};

use crate::i18n::{self, Key};
use crate::ui::theme::{self, space, text};

/// Marks `resp` as a polite live region: a screen reader reads it out when it appears.
pub(crate) fn polite(ui: &egui::Ui, resp: &egui::Response) {
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_live(egui::accesskit::Live::Polite);
    });
}

/// Gives `resp` an accessible description, read after its name.
pub(crate) fn describe(ui: &egui::Ui, resp: &egui::Response, words: &str) {
    let words = words.to_owned();
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_description(words);
    });
}

/// Where the focus was when the question with this wording opened, so an answer can send it back.
fn trigger_id(question: &str) -> egui::Id {
    egui::Id::unique(("camdeck.confirm.trigger", question))
}

/// The answer from one frame's input. Cancel (or Esc) wins: a second click in the same frame must
/// never turn a "no" into a delete.
fn decide(cancelled: bool, confirmed: bool) -> Option<bool> {
    if cancelled {
        Some(false)
    } else if confirmed {
        Some(true)
    } else {
        None
    }
}

/// Asks `question` inline. `extra` draws what belongs to the question between the words and the
/// buttons. `Some(true)` is the destructive answer (`yes`), `Some(false)` is Cancel or Esc. Set
/// `focus_cancel` when the question opens: it moves the focus to Cancel once, and remembers the
/// widget that had it (the trigger) to hand the focus back to when the question is answered.
pub(crate) fn confirm(
    ui: &mut egui::Ui,
    focus_cancel: &mut bool,
    question: &str,
    yes: &str,
    extra: impl FnOnce(&mut egui::Ui),
) -> Option<bool> {
    let opening = std::mem::take(focus_cancel);
    if opening {
        let trigger = ui.memory(|m| m.focused());
        ui.data_mut(|d| d.insert_temp(trigger_id(question), trigger));
    }
    ui.add_space(space::SM);
    let q = ui.add(
        egui::Label::new(
            RichText::new(question)
                .font(theme::font(text::BODY_SM))
                .color(theme::palette().text),
        )
        .wrap(),
    );
    polite(ui, &q);
    ui.add_space(space::SM);
    extra(ui);
    let (cancelled, confirmed) = ui
        .horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = space::SM;
            let cancel =
                theme::add_button(ui, theme::ButtonKind::Secondary, i18n::t(Key::Cancel), true);
            describe(ui, &cancel, question);
            if opening {
                cancel.request_focus();
            }
            let ok = theme::add_button(ui, theme::ButtonKind::DangerSolid, yes, true);
            describe(ui, &ok, question);
            (cancel.clicked(), ok.clicked())
        })
        .inner;
    ui.add_space(space::SM);
    let escaped = ui
        .ctx()
        .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let answer = decide(cancelled || escaped, confirmed);
    if answer.is_some() {
        let trigger: Option<Option<egui::Id>> =
            ui.data_mut(|d| d.remove_temp(trigger_id(question)));
        if let Some(id) = trigger.flatten() {
            ui.memory_mut(|m| m.request_focus(id));
        }
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::mcp_connect::test_support::app_harness_with;
    use egui::accesskit::{Live, Role};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    /// The trigger's label in the harness.
    const TRIGGER: &str = "Delete…";

    /// The question's state and the last answer, for the harness.
    #[derive(Default)]
    struct Ask {
        open: bool,
        focus_cancel: bool,
        answer: Option<bool>,
    }

    /// A trigger button that opens the question, and the question while it is open.
    fn harness() -> Harness<'static, Ask> {
        app_harness_with(Ask::default(), |ui, ask: &mut Ask| {
            if ui.button(TRIGGER).clicked() {
                ask.open = true;
                ask.focus_cancel = true;
            }
            if ask.open
                && let Some(a) = confirm(ui, &mut ask.focus_cancel, "Remove it?", "Remove", |_| {})
            {
                ask.open = false;
                ask.answer = Some(a);
            }
        })
    }

    /// The harness with the question opened from the keyboard, as a screen-reader user would.
    fn opened() -> Harness<'static, Ask> {
        let mut h = harness();
        h.run();
        h.get_by_role_and_label(Role::Button, TRIGGER).focus();
        h.run();
        h.key_press(egui::Key::Enter);
        h.run();
        assert!(h.state().open);
        h
    }

    fn is_focused(h: &Harness<'static, Ask>, label: &str) -> bool {
        h.get_by_role_and_label(Role::Button, label)
            .accesskit_node()
            .is_focused()
    }

    #[test]
    fn cancel_comes_first_and_takes_the_focus_once() {
        let h = opened();
        let cancel = h.get_by_role_and_label(Role::Button, i18n::t(Key::Cancel));
        assert!(cancel.accesskit_node().is_focused());
        assert_eq!(
            cancel.accesskit_node().data().description(),
            Some("Remove it?")
        );
        assert!(!h.state().focus_cancel);
        let buttons: Vec<_> = h.get_all_by_role(Role::Button).collect();
        assert_eq!(
            buttons[1].accesskit_node().data().label(),
            Some(i18n::t(Key::Cancel))
        );
    }

    #[test]
    fn each_button_gives_its_answer_and_the_question_is_read_out() {
        let mut h = opened();
        let q = h.get_by_label("Remove it?");
        assert_eq!(q.accesskit_node().data().live(), Some(Live::Polite));
        h.get_by_role_and_label(Role::Button, "Remove").click();
        h.run();
        assert_eq!(h.state().answer, Some(true));
        h.get_by_role_and_label(Role::Button, TRIGGER).click();
        h.run();
        h.get_by_role_and_label(Role::Button, i18n::t(Key::Cancel))
            .click();
        h.run();
        assert_eq!(h.state().answer, Some(false));
    }

    #[test]
    fn cancel_wins_when_both_buttons_answer_in_one_frame() {
        assert_eq!(decide(true, true), Some(false));
        assert_eq!(decide(true, false), Some(false));
        assert_eq!(decide(false, true), Some(true));
        assert_eq!(decide(false, false), None);
    }

    #[test]
    fn esc_is_cancel_and_the_focus_goes_back_to_the_trigger() {
        let mut h = opened();
        h.key_press(egui::Key::Escape);
        h.run();
        assert_eq!(h.state().answer, Some(false));
        assert!(!h.state().open);
        assert!(is_focused(&h, TRIGGER));
    }

    #[test]
    fn the_destructive_answer_also_hands_the_focus_back() {
        let mut h = opened();
        h.get_by_role_and_label(Role::Button, "Remove").click();
        h.run();
        assert_eq!(h.state().answer, Some(true));
        assert!(is_focused(&h, TRIGGER));
    }
}
