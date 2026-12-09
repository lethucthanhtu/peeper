//! UI: how to connect an AI app to Peeper (MCP).
//!
//! Shown under the MCP switches in Settings > MCP while agent access is on. [`http_panel`] shows
//! the loopback address, its port and the token; [`panel`] gives a ready-to-paste setup for Claude
//! Code, Codex, Cursor, VS Code, Gemini CLI and Orca, each with a Copy button, and an Install button for
//! Claude Desktop that opens the `peeper.mcpb` extension next to `peeper.exe`. The text of each
//! setup is built by [`HttpSetup`], a pure value, so it is unit-tested without a window. None of
//! the setups holds the token: they read it from an environment variable, ask for it or show a
//! placeholder. The snippets are configuration for other programs, so they stay in English
//! whatever the app language is; only the captions go through [`crate::i18n`].

use std::fmt;
use std::io;
use std::os::windows::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use secrecy::{ExposeSecret as _, SecretString};
use serde_json::json;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR};

use camdeck_core::secret::SecretStore;

use super::theme::{self, space, text};
use crate::i18n::{self, Key};
use crate::mcp_clipboard;
use crate::mcp_http::{self, HttpStatus};
use crate::state::Msg;

/// The name MCP clients list the server under.
const SERVER_NAME: &str = "peeper";
/// The Claude Desktop extension, installed next to `peeper.exe`.
const MCPB_FILE: &str = "peeper.mcpb";

/// Opens a file with the program Windows has registered for it. A seam, so tests do not start a
/// real program.
pub trait Opener: Send + Sync {
    /// Opens `path`, or says why it could not be opened.
    fn open(&self, path: &Path) -> io::Result<()>;
}

/// [`Opener`] over `ShellExecuteW` with the "open" verb.
#[derive(Clone, Copy, Debug, Default)]
pub struct ShellOpener;

impl Opener for ShellOpener {
    #[allow(unsafe_code)] // one FFI call; see the SAFETY note.
    fn open(&self, path: &Path) -> io::Result<()> {
        // ShellExecute reads a NUL-terminated string; a path with an inner NUL cannot be one.
        if path.as_os_str().encode_wide().any(|unit| unit == 0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the path holds a NUL character",
            ));
        }
        let file = HSTRING::from(path.as_os_str());
        // SAFETY: `file` and the verb are NUL-terminated UTF-16 strings that live for the whole
        // call; the parent window, parameters and directory are null, which the function allows.
        let result = unsafe {
            ShellExecuteW(
                None,
                &HSTRING::from("open"),
                &file,
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        // A value above 32 is success; anything else is an error code (SE_ERR_*, ERROR_*).
        let code = result.0 as isize;
        if code > 32 {
            Ok(())
        } else {
            Err(io::Error::other(format!("ShellExecute failed ({code})")))
        }
    }
}

/// The Claude Desktop install: the extension file and the program that opens it. Both are
/// injectable; tests give a fake opener and a file in a temporary folder.
#[derive(Clone)]
pub struct DesktopInstall {
    opener: Arc<dyn Opener>,
    mcpb: PathBuf,
}

impl Default for DesktopInstall {
    /// The real opener and the extension next to the running `peeper.exe`.
    fn default() -> Self {
        let dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        Self::new(Arc::new(ShellOpener), mcpb_path(&dir))
    }
}

impl fmt::Debug for DesktopInstall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DesktopInstall")
            .field("mcpb", &self.mcpb)
            .finish_non_exhaustive()
    }
}

impl DesktopInstall {
    pub fn new(opener: Arc<dyn Opener>, mcpb: PathBuf) -> Self {
        Self { opener, mcpb }
    }

    /// Where the extension should be.
    pub fn mcpb(&self) -> &Path {
        &self.mcpb
    }

    /// The Claude Desktop part: an Install button and the two steps, or a note when this build
    /// has no extension file.
    fn show(&self, ui: &mut egui::Ui, port: u16) {
        let p = theme::palette();
        ui.add_space(space::MD);
        ui.label(
            RichText::new(i18n::t(Key::McpDesktopTitle))
                .font(theme::font(text::BODY_SM))
                .color(p.text_muted),
        );
        ui.add_space(space::XS);
        if !self.present(ui.ctx()) {
            ui.label(
                RichText::new(i18n::t(Key::McpDesktopMissing))
                    .font(theme::font(text::CAPTION))
                    .color(p.text_muted),
            );
            return;
        }
        let install = theme::add_button(
            ui,
            theme::ButtonKind::Primary,
            i18n::t(Key::McpDesktopInstall),
            true,
        );
        if install.clicked()
            && let Err(err) = self.opener.open(&self.mcpb)
        {
            tracing::warn!(error = %err, "could not open the Claude Desktop extension");
            super::toast::notify(
                ui.ctx(),
                super::toast::ToastKind::Error,
                i18n::t(Key::McpDesktopOpenFailed),
            );
        }
        ui.add_space(space::XS);
        for step in [
            i18n::t(Key::McpDesktopStep1).to_owned(),
            i18n::mcp_desktop_step2(port),
        ] {
            ui.label(
                RichText::new(step)
                    .font(theme::font(text::CAPTION))
                    .color(p.text_muted),
            );
        }
    }

