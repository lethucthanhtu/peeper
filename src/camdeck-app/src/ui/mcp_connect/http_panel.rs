//! The connection details: status, port, address and the token row.

use eframe::egui::{self, RichText};
use std::sync::Arc;

use camdeck_core::secret::SecretStore;

use super::block;
use super::setup::HttpSetup;
use super::token::token_row;
use crate::i18n::{self, Key};
use crate::mcp_http::HttpStatus;
use crate::state::Msg;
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
        HttpStatus::Failed => Some(Key::McpHttpStatusFailed),
        HttpStatus::NoToken => Some(Key::McpHttpStatusNoToken),
        HttpStatus::Broken => Some(Key::McpHttpStatusBroken),
    }
}

/// The connection details: status, port, address and the token row.
/// The token is read from the Credential Manager only when the user asks (Reveal or a Copy
/// button), and a revealed token is forgotten again on Hide or Regenerate.
pub fn http_panel(ui: &mut egui::Ui, view: &HttpView<'_>) -> Vec<Msg> {
    let p = theme::palette();
    let mut msgs = Vec::new();
    let setup = HttpSetup::new(view.port);
    ui.add_space(space::MD);
    ui.label(
        RichText::new(i18n::t(Key::McpHttpTitle))
            .font(theme::font(text::BODY))
            .color(p.text),
    );
    if let Some(key) = status_key(view.status) {
        let color = match view.status {
            HttpStatus::PortBusy
            | HttpStatus::Failed
            | HttpStatus::NoToken
            | HttpStatus::Broken => p.danger,
            _ => p.text_muted,
        };
        ui.label(
            RichText::new(i18n::t(key))
                .font(theme::font(text::CAPTION))
                .color(color),
        );
    }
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
