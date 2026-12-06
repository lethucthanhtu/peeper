//! UI: how to connect an AI app to Peeper (MCP).
//!
//! Shown under the MCP switches in Settings > Advanced while agent access is on. It names the
//! exact `peeper-mcp` program next to `peeper.exe` and gives a ready-to-paste setup for Claude
//! Code, Claude Desktop and any other MCP client that starts a stdio server, each with a Copy
//! button. The text of each setup is built by [`Setup`], a pure value, so it is unit-tested
//! without a window. The snippets are configuration for other programs, so they stay in English
//! whatever the app language is; only the captions go through [`crate::i18n`].

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use secrecy::{ExposeSecret as _, SecretString};
use serde_json::json;

use camdeck_core::secret::SecretStore;

use super::theme::{self, space, text};
use crate::i18n::{self, Key};
use crate::mcp_clipboard;
use crate::mcp_http::{self, HttpStatus};
use crate::state::Msg;

/// The name MCP clients list the server under.
const SERVER_NAME: &str = "peeper";
/// The environment variable that points both Peeper and `peeper-mcp` at a data folder.
const HOME_VAR: &str = "CAMDECK_HOME";

/// The path of `peeper-mcp` for Peeper running from `exe_dir`: it is installed next to
/// `peeper.exe`. A `\\?\` prefix is dropped, as clients and people do not expect it; a
/// `\\?\UNC\server\share` path becomes `\\server\share`, not a path with a lost drive.
pub fn server_path(exe_dir: &Path) -> String {
    let path = exe_dir.join(format!("peeper-mcp{}", std::env::consts::EXE_SUFFIX));
    let shown = path.to_string_lossy().into_owned();
    if let Some(unc) = shown.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc}");
    }
    shown
        .strip_prefix(r"\\?\")
        .map(str::to_owned)
        .unwrap_or(shown)
}

/// Everything a client needs to start the server: the program and, when Peeper was started
/// with `CAMDECK_HOME`, the same variable (the AI app does not inherit Peeper's environment, and
/// the pipe name depends on the data folder).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    command: String,
    home: Option<String>,
}

impl Setup {
    pub fn new(command: String, home: Option<OsString>) -> Self {
        let home = home
            .map(|h| h.to_string_lossy().into_owned())
            .filter(|h| !h.is_empty());
        Self { command, home }
    }

    /// The setup for the Peeper that is running now.
    pub fn current() -> Self {
        let dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        Self::new(server_path(&dir), std::env::var_os(HOME_VAR))
    }

    /// The program path, as shown on its own line.
    pub fn command(&self) -> &str {
        &self.command
    }

    /// The `claude mcp add` command for Claude Code (PowerShell or cmd). Everything after `--`
    /// is the server command, so the quoted path stays one argument.
    pub fn claude_code(&self) -> String {
        let env = self
            .home
            .as_ref()
            // A backslash right before the closing quote would escape it.
            .map(|h| format!(" --env \"{HOME_VAR}={}\"", h.trim_end_matches('\\')))
            .unwrap_or_default();
        format!("claude mcp add {SERVER_NAME}{env} -- \"{}\"", self.command)
    }

    /// The `mcpServers` block for `claude_desktop_config.json` (also Cursor's `mcp.json`).
    #[allow(clippy::expect_used)] // a JSON value of strings always serializes
    pub fn claude_desktop(&self) -> String {
        let mut server = json!({ "command": self.command });
        if let Some(home) = &self.home {
            server["env"] = json!({ HOME_VAR: home });
        }
        let doc = json!({ "mcpServers": { SERVER_NAME: server } });
        serde_json::to_string_pretty(&doc).expect("a JSON value always serializes")
    }

    /// The same facts as plain lines, for a client with its own form.
    pub fn generic(&self) -> String {
        let mut lines = vec![
            "transport: stdio".to_owned(),
            format!("command: {}", self.command),
            "args: (none)".to_owned(),
        ];
        if let Some(home) = &self.home {
            lines.push(format!("env: {HOME_VAR}={home}"));
        }
        lines.join("\n")
    }
}

/// One caption, a code block and a Copy button.
fn block(ui: &mut egui::Ui, index: usize, caption: &str, body: &str) {
    block_as(ui, index, caption, body, || {
        Some(Copied::Plain(body.to_owned()))
    });
}

