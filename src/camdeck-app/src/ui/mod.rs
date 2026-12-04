//! Owner: T20a (entry point), then T21; V2 UI layout. egui UI: `ui::draw` and the screens.
//!
//! Layout A: a slim toolbar on top, a collapsible camera list on the left, the grid in the
//! centre, toasts bottom-right and dialogs centred. See `docs/design/ui-redesign.md`.

pub mod about;
pub mod add_camera;
pub mod audio;
pub mod bridges;
pub mod clip_export;
pub mod detect_overlay;
pub mod detection_area;
pub mod device_sheet;
pub mod grid;
pub mod icons;
pub mod import;
pub mod live_quality;
pub mod menu;
pub mod modal;
pub mod notifications;
pub mod pad;
pub mod pad_settings;
pub mod playback;
pub mod preset_schedule;
pub mod ptz;
pub mod quick;
pub mod record;
pub mod settings;
pub mod snapshot;
pub mod talk;
pub mod theme;
pub mod tile;
pub mod titlebar;
pub mod zoom;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Align, Align2, Color32, Layout, RichText, Sense, Stroke};

use camdeck_bridge::host::provider::LoginStep;
use camdeck_config::model::{Grid, Layout as GridLayout};
use camdeck_config::paths::DataDir;
use camdeck_core::caps::{CameraSettingKey, CameraSettingValue, Capabilities};
use camdeck_core::frame::{DecodedFrame, TileSize};
use camdeck_core::ids::DeviceId;
use camdeck_core::secret::{SecretStore, SecretString};
use camdeck_core::traits::Discovery;
use camdeck_media::path::TileView;

use crate::cam_settings::CamSettingsMsg;
use crate::i18n::{self, Key};
use crate::state::{AppState, BannerKind, Dialog, Msg};
use icons::Icon;
use modal::ModalSpec;
use theme::{radius, size, space, text};

/// Services provided by the composition root to the dialog screens.
pub struct DialogContext<'a> {
    pub data_dir: &'a DataDir,
    pub store: &'a Arc<dyn SecretStore>,
    pub discovery: Option<&'a Arc<dyn Discovery>>,
    pub runtime_handle: &'a tokio::runtime::Handle,
    pub bridges_root: &'a Path,
    pub bridge_states: &'a bridges::StateLookup,
    pub login_steps: &'a Arc<Mutex<HashMap<String, LoginStep>>>,
}

#[derive(Default)]
pub struct VerifyCodeState {
    buf: String,
    focus_first: bool,
}

impl VerifyCodeState {
    pub fn clear(&mut self) {
        self.buf.clear();
    }

    pub fn request_focus(&mut self) {
        self.focus_first = true;
    }
}

impl std::fmt::Debug for VerifyCodeState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VerifyCodeState")
            .field("buf", &"<redacted>")
            .finish()
    }
}

#[derive(Default, Debug)]
pub struct PresetNameState {
    pub buf: String,
    focus_first: bool,
}

impl PresetNameState {
    pub fn reset(&mut self, initial: &str) {
        self.buf = initial.to_owned();
        self.focus_first = true;
    }

    pub fn clear(&mut self) {
        self.buf.clear();
        self.focus_first = false;
    }
}

/// Typed transient state for all dialogs, owned by the app.
#[derive(Default)]
pub struct DialogsState {
    last_open: Option<Dialog>,
    pub settings: settings::SettingsState,
    pub about: about::AboutState,
    pub add_camera: add_camera::AddCameraState,
    pub bridges: bridges::BridgesState,
    pub import: import::ImportState,
    pub verify_code: VerifyCodeState,
    pub preset_name: PresetNameState,
    pub preset_schedule: crate::preset_schedule::ScheduleEditorState,
}

impl DialogsState {
    /// Syncs dialog-local state with the currently open dialog.
    ///
    /// Closing via Esc/close preserves typed non-secret form data so reopening keeps user input;
    /// explicit cancel/submit buttons clear their own state. Verification codes are always cleared
    /// on close, and newly opened dialogs request focus on their first field.
    pub fn sync_open(&mut self, current: Option<&Dialog>) {
        if self.last_open.as_ref() == current {
            return;
        }
        match self.last_open.take() {
            Some(Dialog::VerifyCode(_)) => self.verify_code.clear(),
            Some(Dialog::PresetSchedule(_)) => self.preset_schedule.clear(),
            _ => {}
        }
        if let Some(d) = current {
            match d {
                Dialog::Settings => self.settings.request_focus(),
                Dialog::About => self.about.request_focus(),
                Dialog::AddCamera => self.add_camera.request_focus(),
                Dialog::Bridges => self.bridges.request_focus(),
                Dialog::Import => self.import.request_focus(),
                Dialog::VerifyCode(_) => self.verify_code.request_focus(),
                Dialog::SavePreset { .. } => self.preset_name.reset(""),
                Dialog::RenamePreset { initial, .. } => self.preset_name.reset(initial),
                Dialog::PresetSchedule(_) => self.preset_schedule.clear(),
            }
        }
        self.last_open = current.cloned();
    }
}

/// Typed UI view-model state owned by [`crate::app::CamDeckApp`].
pub struct UiState {
    pub sidebar_open: bool,
    pub was_playback: bool,
    empty_row_width: f32,
    last_system_title_bar: Option<bool>,
    /// Tiles whose overflow ("More") menu is currently open; keeps their hover bar visible.
    pub tile_menus: HashSet<DeviceId>,
    pub grid: grid::GridMemory,
    pub playback: playback::PlaybackUiState,
    pub ptz: ptz::PtzState,
    pub dialogs: DialogsState,
    pub popups: modal::PopupManager,
    pub notifications: notifications::NotificationsUiState,
    pub pad: pad::PadUi,
}

impl Default for UiState {
    fn default() -> Self {
        UiState {
            sidebar_open: true,
            was_playback: false,
            empty_row_width: 0.0,
            last_system_title_bar: None,
            tile_menus: HashSet::new(),
            grid: grid::GridMemory::default(),
            playback: playback::PlaybackUiState::default(),
            ptz: ptz::PtzState::default(),
            dialogs: DialogsState::default(),
            popups: modal::PopupManager::default(),
            notifications: notifications::NotificationsUiState::default(),
            pad: pad::PadUi::default(),
        }
    }
}

/// What the UI reads from the running tiles. Implemented by the composition root.
pub trait TileSource {
    fn view(&self, id: &DeviceId) -> Option<TileView>;
    fn take_frame(&self, id: &DeviceId) -> Option<DecodedFrame>;
    fn set_visible(&self, id: &DeviceId, visible: bool);
    fn set_target(&self, id: &DeviceId, size: TileSize);
    fn capabilities(&self, id: &DeviceId) -> Option<Capabilities>;
    /// The last capability probe of the device failed before it could detect PTZ.
    fn ptz_probe_failed(&self, _id: &DeviceId) -> bool {
        false
    }
    /// The PTZ of this LAN tile goes to the matching cloud device.
    fn ptz_via_cloud(&self, _id: &DeviceId) -> bool {
        false
    }
    /// The display name of the bridge that takes this LAN tile's PTZ, when it goes there.
    fn ptz_cloud_name(&self, _id: &DeviceId) -> Option<String> {
        None
    }
    /// The vendor serial of a LAN camera or cloud device, once known.
    fn serial(&self, _id: &DeviceId) -> Option<String> {
        None
    }
    /// The devices of the running bridges and the LAN cameras, for the bridges dialog.
    fn cloud(&self) -> bridges::CloudSnapshot {
        bridges::CloudSnapshot::default()
    }
    /// Current state of the playback tile, if one is running.
    fn playback_view(&self) -> Option<TileView> {
        None
    }
    /// Next decoded frame of the playback tile, if ready.
    fn take_playback_frame(&self) -> Option<DecodedFrame> {
        None
    }
    /// Physical pixel size of the playback video viewport.
    fn set_playback_target(&self, _size: TileSize) {}
    /// Playback of this LAN camera goes through its matching cloud device.
    fn playback_via_cloud(&self, _id: &DeviceId) -> bool {
        false
    }
    /// The device's playback can be saved as a clip (see [`crate::clip::export_allowed`]).
    fn clip_export(&self, _id: &DeviceId) -> bool {
        false
    }
    /// Whether the tile's stream carries audio and its output works.
    fn audio(&self, _id: &DeviceId) -> audio::TileAudio {
        audio::TileAudio::None
    }
    /// Plays (`on`) or mutes the tile's audio. Muted tiles hold no decoder or output.
    fn set_audio(&self, _id: &DeviceId, _on: bool, _volume: f32) {}
    /// The quick controls the tile's camera offers, in display order.
    fn quick_controls(&self, _id: &DeviceId) -> Vec<camdeck_core::caps::QuickControl> {
        Vec::new()
    }
    /// The detection, night-vision & defence mode settings the tile's camera offers.
    fn camera_settings(&self, _id: &DeviceId) -> audio::OfferedSettings {
        audio::OfferedSettings::default()
    }
    /// Whether the tile's camera shows (and maybe lets Peeper edit) its detection area.
    fn detection_area(&self, _id: &DeviceId) -> Option<detection_area::AreaOffer> {
        None
    }
    /// What the tile's Device sheet shows; `None` hides the More menu entry.
    fn device_sheet(&self, _id: &DeviceId) -> Option<device_sheet::DeviceSheetInfo> {
        None
    }
    /// Whether the tile's camera has a sub stream, so a live quality can be picked.
    fn live_quality_offered(&self, _id: &DeviceId) -> bool {
        false
    }
}

