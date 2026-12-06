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

use eframe::egui::{self, RichText};
use secrecy::ExposeSecret as _;
use serde_json::json;

use camdeck_core::secret::SecretStore;

use super::theme::{self, space, text};
use crate::i18n::{self, Key};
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

/// Which block was copied last, so its button can say so. Kept in egui's temporary memory.
fn copied_id() -> egui::Id {
    egui::Id::unique("camdeck.settings.mcp.copied")
}

/// One caption, a code block and a Copy button.
fn block(ui: &mut egui::Ui, index: usize, caption: &str, body: &str) {
    block_as(ui, index, caption, body, || Some(body.to_owned()));
}

/// Like [`block`], but the Copy button copies what `copy` returns (read only on the click), so
/// the block can show a placeholder where the copy holds a secret.
fn block_as(
    ui: &mut egui::Ui,
    index: usize,
    caption: &str,
    body: &str,
    copy: impl FnOnce() -> Option<String>,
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
    let was_copied = ui.data(|d| d.get_temp::<usize>(copied_id())) == Some(index);
    let label = i18n::t(if was_copied {
        Key::SettingsMcpCopied
    } else {
        Key::SettingsMcpCopy
    });
    if theme::icon_text_button(ui, theme::ButtonKind::Secondary, None, label, true, true).clicked()
    {
        if let Some(text) = copy() {
            ui.ctx().copy_text(text);
            ui.data_mut(|d| d.insert_temp(copied_id(), index));
            // The button label changes too, but a toast reaches a screen reader and shows after
            // the pointer has left the button.
            super::toast::notify(
                ui.ctx(),
                super::toast::ToastKind::Success,
                i18n::t(Key::SettingsMcpCopied),
            );
        } else {
            super::toast::notify(
                ui.ctx(),
                super::toast::ToastKind::Error,
                i18n::t(Key::McpHttpStatusNoToken),
            );
        }
    }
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

/// Where the revealed token is kept while it is on screen: egui's temporary memory only.
fn revealed_id() -> egui::Id {
    egui::Id::unique("camdeck.settings.mcp.http.revealed")
}

/// Forgets a revealed token; called while the HTTP panel is not shown.
pub fn forget_revealed(ui: &egui::Ui) {
    ui.data_mut(|d| d.remove_temp::<String>(revealed_id()));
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
            Some(setup.claude_code(token.expose_secret()))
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
    let revealed: Option<String> = ui.data(|d| d.get_temp(revealed_id()));
    let shown = revealed.clone().unwrap_or_else(|| "\u{2022}".repeat(12));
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
                ui.data_mut(|d| d.remove_temp::<String>(revealed_id()));
            } else if let Ok(token) = mcp_http::stored_token(view.store.as_ref()) {
                let text = token.expose_secret().to_owned();
                ui.data_mut(|d| d.insert_temp(revealed_id(), text));
            } else {
                super::toast::notify(
                    ui.ctx(),
                    super::toast::ToastKind::Error,
                    i18n::t(Key::McpHttpStatusNoToken),
                );
            }
        }
        if theme::icon_text_button(
            ui,
            theme::ButtonKind::Secondary,
            None,
            i18n::t(Key::McpHttpCopyToken),
            true,
            true,
        )
        .clicked()
        {
            match mcp_http::stored_token(view.store.as_ref()) {
                Ok(token) => {
                    ui.ctx().copy_text(token.expose_secret().to_owned());
                    super::toast::notify(
                        ui.ctx(),
                        super::toast::ToastKind::Success,
                        i18n::t(Key::SettingsMcpCopied),
                    );
                }
                Err(_) => super::toast::notify(
                    ui.ctx(),
                    super::toast::ToastKind::Error,
                    i18n::t(Key::McpHttpStatusNoToken),
                ),
            }
        }
        if theme::icon_text_button(
            ui,
            theme::ButtonKind::Danger,
            None,
            i18n::t(Key::McpHttpRegenerate),
            true,
            true,
        )
        .clicked()
        {
            ui.data_mut(|d| d.remove_temp::<String>(revealed_id()));
            msgs.push(Msg::McpHttpRegenerate);
            super::toast::notify(
                ui.ctx(),
                super::toast::ToastKind::Success,
                i18n::t(Key::McpHttpRegenerated),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Program Files\Peeper\peeper-mcp.exe";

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