/// What a Copy button puts on the clipboard.
enum Copied {
    /// Setup text that holds no secret.
    Plain(String),
    /// Text that holds the token: kept out of the clipboard history and cleared after a while.
    Secret(SecretString),
}

/// Copies `copied`. A secret goes through [`mcp_clipboard`], which clears it again later; when
/// the system clipboard cannot be used it falls back to egui, without the clearing.
fn copy(ctx: &egui::Context, copied: Copied) {
    match copied {
        Copied::Plain(text) => ctx.copy_text(text),
        Copied::Secret(secret) => {
            if mcp_clipboard::put_secret(&secret) {
                mcp_clipboard::clear_later(secret);
            } else {
                ctx.copy_text(secret.expose_secret().to_owned());
            }
        }
    }
}

/// Like [`block`], but the Copy button copies what `copy` returns (read only on the click), so
/// the block can show a placeholder where the copy holds a secret.
fn block_as(
    ui: &mut egui::Ui,
    index: usize,
    caption: &str,
    body: &str,
    copied: impl FnOnce() -> Option<Copied>,
) {
    let p = theme::palette();
    ui.add_space(space::SM);
    ui.label(
        RichText::new(caption)
            .font(theme::font(text::BODY_SM))
            .color(p.text_muted),
    );
    ui.add_space(space::XS);
    egui::Frame::new()
        .fill(p.bg_input)
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                egui::Label::new(
                    RichText::new(body)
                        .monospace()
                        .size(text::BODY_SM)
                        .color(p.text),
                )
                .wrap(),
            );
        });
    ui.add_space(space::XS);
    let ctx = ui.ctx().clone();
    // Name the button after its caption so a screen reader can tell the blocks apart.
    let name = i18n::copy_what(caption);
    super::copy_button::show(ui, ("block", index), Some(&name), || match copied() {
        Some(what) => {
            copy(&ctx, what);
            // The icon changes too, but a toast reaches a screen reader and shows after the
            // pointer has left the button.
            super::toast::notify(
                &ctx,
                super::toast::ToastKind::Success,
                i18n::t(Key::SettingsMcpCopied),
            );
            true
        }
        None => {
            super::toast::notify(
                &ctx,
                super::toast::ToastKind::Error,
                i18n::t(Key::McpHttpStatusNoToken),
            );
            false
        }
    });
}

/// The connect help: the program path and one setup per kind of client.
pub fn panel(ui: &mut egui::Ui, setup: &Setup) {
    let p = theme::palette();
    ui.add_space(space::SM);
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
    block(ui, 0, i18n::t(Key::SettingsMcpProgram), setup.command());
    block(
        ui,
        1,
        i18n::t(Key::SettingsMcpClaudeCode),
        &setup.claude_code(),
    );
    block(
        ui,
        2,
        i18n::t(Key::SettingsMcpClaudeDesktop),
        &setup.claude_desktop(),
    );
    block(ui, 3, i18n::t(Key::SettingsMcpGeneric), &setup.generic());
    ui.add_space(space::SM);
}

/// What the HTTP panel needs: the saved port, how the server is doing, and where the token is.
pub struct HttpView<'a> {
    pub port: u16,
    pub status: HttpStatus,
    pub store: &'a Arc<dyn SecretStore>,
}

/// The shown stand-in for the token in snippets that are copied with the real one.
const TOKEN_PLACEHOLDER: &str = "<token>";
/// The environment variable the `${...}` snippets read the token from.
const TOKEN_ENV: &str = "PEEPER_MCP_TOKEN";

/// The setups for clients that connect to the loopback HTTP address. None of them holds the
/// token: they show a placeholder or a variable, and only the Claude Code command is copied with
/// the real token (see [`HttpSetup::claude_code`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HttpSetup {
    port: u16,
}

impl HttpSetup {
    pub fn new(port: u16) -> Self {
        Self { port }
    }

