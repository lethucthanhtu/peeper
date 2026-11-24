//! Owner: T23. UI: settings.
//!
//! Decode mode, snapshot folder, log level and the (read-only) data folder. There is no native
//! folder picker (no `rfd` dependency), so the snapshot folder text field is the picker: the
//! user types or pastes a path and presses "Áp dụng". [`accept_dir`] decides whether CamDeck may
//! write there; it is also used by the Studio import for `PhotoPath`.

use std::fmt;
use std::path::{Component, Path, PathBuf, Prefix};

use eframe::egui;

use camdeck_core::caps::DecodeMode;

use super::{DialogContext, theme};
use crate::state::{AppState, Msg};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirRejected {
    SystemDrive,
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

fn snapshot_dir_msg(input: &str) -> Result<Msg, DirRejected> {
    accept_dir(Path::new(input.trim())).map(|p| Msg::SetSnapshotDir(Some(p)))
}

fn rejected_text(e: DirRejected) -> &'static str {
    match e {
        DirRejected::SystemDrive => "Không thể lưu vào ổ C:. Hãy chọn thư mục trên ổ khác.",
        DirRejected::NotAbsolute => "Đường dẫn phải là đường dẫn tuyệt đối.",
    }
}

#[derive(Debug, Default)]
pub struct SettingsState {
    input: String,
    loaded: bool,
    error: Option<DirRejected>,
    focus_first: bool,
    record: RecordDirField,
}

/// The recording folder field: same rules as the snapshot folder.
#[derive(Debug, Default)]
struct RecordDirField {
    input: String,
    loaded: bool,
    error: Option<DirRejected>,
}

fn record_dir_msg(input: &str) -> Result<Msg, DirRejected> {
    accept_dir(Path::new(input.trim())).map(|p| Msg::SetRecordDir(Some(p)))
}

/// The "Thư mục ghi hình" row. Enter only submits from its own field, so it never steals the
/// dialog's Enter from the snapshot folder.
fn record_dir_row(ui: &mut egui::Ui, state: &AppState, field: &mut RecordDirField) -> Option<Msg> {
    let mut msg = None;
    ui.push_id("camdeck.settings.record_dir", |ui| {
        ui.strong(crate::i18n::record_dir());
        let custom = state.settings.record_dir.is_some();
        ui.label(format!(
            "Hiện tại: {}{}",
            state.record_dir().display(),
            if custom { "" } else { " (mặc định)" }
        ));
        if !field.loaded {
            field.input = state.record_dir().display().to_string();
            field.loaded = true;
        }
        let edit = ui.add(egui::TextEdit::singleline(&mut field.input).desired_width(360.0));
        let field_enter = theme::text_edit_enter(ui, &edit);
        let actions = [
            theme::DialogAction::secondary("Mặc định").enabled(custom),
            theme::DialogAction::primary("Áp dụng"),
        ];
        let clicked = theme::dialog_actions(ui, &actions);
        if clicked == Some(1) || field_enter {
            match record_dir_msg(&field.input) {
                Ok(m) => {
                    field.error = None;
                    msg = Some(m);
                }
                Err(e) => field.error = Some(e),
            }
        } else if clicked == Some(0) {
            field.error = None;
            field.loaded = false;
            msg = Some(Msg::SetRecordDir(None));
        }
        if let Some(e) = field.error {
            ui.colored_label(theme::color::DANGER, rejected_text(e));
        }
    });
    msg
}

impl SettingsState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn request_focus(&mut self) {
        self.focus_first = true;
    }
}

const LOG_LEVELS: [&str; 5] = ["error", "warn", "info", "debug", "trace"];

