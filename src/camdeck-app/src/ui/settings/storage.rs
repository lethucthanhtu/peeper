//! Settings > Storage: the snapshot and recording folder fields, and [`accept_dir`].

use std::fmt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Arc;

use eframe::egui::{self, RichText};

use super::status_line::{Severity, status_line};
use super::*;
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::ui::folder_picker::{self, FolderPicker, PickSlot};
use crate::ui::theme::{self, space, text};

/// Why a typed folder cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirRejected {
    /// No longer returned by [`accept_dir`]: a folder on drive C: is allowed and Settings warns
    /// instead (UX-06). Kept until the callers that still match on it drop it.
    SystemDrive,
    /// The path is relative or empty.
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

pub(super) fn is_system_drive(d: u8) -> bool {
    let env_letter = std::env::var("SystemDrive")
        .ok()
        .and_then(|v| v.bytes().next());
    d.eq_ignore_ascii_case(&b'C') || env_letter.is_some_and(|e| d.eq_ignore_ascii_case(&e))
}

/// Whether `path` sits on the Windows system drive (C: or `%SystemDrive%`).
///
/// Local stand-in with the exact signature of `crate::storage_drive::is_on_system_drive`; the
/// call sites switch to that one when it lands.
pub(super) fn is_on_system_drive(path: &Path) -> bool {
    matches!(
        path.components().next(),
        Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(d) | Prefix::VerbatimDisk(d) if is_system_drive(d))
    )
}

/// A folder CamDeck may write to: any absolute path. A folder on drive C: is allowed; Settings
/// shows [`Key::SettingsDirOnSystemDrive`] under it.
pub fn accept_dir(p: &Path) -> Result<PathBuf, DirRejected> {
    if !p.is_absolute() {
        return Err(DirRejected::NotAbsolute);
    }
    Ok(camdeck_config::paths::collapse_separators(p))
}

/// Whether the typed folder differs from the one saved. Apply is on only then.
pub(super) fn has_unsaved(input: &str, saved: &Path) -> bool {
    accept_dir(Path::new(input.trim())).map_or(true, |typed| typed != saved)
}

pub(super) fn snapshot_dir_msg(input: &str) -> Result<Msg, DirRejected> {
    accept_dir(Path::new(input.trim())).map(|p| Msg::SetSnapshotDir(Some(p)))
}

pub(super) fn rejected_text(e: DirRejected) -> &'static str {
    i18n::t(match e {
        DirRejected::SystemDrive => Key::DirRejectedSystemDrive,
        DirRejected::NotAbsolute => Key::DirRejectedNotAbsolute,
    })
}

/// The recording folder field: same rules as the snapshot folder.
#[derive(Debug, Default)]
pub(super) struct RecordDirField {
    pub(super) input: String,
    pub(super) loaded: bool,
    pub(super) error: Option<DirRejected>,
    pub(super) pick: PickSlot,
}

/// The folder picker Settings opens. Defaults to the native Windows dialog.
#[derive(Clone)]
pub(super) struct PickerHandle(pub(super) Arc<dyn FolderPicker>);

impl Default for PickerHandle {
    fn default() -> Self {
        PickerHandle(folder_picker::native())
    }
}

impl fmt::Debug for PickerHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PickerHandle")
    }
}

/// What a folder field reported this frame.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct FieldEvents {
    /// Enter was pressed in the text field.
    enter: bool,
    /// Browse… was clicked.
    browse: bool,
    /// Reset was clicked.
    reset: bool,
    /// Apply was clicked.
    apply: bool,
}

/// Where the folder dialog opens: the typed folder when it is an absolute path, else the
/// dialog's own default.
pub(super) fn browse_start(input: &str) -> Option<PathBuf> {
    let p = Path::new(input.trim());
    p.is_absolute().then(|| p.to_path_buf())
}

/// Takes a finished pick for one folder field. Returns true when a folder was picked (the field
/// text now holds it and the caller applies it); a cancel leaves the text alone.
pub(super) fn take_pick(slot: &mut PickSlot, input: &mut String) -> bool {
    slot.poll()
        .is_some_and(|outcome| folder_picker::apply_to_field(input, outcome))
}

/// Applies a folder picked in either Browse… dialog. Runs every frame from [`show_body`], not only
/// while Storage is shown, so a folder chosen after the user moved to another tab is applied at
/// once instead of on the next visit to Storage.
pub(super) fn apply_finished_picks(mem: &mut SettingsState, msgs: &mut Vec<Msg>) {
    if take_pick(&mut mem.pick, &mut mem.input) {
        mem.loaded = true;
        match snapshot_dir_msg(&mem.input) {
            Ok(msg) => {
                mem.error = None;
                msgs.push(msg);
            }
            Err(e) => mem.error = Some(e),
        }
    }
    let field = &mut mem.record;
    if take_pick(&mut field.pick, &mut field.input) {
        field.loaded = true;
        match record_dir_msg(&field.input) {
            Ok(msg) => {
                field.error = None;
                msgs.push(msg);
            }
            Err(e) => field.error = Some(e),
        }
    }
}

pub(super) fn record_dir_msg(input: &str) -> Result<Msg, DirRejected> {
    accept_dir(Path::new(input.trim())).map(|p| Msg::SetRecordDir(Some(p)))
}

