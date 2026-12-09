//! The inline "are you sure" of the Add camera dialog, for deleting a camera and for clearing a
//! saved password.
//!
//! The same pattern as the danger confirmations of Settings > Sync: the question in words, Cancel
//! first in Tab order and focused when it opens, so Enter is the safe answer (UI DNA section 3.7).
//! Both buttons carry the question as their accessible description, and the question is a polite
//! live region so a screen reader reads it when it appears.

use eframe::egui::{self, RichText};

use camdeck_core::ids::DeviceId;

use crate::i18n::{self, Key};
use crate::ui::theme::{self, ButtonKind};

/// What is waiting for an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Pending {
    /// Delete this saved camera.
    Delete(DeviceId),
    /// Delete the stored password of the camera being edited.
    ClearPassword,
}

/// The open question, with the one-shot request to focus Cancel when it opens.
#[derive(Debug, Default)]
pub(super) struct Ask {
    pending: Option<Pending>,
    focus_cancel: bool,
}

impl Ask {
    pub fn open(&mut self, what: Pending) {
        self.pending = Some(what);
        self.focus_cancel = true;
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub fn is(&self, what: &Pending) -> bool {
        self.pending.as_ref() == Some(what)
    }

    /// Draws the question and its two buttons. `Some(true)` confirms, `Some(false)` cancels; either
    /// closes the question.
    pub fn show(&mut self, ui: &mut egui::Ui, question: &str, yes: &str) -> Option<bool> {
        let p = theme::palette();
        let mut answer = None;
        ui.add_space(theme::space::SM);
        let q = ui.add(
            egui::Label::new(
                RichText::new(question)
                    .font(theme::font(theme::text::BODY_SM))
                    .color(p.text),
            )
            .wrap(),
        );
        polite(ui, &q);
        ui.add_space(theme::space::SM);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::SM;
            let cancel = theme::add_button(ui, ButtonKind::Secondary, i18n::t(Key::Cancel), true);
            describe(ui, &cancel, question);
            if std::mem::take(&mut self.focus_cancel) {
                cancel.request_focus();
            }
            if cancel.clicked() {
                answer = Some(false);
            }
            let ok = theme::add_button(ui, ButtonKind::DangerSolid, yes, true);
            describe(ui, &ok, question);
            if ok.clicked() {
                answer = Some(true);
            }
        });
        ui.add_space(theme::space::SM);
        if answer.is_some() {
            self.close();
        }
        answer
    }
}

fn polite(ui: &egui::Ui, resp: &egui::Response) {
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_live(egui::accesskit::Live::Polite);
    });
}

fn describe(ui: &egui::Ui, resp: &egui::Response, words: &str) {
    let words = words.to_owned();
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_description(words);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_marks_the_question_and_asks_for_focus_on_cancel() {
        let mut ask = Ask::default();
        assert!(!ask.is(&Pending::ClearPassword));
        ask.open(Pending::ClearPassword);
        assert!(ask.is(&Pending::ClearPassword));
        assert!(ask.focus_cancel);
    }

    #[test]
    fn questions_about_two_cameras_are_not_mixed_up() {
        let mut ask = Ask::default();
        ask.open(Pending::Delete(DeviceId::lan("a")));
        assert!(ask.is(&Pending::Delete(DeviceId::lan("a"))));
        assert!(!ask.is(&Pending::Delete(DeviceId::lan("b"))));
        assert!(!ask.is(&Pending::ClearPassword));
    }

    #[test]
    fn closing_forgets_the_question() {
        let mut ask = Ask::default();
        ask.open(Pending::Delete(DeviceId::lan("a")));
        ask.close();
        assert!(!ask.is(&Pending::Delete(DeviceId::lan("a"))));
        assert!(!ask.focus_cancel);
    }
}
