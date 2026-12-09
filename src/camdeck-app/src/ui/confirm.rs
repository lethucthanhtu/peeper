//! The inline "are you sure?" question every settings page uses before a destructive action
//! (UI DNA §3.7): the question in words, read out when it appears, then Cancel first in Tab order
//! and focused when it opens (so Enter is the safe answer), then a solid danger button.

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

/// Asks `question` inline. `extra` draws what belongs to the question between the words and the
/// buttons. `Some(true)` is the destructive answer (`yes`), `Some(false)` is Cancel. Set
/// `focus_cancel` when the question opens: it moves the focus to Cancel once.
pub(crate) fn confirm(
    ui: &mut egui::Ui,
    focus_cancel: &mut bool,
    question: &str,
    yes: &str,
    extra: impl FnOnce(&mut egui::Ui),
) -> Option<bool> {
    let mut answer = None;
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
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        let cancel =
            theme::add_button(ui, theme::ButtonKind::Secondary, i18n::t(Key::Cancel), true);
        describe(ui, &cancel, question);
        if std::mem::take(focus_cancel) {
            cancel.request_focus();
        }
        if cancel.clicked() {
            answer = Some(false);
        }
        let ok = theme::add_button(ui, theme::ButtonKind::DangerSolid, yes, true);
        describe(ui, &ok, question);
        if ok.clicked() {
            answer = Some(true);
        }
    });
    ui.add_space(space::SM);
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::{Live, Role};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    /// The question's state and the last answer, for the harness.
    #[derive(Default)]
    struct Ask {
        focus_cancel: bool,
        answer: Option<bool>,
    }

    fn harness() -> Harness<'static, Ask> {
        Harness::builder()
            .with_size(egui::vec2(480.0, 240.0))
            .allow_missing_glyphs()
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui_state(
                |ui, ask: &mut Ask| {
                    if let Some(a) =
                        confirm(ui, &mut ask.focus_cancel, "Remove it?", "Remove", |_| {})
                    {
                        ask.answer = Some(a);
                    }
                },
                Ask {
                    focus_cancel: true,
                    answer: None,
                },
            )
    }

    #[test]
    fn cancel_comes_first_and_takes_the_focus_once() {
        let mut h = harness();
        h.run();
        let cancel = h.get_by_role_and_label(Role::Button, i18n::t(Key::Cancel));
        assert!(cancel.accesskit_node().is_focused());
        assert_eq!(
            cancel.accesskit_node().data().description(),
            Some("Remove it?")
        );
        assert!(!h.state().focus_cancel);
        let buttons: Vec<_> = h.get_all_by_role(Role::Button).collect();
        assert_eq!(
            buttons[0].accesskit_node().data().label(),
            Some(i18n::t(Key::Cancel))
        );
    }

    #[test]
    fn each_button_gives_its_answer_and_the_question_is_read_out() {
        let mut h = harness();
        h.run();
        let q = h.get_by_label("Remove it?");
        assert_eq!(q.accesskit_node().data().live(), Some(Live::Polite));
        h.get_by_role_and_label(Role::Button, "Remove").click();
        h.run();
        assert_eq!(h.state().answer, Some(true));
        h.get_by_role_and_label(Role::Button, i18n::t(Key::Cancel))
            .click();
        h.run();
        assert_eq!(h.state().answer, Some(false));
    }
}
