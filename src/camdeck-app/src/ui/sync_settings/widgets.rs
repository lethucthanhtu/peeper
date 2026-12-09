//! Small shared widgets of the sync group: headings, hints, code text, the inline question.

use eframe::egui::{self, RichText};

use super::super::theme::{self, space, text};
use crate::i18n::{self, Key};

pub(super) fn field(ui: &mut egui::Ui, label: &str, buf: &mut String) -> egui::Response {
    let p = theme::palette();
    let name = ui.label(
        RichText::new(label)
            .font(theme::font_semibold(text::BODY))
            .color(p.text),
    );
    ui.add_space(space::XS);
    let edit = ui
        .add(egui::TextEdit::singleline(buf).desired_width(f32::INFINITY))
        .labelled_by(name.id);
    ui.add_space(space::SM);
    edit
}

pub(super) fn heading(ui: &mut egui::Ui, words: &str) -> egui::Response {
    let p = theme::palette();
    ui.label(
        RichText::new(words)
            .font(theme::font_semibold(text::BODY))
            .color(p.text),
    )
}

pub(super) fn hint(ui: &mut egui::Ui, words: &str) -> egui::Response {
    let p = theme::palette();
    ui.add(
        egui::Label::new(
            RichText::new(words)
                .font(theme::font(text::BODY_SM))
                .color(p.text_muted),
        )
        .wrap(),
    )
}

/// A code the user reads or copies: large monospace, spoken as `spoken`.
pub(super) fn code_text(ui: &mut egui::Ui, code: &str, spoken: &str) -> egui::Response {
    let p = theme::palette();
    let resp = ui.add(
        egui::Label::new(
            RichText::new(code)
                .font(egui::FontId::new(text::BODY, egui::FontFamily::Monospace))
                .color(p.text),
        )
        .wrap(),
    );
    let spoken = spoken.to_owned();
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_label(spoken);
    });
    resp
}

pub(super) fn polite(ui: &egui::Ui, resp: &egui::Response) {
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_live(egui::accesskit::Live::Polite);
    });
}

pub(super) fn describe(ui: &egui::Ui, resp: &egui::Response, words: &str) {
    let words = words.to_owned();
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_description(words);
    });
}

/// An inline "are you sure" with Cancel first in Tab order and focused when it opens, so Enter is
/// the safe answer (UI DNA §3.7). `extra` draws what belongs to the question between the words and
/// the buttons. `Some(true)` confirms, `Some(false)` cancels.
pub(super) fn confirm(
    ui: &mut egui::Ui,
    focus_cancel: &mut bool,
    question: &str,
    yes: &str,
    extra: impl FnOnce(&mut egui::Ui),
) -> Option<bool> {
    let p = theme::palette();
    let mut answer = None;
    ui.add_space(space::SM);
    let q = ui.add(
        egui::Label::new(
            RichText::new(question)
                .font(theme::font(text::BODY_SM))
                .color(p.text),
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

/// "Also forget sync data on this device": a checkbox (role and label for a screen reader) with
/// the consequence in words under it. Unticked when the question opens.
pub(super) fn forget_box(ui: &mut egui::Ui, forget: &mut bool) {
    let p = theme::palette();
    let label = i18n::t(Key::SyncForgetData);
    let hint_words = i18n::t(Key::SyncForgetDataHint);
    let resp = ui.add(egui::Checkbox::new(
        forget,
        RichText::new(label)
            .font(theme::font(text::BODY_SM))
            .color(p.text),
    ));
    describe(ui, &resp, hint_words);
    ui.add_space(space::XS);
    hint(ui, hint_words);
    ui.add_space(space::SM);
}