    /// The address of the endpoint.
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.port)
    }

    /// The `claude mcp add` command; `token` is the text after `Bearer `.
    pub fn claude_code(&self, token: &str) -> String {
        format!(
            "claude mcp add --transport http {SERVER_NAME} {} --header \"Authorization: Bearer {token}\"",
            self.url()
        )
    }

    /// Claude Code's `.mcp.json`, reading the token from the environment.
    #[allow(clippy::expect_used)] // a JSON value of strings always serializes
    pub fn claude_code_json(&self) -> String {
        let doc = json!({ "mcpServers": { SERVER_NAME: {
            "type": "http",
            "url": self.url(),
            "headers": { "Authorization": format!("Bearer ${{{TOKEN_ENV}}}") },
        } } });
        serde_json::to_string_pretty(&doc).expect("a JSON value always serializes")
    }

    /// VS Code's `mcp.json`: it asks for the token once and hides it.
    #[allow(clippy::expect_used)] // a JSON value of strings always serializes
    pub fn vscode(&self) -> String {
        let doc = json!({
            "inputs": [{
                "type": "promptString",
                "id": "peeper-token",
                "description": "Peeper token",
                "password": true,
            }],
            "servers": { SERVER_NAME: {
                "type": "http",
                "url": self.url(),
                "headers": { "Authorization": "Bearer ${input:peeper-token}" },
            } },
        });
        serde_json::to_string_pretty(&doc).expect("a JSON value always serializes")
    }

    /// Cursor's `mcp.json`, reading the token from the environment.
    #[allow(clippy::expect_used)] // a JSON value of strings always serializes
    pub fn cursor(&self) -> String {
        let doc = json!({ "mcpServers": { SERVER_NAME: {
            "url": self.url(),
            "headers": { "Authorization": format!("Bearer ${{env:{TOKEN_ENV}}}") },
        } } });
        serde_json::to_string_pretty(&doc).expect("a JSON value always serializes")
    }
}

/// How long a revealed token stays on screen.
pub const REVEAL_FOR: Duration = Duration::from_secs(30);
/// A revealed token is also hidden once the panel has not been drawn for this long: the user
/// went to another page or closed Settings. While it is on screen the panel asks for a repaint
/// at least every [`REVEAL_TICK`], which is well inside this.
pub const LEFT_AFTER: Duration = Duration::from_secs(3);
const REVEAL_TICK: Duration = Duration::from_secs(1);

/// True once a token revealed at `since` has been shown long enough.
pub fn revealed_expired(since: Instant, now: Instant) -> bool {
    now.saturating_duration_since(since) >= REVEAL_FOR
}

/// True when the panel was last drawn at `seen`, so long ago that the user must have left it.
pub fn panel_left(seen: Instant, now: Instant) -> bool {
    now.saturating_duration_since(seen) > LEFT_AFTER
}

/// A token that is on screen: when it was revealed and when the panel last drew it.
#[derive(Clone)]
struct Revealed {
    token: SecretString,
    since: Instant,
    seen: Instant,
}

impl Default for Revealed {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            token: SecretString::from(String::new()),
            since: now,
            seen: now,
        }
    }
}

impl Revealed {
    fn gone(&self, now: Instant) -> bool {
        revealed_expired(self.since, now) || panel_left(self.seen, now)
    }
}

/// Where the revealed token is kept while it is on screen: egui's temporary memory only.
fn revealed_id() -> egui::Id {
    egui::Id::unique("camdeck.settings.mcp.http.revealed")
}

/// Forgets a revealed token (the memory is zeroed as the value drops).
fn hide(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove_temp::<Revealed>(revealed_id()));
}

/// Forgets a revealed token and an open Regenerate question; called while the HTTP panel is not
/// shown.
pub fn forget_revealed(ui: &egui::Ui) {
    hide(ui.ctx());
    ui.data_mut(|d| d.remove_temp::<RegenerateAsk>(regenerate_ask_id()));
}

/// Where the Regenerate button is: its own button, or the question with Cancel and Confirm.
/// Kept in egui's temporary memory.
#[derive(Clone, Copy, Debug, Default)]
struct RegenerateAsk {
    /// The question is on screen.
    asking: bool,
    /// Move the focus to Cancel when the question is drawn.
    focus_cancel: bool,
    /// Move the focus back to Regenerate when its button is drawn.
    focus_regenerate: bool,
}

fn regenerate_ask_id() -> egui::Id {
    egui::Id::unique("camdeck.settings.mcp.http.regenerate_ask")
}

