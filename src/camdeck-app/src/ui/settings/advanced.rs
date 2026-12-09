//! Settings > Advanced: the log level and the AI assistants section.

use eframe::egui::{self};

use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::ui::DialogContext;
use crate::ui::theme::{self, space};

use super::SettingsState;
use super::ai_assistants::ai_assistants_section;

pub(super) const LOG_LEVELS: [&str; 5] = ["error", "warn", "info", "debug", "trace"];

/// The log level row: a combo named like the row, with the restart note as its description.
fn log_level_row(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    let current = state.settings.log_level.as_deref();
    theme::settings_row(
        ui,
        i18n::t(Key::SettingsLogLevel),
        Some(i18n::t(Key::SettingsLogRestartTip)),
        |ui| {
            let shown = current.unwrap_or(i18n::t(Key::SettingsLogDefault));
            let combo = egui::ComboBox::from_id_salt("camdeck.settings.log_level")
                .selected_text(shown)
                .width(130.0)
                .show_ui(ui, |ui| {
                    let default_picked = ui
                        .selectable_label(current.is_none(), i18n::t(Key::SettingsLogDefault))
                        .clicked();
                    if default_picked && current.is_some() {
                        msgs.push(Msg::SetLogLevel(None));
                    }
                    for level in LOG_LEVELS {
                        if ui.selectable_label(current == Some(level), level).clicked()
                            && current != Some(level)
                        {
                            msgs.push(Msg::SetLogLevel(Some(level.to_owned())));
                        }
                    }
                });
            // Named like the row, with the choice as its value, for a screen reader.
            ui.ctx().accesskit_node_builder(combo.response.id, |node| {
                node.set_label(i18n::t(Key::SettingsLogLevel));
                node.set_value(shown);
                node.set_description(i18n::t(Key::SettingsLogRestartTip));
            });
        },
    );
}

/// The Advanced page: the log level, then the AI assistants section. Everything else that used
/// to sit here lives on the page people look for it (Video and sound, Storage, Start-up).
pub(super) fn advanced_section(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    mem: &mut SettingsState,
    msgs: &mut Vec<Msg>,
) {
    theme::settings_group(ui, |ui| log_level_row(ui, state, msgs));
    ui.add_space(space::MD);
    ai_assistants_section(ui, state, dialogs, mem, msgs);
}
