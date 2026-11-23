//! Owner: T23. UI: settings.
//!
//! Decode mode, snapshot folder, log level and the (read-only) data folder. There is no native
//! folder picker (no `rfd` dependency), so the snapshot folder text field is the picker: the
//! user types or pastes a path and presses "Áp dụng". [`accept_dir`] decides whether CamDeck may
//! write there; it is also used by the Studio import for `PhotoPath`.
//!
//! The data folder comes from [`SettingsServices`], installed once by the composition root with
//! [`install`]. Without it the dialog still works and shows "—" for the data folder.

use std::fmt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::{Arc, Mutex, PoisonError};

use eframe::egui;

use camdeck_core::caps::DecodeMode;

use crate::state::{AppState, Msg};

/// Why [`accept_dir`] refused a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirRejected {
    /// The folder is on the system drive (C:).
    SystemDrive,
    /// The path is not absolute.
    NotAbsolute,
}

impl fmt::Display for DirRejected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            DirRejected::SystemDrive => "folder is on the system drive",
            DirRejected::NotAbsolute => "folder path is not absolute",
        })
    }
}

impl std::error::Error for DirRejected {}

/// True when the drive letter `d` is `C` or the letter of the `SystemDrive` environment variable.
fn is_system_drive(d: u8) -> bool {
    let env_letter = std::env::var("SystemDrive")
        .ok()
        .and_then(|v| v.bytes().next());
    d.eq_ignore_ascii_case(&b'C') || env_letter.is_some_and(|e| d.eq_ignore_ascii_case(&e))
}

/// A folder CamDeck may write to: absolute and not on the system drive (C:).
pub fn accept_dir(p: &Path) -> Result<PathBuf, DirRejected> {
    if !p.is_absolute() {
        return Err(DirRejected::NotAbsolute);
    }
    if let Some(Component::Prefix(prefix)) = p.components().next()
        && let Prefix::Disk(d) | Prefix::VerbatimDisk(d) = prefix.kind()
        && is_system_drive(d)
    {
        return Err(DirRejected::SystemDrive);
    }
    Ok(p.to_path_buf())
}

/// The message for the text typed in the snapshot folder field.
fn snapshot_dir_msg(input: &str) -> Result<Msg, DirRejected> {
    accept_dir(Path::new(input.trim())).map(|p| Msg::SetSnapshotDir(Some(p)))
}

fn rejected_text(e: DirRejected) -> &'static str {
    match e {
        DirRejected::SystemDrive => "Không thể lưu ảnh vào ổ C:. Hãy chọn thư mục trên ổ khác.",
        DirRejected::NotAbsolute => "Đường dẫn phải là đường dẫn tuyệt đối.",
    }
}

/// What the settings dialog needs from the composition root.
#[derive(Clone, Debug)]
pub struct SettingsServices {
    /// The CamDeck data folder, shown read-only.
    pub data_dir: PathBuf,
}

fn services_id() -> egui::Id {
    egui::Id::unique("camdeck.settings.services")
}

/// Makes `services` available to [`show`]. Call once at startup.
pub fn install(ctx: &egui::Context, services: SettingsServices) {
    ctx.data_mut(|d| d.insert_temp(services_id(), Arc::new(services)));
}

/// Whether [`install`] ran for this context.
pub fn installed(ctx: &egui::Context) -> bool {
    services(ctx).is_some()
}

fn services(ctx: &egui::Context) -> Option<Arc<SettingsServices>> {
    ctx.data(|d| d.get_temp::<Arc<SettingsServices>>(services_id()))
}

/// What the dialog remembers between frames.
#[derive(Default)]
struct SettingsMemory {
    /// Text in the snapshot folder field; reloaded from the state while `loaded` is false.
    input: String,
    loaded: bool,
    error: Option<DirRejected>,
}

type Shared = Arc<Mutex<SettingsMemory>>;

fn memory(ctx: &egui::Context) -> Shared {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Shared>(egui::Id::unique("camdeck.settings.memory"))
            .clone()
    })
}

const LOG_LEVELS: [&str; 5] = ["error", "warn", "info", "debug", "trace"];