/// Marks a label as a live region: a screen reader reads it out when it appears.
fn live(ui: &egui::Ui, resp: &egui::Response, mode: egui::accesskit::Live) {
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_live(mode);
    });
}

/// Gives a widget an accessible description, read after its name.
fn describe(ui: &egui::Ui, resp: &egui::Response, description: &str) {
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_description(description);
    });
}

/// The Regenerate button, or its inline question with Cancel and Confirm. Regenerating cuts off
/// every connected AI app, so it asks first (as "Reset all shortcuts" does). Only Confirm returns
/// true; Cancel and Esc change nothing and send the focus back to the Regenerate button.
fn regenerate(ui: &mut egui::Ui) -> bool {
    let p = theme::palette();
    let mut ask: RegenerateAsk = ui
        .data(|d| d.get_temp(regenerate_ask_id()))
        .unwrap_or_default();
    let before = ask;
    let mut confirmed = false;
    // Esc answers the question with Cancel.
    if ask.asking
        && ui
            .ctx()
            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        ask.asking = false;
        ask.focus_regenerate = true;
    }
    if !ask.asking {
        let button = theme::icon_text_button(
            ui,
            theme::ButtonKind::Danger,
            None,
            i18n::t(Key::McpHttpRegenerate),
            true,
            true,
        );
        if std::mem::take(&mut ask.focus_regenerate) {
            button.request_focus();
        }
        if button.clicked() {
            ask.asking = true;
            ask.focus_cancel = true;
        }
    } else {
        let question = ui.label(
            RichText::new(i18n::t(Key::McpHttpRegenerateAsk))
                .font(theme::font(text::BODY_SM))
                .color(p.text),
        );
        live(ui, &question, egui::accesskit::Live::Polite);
        // Cancel is first in the focus order and holds the focus: Enter is the safe answer.
        let cancel =
            theme::add_button(ui, theme::ButtonKind::Secondary, i18n::t(Key::Cancel), true);
        describe(ui, &cancel, i18n::t(Key::McpHttpRegenerateAsk));
        if std::mem::take(&mut ask.focus_cancel) {
            cancel.request_focus();
        }
        if cancel.clicked() {
            ask.asking = false;
            ask.focus_regenerate = true;
        }
        let confirm =
            theme::add_button(ui, theme::ButtonKind::Primary, i18n::t(Key::Confirm), true);
        describe(ui, &confirm, i18n::t(Key::McpHttpRegenerateAsk));
        if confirm.clicked() {
            ask.asking = false;
            ask.focus_regenerate = true;
            confirmed = true;
        }
    }
    if (ask.asking, ask.focus_cancel, ask.focus_regenerate)
        != (before.asking, before.focus_cancel, before.focus_regenerate)
    {
        ui.data_mut(|d| d.insert_temp(regenerate_ask_id(), ask));
        ui.ctx().request_repaint();
    }
    confirmed
}

/// The toast that answers a token replacement, shown once the Credential Manager has answered.
pub fn regenerate_toast(saved: bool) -> (super::toast::ToastKind, Key) {
    if saved {
        (super::toast::ToastKind::Success, Key::McpHttpRegenerated)
    } else {
        (super::toast::ToastKind::Error, Key::McpHttpRegenerateFailed)
    }
}

/// Hides a revealed token that has been on screen too long or whose page is no longer drawn.
/// The app calls it every frame, also while Settings is closed or the window is hidden.
pub fn sweep_revealed(ctx: &egui::Context) {
    let now = Instant::now();
    let revealed = ctx.data(|d| d.get_temp::<Revealed>(revealed_id()));
    match revealed {
        Some(revealed) if revealed.gone(now) => hide(ctx),
        Some(_) => ctx.request_repaint_after(REVEAL_TICK),
        None => {}
    }
}

fn status_key(status: HttpStatus) -> Option<Key> {
    match status {
        HttpStatus::Off => None,
        HttpStatus::Starting => Some(Key::McpHttpStatusStarting),
        HttpStatus::Running => Some(Key::McpHttpStatusRunning),
        HttpStatus::PortBusy => Some(Key::McpHttpStatusPortBusy),
        HttpStatus::Failed => Some(Key::McpHttpStatusFailed),
        HttpStatus::NoToken => Some(Key::McpHttpStatusNoToken),
    }
}

