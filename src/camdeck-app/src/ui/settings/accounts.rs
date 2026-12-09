//! Settings > Accounts & bridges: the Peeper account group and the bridge manager row.

use eframe::egui::{self};

use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::ui::icons::Icon;
use crate::ui::theme::{self, space};

/// The Accounts & bridges section: where the vendor accounts and bridges are managed. The manager
/// itself is its own dialog because it runs logins and needs the live cloud state.
pub(super) fn accounts_section(
    ui: &mut egui::Ui,
    state: &AppState,
    form: &mut crate::ui::sync_settings::SyncForm,
    msgs: &mut Vec<Msg>,
) {
    msgs.extend(crate::ui::sync_settings::show(ui, state, form));
    ui.add_space(space::MD);
    theme::settings_group(ui, |ui| {
        theme::settings_row(
            ui,
            i18n::t(Key::SettingsAdvancedBridges),
            Some(i18n::t(Key::SettingsAdvancedBridgesHint)),
            |ui| {
                if theme::icon_text_button(
                    ui,
                    theme::ButtonKind::Secondary,
                    Some(Icon::Link),
                    i18n::t(Key::SettingsAdvancedManage),
                    true,
                    true,
                )
                .clicked()
                {
                    msgs.push(Msg::OpenBridges);
                }
            },
        );
    });
}
