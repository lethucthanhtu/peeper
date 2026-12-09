//! UI: settings.
//!
//! Beeper-inspired two-pane settings layout (`docs/design/popups.md`): left section navigation
//! rail (order in [`SettingsSection::ALL`]: Appearance, Accounts & bridges, Storage, Notifications,
//! Gamepad, Shortcuts, Detection, Start-up, MCP, Advanced) and right scrollable content pane
//! with grouped rounded cards and pill toggles. Each folder field stays editable (type or paste a
//! path, then Apply) and has a Browse… action that opens the Windows folder dialog on a worker
//! thread ([`super::folder_picker`]); a picked folder is applied like Apply, a cancel changes
//! nothing. [`accept_dir`] decides whether CamDeck may write there; it is also used by the
//! Studio import for `PhotoPath`. Every user-visible string goes through [`crate::i18n`].

use std::fmt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Arc;

use eframe::egui::{self, Align, Layout, RichText, Stroke};

use camdeck_config::model::{AccentPref, LanguagePref, McpConfirmation, SharperZoom, ThemePref};
use camdeck_core::caps::{DecodeMode, EventKind};
use camdeck_media::path::{GpuAdapter, resolve_adapter};

use super::folder_picker::{self, FolderPicker, PickSlot};
use super::icons::{self, Icon};
use super::theme::{self, size, space, text};
use super::{DialogContext, mcp_connect, modal};
use crate::camera_label::camera_labels_for;
use crate::decode_status;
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
    Ok(camdeck_config::paths::collapse_separators(p))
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

/// Sections listed in the left navigation rail of the Settings popup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    #[default]
    Appearance,
    Accounts,
    Areas,
    Storage,
    Notifications,
    Gamepad,
    Shortcuts,
    Detection,
    Startup,
    Mcp,
    Advanced,
}

impl SettingsSection {
    /// The nav rail order: how the app looks and which cameras it reaches first, then how cameras
    /// are grouped into areas, then where files go and how you are told, then input, then the
    /// rarely touched pages, with Advanced last.
    pub const ALL: [SettingsSection; 11] = [
        SettingsSection::Appearance,
        SettingsSection::Accounts,
        SettingsSection::Areas,
        SettingsSection::Storage,
        SettingsSection::Notifications,
        SettingsSection::Gamepad,
        SettingsSection::Shortcuts,
        SettingsSection::Detection,
        SettingsSection::Startup,
        SettingsSection::Mcp,
        SettingsSection::Advanced,
    ];

    pub fn label(self) -> &'static str {
        i18n::t(match self {
            SettingsSection::Appearance => Key::SettingsAppearance,
            SettingsSection::Accounts => Key::SettingsAccounts,
            SettingsSection::Areas => Key::SettingsAreas,
            SettingsSection::Storage => Key::SettingsStorage,
            SettingsSection::Notifications => Key::SettingsNotifications,
            SettingsSection::Gamepad => Key::SettingsGamepad,
            SettingsSection::Shortcuts => Key::SettingsShortcuts,
            SettingsSection::Detection => Key::SettingsDetection,
            SettingsSection::Startup => Key::SettingsStartup,
            SettingsSection::Mcp => Key::SettingsMcp,
            SettingsSection::Advanced => Key::SettingsAdvanced,
        })
    }

    pub fn icon(self) -> Icon {
        match self {
            SettingsSection::Appearance => Icon::Sun,
            SettingsSection::Accounts => Icon::Link,
            SettingsSection::Areas => Icon::Areas,
            SettingsSection::Storage => Icon::Disk,
            SettingsSection::Notifications => Icon::Bell,
            SettingsSection::Gamepad => Icon::Gamepad,
            SettingsSection::Shortcuts => Icon::Keyboard,
            SettingsSection::Detection => Icon::Cpu,
            SettingsSection::Startup => Icon::Power,
            SettingsSection::Mcp => Icon::Plug,
            SettingsSection::Advanced => Icon::Sliders,
        }
    }
}

#[derive(Debug, Default)]
pub struct SettingsState {
    pub section: SettingsSection,
    input: String,
    loaded: bool,
    error: Option<DirRejected>,
    focus_first: bool,
    record: RecordDirField,
    /// The folder dialog behind both Browse… actions; tests swap in a fake.
    picker: PickerHandle,
    /// The snapshot folder's pick in flight, if any.
    pick: PickSlot,
    /// The Claude Desktop extension and the program that opens it; tests swap in a fake.
    desktop: mcp_connect::DesktopInstall,
    /// The sign-in form of the Peeper account group (ADR-0061).
    pub sync: super::sync_settings::SyncForm,
    pub pad: super::pad_settings::PadPanel,
    pub shortcuts: super::shortcut_settings::ShortcutPanel,
    pub areas: super::area_settings::AreaPanel,
    /// Whether local detection works, copied from the grid each frame.
    pub detect_status: super::detect_overlay::Status,
    /// What the detection model runs on once loaded, copied from the grid each frame.
    pub detect_backend: Option<crate::detect::backend::Backend>,
}

/// The recording folder field: same rules as the snapshot folder.
#[derive(Debug, Default)]
struct RecordDirField {
    input: String,
    loaded: bool,
    error: Option<DirRejected>,
    pick: PickSlot,
}

/// The folder picker Settings opens. Defaults to the native Windows dialog.
#[derive(Clone)]
struct PickerHandle(Arc<dyn FolderPicker>);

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
struct FieldEvents {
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
fn browse_start(input: &str) -> Option<PathBuf> {
    let p = Path::new(input.trim());
    p.is_absolute().then(|| p.to_path_buf())
}

/// Takes a finished pick for one folder field. Returns true when a folder was picked (the field
/// text now holds it and the caller applies it); a cancel leaves the text alone.
fn take_pick(slot: &mut PickSlot, input: &mut String) -> bool {
    slot.poll()
        .is_some_and(|outcome| folder_picker::apply_to_field(input, outcome))
}

/// Applies a folder picked in either Browse… dialog. Runs every frame from [`show_body`], not only
/// while Storage is shown, so a folder chosen after the user moved to another tab is applied at
/// once instead of on the next visit to Storage.
fn apply_finished_picks(mem: &mut SettingsState, msgs: &mut Vec<Msg>) {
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

fn record_dir_msg(input: &str) -> Result<Msg, DirRejected> {
    accept_dir(Path::new(input.trim())).map(|p| Msg::SetRecordDir(Some(p)))
}

/// A labelled folder field inside a grouped card with Browse… / Reset / Apply actions. The text
/// stays editable; Browse… is disabled while its dialog is open (`browsing`).
fn folder_field(
    ui: &mut egui::Ui,
    label: &str,
    input: &mut String,
    custom: bool,
    focus: bool,
    browsing: bool,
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
        theme::DialogAction::primary(i18n::t(Key::Apply)),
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

fn error_line(ui: &mut egui::Ui, error: Option<DirRejected>) {
    if let Some(e) = error {
        ui.label(
            RichText::new(rejected_text(e))
                .font(theme::font(text::CAPTION))
                .color(theme::palette().error),
        );
    }
}

/// The recordings folder row. Enter only submits from its own field, so it never steals the
/// dialog's Enter from the snapshot folder.
fn record_dir_row(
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
        let ev = folder_field(
            ui,
            i18n::record_dir(),
            &mut field.input,
            custom,
            false,
            browsing,
        );
        if ev.browse {
            let start = browse_start(&field.input);
            field.pick.start(picker.0.clone(), start, ui.ctx());
        }
        if ev.apply || ev.enter {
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
        error_line(ui, field.error);
    });
    msg
}

impl SettingsState {
    pub fn reset(&mut self) {
        // The picker and the extension opener are dependencies, not dialog state, so they
        // survive a reset.
        let picker = self.picker.clone();
        let desktop = self.desktop.clone();
        *self = Self::default();
        self.picker = picker;
        self.desktop = desktop;
    }

    /// Replaces the Claude Desktop extension file and the opener behind its Install button
    /// (tests inject a fake).
    pub fn set_mcp_desktop(&mut self, desktop: mcp_connect::DesktopInstall) {
        self.desktop = desktop;
    }

    /// Replaces the folder dialog behind the Browse… actions (tests inject a fake).
    pub fn set_folder_picker(&mut self, picker: Arc<dyn FolderPicker>) {
        self.picker = PickerHandle(picker);
    }

    pub fn request_focus(&mut self) {
        self.focus_first = true;
        // A reopened dialog never waits for a key or inline area edit left over from the last visit.
        self.shortcuts.clear();
        self.areas.clear();
        // Settings opens: a folder dialog left over from the last visit is dropped, so its late
        // answer never changes a folder unseen, and Browse… works even if that dialog never closes.
        self.pick.abandon();
        self.record.pick.abandon();
    }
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

/// The side padding of the Settings content pane: 28 when the pane is wide, 18 when it is narrow
/// (blueprint 9.1). The top and bottom padding stays 18.
fn settings_pane_pad_x(content_w: f32) -> i8 {
    if content_w >= 540.0 { 28 } else { 18 }
}

pub fn show_body(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    mem: &mut SettingsState,
) -> Vec<Msg> {
    let pal = theme::palette();
    let total = ui.available_size();
    let avail_h = total.y.max(200.0);
    let nav_w = size::SETTINGS_NAV_W.min((total.x * 0.34).max(132.0));
    let content_w = (total.x - nav_w - 1.0).max(200.0);

    let mut msgs = Vec::new();
    apply_finished_picks(mem, &mut msgs);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;

        // Left navigation rail (Hearth warm surface 2 with accent-soft active pill)
        let nav_size = egui::vec2(nav_w, avail_h);
        ui.allocate_ui_with_layout(nav_size, Layout::top_down(Align::Min), |ui| {
            ui.set_min_size(nav_size);
            ui.set_max_size(nav_size);
            egui::Frame::new()
                .fill(pal.bg_rail)
                .corner_radius(egui::CornerRadius {
                    nw: 0,
                    ne: 0,
                    sw: theme::radius::POPUP,
                    se: 0,
                })
                .inner_margin(egui::Margin::symmetric(10, 12))
                .show(ui, |ui| {
                    ui.set_min_height((avail_h - 24.0).max(0.0));
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for sec in SettingsSection::ALL {
                        if theme::nav_item(ui, Some(sec.icon()), sec.label(), mem.section == sec)
                            .clicked()
                        {
                            mem.section = sec;
                        }
                    }
                });
        });

        // 1 px vertical rail divider
        let (div_rect, _) = ui.allocate_exact_size(egui::vec2(1.0, avail_h), egui::Sense::hover());
        ui.painter().vline(
            div_rect.center().x,
            div_rect.y_range(),
            Stroke::new(1.0, pal.border),
        );

        // Right scrollable content pane (Hearth surface 1)
        let pane_pad_x: i8 = settings_pane_pad_x(content_w);
        let right_size = egui::vec2(content_w, avail_h);
        ui.allocate_ui_with_layout(right_size, Layout::top_down(Align::Min), |ui| {
            ui.set_min_size(right_size);
            ui.set_max_size(right_size);
            egui::ScrollArea::vertical()
                .id_salt(("camdeck.settings.pane", mem.section))
                .max_height(avail_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Frame::new()
                        .fill(pal.bg_panel)
                        .inner_margin(egui::Margin::symmetric(pane_pad_x, 18))
                        .show(ui, |ui| {
                            let inner_w =
                                (content_w - 2.0 * f32::from(pane_pad_x)).clamp(160.0, 620.0);
                            ui.set_width(inner_w);
                            ui.label(
                                RichText::new(mem.section.label())
                                    .font(theme::font(text::HEADING))
                                    .color(pal.text)
                                    .strong(),
                            );
                            if mem.section == SettingsSection::Detection {
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    icons::glyph(ui, Icon::Lock, 14.0, pal.online);
                                    ui.label(
                                        RichText::new(i18n::t(Key::SettingsDetectPrivacy))
                                            .font(theme::font(text::BODY_SM))
                                            .color(pal.text_muted),
                                    );
                                });
                            }
                            ui.add_space(space::MD);
                            if mem.section != SettingsSection::Shortcuts {
                                mem.shortcuts.clear();
                            }
                            if mem.section != SettingsSection::Areas {
                                mem.areas.clear();
                            }
                            match mem.section {
                                SettingsSection::Appearance => {
                                    appearance_section(ui, state, &mut msgs);
                                }
                                SettingsSection::Areas => {
                                    msgs.extend(super::area_settings::show(
                                        ui,
                                        state,
                                        &mut mem.areas,
                                    ));
                                }
                                SettingsSection::Storage => {
                                    storage_section(ui, state, mem, &mut msgs);
                                }
                                SettingsSection::Notifications => {
                                    notifications_section(ui, state, &mut msgs);
                                }
                                SettingsSection::Gamepad => {
                                    msgs.extend(super::pad_settings::show(ui, state, &mut mem.pad));
                                }
                                SettingsSection::Shortcuts => {
                                    msgs.extend(super::shortcut_settings::show(
                                        ui,
                                        state,
                                        &mut mem.shortcuts,
                                    ));
                                }
                                SettingsSection::Detection => {
                                    msgs.extend(super::detect_overlay::settings_section(
                                        ui,
                                        state,
                                        &mem.detect_status,
                                        mem.detect_backend,
                                    ));
                                }
                                SettingsSection::Startup => {
                                    msgs.extend(startup_section(ui, state));
                                }
                                SettingsSection::Accounts => {
                                    accounts_section(ui, state, &mut mem.sync, &mut msgs);
                                }
                                SettingsSection::Mcp => {
                                    mcp_section(ui, state, dialogs, &mem.desktop, &mut msgs);
                                }
                                SettingsSection::Advanced => {
                                    advanced_section(ui, state, dialogs, &mut msgs);
                                }
                            }
                        });
                });
        });
    });
    msgs
}

