//! UI: settings.
//!
//! Beeper-inspired two-pane settings layout (`docs/design/popups.md`): left section navigation
//! rail (order in [`SettingsSection::ALL`]: Appearance, Accounts & bridges, Areas, Storage, Video
//! and sound, Notifications, Gamepad, Shortcuts, Detection, Start-up, Advanced) and right scrollable content pane
//! with grouped rounded cards and pill toggles. Each folder field stays editable (type or paste a
//! path, then Apply) and has a Browse… action that opens the Windows folder dialog on a worker
//! thread ([`super::folder_picker`]); a picked folder is applied like Apply, a cancel changes
//! nothing. [`accept_dir`] decides whether CamDeck may write there; it is also used by the
//! Studio import for `PhotoPath`. Every user-visible string goes through [`crate::i18n`].

use std::sync::Arc;

use eframe::egui::{self, Align, Layout, RichText, Stroke};

use super::folder_picker::{FolderPicker, PickSlot};
use super::icons::{self, Icon};
use super::theme::{self, size, space, text};
use super::{DialogContext, mcp_connect, modal};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};

mod accounts;
mod advanced;
mod ai_assistants;
mod appearance;
mod notifications;
mod search;
mod startup;
mod storage;
mod video;

use accounts::accounts_section;
use advanced::advanced_section;
use appearance::appearance_section;
use notifications::notifications_section;
use search::SearchState;
use startup::startup_section;
pub use storage::{DirRejected, accept_dir};
use storage::{PickerHandle, RecordDirField, apply_finished_picks, storage_section};
use video::video_section;

/// Sections listed in the left navigation rail of the Settings popup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    #[default]
    Appearance,
    Accounts,
    Areas,
    Storage,
    Video,
    Notifications,
    Gamepad,
    Shortcuts,
    Detection,
    Startup,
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
        SettingsSection::Video,
        SettingsSection::Notifications,
        SettingsSection::Gamepad,
        SettingsSection::Shortcuts,
        SettingsSection::Detection,
        SettingsSection::Startup,
        SettingsSection::Advanced,
    ];

    pub fn label(self) -> &'static str {
        i18n::t(match self {
            SettingsSection::Appearance => Key::SettingsAppearance,
            SettingsSection::Accounts => Key::SettingsAccounts,
            SettingsSection::Areas => Key::SettingsAreas,
            SettingsSection::Storage => Key::SettingsStorage,
            SettingsSection::Video => Key::SettingsVideo,
            SettingsSection::Notifications => Key::SettingsNotifications,
            SettingsSection::Gamepad => Key::SettingsGamepad,
            SettingsSection::Shortcuts => Key::SettingsShortcuts,
            SettingsSection::Detection => Key::SettingsDetection,
            SettingsSection::Startup => Key::SettingsStartup,
            SettingsSection::Advanced => Key::SettingsAdvanced,
        })
    }

    pub fn icon(self) -> Icon {
        match self {
            SettingsSection::Appearance => Icon::Sun,
            SettingsSection::Accounts => Icon::Link,
            SettingsSection::Areas => Icon::Areas,
            SettingsSection::Storage => Icon::Disk,
            SettingsSection::Video => Icon::Video,
            SettingsSection::Notifications => Icon::Bell,
            SettingsSection::Gamepad => Icon::Gamepad,
            SettingsSection::Shortcuts => Icon::Keyboard,
            SettingsSection::Detection => Icon::Cpu,
            SettingsSection::Startup => Icon::Power,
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
    /// The "Let AI agents control Peeper?" question under Advanced, while it is open.
    control_ask: ai_assistants::ControlAsk,
    /// What the search box above the tab list holds (UX-11).
    search: SearchState,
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

    /// Moves to `section`. Leaving a section drops its open questions unanswered.
    fn go_to(&mut self, section: SettingsSection) {
        if section != self.section {
            self.close_questions();
        }
        self.section = section;
    }

    /// Closes every inline "are you sure?" question, so none waits on a page the user has left.
    fn close_questions(&mut self) {
        self.control_ask.close();
        self.sync.close_questions();
        self.pad.close_questions();
    }

    pub fn request_focus(&mut self) {
        self.focus_first = true;
        self.close_questions();
        // A reopened dialog never waits for a key or inline area edit left over from the last visit.
        self.shortcuts.clear();
        self.areas.clear();
        // Settings opens: a folder dialog left over from the last visit is dropped, so its late
        // answer never changes a folder unseen, and Browse… works even if that dialog never closes.
        self.pick.abandon();
        self.record.pick.abandon();
    }
}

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
                    if let Some(sec) = mem.search.show_box(ui) {
                        mem.go_to(sec);
                    }
                    ui.add_space(space::SM);
                    for sec in SettingsSection::ALL {
                        if theme::nav_item(ui, Some(sec.icon()), sec.label(), mem.section == sec)
                            .clicked()
                        {
                            mem.go_to(sec);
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
                            let searching = mem.search.is_active();
                            let title = if searching {
                                i18n::t(Key::SettingsSearchResults)
                            } else {
                                mem.section.label()
                            };
                            let heading = ui.label(
                                RichText::new(title)
                                    .font(theme::font(text::HEADING))
                                    .color(pal.text)
                                    .strong(),
                            );
                            theme::mark_heading(ui.ctx(), heading.id, 1, title);
                            if mem.section == SettingsSection::Detection && !searching {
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
                            if searching {
                                if let Some(sec) = mem.search.show_results(ui) {
                                    mem.go_to(sec);
                                }
                            } else {
                                show_section(ui, state, dialogs, mem, &mut msgs);
                            }
                        });
                });
        });
    });
    msgs
}

/// The page of the open tab.
fn show_section(
    ui: &mut egui::Ui,
    state: &AppState,
    dialogs: &DialogContext<'_>,
    mem: &mut SettingsState,
    msgs: &mut Vec<Msg>,
) {
    match mem.section {
        SettingsSection::Appearance => {
            appearance_section(ui, state, msgs);
        }
        SettingsSection::Areas => {
            msgs.extend(super::area_settings::show(ui, state, &mut mem.areas));
        }
        SettingsSection::Storage => {
            storage_section(ui, state, dialogs.data_dir.root(), mem, msgs);
        }
        SettingsSection::Notifications => {
            notifications_section(ui, state, msgs);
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
            msgs.extend(super::settings_story::show(ui, state));
            msgs.extend(super::settings_map::show(ui, state));
        }
        SettingsSection::Startup => {
            msgs.extend(startup_section(ui, state));
        }
        SettingsSection::Accounts => {
            accounts_section(ui, state, &mut mem.sync, msgs);
        }
        SettingsSection::Video => {
            video_section(ui, state, msgs);
        }
        SettingsSection::Advanced => {
            advanced_section(ui, state, dialogs, mem, msgs);
        }
    }
}

#[cfg(test)]
mod kittest_tests;
#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod question_tests;
#[cfg(test)]
mod search_tests;
#[cfg(test)]
mod speech_status_tests;

#[cfg(test)]
mod tests;
