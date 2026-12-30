//! The connection details: status, port, address and the token row.

use eframe::egui::{self, RichText};
use std::sync::Arc;

use camdeck_core::secret::SecretStore;

use super::block;
use super::quick_copy::assistants;
use super::setup::HttpSetup;
use super::token::{describe, polite, token_row};
use crate::i18n::{self, Key};
use crate::mcp_http::HttpStatus;
use crate::state::Msg;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, space, text};

/// What the HTTP panel needs: the saved port, how the server is doing, and where the token is.
pub struct HttpView<'a> {
    pub port: u16,
    pub status: HttpStatus,
    pub store: &'a Arc<dyn SecretStore>,
}

fn status_key(status: HttpStatus) -> Option<Key> {
    match status {
        HttpStatus::Off => None,
        HttpStatus::Running => Some(Key::McpHttpStatusRunning),
        HttpStatus::PortBusy => Some(Key::McpHttpStatusPortBusy),
        HttpStatus::PortReserved => Some(Key::McpHttpStatusPortReserved),
        HttpStatus::Failed => Some(Key::McpHttpStatusFailed),
        HttpStatus::NoToken => Some(Key::McpHttpStatusNoToken),
        HttpStatus::Broken => Some(Key::McpHttpStatusBroken),
    }
}

/// True when the server is down and a new start can fix it. Starting again on another port is the
/// only restart the app offers, so it helps only when the port or the start failed; a missing
/// token or a broken server needs another fix.
fn restartable(status: HttpStatus) -> bool {
    matches!(
        status,
        HttpStatus::PortBusy | HttpStatus::PortReserved | HttpStatus::Failed
    )
}

/// True when the status is a problem rather than "running" or "off".
fn is_error(status: HttpStatus) -> bool {
    matches!(
        status,
        HttpStatus::PortBusy
            | HttpStatus::PortReserved
            | HttpStatus::Failed
            | HttpStatus::NoToken
            | HttpStatus::Broken
    )
}

/// How the server is doing. A problem shows a warning icon, the word "Error" and the sentence,
/// so colour is not the only cue, and a Restart button when starting again can help. It sends
/// [`Msg::McpHttpNewPort`], the app's only server restart.
fn status_row(ui: &mut egui::Ui, status: HttpStatus, msgs: &mut Vec<Msg>) {
    let Some(key) = status_key(status) else {
        return;
    };
    let p = theme::palette();
    if !is_error(status) {
        ui.label(
            RichText::new(i18n::t(key))
                .font(theme::font(text::CAPTION))
                .color(p.text_muted),
        );
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        icons::glyph(ui, Icon::Warning, 16.0, p.danger);
        let sentence = format!("{}: {}", i18n::t(Key::McpHttpErrorWord), i18n::t(key));
        let label = ui.label(
            RichText::new(sentence)
                .font(theme::font(text::CAPTION))
                .color(p.danger),
        );
        polite(ui, &label);
        if restartable(status) {
            let restart = theme::icon_text_button(
                ui,
                theme::ButtonKind::Secondary,
                None,
                i18n::t(Key::McpHttpRestart),
                true,
                true,
            );
            describe(ui, &restart, i18n::t(Key::McpHttpRestartHint));
            if restart.clicked() {
                msgs.push(Msg::McpHttpNewPort);
            }
        }
    });
}

