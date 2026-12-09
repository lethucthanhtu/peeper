//! Settings > MCP: agent access, agent control and how to connect an AI app.

use eframe::egui::{self};

use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::ui::theme::{self};
use crate::ui::{DialogContext, mcp_connect};

/// The MCP section: agent access, agent control, the local connection and how to connect an AI
/// app. Allowing agents opens the loopback listener, so there is no separate HTTP switch.
pub(super) fn mcp_section(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    desktop: &mcp_connect::DesktopInstall,
    msgs: &mut Vec<Msg>,
) {
    theme::settings_group(ui, |ui| {
        let mut allow = state.settings.mcp_allow;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsMcpAllow),
            Some(i18n::t(Key::SettingsMcpAllowHint)),
            &mut allow,
        )
        .changed()
        {
            msgs.push(Msg::SetMcpAllow(allow));
        }
        theme::settings_divider(ui);
        let mut control = state.settings.mcp_control;
        let control_hint = if state.settings.mcp_allow && state.mcp_agents > 0 {
            format!(
                "{} {}",
                i18n::t(Key::SettingsMcpControlHint),
                i18n::t(Key::SettingsMcpConnected)
            )
        } else {
            i18n::t(Key::SettingsMcpControlHint).to_owned()
        };
        // Control needs agent access, so the switch is inert while that is off.
        ui.add_enabled_ui(state.settings.mcp_allow, |ui| {
            if theme::toggle_row(
                ui,
                i18n::t(Key::SettingsMcpControl),
                Some(&control_hint),
                &mut control,
            )
            .changed()
            {
                msgs.push(Msg::SetMcpControl(control));
            }
        });
        theme::settings_divider(ui);
        msgs.extend(crate::ui::mcp_confirm_row::show(
            ui,
            state.settings.mcp_confirmation,
        ));
        // With agent access on and a port chosen, show the connection and how to connect an AI
        // app.
        let port = state.settings.mcp_http_port;
        if state.settings.mcp_allow && port != 0 {
            let view = mcp_connect::HttpView {
                port,
                status: state.mcp_http_status,
                store: dialogs.store,
            };
            msgs.extend(mcp_connect::http_panel(ui, &view));
            mcp_connect::panel(ui, port, desktop);
        } else {
            mcp_connect::forget_revealed(ui);
        }
    });
}