pub(crate) const GAP: f32 = size::TILE_GAP;

const GRIDS: [(Grid, u8); 4] = [(Grid::G1, 1), (Grid::G4, 4), (Grid::G9, 9), (Grid::G16, 16)];

const TILE_ACTION: f32 = 26.0;

/// Draws one frame of the UI and returns the user's messages.
pub fn draw(
    ui: &mut egui::Ui,
    frame: &mut eframe::Frame,
    state: &AppState,
    tiles: &dyn TileSource,
    dialogs: &DialogContext<'_>,
    ui_state: &mut UiState,
) -> Vec<Msg> {
    let ctx = ui.ctx().clone();
    i18n::sync_lang(state.settings.language);
    theme::sync_theme(&ctx, state.settings.theme);
    theme::sync_accent(&ctx, state.settings.accent);
    titlebar::sync_decorations(
        &ctx,
        state.settings.system_title_bar,
        &mut ui_state.last_system_title_bar,
    );
    let p = theme::palette();

    let mut msgs = Vec::new();
    let hidden = grid::hidden_bridge_cameras(state, tiles);

    let frameless = !state.settings.system_title_bar;
    let toolbar_margin = if frameless {
        egui::Margin {
            left: space::SM as i8,
            right: 0,
            top: 0,
            bottom: 0,
        }
    } else {
        egui::Margin::symmetric(space::SM as i8, 0)
    };
    egui::Panel::top("camdeck.toolbar")
        .exact_size(size::TOOLBAR_H)
        .resizable(false)
        .frame(
            egui::Frame::new()
                .fill(p.bg_panel)
                .stroke(Stroke::new(1.0, p.border))
                .inner_margin(toolbar_margin),
        )
        .show(ui, |ui| msgs.extend(toolbar(ui, state, tiles, ui_state)));

    if ui_state.sidebar_open {
        egui::Panel::left("camdeck.sidebar")
            .exact_size(size::SIDEBAR_W)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(p.bg_panel)
                    .stroke(Stroke::new(1.0, p.border))
                    .inner_margin(egui::Margin::same(space::SM as i8)),
            )
            .show(ui, |ui| {
                msgs.extend(sidebar(ui, state, &hidden, &mut ui_state.grid.selected));
            });
    }

    let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
    msgs.extend(pad::frame(&ctx, state, tiles, ui_state, focused));
    ui_state.dialogs.settings.detect_status = ui_state
        .grid
        .detect
        .status(&state.settings.detection, state.cameras.len());
    ui_state.dialogs.settings.detect_backend = ui_state.grid.detect.backend();
    ui_state
        .popups
        .begin_frame(&state.layout.popups, state.settings.system_title_bar);
    let pad_panel = &mut ui_state.dialogs.settings.pad;
    pad_panel.live = ui_state.pad.live();
    pad_panel.capturing = ui_state.pad.capturing();
    msgs.extend(dialog(
        &ctx,
        state,
        tiles,
        dialogs,
        &mut ui_state.dialogs,
        &mut ui_state.popups,
    ));
    if let Some(req) = ui_state.dialogs.settings.pad.request.take() {
        ui_state.pad.capture(req);
    }
    msgs.extend(clip_export::show(&ctx, &state.clip, &mut ui_state.popups));
    msgs.extend(device_sheet::show(&ctx, state, tiles, &mut ui_state.popups));
    msgs.extend(detection_area::show(
        &ctx,
        &mut ui_state.popups,
        state,
        tiles,
        &ui_state.grid.textures,
    ));
    msgs.extend(notifications::show_panel(
        &ctx,
        state,
        tiles,
        &mut ui_state.notifications,
        &mut ui_state.popups,
    ));
    msgs.extend(toasts(&ctx, state));

    let mut talk_held: Option<DeviceId> = None;
    egui::CentralPanel::no_frame()
        .frame(
            egui::Frame::new()
                .fill(p.bg_app)
                .inner_margin(egui::Margin::same(GAP as i8)),
        )
        .show(ui, |ui| {
            if let Some(pb) = &state.playback {
                for cam in &state.cameras {
                    tiles.set_visible(&cam.id, false);
                }
                ui_state.was_playback = true;
                msgs.extend(playback::show(
                    ui,
                    frame,
                    state,
                    pb,
                    tiles,
                    &mut ui_state.playback,
                ));
                return;
            }
            if ui_state.was_playback {
                ui_state.was_playback = false;
                let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
                let vis = grid::visibility(&state.layout, state.page, state.fullscreen, minimized);
                for cam in &state.cameras {
                    let v = vis.get(&cam.id).copied().unwrap_or(false) && !hidden.contains(&cam.id);
                    tiles.set_visible(&cam.id, v);
                }
            }
            if state.cameras.is_empty() {
                let sign_in = ui_state.dialogs.bridges.sign_in_label(dialogs.bridges_root);
                msgs.extend(empty_state(ui, &mut ui_state.empty_row_width, &sign_in));
                return;
            }
            ui_state.ptz.retain(|id| state.camera(id).is_some());
            ui_state.tile_menus.retain(|id| state.camera(id).is_some());
            let ptz_state = &mut ui_state.ptz;
            let tile_menus = &mut ui_state.tile_menus;
            let held = &mut talk_held;
            let mut overlay = |ui: &mut egui::Ui,
                               id: &DeviceId,
                               tile: &grid::OverlayCtx,
                               caps: Option<&Capabilities>| {
                let mut out = Vec::new();
                let can_talk = talk::can_talk(caps);
                let more_open = tile_menus.contains(id);
                if tile.hovered || more_open {
                    let (action_msgs, still_open, mic) = tile_actions(
                        ui,
                        state,
                        id,
                        tile,
                        &more_menu(state, tiles, id),
                        more_open,
                        can_talk,
                    );
                    out.extend(action_msgs);
                    if still_open {
                        tile_menus.insert(id.clone());
                    } else {
                        tile_menus.remove(id);
                    }
                    if mic {
                        *held = Some(id.clone());
                    }
                }
                if can_talk && tile.hovered && caps.is_some_and(|c| ptz::ptz_controls(c).arrows) {
                    let r = ptz::pad_radius(tile.rect);
                    let at = egui::Rect::from_min_size(
                        tile.rect.max
                            - egui::vec2(
                                space::MD + 2.0 * r + space::SM + TILE_ACTION,
                                space::MD + TILE_ACTION,
                            ),
                        egui::vec2(TILE_ACTION, TILE_ACTION),
                    );
                    let mic = ui
                        .scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
                            talk::button(ui, state, id, TILE_ACTION)
                        })
                        .inner;
                    if mic {
                        *held = Some(id.clone());
                    }
                }
                if can_talk && talk::space_held(ui.ctx(), tile) {
                    *held = Some(id.clone());
                }
                out.extend(ptz::show(ui, state, id, caps, tile, ptz_state));
                out
            };
            msgs.extend(grid::show_with(
                ui,
                frame,
                state,
                tiles,
                &mut ui_state.grid,
                &mut overlay,
            ));
        });
    let held = talk::effective(talk_held, focused, state.playback.is_some());
    msgs.extend(talk::hold_msg(state, held));
    let grid = &ui_state.grid;
    msgs.extend(audio::sync(state, tiles, |id| {
        state.playback.is_none() && grid.shown(id)
    }));
    msgs.extend(ui_state.popups.end_frame(&ctx));
    titlebar::handle_frameless_chrome(&ctx, state.settings.system_title_bar);
    msgs
}