/// The connection details: status, port, address and the token row.
/// The token is read from the Credential Manager only when the user asks (Reveal or a Copy
/// button), and a revealed token is forgotten again on Hide or Regenerate.
pub fn http_panel(ui: &mut egui::Ui, view: &HttpView<'_>) -> Vec<Msg> {
    let p = theme::palette();
    let mut msgs = Vec::new();
    let setup = HttpSetup::new(view.port);
    assistants(ui, view.port, view.store);
    ui.add_space(space::MD);
    ui.label(
        RichText::new(i18n::t(Key::McpHttpTitle))
            .font(theme::font(text::BODY))
            .color(p.text),
    );
    status_row(ui, view.status, &mut msgs);
    ui.add_space(space::XS);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(i18n::mcp_http_port(view.port))
                .font(theme::font(text::BODY_SM))
                .color(p.text),
        );
        if theme::icon_text_button(
            ui,
            theme::ButtonKind::Secondary,
            None,
            i18n::t(Key::McpHttpNewPort),
            true,
            true,
        )
        .clicked()
        {
            msgs.push(Msg::McpHttpNewPort);
        }
    });
    block(ui, 6, i18n::t(Key::McpHttpUrl), &setup.url());
    token_row(ui, view, &mut msgs);
    ui.add_space(space::XS);
    ui.label(
        RichText::new(i18n::t(Key::McpHttpCopyHint))
            .font(theme::font(text::CAPTION))
            .color(p.text_muted),
    );
    ui.add_space(space::SM);
    msgs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::mcp_connect::test_support::{app_harness_with, store_with_token};
    use egui_kittest::kittest::Queryable;

    const PROBLEMS: [(HttpStatus, Key); 5] = [
        (HttpStatus::PortBusy, Key::McpHttpStatusPortBusy),
        (HttpStatus::PortReserved, Key::McpHttpStatusPortReserved),
        (HttpStatus::Failed, Key::McpHttpStatusFailed),
        (HttpStatus::NoToken, Key::McpHttpStatusNoToken),
        (HttpStatus::Broken, Key::McpHttpStatusBroken),
    ];

    /// The panel for `status`, with the messages it sends collected in the state.
    fn panel(status: HttpStatus) -> egui_kittest::Harness<'static, Vec<Msg>> {
        let store = store_with_token("pmcp_test_not_a_real_token");
        let mut h = app_harness_with(Vec::new(), move |ui, sent: &mut Vec<Msg>| {
            let view = HttpView {
                port: 50000,
                status,
                store: &store,
            };
            sent.extend(http_panel(ui, &view));
        });
        h.run();
        h
    }

    #[test]
    fn a_problem_says_the_word_error_with_its_sentence() {
        for (status, key) in PROBLEMS {
            let h = panel(status);
            let line = format!("{}: {}", i18n::t(Key::McpHttpErrorWord), i18n::t(key));
            assert!(h.query_by_label(&line).is_some(), "{status:?}: {line}");
        }
    }

    #[test]
    fn a_reserved_port_shows_its_message_and_new_port_buttons() {
        let h = panel(HttpStatus::PortReserved);
        let line = format!(
            "{}: {}",
            i18n::t(Key::McpHttpErrorWord),
            i18n::t(Key::McpHttpStatusPortReserved)
        );
        assert!(h.query_by_label(&line).is_some(), "{line}");
        assert!(h.query_by_label(i18n::t(Key::McpHttpRestart)).is_some());
        assert!(h.query_by_label(i18n::t(Key::McpHttpNewPort)).is_some());
    }

    #[test]
    fn a_problem_that_a_new_start_can_fix_has_a_restart_button() {
        for (status, _) in PROBLEMS {
            let h = panel(status);
            let found = h.query_by_label(i18n::t(Key::McpHttpRestart)).is_some();
            assert_eq!(found, restartable(status), "{status:?}");
        }
        for status in [HttpStatus::Off, HttpStatus::Running] {
            let h = panel(status);
            assert!(h.query_by_label(i18n::t(Key::McpHttpRestart)).is_none());
        }
    }

    #[test]
    fn a_running_server_says_so_without_the_error_word() {
        let h = panel(HttpStatus::Running);
        assert!(
            h.query_by_label(i18n::t(Key::McpHttpStatusRunning))
                .is_some()
        );
        assert!(
            h.query_by_label_contains(i18n::t(Key::McpHttpErrorWord))
                .is_none()
        );
    }

    #[test]
    fn restart_asks_the_app_to_start_the_server_again() {
        let mut h = panel(HttpStatus::PortBusy);
        h.get_by_label(i18n::t(Key::McpHttpRestart)).click();
        h.run();
        assert!(matches!(h.state().as_slice(), [Msg::McpHttpNewPort]));
    }
}