    /// Whether the extension file exists. The disk is asked at most every [`PRESENT_EVERY`], not
    /// on every frame.
    fn present(&self, ctx: &egui::Context) -> bool {
        let id = egui::Id::unique(("camdeck.settings.mcp.mcpb.present", &self.mcpb));
        let now = Instant::now();
        let cached: Option<(Instant, bool)> = ctx.data(|d| d.get_temp(id));
        match cached {
            Some((at, present)) if now.saturating_duration_since(at) < PRESENT_EVERY => present,
            _ => {
                let present = self.mcpb.is_file();
                ctx.data_mut(|d| d.insert_temp(id, (now, present)));
                present
            }
        }
    }
}

/// How often the extension file is looked for again while the panel is on screen.
const PRESENT_EVERY: Duration = Duration::from_secs(2);

/// The extension file for Peeper running from `exe_dir`. A `\\?\` prefix is dropped (a
/// `\\?\UNC\server\share` path becomes `\\server\share`): the shell does not always take it.
pub fn mcpb_path(exe_dir: &Path) -> PathBuf {
    let path = exe_dir.join(MCPB_FILE);
    let shown = path.to_string_lossy();
    if let Some(unc) = shown.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{unc}"));
    }
    match shown.strip_prefix(r"\\?\") {
        Some(plain) => PathBuf::from(plain),
        None => path,
    }
}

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

/// What the HTTP panel needs: the saved port, how the server is doing, and where the token is.
pub struct HttpView<'a> {
    pub port: u16,
    pub status: HttpStatus,
    pub store: &'a Arc<dyn SecretStore>,
}

/// The stand-in for the token in a snippet that has no way to read a variable.
const TOKEN_PLACEHOLDER: &str = "<token>";
/// The environment variable the `${...}` snippets read the token from.
const TOKEN_ENV: &str = "PEEPER_MCP_TOKEN";