/// The tile's More menu content, from the running tiles.
fn more_menu(state: &AppState, tiles: &dyn TileSource, id: &DeviceId) -> audio::MoreMenu {
    let preset_schedule = tiles
        .capabilities(id)
        .and_then(|c| c.ptz)
        .is_some_and(|p| p.presets);
    audio::MoreMenu {
        audio: tiles.audio(id),
        quick: tiles.quick_controls(id),
        settings: tiles.camera_settings(id),
        device: tiles.device_sheet(id).is_some(),
        live_quality: tiles.live_quality_offered(id),
        detect: state.settings.detection.enabled,
        area: tiles.detection_area(id),
        preset_schedule,
    }
}

/// Push-to-talk, overflow, speaker, playback, record, snapshot, fullscreen and
/// remove-from-grid, top-right of a hovered tile (or a tile whose overflow menu is open),
/// inside its name bar. The speaker shows only when the stream has audio, the overflow when it
/// has audio or quick controls, the mic
/// only when the camera has a backchannel. Returns the messages, whether the overflow menu
/// stays open and whether the mic is held.
fn tile_actions(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    tile: &grid::OverlayCtx,
    menu: &audio::MoreMenu,
    more_was_open: bool,
    can_talk: bool,
) -> (Vec<Msg>, bool, bool) {
    let mut out = Vec::new();
    let mut more_open = false;
    let mut mic = false;
    let bar = egui::Rect::from_min_max(
        egui::pos2(tile.rect.right() - 250.0, tile.rect.top()),
        egui::pos2(tile.rect.right(), tile.rect.top() + size::TILE_BAR_H),
    );
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(bar.shrink2(egui::vec2(space::XS, 2.0)))
            .layout(Layout::right_to_left(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let remove = i18n::remove_from_grid();
            if icons::button_on_dark(ui, Icon::Close, remove, true, false, TILE_ACTION).clicked() {
                out.push(Msg::AssignTile {
                    page: state.page,
                    slot: tile.slot,
                    device: None,
                });
            }
            let full = state.fullscreen == Some(tile.slot);
            let (icon, tip) = if full {
                (Icon::ExitFullscreen, i18n::exit_fullscreen())
            } else {
                (Icon::Fullscreen, i18n::fullscreen())
            };
            if icons::button_on_dark(ui, icon, tip, true, false, TILE_ACTION).clicked() {
                out.push(Msg::ToggleFullscreen(tile.slot));
            }
            out.extend(snapshot::show_on_dark(ui, state, id, TILE_ACTION));
            out.extend(record::show_on_dark(ui, state, id, TILE_ACTION));
            if icons::button_on_dark(
                ui,
                Icon::Playback,
                i18n::playback(),
                true,
                false,
                TILE_ACTION,
            )
            .clicked()
            {
                let (day, day_start_unix) = playback::today_local();
                out.push(Msg::OpenPlayback {
                    device: id.clone(),
                    day,
                    day_start_unix,
                });
            }
            let (audio_msgs, is_open) =
                audio::show_sized(ui, state, id, menu, TILE_ACTION, more_was_open);
            out.extend(audio_msgs);
            more_open = is_open;
            if can_talk {
                mic = talk::button(ui, state, id, TILE_ACTION);
            }
        },
    );
    (out, more_open, mic)
}

fn toolbar(
    ui: &mut egui::Ui,
    state: &AppState,
    tiles: &dyn TileSource,
    ui_state: &mut UiState,
) -> Vec<Msg> {
    let p = theme::palette();
    let frameless = !state.settings.system_title_bar;
    let bar_rect = ui.max_rect();
    let mut msgs = Vec::new();
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        if icons::button(
            ui,
            Icon::Sidebar,
            i18n::toggle_sidebar(),
            true,
            ui_state.sidebar_open,
        )
        .clicked()
        {
            ui_state.sidebar_open = !ui_state.sidebar_open;
        }
        ui.add_space(space::XS);
        let title_resp = ui.label(
            RichText::new(crate::brand::APP_NAME)
                .font(theme::font(text::TITLE))
                .color(p.text)
                .strong(),
        );
        if frameless {
            let drag_title = egui::Rect::from_min_max(
                egui::pos2(title_resp.rect.left(), bar_rect.top()),
                egui::pos2(title_resp.rect.right(), bar_rect.bottom()),
            );
            titlebar::drag_region(ui, drag_title, egui::Id::unique("camdeck.titlebar.title"));
        }
        ui.add_space(space::LG);

        segment(ui, |ui| {
            for (grid, cells) in GRIDS {
                let on = state.layout.grid == grid;
                let tip = i18n::grid_layout(cells);
                if icons::button(ui, Icon::Grid(cells), &tip, true, on).clicked() && !on {
                    msgs.push(Msg::SetGrid(grid));
                }
            }
        });
        ui.add_space(space::SM);

        let pages = state.layout.pages.len().max(1);
        if pages > 1 {
            if icons::button(
                ui,
                Icon::ChevronLeft,
                i18n::prev_page(),
                state.page > 0,
                false,
            )
            .clicked()
            {
                msgs.push(Msg::PrevPage);
            }
            ui.label(
                RichText::new(i18n::page_of(state.page + 1, pages))
                    .color(p.text_muted)
                    .font(theme::font(text::CAPTION)),
            );
            if icons::button(
                ui,
                Icon::ChevronRight,
                i18n::next_page(),
                state.page + 1 < pages,
                false,
            )
            .clicked()
            {
                msgs.push(Msg::NextPage);
            }
        }

        let left_end = ui.cursor().left();
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            if frameless {
                titlebar::caption_buttons_rtl(ui, bar_rect.height());
                divider(ui);
            }
            if theme::add_button(ui, theme::ButtonKind::Primary, i18n::add_camera(), true).clicked()
            {
                msgs.push(Msg::OpenAddCamera);
            }
            ui.add_space(space::XS);
            // Global defence mode toggle (when any camera supports it)
            if state.cameras.iter().any(|c| {
                tiles
                    .capabilities(&c.id)
                    .map(|caps| caps.controls.defence_mode)
                    .unwrap_or(false)
            }) {
                ui.add_space(space::SM);
                divider(ui);
                ui.add_space(space::SM);
                // Show current mode and toggle
                if let Some(first_defence) = state.cameras.iter().find_map(|c| {
                    tiles
                        .capabilities(&c.id)
                        .filter(|caps| caps.controls.defence_mode)
                        .map(|_| c.id.clone())
                }) {
                    let current_mode = state
                        .cam_settings
                        .defence_mode(&first_defence)
                        .unwrap_or(camdeck_core::caps::DefenceMode::Off);
                    let mode_label = i18n::defence_mode_label(current_mode);
                    if theme::add_button(ui, theme::ButtonKind::Secondary, mode_label, true)
                        .clicked()
                    {
                        // Cycle through modes: off -> home -> away -> sleep -> off
                        let modes = camdeck_core::caps::DefenceMode::ALL;
                        let current_idx =
                            modes.iter().position(|&m| m == current_mode).unwrap_or(0);
                        let next_mode = modes[(current_idx + 1) % modes.len()];
                        msgs.push(Msg::CamSettings(CamSettingsMsg::Set(
                            first_defence,
                            CameraSettingKey::DefenceMode,
                            CameraSettingValue::DefenceMode(next_mode),
                        )));
                    }
                    // Tooltip shows full label
                    if ui.rect_contains_pointer(ui.max_rect()) {
                        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
                    }
                }
            }
            ui.add_space(space::XS);
            if icons::button(ui, Icon::Gear, i18n::settings(), true, false).clicked() {
                msgs.push(Msg::OpenSettings);
            }
            if icons::button(ui, Icon::Link, i18n::accounts_and_bridges(), true, false).clicked() {
                msgs.push(Msg::OpenBridges);
            }
            let bell_resp = icons::button(
                ui,
                Icon::Bell,
                i18n::t(crate::i18n::Key::NotificationsBellTooltip),
                true,
                state.notifications.open,
            );
            if bell_resp.clicked() {
                msgs.push(Msg::ToggleNotificationCenter);
            }
            if state.notifications.unread > 0 {
                let pal = theme::palette();
                let badge_rect = egui::Rect::from_center_size(
                    bell_resp.rect.right_top() + egui::vec2(-4.0, 4.0),
                    egui::vec2(14.0, 14.0),
                );
                ui.painter()
                    .circle_filled(badge_rect.center(), 7.0, pal.danger_fill);
                let count_str = if state.notifications.unread > 99 {
                    "99+".to_string()
                } else {
                    state.notifications.unread.to_string()
                };
                ui.painter().text(
                    badge_rect.center(),
                    Align2::CENTER_CENTER,
                    count_str,
                    egui::FontId::proportional(9.0),
                    pal.on_danger,
                );
            }
            divider(ui);
            if state.playback.is_some() {
                if icons::button(
                    ui,
                    Icon::Playback,
                    i18n::playback_back_to_live(),
                    true,
                    true,
                )
                .clicked()
                {
                    msgs.push(Msg::ClosePlayback);
                }
            } else if let Some(id) = ui_state
                .grid
                .selected
                .clone()
                .filter(|id| state.camera(id).is_some())
            {
                if icons::button(ui, Icon::Playback, i18n::playback(), true, false).clicked() {
                    let (day, day_start_unix) = playback::today_local();
                    msgs.push(Msg::OpenPlayback {
                        device: id,
                        day,
                        day_start_unix,
                    });
                }
            } else {
                icons::button(
                    ui,
                    Icon::Playback,
                    i18n::playback_select_tile(),
                    false,
                    false,
                );
            }
            match ui_state
                .grid
                .selected
                .as_ref()
                .filter(|id| state.camera(id).is_some())
            {
                Some(id) if state.playback.is_none() => {
                    msgs.extend(record::show(ui, state, id));
                    msgs.extend(snapshot::show(ui, state, id));
                }
                Some(id) => msgs.extend(snapshot::show(ui, state, id)),
                None => {
                    icons::button(ui, Icon::Record, i18n::record_select_tile(), false, false);
                    icons::button(ui, Icon::Camera, i18n::snapshot_select_tile(), false, false);
                }
            }
            if frameless {
                let right_start = ui.cursor().right();
                if right_start > left_end + space::XS {
                    let spacer = egui::Rect::from_min_max(
                        egui::pos2(left_end, bar_rect.top()),
                        egui::pos2(right_start, bar_rect.bottom()),
                    );
                    titlebar::drag_region(ui, spacer, egui::Id::unique("camdeck.titlebar.drag"));
                }
            }
        });
    });
    msgs
}

