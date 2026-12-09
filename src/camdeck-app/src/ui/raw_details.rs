//! The "Details" fold: a failure says what is wrong and what to do in plain words, and the raw
//! text a device, a vendor or the system reported sits behind this fold for people who need it.

use eframe::egui::{self, RichText};

use crate::i18n::{self, Key};
use crate::ui::theme;

/// A closed "Details" fold holding `raw`, which can be selected and copied. Shows nothing when
/// `raw` is blank. `id_salt` keeps the open state apart from other folds on the same screen.
pub fn show(ui: &mut egui::Ui, id_salt: &str, raw: &str) {
    let raw = raw.trim();
    if raw.is_empty() {
        return;
    }
    let p = theme::palette();
    egui::CollapsingHeader::new(
        RichText::new(i18n::t(Key::Details))
            .font(theme::font(theme::text::BODY_SM))
            .color(p.text_muted),
    )
    .id_salt(id_salt)
    .default_open(false)
    .show(ui, |ui| {
        ui.add(
            egui::Label::new(
                RichText::new(raw)
                    .font(theme::font(theme::text::CAPTION))
                    .color(p.text_muted),
            )
            .selectable(true)
            .wrap(),
        );
    });
}
