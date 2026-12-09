//! The end of an import: how many cameras were added and which ones were left out and why
//! (UX-07). The icon and the words carry the outcome, not colour alone.

use eframe::egui::{self, RichText};

use super::plan::SkippedCamera;
use crate::i18n::{self, Key};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, space};

#[derive(Debug)]
pub(super) struct ImportSummary {
    added: usize,
    skipped: Vec<SkippedCamera>,
}

impl ImportSummary {
    pub(super) fn new(added: usize, skipped: Vec<SkippedCamera>) -> Self {
        ImportSummary { added, skipped }
    }
}

pub(super) fn draw(ui: &mut egui::Ui, summary: &ImportSummary) {
    let p = theme::palette();
    let all_added = summary.skipped.is_empty();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        let (icon, tone) = if all_added {
            (Icon::Check, p.online)
        } else {
            (Icon::Warning, p.warning)
        };
        icons::glyph(ui, icon, 16.0, tone);
        ui.label(
            RichText::new(i18n::import_summary_title(
                summary.added,
                summary.skipped.len(),
            ))
            .font(theme::font(theme::text::BODY))
            .strong()
            .color(p.text),
        );
    });
    if !all_added {
        ui.add_space(space::MD);
        theme::settings_group(ui, |ui| {
            ui.add_space(space::SM);
            ui.label(
                RichText::new(i18n::t(Key::ImportSummarySkippedHeading))
                    .font(theme::font(theme::text::BODY_SM))
                    .strong()
                    .color(p.text),
            );
            for cam in &summary.skipped {
                theme::settings_divider(ui);
                ui.add_space(space::XS);
                ui.label(
                    RichText::new(&cam.title)
                        .font(theme::font(theme::text::BODY_SM))
                        .color(p.text),
                );
                super::muted(ui, cam.reason.text());
                ui.add_space(space::XS);
            }
        });
    }
    if summary.added > 0 {
        ui.add_space(space::MD);
        super::muted(ui, i18n::t(Key::ImportSummaryNeedPassword));
    }
}