/// The HTTP part of the connect help: status, port, address, the token row and the snippets.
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
            HttpStatus::PortBusy | HttpStatus::Failed | HttpStatus::NoToken => p.danger,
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
    block(ui, 4, i18n::t(Key::McpHttpUrl), &setup.url());
    token_row(ui, view, &mut msgs);
    ui.add_space(space::XS);
    ui.label(
        RichText::new(i18n::t(Key::McpHttpCopyHint))
            .font(theme::font(text::CAPTION))
            .color(p.text_muted),
    );
    let store = view.store;
    block_as(
        ui,
        5,
        i18n::t(Key::McpHttpClaudeCode),
        &setup.claude_code(TOKEN_PLACEHOLDER),
        || {
            let token = mcp_http::stored_token(store.as_ref()).ok()?;
            Some(Copied::Secret(SecretString::from(
                setup.claude_code(token.expose_secret()),
            )))
        },
    );
    block(
        ui,
        6,
        i18n::t(Key::McpHttpClaudeCodeJson),
        &setup.claude_code_json(),
    );
    block(ui, 7, i18n::t(Key::McpHttpVsCode), &setup.vscode());
    block(ui, 8, i18n::t(Key::McpHttpCursor), &setup.cursor());
    ui.add_space(space::SM);
    msgs
}