/// The Hearth labelled accent swatches in `AccentPref::ALL` order (visual = Tab order).
fn accent_swatches(ui: &mut egui::Ui, current: AccentPref) -> Option<AccentPref> {
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);
        for pref in AccentPref::ALL {
            let short = i18n::accent_short_label(pref);
            let full = i18n::accent_pref_label(pref);
            if theme::accent_swatch_labeled(ui, pref, pref == current, short, full).clicked()
                && pref != current
            {
                picked = Some(pref);
            }
        }
    });
    picked
}

fn appearance_section(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    theme::settings_group(ui, |ui| {
        // 1. Theme segmented control (Light / Dark / Auto)
        let theme_opts = [
            (ThemePref::Light, Some(Icon::Sun), i18n::t(Key::ThemeLight)),
            (ThemePref::Dark, Some(Icon::Moon), i18n::t(Key::ThemeDark)),
            (ThemePref::System, None, i18n::t(Key::ThemeSystem)),
        ];
        let theme_w = theme::segmented_width(
            ui,
            &[
                (Some(Icon::Sun), i18n::t(Key::ThemeLight)),
                (Some(Icon::Moon), i18n::t(Key::ThemeDark)),
                (None, i18n::t(Key::ThemeSystem)),
            ],
        );
        if let Some(pref) = theme::settings_row_fit(
            ui,
            i18n::t(Key::SettingsTheme),
            Some(i18n::t(Key::SettingsThemeHint)),
            theme_w,
            |ui, _rev| {
                theme::segmented_control(
                    ui,
                    "camdeck.settings.theme",
                    Some(state.settings.theme),
                    &theme_opts,
                )
            },
        ) {
            msgs.push(Msg::SetTheme(pref));
        }

        theme::settings_divider(ui);

        // 2. Accent colour: stacked row with labelled swatches + live preview box
        ui.add_space(space::XS);
        ui.vertical(|ui| {
            let p = theme::palette();
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(
                RichText::new(i18n::t(Key::SettingsAccent))
                    .font(theme::font(text::BODY))
                    .color(p.text),
            );
            ui.label(
                RichText::new(i18n::t(Key::SettingsAccentHint))
                    .font(theme::font(text::CAPTION))
                    .color(p.text_muted),
            );
        });
        ui.add_space(space::SM);
        if let Some(pref) = accent_swatches(ui, state.settings.accent) {
            msgs.push(Msg::SetAccent(pref));
        }
        ui.add_space(space::SM);
        theme::accent_preview_box(
            ui,
            i18n::t(Key::Save),
            i18n::t(Key::Cancel),
            i18n::t(Key::SettingsAccentPreviewSelected),
            i18n::t(Key::SettingsAccentPreviewNote),
        );
        ui.add_space(space::XS);

        theme::settings_divider(ui);

        // 3. Language segmented control (Vietnamese / English / System)
        let lang_opts = [
            (LanguagePref::Vi, None, i18n::t(Key::LangVi)),
            (LanguagePref::En, None, i18n::t(Key::LangEn)),
            (LanguagePref::System, None, i18n::t(Key::LangSystem)),
        ];
        let lang_w = theme::segmented_width(
            ui,
            &[
                (None, i18n::t(Key::LangVi)),
                (None, i18n::t(Key::LangEn)),
                (None, i18n::t(Key::LangSystem)),
            ],
        );
        if let Some(pref) = theme::settings_row_fit(
            ui,
            i18n::t(Key::SettingsLanguage),
            None,
            lang_w,
            |ui, _rev| {
                theme::segmented_control(
                    ui,
                    "camdeck.settings.language",
                    Some(state.settings.language),
                    &lang_opts,
                )
            },
        ) {
            msgs.push(Msg::SetLanguage(pref));
        }

        theme::settings_divider(ui);

        // 4. Existing window chrome toggles
        let mut system_title_bar = state.settings.system_title_bar;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsSystemTitleBar),
            None,
            &mut system_title_bar,
        )
        .changed()
        {
            msgs.push(Msg::SetSystemTitleBar(system_title_bar));
        }
        theme::settings_divider(ui);
        let mut popups_on_top = state.settings.popups_on_top;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsPopupsOnTop),
            Some(i18n::t(Key::SettingsPopupsOnTopHint)),
            &mut popups_on_top,
        )
        .changed()
        {
            msgs.push(Msg::SetPopupsOnTop(popups_on_top));
        }
    });
}

fn storage_section(
    ui: &mut egui::Ui,
    state: &AppState,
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
        let ev = folder_field(
            ui,
            i18n::t(Key::SettingsSnapshotsDir),
            &mut mem.input,
            custom,
            std::mem::take(&mut mem.focus_first),
            browsing,
        );
        if ev.browse {
            let start = browse_start(&mem.input);
            mem.pick.start(mem.picker.0.clone(), start, ui.ctx());
        }
        let apply = ev.apply || theme::dialog_enter(ui, ev.enter, popup_was_open);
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
        error_line(ui, mem.error);

        theme::settings_divider(ui);
        msgs.extend(record_dir_row(
            ui,
            state,
            &mut mem.record,
            &mem.picker,
            browsing,
        ));
    });
}

