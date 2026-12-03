//! Owner: T23. UI: settings.
//!
//! Appearance (language, theme), storage folders, and a collapsed Advanced section (decode mode,
//! log level, read-only data folder). There is no native folder picker (no `rfd` dependency), so
//! the folder text fields are the picker: the user types or pastes a path and presses Apply.
//! [`accept_dir`] decides whether CamDeck may write there; it is also used by the Studio import
//! for `PhotoPath`. Every user-visible string goes through [`crate::i18n`].

use std::fmt;
use std::path::{Component, Path, PathBuf, Prefix};

use eframe::egui;

use camdeck_config::model::{LanguagePref, ThemePref};
use camdeck_core::caps::DecodeMode;

use super::{DialogContext, icons, modal, theme};
use crate::i18n::{self, Key};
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
    i18n::t(match e {
        DirRejected::SystemDrive => Key::DirRejectedSystemDrive,
        DirRejected::NotAbsolute => Key::DirRejectedNotAbsolute,
    })
}

#[derive(Debug, Default)]
pub struct SettingsState {
    input: String,
    loaded: bool,
    error: Option<DirRejected>,
    focus_first: bool,
    record: RecordDirField,
    pub pad: super::pad_settings::PadPanel,
    /// The detection model's state, copied from the grid each frame.
    pub detect_model: crate::detect::worker::ModelState,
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

/// A labelled folder field with Reset / Apply actions. Returns whether Enter was pressed in the
/// field and which action (0 = reset, 1 = apply) was clicked.
fn folder_field(
    ui: &mut egui::Ui,
    label: &str,
    input: &mut String,
    custom: bool,
    focus: bool,
) -> (bool, Option<usize>) {
    let label = ui.label(label);
    let edit = ui
        .add(egui::TextEdit::singleline(input).desired_width(360.0))
        .labelled_by(label.id)
        .on_hover_text(i18n::t(Key::SettingsDirTooltip));
    theme::focus_if(ui, &edit, focus);
    let field_enter = theme::text_edit_enter(ui, &edit);
    let actions = [
        theme::DialogAction::secondary(i18n::t(Key::ResetDefault)).enabled(custom),
        theme::DialogAction::primary(i18n::t(Key::Apply)),
    ];
    (field_enter, theme::dialog_actions(ui, &actions))
}

fn error_line(ui: &mut egui::Ui, error: Option<DirRejected>) {
    if let Some(e) = error {
        ui.colored_label(theme::palette().error, rejected_text(e));
    }
}

/// The recordings folder row. Enter only submits from its own field, so it never steals the
/// dialog's Enter from the snapshot folder.
fn record_dir_row(ui: &mut egui::Ui, state: &AppState, field: &mut RecordDirField) -> Option<Msg> {
    let mut msg = None;
    ui.push_id("camdeck.settings.record_dir", |ui| {
        let custom = state.settings.record_dir.is_some();
        if !field.loaded {
            field.input = state.record_dir().display().to_string();
            field.loaded = true;
        }
        let (field_enter, clicked) =
            folder_field(ui, i18n::record_dir(), &mut field.input, custom, false);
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
        error_line(ui, field.error);
    });
    msg
}

/// A label followed by a combo box over `options`; returns the newly picked option, if any.
/// The label names the combo for assistive technology.
fn pref_combo<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: &'static str,
    label: &str,
    current: T,
    options: &[T],
    text: fn(T) -> &'static str,
) -> Option<T> {
    let mut picked = None;
    let label = ui.label(label);
    let combo = egui::ComboBox::from_id_salt(id)
        .selected_text(text(current))
        .show_ui(ui, |ui| {
            for &opt in options {
                if ui.selectable_label(current == opt, text(opt)).clicked() && current != opt {
                    picked = Some(opt);
                }
            }
        });
    let _ = combo.response.labelled_by(label.id);
    picked
}

impl SettingsState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn request_focus(&mut self) {
        self.focus_first = true;
    }
}

