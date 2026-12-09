//! Settings > Start-up: start-up switches, update switches and the About shortcut.

use eframe::egui::{self};

use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::ui::icons::Icon;
use crate::ui::theme::{self, space};

/// The Start-up and updates section: start-up switches in their own group, and a clearly separated
/// updates group (automatic check and background download switches) plus the About shortcut.
pub(super) fn startup_section(ui: &mut egui::Ui, state: &AppState) -> Vec<Msg> {
    let mut msgs = Vec::new();
    theme::section_heading(ui, i18n::t(Key::SettingsStartupGroup));
    theme::settings_group(ui, |ui| {
        let mut run_on_startup = state.settings.run_on_startup;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsRunOnStartup),
            Some(i18n::t(Key::SettingsStartupRunHint)),
            &mut run_on_startup,
        )
        .changed()
        {
            msgs.push(Msg::SetRunOnStartup(run_on_startup));
        }
        theme::settings_divider(ui);
        let mut start_minimized = state.settings.start_minimized;
        // Minimised start-up applies to the Windows Run key, so the switch is inert while that is off.
        // The reason sits in the subtitle so a disabled switch never looks broken (UX-50).
        let hint = i18n::t(if state.settings.run_on_startup {
            Key::SettingsStartMinimizedHint
        } else {
            Key::SettingsStartMinimizedNeedsRun
        });
        ui.add_enabled_ui(state.settings.run_on_startup, |ui| {
            if theme::toggle_row(
                ui,
                i18n::t(Key::SettingsStartMinimized),
                Some(hint),
                &mut start_minimized,
            )
            .changed()
            {
                msgs.push(Msg::SetStartMinimized(start_minimized));
            }
        });
        theme::settings_divider(ui);
        let mut close_to_tray = state.settings.close_to_tray;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsCloseToTray),
            Some(i18n::t(Key::SettingsCloseToTrayHint)),
            &mut close_to_tray,
        )
        .changed()
        {
            msgs.push(Msg::SetCloseToTray(close_to_tray));
        }
    });

    ui.add_space(space::MD);
    // Updates group: automatic checks and background download (ADR-0039).
    theme::section_heading(ui, i18n::t(Key::SettingsUpdatesGroup));
    theme::settings_group(ui, |ui| {
        let ver_note = i18n::settings_current_version(env!("CARGO_PKG_VERSION"));
        let mut auto = state.settings.updates.auto_check;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsAutoUpdates),
            Some(&ver_note),
            &mut auto,
        )
        .changed()
        {
            msgs.push(Msg::SetAutoUpdates(auto));
        }
        theme::settings_divider(ui);
        let mut download = state.settings.updates.auto_download;
        if theme::toggle_row(ui, i18n::t(Key::SettingsAutoDownload), None, &mut download).changed()
        {
            msgs.push(Msg::SetAutoDownload(download));
        }
    });

    ui.add_space(space::MD);
    if theme::icon_text_button(
        ui,
        theme::ButtonKind::Secondary,
        Some(Icon::Info),
        i18n::t(Key::SettingsAbout),
        false,
        true,
    )
    .clicked()
    {
        msgs.push(Msg::OpenAbout);
    }
    msgs
}
