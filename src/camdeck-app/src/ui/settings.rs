//! Owner: T23. UI: settings.
//!
//! Beeper-inspired two-pane settings layout (`docs/design/popups.md`): left section navigation
//! rail (Appearance, Storage, Notifications, Gamepad, Advanced) and right scrollable content pane
//! with grouped rounded cards and pill toggles. There is no native folder picker (no `rfd`
//! dependency), so the folder text fields are the picker: the user types or pastes a path and
//! presses Apply. [`accept_dir`] decides whether CamDeck may write there; it is also used by the
//! Studio import for `PhotoPath`. Every user-visible string goes through [`crate::i18n`].

use std::fmt;
use std::path::{Component, Path, PathBuf, Prefix};

use eframe::egui::{self, Align, Layout, RichText, Stroke};

use camdeck_config::model::{AccentPref, LanguagePref, ThemePref};
use camdeck_core::caps::DecodeMode;

use super::icons::{self, Icon};
use super::theme::{self, size, space, text};
use super::{DialogContext, modal};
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

/// Sections listed in the left navigation rail of the Settings popup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    #[default]
    Appearance,
    Storage,
    Notifications,
    Gamepad,
    Detection,
    Startup,
    Advanced,
}

impl SettingsSection {
    pub const ALL: [SettingsSection; 7] = [
        SettingsSection::Appearance,
        SettingsSection::Storage,
        SettingsSection::Notifications,
        SettingsSection::Gamepad,
        SettingsSection::Detection,
        SettingsSection::Startup,
        SettingsSection::Advanced,
    ];

