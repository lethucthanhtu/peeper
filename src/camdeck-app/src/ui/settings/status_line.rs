//! A one-line status under a Settings field: an icon, a word and the message, so the meaning does
//! not rest on colour alone (UX-50).

use eframe::egui::{self, RichText};

use crate::i18n::{self, Key};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, space, text};

/// How serious a [`status_line`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Severity {
    /// The last action failed. Announced at once.
    Error,
    /// Allowed, but worth a look. Announced politely.
    Warning,
}

impl Severity {
    fn word(self) -> &'static str {
        i18n::t(match self {
            Severity::Error => Key::SettingsStatusError,
            Severity::Warning => Key::SettingsStatusWarning,
        })
    }

    fn icon(self) -> Icon {
        match self {
            Severity::Error => Icon::Close,
            Severity::Warning => Icon::Warning,
        }
    }
}

/// Draws `message` under a field as icon + "Error:" or "Warning:" + the message. The label is a
/// live region (assertive alert for an error, polite status for a warning).
pub(super) fn status_line(ui: &mut egui::Ui, severity: Severity, message: &str) {
    let p = theme::palette();
    let color = match severity {
        Severity::Error => p.error,
        Severity::Warning => p.warning,
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        icons::glyph(ui, severity.icon(), text::CAPTION, color);
        let label = ui.label(
            RichText::new(format!("{}: {message}", severity.word()))
                .font(theme::font(text::CAPTION))
                .color(color),
        );
        ui.ctx().accesskit_node_builder(label.id, |node| {
            match severity {
                Severity::Error => {
                    node.set_role(egui::accesskit::Role::Alert);
                    node.set_live(egui::accesskit::Live::Assertive);
                }
                Severity::Warning => {
                    node.set_role(egui::accesskit::Role::Status);
                    node.set_live(egui::accesskit::Live::Polite);
                }
            };
        });
    });
}