/// The start-at-sign-in and update checkboxes and the About button.
fn startup_rows(ui: &mut egui::Ui, state: &AppState) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let mut run_on_startup = state.settings.run_on_startup;
    if ui
        .checkbox(&mut run_on_startup, i18n::t(Key::SettingsRunOnStartup))
        .changed()
    {
        msgs.push(Msg::SetRunOnStartup(run_on_startup));
    }
    let mut auto = state.settings.updates.auto_check;
    if ui
        .checkbox(&mut auto, i18n::t(Key::SettingsAutoUpdates))
        .changed()
    {
        msgs.push(Msg::SetAutoUpdates(auto));
    }
    if ui.button(i18n::t(Key::SettingsAbout)).clicked() {
        msgs.push(Msg::OpenAbout);
    }
    msgs
}

const LOG_LEVELS: [&str; 5] = ["error", "warn", "info", "debug", "trace"];

pub fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    mem: &mut SettingsState,
) -> Vec<Msg> {
    modal::show_inline(
        ui,
        "camdeck.settings.inline",
        mem,
        |ui, mem| show_body(ui, state, dialogs, mem),
        |ui, _mem, mut msgs| {
            msgs.extend(show_footer(ui));
            msgs
        },
    )
}

pub fn show_footer(ui: &mut egui::Ui) -> Vec<Msg> {
    let clicked = theme::dialog_actions(ui, &[theme::DialogAction::secondary(i18n::t(Key::Close))]);
    if clicked == Some(0) {
        vec![Msg::CloseDialog]
    } else {
        Vec::new()
    }
}