/// Body of the Settings dialog window.
pub fn show(ui: &mut egui::Ui, state: &AppState) -> Vec<Msg> {
    let ctx = ui.ctx().clone();
    let shared = memory(&ctx);
    let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
    let mem = &mut *guard;
    let mut msgs = Vec::new();

    ui.strong("Giải mã video");
    ui.horizontal(|ui| {
        for (mode, label) in [(DecodeMode::Auto, "Tự động"), (DecodeMode::Cpu, "CPU")] {
            if ui.radio(state.settings.decode == mode, label).clicked()
                && state.settings.decode != mode
            {
                msgs.push(Msg::SetDecodeMode(mode));
            }
        }
    });
    ui.separator();

    ui.strong("Thư mục lưu ảnh");
    let custom = state.settings.snapshot_dir.is_some();
    ui.label(format!(
        "Hiện tại: {}{}",
        state.snapshot_dir().display(),
        if custom { "" } else { " (mặc định)" }
    ));
    if !mem.loaded {
        mem.input = state.snapshot_dir().display().to_string();
        mem.loaded = true;
    }
    ui.add(egui::TextEdit::singleline(&mut mem.input).desired_width(360.0));
    ui.horizontal(|ui| {
        if ui.button("Áp dụng").clicked() {
            match snapshot_dir_msg(&mem.input) {
                Ok(msg) => {
                    mem.error = None;
                    msgs.push(msg);
                }
                Err(e) => mem.error = Some(e),
            }
        }
        if ui
            .add_enabled(custom, egui::Button::new("Mặc định"))
            .clicked()
        {
            mem.error = None;
            mem.loaded = false;
            msgs.push(Msg::SetSnapshotDir(None));
        }
    });
    if let Some(e) = mem.error {
        ui.colored_label(egui::Color32::RED, rejected_text(e));
    }
    ui.separator();

    ui.strong("Mức nhật ký");
    let current = state.settings.log_level.as_deref();
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("camdeck.settings.log_level")
            .selected_text(current.unwrap_or("Mặc định"))
            .show_ui(ui, |ui| {
                if ui.selectable_label(current.is_none(), "Mặc định").clicked() && current.is_some()
                {
                    msgs.push(Msg::SetLogLevel(None));
                }
                for level in LOG_LEVELS {
                    if ui.selectable_label(current == Some(level), level).clicked()
                        && current != Some(level)
                    {
                        msgs.push(Msg::SetLogLevel(Some(level.to_owned())));
                    }
                }
            });
        ui.weak("áp dụng sau khi khởi động lại");
    });
    ui.separator();

    ui.strong("Thư mục dữ liệu");
    match services(&ctx) {
        Some(s) => ui.label(s.data_dir.display().to_string()),
        None => ui.weak("—"),
    };
    msgs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn photo_path_on_c_is_skipped() {
        for p in [r"C:\Users\x\Pictures", r"c:\x", r"\\?\C:\x"] {
            assert_eq!(
                accept_dir(Path::new(p)),
                Err(DirRejected::SystemDrive),
                "{p}"
            );
        }
        assert_eq!(
            accept_dir(Path::new("photos")),
            Err(DirRejected::NotAbsolute)
        );
        assert_eq!(
            accept_dir(Path::new(r"E:\Photos")),
            Ok(PathBuf::from(r"E:\Photos"))
        );
    }

    #[cfg(windows)]
    #[test]
    fn unc_and_rooted_paths() {
        assert!(accept_dir(Path::new(r"\\server\share\x")).is_ok());
        assert_eq!(accept_dir(Path::new(r"\x")), Err(DirRejected::NotAbsolute));
    }

    #[test]
    fn empty_input_is_not_absolute() {
        assert_eq!(
            snapshot_dir_msg("   ").unwrap_err(),
            DirRejected::NotAbsolute
        );
    }

    #[cfg(windows)]
    #[test]
    fn snapshot_dir_msg_accepts_trimmed_path_and_rejects_c() {
        let msg = snapshot_dir_msg(r"  E:\Photos ").unwrap();
        assert!(matches!(msg, Msg::SetSnapshotDir(Some(p)) if p == Path::new(r"E:\Photos")));
        assert_eq!(
            snapshot_dir_msg(r"C:\Pictures").unwrap_err(),
            DirRejected::SystemDrive
        );
    }
}
