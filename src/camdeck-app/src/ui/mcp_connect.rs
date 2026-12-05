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

use eframe::egui::{self, RichText};
use serde_json::json;

use super::theme::{self, space, text};
use crate::i18n::{self, Key};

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
        ui.ctx().copy_text(body.to_owned());
        ui.data_mut(|d| d.insert_temp(copied_id(), index));
        // The button label changes too, but a toast reaches a screen reader and shows after the
        // pointer has left the button.
        super::toast::notify(
            ui.ctx(),
            super::toast::ToastKind::Success,
            i18n::t(Key::SettingsMcpCopied),
        );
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
}
