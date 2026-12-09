//! UI: how to connect an AI app to Peeper (MCP).
//!
//! Shown under the MCP switches in Settings > MCP while agent access is on. [`http_panel`] shows
//! the loopback address, its port and the token; [`panel`] gives a ready-to-paste setup for Claude
//! Code, Codex, Cursor, VS Code, Gemini CLI and Orca, each with a Copy button, and an Install button for
//! Claude Desktop that opens the `peeper.mcpb` extension next to `peeper.exe`. The text of each
//! setup is built by [`HttpSetup`], a pure value, so it is unit-tested without a window. The setups
//! in [`panel`] hold no token: they read it from an environment variable, ask for it or show a
//! placeholder. Only the two one-click copies in the "AI assistants" block of [`http_panel`] carry
//! the real token; they go through the secret clipboard like Copy token. The snippets are
//! configuration for other programs, so they stay in English whatever the app language is; only the
//! captions go through [`crate::i18n`].

mod desktop;
mod http_panel;
mod quick_copy;
mod setup;
#[cfg(test)]
pub(crate) mod test_support;
mod token;

pub use desktop::{DesktopInstall, Opener, ShellOpener, mcpb_path};
pub use http_panel::{HttpView, http_panel};
pub use setup::HttpSetup;
pub use token::{
    LEFT_AFTER, REVEAL_FOR, forget_revealed, panel_left, regenerate_toast, revealed_expired,
    sweep_revealed,
};

use eframe::egui::{self, RichText};
use secrecy::SecretString;

use super::theme::{self, space, text};
use crate::i18n::{self, Key};
use crate::mcp_clipboard;

/// One caption and a code block with its Copy button in the top-right corner.
fn block(ui: &mut egui::Ui, index: usize, caption: &str, body: &str) {
    let p = theme::palette();
    ui.add_space(space::SM);
    ui.label(
        RichText::new(caption)
            .font(theme::font(text::BODY_SM))
            .color(p.text_muted),
    );
    ui.add_space(space::XS);
    let ctx = ui.ctx().clone();
    // Name the button after its caption so a screen reader can tell the blocks apart.
    let name = i18n::copy_what(caption);
    super::copy_button::code_block(
        ui,
        ("block", index),
        Some(&name),
        |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(body)
                        .monospace()
                        .size(text::BODY_SM)
                        .color(p.text),
                )
                .wrap(),
            );
        },
        || {
            copy(&ctx, Copied::Plain(body.to_owned()));
            // The icon changes too, but a toast reaches a screen reader and shows after the
            // pointer has left the button.
            super::toast::notify(
                &ctx,
                super::toast::ToastKind::Success,
                i18n::t(Key::SettingsMcpCopied),
            );
            true
        },
    );
}

/// What a Copy button puts on the clipboard.
enum Copied {
    /// Setup text that holds no secret.
    Plain(String),
    /// Text that holds the token: kept out of the clipboard history and cleared after a while.
    Secret(SecretString),
}

/// Copies `copied`. A secret is never sent through egui's ordinary clipboard path because that
/// path cannot exclude history or cloud sync.
fn copy(ctx: &egui::Context, copied: Copied) -> bool {
    match copied {
        Copied::Plain(text) => {
            ctx.copy_text(text);
            true
        }
        Copied::Secret(secret) => {
            if mcp_clipboard::put_secret(&secret) {
                mcp_clipboard::clear_later(secret);
                true
            } else {
                false
            }
        }
    }
}

/// The connect help: one setup per kind of client, HTTP clients first, Claude Desktop last.
pub fn panel(ui: &mut egui::Ui, port: u16, desktop: &DesktopInstall) {
    let p = theme::palette();
    let setup = HttpSetup::new(port);
    ui.add_space(space::MD);
    ui.label(
        RichText::new(i18n::t(Key::SettingsMcpConnectTitle))
            .font(theme::font(text::BODY))
            .color(p.text),
    );
    ui.label(
        RichText::new(i18n::t(Key::SettingsMcpConnectHint))
            .font(theme::font(text::CAPTION))
            .color(p.text_muted),
    );
    block(ui, 0, i18n::t(Key::McpHttpClaudeCode), &setup.claude_code());
    block(
        ui,
        1,
        i18n::t(Key::McpHttpClaudeCodeJson),
        &setup.claude_code_json(),
    );
    block(ui, 2, i18n::t(Key::McpCodex), &setup.codex());
    block(ui, 3, i18n::t(Key::McpHttpCursor), &setup.cursor());
    block(ui, 4, i18n::t(Key::McpHttpVsCode), &setup.vscode());
    block(ui, 5, i18n::t(Key::McpGemini), &setup.gemini());
    desktop.show(ui, port);
    // Index 6 is the URL block in `http_panel`. Orca comes after Claude Desktop so the earlier
    // setups keep their place.
    block(ui, 7, i18n::t(Key::McpOrca), &setup.orca());
    ui.add_space(space::SM);
}
