//! The Claude Desktop extension: the file next to `peeper.exe`, the program that opens it, and the
//! Install part of the connect help.

use std::fmt;
use std::io;
use std::os::windows::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR};

use crate::i18n::{self, Key};
use crate::ui::theme::{self, space, text};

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
    pub(super) fn show(&self, ui: &mut egui::Ui, port: u16) {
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
            crate::ui::toast::notify(
                ui.ctx(),
                crate::ui::toast::ToastKind::Error,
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

#[cfg(test)]
mod tests {
    use super::*;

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
