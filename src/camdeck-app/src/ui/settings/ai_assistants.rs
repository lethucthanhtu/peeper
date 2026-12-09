//! Settings > Advanced > AI assistants: agent access, agent control and how to connect an AI app.
//!
//! Turning agent control on always asks first (D5); turning it off does not. The question is a
//! local inline card, so a click on the switch never reaches the state before the answer.

use eframe::egui::{self, RichText};

use super::SettingsState;
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::ui::theme::{self, space, text};
use crate::ui::{DialogContext, mcp_connect};

/// The "Let AI agents control Peeper?" question: whether it is open, and whether Cancel still has
/// to take keyboard focus (so Enter is the safe answer).
#[derive(Debug, Default)]
pub(super) struct ControlAsk {
    open: bool,
    focus_cancel: bool,
}

impl ControlAsk {
    fn open(&mut self) {
        self.open = true;
        self.focus_cancel = true;
    }

    fn close(&mut self) {
        *self = Self::default();
    }
}

/// An inline "are you sure" with Cancel first in Tab order and focused when it opens, and a solid
/// danger confirm button. `Some(true)` confirms, `Some(false)` cancels. Same look as the confirm in
/// the account settings.
fn confirm(ui: &mut egui::Ui, focus_cancel: &mut bool, question: &str, yes: &str) -> Option<bool> {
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
    ui.ctx().accesskit_node_builder(q.id, |node| {
        node.set_live(egui::accesskit::Live::Polite);
    });
    ui.add_space(space::SM);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        let cancel =
            theme::add_button(ui, theme::ButtonKind::Secondary, i18n::t(Key::Cancel), true);
        if std::mem::take(focus_cancel) {
            cancel.request_focus();
        }
        if cancel.clicked() {
            answer = Some(false);
        }
        let ok = theme::add_button(ui, theme::ButtonKind::DangerSolid, yes, true);
        if ok.clicked() {
            answer = Some(true);
        }
    });
    ui.add_space(space::SM);
    answer
}

/// The agent control switch. Turning it on opens the question and sends nothing; the message goes
/// out only on the answer. Turning it off sends at once.
fn control_row(ui: &mut egui::Ui, state: &AppState, ask: &mut ControlAsk, msgs: &mut Vec<Msg>) {
    let mut control = state.settings.mcp_control;
    let hint = if state.settings.mcp_allow && state.mcp_agents > 0 {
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
        let changed = theme::toggle_row(
            ui,
            i18n::t(Key::SettingsMcpControl),
            Some(&hint),
            &mut control,
        )
        .changed();
        if changed && control {
            ask.open();
        } else if changed {
            ask.close();
            msgs.push(Msg::SetMcpControl(false));
        }
    });
    if ask.open {
        let question = i18n::t(Key::SettingsMcpControlAsk);
        let yes = i18n::t(Key::SettingsMcpControlAskYes);
        if let Some(answer) = confirm(ui, &mut ask.focus_cancel, question, yes) {
            ask.close();
            if answer {
                msgs.push(Msg::SetMcpControl(true));
            }
        }
    }
}

/// The AI assistants section: a heading, then agent access, agent control, the confirm-before-
/// action choice, and (with access on and a port chosen) the connection and how to connect an AI
/// app. Allowing agents opens the loopback listener, so there is no separate HTTP switch.
pub(super) fn ai_assistants_section(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    mem: &mut SettingsState,
    msgs: &mut Vec<Msg>,
) {
    // A question left open when access went off, or when control turned on some other way, is stale.
    if !state.settings.mcp_allow || state.settings.mcp_control {
        mem.control_ask.close();
    }
    theme::section_heading(ui, i18n::t(Key::McpAssistantsTitle));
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
        control_row(ui, state, &mut mem.control_ask, msgs);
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
            mcp_connect::panel(ui, port, &mem.desktop);
        } else {
            mcp_connect::forget_revealed(ui);
        }
    });
}