/// The start and end time pickers of the Do Not Disturb row, inside the right-aligned control
/// slot of [`theme::settings_row`]. Returns true when a value changed. The slot lays widgets out
/// right to left, so they are added in reverse to read `HH:MM → HH:MM`.
fn dnd_range_controls(ui: &mut egui::Ui, dnd: &mut camdeck_config::model::DndSchedule) -> bool {
    let mut changed = false;
    let p = theme::palette();
    let mut pick = |ui: &mut egui::Ui, v: &mut u8, max: u8| {
        changed |= ui
            .add(
                egui::DragValue::new(v)
                    .range(0..=max)
                    .custom_formatter(|n, _| format!("{:02}", n.round() as u8)),
            )
            .changed();
    };
    pick(ui, &mut dnd.end.1, 59);
    ui.label(":");
    pick(ui, &mut dnd.end.0, 23);
    icons::glyph(ui, Icon::ArrowRight, 13.0, p.text_muted);
    pick(ui, &mut dnd.start.1, 59);
    ui.label(":");
    pick(ui, &mut dnd.start.0, 23);
    changed
}

/// The Decoding row's segmented control (`Auto | GPU | CPU`), a radio group named like the row.
fn decode_controls(ui: &mut egui::Ui, current: DecodeMode, msgs: &mut Vec<Msg>) {
    let opts = [
        (DecodeMode::Auto, None, i18n::t(Key::SettingsDecodeAuto)),
        (DecodeMode::Gpu, None, i18n::t(Key::SettingsDecodeGpu)),
        (DecodeMode::Cpu, None, i18n::t(Key::SettingsDecodeCpu)),
    ];
    if let Some(mode) = theme::segmented_control_named(
        ui,
        "camdeck.settings.decode",
        i18n::t(Key::SettingsDecode),
        Some(current),
        &opts,
    ) {
        msgs.push(Msg::SetDecodeMode(mode));
    }
}

/// The Decoding rows: the `Auto | GPU | CPU` choice, the GPU picker (only with two or more GPUs
/// and not in CPU mode) and, under them, the live status line of what decodes now.
fn decoding_rows(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    let mode = state.settings.decode;
    let saved = state.settings.decode_adapter.as_deref();
    let adapters = &state.gpu_adapters;
    let decode_w = theme::segmented_width(
        ui,
        &[
            (None, i18n::t(Key::SettingsDecodeAuto)),
            (None, i18n::t(Key::SettingsDecodeGpu)),
            (None, i18n::t(Key::SettingsDecodeCpu)),
        ],
    );
    theme::settings_row_fit(
        ui,
        i18n::t(Key::SettingsDecode),
        Some(i18n::t(Key::SettingsDecodeTooltip)),
        decode_w,
        |ui, _rev| decode_controls(ui, mode, msgs),
    );
    let labels = decode_status::adapter_labels(adapters);
    // The saved GPU is gone: decoding uses the default one, and the user is told so.
    let missing_note = (mode != DecodeMode::Cpu
        && decode_status::chosen_adapter_missing(adapters, saved))
    .then(|| {
        let default = resolve_adapter(adapters, None).map_or(0, |(i, _)| i);
        decode_status::adapter_missing_in(i18n::current(), &labels[default])
    });
    let picker = adapters.len() >= 2 && mode != DecodeMode::Cpu;
    if picker {
        theme::settings_divider(ui);
        decode_adapter_row(ui, adapters, &labels, saved, missing_note.as_deref(), msgs);
    }
    let infos = {
        let mut tiles: Vec<_> = state
            .tiles
            .iter()
            .filter_map(|(id, tile)| Some((id.as_str(), tile.decoder.as_ref()?)))
            .collect();
        tiles.sort_by_key(|(id, _)| *id);
        tiles
    };
    let summary = decode_status::summarize(infos.iter().map(|(_, info)| *info), mode);
    decode_status_line(ui, &decode_status::status_line(&summary), summary.warning);
    if let Some(note) = missing_note.filter(|_| !picker) {
        decode_status_line(ui, &note, true);
    }
}

/// The GPU picker row: "System default" first, then every hardware GPU by name.
fn decode_adapter_row(
    ui: &mut egui::Ui,
    adapters: &[GpuAdapter],
    labels: &[String],
    saved: Option<&str>,
    missing_note: Option<&str>,
    msgs: &mut Vec<Msg>,
) {
    let row = i18n::t(Key::SettingsDecodeAdapter);
    theme::settings_row(ui, row, missing_note, |ui| {
        let found = adapters.iter().position(|a| Some(a.id.as_str()) == saved);
        // A saved GPU that is gone decodes on the system default, so "System default" is the
        // shown and highlighted choice; the row's note says the chosen GPU was not found.
        let on_default = found.is_none();
        let shown = match found {
            Some(i) => labels[i].clone(),
            None => i18n::t(Key::SettingsDecodeAdapterDefault).to_owned(),
        };
        let combo = egui::ComboBox::from_id_salt("camdeck.settings.decode_adapter")
            .selected_text(shown.as_str())
            .width(220.0)
            .show_ui(ui, |ui| {
                let default = i18n::t(Key::SettingsDecodeAdapterDefault);
                // Clicking it while a missing GPU is saved clears that stale id.
                if ui.selectable_label(on_default, default).clicked() && saved.is_some() {
                    msgs.push(Msg::SetDecodeAdapter(None));
                }
                for (adapter, label) in adapters.iter().zip(labels) {
                    let picked = found.is_some() && saved == Some(adapter.id.as_str());
                    if ui.selectable_label(picked, label).clicked() && !picked {
                        msgs.push(Msg::SetDecodeAdapter(Some(adapter.id.clone())));
                    }
                }
            });
        // Named like the row, with the choice as its value and the "not found" note as its
        // description, for a screen reader.
        ui.ctx().accesskit_node_builder(combo.response.id, |node| {
            node.set_label(row);
            node.set_value(shown.as_str());
            if let Some(note) = missing_note {
                node.set_description(note);
            }
        });
    });
}

/// A small muted line under the Decoding rows. A warning (the GPU was asked for and a camera
/// fell back) takes the warning colour; the text says it too. Announced politely when it changes.
fn decode_status_line(ui: &mut egui::Ui, text: &str, warning: bool) {
    let p = theme::palette();
    let color = if warning { p.warning } else { p.text_muted };
    let resp = ui.label(
        RichText::new(text)
            .font(theme::font(text::CAPTION))
            .color(color),
    );
    ui.add_space(theme::SETTINGS_ROW_PAD);
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_role(egui::accesskit::Role::Status);
        node.set_label(text.to_owned());
        node.set_live(egui::accesskit::Live::Polite);
    });
}

/// The Sharper zoom row's segmented control (`Auto | Off`, ADR-0053).
fn sharper_zoom_controls(ui: &mut egui::Ui, current: SharperZoom, msgs: &mut Vec<Msg>) {
    let opts = [
        (
            SharperZoom::Auto,
            None,
            i18n::t(Key::SettingsSharperZoomAuto),
        ),
        (SharperZoom::Off, None, i18n::t(Key::SettingsSharperZoomOff)),
    ];
    if let Some(mode) =
        theme::segmented_control(ui, "camdeck.settings.sharper_zoom", Some(current), &opts)
    {
        msgs.push(Msg::SetSharperZoom(mode));
    }
}

/// The event kinds of Settings > Notifications, in their groups (ui-dna §3.7: grouped rows).
/// Every [`EventKind::KNOWN`] kind and `Other` sits in exactly one group.
pub(crate) fn notification_kind_groups() -> [(Key, Vec<EventKind>); 4] {
    use EventKind as K;
    [
        (
            Key::SettingsNotificationsGroupPeople,
            vec![
                K::Motion,
                K::Person,
                K::Vehicle,
                K::Pet,
                K::Face,
                K::LineCrossing,
                K::Intrusion,
                K::Pir,
            ],
        ),
        (
            Key::SettingsNotificationsGroupSound,
            vec![K::Sound, K::BabyCry, K::Doorbell, K::DoorContact],
        ),
        (
            Key::SettingsNotificationsGroupSafety,
            vec![K::Emergency, K::Smoke, K::Gas, K::WaterLeak, K::Tamper],
        ),
        (
            Key::SettingsNotificationsGroupSystem,
            vec![
                K::SceneChange,
                K::VideoLoss,
                K::LowBattery,
                K::Storage,
                K::Offline,
                K::Online,
                K::Privacy,
                K::Defence,
                K::Other("".into()),
            ],
        ),
    ]
}

/// A muted one-line explanation under a section heading.
fn section_hint(ui: &mut egui::Ui, hint: &str) {
    ui.label(
        RichText::new(hint)
            .font(theme::font(text::BODY_SM))
            .color(theme::palette().text_muted),
    );
    ui.add_space(space::XS);
}