/// A group of icon buttons on a sunken track (the grid switch).
fn segment(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let p = theme::palette();
    egui::Frame::new()
        .fill(p.bg_input)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(radius::MD + 2)
        .inner_margin(egui::Margin::same(2))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(add);
        });
}

fn divider(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(9.0, 20.0), Sense::hover());
    ui.painter().vline(
        rect.center().x,
        rect.y_range(),
        Stroke::new(1.0, theme::palette().border),
    );
}

/// The page that shows `id`, if it is in the layout.
pub fn page_of(layout: &GridLayout, id: &DeviceId) -> Option<usize> {
    layout
        .pages
        .iter()
        .position(|p| p.iter().flatten().any(|d| d == id))
}

/// The page messages that move from `from` to `to`.
pub fn page_steps(from: usize, to: usize) -> Vec<Msg> {
    if to >= from {
        (from..to).map(|_| Msg::NextPage).collect()
    } else {
        (to..from).map(|_| Msg::PrevPage).collect()
    }
}

fn sidebar(
    ui: &mut egui::Ui,
    state: &AppState,
    hidden: &std::collections::HashSet<DeviceId>,
    selected: &mut Option<DeviceId>,
) -> Vec<Msg> {
    let p = theme::palette();
    let mut msgs = Vec::new();
    let cams: Vec<_> = state
        .cameras
        .iter()
        .filter(|c| !hidden.contains(&c.id))
        .collect();

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(i18n::cameras())
                .font(theme::font(text::CAPTION))
                .color(p.text_faint)
                .strong(),
        );
        ui.label(
            RichText::new(cams.len().to_string())
                .font(theme::font(text::CAPTION))
                .color(p.text_faint),
        );
    });
    ui.add_space(space::XS);

    let footer = 3.0 * (size::ICON_BUTTON + space::XS) + space::SM;
    egui::ScrollArea::vertical()
        .max_height((ui.available_height() - footer).max(0.0))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for cam in &cams {
                let page = page_of(&state.layout, &cam.id);
                let is_selected = match &state.playback {
                    Some(pb) => pb.device == cam.id,
                    None => selected.as_ref() == Some(&cam.id),
                };
                let row = camera_row(
                    ui,
                    &state.display_name(&cam.id),
                    tile::Source::of(&cam.provider),
                    tile::status_tone(state.tiles.get(&cam.id)).color_for(p),
                    is_selected,
                    page.is_some(),
                );
                if row.clicked() {
                    *selected = Some(cam.id.clone());
                    if let Some(pb) = &state.playback {
                        if pb.device != cam.id {
                            msgs.push(Msg::OpenPlayback {
                                device: cam.id.clone(),
                                day: pb.day,
                                day_start_unix: pb.day_start_unix,
                            });
                        }
                    } else if let Some(p) = page {
                        msgs.extend(page_steps(state.page, p));
                    }
                }
            }
        });

    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        ui.spacing_mut().item_spacing.y = space::XS;
        for (icon, label, msg) in [
            (Icon::Link, i18n::accounts_and_bridges(), Msg::OpenBridges),
            (Icon::Import, i18n::import_cameras(), Msg::OpenImport),
            (Icon::Plus, i18n::add_camera(), Msg::OpenAddCamera),
        ] {
            if side_action(ui, icon, label).clicked() {
                msgs.push(msg);
            }
        }
    });
    msgs
}

/// One camera in the sidebar: status dot, name, LAN/Cloud badge.
fn camera_row(
    ui: &mut egui::Ui,
    name: &str,
    source: tile::Source,
    dot: Color32,
    selected: bool,
    in_grid: bool,
) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 32.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, selected, name));
    let resp = if in_grid {
        resp
    } else {
        resp.on_hover_text(i18n::not_in_grid())
    };
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let pal = theme::palette();
    let p = ui.painter();
    let r = egui::CornerRadius::same(radius::MD);
    if selected {
        p.rect_filled(rect, r, pal.bg_active);
        p.rect_filled(
            egui::Rect::from_min_size(rect.min + egui::vec2(0.0, 7.0), egui::vec2(3.0, 18.0)),
            1,
            pal.accent,
        );
    } else if resp.hovered() {
        p.rect_filled(rect, r, pal.bg_hover);
    }
    if resp.has_focus() {
        p.rect_stroke(
            rect,
            r,
            Stroke::new(2.0, pal.accent),
            egui::StrokeKind::Inside,
        );
    }
    p.circle_filled(egui::pos2(rect.left() + 14.0, rect.center().y), 4.0, dot);

    let badge_text = p.layout_no_wrap(source.label().to_owned(), theme::font(10.5), pal.text_muted);
    let badge = egui::Rect::from_center_size(
        egui::pos2(
            rect.right() - 8.0 - (badge_text.size().x + 10.0) / 2.0,
            rect.center().y,
        ),
        badge_text.size() + egui::vec2(10.0, 4.0),
    );
    p.rect_stroke(
        badge,
        radius::SM,
        Stroke::new(1.0, pal.border_strong),
        egui::StrokeKind::Inside,
    );
    p.galley(
        badge.center() - badge_text.size() / 2.0,
        badge_text,
        pal.text_muted,
    );

    let name_left = rect.left() + 26.0;
    let mut job = egui::text::LayoutJob::single_section(
        name.to_owned(),
        egui::TextFormat::simple(
            theme::font(text::BODY),
            if in_grid { pal.text } else { pal.text_muted },
        ),
    );
    job.wrap =
        egui::text::TextWrapping::truncate_at_width((badge.left() - 8.0 - name_left).max(0.0));
    let galley = p.layout_job(job);
    p.galley(
        egui::pos2(name_left, rect.center().y - galley.size().y / 2.0),
        galley,
        pal.text,
    );
    resp
}

/// A full-width quiet action at the bottom of the sidebar.
fn side_action(ui: &mut egui::Ui, icon: Icon, label: &str) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, size::ICON_BUTTON), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if ui.is_rect_visible(rect) {
        let pal = theme::palette();
        let p = ui.painter();
        let r = egui::CornerRadius::same(radius::MD);
        if resp.hovered() {
            p.rect_filled(rect, r, pal.bg_hover);
        }
        if resp.has_focus() {
            p.rect_stroke(
                rect,
                r,
                Stroke::new(2.0, pal.accent),
                egui::StrokeKind::Inside,
            );
        }
        let fg = if resp.hovered() {
            pal.text
        } else {
            pal.text_muted
        };
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 16.0, rect.center().y),
            egui::vec2(15.0, 15.0),
        );
        icons::paint(p, icon_rect, icon, fg);
        p.text(
            egui::pos2(rect.left() + 32.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            theme::font(text::BODY),
            fg,
        );
    }
    resp
}