/// The token, masked or revealed, with Reveal/Hide, Copy token and Regenerate.
fn token_row(ui: &mut egui::Ui, view: &HttpView<'_>, msgs: &mut Vec<Msg>) {
    let p = theme::palette();
    ui.add_space(space::SM);
    ui.label(
        RichText::new(i18n::t(Key::McpHttpToken))
            .font(theme::font(text::BODY_SM))
            .color(p.text_muted),
    );
    ui.add_space(space::XS);
    sweep_revealed(ui.ctx());
    let now = Instant::now();
    let revealed: Option<Revealed> = ui.data(|d| d.get_temp(revealed_id()));
    if let Some(on_screen) = &revealed {
        let mut seen = on_screen.clone();
        seen.seen = now;
        ui.data_mut(|d| d.insert_temp(revealed_id(), seen));
        let left = REVEAL_FOR.saturating_sub(now.saturating_duration_since(on_screen.since));
        ui.ctx().request_repaint_after(left.min(REVEAL_TICK));
    }
    let shown = revealed.as_ref().map_or_else(
        || "\u{2022}".repeat(12),
        |on_screen| on_screen.token.expose_secret().to_owned(),
    );
    ui.label(
        RichText::new(shown)
            .monospace()
            .size(text::BODY_SM)
            .color(p.text),
    );
    ui.add_space(space::XS);
    ui.horizontal_wrapped(|ui| {
        let reveal_label = i18n::t(if revealed.is_some() {
            Key::McpHttpHide
        } else {
            Key::McpHttpReveal
        });
        if theme::icon_text_button(
            ui,
            theme::ButtonKind::Secondary,
            None,
            reveal_label,
            true,
            true,
        )
        .clicked()
        {
            if revealed.is_some() {
                hide(ui.ctx());
            } else if let Ok(token) = mcp_http::stored_token(view.store.as_ref()) {
                let now = Instant::now();
                let shown = Revealed {
                    token,
                    since: now,
                    seen: now,
                };
                ui.data_mut(|d| d.insert_temp(revealed_id(), shown));
                ui.ctx().request_repaint_after(REVEAL_TICK);
            } else {
                super::toast::notify(
                    ui.ctx(),
                    super::toast::ToastKind::Error,
                    i18n::t(Key::McpHttpStatusNoToken),
                );
            }
        }
        let ctx = ui.ctx().clone();
        super::copy_button::show(ui, "token", Some(i18n::t(Key::McpHttpCopyToken)), || {
            match mcp_http::stored_token(view.store.as_ref()) {
                Ok(token) => {
                    copy(&ctx, Copied::Secret(token));
                    super::toast::notify(
                        &ctx,
                        super::toast::ToastKind::Success,
                        i18n::t(Key::SettingsMcpCopied),
                    );
                    true
                }
                Err(_) => {
                    super::toast::notify(
                        &ctx,
                        super::toast::ToastKind::Error,
                        i18n::t(Key::McpHttpStatusNoToken),
                    );
                    false
                }
            }
        });
        if regenerate(ui) {
            hide(ui.ctx());
            msgs.push(Msg::McpHttpRegenerate);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Program Files\Peeper\peeper-mcp.exe";

    #[test]
    fn a_revealed_token_expires_after_the_reveal_time() {
        let start = Instant::now();
        assert!(!revealed_expired(start, start));
        assert!(!revealed_expired(
            start,
            start + REVEAL_FOR - Duration::from_millis(1)
        ));
        assert!(revealed_expired(start, start + REVEAL_FOR));
        assert!(
            !revealed_expired(start + REVEAL_FOR, start),
            "a clock step back is not expiry"
        );
    }

    #[test]
    fn a_panel_that_stopped_drawing_counts_as_left() {
        let seen = Instant::now();
        assert!(!panel_left(seen, seen + LEFT_AFTER));
        assert!(panel_left(
            seen,
            seen + LEFT_AFTER + Duration::from_millis(1)
        ));
        assert!(
            LEFT_AFTER > REVEAL_TICK,
            "a redraw tick must land inside the gap"
        );
    }

    #[test]
    fn a_revealed_token_is_gone_when_either_clock_runs_out() {
        let start = Instant::now();
        let shown = Revealed {
            token: SecretString::from("pmcp_fake".to_owned()),
            since: start,
            seen: start,
        };
        assert!(!shown.gone(start + Duration::from_secs(1)));
        assert!(shown.gone(start + LEFT_AFTER + Duration::from_secs(1)));
        let watched = Revealed {
            seen: start + REVEAL_FOR,
            ..shown.clone()
        };
        assert!(
            watched.gone(start + REVEAL_FOR),
            "30 s is the cap even when watched"
        );
        assert!(!watched.gone(start + REVEAL_FOR - Duration::from_secs(1)));
    }

    #[test]
    fn sweeping_hides_a_stale_token_and_keeps_a_fresh_one() {
        let ctx = egui::Context::default();
        let now = Instant::now();
        let put = |since: Instant, seen: Instant| {
            ctx.data_mut(|d| {
                d.insert_temp(
                    revealed_id(),
                    Revealed {
                        token: SecretString::from("pmcp_fake".to_owned()),
                        since,
                        seen,
                    },
                );
            });
        };
        let held = || {
            ctx.data(|d| d.get_temp::<Revealed>(revealed_id()))
                .is_some()
        };
        put(now, now);
        sweep_revealed(&ctx);
        assert!(held());
        let Some(old) = now.checked_sub(REVEAL_FOR + Duration::from_secs(1)) else {
            return;
        };
        put(old, now);
        sweep_revealed(&ctx);
        assert!(!held(), "past the reveal time");
        put(now, old);
        sweep_revealed(&ctx);
        assert!(!held(), "the page was not drawn for a while");
    }

    #[test]
    fn the_regenerate_toast_follows_the_credential_manager_answer() {
        use crate::ui::toast::ToastKind;
        assert_eq!(
            regenerate_toast(true),
            (ToastKind::Success, Key::McpHttpRegenerated)
        );
        assert_eq!(
            regenerate_toast(false),
            (ToastKind::Error, Key::McpHttpRegenerateFailed)
        );
    }

    fn setup(home: Option<&str>) -> Setup {
        Setup::new(EXE.to_owned(), home.map(OsString::from))
    }

    #[test]
    fn the_server_is_named_next_to_peeper() {
        let path = server_path(Path::new("peeper-dir"));
        assert!(
            path.ends_with(&format!("peeper-mcp{}", std::env::consts::EXE_SUFFIX)),
            "{path}"
        );
        assert!(path.starts_with("peeper-dir"), "{path}");
    }

    #[test]
    fn a_verbatim_prefix_is_not_shown() {
        let path = server_path(Path::new(r"\\?\C:\Peeper"));
        assert!(path.starts_with(r"C:\Peeper"), "{path}");
    }

    #[test]
    fn a_verbatim_unc_prefix_becomes_a_plain_unc_path() {
        let path = server_path(Path::new(r"\\?\UNC\nas\share\Peeper"));
        assert!(path.starts_with(r"\\nas\share\Peeper"), "{path}");
        assert!(!path.contains('?'), "{path}");
        // A path that only starts with the letters UNC is a normal verbatim path.
        let path = server_path(Path::new(r"\\?\C:\UNCLE"));
        assert!(path.starts_with(r"C:\UNCLE"), "{path}");
    }

    #[test]
    fn claude_code_gets_one_quoted_command_after_the_dashes() {
        assert_eq!(
            setup(None).claude_code(),
            format!("claude mcp add peeper -- \"{EXE}\"")
        );
    }

    #[test]
    fn claude_code_passes_the_data_folder_before_the_dashes() {
        let cmd = setup(Some(r"D:\Peeper data")).claude_code();
        assert_eq!(
            cmd,
            format!("claude mcp add peeper --env \"CAMDECK_HOME=D:\\Peeper data\" -- \"{EXE}\"")
        );
    }

    #[test]
    fn a_trailing_backslash_of_the_data_folder_does_not_escape_the_closing_quote() {
        for home in [r"D:\Peeper data\", r"D:\Peeper data\\"] {
            assert_eq!(
                setup(Some(home)).claude_code(),
                format!(
                    "claude mcp add peeper --env \"CAMDECK_HOME=D:\\Peeper data\" -- \"{EXE}\""
                ),
                "{home}"
            );
        }
    }

    #[test]
    fn claude_desktop_gets_valid_json_with_the_path_escaped() {
        let text = setup(None).claude_desktop();
        let doc: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        assert_eq!(doc["mcpServers"]["peeper"]["command"], EXE);
        assert!(doc["mcpServers"]["peeper"].get("env").is_none());
        assert!(
            text.contains(r"C:\\Program Files\\Peeper\\peeper-mcp.exe"),
            "backslashes are doubled in the file: {text}"
        );
    }

    #[test]
    fn claude_desktop_carries_the_data_folder_when_there_is_one() {
        let text = setup(Some(r"D:\Peeper data")).claude_desktop();
        let doc: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        assert_eq!(
            doc["mcpServers"]["peeper"]["env"]["CAMDECK_HOME"],
            r"D:\Peeper data"
        );
    }

    #[test]
    fn a_generic_client_gets_the_transport_command_and_no_arguments() {
        assert_eq!(
            setup(None).generic(),
            format!("transport: stdio\ncommand: {EXE}\nargs: (none)")
        );
        assert!(
            setup(Some("D:\\data"))
                .generic()
                .ends_with("env: CAMDECK_HOME=D:\\data")
        );
    }

    #[test]
    fn an_empty_data_folder_variable_is_ignored() {
        assert_eq!(setup(Some("")), setup(None));
    }

    #[test]
    fn the_http_address_is_loopback_with_the_port_and_path() {
        assert_eq!(HttpSetup::new(50123).url(), "http://127.0.0.1:50123/mcp");
    }

    #[test]
    fn the_http_snippets_are_valid_json_with_the_url_and_no_token() {
        let setup = HttpSetup::new(50123);
        for text in [setup.claude_code_json(), setup.vscode(), setup.cursor()] {
            let doc: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
            assert!(text.contains("http://127.0.0.1:50123/mcp"), "{text}");
            assert!(!text.contains(crate::mcp_http::TOKEN_PREFIX), "{text}");
            assert!(doc.is_object());
        }
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&setup.claude_code_json())
                .expect("valid JSON")["mcpServers"]["peeper"]["headers"]["Authorization"],
            "Bearer ${PEEPER_MCP_TOKEN}"
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&setup.cursor()).expect("valid JSON")["mcpServers"]
                ["peeper"]["headers"]["Authorization"],
            "Bearer ${env:PEEPER_MCP_TOKEN}"
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&setup.vscode()).expect("valid JSON")["servers"]
                ["peeper"]["headers"]["Authorization"],
            "Bearer ${input:peeper-token}"
        );
    }

    #[test]
    fn the_claude_code_command_carries_the_header_it_is_given() {
        let setup = HttpSetup::new(50123);
        assert_eq!(
            setup.claude_code("<token>"),
            "claude mcp add --transport http peeper http://127.0.0.1:50123/mcp --header \"Authorization: Bearer <token>\""
        );
    }
}