/// Settings > Notifications: General (on/off, Do Not Disturb, At startup), one card per group
/// of event kinds, then the per-camera switches.
fn notifications_section(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    use camdeck_config::model::StartupNotify;

    let mut notif_cfg = state.settings.notifications.clone();
    let mut notif_changed = false;

    theme::section_heading(ui, i18n::t(Key::SettingsNotificationsGeneral));
    theme::settings_group(ui, |ui| {
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsNotificationsEnabled),
            Some(i18n::t(Key::SettingsNotificationsEnabledHint)),
            &mut notif_cfg.enabled,
        )
        .changed()
        {
            notif_changed = true;
        }

        if notif_cfg.enabled {
            theme::settings_divider(ui);
            let mut dnd_enabled = notif_cfg.dnd.is_some();
            if theme::toggle_row(
                ui,
                i18n::t(Key::SettingsNotificationsDnd),
                Some(i18n::t(Key::SettingsNotificationsDndHint)),
                &mut dnd_enabled,
            )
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
                theme::settings_divider(ui);
                theme::settings_row(
                    ui,
                    i18n::t(Key::SettingsNotificationsDndRange),
                    None,
                    |ui| {
                        if dnd_range_controls(ui, dnd) {
                            notif_changed = true;
                        }
                    },
                );
            }

            theme::settings_divider(ui);
            let summary = i18n::t(Key::SettingsNotificationsAtStartupSummary);
            let nothing = i18n::t(Key::SettingsNotificationsAtStartupNothing);
            let opts = [
                (StartupNotify::Summary, None, summary),
                (StartupNotify::Nothing, None, nothing),
            ];
            let w = theme::segmented_width(ui, &[(None, summary), (None, nothing)]);
            if let Some(mode) = theme::settings_row_fit(
                ui,
                i18n::t(Key::SettingsNotificationsAtStartup),
                Some(i18n::t(Key::SettingsNotificationsAtStartupHint)),
                w,
                |ui, _| {
                    theme::segmented_control_named(
                        ui,
                        "camdeck.settings.notif_startup",
                        i18n::t(Key::SettingsNotificationsAtStartup),
                        Some(notif_cfg.at_startup),
                        &opts,
                    )
                },
            ) && mode != notif_cfg.at_startup
            {
                notif_cfg.at_startup = mode;
                notif_changed = true;
            }
        }
    });

    if notif_cfg.enabled {
        ui.add_space(space::MD);
        theme::section_heading(ui, i18n::t(Key::SettingsNotificationsKinds));
        section_hint(ui, i18n::t(Key::SettingsNotificationsKindsHint));
        for (gi, (group, kinds)) in notification_kind_groups().iter().enumerate() {
            if gi > 0 {
                ui.add_space(space::SM);
            }
            ui.label(
                RichText::new(i18n::t(*group))
                    .font(theme::font(text::BODY_SM))
                    .color(theme::palette().text_muted)
                    .strong(),
            );
            ui.add_space(space::XS);
            theme::settings_group(ui, |ui| {
                for (i, kind) in kinds.iter().enumerate() {
                    if i > 0 {
                        theme::settings_divider(ui);
                    }
                    let key = kind.filter_key();
                    let mut enabled = notif_cfg.kind_enabled(key);
                    if theme::toggle_row(
                        ui,
                        i18n::event_kind_label(kind),
                        Some(i18n::event_kind_desc(kind)),
                        &mut enabled,
                    )
                    .changed()
                    {
                        notif_cfg.set_kind_enabled(key, enabled);
                        notif_changed = true;
                    }
                }
            });
        }

        if !state.cameras.is_empty() {
            ui.add_space(space::MD);
            theme::section_heading(ui, i18n::t(Key::SettingsNotificationsCameras));
            section_hint(ui, i18n::t(Key::SettingsNotificationsCamerasHint));
            // Two cameras may share a name; the shared helper tells them apart.
            let cam_ids: Vec<_> = state.cameras.iter().map(|c| c.id.clone()).collect();
            let cam_labels = camera_labels_for(state, &cam_ids);
            theme::settings_group(ui, |ui| {
                for (idx, (cam, name)) in state.cameras.iter().zip(&cam_labels).enumerate() {
                    if idx > 0 {
                        theme::settings_divider(ui);
                    }
                    let cam_id_str = cam.id.as_str();
                    let mut enabled = notif_cfg.cameras.get(cam_id_str).copied().unwrap_or(true);
                    if theme::toggle_row(ui, name, None, &mut enabled).changed() {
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
}

/// The Start-up and updates section: start-up switches in their own group, and a clearly separated
/// updates group (automatic check and background download switches) plus the About shortcut.
fn startup_section(ui: &mut egui::Ui, state: &AppState) -> Vec<Msg> {
    let mut msgs = Vec::new();
    theme::section_heading(ui, i18n::t(Key::SettingsStartupGroup));
    theme::settings_group(ui, |ui| {
        let mut run_on_startup = state.settings.run_on_startup;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsRunOnStartup),
            Some(i18n::t(Key::SettingsStartupRunHint)),
            &mut run_on_startup,
        )
        .changed()
        {
            msgs.push(Msg::SetRunOnStartup(run_on_startup));
        }
        theme::settings_divider(ui);
        let mut start_minimized = state.settings.start_minimized;
        // Minimised start-up applies to the Windows Run key, so the switch is inert while that is off.
        ui.add_enabled_ui(state.settings.run_on_startup, |ui| {
            if theme::toggle_row(
                ui,
                i18n::t(Key::SettingsStartMinimized),
                Some(i18n::t(Key::SettingsStartMinimizedHint)),
                &mut start_minimized,
            )
            .changed()
            {
                msgs.push(Msg::SetStartMinimized(start_minimized));
            }
        });
        theme::settings_divider(ui);
        let mut close_to_tray = state.settings.close_to_tray;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsCloseToTray),
            Some(i18n::t(Key::SettingsCloseToTrayHint)),
            &mut close_to_tray,
        )
        .changed()
        {
            msgs.push(Msg::SetCloseToTray(close_to_tray));
        }
    });

    ui.add_space(space::MD);
    // Updates group: automatic checks and background download (ADR-0039).
    theme::section_heading(ui, i18n::t(Key::SettingsUpdatesGroup));
    theme::settings_group(ui, |ui| {
        let ver_note = i18n::settings_current_version(env!("CARGO_PKG_VERSION"));
        let mut auto = state.settings.updates.auto_check;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsAutoUpdates),
            Some(&ver_note),
            &mut auto,
        )
        .changed()
        {
            msgs.push(Msg::SetAutoUpdates(auto));
        }
        theme::settings_divider(ui);
        let mut download = state.settings.updates.auto_download;
        if theme::toggle_row(ui, i18n::t(Key::SettingsAutoDownload), None, &mut download).changed()
        {
            msgs.push(Msg::SetAutoDownload(download));
        }
    });

    ui.add_space(space::MD);
    if theme::icon_text_button(
        ui,
        theme::ButtonKind::Secondary,
        Some(Icon::Info),
        i18n::t(Key::SettingsAbout),
        false,
        true,
    )
    .clicked()
    {
        msgs.push(Msg::OpenAbout);
    }
    msgs
}

/// The Accounts & bridges section: where the vendor accounts and bridges are managed. The manager
/// itself is its own dialog because it runs logins and needs the live cloud state.
fn accounts_section(
    ui: &mut egui::Ui,
    state: &AppState,
    form: &mut super::sync_settings::SyncForm,
    msgs: &mut Vec<Msg>,
) {
    msgs.extend(super::sync_settings::show(ui, state, form));
    ui.add_space(space::MD);
    theme::settings_group(ui, |ui| {
        theme::settings_row(
            ui,
            i18n::t(Key::SettingsAdvancedBridges),
            Some(i18n::t(Key::SettingsAdvancedBridgesHint)),
            |ui| {
                if theme::icon_text_button(
                    ui,
                    theme::ButtonKind::Secondary,
                    Some(Icon::Link),
                    i18n::t(Key::SettingsAdvancedManage),
                    true,
                    true,
                )
                .clicked()
                {
                    msgs.push(Msg::OpenBridges);
                }
            },
        );
    });
}

/// The MCP section: agent access, agent control, the local connection and how to connect an AI
/// app. Allowing agents opens the loopback listener, so there is no separate HTTP switch.
fn mcp_section(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    desktop: &mcp_connect::DesktopInstall,
    msgs: &mut Vec<Msg>,
) {
    theme::settings_group(ui, |ui| {
        let mut allow = state.settings.mcp_allow;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsMcpAllow),
            Some(i18n::t(Key::SettingsMcpAllowHint)),
            &mut allow,
        )
        .changed()
        {
            msgs.push(Msg::SetMcpAllow(allow));
        }
        theme::settings_divider(ui);
        let mut control = state.settings.mcp_control;
        let control_hint = if state.settings.mcp_allow && state.mcp_agents > 0 {
            format!(
                "{} {}",
                i18n::t(Key::SettingsMcpControlHint),
                i18n::t(Key::SettingsMcpConnected)
            )
        } else {
            i18n::t(Key::SettingsMcpControlHint).to_owned()
        };
        // Control needs agent access, so the switch is inert while that is off.
        ui.add_enabled_ui(state.settings.mcp_allow, |ui| {
            if theme::toggle_row(
                ui,
                i18n::t(Key::SettingsMcpControl),
                Some(&control_hint),
                &mut control,
            )
            .changed()
            {
                msgs.push(Msg::SetMcpControl(control));
            }
        });
        theme::settings_divider(ui);
        let options = [
            (McpConfirmation::Never, None, i18n::t(Key::McpConfirmNever)),
            (
                McpConfirmation::Control,
                None,
                i18n::t(Key::McpConfirmControl),
            ),
            (McpConfirmation::All, None, i18n::t(Key::McpConfirmAll)),
        ];
        let width = theme::segmented_width(ui, &options.map(|(_, _, label)| (None, label)));
        theme::settings_row_fit(
            ui,
            i18n::t(Key::McpConfirmation),
            None,
            width,
            |ui, _rev| {
                if let Some(mode) = theme::segmented_control(
                    ui,
                    "camdeck.settings.mcp_confirmation",
                    Some(state.settings.mcp_confirmation),
                    &options,
                ) {
                    msgs.push(Msg::SetMcpConfirmation(mode));
                }
            },
        );
        // With agent access on and a port chosen, show the connection and how to connect an AI
        // app.
        let port = state.settings.mcp_http_port;
        if state.settings.mcp_allow && port != 0 {
            let view = mcp_connect::HttpView {
                port,
                status: state.mcp_http_status,
                store: dialogs.store,
            };
            msgs.extend(mcp_connect::http_panel(ui, &view));
            mcp_connect::panel(ui, port, desktop);
        } else {
            mcp_connect::forget_revealed(ui);
        }
    });
}