pub fn show_body(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    mem: &mut SettingsState,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let popup_was_open = egui::Popup::is_any_open(ui.ctx());

    ui.strong(i18n::t(Key::SettingsAppearance));
    egui::Grid::new("camdeck.settings.appearance")
        .num_columns(2)
        .show(ui, |ui| {
            if let Some(pref) = pref_combo(
                ui,
                "camdeck.settings.language",
                i18n::t(Key::SettingsLanguage),
                state.settings.language,
                &[LanguagePref::System, LanguagePref::Vi, LanguagePref::En],
                i18n::language_pref_label,
            ) {
                msgs.push(Msg::SetLanguage(pref));
            }
            ui.end_row();
            if let Some(pref) = pref_combo(
                ui,
                "camdeck.settings.theme",
                i18n::t(Key::SettingsTheme),
                state.settings.theme,
                &[ThemePref::System, ThemePref::Light, ThemePref::Dark],
                i18n::theme_pref_label,
            ) {
                msgs.push(Msg::SetTheme(pref));
            }
            ui.end_row();
        });
    let mut system_title_bar = state.settings.system_title_bar;
    if ui
        .checkbox(&mut system_title_bar, i18n::t(Key::SettingsSystemTitleBar))
        .changed()
    {
        msgs.push(Msg::SetSystemTitleBar(system_title_bar));
    }
    ui.separator();

    ui.strong(i18n::t(Key::SettingsStartup));
    msgs.extend(startup_rows(ui, state));
    ui.separator();

    ui.strong(i18n::t(Key::SettingsStorage));
    let custom = state.settings.snapshot_dir.is_some();
    if !mem.loaded {
        mem.input = state.snapshot_dir().display().to_string();
        mem.loaded = true;
    }
    let (field_enter, clicked) = folder_field(
        ui,
        i18n::t(Key::SettingsSnapshotsDir),
        &mut mem.input,
        custom,
        std::mem::take(&mut mem.focus_first),
    );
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
    error_line(ui, mem.error);
    ui.add_space(theme::space::SM);

    msgs.extend(record_dir_row(ui, state, &mut mem.record));
    ui.separator();

    ui.strong(i18n::t(Key::SettingsNotifications));
    let mut notif_cfg = state.settings.notifications.clone();
    let mut notif_changed = false;

    if ui
        .checkbox(
            &mut notif_cfg.enabled,
            i18n::t(Key::SettingsNotificationsEnabled),
        )
        .changed()
    {
        notif_changed = true;
    }

    if notif_cfg.enabled {
        ui.add_space(theme::space::XS);
        let mut dnd_enabled = notif_cfg.dnd.is_some();
        if ui
            .checkbox(&mut dnd_enabled, i18n::t(Key::SettingsNotificationsDnd))
            .changed()
        {
            if dnd_enabled {
                notif_cfg.dnd = Some(camdeck_config::model::DndSchedule {
                    start: (22, 0),
                    end: (7, 0),
                });
            } else {
                notif_cfg.dnd = None;
            }
            notif_changed = true;
        }

        if let Some(dnd) = &mut notif_cfg.dnd {
            ui.horizontal(|ui| {
                ui.label(i18n::t(Key::SettingsNotificationsDndRange));
                let mut s_h = dnd.start.0;
                let mut s_m = dnd.start.1;
                let mut e_h = dnd.end.0;
                let mut e_m = dnd.end.1;
                if ui
                    .add(egui::DragValue::new(&mut s_h).range(0..=23))
                    .changed()
                {
                    dnd.start.0 = s_h;
                    notif_changed = true;
                }
                ui.label(":");
                if ui
                    .add(egui::DragValue::new(&mut s_m).range(0..=59))
                    .changed()
                {
                    dnd.start.1 = s_m;
                    notif_changed = true;
                }
                ui.label("–");
                if ui
                    .add(egui::DragValue::new(&mut e_h).range(0..=23))
                    .changed()
                {
                    dnd.end.0 = e_h;
                    notif_changed = true;
                }
                ui.label(":");
                if ui
                    .add(egui::DragValue::new(&mut e_m).range(0..=59))
                    .changed()
                {
                    dnd.end.1 = e_m;
                    notif_changed = true;
                }
            });
        }

        egui::CollapsingHeader::new(i18n::t(Key::SettingsNotificationsKinds))
            .id_salt("camdeck.settings.notif_kinds")
            .default_open(false)
            .show(ui, |ui| {
                let other = camdeck_core::caps::EventKind::Other("".into());
                let kinds = camdeck_core::caps::EventKind::KNOWN
                    .iter()
                    .chain(std::iter::once(&other));
                let fg = theme::palette().text_muted;
                egui::Grid::new("camdeck.settings.notif_kinds.grid")
                    .num_columns(2)
                    .spacing([theme::space::LG, theme::space::XS])
                    .show(ui, |ui| {
                        for (i, kind) in kinds.enumerate() {
                            let key = kind.filter_key();
                            let mut enabled = notif_cfg.kind_enabled(key);
                            ui.horizontal(|ui| {
                                icons::glyph(ui, icons::event_kind_icon(kind), 14.0, fg);
                                if ui
                                    .checkbox(&mut enabled, i18n::event_kind_label(kind))
                                    .changed()
                                {
                                    notif_cfg.set_kind_enabled(key, enabled);
                                    notif_changed = true;
                                }
                            });
                            if i % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });
            });

        if !state.cameras.is_empty() {
            egui::CollapsingHeader::new(i18n::t(Key::SettingsNotificationsCameras))
                .id_salt("camdeck.settings.notif_cameras")
                .default_open(false)
                .show(ui, |ui| {
                    for cam in &state.cameras {
                        let cam_id_str = cam.id.as_str();
                        let mut enabled =
                            notif_cfg.cameras.get(cam_id_str).copied().unwrap_or(true);
                        let name = state.display_name(&cam.id);
                        if ui.checkbox(&mut enabled, name).changed() {
                            notif_cfg.cameras.insert(cam_id_str.to_string(), enabled);
                            notif_changed = true;
                        }
                    }
                });
        }
    }

    if notif_changed {
        msgs.push(Msg::SetNotificationConfig(notif_cfg));
    }
    ui.separator();
    msgs.extend(super::pad_settings::show(ui, state, &mut mem.pad));
    ui.separator();
    msgs.extend(super::detect_overlay::settings_section(
        ui,
        state,
        &mem.detect_model,
    ));
    ui.separator();

    // The id is language independent so switching language keeps the section open or closed.
    egui::CollapsingHeader::new(i18n::t(Key::SettingsAdvanced))
        .id_salt("camdeck.settings.advanced")
        .default_open(false)
        .show(ui, |ui| {
            egui::Grid::new("camdeck.settings.advanced_grid")
                .num_columns(2)
                .show(ui, |ui| advanced_rows(ui, state, dialogs, &mut msgs));
        });
    msgs
}

/// The rows of the collapsed Advanced section: decode mode, log level and the data folder.
fn advanced_rows(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    msgs: &mut Vec<Msg>,
) {
    ui.label(i18n::t(Key::SettingsDecode));
    ui.horizontal(|ui| {
        for (mode, label) in [
            (DecodeMode::Auto, i18n::t(Key::SettingsDecodeAuto)),
            (DecodeMode::Cpu, i18n::t(Key::SettingsDecodeCpu)),
        ] {
            let resp = ui
                .radio(state.settings.decode == mode, label)
                .on_hover_text(i18n::t(Key::SettingsDecodeTooltip));
            if resp.clicked() && state.settings.decode != mode {
                msgs.push(Msg::SetDecodeMode(mode));
            }
        }
    });
    ui.end_row();

    let current = state.settings.log_level.as_deref();
    let log_label = ui.label(i18n::t(Key::SettingsLogLevel));
    let combo = egui::ComboBox::from_id_salt("camdeck.settings.log_level")
        .selected_text(current.unwrap_or(i18n::t(Key::SettingsLogDefault)))
        .show_ui(ui, |ui| {
            let default_picked = ui
                .selectable_label(current.is_none(), i18n::t(Key::SettingsLogDefault))
                .clicked();
            if default_picked && current.is_some() {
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
    combo
        .response
        .labelled_by(log_label.id)
        .on_hover_text(i18n::t(Key::SettingsLogRestartTip));
    ui.end_row();

    ui.label(i18n::t(Key::SettingsDataDir));
    ui.label(dialogs.data_dir.root().display().to_string());
    ui.end_row();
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

    /// Restores the default test language even when an assertion panics.
    struct RestoreVi;

    impl Drop for RestoreVi {
        fn drop(&mut self) {
            crate::i18n::set_lang(crate::i18n::Lang::Vi);
        }
    }

    fn collect_text(shape: &egui::Shape, out: &mut String) {
        match shape {
            egui::Shape::Text(t) => {
                out.push_str(t.galley.text());
                out.push('\n');
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect_text(s, out)),
            _ => {}
        }
    }

    #[test]
    fn settings_dialog_follows_the_active_language() {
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
        let state = AppState::new(&data_dir, &Config::default(), Layout::default());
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

        let _restore = RestoreVi;
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut mem = SettingsState::default();
        // Two frames so layout-sizing passes settle; the text of the second frame is returned.
        let mut render = || {
            let mut text = String::new();
            for _ in 0..2 {
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    let _ = show(ui, &state, &dialogs_ctx, &mut mem);
                });
                out.textures_delta.clear();
                text.clear();
                out.shapes
                    .iter()
                    .for_each(|c| collect_text(&c.shape, &mut text));
            }
            text
        };

        crate::i18n::set_lang(crate::i18n::Lang::Vi);
        let vi = render();
        for want in [
            "Giao diện",
            "Ngôn ngữ",
            "Chế độ màu",
            "Lưu trữ",
            "Ảnh chụp",
            "Nâng cao",
        ] {
            assert!(
                vi.contains(want),
                "Vietnamese label {want:?} missing in {vi:?}"
            );
        }

        crate::i18n::set_lang(crate::i18n::Lang::En);
        let en = render();
        for want in [
            "Appearance",
            "Language",
            "Theme",
            "Storage",
            "Snapshots",
            "Advanced",
        ] {
            assert!(
                en.contains(want),
                "English label {want:?} missing in {en:?}"
            );
        }
        assert!(!en.contains("Giao diện"), "stale Vietnamese text in {en:?}");
    }
}