/// First run: no camera yet. Three ways in, the LAN one first.
fn empty_state(ui: &mut egui::Ui, row_width: &mut f32, sign_in: &str) -> Vec<Msg> {
    let pal = theme::palette();
    let mut msgs = Vec::new();
    let area = ui.available_rect_before_wrap();
    let card = egui::Rect::from_center_size(
        area.center(),
        egui::vec2(420.0_f32.min(area.width()), 260.0),
    );
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(card)
            .layout(Layout::top_down(Align::Center)),
        |ui| {
            let (icon_rect, _) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), Sense::hover());
            icons::paint(ui.painter(), icon_rect, Icon::Video, pal.text_faint);
            ui.add_space(space::MD);
            ui.label(
                RichText::new(i18n::empty_title())
                    .font(theme::font(text::HEADING))
                    .color(pal.text)
                    .strong(),
            );
            ui.add_space(space::XS);
            ui.add(
                egui::Label::new(
                    RichText::new(i18n::empty_detail())
                        .font(theme::font(text::BODY))
                        .color(pal.text_muted),
                )
                .halign(Align::Center)
                .wrap(),
            );
            ui.add_space(space::LG);
            ui.horizontal(|ui| {
                // Centre the row: measure once, pad the left.
                ui.add_space(((ui.available_width() - *row_width) / 2.0).max(0.0));
                let start = ui.cursor().left();
                if theme::add_button(ui, theme::ButtonKind::Primary, i18n::add_camera(), true)
                    .clicked()
                {
                    msgs.push(Msg::OpenAddCamera);
                }
                if theme::add_button(
                    ui,
                    theme::ButtonKind::Secondary,
                    i18n::import_cameras(),
                    true,
                )
                .clicked()
                {
                    msgs.push(Msg::OpenImport);
                }
                if theme::add_button(ui, theme::ButtonKind::Secondary, sign_in, true).clicked() {
                    msgs.push(Msg::OpenBridges);
                }
                *row_width = ui.min_rect().right() - start;
            });
        },
    );
    msgs
}

/// Banners as toasts, newest at the bottom, in the bottom-right corner.
fn toasts(ctx: &egui::Context, state: &AppState) -> Vec<Msg> {
    let mut msgs = Vec::new();
    if state.banners.is_empty() {
        return msgs;
    }
    let pal = theme::palette();
    egui::Area::new(egui::Id::unique("camdeck.toasts"))
        .anchor(Align2::RIGHT_BOTTOM, egui::vec2(-space::LG, -space::LG))
        .order(egui::Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            ui.set_max_width(380.0);
            ui.spacing_mut().item_spacing.y = space::SM;
            for (i, b) in state.banners.iter().enumerate() {
                let (bg, edge) = toast_colors(b.kind);
                egui::Frame::new()
                    .fill(bg)
                    .stroke(Stroke::new(1.0, edge))
                    .corner_radius(radius::LG)
                    .inner_margin(egui::Margin::symmetric(space::MD as i8, space::SM as i8))
                    .show(ui, |ui| {
                        ui.set_width(356.0);
                        ui.horizontal(|ui| {
                            let (dot, _) =
                                ui.allocate_exact_size(egui::vec2(8.0, 16.0), Sense::hover());
                            ui.painter().circle_filled(dot.center(), 4.0, edge);
                            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                let close = ui.add(
                                    egui::Button::new(
                                        RichText::new(i18n::dismiss()).color(pal.text),
                                    )
                                    .small(),
                                );
                                theme::paint_focus_ring(ui, &close, radius::MD);
                                if close.clicked() {
                                    msgs.push(Msg::DismissBanner(i));
                                }
                                ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                                    ui.add(
                                        egui::Label::new(RichText::new(&b.text).color(pal.text))
                                            .wrap(),
                                    );
                                });
                            });
                        });
                    });
            }
        });
    msgs
}

fn toast_colors(kind: BannerKind) -> (Color32, Color32) {
    let p = theme::palette();
    match kind {
        BannerKind::Info => (p.info_bg, p.info),
        BannerKind::Warning => (p.warning_bg, p.warning),
        BannerKind::Error => (p.danger_bg, p.danger),
    }
}

/// Moves the typed verification code into a message, clearing `buf` immediately.
fn submit_verify_code(id: &DeviceId, buf: &mut String) -> Option<Msg> {
    let typed = std::mem::take(buf);
    let trimmed = typed.trim();
    (!trimmed.is_empty())
        .then(|| Msg::SubmitVerificationCode(id.clone(), SecretString::from(trimmed.to_owned())))
}

fn verify_code_body(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    mem: &mut VerifyCodeState,
) -> (bool, bool) {
    let pal = theme::palette();
    let popup_was_open = egui::Popup::is_any_open(ui.ctx());
    let cam_name = state.display_name(id);

    ui.set_max_width(340.0);
    ui.label(
        RichText::new(cam_name)
            .font(theme::font(text::BODY))
            .color(pal.text)
            .strong(),
    );
    ui.add_space(space::XS);
    ui.add(
        egui::Label::new(
            RichText::new(i18n::verify_code_detail())
                .font(theme::font(text::BODY))
                .color(pal.text_muted),
        )
        .wrap(),
    )
    .on_hover_text(i18n::verify_code_tooltip());
    ui.add_space(space::MD);
    let edit = ui
        .add(
            egui::TextEdit::singleline(&mut mem.buf)
                .password(true)
                .hint_text(i18n::verify_code_hint())
                .desired_width(f32::INFINITY),
        )
        .on_hover_text(i18n::verify_code_tooltip());
    theme::focus_if(ui, &edit, std::mem::take(&mut mem.focus_first));
    let field_enter = theme::text_edit_enter(ui, &edit);
    (field_enter, popup_was_open)
}

fn verify_code_footer(
    ui: &mut egui::Ui,
    id: &DeviceId,
    mem: &mut VerifyCodeState,
    field_enter: bool,
    popup_was_open: bool,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let can_submit = !mem.buf.trim().is_empty();
    let actions = [
        theme::DialogAction::ghost(i18n::cancel()),
        theme::DialogAction::primary(i18n::verify_code_submit()).enabled(can_submit),
    ];
    let clicked = theme::dialog_actions(ui, &actions);
    let enter = theme::dialog_enter(ui, field_enter, popup_was_open);
    if clicked == Some(0) {
        mem.clear();
        msgs.push(Msg::CloseDialog);
    } else if clicked == Some(1) || (enter && can_submit) {
        if let Some(msg) = submit_verify_code(id, &mut mem.buf) {
            msgs.push(msg);
        }
        mem.clear();
    }
    msgs
}

#[cfg(test)]
fn verify_code_dialog(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    mem: &mut VerifyCodeState,
) -> Vec<Msg> {
    modal::show_inline(
        ui,
        "camdeck.verify_code.inline",
        mem,
        |ui, mem| verify_code_body(ui, state, id, mem),
        |ui, mem, (field_enter, popup_was_open)| {
            verify_code_footer(ui, id, mem, field_enter, popup_was_open)
        },
    )
}

fn preset_name_body(
    ui: &mut egui::Ui,
    state: &AppState,
    device: &DeviceId,
    hint: &str,
    mem: &mut PresetNameState,
) -> (bool, bool) {
    let pal = theme::palette();
    let popup_was_open = egui::Popup::is_any_open(ui.ctx());
    let cam_name = state.display_name(device);
    ui.label(
        RichText::new(cam_name)
            .font(theme::font(text::BODY))
            .color(pal.text)
            .strong(),
    );
    ui.add_space(space::SM);
    let edit = ui.add(
        egui::TextEdit::singleline(&mut mem.buf)
            .hint_text(hint)
            .desired_width(f32::INFINITY),
    );
    theme::focus_if(ui, &edit, std::mem::take(&mut mem.focus_first));
    let field_enter = theme::text_edit_enter(ui, &edit);
    (field_enter, popup_was_open)
}