/// The rows of the Advanced section: Eco mode (first), decode mode, log level and data folder.
fn advanced_section(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    theme::settings_group(ui, |ui| {
        let mut eco = state.settings.eco;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsEco),
            Some(i18n::t(Key::SettingsEcoHint)),
            &mut eco,
        )
        .changed()
        {
            msgs.push(Msg::SetEco(eco));
        }
        theme::settings_divider(ui);
        decoding_rows(ui, state, msgs);
        theme::settings_divider(ui);
        let sharp_w = theme::segmented_width(
            ui,
            &[
                (None, i18n::t(Key::SettingsSharperZoomAuto)),
                (None, i18n::t(Key::SettingsSharperZoomOff)),
            ],
        );
        theme::settings_row_fit(
            ui,
            i18n::t(Key::SettingsSharperZoom),
            Some(i18n::t(Key::SettingsSharperZoomTooltip)),
            sharp_w,
            |ui, _rev| {
                sharper_zoom_controls(ui, state.settings.sharper_zoom, msgs);
            },
        );
        theme::settings_divider(ui);
        let mut mute_talk = state.settings.mute_live_while_talking;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsMuteWhileTalking),
            Some(i18n::t(Key::SettingsMuteWhileTalkingHint)),
            &mut mute_talk,
        )
        .changed()
        {
            msgs.push(Msg::SetMuteLiveWhileTalking(mute_talk));
        }
        theme::settings_divider(ui);

        let current = state.settings.log_level.as_deref();
        theme::settings_row(ui, i18n::t(Key::SettingsLogLevel), None, |ui| {
            let combo = egui::ComboBox::from_id_salt("camdeck.settings.log_level")
                .selected_text(current.unwrap_or(i18n::t(Key::SettingsLogDefault)))
                .width(130.0)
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
                .on_hover_text(i18n::t(Key::SettingsLogRestartTip));
        });
        theme::settings_divider(ui);

        // A path has no fixed length, so it goes under its label and wraps instead of pushing the
        // label out of the row.
        theme::settings_row_stacked(ui, i18n::t(Key::SettingsDataDir), None, |ui| {
            ui.label(
                RichText::new(dialogs.data_dir.root().display().to_string())
                    .font(egui::FontId::new(
                        text::CAPTION,
                        egui::FontFamily::Monospace,
                    ))
                    .color(pal.text_muted),
            );
        });
    });
}