pub fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    mem: &mut SettingsState,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let popup_was_open = egui::Popup::is_any_open(ui.ctx());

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
    let edit = ui.add(egui::TextEdit::singleline(&mut mem.input).desired_width(360.0));
    theme::focus_if(ui, &edit, std::mem::take(&mut mem.focus_first));
    let field_enter = theme::text_edit_enter(ui, &edit);
    let actions = [
        theme::DialogAction::secondary("Mặc định").enabled(custom),
        theme::DialogAction::primary("Áp dụng"),
    ];
    let clicked = theme::dialog_actions(ui, &actions);
    let apply = clicked == Some(1) || theme::dialog_enter(ui, field_enter, popup_was_open);
    if apply {
        match snapshot_dir_msg(&mem.input) {
            Ok(msg) => {
                mem.error = None;
                msgs.push(msg);
            }
            Err(e) => mem.error = Some(e),
        }
    } else if clicked == Some(0) {
        mem.error = None;
        mem.loaded = false;
        msgs.push(Msg::SetSnapshotDir(None));
    }
    if let Some(e) = mem.error {
        ui.colored_label(theme::color::ERROR, rejected_text(e));
    }
    ui.separator();

    msgs.extend(record_dir_row(ui, state, &mut mem.record));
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
    ui.label(dialogs.data_dir.root().display().to_string());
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

    #[cfg(windows)]
    #[test]
    fn record_dir_msg_accepts_trimmed_path_and_rejects_c() {
        let msg = record_dir_msg(r"  E:\Videos ").unwrap();
        assert!(matches!(msg, Msg::SetRecordDir(Some(p)) if p == Path::new(r"E:\Videos")));
        assert_eq!(
            record_dir_msg(r"C:\Videos").unwrap_err(),
            DirRejected::SystemDrive
        );
        assert_eq!(record_dir_msg(" ").unwrap_err(), DirRejected::NotAbsolute);
    }

    #[test]
    fn request_focus_focuses_snapshot_dir_and_enter_submits() {
        use std::collections::HashMap;
        use std::sync::{Arc, Mutex};

        use camdeck_config::model::{Config, Layout};
        use camdeck_config::paths::DataDir;
        use camdeck_core::secret::{InMemorySecretStore, SecretStore};

        let tokio = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        #[cfg(windows)]
        let target = r"E:\CamDeckSnapshots";
        #[cfg(not(windows))]
        let target = "/tmp/camdeck-snapshots";

        let mut state = AppState::new(&data_dir, &Config::default(), Layout::default());
        state.settings.snapshot_dir = Some(PathBuf::from(target));
        let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
        let states: super::super::bridges::StateLookup = Arc::new(|_| None);
        let login_steps = Arc::new(Mutex::new(HashMap::new()));
        let bridges_root = home.path().join("bridges");
        let dialogs_ctx = DialogContext {
            data_dir: &data_dir,
            store: &store,
            discovery: None,
            runtime_handle: tokio.handle(),
            bridges_root: &bridges_root,
            bridge_states: &states,
            login_steps: &login_steps,
        };

        let mut mem = SettingsState::default();
        mem.request_focus();

        let ctx = egui::Context::default();
        theme::install(&ctx);

        // Frame 1: show() requests focus on the snapshot dir TextEdit.
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let msgs = show(ui, &state, &dialogs_ctx, &mut mem);
            assert!(msgs.is_empty());
        });
        assert!(!mem.focus_first);

        // Frame 2: focus takes effect on the snapshot dir TextEdit.
        let mut focused_after_open = false;
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let msgs = show(ui, &state, &dialogs_ctx, &mut mem);
            assert!(msgs.is_empty());
            focused_after_open = ui.memory(|m| m.focused().is_some());
        });
        assert!(
            focused_after_open,
            "snapshot dir field should gain focus after request_focus"
        );

        // Frame 3: pressing Enter submits Msg::SetSnapshotDir(Some(...)).
        let enter_input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        let mut sent = Vec::new();
        theme::run_headless(&ctx, enter_input, |ui| {
            sent = show(ui, &state, &dialogs_ctx, &mut mem);
        });
        assert!(
            matches!(
                sent.as_slice(),
                [Msg::SetSnapshotDir(Some(p))] if p == Path::new(target)
            ),
            "expected SetSnapshotDir(Some({target})), got {sent:?}"
        );
        assert!(mem.error.is_none());
    }
}