    pub fn label(self) -> &'static str {
        i18n::t(match self {
            SettingsSection::Appearance => Key::SettingsAppearance,
            SettingsSection::Storage => Key::SettingsStorage,
            SettingsSection::Notifications => Key::SettingsNotifications,
            SettingsSection::Gamepad => Key::SettingsGamepad,
            SettingsSection::Detection => Key::SettingsDetection,
            SettingsSection::Startup => Key::SettingsStartup,
            SettingsSection::Advanced => Key::SettingsAdvanced,
        })
    }

    pub fn icon(self) -> Icon {
        match self {
            SettingsSection::Appearance => Icon::Bulb,
            SettingsSection::Storage => Icon::SdCard,
            SettingsSection::Notifications => Icon::Bell,
            SettingsSection::Gamepad => Icon::Tracking,
            SettingsSection::Detection => Icon::Motion,
            SettingsSection::Startup => Icon::Refresh,
            SettingsSection::Advanced => Icon::Gear,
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
    pub pad: super::pad_settings::PadPanel,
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
}

fn record_dir_msg(input: &str) -> Result<Msg, DirRejected> {
    accept_dir(Path::new(input.trim())).map(|p| Msg::SetRecordDir(Some(p)))
}

/// A labelled folder field inside a grouped card with Reset / Apply actions. Returns whether Enter
/// was pressed in the field and which action (0 = reset, 1 = apply) was clicked.
fn folder_field(
    ui: &mut egui::Ui,
    label: &str,
    input: &mut String,
    custom: bool,
    focus: bool,
) -> (bool, Option<usize>) {
    let p = theme::palette();
    ui.add_space(space::XS);
    let label = ui.label(
        RichText::new(label)
            .font(theme::font(text::BODY))
            .color(p.text),
    );
    ui.add_space(space::XS);
    let edit = ui
        .add(egui::TextEdit::singleline(input).desired_width(f32::INFINITY))
        .labelled_by(label.id)
        .on_hover_text(i18n::t(Key::SettingsDirTooltip));
    theme::focus_if(ui, &edit, focus);
    let field_enter = theme::text_edit_enter(ui, &edit);
    ui.add_space(space::SM);
    let actions = [
        theme::DialogAction::ghost(i18n::t(Key::ResetDefault)).enabled(custom),
        theme::DialogAction::primary(i18n::t(Key::Apply)),
    ];
    let clicked = theme::dialog_actions(ui, &actions);
    ui.add_space(space::XS);
    (field_enter, clicked)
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

/// A combo box over `options` placed on the right side of a settings row; returns the newly
/// picked option, if any.
fn pref_combo_control<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: &'static str,
    current: T,
    options: &[T],
    text: fn(T) -> &'static str,
) -> Option<T> {
    let mut picked = None;
    egui::ComboBox::from_id_salt(id)
        .selected_text(text(current))
        .width(150.0)
        .show_ui(ui, |ui| {
            for &opt in options {
                if ui.selectable_label(current == opt, text(opt)).clicked() && current != opt {
                    picked = Some(opt);
                }
            }
        });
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
    let pal = theme::palette();
    let total = ui.available_size();
    let avail_h = total.y.max(200.0);
    let nav_w = size::SETTINGS_NAV_W.min((total.x * 0.34).max(132.0));
    let content_w = (total.x - nav_w - 1.0).max(200.0);

    let mut msgs = Vec::new();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;

        // Left navigation rail (Beeper-style pill tabs)
        let nav_size = egui::vec2(nav_w, avail_h);
        ui.allocate_ui_with_layout(nav_size, Layout::top_down(Align::Min), |ui| {
            ui.set_min_size(nav_size);
            ui.set_max_size(nav_size);
            egui::Frame::new()
                .fill(pal.bg_panel)
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_min_height((avail_h - 20.0).max(0.0));
                    ui.spacing_mut().item_spacing.y = space::XS;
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

        // Right scrollable content pane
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
                        .fill(pal.bg_raised)
                        .inner_margin(egui::Margin::symmetric(20, 16))
                        .show(ui, |ui| {
                            ui.set_width((content_w - 40.0).clamp(160.0, 560.0));
                            ui.label(
                                RichText::new(mem.section.label())
                                    .font(theme::font(text::HEADING))
                                    .color(pal.text)
                                    .strong(),
                            );
                            ui.add_space(space::MD);
                            match mem.section {
                                SettingsSection::Appearance => {
                                    appearance_section(ui, state, &mut msgs);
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

/// The accent swatches, in the order of [`AccentPref::ALL`], which is also their Tab order.
///
/// The settings control cell lays out right to left, so the swatches go into one fixed-width block
/// of their own that lays out left to right; the block sits flush right like every other control.
fn accent_swatches(ui: &mut egui::Ui, current: AccentPref) -> Option<AccentPref> {
    let side = theme::size::ACCENT_SWATCH;
    let count = AccentPref::ALL.len() as f32;
    let width = count * side + (count - 1.0) * space::XS;
    ui.allocate_ui_with_layout(
        egui::vec2(width, side),
        Layout::left_to_right(Align::Center),
        |ui| {
            let mut picked = None;
            ui.spacing_mut().item_spacing.x = space::XS;
            for pref in AccentPref::ALL {
                let name = i18n::accent_pref_label(pref);
                if theme::accent_swatch(ui, pref, pref == current, name).clicked()
                    && pref != current
                {
                    picked = Some(pref);
                }
            }
            picked
        },
    )
    .inner
}

fn appearance_section(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    theme::settings_group(ui, |ui| {
        if let Some(pref) = theme::settings_row(ui, i18n::t(Key::SettingsLanguage), None, |ui| {
            pref_combo_control(
                ui,
                "camdeck.settings.language",
                state.settings.language,
                &[LanguagePref::System, LanguagePref::Vi, LanguagePref::En],
                i18n::language_pref_label,
            )
        }) {
            msgs.push(Msg::SetLanguage(pref));
        }
        theme::settings_divider(ui);
        if let Some(pref) = theme::settings_row(ui, i18n::t(Key::SettingsTheme), None, |ui| {
            pref_combo_control(
                ui,
                "camdeck.settings.theme",
                state.settings.theme,
                &[ThemePref::System, ThemePref::Light, ThemePref::Dark],
                i18n::theme_pref_label,
            )
        }) {
            msgs.push(Msg::SetTheme(pref));
        }
        theme::settings_divider(ui);
        if let Some(pref) = theme::settings_row(
            ui,
            i18n::t(Key::SettingsAccent),
            Some(i18n::t(Key::SettingsAccentHint)),
            |ui| accent_swatches(ui, state.settings.accent),
        ) {
            msgs.push(Msg::SetAccent(pref));
        }
        theme::settings_divider(ui);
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
    });

    ui.add_space(space::MD);
    theme::settings_group(ui, |ui| {
        msgs.extend(record_dir_row(ui, state, &mut mem.record));
    });
}

/// The start and end time pickers of the Do Not Disturb row, inside the right-aligned control
/// slot of [`theme::settings_row`]. Returns true when a value changed. The slot lays widgets out
/// right to left, so they are added in reverse to read `HH:MM – HH:MM`.
fn dnd_range_controls(ui: &mut egui::Ui, dnd: &mut camdeck_config::model::DndSchedule) -> bool {
    let mut changed = false;
    let mut pick = |ui: &mut egui::Ui, v: &mut _, max: u8| {
        changed |= ui.add(egui::DragValue::new(v).range(0..=max)).changed();
    };
    pick(ui, &mut dnd.end.1, 59);
    ui.label(":");
    pick(ui, &mut dnd.end.0, 23);
    ui.label("–");
    pick(ui, &mut dnd.start.1, 59);
    ui.label(":");
    pick(ui, &mut dnd.start.0, 23);
    changed
}

/// The Decoding row's radios, inside the right-aligned control slot of [`theme::settings_row`]
/// (added in reverse, so they read `Auto  CPU`).
fn decode_controls(ui: &mut egui::Ui, current: DecodeMode, msgs: &mut Vec<Msg>) {
    for (mode, label) in [
        (DecodeMode::Cpu, i18n::t(Key::SettingsDecodeCpu)),
        (DecodeMode::Auto, i18n::t(Key::SettingsDecodeAuto)),
    ] {
        let resp = ui
            .radio(current == mode, label)
            .on_hover_text(i18n::t(Key::SettingsDecodeTooltip));
        if resp.clicked() && current != mode {
            msgs.push(Msg::SetDecodeMode(mode));
        }
    }
}

fn notifications_section(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    let mut notif_cfg = state.settings.notifications.clone();
    let mut notif_changed = false;

    theme::settings_group(ui, |ui| {
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsNotificationsEnabled),
            None,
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
                None,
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
        }
    });

    if notif_cfg.enabled {
        ui.add_space(space::MD);
        theme::settings_group(ui, |ui| {
            ui.add_space(space::XS);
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
                        .spacing([space::LG, space::XS])
                        .show(ui, |ui| {
                            for (i, kind) in kinds.enumerate() {
                                let key = kind.filter_key();
                                let mut enabled = notif_cfg.kind_enabled(key);
                                ui.horizontal(|ui| {
                                    icons::glyph(ui, icons::event_kind_icon(kind), 14.0, fg);
                                    let lbl = i18n::event_kind_label(kind);
                                    if theme::toggle_switch(ui, &mut enabled, lbl).changed() {
                                        notif_cfg.set_kind_enabled(key, enabled);
                                        notif_changed = true;
                                    }
                                    ui.label(lbl);
                                });
                                if i % 2 == 1 {
                                    ui.end_row();
                                }
                            }
                        });
                });
            ui.add_space(space::XS);

            if !state.cameras.is_empty() {
                theme::settings_divider(ui);
                ui.add_space(space::XS);
                egui::CollapsingHeader::new(i18n::t(Key::SettingsNotificationsCameras))
                    .id_salt("camdeck.settings.notif_cameras")
                    .default_open(false)
                    .show(ui, |ui| {
                        for (idx, cam) in state.cameras.iter().enumerate() {
                            if idx > 0 {
                                theme::settings_divider(ui);
                            }
                            let cam_id_str = cam.id.as_str();
                            let mut enabled =
                                notif_cfg.cameras.get(cam_id_str).copied().unwrap_or(true);
                            let name = state.display_name(&cam.id);
                            if theme::toggle_row(ui, &name, None, &mut enabled).changed() {
                                notif_cfg.cameras.insert(cam_id_str.to_string(), enabled);
                                notif_changed = true;
                            }
                        }
                    });
                ui.add_space(space::XS);
            }
        });
    }

    if notif_changed {
        msgs.push(Msg::SetNotificationConfig(notif_cfg));
    }
}

/// The Start-up and updates section: start at sign-in, the daily update check and About.
fn startup_section(ui: &mut egui::Ui, state: &AppState) -> Vec<Msg> {
    let mut msgs = Vec::new();
    theme::settings_group(ui, |ui| {
        let mut run_on_startup = state.settings.run_on_startup;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsRunOnStartup),
            None,
            &mut run_on_startup,
        )
        .changed()
        {
            msgs.push(Msg::SetRunOnStartup(run_on_startup));
        }
        theme::settings_divider(ui);
        let mut auto = state.settings.updates.auto_check;
        if theme::toggle_row(ui, i18n::t(Key::SettingsAutoUpdates), None, &mut auto).changed() {
            msgs.push(Msg::SetAutoUpdates(auto));
        }
    });
    ui.add_space(space::MD);
    if theme::add_button(
        ui,
        theme::ButtonKind::Secondary,
        i18n::t(Key::SettingsAbout),
        true,
    )
    .clicked()
    {
        msgs.push(Msg::OpenAbout);
    }
    msgs
}

/// The rows of the Advanced section: decode mode, log level and the data folder.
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
        theme::settings_row(ui, i18n::t(Key::SettingsDecode), None, |ui| {
            decode_controls(ui, state.settings.decode, msgs);
        });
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
                    .font(theme::font(text::CAPTION))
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
        rects: Vec<(egui::Color32, egui::Rect)>,
        /// Filled circles as (fill, centre, radius).
        circles: Vec<(egui::Color32, egui::Pos2, f32)>,
    }

    fn collect_painted(shape: &egui::Shape, out: &mut Painted) {
        match shape {
            egui::Shape::Text(t) => out.texts.push((
                t.galley.text().to_owned(),
                t.galley.rect.translate(t.pos.to_vec2()),
            )),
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

    /// Centres of the accent swatches (the 9 px circles), sorted left to right, with their fills.
    fn swatch_circles(painted: &Painted) -> Vec<(egui::Color32, egui::Pos2)> {
        let r = (theme::size::ACCENT_SWATCH / 2.0 - 4.0 - 9.0).abs();
        assert!(r < 0.01, "the swatch radius moved; update this test");
        let mut v: Vec<_> = painted
            .circles
            .iter()
            .filter(|(fill, _, radius)| *radius == 9.0 && fill.a() > 0)
            .map(|(fill, centre, _)| (*fill, *centre))
            .collect();
        v.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
        v
    }

    #[test]
    fn the_accent_row_lists_every_swatch_left_to_right_at_the_right_edge() {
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
        let right = card_content_right(&painted);
        let last = swatches.last().expect("swatches").1.x + theme::size::ACCENT_SWATCH / 2.0;
        assert!(
            right - last < 14.0,
            "the swatches end {} px short of the row's right edge",
            right - last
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
        // The language and theme combos come first; then Tab walks the swatches.
        for _ in 0..2 + AccentPref::ALL.len() {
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
    fn the_advanced_section_offers_the_two_agent_switches_after_eco() {
        let _restore = RestoreVi;
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (state, _home) = empty_state();
        let painted = paint_section(&state, SettingsSection::Advanced);
        let eco = text_rect(&painted, i18n::t(Key::SettingsEco));
        let allow = text_rect(&painted, i18n::t(Key::SettingsMcpAllow));
        let control = text_rect(&painted, i18n::t(Key::SettingsMcpControl));
        let decode = text_rect(&painted, i18n::t(Key::SettingsDecode));
        assert!(eco.top() < allow.top() && allow.top() < control.top());
        assert!(control.top() < decode.top());
        assert!(
            painted
                .texts
                .iter()
                .any(|(t, _)| t.starts_with("Lets an AI app")),
            "the hint says what agents can read"
        );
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
        let cpu = text_rect(&painted, i18n::t(Key::SettingsDecodeCpu));
        assert!(
            right - cpu.right() < 10.0,
            "the last radio ends {} px short of the row's right edge",
            right - cpu.right()
        );
        assert!(
            auto.right() < cpu.left(),
            "the radios read Auto then CPU, left to right"
        );
        assert!(
            auto.left() - label.right() > 60.0,
            "the radios hug the row label instead of the right edge"
        );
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
        assert!(
            right - cpu.right() < 10.0,
            "the last radio ends {} px short of the row's right edge",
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
        assert!(
            right - end_m.right() < 14.0,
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
            SettingsSection::Notifications,
            SettingsSection::Gamepad,
            SettingsSection::Detection,
            SettingsSection::Startup,
            SettingsSection::Advanced,
        ] {
            let _ = render_section(sec);
        }
    }
}