#[cfg(test)]
mod layout_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_pane_pads_28_when_wide_and_18_when_narrow() {
        assert_eq!(settings_pane_pad_x(700.0), 28);
        assert_eq!(settings_pane_pad_x(540.0), 28);
        assert_eq!(settings_pane_pad_x(539.0), 18);
    }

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

    /// A folder pasted with escaped backslashes is applied with single ones.
    #[cfg(windows)]
    #[test]
    fn pasted_folder_with_doubled_backslashes_is_applied_clean() {
        let msg = snapshot_dir_msg(r"E:\\Media\\captrue").unwrap();
        // Compared as text: `Path` equality ignores repeated separators.
        assert!(
            matches!(&msg, Msg::SetSnapshotDir(Some(p)) if p.as_os_str() == r"E:\Media\captrue"),
            "{msg:?}"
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

        let mut mem = SettingsState {
            section: SettingsSection::Storage,
            ..SettingsState::default()
        };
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

    /// Every text run of a frame with its screen rectangle, and every filled rectangle.
    #[derive(Default)]
    struct Painted {
        texts: Vec<(String, egui::Rect)>,
        /// The colour the first run of each text was laid out with (see `texts`).
        text_colors: Vec<(String, egui::Color32)>,
        rects: Vec<(egui::Color32, egui::Rect)>,
        /// Filled circles as (fill, centre, radius).
        circles: Vec<(egui::Color32, egui::Pos2, f32)>,
    }

    fn collect_painted(shape: &egui::Shape, out: &mut Painted) {
        match shape {
            egui::Shape::Text(t) => {
                out.texts.push((
                    t.galley.text().to_owned(),
                    t.galley.rect.translate(t.pos.to_vec2()),
                ));
                if let Some(sec) = t.galley.job.sections.first() {
                    out.text_colors
                        .push((t.galley.text().to_owned(), sec.format.color));
                }
            }
            egui::Shape::Rect(r) => out.rects.push((r.fill, r.rect)),
            egui::Shape::Circle(c) => out.circles.push((c.fill, c.center, c.radius)),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect_painted(s, out)),
            _ => {}
        }
    }

    /// Renders one settings section (twice, so sizes settle) and returns what it painted.
    fn paint_section(state: &AppState, section: SettingsSection) -> Painted {
        use std::collections::HashMap;
        use std::sync::{Arc, Mutex};

        use camdeck_config::paths::DataDir;
        use camdeck_core::secret::{InMemorySecretStore, SecretStore};

        let tokio = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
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
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut mem = SettingsState {
            section,
            ..SettingsState::default()
        };
        let mut painted = Painted::default();
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let _ = show(ui, state, &dialogs_ctx, &mut mem);
            });
            out.textures_delta.clear();
            painted = Painted::default();
            out.shapes
                .iter()
                .for_each(|c| collect_painted(&c.shape, &mut painted));
        }
        painted
    }

    /// The right edge of the content area of the settings cards.
    fn card_content_right(painted: &Painted) -> f32 {
        let card = theme::palette().bg_card;
        let edge = painted
            .rects
            .iter()
            .filter(|(fill, _)| *fill == card)
            .map(|(_, r)| r.right())
            .fold(f32::MIN, f32::max);
        // The card's horizontal inner margin.
        edge - 14.0
    }

    fn text_rect(painted: &Painted, label: &str) -> egui::Rect {
        painted
            .texts
            .iter()
            .find(|(t, _)| t == label)
            .unwrap_or_else(|| panic!("{label:?} not painted"))
            .1
    }

    fn empty_state() -> (AppState, tempfile::TempDir) {
        use camdeck_config::model::{Config, Layout};
        use camdeck_config::paths::DataDir;
        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        (
            AppState::new(&data_dir, &Config::default(), Layout::default()),
            home,
        )
    }

    /// Centres of the Hearth accent swatches (the 14 px circles), sorted left to right, with their fills.
    fn swatch_circles(painted: &Painted) -> Vec<(egui::Color32, egui::Pos2)> {
        let mut v: Vec<_> = painted
            .circles
            .iter()
            .filter(|(fill, _, radius)| (*radius - 14.0).abs() < 0.01 && fill.a() > 0)
            .map(|(fill, centre, _)| (*fill, *centre))
            .collect();
        v.sort_by(|a, b| a.1.y.total_cmp(&b.1.y).then(a.1.x.total_cmp(&b.1.x)));
        v
    }

    #[test]
    fn the_accent_row_lists_every_swatch_left_to_right_with_live_preview() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (state, _home) = empty_state();
        let painted = paint_section(&state, SettingsSection::Appearance);
        text_rect(&painted, i18n::t(Key::SettingsAccent));
        let swatches = swatch_circles(&painted);
        assert_eq!(swatches.len(), AccentPref::ALL.len());
        for (i, pref) in AccentPref::ALL.iter().enumerate() {
            assert_eq!(
                swatches[i].0,
                theme::accent_preview(*pref, theme::current_mode()),
                "swatch {i} is not {pref:?}"
            );
        }
        assert!(
            painted
                .texts
                .iter()
                .any(|(t, _)| t == i18n::t(Key::SettingsAccentPreviewNote)),
            "live accent preview note should be painted"
        );
    }

    #[test]
    fn the_accent_swatches_take_keyboard_focus_in_their_visual_order() {
        use egui::output::OutputEvent;

        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (state, _home) = empty_state();
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut focused = Vec::new();
        let mut frame = |events: Vec<egui::Event>| {
            let mut msgs = Vec::new();
            let mut out = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| appearance_section(ui, &state, &mut msgs),
            );
            out.textures_delta.clear();
            for e in out.platform_output.events {
                if let OutputEvent::FocusGained(info) = e {
                    focused.push(info.label);
                }
            }
        };
        let tab = |pressed| egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: Some(egui::Key::Tab),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(Vec::new());
        frame(Vec::new());
        // Theme has 3 segmented controls first; then Tab walks the swatches.
        for _ in 0..3 + AccentPref::ALL.len() {
            frame(vec![tab(true), tab(false)]);
            frame(Vec::new());
        }
        let swatch_names: Vec<Option<String>> = AccentPref::ALL
            .iter()
            .map(|p| Some(i18n::accent_pref_label(*p).to_owned()))
            .collect();
        let walked: Vec<Option<String>> = focused
            .into_iter()
            .filter(|label| swatch_names.contains(label))
            .collect();
        assert_eq!(
            walked, swatch_names,
            "Tab must visit the swatches left to right"
        );
    }

    #[test]
    fn clicking_a_swatch_sets_the_accent_and_the_swatch_is_named_for_screen_readers() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (mut state, _home) = empty_state();
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let frame = |state: &AppState, input: egui::RawInput| {
            let mut msgs = Vec::new();
            let mut painted = Painted::default();
            let mut out = ctx.run_ui(input, |ui| appearance_section(ui, state, &mut msgs));
            out.shapes
                .iter()
                .for_each(|c| collect_painted(&c.shape, &mut painted));
            out.textures_delta.clear();
            (msgs, painted, out.platform_output)
        };
        let mut painted = Painted::default();
        for _ in 0..2 {
            painted = frame(&state, egui::RawInput::default()).1;
        }
        let violet = AccentPref::ALL
            .iter()
            .position(|p| *p == AccentPref::Violet)
            .expect("violet");
        let at = swatch_circles(&painted)[violet].1;
        let press = |pressed| egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        frame(&state, press(true));
        let (msgs, _, platform) = frame(&state, press(false));
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Msg::SetAccent(AccentPref::Violet))),
            "no SetAccent(Violet) in {msgs:?}"
        );
        let named = platform.events.iter().any(|e| match e {
            egui::output::OutputEvent::Clicked(info) => {
                info.label.as_deref() == Some(i18n::t(Key::AccentViolet))
            }
            _ => false,
        });
        assert!(named, "the clicked swatch carries no accessible name");

        // Selecting the current accent again does nothing.
        state.settings.accent = AccentPref::Violet;
        frame(&state, press(true));
        let (msgs, _, _) = frame(&state, press(false));
        assert!(!msgs.iter().any(|m| matches!(m, Msg::SetAccent(_))));
    }

    #[test]
    fn the_advanced_section_offers_the_eco_toggle_with_its_hint() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (state, _home) = empty_state();
        let painted = paint_section(&state, SettingsSection::Advanced);
        let label = text_rect(&painted, i18n::t(Key::SettingsEco));
        let decode = text_rect(&painted, i18n::t(Key::SettingsDecode));
        assert!(
            label.top() < decode.top(),
            "the Eco row leads the Advanced section"
        );
        assert!(
            painted
                .texts
                .iter()
                .any(|(t, _)| t.starts_with("Uses as little CPU")),
            "the hint explains what Eco does"
        );
    }

    #[test]
    fn the_tabs_give_accounts_and_mcp_their_own_pages_in_a_fixed_order() {
        assert_eq!(
            SettingsSection::ALL,
            [
                SettingsSection::Appearance,
                SettingsSection::Accounts,
                SettingsSection::Areas,
                SettingsSection::Storage,
                SettingsSection::Notifications,
                SettingsSection::Gamepad,
                SettingsSection::Shortcuts,
                SettingsSection::Detection,
                SettingsSection::Startup,
                SettingsSection::Mcp,
                SettingsSection::Advanced,
            ]
        );
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        assert_eq!(SettingsSection::Accounts.label(), "Accounts & bridges");
        assert_eq!(SettingsSection::Areas.label(), "Areas");
        assert_eq!(SettingsSection::Mcp.label(), "MCP");
    }

    #[test]
    fn the_advanced_section_keeps_no_agent_or_bridge_rows() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (mut state, _home) = empty_state();
        state.settings.mcp_allow = true;
        state.settings.mcp_http_port = 50123;
        let painted = paint_section(&state, SettingsSection::Advanced);
        for gone in [
            Key::SettingsMcpAllow,
            Key::SettingsMcpControl,
            Key::SettingsMcpConnectTitle,
            Key::McpHttpTitle,
            Key::SettingsAdvancedBridges,
        ] {
            assert!(
                painted.texts.iter().all(|(t, _)| t != i18n::t(gone)),
                "{gone:?} moved out of Advanced"
            );
        }
        // What is left: Eco, decoding, log level and the data folder.
        for kept in [
            Key::SettingsEco,
            Key::SettingsDecode,
            Key::SettingsLogLevel,
            Key::SettingsDataDir,
        ] {
            let _ = text_rect(&painted, i18n::t(kept));
        }
    }

    #[test]
    fn the_accounts_section_opens_the_bridges_manager() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (state, _home) = empty_state();
        let painted = paint_section(&state, SettingsSection::Accounts);
        let _ = text_rect(&painted, i18n::t(Key::SettingsAdvancedBridges));
        let _ = text_rect(&painted, i18n::t(Key::SettingsAdvancedManage));
    }

    #[test]
    fn the_accounts_section_is_local_mode_without_a_sync_service() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (state, _home) = empty_state();
        let painted = paint_section(&state, SettingsSection::Accounts);
        let _ = text_rect(&painted, i18n::t(Key::SyncLocalMode));
        let _ = text_rect(&painted, i18n::t(Key::SyncLocalModeHint));
        assert!(
            painted
                .texts
                .iter()
                .all(|(t, _)| t != i18n::t(Key::SyncSignInGoogle)
                    && t != i18n::t(Key::SyncCloudOffTitle)),
            "no sign-in and no cloud switch without a service"
        );
    }

    #[test]
    fn the_accounts_section_is_local_mode_with_sign_in_as_an_option() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (mut state, _home) = empty_state();
        state.sync.available = true;
        let painted = paint_section(&state, SettingsSection::Accounts);
        let title = text_rect(&painted, i18n::t(Key::SyncLocalMode));
        let _ = text_rect(&painted, i18n::t(Key::SyncLocalModeHint));
        let button = text_rect(&painted, i18n::t(Key::SyncSignInGoogle));
        let off = text_rect(&painted, i18n::t(Key::SyncCloudOffTitle));
        assert!(title.top() < button.top(), "sign-in sits under the state");
        assert!(button.top() < off.top(), "the switch sits under sign-in");
        let forget = text_rect(&painted, i18n::t(Key::SyncForgetLocal));
        assert!(off.top() < forget.top(), "forget sits last");
    }

    #[test]
    fn with_cloud_sync_turned_off_the_section_is_local_mode_without_sign_in() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (mut state, _home) = empty_state();
        state.sync.available = true;
        state.settings.cloud_off = true;
        let painted = paint_section(&state, SettingsSection::Accounts);
        let _ = text_rect(&painted, i18n::t(Key::SyncLocalMode));
        let _ = text_rect(&painted, i18n::t(Key::SyncCloudOffTitle));
        let _ = text_rect(&painted, i18n::t(Key::SyncForgetLocal));
        assert!(
            painted
                .texts
                .iter()
                .all(|(t, _)| t != i18n::t(Key::SyncSignInGoogle)),
            "sign-in is hidden while cloud sync is off"
        );
    }

    #[test]
    fn the_accounts_section_offers_google_sign_in_when_sync_is_available() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (mut state, _home) = empty_state();
        state.sync.available = true;
        let painted = paint_section(&state, SettingsSection::Accounts);
        let button = text_rect(&painted, i18n::t(Key::SyncSignInGoogle));
        let hint = text_rect(&painted, i18n::t(Key::SyncSignInBrowserHint));
        assert!(button.top() < hint.top(), "the hint sits under the button");
    }

    #[test]
    fn a_signed_in_account_shows_what_came_down_and_sync_now() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (mut state, _home) = empty_state();
        state.sync.available = true;
        state.sync.restored(
            true,
            Some(crate::sync_flow::Account {
                email: "a@b.c".into(),
            }),
        );
        state.sync.preview = Some(crate::sync_flow::Preview {
            cameras: 2,
            accounts: 1,
            preferences: 6,
        });
        state
            .sync
            .finished(Ok(crate::sync_flow::SyncReport::Synced {
                pulled: 0,
                pushed: 0,
            }));
        let painted = paint_section(&state, SettingsSection::Accounts);
        let _ = text_rect(&painted, &i18n::sync_signed_in_as("a@b.c"));
        let _ = text_rect(&painted, i18n::t(Key::SyncPreviewTitle));
        let _ = text_rect(&painted, &i18n::sync_preview_counts(2, 1, 6));
        let _ = text_rect(&painted, i18n::t(Key::SyncStatusUpToDate));
        let _ = text_rect(&painted, i18n::t(Key::SyncNow));
        let _ = text_rect(&painted, i18n::t(Key::SyncSignOut));
    }

    #[test]
    fn a_failed_sync_shows_the_reason_and_try_again_in_place_of_sync_now() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (mut state, _home) = empty_state();
        state.sync.restored(
            true,
            Some(crate::sync_flow::Account {
                email: "a@b.c".into(),
            }),
        );
        state
            .sync
            .finished(Err(crate::sync_flow::SyncError::Network));
        let painted = paint_section(&state, SettingsSection::Accounts);
        let _ = text_rect(&painted, i18n::t(Key::SyncErrorNetwork));
        let _ = text_rect(&painted, i18n::t(Key::SyncRetry));
        assert!(
            painted
                .texts
                .iter()
                .all(|(t, _)| t != i18n::t(Key::SyncNow)),
            "Try again replaces Sync now"
        );
    }

    #[test]
    fn the_mcp_section_offers_the_two_agent_switches_and_no_http_switch() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (state, _home) = empty_state();
        let painted = paint_section(&state, SettingsSection::Mcp);
        let allow = text_rect(&painted, i18n::t(Key::SettingsMcpAllow));
        let control = text_rect(&painted, i18n::t(Key::SettingsMcpControl));
        assert!(allow.top() < control.top());
        assert!(
            painted.texts.iter().all(|(t, _)| !t.contains("HTTP")),
            "the listener follows the Allow switch, so there is no HTTP switch"
        );
        assert!(
            painted
                .texts
                .iter()
                .any(|(t, _)| t.starts_with("Lets an AI app")),
            "the hint says what agents can read"
        );
        for key in [
            Key::McpConfirmation,
            Key::McpConfirmNever,
            Key::McpConfirmControl,
            Key::McpConfirmAll,
        ] {
            let _ = text_rect(&painted, i18n::t(key));
        }
    }

    #[test]
    fn the_connect_help_shows_while_agent_access_is_on_and_a_port_is_chosen() {
        let _restore = RestoreVi;
        for lang in [crate::i18n::Lang::En, crate::i18n::Lang::Vi] {
            crate::i18n::set_lang(lang);
            let (mut state, _home) = empty_state();
            state.settings.mcp_http_port = 50123;
            let off = paint_section(&state, SettingsSection::Mcp);
            let title = i18n::t(Key::SettingsMcpConnectTitle);
            assert!(
                off.texts.iter().all(|(t, _)| t != title),
                "no connect help while access is off"
            );

            // Allowed, but the listener has not chosen a port yet: still nothing to connect to.
            state.settings.mcp_allow = true;
            state.settings.mcp_http_port = 0;
            let waiting = paint_section(&state, SettingsSection::Mcp);
            assert!(waiting.texts.iter().all(|(t, _)| t != title));

            state.settings.mcp_http_port = 50123;
            let on = paint_section(&state, SettingsSection::Mcp);
            let at = |text: &str| on.texts.iter().find(|(t, _)| t.starts_with(text));
            let title_rect = at(title).expect("the connect help is titled").1;
            let control = text_rect(&on, i18n::t(Key::SettingsMcpControl));
            let hint = text_rect(&on, i18n::t(Key::SettingsMcpControlHint));
            assert!(
                control.top() < title_rect.top(),
                "it sits under the switches"
            );
            assert!(hint.top() < title_rect.top());
            let claude = at("claude mcp add --transport http peeper")
                .expect("the Claude Code command is on screen")
                .1;
            let codex = at("codex mcp add peeper")
                .expect("the Codex command is on screen")
                .1;
            let gemini = on
                .texts
                .iter()
                .find(|(t, _)| t.contains("httpUrl"))
                .expect("the Gemini CLI block is on screen")
                .1;
            assert!(claude.top() < codex.top() && codex.top() < gemini.top());
            assert!(
                on.texts
                    .iter()
                    .all(|(t, _)| !t.contains("peeper-mcp") && !t.contains("stdio")),
                "no stdio helper is mentioned"
            );
            // The copy buttons are icon-only; their names are checked through AccessKit in
            // `the_connect_panel_has_a_named_copy_button_for_each_setup`.
        }
    }

    #[test]
    fn the_connection_details_sit_above_the_connect_help_while_the_listener_is_on() {
        let _restore = RestoreVi;
        for lang in [crate::i18n::Lang::En, crate::i18n::Lang::Vi] {
            crate::i18n::set_lang(lang);
            let (mut state, _home) = empty_state();
            state.settings.mcp_allow = true;
            state.settings.mcp_http_port = 50123;
            let on = paint_section(&state, SettingsSection::Mcp);
            let title = text_rect(&on, i18n::t(Key::McpHttpTitle));
            assert!(
                title.top() < text_rect(&on, i18n::t(Key::SettingsMcpConnectTitle)).top(),
                "the connection details come first"
            );
            assert!(
                on.texts
                    .iter()
                    .any(|(t, _)| t == &i18n::mcp_http_port(50123)),
                "the port is shown"
            );
            assert!(
                on.texts.iter().all(|(t, _)| !t.contains("pmcp_")),
                "the token is masked until Reveal"
            );
        }
    }

    #[test]
    fn the_decoding_radios_sit_at_the_right_edge_like_every_other_row_control() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (state, _home) = empty_state();
        let painted = paint_section(&state, SettingsSection::Advanced);
        let right = card_content_right(&painted);
        let label = text_rect(&painted, i18n::t(Key::SettingsDecode));
        let auto = text_rect(&painted, i18n::t(Key::SettingsDecodeAuto));
        let gpu = text_rect(&painted, i18n::t(Key::SettingsDecodeGpu));
        let cpu = text_rect(&painted, i18n::t(Key::SettingsDecodeCpu));
        // Segmented control adds 3 px track margin + 11 px segment right padding around the label.
        assert!(
            right - cpu.right() < 20.0,
            "the last segment ends {} px short of the row's right edge",
            right - cpu.right()
        );
        assert!(
            auto.right() < gpu.left() && gpu.right() < cpu.left(),
            "the radios read Auto, GPU, CPU from left to right"
        );
        assert!(
            auto.left() - label.right() > 60.0,
            "the radios hug the row label instead of the right edge"
        );
    }

    #[test]
    fn the_decoding_status_line_sits_under_the_row_and_the_picker_is_absent_with_one_gpu() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (state, _home) = empty_state();
        let painted = paint_section(&state, SettingsSection::Advanced);
        let row = text_rect(&painted, i18n::t(Key::SettingsDecode));
        let line = text_rect(&painted, i18n::t(Key::DecodeNowNone));
        assert!(
            line.top() > row.bottom(),
            "the status line is below the row"
        );
        let next = text_rect(&painted, i18n::t(Key::SettingsSharperZoom));
        assert!(line.bottom() < next.top(), "and above the next row");
    }

    fn two_gpus() -> Vec<GpuAdapter> {
        vec![
            GpuAdapter {
                id: "10de-2484-146b1458-a1".into(),
                name: "NVIDIA GeForce RTX 3060".into(),
                vendor_id: 0x10de,
            },
            GpuAdapter {
                id: "8086-9a49-0-0c".into(),
                name: "Intel(R) UHD Graphics".into(),
                vendor_id: 0x8086,
            },
        ]
    }

    #[test]
    fn the_gpu_picker_shows_with_two_gpus_and_is_hidden_with_one_or_in_cpu_mode() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let picker = i18n::t(Key::SettingsDecodeAdapter);
        let shows = |gpus: Vec<GpuAdapter>, mode: DecodeMode| {
            let (mut state, _home) = empty_state();
            state.gpu_adapters = gpus;
            state.settings.decode = mode;
            let painted = paint_section(&state, SettingsSection::Advanced);
            painted.texts.iter().any(|(t, _)| t == picker)
        };
        assert!(!shows(Vec::new(), DecodeMode::Auto), "no GPU found");
        assert!(
            !shows(two_gpus()[..1].to_vec(), DecodeMode::Auto),
            "one GPU"
        );
        assert!(shows(two_gpus(), DecodeMode::Auto), "two GPUs, Auto");
        assert!(shows(two_gpus(), DecodeMode::Gpu), "two GPUs, GPU");
        assert!(!shows(two_gpus(), DecodeMode::Cpu), "CPU never uses a GPU");
    }

    /// What one harness frame of the Decoding rows draws and the messages it returned.
    struct DecodeHs {
        state: AppState,
        msgs: Vec<Msg>,
        _home: tempfile::TempDir,
    }

    fn decode_harness(
        mutate: impl FnOnce(&mut AppState),
    ) -> egui_kittest::Harness<'static, DecodeHs> {
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (mut state, home) = empty_state();
        mutate(&mut state);
        let hs = DecodeHs {
            state,
            msgs: Vec::new(),
            _home: home,
        };
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(640.0, 360.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui_state(
                |ui, hs: &mut DecodeHs| {
                    let mut msgs = Vec::new();
                    theme::settings_group(ui, |ui| decoding_rows(ui, &hs.state, &mut msgs));
                    hs.msgs.extend(msgs);
                },
                hs,
            );
        h.run();
        h
    }

    fn playing(state: &mut AppState, id: &str, info: camdeck_media::path::DecoderInfo) {
        use camdeck_core::caps::StreamId;
        use camdeck_media::path::TileView;
        use camdeck_media::session::StateKind;
        state.tiles.insert(
            camdeck_core::ids::DeviceId::lan(id),
            TileView {
                state: StateKind::Live,
                path: Some(info.path()),
                decoder: Some(info),
                hint: None,
                stream: StreamId::Main,
                retry: None,
            },
        );
    }

    fn gpu_on(name: &str) -> camdeck_media::path::DecoderInfo {
        camdeck_media::path::DecoderInfo::Gpu {
            adapter: name.into(),
            adapter_fallback: false,
        }
    }

    #[test]
    fn clicking_the_gpu_segment_sends_set_decode_mode_gpu() {
        use egui_kittest::kittest::Queryable;
        let mut h = decode_harness(|_| {});
        h.get_by_role_and_label(egui::accesskit::Role::RadioButton, "GPU")
            .click();
        h.run();
        assert!(
            matches!(h.state().msgs[..], [Msg::SetDecodeMode(DecodeMode::Gpu)]),
            "{:?}",
            h.state().msgs
        );
    }

    #[test]
    fn the_decoding_choice_is_a_named_radio_group_with_three_segments() {
        use egui::accesskit::{Role, Toggled};
        use egui_kittest::kittest::{NodeT, Queryable};
        let h = decode_harness(|s| s.settings.decode = DecodeMode::Gpu);
        h.get_by_role_and_label(Role::RadioGroup, i18n::t(Key::SettingsDecode));
        for label in ["Auto", "GPU", "CPU"] {
            h.get_by_role_and_label(Role::RadioButton, label);
        }
        let on = h.get_by_role_and_label(Role::RadioButton, "GPU");
        assert_eq!(on.accesskit_node().data().toggled(), Some(Toggled::True));
        let off = h.get_by_role_and_label(Role::RadioButton, "CPU");
        assert_eq!(off.accesskit_node().data().toggled(), Some(Toggled::False));
    }

    #[test]
    fn the_segments_are_reached_with_tab_and_chosen_with_enter() {
        use egui_kittest::kittest::Queryable;
        let mut h = decode_harness(|_| {});
        for _ in 0..3 {
            h.key_press(egui::Key::Tab);
            h.run();
        }
        // Auto, GPU, CPU in reading order: the third Tab lands on CPU.
        h.key_press(egui::Key::Enter);
        h.run();
        assert!(
            matches!(
                h.state().msgs.last(),
                Some(Msg::SetDecodeMode(DecodeMode::Cpu))
            ),
            "{:?}",
            h.state().msgs
        );
        let _ = h.get_by_role_and_label(egui::accesskit::Role::RadioButton, "CPU");
    }

    #[test]
    fn the_status_line_is_a_polite_live_status_that_reads_the_summary() {
        use egui::accesskit::{Live, Role};
        use egui_kittest::kittest::{NodeT, Queryable};
        let h = decode_harness(|s| {
            playing(s, "a", gpu_on("NVIDIA GeForce RTX 3060"));
            playing(s, "b", gpu_on("NVIDIA GeForce RTX 3060"));
        });
        let line = h.get_by_role_and_label(
            Role::Status,
            "Now: GPU (NVIDIA GeForce RTX 3060) on all 2 cameras",
        );
        assert_eq!(line.accesskit_node().data().live(), Some(Live::Polite));
    }

    #[test]
    fn the_status_line_text_follows_the_cameras_and_the_mode() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::Queryable;
        let unsupported =
            camdeck_media::path::DecoderInfo::Cpu(camdeck_media::path::CpuReason::Unsupported {
                codec: camdeck_core::caps::Codec::H265,
                profile: camdeck_media::path::Profile::HevcMain10,
            });
        let h = decode_harness(|s| {
            s.settings.decode = DecodeMode::Gpu;
            playing(s, "a", gpu_on("NVIDIA GeForce RTX 3060"));
            playing(s, "b", gpu_on("NVIDIA GeForce RTX 3060"));
            playing(s, "c", unsupported);
        });
        h.get_by_role_and_label(
            Role::Status,
            "Now: GPU (NVIDIA GeForce RTX 3060) on 2 of 3 cameras; 1 on CPU: \
             H.265 Main 10 not supported by this GPU",
        );
        let h = decode_harness(|s| {
            s.settings.decode = DecodeMode::Cpu;
            playing(
                s,
                "a",
                camdeck_media::path::DecoderInfo::Cpu(camdeck_media::path::CpuReason::ModeCpu),
            );
        });
        h.get_by_role_and_label(Role::Status, "Now: CPU (Decoding is set to CPU)");
        let h = decode_harness(|_| {});
        h.get_by_role_and_label(Role::Status, "Now: no camera is playing");
    }

    #[test]
    fn a_fallback_under_gpu_mode_is_warning_coloured_and_an_auto_fallback_is_not() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let colour_of = |mode: DecodeMode| {
            let (mut state, _home) = empty_state();
            state.settings.decode = mode;
            playing(&mut state, "a", gpu_on("NVIDIA GeForce RTX 3060"));
            playing(
                &mut state,
                "b",
                camdeck_media::path::DecoderInfo::Cpu(camdeck_media::path::CpuReason::NoFirstFrame),
            );
            let painted = paint_section(&state, SettingsSection::Advanced);
            let line = painted
                .text_colors
                .iter()
                .find(|(t, _)| t.starts_with("Now: GPU"))
                .unwrap_or_else(|| panic!("no status line in {:?}", painted.texts));
            line.1
        };
        let p = theme::palette();
        assert_eq!(colour_of(DecodeMode::Gpu), p.warning);
        assert_eq!(colour_of(DecodeMode::Auto), p.text_muted);
    }

    #[test]
    fn the_gpu_picker_names_the_choice_and_sends_the_picked_adapter() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::Queryable;
        let mut h = decode_harness(|s| s.gpu_adapters = two_gpus());
        let combo = h.get_by_role_and_label(Role::ComboBox, i18n::t(Key::SettingsDecodeAdapter));
        combo.click();
        h.run();
        h.get_by_label("Intel(R) UHD Graphics").click();
        h.run();
        assert!(
            matches!(&h.state().msgs[..], [Msg::SetDecodeAdapter(Some(id))] if id == "8086-9a49-0-0c"),
            "{:?}",
            h.state().msgs
        );
    }

    #[test]
    fn picking_system_default_clears_the_saved_adapter() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::Queryable;
        let mut h = decode_harness(|s| {
            s.gpu_adapters = two_gpus();
            s.settings.decode_adapter = Some("8086-9a49-0-0c".into());
        });
        h.get_by_role_and_label(Role::ComboBox, i18n::t(Key::SettingsDecodeAdapter))
            .click();
        h.run();
        h.get_by_label(i18n::t(Key::SettingsDecodeAdapterDefault))
            .click();
        h.run();
        assert!(
            matches!(h.state().msgs[..], [Msg::SetDecodeAdapter(None)]),
            "{:?}",
            h.state().msgs
        );
    }

    #[test]
    fn a_missing_saved_gpu_shows_system_default_and_describes_the_combo() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::{NodeT, Queryable};
        let mut h = decode_harness(|s| {
            s.gpu_adapters = two_gpus();
            s.settings.decode_adapter = Some("dead-beef-0-0".into());
        });
        let combo = h.get_by_role_and_label(Role::ComboBox, i18n::t(Key::SettingsDecodeAdapter));
        let node = combo.accesskit_node();
        assert_eq!(
            node.value().as_deref(),
            Some(i18n::t(Key::SettingsDecodeAdapterDefault))
        );
        assert_eq!(
            node.description().as_deref(),
            Some("Chosen GPU not found, using NVIDIA GeForce RTX 3060")
        );
        combo.click();
        h.run();
        // "System default" is the highlighted entry; picking it clears the stale id.
        h.get_by_label(i18n::t(Key::SettingsDecodeAdapterDefault))
            .click();
        h.run();
        assert!(
            matches!(h.state().msgs[..], [Msg::SetDecodeAdapter(None)]),
            "{:?}",
            h.state().msgs
        );
    }

    #[test]
    fn a_missing_saved_gpu_is_said_in_the_picker_row_and_in_the_status_block_with_one_gpu() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let note = "Chosen GPU not found, using NVIDIA GeForce RTX 3060";
        for gpus in [two_gpus(), two_gpus()[..1].to_vec()] {
            let (mut state, _home) = empty_state();
            state.gpu_adapters = gpus;
            state.settings.decode_adapter = Some("dead-beef-0-0".into());
            let painted = paint_section(&state, SettingsSection::Advanced);
            text_rect(&painted, note);
        }
        // CPU mode never touches a GPU, so there is nothing to say about one.
        let (mut state, _home) = empty_state();
        state.gpu_adapters = two_gpus();
        state.settings.decode = DecodeMode::Cpu;
        state.settings.decode_adapter = Some("dead-beef-0-0".into());
        let painted = paint_section(&state, SettingsSection::Advanced);
        assert!(painted.texts.iter().all(|(t, _)| t != note));
    }

    #[test]
    fn the_detection_device_radios_sit_at_the_right_edge_in_reading_order() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (mut state, _home) = empty_state();
        state.settings.detection.enabled = true;
        let painted = paint_section(&state, SettingsSection::Detection);
        let right = card_content_right(&painted);
        let label = text_rect(&painted, i18n::t(Key::DetectDevice));
        let auto = text_rect(&painted, i18n::t(Key::DetectDeviceAuto));
        let gpu = text_rect(&painted, i18n::t(Key::DetectDeviceGpu));
        let cpu = text_rect(&painted, i18n::t(Key::DetectDeviceCpu));
        // Segmented control adds 3 px track margin + 11 px segment right padding around the label.
        assert!(
            right - cpu.right() < 20.0,
            "the last segment ends {} px short of the row's right edge",
            right - cpu.right()
        );
        assert!(
            auto.right() < gpu.left() && gpu.right() < cpu.left(),
            "the radios read Auto, GPU, CPU from left to right"
        );
        assert!(
            auto.left() - label.right() > 20.0,
            "the radios hug the row label instead of the right edge"
        );
    }

    #[test]
    fn every_event_kind_sits_in_exactly_one_notification_group() {
        let mut seen: Vec<String> = notification_kind_groups()
            .iter()
            .flat_map(|(_, kinds)| kinds.iter().map(|k| k.filter_key().to_owned()))
            .collect();
        let total = seen.len();
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), total, "a kind is listed twice");
        assert_eq!(
            total,
            EventKind::KNOWN.len() + 1,
            "every known kind plus Other"
        );
        for k in EventKind::KNOWN.iter() {
            assert!(
                seen.iter().any(|s| s == k.filter_key()),
                "{k:?} has no group"
            );
            assert!(!i18n::event_kind_desc(k).is_empty());
        }
    }

    #[test]
    fn the_do_not_disturb_range_sits_at_the_right_edge() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (mut state, _home) = empty_state();
        state.settings.notifications.enabled = true;
        state.settings.notifications.dnd = Some(camdeck_config::model::DndSchedule {
            start: (22, 5),
            end: (7, 45),
        });
        let painted = paint_section(&state, SettingsSection::Notifications);
        let right = card_content_right(&painted);
        let start_h = text_rect(&painted, "22");
        let end_m = text_rect(&painted, "45");
        // The digits sit one button padding (14 px) plus the rim inside the drag field.
        assert!(
            right - end_m.right() < 18.0,
            "the range ends {} px short of the row's right edge",
            right - end_m.right()
        );
        assert!(
            start_h.right() < end_m.left(),
            "the range reads start then end, left to right"
        );
    }

    #[test]
    fn settings_dialog_follows_the_active_language_across_sections() {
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
        let mut render_section = |sec: SettingsSection| {
            mem.section = sec;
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
        let vi_app = render_section(SettingsSection::Appearance);
        for want in ["Giao diện", "Ngôn ngữ", "Chế độ màu", "Lưu trữ", "Nâng cao"] {
            assert!(
                vi_app.contains(want),
                "Vietnamese label {want:?} missing in {vi_app:?}"
            );
        }
        let vi_store = render_section(SettingsSection::Storage);
        assert!(
            vi_store.contains("Ảnh chụp"),
            "Vietnamese snapshot label missing in {vi_store:?}"
        );

        crate::i18n::set_lang(crate::i18n::Lang::En);
        let en_app = render_section(SettingsSection::Appearance);
        for want in ["Appearance", "Language", "Theme", "Storage", "Advanced"] {
            assert!(
                en_app.contains(want),
                "English label {want:?} missing in {en_app:?}"
            );
        }
        assert!(
            !en_app.contains("Giao diện"),
            "stale Vietnamese text in {en_app:?}"
        );
        let en_store = render_section(SettingsSection::Storage);
        assert!(
            en_store.contains("Snapshots"),
            "English snapshot label missing in {en_store:?}"
        );

        // Smoke-render every remaining section to verify no panics or layout errors.
        for sec in [
            SettingsSection::Areas,
            SettingsSection::Notifications,
            SettingsSection::Gamepad,
            SettingsSection::Shortcuts,
            SettingsSection::Detection,
            SettingsSection::Startup,
            SettingsSection::Advanced,
        ] {
            let _ = render_section(sec);
        }
    }
}