fn preset_name_footer(
    ui: &mut egui::Ui,
    mem: &mut PresetNameState,
    field_enter: bool,
    popup_was_open: bool,
    on_submit: impl FnOnce(String) -> Msg,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let actions = [
        theme::DialogAction::ghost(i18n::cancel()),
        theme::DialogAction::primary(i18n::t(Key::Save)),
    ];
    let clicked = theme::dialog_actions(ui, &actions);
    let enter = theme::dialog_enter(ui, field_enter, popup_was_open);
    if clicked == Some(0) {
        mem.clear();
        msgs.push(Msg::CloseDialog);
    } else if clicked == Some(1) || enter {
        let name = std::mem::take(&mut mem.buf);
        mem.clear();
        msgs.push(on_submit(name));
    }
    msgs
}

fn dialog(
    ctx: &egui::Context,
    state: &AppState,
    tiles: &dyn TileSource,
    dialogs: &DialogContext<'_>,
    dialogs_state: &mut DialogsState,
    popups: &mut modal::PopupManager,
) -> Vec<Msg> {
    dialogs_state.sync_open(state.dialogs.open.as_ref());
    let mut msgs = Vec::new();
    let Some(which) = state.dialogs.open.clone() else {
        return msgs;
    };
    let spec = match &which {
        Dialog::Settings => ModalSpec::new(
            egui::Id::unique(("camdeck.dialog", "settings")),
            "settings",
            i18n::settings(),
        )
        .widths(540.0, 720.0)
        .default_size(720.0, 540.0)
        .min_size(540.0, 400.0)
        .resizable(true)
        .body_padding(false),
        Dialog::About => ModalSpec::new(
            egui::Id::unique(("camdeck.dialog", "about")),
            "about",
            i18n::t(Key::AboutTitle),
        )
        .widths(380.0, 520.0)
        .default_size(460.0, 520.0)
        .min_size(380.0, 360.0)
        .resizable(true),
        Dialog::AddCamera => ModalSpec::new(
            egui::Id::unique(("camdeck.dialog", "add_camera")),
            "add_camera",
            i18n::add_camera(),
        )
        .widths(440.0, 560.0)
        .default_size(560.0, 560.0)
        .min_size(440.0, 380.0)
        .resizable(true),
        Dialog::Import => ModalSpec::new(
            egui::Id::unique(("camdeck.dialog", "import")),
            "import",
            i18n::import_dialog_title(),
        )
        .widths(440.0, 620.0)
        .default_size(580.0, 500.0)
        .min_size(440.0, 360.0)
        .resizable(true),
        Dialog::Bridges => ModalSpec::new(
            egui::Id::unique(("camdeck.dialog", "bridges")),
            "bridges",
            i18n::accounts_and_bridges(),
        )
        .widths(420.0, 580.0)
        .default_size(560.0, 520.0)
        .min_size(420.0, 360.0)
        .resizable(true),
        Dialog::VerifyCode(_) => ModalSpec::new(
            egui::Id::unique(("camdeck.dialog", "verify_code")),
            "verify_code",
            i18n::verify_code_title(),
        )
        .widths(340.0, 420.0)
        .default_size(400.0, 240.0)
        .min_size(340.0, 210.0)
        .resizable(false),
        Dialog::SavePreset { .. } => ModalSpec::new(
            egui::Id::unique(("camdeck.dialog", "save_preset")),
            "save_preset",
            i18n::t(Key::PtzPresetSaveTitle),
        )
        .widths(320.0, 400.0)
        .default_size(380.0, 200.0)
        .min_size(320.0, 180.0)
        .resizable(false),
        Dialog::RenamePreset { .. } => ModalSpec::new(
            egui::Id::unique(("camdeck.dialog", "rename_preset")),
            "rename_preset",
            i18n::t(Key::PtzPresetRenameTitle),
        )
        .widths(320.0, 400.0)
        .default_size(380.0, 200.0)
        .min_size(320.0, 180.0)
        .resizable(false),
        Dialog::PresetSchedule(_) => ModalSpec::new(
            egui::Id::unique(("camdeck.dialog", "preset_schedule")),
            "preset_schedule",
            i18n::t(Key::PresetScheduleTitle),
        )
        .widths(420.0, 560.0)
        .default_size(500.0, 440.0)
        .min_size(400.0, 320.0)
        .resizable(true),
    };

    let closed = match &which {
        Dialog::Settings => {
            let out = modal::show_window(
                ctx,
                popups,
                spec,
                &mut dialogs_state.settings,
                |ui, mem| settings::show_body(ui, state, dialogs, mem),
                |ui, _mem, mut body_msgs| {
                    body_msgs.extend(settings::show_footer(ui));
                    body_msgs
                },
            );
            if let Some(m) = out.value {
                msgs.extend(m);
            }
            out.closed
        }
        Dialog::About => {
            let (m, closed) = about::show(ctx, popups, spec, state, &mut dialogs_state.about);
            msgs.extend(m);
            closed
        }
        Dialog::AddCamera => {
            let out = modal::show_window(
                ctx,
                popups,
                spec,
                &mut dialogs_state.add_camera,
                |ui, mem| add_camera::show_body(ui, state, dialogs, mem),
                |ui, mem, body| add_camera::show_footer(ui, state, dialogs, mem, body),
            );
            if let Some(m) = out.value {
                msgs.extend(m);
            }
            out.closed
        }
        Dialog::Import => {
            let out = modal::show_window(
                ctx,
                popups,
                spec,
                &mut dialogs_state.import,
                |ui, mem| import::show_body(ui, state, dialogs, mem),
                |ui, mem, body| import::show_footer(ui, dialogs, mem, body),
            );
            if let Some(m) = out.value {
                msgs.extend(m);
            }
            out.closed
        }
        Dialog::Bridges => {
            let cloud = tiles.cloud();
            let out = modal::show_window(
                ctx,
                popups,
                spec,
                &mut dialogs_state.bridges,
                |ui, mem| bridges::show_body(ui, state, dialogs, &cloud, mem),
                |ui, _mem, mut body_msgs| {
                    body_msgs.extend(bridges::show_footer(ui));
                    body_msgs
                },
            );
            if let Some(m) = out.value {
                msgs.extend(m);
            }
            out.closed
        }
        Dialog::VerifyCode(id) => {
            let out = modal::show_window(
                ctx,
                popups,
                spec,
                &mut dialogs_state.verify_code,
                |ui, mem| verify_code_body(ui, state, id, mem),
                |ui, mem, (field_enter, popup_was_open)| {
                    verify_code_footer(ui, id, mem, field_enter, popup_was_open)
                },
            );
            if let Some(m) = out.value {
                msgs.extend(m);
            }
            out.closed
        }
        Dialog::SavePreset {
            device,
            default_index,
        } => {
            let hint = i18n::ptz_preset_numbered(*default_index);
            let out = modal::show_window(
                ctx,
                popups,
                spec,
                &mut dialogs_state.preset_name,
                |ui, mem| preset_name_body(ui, state, device, &hint, mem),
                |ui, mem, (field_enter, popup_was_open)| {
                    preset_name_footer(ui, mem, field_enter, popup_was_open, |name| {
                        Msg::SavePreset {
                            device: device.clone(),
                            name: Some(name),
                        }
                    })
                },
            );
            if let Some(m) = out.value {
                msgs.extend(m);
            }
            out.closed
        }
        Dialog::RenamePreset { device, preset, .. } => {
            let hint = i18n::t(Key::PtzPresetNameHint);
            let out = modal::show_window(
                ctx,
                popups,
                spec,
                &mut dialogs_state.preset_name,
                |ui, mem| preset_name_body(ui, state, device, hint, mem),
                |ui, mem, (field_enter, popup_was_open)| {
                    preset_name_footer(ui, mem, field_enter, popup_was_open, |name| {
                        Msg::RenamePreset {
                            device: device.clone(),
                            preset: preset.clone(),
                            name,
                        }
                    })
                },
            );
            if let Some(m) = out.value {
                msgs.extend(m);
            }
            out.closed
        }
        Dialog::PresetSchedule(device) => {
            if dialogs_state.preset_schedule.device.as_ref() != Some(device) {
                dialogs_state
                    .preset_schedule
                    .load(device.clone(), &state.preset_schedule_for(device));
            }
            let out = modal::show_window(
                ctx,
                popups,
                spec,
                &mut dialogs_state.preset_schedule,
                |ui, mem| preset_schedule::show_body(ui, state, device, mem),
                |ui, mem, ()| preset_schedule::show_footer(ui, device, mem),
            );
            if let Some(m) = out.value {
                msgs.extend(m);
            }
            out.closed
        }
    };
    if closed {
        if matches!(which, Dialog::VerifyCode(_)) {
            dialogs_state.verify_code.clear();
        }
        msgs.push(Msg::CloseDialog);
    }
    msgs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_steps_walk_to_the_target() {
        assert!(page_steps(1, 1).is_empty());
        let fwd = page_steps(0, 2);
        assert_eq!(fwd.len(), 2);
        assert!(fwd.iter().all(|m| matches!(m, Msg::NextPage)));
        let back = page_steps(3, 1);
        assert_eq!(back.len(), 2);
        assert!(back.iter().all(|m| matches!(m, Msg::PrevPage)));
    }

    #[test]
    fn page_of_finds_the_camera() {
        let a = DeviceId::lan("a");
        let b = DeviceId::lan("b");
        let layout = GridLayout {
            pages: vec![vec![None, Some(a.clone())], vec![Some(b.clone()), None]],
            ..GridLayout::default()
        };
        assert_eq!(page_of(&layout, &a), Some(0));
        assert_eq!(page_of(&layout, &b), Some(1));
        assert_eq!(page_of(&layout, &DeviceId::lan("c")), None);
    }

    #[test]
    fn toasts_use_the_status_palette() {
        theme::set_mode(theme::ThemeMode::Dark);
        assert_eq!(toast_colors(BannerKind::Error).1, theme::DARK.danger);
        assert_eq!(toast_colors(BannerKind::Warning).1, theme::DARK.warning);
        assert_eq!(toast_colors(BannerKind::Info).1, theme::DARK.info);

        theme::set_mode(theme::ThemeMode::Light);
        assert_eq!(toast_colors(BannerKind::Error).1, theme::LIGHT.danger);
        assert_eq!(toast_colors(BannerKind::Warning).1, theme::LIGHT.warning);
        assert_eq!(toast_colors(BannerKind::Info).1, theme::LIGHT.info);
        theme::set_mode(theme::ThemeMode::Dark);
    }

    #[test]
    fn submit_verify_code_trims_and_clears_buffer() {
        use secrecy::ExposeSecret;
        let id = DeviceId::bridge("ezviz", "CAM1");
        let mut buf = "  ABCDEF  ".to_owned();
        let msg = submit_verify_code(&id, &mut buf);
        assert!(buf.is_empty());
        assert!(matches!(
            msg,
            Some(Msg::SubmitVerificationCode(d, s)) if d == id && s.expose_secret() == "ABCDEF"
        ));
        let mut blank = "   ".to_owned();
        assert!(submit_verify_code(&id, &mut blank).is_none());
        assert!(blank.is_empty());
    }

    #[test]
    fn verify_code_state_redacts_debug_and_clears_on_dialog_close() {
        let mut dialogs = DialogsState::default();
        let id = DeviceId::bridge("ezviz", "CAM1");
        dialogs.sync_open(Some(&Dialog::VerifyCode(id.clone())));
        dialogs.verify_code.buf = "FAKE-VERIFY-CODE".into();
        assert!(!format!("{:?}", dialogs.verify_code).contains("FAKE-VERIFY-CODE"));

        dialogs.sync_open(Some(&Dialog::VerifyCode(id)));
        assert_eq!(dialogs.verify_code.buf, "FAKE-VERIFY-CODE");

        dialogs.sync_open(None);
        assert!(dialogs.verify_code.buf.is_empty());
    }

    #[test]
    fn ui_state_defaults_keep_sidebar_open() {
        let st = UiState::default();
        assert!(st.sidebar_open);
        assert!(!st.was_playback);
        assert!(st.grid.selected.is_none());
        assert_eq!(st.ptz.speed, ptz::PtzSpeed::Medium);
    }

    #[test]
    fn dialogs_render_headless_with_explicit_context_and_typed_state() {
        use camdeck_config::model::Config;
        use camdeck_core::secret::InMemorySecretStore;

        let tokio = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let state = AppState::new(&data_dir, &Config::default(), GridLayout::default());
        let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
        let states: bridges::StateLookup = Arc::new(|_| None);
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
        let mut dialogs_state = DialogsState::default();
        let egui_ctx = egui::Context::default();
        let id = DeviceId::bridge("ezviz", "CAM1");
        let cloud = bridges::CloudSnapshot::default();

        let mut out = egui_ctx.run_ui(egui::RawInput::default(), |ui| {
            let _ = settings::show(ui, &state, &dialogs_ctx, &mut dialogs_state.settings);
            let _ = add_camera::show(ui, &state, &dialogs_ctx, &mut dialogs_state.add_camera);
            let _ = bridges::show(ui, &state, &dialogs_ctx, &cloud, &mut dialogs_state.bridges);
            let _ = import::show(ui, &state, &dialogs_ctx, &mut dialogs_state.import);
            let _ = verify_code_dialog(ui, &state, &id, &mut dialogs_state.verify_code);
        });
        out.textures_delta.clear();
        dialogs_state.sync_open(Some(&Dialog::Settings));
        dialogs_state.sync_open(Some(&Dialog::AddCamera));
        dialogs_state.sync_open(Some(&Dialog::Bridges));
        dialogs_state.sync_open(Some(&Dialog::Import));
        dialogs_state.sync_open(None);
    }

    #[test]
    fn tile_bar_x_removes_the_camera_from_its_slot() {
        use camdeck_config::model::Config;

        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let state = AppState::new(&data_dir, &Config::default(), GridLayout::default());
        let id = DeviceId::lan("cam-1");
        let tile = grid::OverlayCtx {
            rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0)),
            slot: 2,
            hovered: true,
            selected: false,
            keyboard: false,
            video_rect: None,
            zoom: zoom::TileZoom::default(),
            video_click: None,
        };
        // The X is the rightmost button of the bar.
        let x = egui::pos2(
            tile.rect.right() - space::XS - TILE_ACTION / 2.0,
            tile.rect.top() + size::TILE_BAR_H / 2.0,
        );
        let ctx = egui::Context::default();
        theme::install(&ctx);
        // egui hit-tests against the previous frame's widgets, so lay the bar out first.
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let _ = tile_actions(
                ui,
                &state,
                &id,
                &tile,
                &audio::MoreMenu::audio(audio::TileAudio::Ready),
                false,
                true,
            );
        });
        let mut got = Vec::new();
        for pressed in [true, false] {
            theme::run_headless(&ctx, grid::tests::click_frame(x, pressed), |ui| {
                let (msgs, _, mic) = tile_actions(
                    ui,
                    &state,
                    &id,
                    &tile,
                    &audio::MoreMenu::audio(audio::TileAudio::Ready),
                    false,
                    true,
                );
                assert!(!mic, "the X is not the mic");
                got.extend(msgs);
            });
        }
        assert!(
            matches!(
                got.as_slice(),
                [Msg::AssignTile {
                    page: 0,
                    slot: 2,
                    device: None
                }]
            ),
            "got {got:?}"
        );
    }

    #[test]
    fn verify_code_dialog_focuses_field_on_open_and_submits_on_enter() {
        use camdeck_config::model::Config;
        use secrecy::ExposeSecret;

        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let state = AppState::new(&data_dir, &Config::default(), GridLayout::default());
        let id = DeviceId::bridge("ezviz", "CAM1");
        let mut dialogs_state = DialogsState::default();
        dialogs_state.sync_open(Some(&Dialog::VerifyCode(id.clone())));
        dialogs_state.verify_code.buf = "FAKE12".into();

        let ctx = egui::Context::default();
        theme::install(&ctx);

        // Frame 1: dialog requests focus on the code field.
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let msgs = verify_code_dialog(ui, &state, &id, &mut dialogs_state.verify_code);
            assert!(msgs.is_empty());
        });
        // Frame 2: focus takes effect on the code TextEdit.
        let mut focused_after_open = false;
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let _ = verify_code_dialog(ui, &state, &id, &mut dialogs_state.verify_code);
            focused_after_open = ui.memory(|m| m.focused().is_some());
        });
        assert!(focused_after_open, "first field should gain focus on open");

        // Frame 3: pressing Enter submits the verification code.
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
            sent = verify_code_dialog(ui, &state, &id, &mut dialogs_state.verify_code);
        });
        assert!(matches!(
            sent.as_slice(),
            [Msg::SubmitVerificationCode(d, s)] if d == &id && s.expose_secret() == "FAKE12"
        ));
        assert!(dialogs_state.verify_code.buf.is_empty());
    }

    #[test]
    fn dialog_escape_closes_dialog_and_keeps_typed_data_unless_popup_open() {
        use camdeck_config::model::Config;
        use camdeck_core::secret::InMemorySecretStore;

        struct EmptyTiles;
        impl TileSource for EmptyTiles {
            fn view(&self, _id: &DeviceId) -> Option<TileView> {
                None
            }
            fn take_frame(&self, _id: &DeviceId) -> Option<DecodedFrame> {
                None
            }
            fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
            fn set_target(&self, _id: &DeviceId, _size: TileSize) {}
            fn capabilities(&self, _id: &DeviceId) -> Option<Capabilities> {
                None
            }
        }

        let tokio = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let mut state = AppState::new(&data_dir, &Config::default(), GridLayout::default());
        state.dialogs.open = Some(Dialog::AddCamera);
        let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
        let states: bridges::StateLookup = Arc::new(|_| None);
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
        let mut dialogs_state = DialogsState::default();
        let mut popups = modal::PopupManager::default();
        let ctx = egui::Context::default();
        theme::install(&ctx);

        // Open dialog and type into AddCamera form.
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let _ = dialog(
                ui.ctx(),
                &state,
                &EmptyTiles,
                &dialogs_ctx,
                &mut dialogs_state,
                &mut popups,
            );
        });
        dialogs_state
            .add_camera
            .set_typed_name_for_test("Cổng trước");

        // When a popup is open, Escape must NOT close the dialog.
        let popup_id = egui::Id::unique("test.inner.popup");
        egui::Popup::open_id(&ctx, popup_id);
        let esc_input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        let mut msgs_with_popup = Vec::new();
        theme::run_headless(&ctx, esc_input.clone(), |ui| {
            msgs_with_popup = dialog(
                ui.ctx(),
                &state,
                &EmptyTiles,
                &dialogs_ctx,
                &mut dialogs_state,
                &mut popups,
            );
        });
        assert!(
            msgs_with_popup.is_empty(),
            "Esc with open popup should not close the dialog"
        );
        egui::Popup::close_id(&ctx, popup_id);

        // With no popup open, Escape closes the dialog and keeps typed data.
        let mut msgs = Vec::new();
        theme::run_headless(&ctx, esc_input, |ui| {
            msgs = dialog(
                ui.ctx(),
                &state,
                &EmptyTiles,
                &dialogs_ctx,
                &mut dialogs_state,
                &mut popups,
            );
        });
        assert!(matches!(msgs.as_slice(), [Msg::CloseDialog]));
        dialogs_state.sync_open(None);
        assert_eq!(
            dialogs_state.add_camera.typed_name_for_test(),
            "Cổng trước",
            "Esc close must preserve typed data"
        );
    }

    #[test]
    fn tile_more_menu_stays_open_when_unhovered_until_esc_or_outside_click() {
        use camdeck_config::model::Config;

        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let state = AppState::new(&data_dir, &Config::default(), GridLayout::default());
        let id = DeviceId::lan("cam-1");
        let tile_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
        let hovered_tile = grid::OverlayCtx {
            rect: tile_rect,
            slot: 0,
            hovered: true,
            selected: false,
            keyboard: false,
            video_rect: None,
            zoom: zoom::TileZoom::default(),
            video_click: None,
        };
        let unhovered_tile = grid::OverlayCtx {
            hovered: false,
            ..hovered_tile
        };
        let mut tile_menus: HashSet<DeviceId> = HashSet::new();
        let ctx = egui::Context::default();
        theme::install(&ctx);

        // Button order RTL: Close(0), Fullscreen(1), Snapshot(2), Record(3), Playback(4), Speaker(5), More(6).
        let step = TILE_ACTION + 2.0;
        let more_pos = egui::pos2(
            tile_rect.right() - space::XS - TILE_ACTION / 2.0 - 6.0 * step,
            tile_rect.top() + size::TILE_BAR_H / 2.0,
        );

        let run_bar = |ctx: &egui::Context,
                       input: egui::RawInput,
                       tile: &grid::OverlayCtx,
                       menus: &mut HashSet<DeviceId>| {
            let mut rendered_bar = false;
            theme::run_headless(ctx, input, |ui| {
                let was_open = menus.contains(&id);
                if tile.hovered || was_open {
                    rendered_bar = true;
                    let (_, still_open, _) = tile_actions(
                        ui,
                        &state,
                        &id,
                        tile,
                        &audio::MoreMenu::audio(audio::TileAudio::Ready),
                        was_open,
                        false,
                    );
                    if still_open {
                        menus.insert(id.clone());
                    } else {
                        menus.remove(&id);
                    }
                }
            });
            rendered_bar
        };

        // Frame 1: lay out hovered hover bar; menu starts closed.
        assert!(run_bar(
            &ctx,
            egui::RawInput::default(),
            &hovered_tile,
            &mut tile_menus
        ));
        assert!(!tile_menus.contains(&id));

        // Frame 2 + 3: click the More button to open the popup.
        for pressed in [true, false] {
            run_bar(
                &ctx,
                grid::tests::click_frame(more_pos, pressed),
                &hovered_tile,
                &mut tile_menus,
            );
        }
        assert!(
            tile_menus.contains(&id),
            "clicking More must mark its menu open"
        );

        // Frame 4: pointer moves off the tile (hovered = false). Hover bar and popup stay open!
        assert!(
            run_bar(
                &ctx,
                egui::RawInput::default(),
                &unhovered_tile,
                &mut tile_menus
            ),
            "hover bar must remain visible while More menu is open"
        );
        assert!(
            tile_menus.contains(&id),
            "More menu must stay open when pointer leaves tile"
        );

        // Frame 5: pressing Escape closes the menu, and next unhovered frame hides the bar.
        let esc = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        run_bar(&ctx, esc, &unhovered_tile, &mut tile_menus);
        assert!(!tile_menus.contains(&id), "Esc must close the More menu");
        assert!(
            !run_bar(
                &ctx,
                egui::RawInput::default(),
                &unhovered_tile,
                &mut tile_menus
            ),
            "hover bar hides once menu closes and pointer is outside tile"
        );

        // Re-open, then click outside the popup -> menu closes.
        run_bar(
            &ctx,
            egui::RawInput::default(),
            &hovered_tile,
            &mut tile_menus,
        );
        for pressed in [true, false] {
            run_bar(
                &ctx,
                grid::tests::click_frame(more_pos, pressed),
                &hovered_tile,
                &mut tile_menus,
            );
        }
        assert!(tile_menus.contains(&id));
        let outside = egui::pos2(750.0, 550.0);
        for pressed in [true, false] {
            run_bar(
                &ctx,
                grid::tests::click_frame(outside, pressed),
                &unhovered_tile,
                &mut tile_menus,
            );
        }
        assert!(
            !tile_menus.contains(&id),
            "clicking outside must close the More menu"
        );
    }

    #[test]
    fn more_menu_offers_preset_schedule_only_with_ptz_presets_capability() {
        use camdeck_core::caps::PtzCaps;

        struct CapsTile(Option<Capabilities>);
        impl TileSource for CapsTile {
            fn view(&self, _id: &DeviceId) -> Option<TileView> {
                None
            }
            fn take_frame(&self, _id: &DeviceId) -> Option<DecodedFrame> {
                None
            }
            fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
            fn set_target(&self, _id: &DeviceId, _size: TileSize) {}
            fn capabilities(&self, _id: &DeviceId) -> Option<Capabilities> {
                self.0.clone()
            }
        }

        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let st = AppState::new(
            &dir,
            &camdeck_config::model::Config::default(),
            GridLayout::default(),
        );
        let id = DeviceId::lan("cam1");

        // Unprobed / no PTZ: hidden.
        assert!(!more_menu(&st, &CapsTile(None), &id).preset_schedule);
        assert!(!more_menu(&st, &CapsTile(Some(Capabilities::default())), &id).preset_schedule);

        // Continuous PTZ without presets: hidden.
        let ptz_no_presets = Capabilities {
            ptz: Some(PtzCaps {
                continuous: true,
                presets: false,
                ..PtzCaps::default()
            }),
            ..Capabilities::default()
        };
        assert!(!more_menu(&st, &CapsTile(Some(ptz_no_presets)), &id).preset_schedule);

        // PTZ with presets: offered.
        let ptz_with_presets = Capabilities {
            ptz: Some(PtzCaps {
                continuous: true,
                presets: true,
                ..PtzCaps::default()
            }),
            ..Capabilities::default()
        };
        assert!(more_menu(&st, &CapsTile(Some(ptz_with_presets)), &id).preset_schedule);
    }
}