/// A labelled folder field inside a grouped card with Browse… / Reset / Apply actions. The text
/// stays editable; Browse… is disabled while its dialog is open (`browsing`), and Apply is the
/// primary action, enabled only while the text differs from the saved folder (`dirty`).
pub(super) fn folder_field(
    ui: &mut egui::Ui,
    label: &str,
    input: &mut String,
    custom: bool,
    focus: bool,
    browsing: bool,
    dirty: bool,
) -> FieldEvents {
    let p = theme::palette();
    ui.add_space(space::XS);
    let label = ui.label(
        RichText::new(label)
            .font(theme::font_semibold(text::BODY))
            .color(p.text),
    );
    ui.add_space(space::XS);
    let edit = ui
        .add(
            egui::TextEdit::singleline(input)
                .font(egui::TextStyle::Monospace)
                .desired_width(f32::INFINITY),
        )
        .labelled_by(label.id)
        .on_hover_text(i18n::t(Key::SettingsDirTooltip));
    theme::focus_if(ui, &edit, focus);
    let field_enter = theme::text_edit_enter(ui, &edit);
    ui.add_space(space::SM);
    let actions = [
        theme::DialogAction::secondary(i18n::t(Key::SettingsBrowse)).enabled(!browsing),
        theme::DialogAction::ghost(i18n::t(Key::ResetDefault)).enabled(custom),
        theme::DialogAction::primary(i18n::t(Key::Apply)).enabled(dirty),
    ];
    let clicked = theme::dialog_actions(ui, &actions);
    ui.add_space(space::XS);
    FieldEvents {
        enter: field_enter,
        browse: clicked == Some(0),
        reset: clicked == Some(1),
        apply: clicked == Some(2),
    }
}

/// The line under a folder field: the error of the last Apply, else a warning while the typed
/// folder is on the system drive.
pub(super) fn field_status(ui: &mut egui::Ui, input: &str, error: Option<DirRejected>) {
    let (severity, line) = match error {
        Some(e) => (Severity::Error, rejected_text(e)),
        None if is_on_system_drive(Path::new(input.trim())) => {
            (Severity::Warning, i18n::t(Key::SettingsDirOnSystemDrive))
        }
        None => return,
    };
    status_line(ui, severity, line);
}

/// The recordings folder row. Enter only submits from its own field, so it never steals the
/// dialog's Enter from the snapshot folder.
pub(super) fn record_dir_row(
    ui: &mut egui::Ui,
    state: &AppState,
    field: &mut RecordDirField,
    picker: &PickerHandle,
    browsing: bool,
) -> Option<Msg> {
    let mut msg = None;
    ui.push_id("camdeck.settings.record_dir", |ui| {
        let custom = state.settings.record_dir.is_some();
        if !field.loaded {
            field.input = state.record_dir().display().to_string();
            field.loaded = true;
        }
        let dirty = has_unsaved(&field.input, &state.record_dir());
        let ev = folder_field(
            ui,
            i18n::record_dir(),
            &mut field.input,
            custom,
            false,
            browsing,
            dirty,
        );
        if ev.browse {
            let start = browse_start(&field.input);
            field.pick.start(picker.0.clone(), start, ui.ctx());
        }
        if ev.apply || (ev.enter && dirty) {
            match record_dir_msg(&field.input) {
                Ok(m) => {
                    field.error = None;
                    msg = Some(m);
                }
                Err(e) => field.error = Some(e),
            }
        } else if ev.reset {
            field.error = None;
            field.loaded = false;
            msg = Some(Msg::SetRecordDir(None));
        }
        field_status(ui, &field.input, field.error);
    });
    msg
}

/// The read-only Data folder row: where CamDeck keeps its settings and logs. A path has no fixed
/// length, so it goes under its label and wraps instead of pushing the label out of the row.
fn data_dir_row(ui: &mut egui::Ui, root: &Path) {
    theme::settings_row_stacked(ui, i18n::t(Key::SettingsDataDir), None, |ui| {
        ui.label(
            RichText::new(root.display().to_string())
                .font(egui::FontId::new(
                    text::CAPTION,
                    egui::FontFamily::Monospace,
                ))
                .color(theme::palette().text_muted),
        );
    });
}

pub(super) fn storage_section(
    ui: &mut egui::Ui,
    state: &AppState,
    data_root: &Path,
    mem: &mut SettingsState,
    msgs: &mut Vec<Msg>,
) {
    let popup_was_open = egui::Popup::is_any_open(ui.ctx());
    theme::settings_group(ui, |ui| {
        let custom = state.settings.snapshot_dir.is_some();
        if !mem.loaded {
            mem.input = state.snapshot_dir().display().to_string();
            mem.loaded = true;
        }
        // One folder dialog at a time: both Browse… actions wait while either is open.
        let browsing = mem.pick.busy() || mem.record.pick.busy();
        let dirty = has_unsaved(&mem.input, &state.snapshot_dir());
        let ev = folder_field(
            ui,
            i18n::t(Key::SettingsSnapshotsDir),
            &mut mem.input,
            custom,
            std::mem::take(&mut mem.focus_first),
            browsing,
            dirty,
        );
        if ev.browse {
            let start = browse_start(&mem.input);
            mem.pick.start(mem.picker.0.clone(), start, ui.ctx());
        }
        let apply = ev.apply || (theme::dialog_enter(ui, ev.enter, popup_was_open) && dirty);
        if apply {
            match snapshot_dir_msg(&mem.input) {
                Ok(msg) => {
                    mem.error = None;
                    msgs.push(msg);
                }
                Err(e) => mem.error = Some(e),
            }
        } else if ev.reset {
            mem.error = None;
            mem.loaded = false;
            msgs.push(Msg::SetSnapshotDir(None));
        }
        field_status(ui, &mem.input, mem.error);

        theme::settings_divider(ui);
        msgs.extend(record_dir_row(
            ui,
            state,
            &mut mem.record,
            &mem.picker,
            browsing,
        ));

        theme::settings_divider(ui);
        data_dir_row(ui, data_root);
    });
}
