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

pub(super) use crate::ui::confirm::{confirm, describe, polite};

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