/// The setups for clients that connect to the loopback HTTP address. None of them holds the
/// token: they read it from an environment variable, ask for it, or show a placeholder to
/// replace.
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

    /// The `claude mcp add` command. The header is in single quotes so PowerShell and bash keep
    /// `${PEEPER_MCP_TOKEN}` as it is, and Claude Code reads the variable when it connects.
    pub fn claude_code(&self) -> String {
        format!(
            "claude mcp add --transport http {SERVER_NAME} {} --header 'Authorization: Bearer ${{{TOKEN_ENV}}}'",
            self.url()
        )
    }

    /// The `codex mcp add` command; Codex reads the bearer token from the variable.
    pub fn codex(&self) -> String {
        format!(
            "codex mcp add {SERVER_NAME} --url {} --bearer-token-env-var {TOKEN_ENV}",
            self.url()
        )
    }

    /// Gemini CLI's `settings.json`. Its documentation does not promise variables in headers, so
    /// the token is a placeholder to replace.
    #[allow(clippy::expect_used)] // a JSON value of strings always serializes
    pub fn gemini(&self) -> String {
        let doc = json!({ "mcpServers": { SERVER_NAME: {
            "httpUrl": self.url(),
            "headers": { "Authorization": format!("Bearer {TOKEN_PLACEHOLDER}") },
        } } });
        serde_json::to_string_pretty(&doc).expect("a JSON value always serializes")
    }

    /// Orca's "Add a server" paste. Orca stores the header as its own credential; a bare URL
    /// fails there, because Orca probes without a token, gets 401 and finds no OAuth.
    #[allow(clippy::expect_used)] // a JSON value of strings always serializes
    pub fn orca(&self) -> String {
        let doc = json!({ "mcpServers": { SERVER_NAME: {
            "type": "http",
            "url": self.url(),
            "headers": { "Authorization": format!("Bearer {TOKEN_PLACEHOLDER}") },
        } } });
        serde_json::to_string_pretty(&doc).expect("a JSON value always serializes")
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
        // The Settings page zeroes the item spacing; keep the three buttons a token apart.
        ui.spacing_mut().item_spacing.x = space::SM;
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
                    if copy(&ctx, Copied::Secret(token)) {
                        super::toast::notify(
                            &ctx,
                            super::toast::ToastKind::Success,
                            i18n::t(Key::SettingsMcpCopied),
                        );
                        true
                    } else {
                        super::toast::notify(
                            &ctx,
                            super::toast::ToastKind::Error,
                            i18n::t(Key::McpHttpCopyFailed),
                        );
                        false
                    }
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
            token: SecretString::from("pmcp_test_not_a_real_token".to_owned()),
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
                        token: SecretString::from("pmcp_test_not_a_real_token".to_owned()),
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

    #[test]
    fn the_http_address_is_loopback_with_the_port_and_path() {
        assert_eq!(HttpSetup::new(12345).url(), "http://127.0.0.1:12345/mcp");
    }

    #[test]
    fn the_http_snippets_are_valid_json_with_the_url_and_no_token() {
        let setup = HttpSetup::new(12345);
        for text in [setup.claude_code_json(), setup.vscode(), setup.cursor()] {
            let doc: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
            assert!(text.contains("http://127.0.0.1:12345/mcp"), "{text}");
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
    fn the_claude_code_command_reads_the_token_from_the_environment() {
        let cmd = HttpSetup::new(12345).claude_code();
        assert_eq!(
            cmd,
            "claude mcp add --transport http peeper http://127.0.0.1:12345/mcp --header 'Authorization: Bearer ${PEEPER_MCP_TOKEN}'"
        );
        assert!(!cmd.contains(crate::mcp_http::TOKEN_PREFIX), "{cmd}");
    }

    #[test]
    fn the_codex_command_names_the_url_and_the_token_variable() {
        assert_eq!(
            HttpSetup::new(12345).codex(),
            "codex mcp add peeper --url http://127.0.0.1:12345/mcp --bearer-token-env-var PEEPER_MCP_TOKEN"
        );
    }

    #[test]
    fn the_gemini_settings_use_the_http_url_and_a_token_placeholder() {
        let text = HttpSetup::new(12345).gemini();
        let doc: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        let server = &doc["mcpServers"]["peeper"];
        assert_eq!(server["httpUrl"], "http://127.0.0.1:12345/mcp");
        assert_eq!(server["headers"]["Authorization"], "Bearer <token>");
        assert!(!text.contains(crate::mcp_http::TOKEN_PREFIX), "{text}");
    }

    /// Orca only sends a bearer it stores itself: the paste must carry the header, or Orca probes
    /// the bare URL, gets 401, finds no OAuth and gives up.
    #[test]
    fn the_orca_paste_carries_the_authorization_header_and_no_token() {
        let setup = HttpSetup::new(12345);
        let text = setup.orca();
        assert!(!text.contains(crate::mcp_http::TOKEN_PREFIX), "{text}");
        let doc: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        let server = &doc["mcpServers"]["peeper"];
        assert_eq!(server["type"], "http");
        assert_eq!(server["url"], "http://127.0.0.1:12345/mcp");
        assert_eq!(server["headers"]["Authorization"], "Bearer <token>");
    }

    #[test]
    fn no_setup_names_the_stdio_helper() {
        let setup = HttpSetup::new(12345);
        for text in [
            setup.claude_code(),
            setup.claude_code_json(),
            setup.codex(),
            setup.cursor(),
            setup.vscode(),
            setup.gemini(),
            setup.orca(),
        ] {
            assert!(!text.contains("peeper-mcp"), "{text}");
            assert!(!text.contains("\"command\""), "{text}");
        }
    }

    #[test]
    fn the_extension_is_named_next_to_peeper() {
        let path = mcpb_path(Path::new("peeper-dir"));
        assert_eq!(path, Path::new("peeper-dir").join("peeper.mcpb"));
    }

    #[test]
    fn a_verbatim_prefix_is_not_kept() {
        let path = mcpb_path(Path::new(r"\\?\C:\Peeper"));
        assert_eq!(path, PathBuf::from(r"C:\Peeper\peeper.mcpb"));
    }

    #[test]
    fn a_verbatim_unc_prefix_becomes_a_plain_unc_path() {
        let path = mcpb_path(Path::new(r"\\?\UNC\nas\share\Peeper"));
        assert_eq!(path, PathBuf::from(r"\\nas\share\Peeper\peeper.mcpb"));
        // A path that only starts with the letters UNC is a normal verbatim path.
        let path = mcpb_path(Path::new(r"\\?\C:\UNCLE"));
        assert_eq!(path, PathBuf::from(r"C:\UNCLE\peeper.mcpb"));
    }

    #[test]
    fn the_shell_opener_refuses_a_path_with_a_nul() {
        let err = ShellOpener
            .open(Path::new("a\0b.mcpb"))
            .expect_err("a NUL ends the string");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }
}
