//! egui UI: `ui::draw` and the screens.
//!
//! Hearth shell (ADR-0033): a title bar on top, a 64 px rail and a 260 px camera list on the
//! left, the grid with its header in the centre, toasts bottom-centre and dialogs centred.

pub mod about;
pub mod add_camera;
pub mod area_settings;
pub mod audio;
pub mod bridges;
pub mod clip_export;
pub(crate) mod confirm;
pub mod copy_button;
pub mod detect_overlay;
pub mod detection_area;
pub mod device_sheet;
pub mod folder_picker;
pub mod fullscreen;
mod google_button;
pub mod grid;
pub mod icons;
pub mod import;
pub mod live_quality;
pub mod map2d;
pub mod mcp_confirm_row;
pub mod mcp_confirmation;
pub mod mcp_connect;
pub mod menu;
pub mod modal;
pub mod notifications;
pub mod pad;
pub mod pad_settings;
pub mod pins;
pub mod playback;
pub mod playback_header;
pub mod preset_schedule;
pub mod ptz;
pub mod quick;
pub mod record;
pub mod settings;
pub mod sharp_chip;
pub mod shell;
pub mod shortcut_settings;
pub mod side_bridges;
pub mod side_cards;
pub mod snapshot;
pub mod sync_settings;
pub mod talk;
pub mod theme;
pub mod tile;
pub mod titlebar;
pub mod toast;
pub mod toast_action;
pub mod update_dialog;
pub mod zoom;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Align, Layout, RichText, Sense, Stroke};

use camdeck_bridge::host::LoginStep;
use camdeck_config::model::{Grid, Layout as GridLayout};
use camdeck_config::paths::DataDir;
use camdeck_core::caps::Capabilities;
use camdeck_core::frame::{DecodedFrame, TileSize};
use camdeck_core::ids::DeviceId;
use camdeck_core::secret::{SecretStore, SecretString};
use camdeck_core::traits::Discovery;
use camdeck_media::path::TileView;

use crate::i18n::{self, Key};
use crate::snap_layouts;
use crate::state::{AppState, BannerKind, Dialog, Msg};
use icons::Icon;
use modal::ModalSpec;
use theme::{size, space, text};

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

/// The camera group dialog: which camera it was loaded for and the typed group name.
#[derive(Default, Debug)]
pub struct CameraGroupState {
    device: Option<DeviceId>,
    pub buf: String,
    focus_first: bool,
}

impl CameraGroupState {
    /// Fills the field with the camera's current group the first time the dialog shows it.
    pub fn load(&mut self, device: &DeviceId, current: Option<&str>) {
        if self.device.as_ref() == Some(device) {
            return;
        }
        self.device = Some(device.clone());
        self.buf = current.unwrap_or_default().to_owned();
        self.focus_first = true;
    }

    pub fn clear(&mut self) {
        self.device = None;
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
    pub update: update_dialog::UpdateDialogState,
    pub add_camera: add_camera::AddCameraState,
    pub bridges: bridges::BridgesState,
    pub import: import::ImportState,
    pub verify_code: VerifyCodeState,
    pub preset_name: PresetNameState,
    pub camera_group: CameraGroupState,
    pub preset_schedule: crate::preset_schedule::ScheduleEditorState,
}

impl DialogsState {
    /// Syncs dialog-local state with the currently open dialog. Does nothing while the open
    /// dialog is unchanged.
    ///
    /// On a change, the dialog that was open is left first: the verification code, preset
    /// schedule and camera group editors clear their state, every other dialog keeps what was
    /// typed. Then the new dialog is set up: the preset schedule and camera group editors start
    /// from a clean state, the save preset dialog starts empty and the rename dialog from the
    /// current name (both focus their field), and the others ask for focus on their first field.
    pub fn sync_open(&mut self, current: Option<&Dialog>) {
        if self.last_open.as_ref() == current {
            return;
        }
        match self.last_open.take() {
            Some(Dialog::VerifyCode(_)) => self.verify_code.clear(),
            Some(Dialog::PresetSchedule(_)) => self.preset_schedule.clear(),
            Some(Dialog::CameraGroup(_)) => self.camera_group.clear(),
            _ => {}
        }
        if let Some(d) = current {
            match d {
                Dialog::Settings => self.settings.request_focus(),
                Dialog::About => self.about.request_focus(),
                Dialog::Update => self.update.request_focus(),
                Dialog::AddCamera => self.add_camera.request_focus(),
                Dialog::Bridges => self.bridges.request_focus(),
                Dialog::Import => self.import.request_focus(),
                Dialog::VerifyCode(_) => self.verify_code.request_focus(),
                Dialog::SavePreset { .. } => self.preset_name.reset(""),
                Dialog::RenamePreset { initial, .. } => self.preset_name.reset(initial),
                Dialog::PresetSchedule(_) => self.preset_schedule.clear(),
                Dialog::CameraGroup(_) => self.camera_group.clear(),
            }
        }
        self.last_open = current.cloned();
    }
}

/// Typed UI view-model state owned by [`crate::app::CamDeckApp`].
pub struct UiState {
    pub sidebar_open: bool,
    /// Set when the 2D area map closes while the sidebar list is hidden (or has no areas):
    /// returns focus to the visible sidebar toggle button in the rail.
    pub focus_sidebar_toggle: bool,
    /// The camera list's search box.
    pub list: shell::ListState,
    empty_row_width: f32,
    last_system_title_bar: Option<bool>,
    /// Tiles whose overflow ("More") menu is currently open; keeps their hover bar visible.
    pub tile_menus: HashSet<DeviceId>,
    pub grid: grid::GridMemory,
    pub map2d: map2d::Map2dState,
    pub playback: playback::PlaybackUiState,
    pub ptz: ptz::PtzState,
    pub dialogs: DialogsState,
    pub popups: modal::PopupManager,
    pub notifications: notifications::NotificationsUiState,
    pub pad: pad::PadUi,
    /// The in-app toast stack and its timers.
    pub toasts: toast::ToastHost,
    pub mcp_confirmation: mcp_confirmation::State,
    /// Keyboard shortcuts: the live keymap and a held talk key.
    pub keys: crate::actions::dispatch::KeyState,
}

impl Default for UiState {
    fn default() -> Self {
        UiState {
            sidebar_open: true,
            focus_sidebar_toggle: false,
            list: shell::ListState::default(),
            empty_row_width: 0.0,
            last_system_title_bar: None,
            tile_menus: HashSet::new(),
            grid: grid::GridMemory::default(),
            map2d: map2d::Map2dState::default(),
            playback: playback::PlaybackUiState::default(),
            ptz: ptz::PtzState::default(),
            dialogs: DialogsState::default(),
            popups: modal::PopupManager::default(),
            notifications: notifications::NotificationsUiState::default(),
            pad: pad::PadUi::default(),
            toasts: toast::ToastHost::default(),
            mcp_confirmation: mcp_confirmation::State::default(),
            keys: crate::actions::dispatch::KeyState::default(),
        }
    }
}

/// What the UI reads from the running tiles. Implemented by the composition root.
pub trait TileSource {
    fn view(&self, id: &DeviceId) -> Option<TileView>;
    fn take_frame(&self, id: &DeviceId) -> Option<DecodedFrame>;
    fn set_visible(&self, id: &DeviceId, visible: bool);
    fn set_target(&self, id: &DeviceId, size: TileSize);
    /// Decode only `crop` of the picture, scaled sharp when `sharp` (ADR-0053). Frames then
    /// carry the crop they show in [`DecodedFrame::crop`].
    fn set_zoom_crop(&self, _id: &DeviceId, _crop: camdeck_core::frame::CropRect, _sharp: bool) {}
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

/// The layouts the switch offers, in cycling order.
const GRIDS: [Grid; 4] = [Grid::G1, Grid::G4, Grid::G9, Grid::G16];

const TILE_ACTION: f32 = 26.0;

/// Which parts of the main window frame the content. Fullscreen (mockup `#screen=full`) fills
/// the window under the title bar: no rail, no camera list, no content header and no margin.
/// Playback keeps the frame, since it has no fullscreen view of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Chrome {
    pub rail: bool,
    pub list: bool,
    pub header: bool,
    pub margin: egui::Margin,
}

impl Chrome {
    /// Content area padding (blueprint 5.1): 8 above, 14 at the sides and below.
    pub(crate) const CONTENT_MARGIN: egui::Margin = egui::Margin {
        left: 14,
        right: 14,
        top: 8,
        bottom: 14,
    };

    pub(crate) fn of(state: &AppState, sidebar_open: bool) -> Self {
        let full = state.fullscreen.is_some() && state.playback.is_none();
        Self {
            rail: !full,
            list: sidebar_open && !full,
            header: !full,
            margin: if full {
                egui::Margin::ZERO
            } else {
                Self::CONTENT_MARGIN
            },
        }
    }
}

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
    // The Maximize button re-publishes its rect while the title bar draws it; with the system
    // title bar, or a frame without the bar, nothing answers for it (the Snap Layouts flyout).
    snap_layouts::publish(snap_layouts::PxRect::default(), 0);
    if !state.settings.system_title_bar {
        snap_layouts::install_for(frame, &ctx);
    }
    // Native popups become owned windows of this one, so they never block Alt+Tab (ADR-0048).
    ui_state.popups.set_main_hwnd(main_hwnd(frame));
    let p = theme::palette();

    // Camera shortcuts (quick controls, device sheet) only reach a camera whose menu offers them.
    ui_state.keys.menu = pad::current(state, ui_state.grid.selected.as_ref()).map(|(_, id)| {
        let menu = more_menu(state, tiles, &id);
        (id, menu)
    });
    let mut msgs = shell::shortcuts(
        &ctx,
        state,
        &mut ui_state.sidebar_open,
        &mut ui_state.list,
        &mut ui_state.keys,
        &mut ui_state.grid.selected,
    );
    // Fullscreen reads key activity here, because the shortcuts take their key events away.
    ui_state.grid.fullscreen.key_activity = ui_state.keys.activity;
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
        .show(ui, |ui| msgs.extend(toolbar(ui, state, ui_state)));

    let chrome = Chrome::of(state, ui_state.sidebar_open);
    let info = ui_state.dialogs.bridges.infos(dialogs.bridges_root);
    let lookup = dialogs.bridge_states;
    let side = side_bridges::collect(state, tiles, &|id| lookup(id), &info);
    shell::prune_filter(&mut ui_state.list.filter, &side);
    if chrome.rail {
        egui::Panel::left("camdeck.rail")
            .exact_size(size::RAIL_W)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(p.bg_rail)
                    .stroke(Stroke::new(1.0, p.border))
                    .inner_margin(egui::Margin::symmetric(0, space::SM as i8)),
            )
            .show(ui, |ui| {
                msgs.extend(shell::rail(
                    ui,
                    state,
                    tiles,
                    &side,
                    &mut ui_state.sidebar_open,
                    &mut ui_state.list.filter,
                    &mut ui_state.focus_sidebar_toggle,
                ));
            });
    } else {
        ui_state.focus_sidebar_toggle = false;
    }

    if chrome.list {
        egui::Panel::left("camdeck.list")
            .exact_size(size::LIST_W)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(p.bg_panel)
                    .stroke(Stroke::new(1.0, p.border))
                    .inner_margin(egui::Margin::same(space::MD as i8)),
            )
            .show(ui, |ui| {
                // Card mode shows a decoding tile's newest frame; it never opens a stream.
                let textures = &ui_state.grid.textures;
                let live = |id: &DeviceId| {
                    textures.get(id).map(|t| {
                        let (w, h) = t.size();
                        (t.texture_id(), egui::vec2(w as f32, h as f32))
                    })
                };
                msgs.extend(shell::list(
                    ui,
                    state,
                    tiles,
                    &hidden,
                    &mut ui_state.grid.selected,
                    &mut ui_state.list,
                    &side,
                    &live,
                ));
            });
    } else {
        // Never keep a stale focus request while the sidebar list is hidden.
        ui_state.list.focus_area_map = false;
    }

    let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
    msgs.extend(pad::frame(&ctx, state, tiles, ui_state, focused));
    ui_state.dialogs.settings.detect_status = ui_state
        .grid
        .detect
        .status(&state.settings.detection, state.cameras.len());
    ui_state.dialogs.settings.detect_backend = ui_state.grid.detect.backend();
    ui_state.popups.begin_frame(
        &state.layout.popups,
        state.settings.system_title_bar,
        state.settings.popups_on_top,
    );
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
    msgs.extend(toasts(&ctx, state, &mut ui_state.toasts));
    mcp_confirmation::show(&ctx, &mut ui_state.mcp_confirmation);

    let mut talk_held: Option<DeviceId> = None;
    // The talk key reaches a tile only when no dialog, popup or text field covers it, the same
    // gate the shortcut dispatcher uses.
    let keys_open = crate::actions::dispatch::gate_open(&ctx, state);
    egui::CentralPanel::no_frame()
        .frame(
            egui::Frame::new()
                .fill(p.bg_app)
                .inner_margin(chrome.margin),
        )
        .show(ui, |ui| {
            if let Some(pb) = &state.playback {
                // Through the grid memory, so the grid shows the tiles again when it closes.
                ui_state.grid.hide_all(tiles, state);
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
            if state.map_open {
                ui_state.grid.hide_all(tiles, state);
                let map_msgs = map2d::show(ui, state, tiles, &mut ui_state.map2d);
                for m in &map_msgs {
                    if let Msg::OpenCameraFromMap(id) = m {
                        ui_state.grid.selected = Some(id.clone());
                    }
                }
                msgs.extend(map_msgs);
                if ui_state.map2d.take_open_area_settings() {
                    ui_state.dialogs.settings.section = settings::SettingsSection::Areas;
                    msgs.push(Msg::OpenSettings);
                }
                if ui_state.map2d.take_return_focus_on_close() {
                    if chrome.list && ui_state.sidebar_open {
                        ui_state.list.focus_area_map = true;
                        ui_state.focus_sidebar_toggle = false;
                    } else {
                        ui_state.list.focus_area_map = false;
                        ui_state.focus_sidebar_toggle = chrome.rail;
                    }
                    ctx.request_repaint();
                }
                return;
            }
            if state.cameras.is_empty() {
                let sign_in = ui_state.dialogs.bridges.sign_in_label(dialogs.bridges_root);
                msgs.extend(empty_state(ui, &mut ui_state.empty_row_width, &sign_in));
                return;
            }
            if chrome.header {
                msgs.extend(shell::content_header(
                    ui,
                    state,
                    ui_state.grid.selected.as_ref(),
                ));
                ui.add_space(GAP);
            }
            ui_state.ptz.retain(|id| state.camera(id).is_some());
            ui_state.tile_menus.retain(|id| state.camera(id).is_some());
            let keymap = ui_state.keys.keymap(&state.settings.shortcuts);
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
                // One talk control per view: the hover bar's, or in the focus view the tool
                // bar's (`fullscreen.rs`).
                let bar_talk = can_talk && state.fullscreen.is_none();
                let (action_msgs, still_open, mic) = tile_actions(
                    ui,
                    state,
                    id,
                    tile,
                    &more_menu(state, tiles, id),
                    more_open,
                    bar_talk,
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
                if can_talk && keys_open && talk::key_held(ui.ctx(), tile, keymap) {
                    *held = Some(id.clone());
                }
                out.extend(ptz::show(ui, state, id, caps, tile, ptz_state, keymap));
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
    // The fullscreen tool bar's talk button holds the mic like the tile's own.
    if let Some(id) = ui_state.grid.fullscreen.mic.take() {
        talk_held = Some(id);
    }
    // A held talk shortcut works like the mic button.
    if talk_held.is_none() {
        talk_held = ui_state.keys.talk.clone();
    }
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

/// Gap between the buttons of a tile's action bar.
const TILE_ACTION_GAP: f32 = 2.0;
/// Padding inside the action bar's backing pill.
const TILE_ACTION_PAD: f32 = 3.0;

/// What a tile's action bar holds, so its width is known before it is drawn (it is laid out
/// left to right inside an exact rect, which keeps Tab in the visual order).
struct TileBar {
    /// Every button on the bar.
    n: usize,
    /// The pinned actions shown, in pin order; pins that do not fit stay in More.
    pins: Vec<crate::actions::ActionId>,
}

/// The buttons of a tile's action bar on a tile `tile_w` points wide.
fn tile_bar(state: &AppState, menu: &audio::MoreMenu, can_talk: bool, tile_w: f32) -> TileBar {
    // Snapshot, record, playback, fullscreen and remove-from-grid are always there.
    let mut fixed = 5;
    if can_talk {
        fixed += 1;
    }
    if menu.shown() {
        fixed += 1;
    }
    let mut pins = pins::on_bar(state, menu);
    // The focus view's tool bar has its own speaker and preset schedule (`fullscreen.rs`), like
    // its talk button: one of each per view.
    if state.fullscreen.is_some() {
        pins.retain(|a| {
            !matches!(
                a,
                crate::actions::ActionId::Mute | crate::actions::ActionId::PresetSchedule
            )
        });
    }
    let fit = pins::fit(
        fixed,
        pins.len(),
        tile_w,
        TILE_ACTION,
        TILE_ACTION_GAP,
        TILE_ACTION_PAD,
    );
    pins.truncate(fit);
    TileBar {
        n: fixed + pins.len(),
        pins,
    }
}

/// The rect of a tile's action bar: inset in the top right corner, `n` buttons wide.
fn tile_actions_rect(tile: &grid::OverlayCtx, n: usize) -> egui::Rect {
    let w = n as f32 * TILE_ACTION
        + n.saturating_sub(1) as f32 * TILE_ACTION_GAP
        + 2.0 * TILE_ACTION_PAD;
    let h = TILE_ACTION + 2.0 * TILE_ACTION_PAD;
    tile::actions_rect(tile.rect, egui::vec2(w, h))
}

/// Snapshot, record, playback, push-to-talk, the pinned actions (the speaker by default),
/// overflow, fullscreen and remove-from-grid, at the right of a tile's header on a backing pill. They fade in over 120 ms while the pointer
/// is on the tile, the tile or one of the buttons has the keyboard focus, or the overflow menu is
/// open (`tile.reveal` carries that fade), and they are left to right, so Tab follows what you
/// see. A pin shows only where the More menu offers its action, the overflow when the menu has
/// anything, the mic only when the camera has a backchannel. While the siren waits for its
/// confirm the More menu opens, since the confirm lives there. Returns the messages, whether a
/// menu of the bar (More or a pin's) stays open and whether the mic is held.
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
    let ctx = ui.ctx().clone();
    let layout = tile_bar(state, menu, can_talk, tile.rect.width());
    let bar = tile_actions_rect(tile, layout.n);
    // `more_was_open` says a menu of the bar was open; More's own open edge needs its own state.
    let more_id = audio::more_popup_id(id);
    let siren_waits = state.quick.confirm_siren.as_ref() == Some(id) && menu.shown();
    if siren_waits && !egui::Popup::is_id_open(&ctx, more_id) {
        egui::Popup::open_id(&ctx, more_id);
    }
    let more_was = more_was_open && egui::Popup::is_id_open(&ctx, more_id);
    let more_was_open = more_was_open || siren_waits;
    // The focus is on one of the buttons, as of the last frame: keep the bar so Tab can go on.
    let focus_in_bar = ctx
        .memory(|m| m.focused())
        .and_then(|f| ctx.read_response(f))
        .is_some_and(|r| bar.contains_rect(r.rect));
    // The grid fades `tile.reveal` toward 1 while this is set, so the bar stays while Tab walks it.
    tile::set_actions_pinned(&ctx, id, focus_in_bar || more_was_open);
    let shown = if more_was_open { 1.0 } else { tile.reveal };
    if shown <= 0.0 {
        tile::set_volume_rect(&ctx, id, None);
        return (out, false, false);
    }
    // The pinned speaker records its rect again when it is drawn.
    tile::set_volume_rect(&ctx, id, None);
    // A pinned quick control shows its state: read it when the bar shows and it is not known,
    // and again while it stays unknown.
    let unknown = layout
        .pins
        .iter()
        .filter_map(|a| a.quick_control())
        .any(|c| state.quick.get(id, c).is_none());
    if unknown && tile::read_due(&ctx, id, state.quick.epoch(id)) {
        out.push(Msg::Quick(crate::quick::QuickMsg::Open(id.clone())));
    }
    let mut pin_open = false;
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(bar.shrink(TILE_ACTION_PAD))
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.set_opacity(shown);
            ui.painter().rect_filled(
                bar,
                egui::CornerRadius::same(tile::ACTIONS_RADIUS),
                theme::dark().scrim,
            );
            ui.spacing_mut().item_spacing.x = TILE_ACTION_GAP;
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
            if can_talk {
                mic = talk::button(ui, state, id, TILE_ACTION);
            }
            for &a in &layout.pins {
                let (msgs, open) = pins::button(ui, state, id, a, menu, TILE_ACTION);
                out.extend(msgs);
                pin_open |= open;
            }
            let (audio_msgs, is_open) =
                audio::show_sized(ui, state, id, menu, TILE_ACTION, more_was);
            out.extend(audio_msgs);
            more_open = is_open;
            let full = state.fullscreen == Some(tile.slot);
            let (icon, tip) = if full {
                (Icon::ExitFullscreen, i18n::exit_fullscreen())
            } else {
                (Icon::Fullscreen, i18n::fullscreen())
            };
            if icons::button_on_dark(ui, icon, tip, true, false, TILE_ACTION).clicked() {
                out.push(Msg::ToggleFullscreen(tile.slot));
            }
            let remove = i18n::remove_from_grid();
            if icons::button_on_dark(ui, Icon::Close, remove, true, false, TILE_ACTION).clicked() {
                out.push(Msg::AssignTile {
                    page: state.page,
                    slot: tile.slot,
                    device: None,
                });
            }
        },
    );
    (out, more_open || pin_open, mic)
}

/// The width of the record, snapshot and playback buttons with their gaps.
const BAR_ACTIONS_W: f32 = 3.0 * size::ICON_BUTTON + 2.0 * space::XS;
/// The width of the notification and schedule buttons with their gap.
const BAR_GLOBAL_W: f32 = 2.0 * size::ICON_BUTTON + space::XS;
/// The space a divider between two groups of the title bar takes.
const BAR_DIVIDER_W: f32 = 9.0;
/// Where the right-hand groups of the title bar sit: the window buttons (frameless only), the
/// notification and schedule buttons, then the camera actions. Every rect spans the bar's full
/// height and the groups never overlap, so Tab and the hit test agree with the eye.
#[derive(Clone, Copy, Debug, PartialEq)]
struct BarLayout {
    /// The window buttons; empty (zero width) with the system title bar.
    caption: egui::Rect,
    /// The notification and schedule buttons.
    global: egui::Rect,
    /// The snapshot, record and playback buttons of the selected camera.
    actions: egui::Rect,
    /// X of the divider before the window buttons, when there are any.
    caption_divider: Option<f32>,
    /// X of the divider between the camera actions and the notification and schedule buttons.
    actions_divider: f32,
}

impl BarLayout {
    fn of(bar: egui::Rect, frameless: bool) -> Self {
        let band = |left: f32, right: f32| {
            egui::Rect::from_min_max(egui::pos2(left, bar.top()), egui::pos2(right, bar.bottom()))
        };
        let caption_w = if frameless {
            titlebar::CAPTION_CLUSTER_W
        } else {
            0.0
        };
        let caption = band(bar.right() - caption_w, bar.right());
        let (global_right, caption_divider) = if frameless {
            let right = caption.left() - BAR_DIVIDER_W;
            (right, Some(right + BAR_DIVIDER_W / 2.0))
        } else {
            (bar.right(), None)
        };
        let global = band(global_right - BAR_GLOBAL_W, global_right);
        let actions_right = global.left() - BAR_DIVIDER_W;
        let actions = band(actions_right - BAR_ACTIONS_W, actions_right);
        Self {
            caption,
            global,
            actions,
            caption_divider,
            actions_divider: actions_right + BAR_DIVIDER_W / 2.0,
        }
    }
}

/// A title bar icon button with an unread count on it. The count is in the accessible label too.
fn badged_button(
    ui: &mut egui::Ui,
    icon: Icon,
    tip: &str,
    enabled: bool,
    active: bool,
    badge: usize,
) -> egui::Response {
    if badge == 0 {
        return icons::button(ui, icon, tip, enabled, active);
    }
    let label = format!("{tip} ({})", shell::badge_text(badge));
    let resp = icons::button(ui, icon, &label, enabled, active);
    if ui.is_rect_visible(resp.rect) {
        shell::paint_badge(
            ui.painter(),
            resp.rect.right_top() + egui::vec2(-4.0, 6.0),
            7.0,
            badge,
        );
    }
    resp
}

/// The side of the title-bar sync icon, in points.
const SYNC_INDICATOR_SIDE: f32 = 14.0;

/// The small sync status next to the app name: an icon and a tooltip, drawn only while an account
/// is signed in. The icon's shape tells the state (check, arrows, warning), not only its colour.
/// A polite live region, so a screen reader hears "Up to date" or "Sync failed".
fn sync_indicator(ui: &mut egui::Ui, state: &AppState) {
    if state.sync.account.is_none() {
        return;
    }
    let (tone, words) = state.sync.indicator();
    let tip = i18n::sync_indicator_tip(sync_settings::status_text(words));
    let resp = icons::glyph(
        ui,
        sync_settings::status_icon(words),
        SYNC_INDICATOR_SIDE,
        sync_settings::tone(tone).color(),
    )
    .on_hover_text(&tip);
    // Widget info gives the node its bounds (a hover-only glyph has none); the role is set after.
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Status, true, &tip));
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_role(egui::accesskit::Role::Status);
        node.set_label(tip.clone());
        node.set_live(egui::accesskit::Live::Polite);
    });
}

/// The title bar. At the left the app name, then a drag area (frameless); at the right the
/// snapshot, record and playback buttons of the selected camera, the notification and schedule
/// buttons and, when frameless, the window buttons. The list toggle lives at the top of the rail.
/// Everything is laid out left to right (the right-hand groups in rects of known width), so the
/// Tab order is the visual order.
fn toolbar(ui: &mut egui::Ui, state: &AppState, ui_state: &mut UiState) -> Vec<Msg> {
    let p = theme::palette();
    let frameless = !state.settings.system_title_bar;
    let bar = ui.max_rect();
    let mut msgs = Vec::new();

    let layout = BarLayout::of(bar, frameless);
    let actions = layout.actions;

    let title_right = ui
        .scope_builder(
            egui::UiBuilder::new()
                .max_rect(egui::Rect::from_min_max(
                    bar.min,
                    egui::pos2(actions.left() - space::XS, bar.bottom()),
                ))
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = space::XS;
                ui.add_space(space::XS);
                let name_right = ui
                    .label(
                        RichText::new(crate::brand::APP_NAME)
                            .font(theme::font(text::TITLE))
                            .color(p.text)
                            .strong(),
                    )
                    .rect
                    .right();
                // The sync indicator sits after the name, only while an account is signed in.
                // It is a status, not a control, so it adds no Tab stop.
                sync_indicator(ui, state);
                ui.min_rect().right().max(name_right)
            },
        )
        .inner;
    if frameless {
        let spacer = egui::Rect::from_min_max(
            egui::pos2(title_right + space::SM, bar.top()),
            egui::pos2(actions.left() - space::XS, bar.bottom()),
        );
        titlebar::drag_region(ui, spacer, egui::Id::unique("camdeck.titlebar.drag"));
    }

    let target = state
        .playback
        .as_ref()
        .map(|pb| pb.device.clone())
        .or_else(|| ui_state.grid.selected.clone())
        .filter(|id| state.camera(id).is_some());
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(actions)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            match &target {
                Some(id) => {
                    msgs.extend(snapshot::show(ui, state, id));
                    if state.playback.is_none() {
                        msgs.extend(record::show(ui, state, id));
                    } else {
                        icons::button(ui, Icon::Record, i18n::record_needs_live(), false, false);
                    }
                }
                None => {
                    icons::button(ui, Icon::Camera, i18n::snapshot_select_tile(), false, false);
                    icons::button(ui, Icon::Record, i18n::record_select_tile(), false, false);
                }
            }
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
            } else if let Some(id) = &target {
                if icons::button(ui, Icon::Playback, i18n::playback(), true, false).clicked() {
                    let (day, day_start_unix) = playback::today_local();
                    msgs.push(Msg::OpenPlayback {
                        device: id.clone(),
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
        },
    );

    let divider = |ui: &egui::Ui, x: f32| {
        ui.painter().vline(
            x,
            egui::Rangef::new(bar.center().y - 10.0, bar.center().y + 10.0),
            Stroke::new(1.0, p.border),
        );
    };
    divider(ui, layout.actions_divider);

    let schedule = shell::schedule_target(state, ui_state.grid.selected.as_ref());
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(layout.global)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            let bell = badged_button(
                ui,
                Icon::Bell,
                i18n::t(Key::NotificationsBellTooltip),
                true,
                state.notifications.open,
                state.notifications.unread,
            );
            if bell.clicked() {
                msgs.push(Msg::ToggleNotificationCenter);
            }
            let cal = icons::button(
                ui,
                Icon::Calendar,
                i18n::rail_schedule(),
                schedule.is_some(),
                matches!(state.dialogs.open.as_ref(), Some(Dialog::PresetSchedule(_))),
            );
            if cal.clicked()
                && let Some(id) = schedule
            {
                msgs.push(Msg::OpenPresetSchedule(id));
            }
        },
    );

    if let Some(x) = layout.caption_divider {
        divider(ui, x);
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(layout.caption)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| titlebar::caption_buttons_ltr(ui, bar.height()),
        );
    }
    msgs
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
                if theme::add_button(ui, theme::ButtonKind::Secondary, sign_in, true).clicked() {
                    msgs.push(Msg::OpenBridges);
                }
                *row_width = ui.min_rect().right() - start;
            });
        },
    );
    msgs
}

/// Banners as toasts (blueprint 6.6, [`toast`]), at the bottom centre. A banner that the
/// user closed, or that timed out, is removed from the state with `Msg::DismissBanner`.
/// Banners that need the user stay until closed (WCAG 2.2.1): warnings and errors by their kind,
/// and the update banners, see [`banner_stays`].
fn toasts(ctx: &egui::Context, state: &AppState, host: &mut toast::ToastHost) -> Vec<Msg> {
    let banners: Vec<(toast::ToastKind, &str, bool)> = state
        .banners
        .iter()
        .map(|b| {
            (
                toast_kind(b.kind),
                b.text.as_str(),
                banner_stays(state, &b.text),
            )
        })
        .collect();
    let events = host.show_with(ctx, &banners, &|text| {
        toast_action::open_folder_button(&state.saved_paths, text)
    });
    let mut indexes: Vec<usize> = events
        .gone_banners
        .iter()
        .filter_map(|t| {
            state
                .banners
                .iter()
                .position(|b| toast_kind(b.kind) == t.kind && b.text == t.text)
        })
        .collect();
    // Highest first, so each removal leaves the lower indexes valid.
    indexes.sort_unstable_by(|a, b| b.cmp(a));
    indexes.dedup();
    let dismissed = indexes.into_iter().map(Msg::DismissBanner);
    let pressed = events.actions.into_iter().flat_map(toast_action::handle);
    let lapsed = events.lapsed.into_iter().flat_map(toast_action::lapse);
    dismissed.chain(pressed).chain(lapsed).collect()
}

/// `true` for an info banner that asks the user to act: "update available" and "update ready to
/// install" for the release the updater holds. They must not go away on a timer.
fn banner_stays(state: &AppState, text: &str) -> bool {
    use crate::state::UpdateStatus;
    let release = match &state.update {
        UpdateStatus::Available(r)
        | UpdateStatus::Downloading { release: r, .. }
        | UpdateStatus::Ready(r, _) => r,
        _ => return false,
    };
    let version = release.version.to_string();
    text == i18n::update_banner(&version) || text == i18n::update_ready(&version)
}

fn toast_kind(kind: BannerKind) -> toast::ToastKind {
    match kind {
        BannerKind::Info => toast::ToastKind::Info,
        BannerKind::Success => toast::ToastKind::Success,
        BannerKind::Warning => toast::ToastKind::Warning,
        BannerKind::Error => toast::ToastKind::Error,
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

/// The camera group dialog body: the camera's name, the group field and a pick list of the groups
/// already in use (hidden when there are none). Returns `(field_enter, popup_was_open)`.
fn camera_group_body(
    ui: &mut egui::Ui,
    state: &AppState,
    device: &DeviceId,
    names: &[String],
    mem: &mut CameraGroupState,
) -> (bool, bool) {
    let pal = theme::palette();
    let popup_was_open = egui::Popup::is_any_open(ui.ctx());
    ui.label(
        RichText::new(state.display_name(device))
            .font(theme::font(text::BODY))
            .color(pal.text)
            .strong(),
    );
    ui.add_space(space::SM);
    let edit = ui.add(
        egui::TextEdit::singleline(&mut mem.buf)
            .hint_text(i18n::t(Key::GroupHint))
            .char_limit(crate::state::GROUP_MAX_CHARS)
            .desired_width(f32::INFINITY),
    );
    theme::focus_if(ui, &edit, std::mem::take(&mut mem.focus_first));
    let field_enter = theme::text_edit_enter(ui, &edit);
    if !names.is_empty() {
        ui.add_space(space::SM);
        egui::ComboBox::from_id_salt("camdeck.camera_group.pick")
            .selected_text(i18n::t(Key::GroupPick))
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for name in names {
                    let current = mem.buf.trim().to_lowercase() == name.to_lowercase();
                    if ui.selectable_label(current, name).clicked() {
                        mem.buf.clone_from(name);
                    }
                }
            });
    }
    ui.add_space(space::SM);
    ui.label(
        RichText::new(i18n::t(Key::GroupNote))
            .font(theme::font(text::CAPTION))
            .color(pal.text_muted),
    );
    (field_enter, popup_was_open)
}

fn camera_group_footer(
    ui: &mut egui::Ui,
    device: &DeviceId,
    mem: &mut CameraGroupState,
    field_enter: bool,
    popup_was_open: bool,
) -> Vec<Msg> {
    let actions = [
        theme::DialogAction::ghost(i18n::cancel()),
        theme::DialogAction::primary(i18n::t(Key::Save)),
    ];
    let clicked = theme::dialog_actions(ui, &actions);
    let enter = theme::dialog_enter(ui, field_enter, popup_was_open);
    if clicked == Some(0) {
        mem.clear();
        vec![Msg::CloseDialog]
    } else if clicked == Some(1) || enter {
        let group = std::mem::take(&mut mem.buf);
        mem.clear();
        vec![Msg::SetCameraGroup(device.clone(), group)]
    } else {
        Vec::new()
    }
}

/// The main window's raw `HWND`, or `None` off Windows or without a native window.
fn main_hwnd(frame: &eframe::Frame) -> Option<isize> {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = frame.window_handle()
            && let RawWindowHandle::Win32(win) = handle.as_raw()
        {
            return Some(win.hwnd.get());
        }
    }
    #[cfg(not(windows))]
    let _ = frame;
    None
}

/// The window spec of each dialog: its kind key, title and the sizes of the blueprint
/// (section 9.1). The small confirmations are modal overlays inside the main window; every other
/// dialog is a non-modal popup window that leaves the main window usable (ADR-0048).
fn dialog_spec(which: &Dialog) -> ModalSpec<'static> {
    match which {
        Dialog::Settings => ModalSpec::new(
            egui::Id::unique(("camdeck.dialog", "settings")),
            "settings",
            i18n::settings(),
        )
        .icon(Icon::Sliders)
        .widths(540.0, 940.0)
        .default_size(940.0, 680.0)
        .min_size(540.0, 400.0)
        .resizable(true)
        .body_padding(false)
        .show_footer(false),
        Dialog::About => ModalSpec::new(
            egui::Id::unique(("camdeck.dialog", "about")),
            "about",
            i18n::t(Key::AboutTitle),
        )
        .icon(Icon::Info)
        .widths(380.0, 460.0)
        .default_size(440.0, 580.0)
        .min_size(380.0, 420.0)
        .resizable(true)
        .show_footer(false),
        Dialog::Update => ModalSpec::new(
            egui::Id::unique(("camdeck.dialog", "update")),
            "update",
            i18n::t(Key::UpdateTitle),
        )
        .widths(420.0, 560.0)
        .default_size(500.0, 430.0)
        .min_size(420.0, 320.0)
        .resizable(true),
        Dialog::AddCamera => ModalSpec::new(
            egui::Id::unique(("camdeck.dialog", "add_camera")),
            "add_camera",
            i18n::add_camera(),
        )
        .icon(Icon::Plus)
        .widths(500.0, 660.0)
        .default_size(660.0, 612.0)
        .min_size(500.0, 460.0)
        .resizable(true)
        .body_padding(false),
        Dialog::Import => ModalSpec::new(
            egui::Id::unique(("camdeck.dialog", "import")),
            "import",
            i18n::import_dialog_title(),
        )
        .icon(Icon::Import)
        .widths(440.0, 620.0)
        .default_size(580.0, 500.0)
        .min_size(440.0, 360.0)
        .resizable(true),
        Dialog::Bridges => ModalSpec::new(
            egui::Id::unique(("camdeck.dialog", "bridges")),
            "bridges",
            i18n::accounts_and_bridges(),
        )
        .icon(Icon::Link)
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
        .resizable(false)
        .embedded(true)
        .modal(true),
        Dialog::SavePreset { .. } => ModalSpec::new(
            egui::Id::unique(("camdeck.dialog", "save_preset")),
            "save_preset",
            i18n::t(Key::PtzPresetSaveTitle),
        )
        .widths(320.0, 400.0)
        .default_size(380.0, 200.0)
        .min_size(320.0, 180.0)
        .resizable(false)
        .embedded(true)
        .modal(true),
        Dialog::RenamePreset { .. } => ModalSpec::new(
            egui::Id::unique(("camdeck.dialog", "rename_preset")),
            "rename_preset",
            i18n::t(Key::PtzPresetRenameTitle),
        )
        .widths(320.0, 400.0)
        .default_size(380.0, 200.0)
        .min_size(320.0, 180.0)
        .resizable(false)
        .embedded(true)
        .modal(true),
        Dialog::PresetSchedule(_) => ModalSpec::new(
            egui::Id::unique(("camdeck.dialog", "preset_schedule")),
            "preset_schedule",
            i18n::t(Key::PresetScheduleTitle),
        )
        .icon(Icon::Calendar)
        .widths(620.0, 880.0)
        .default_size(880.0, 620.0)
        .min_size(620.0, 420.0)
        .body_padding(false)
        .resizable(true),
        Dialog::CameraGroup(_) => ModalSpec::new(
            egui::Id::unique(("camdeck.dialog", "camera_group")),
            "camera_group",
            i18n::t(Key::GroupDialogTitle),
        )
        .widths(320.0, 400.0)
        .default_size(380.0, 240.0)
        .min_size(320.0, 200.0)
        .resizable(false)
        .embedded(true)
        .modal(true),
    }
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
    let spec = dialog_spec(&which);

    let closed = match &which {
        Dialog::Settings => {
            let out = modal::show_window(
                ctx,
                popups,
                spec,
                &mut dialogs_state.settings,
                |ui, mem| settings::show_body(ui, state, dialogs, mem),
                |_ui, _mem, body_msgs| body_msgs,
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
        Dialog::Update => {
            let (m, closed) =
                update_dialog::show(ctx, popups, spec, state, &mut dialogs_state.update);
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
            let target = preset_schedule::sync_open_device(
                state,
                device,
                &mut dialogs_state.preset_schedule,
            );
            let now =
                crate::preset_schedule::Clock::now_local(&crate::preset_schedule::SystemClock)
                    .map(crate::preset_schedule::day_and_minute);
            let out = modal::show_window(
                ctx,
                popups,
                spec,
                &mut dialogs_state.preset_schedule,
                |ui, mem| preset_schedule::show_body_outcome(ui, state, &target, mem, now),
                |ui, mem, body| preset_schedule::show_footer_outcome(ui, &target, mem, body),
            );
            if let Some(m) = out.value {
                msgs.extend(m);
            }
            out.closed
        }
        Dialog::CameraGroup(device) => {
            dialogs_state.camera_group.load(device, state.group(device));
            let names = state.group_names();
            let out = modal::show_window(
                ctx,
                popups,
                spec,
                &mut dialogs_state.camera_group,
                |ui, mem| camera_group_body(ui, state, device, &names, mem),
                |ui, mem, (field_enter, popup_was_open)| {
                    camera_group_footer(ui, device, mem, field_enter, popup_was_open)
                },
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

    fn group_dialog_texts(names: &[String]) -> Vec<String> {
        fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.job.text.clone()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
                _ => {}
            }
        }
        let id = DeviceId::lan("cam-1");
        let st = shell::tests::state_with(&[(&id, "Gate")], false);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut mem = CameraGroupState::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let _ = camera_group_body(ui, &st, &id, names, &mut mem);
        });
        out.textures_delta.clear();
        let mut texts = Vec::new();
        for c in &out.shapes {
            collect(&c.shape, &mut texts);
        }
        texts
    }

    #[test]
    fn small_confirmations_are_in_app_modal_overlays_and_the_rest_are_free_windows() {
        let id = DeviceId::lan("cam-1");
        let table = [
            (Dialog::Settings, false),
            (Dialog::About, false),
            (Dialog::Update, false),
            (Dialog::AddCamera, false),
            (Dialog::Import, false),
            (Dialog::Bridges, false),
            (Dialog::VerifyCode(id.clone()), true),
            (
                Dialog::SavePreset {
                    device: id.clone(),
                    default_index: 1,
                },
                true,
            ),
            (
                Dialog::RenamePreset {
                    device: id.clone(),
                    preset: camdeck_core::ids::PresetId::new("1"),
                    initial: "Gate".into(),
                },
                true,
            ),
            // An 880x620 editor, not a small confirmation: a free owned window.
            (Dialog::PresetSchedule(id.clone()), false),
            (Dialog::CameraGroup(id), true),
        ];
        for (which, confirmation) in table {
            let spec = dialog_spec(&which);
            if confirmation {
                assert!(
                    spec.embedded && spec.modal,
                    "{which:?} must be an embedded modal overlay (ADR-0048)"
                );
            } else {
                assert!(
                    !spec.modal && !spec.embedded,
                    "{which:?} must be a free, non-modal popup window (ADR-0048)"
                );
            }
        }
    }

    #[test]
    fn the_group_dialog_offers_existing_groups_only_when_there_are_some() {
        let pick = i18n::t(Key::GroupPick).to_owned();
        assert!(
            !group_dialog_texts(&[]).contains(&pick),
            "no groups: no picker"
        );
        assert!(
            group_dialog_texts(&["Trong nhà".into()]).contains(&pick),
            "the picker shows with a group"
        );
    }

    #[test]
    fn saving_the_group_dialog_sends_the_typed_group_and_clears_it() {
        let id = DeviceId::lan("cam-1");
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut mem = CameraGroupState {
            buf: "Ngoài trời".into(),
            ..Default::default()
        };
        let mut msgs = Vec::new();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            // Enter in the field saves, like the Save button.
            msgs = camera_group_footer(ui, &id, &mut mem, true, false);
        });
        out.textures_delta.clear();
        assert!(
            matches!(msgs.as_slice(), [Msg::SetCameraGroup(d, g)] if *d == id && g == "Ngoài trời"),
            "{msgs:?}"
        );
        assert!(mem.buf.is_empty(), "the buffer is cleared");
    }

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
    fn banner_kinds_map_to_toast_kinds() {
        use toast::ToastKind as T;
        assert_eq!(toast_kind(BannerKind::Info), T::Info);
        assert_eq!(toast_kind(BannerKind::Success), T::Success);
        assert_eq!(toast_kind(BannerKind::Warning), T::Warning);
        assert_eq!(toast_kind(BannerKind::Error), T::Error);
    }

    #[test]
    fn a_banner_that_times_out_is_dismissed_in_the_state() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let mut state = AppState::new(
            &data_dir,
            &camdeck_config::model::Config::default(),
            GridLayout::default(),
        );
        state.banners.push(crate::state::Banner {
            kind: BannerKind::Success,
            text: "Snapshot saved".to_owned(),
        });
        state.banners.push(crate::state::Banner {
            kind: BannerKind::Error,
            text: "Stays".to_owned(),
        });
        let mut host = toast::ToastHost::default();
        let mut dismissed = Vec::new();
        for n in 0..7 {
            let input = egui::RawInput {
                time: Some(f64::from(n)),
                ..egui::RawInput::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                dismissed.extend(toasts(ui.ctx(), &state, &mut host));
            });
            out.textures_delta.clear();
        }
        // Only the success banner (index 0) timed out; the error waits for the user.
        assert_eq!(dismissed.len(), 1);
        assert!(matches!(dismissed[0], Msg::DismissBanner(0)));
    }

    #[test]
    fn banners_that_need_the_user_do_not_time_out_and_only_plain_ones_do() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let mut state = AppState::new(
            &data_dir,
            &camdeck_config::model::Config::default(),
            GridLayout::default(),
        );
        let asset = |name: &str| crate::update::Asset {
            name: name.to_owned(),
            url: format!("https://example.invalid/{name}"),
            size: 10,
        };
        state.update = crate::state::UpdateStatus::Available(crate::update::Release {
            version: crate::update::Version::parse("9.9.9").unwrap().0,
            notes: String::new(),
            page_url: "https://example.invalid/".to_owned(),
            msi: asset("a.msi"),
            sha256: asset("a.msi.sha256"),
        });
        for (kind, text) in [
            (BannerKind::Info, i18n::update_banner("9.9.9")),
            (BannerKind::Success, "Snapshot saved".to_owned()),
            (BannerKind::Warning, "Settings were not saved".to_owned()),
            (BannerKind::Info, "Plain info".to_owned()),
        ] {
            state.banners.push(crate::state::Banner { kind, text });
        }
        let mut host = toast::ToastHost::default();
        let mut dismissed = Vec::new();
        for n in 0..60 {
            let input = egui::RawInput {
                time: Some(f64::from(n)),
                ..egui::RawInput::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                dismissed.extend(toasts(ui.ctx(), &state, &mut host));
            });
            out.textures_delta.clear();
        }
        // Only the success (1) and the plain info (3) ran out; the update banner and the warning
        // wait for the user. (The state here never drops them, so they come back and run out
        // again; only which ones matters.)
        let gone: std::collections::BTreeSet<usize> = dismissed
            .iter()
            .map(|m| match m {
                Msg::DismissBanner(i) => *i,
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(gone.into_iter().collect::<Vec<_>>(), [1, 3]);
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
            focused: false,
            reveal: 1.0,
            keyboard: false,
            video_rect: None,
            zoom: zoom::TileZoom::default(),
            video_click: None,
        };
        // The X is the rightmost button of the bar, on the bar's centre line.
        let menu = audio::MoreMenu::audio(audio::TileAudio::Ready);
        let bar = tile_actions_rect(&tile, tile_bar(&state, &menu, true, tile.rect.width()).n);
        let x = egui::pos2(
            bar.right() - TILE_ACTION_PAD - TILE_ACTION / 2.0,
            bar.center().y,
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
            focused: false,
            reveal: 1.0,
            keyboard: false,
            video_rect: None,
            zoom: zoom::TileZoom::default(),
            video_click: None,
        };
        let unhovered_tile = grid::OverlayCtx {
            hovered: false,
            reveal: 0.0,
            ..hovered_tile
        };
        let mut tile_menus: HashSet<DeviceId> = HashSet::new();
        let ctx = egui::Context::default();
        theme::install(&ctx);

        // Button order LTR: Snapshot, Record, Playback, Speaker, More, Fullscreen, Close. More is
        // two steps left of the last button.
        let step = TILE_ACTION + TILE_ACTION_GAP;
        let menu = audio::MoreMenu::audio(audio::TileAudio::Ready);
        let bar = tile_actions_rect(
            &hovered_tile,
            tile_bar(&state, &menu, false, hovered_tile.rect.width()).n,
        );
        let more_pos = egui::pos2(
            bar.right() - TILE_ACTION_PAD - TILE_ACTION / 2.0 - 2.0 * step,
            bar.center().y,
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

    // -----------------------------------------------------------------------------------------
    // Hearth shell: Tab order and idle
    // -----------------------------------------------------------------------------------------

    /// The shell of `draw` (title bar, rail, list, content header), without the grid, for a
    /// headless frame. Same panels in the same order.
    fn shell_frame(ui: &mut egui::Ui, state: &AppState, ui_state: &mut UiState) -> Vec<Msg> {
        let p = theme::palette();
        let mut msgs = Vec::new();
        let chrome = Chrome::of(state, true);
        egui::Panel::top("camdeck.toolbar")
            .exact_size(size::TOOLBAR_H)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(p.bg_panel)
                    .inner_margin(egui::Margin::symmetric(space::SM as i8, 0)),
            )
            .show(ui, |ui| msgs.extend(toolbar(ui, state, ui_state)));
        if chrome.rail {
            egui::Panel::left("camdeck.rail")
                .exact_size(size::RAIL_W)
                .resizable(false)
                .frame(
                    egui::Frame::new()
                        .fill(p.bg_rail)
                        .inner_margin(egui::Margin::symmetric(0, space::SM as i8)),
                )
                .show(ui, |ui| {
                    msgs.extend(shell::rail(
                        ui,
                        state,
                        &shell::tests::NoTiles,
                        &[],
                        &mut ui_state.sidebar_open,
                        &mut ui_state.list.filter,
                        &mut ui_state.focus_sidebar_toggle,
                    ));
                });
        }
        if chrome.list {
            egui::Panel::left("camdeck.list")
                .exact_size(size::LIST_W)
                .resizable(false)
                .frame(
                    egui::Frame::new()
                        .fill(p.bg_panel)
                        .inner_margin(egui::Margin::same(space::MD as i8)),
                )
                .show(ui, |ui| {
                    msgs.extend(shell::list(
                        ui,
                        state,
                        &shell::tests::NoTiles,
                        &HashSet::new(),
                        &mut ui_state.grid.selected,
                        &mut ui_state.list,
                        &[],
                        &|_| None,
                    ));
                });
        }
        egui::CentralPanel::no_frame().show(ui, |ui| {
            if chrome.header {
                msgs.extend(shell::content_header(
                    ui,
                    state,
                    ui_state.grid.selected.as_ref(),
                ));
            }
        });
        msgs
    }

    fn shell_state() -> AppState {
        let (a, b) = (DeviceId::lan("cam-1"), DeviceId::lan("cam-2"));
        let mut st = shell::tests::state_with(&[(&a, "Front door"), (&b, "Back yard")], true);
        st.settings.system_title_bar = true;
        st
    }

    #[test]
    fn fullscreen_drops_the_rail_the_list_the_header_and_the_margin() {
        let mut st = shell_state();
        let open = Chrome::of(&st, true);
        assert_eq!(
            open,
            Chrome {
                rail: true,
                list: true,
                header: true,
                margin: Chrome::CONTENT_MARGIN
            }
        );
        assert!(!Chrome::of(&st, false).list, "a closed list stays closed");
        st.fullscreen = Some(0);
        assert_eq!(
            Chrome::of(&st, true),
            Chrome {
                rail: false,
                list: false,
                header: false,
                margin: egui::Margin::ZERO
            }
        );
    }

    #[test]
    fn in_fullscreen_only_the_title_bar_takes_tab_stops_outside_the_view() {
        let mut st = shell_state();
        st.fullscreen = Some(0);
        let mut ui_state = UiState::default();
        let mut run = |ui: &mut egui::Ui| {
            shell_frame(ui, &st, &mut ui_state);
        };
        let d = shell::tests::Driver::default();
        d.settle(&mut run);
        let stops = d.tab_walk(&mut run, 60);
        assert!(!stops.is_empty(), "the title bar keeps its stops");
        assert!(
            stops.iter().all(|r| r.center().y < size::TOOLBAR_H),
            "no rail, list or header stop may remain in fullscreen: {stops:?}"
        );
    }

    #[test]
    fn tab_goes_from_the_title_bar_to_the_rail_the_list_and_the_header() {
        let st = shell_state();
        let mut ui_state = UiState::default();
        let mut run = |ui: &mut egui::Ui| {
            shell_frame(ui, &st, &mut ui_state);
        };
        let d = shell::tests::Driver::default();
        d.settle(&mut run);
        let stops = d.tab_walk(&mut run, 60);
        let region = |r: &egui::Rect| {
            let c = r.center();
            if c.y < size::TOOLBAR_H {
                0
            } else if c.x < size::RAIL_W {
                1
            } else if c.x < size::RAIL_W + size::LIST_W {
                2
            } else {
                3
            }
        };
        let regions: Vec<i32> = stops.iter().map(region).collect();
        assert!(
            regions.windows(2).all(|w| w[0] <= w[1]),
            "Tab must visit the title bar, rail, list and header in that order: {regions:?}"
        );
        for r in 0..4 {
            assert!(
                regions.contains(&r),
                "region {r} has no Tab stop: {regions:?}"
            );
        }
        // Within the title bar and the header Tab goes left to right.
        for r in [0, 3] {
            let xs: Vec<f32> = stops
                .iter()
                .filter(|s| region(s) == r)
                .map(|s| s.center().x)
                .collect();
            assert!(xs.windows(2).all(|w| w[0] < w[1]), "region {r}: {xs:?}");
        }
        // Within the rail and the list it goes top to bottom; the list header's two view
        // toggles share a line and go left to right.
        for r in [1, 2] {
            let cs: Vec<egui::Pos2> = stops
                .iter()
                .filter(|s| region(s) == r)
                .map(|s| s.center())
                .collect();
            assert!(
                cs.windows(2)
                    .all(|w| w[0].y < w[1].y || (w[0].y == w[1].y && w[0].x < w[1].x)),
                "region {r}: {cs:?}"
            );
        }
    }

    /// The Tab stops in the title bar, left to right.
    fn title_bar_stops(st: &AppState) -> Vec<egui::Rect> {
        let mut ui_state = UiState::default();
        let mut run = |ui: &mut egui::Ui| {
            shell_frame(ui, st, &mut ui_state);
        };
        let d = shell::tests::Driver::default();
        d.settle(&mut run);
        let mut stops: Vec<egui::Rect> = Vec::new();
        for r in d.tab_walk(&mut run, 60) {
            // The walk wraps round to the first stop, whose rect differs by a focus-ring pixel or
            // two the second time; count it once.
            let seen = stops
                .iter()
                .any(|s| (s.center() - r.center()).length() < 4.0);
            if r.center().y < size::TOOLBAR_H && !seen {
                stops.push(r);
            }
        }
        stops
    }

    #[test]
    fn the_title_bar_has_no_eco_control_of_its_own() {
        // The leaf in the grid header is the one Eco control; the title bar does not change.
        let mut st = shell_state();
        let off = title_bar_stops(&st);
        st.settings.eco = true;
        let on = title_bar_stops(&st);
        assert_eq!(on.len(), off.len(), "no extra Tab stop while Eco is on");
    }

    #[test]
    fn the_title_bar_groups_never_overlap_and_run_right_to_left() {
        let bar = egui::Rect::from_min_size(egui::pos2(8.0, 0.0), egui::vec2(1000.0, 44.0));
        for frameless in [false, true] {
            let l = BarLayout::of(bar, frameless);
            assert!(l.global.right() <= l.caption.left().max(bar.right()));
            assert!(
                l.actions.right() < l.global.left(),
                "a divider sits between"
            );
            assert!(l.actions.left() > bar.left());
            assert_eq!(l.global.width(), BAR_GLOBAL_W);
            assert_eq!(l.actions.width(), BAR_ACTIONS_W);
            for r in [l.caption, l.global, l.actions] {
                assert_eq!((r.top(), r.bottom()), (bar.top(), bar.bottom()));
            }
            assert!(
                (l.actions.right()..=l.global.left()).contains(&l.actions_divider),
                "the divider is in the gap"
            );
        }
        let sys = BarLayout::of(bar, false);
        assert_eq!(sys.caption.width(), 0.0, "no window buttons of ours");
        assert_eq!(sys.caption_divider, None);
        assert_eq!(sys.global.right(), bar.right());
        let own = BarLayout::of(bar, true);
        assert_eq!(own.caption.width(), titlebar::CAPTION_CLUSTER_W);
        assert_eq!(own.caption.right(), bar.right());
        let x = own
            .caption_divider
            .expect("a divider before the window buttons");
        assert!((own.global.right()..=own.caption.left()).contains(&x));
        assert!(own.global.right() < sys.global.right());
    }

    #[test]
    fn dialogs_open_at_the_blueprint_default_sizes() {
        let settings = dialog_spec(&Dialog::Settings);
        assert_eq!(settings.default_size, egui::vec2(940.0, 680.0));
        assert!(
            settings.max_width >= settings.default_size.x,
            "940 fits the width range"
        );
        assert_eq!(
            dialog_spec(&Dialog::About).default_size,
            egui::vec2(440.0, 580.0)
        );
    }

    /// Where the title bar of `shell_frame` sits: the full width inside the panel margin.
    fn shell_bar() -> egui::Rect {
        egui::Rect::from_min_max(
            egui::pos2(space::SM, 0.0),
            egui::pos2(shell::tests::SCREEN.x - space::SM, size::TOOLBAR_H),
        )
    }

    #[test]
    fn the_title_bar_holds_the_bell_and_the_schedule_button() {
        let st = shell_state();
        let layout = BarLayout::of(shell_bar(), !st.settings.system_title_bar);
        let in_global: Vec<egui::Rect> = title_bar_stops(&st)
            .into_iter()
            .filter(|r| layout.global.contains(r.center()))
            .collect();
        assert_eq!(in_global.len(), 2, "bell then schedule: {in_global:?}");
        assert!(in_global[0].center().x < in_global[1].center().x);

        let mut ui_state = UiState::default();
        let mut msgs = Vec::new();
        let mut run = |ui: &mut egui::Ui| {
            msgs.extend(shell_frame(ui, &st, &mut ui_state));
        };
        let d = shell::tests::Driver::default();
        d.settle(&mut run);
        d.click(in_global[0].center(), &mut run);
        d.click(in_global[1].center(), &mut run);
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Msg::ToggleNotificationCenter)),
            "{msgs:?}"
        );
        assert!(
            msgs.iter().any(|m| matches!(m, Msg::OpenPresetSchedule(_))),
            "{msgs:?}"
        );
    }

    #[test]
    fn the_schedule_button_is_disabled_without_a_camera() {
        let mut st = shell::tests::state_with(&[], true);
        st.settings.system_title_bar = true;
        let layout = BarLayout::of(shell_bar(), false);
        let in_global = title_bar_stops(&st)
            .into_iter()
            .filter(|r| layout.global.contains(r.center()))
            .count();
        assert_eq!(in_global, 1, "only the bell takes a stop");
    }

    #[test]
    fn the_idle_shell_with_its_panels_asks_for_no_repaint() {
        let st = shell_state();
        let mut ui_state = UiState::default();
        let mut run = |ui: &mut egui::Ui| {
            shell_frame(ui, &st, &mut ui_state);
        };
        let d = shell::tests::Driver::default();
        d.settle(&mut run);
        assert_eq!(d.frame(Vec::new(), &mut run), std::time::Duration::MAX);
    }

    #[test]
    fn tab_walks_a_tiles_actions_from_left_to_right() {
        let st = shell_state();
        let id = DeviceId::lan("cam-1");
        let tile = grid::OverlayCtx {
            rect: egui::Rect::from_min_size(egui::pos2(40.0, 60.0), egui::vec2(420.0, 300.0)),
            slot: 0,
            hovered: true,
            selected: false,
            focused: false,
            reveal: 1.0,
            keyboard: false,
            video_rect: None,
            zoom: zoom::TileZoom::default(),
            video_click: None,
        };
        let menu = audio::MoreMenu::audio(audio::TileAudio::Ready);
        let n = tile_bar(&st, &menu, false, tile.rect.width()).n;
        let bar = tile_actions_rect(&tile, n);
        let mut run = |ui: &mut egui::Ui| {
            tile_actions(ui, &st, &id, &tile, &menu, false, false);
        };
        let d = shell::tests::Driver::default();
        d.settle(&mut run);
        let stops = d.tab_walk(&mut run, 20);
        assert!(
            stops.len() >= 3,
            "fullscreen, close and more at least: {stops:?}"
        );
        assert!(
            stops.windows(2).all(|w| w[0].center().x < w[1].center().x),
            "Tab goes left to right: {stops:?}"
        );
        assert!(
            stops.iter().all(|s| bar.contains_rect(*s)),
            "every stop sits on the action pill {bar:?}: {stops:?}"
        );
    }

    /// A hovered 420 x 300 tile at (40, 60).
    fn hovered_tile() -> grid::OverlayCtx {
        grid::OverlayCtx {
            rect: egui::Rect::from_min_size(egui::pos2(40.0, 60.0), egui::vec2(420.0, 300.0)),
            slot: 0,
            hovered: true,
            selected: false,
            focused: false,
            reveal: 1.0,
            keyboard: false,
            video_rect: None,
            zoom: zoom::TileZoom::default(),
            video_click: None,
        }
    }

    #[test]
    fn a_small_tile_keeps_the_pins_that_do_not_fit_in_more() {
        use crate::actions::{ActionId, pins};

        let mut st = shell_state();
        st.settings.shortcuts = pins::toggled(&st.settings.shortcuts, ActionId::DeviceSheet);
        let mut menu = audio::MoreMenu::audio(audio::TileAudio::Ready);
        menu.device = true;
        // The width of a bar of `n` buttons, plus the tile's inset on both sides.
        let w = |n: usize| {
            n as f32 * TILE_ACTION
                + (n - 1) as f32 * TILE_ACTION_GAP
                + 2.0 * TILE_ACTION_PAD
                + 2.0 * tile::ACTIONS_INSET
        };
        // Snapshot, record, playback, More, fullscreen and close never drop.
        let wide = tile_bar(&st, &menu, false, 600.0);
        assert_eq!(wide.pins, [ActionId::Mute, ActionId::DeviceSheet]);
        assert_eq!(wide.n, 8);
        let one = tile_bar(&st, &menu, false, w(7));
        assert_eq!(one.pins, [ActionId::Mute], "the first pin keeps its place");
        assert_eq!(one.n, 7);
        let none = tile_bar(&st, &menu, false, w(7) - 1.0);
        assert!(none.pins.is_empty());
        assert_eq!(none.n, 6);
        // A pin the camera's More menu does not offer never shows.
        menu.device = false;
        assert_eq!(tile_bar(&st, &menu, false, 600.0).pins, [ActionId::Mute]);
    }

    #[test]
    fn the_focus_view_shows_one_speaker_and_one_preset_schedule() {
        use crate::actions::{ActionId, pins};

        let mut st = shell_state();
        for a in [ActionId::PresetSchedule, ActionId::DeviceSheet] {
            st.settings.shortcuts = pins::toggled(&st.settings.shortcuts, a);
        }
        let mut menu = audio::MoreMenu::audio(audio::TileAudio::Ready);
        menu.device = true;
        menu.preset_schedule = true;
        assert_eq!(
            tile_bar(&st, &menu, false, 800.0).pins,
            [
                ActionId::Mute,
                ActionId::PresetSchedule,
                ActionId::DeviceSheet
            ]
        );
        // The focus view's tool bar has the speaker and the preset schedule already.
        st.fullscreen = Some(0);
        assert_eq!(
            tile_bar(&st, &menu, false, 800.0).pins,
            [ActionId::DeviceSheet]
        );
    }

    #[test]
    fn pinned_buttons_sit_between_the_mic_and_more_in_pin_order() {
        use crate::actions::{ActionId, pins};

        let mut st = shell_state();
        let id = DeviceId::lan("cam-1");
        // Pin order: the speaker (default), then Device info.
        st.settings.shortcuts = pins::toggled(&st.settings.shortcuts, ActionId::DeviceSheet);
        let mut menu = audio::MoreMenu::audio(audio::TileAudio::Ready);
        menu.device = true;
        use egui_kittest::kittest::{NodeT, Queryable};
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(520.0, 420.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui(move |ui| {
                tile_actions(ui, &st, &id, &hovered_tile(), &menu, false, true);
            });
        h.run();
        // Every button of the bar, by its accessible name, left to right.
        let mut buttons: Vec<(f32, String)> = h
            .query_all_by_role(egui::accesskit::Role::Button)
            .map(|n| {
                (
                    n.rect().center().x,
                    n.accesskit_node().label().unwrap_or_default(),
                )
            })
            .collect();
        buttons.sort_by(|a, b| a.0.total_cmp(&b.0));
        let names: Vec<&str> = buttons.iter().map(|(_, l)| l.as_str()).collect();
        let at = |name: &str| {
            names
                .iter()
                .position(|n| *n == name)
                .unwrap_or_else(|| panic!("no {name:?} in {names:?}"))
        };
        let playback = at(i18n::playback());
        let speaker = at(i18n::audio_unmute());
        let device = at(super::pins::label(ActionId::DeviceSheet));
        let fullscreen = at(i18n::fullscreen());
        // Snapshot, record, playback, mic, speaker, device info, More, fullscreen, close.
        assert_eq!(names.len(), 9, "{names:?}");
        assert_eq!(playback, 2, "{names:?}");
        assert_eq!(
            (speaker, device),
            (4, 5),
            "the mic, then the pins in pin order: {names:?}"
        );
        assert_eq!(
            fullscreen, 7,
            "More sits between the pins and fullscreen: {names:?}"
        );
    }

    #[test]
    fn a_waiting_siren_opens_more_and_closing_it_cancels_the_siren() {
        use crate::quick::QuickMsg;
        use camdeck_core::caps::QuickControl;

        let mut st = shell_state();
        let id = DeviceId::lan("cam-1");
        st.quick.confirm_siren = Some(id.clone());
        let tile = hovered_tile();
        let mut menu = audio::MoreMenu::audio(audio::TileAudio::Ready);
        menu.quick = vec![QuickControl::Siren];
        let ctx = egui::Context::default();
        theme::install(&ctx);
        for _ in 0..2 {
            theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
                let (_, open, _) = tile_actions(ui, &st, &id, &tile, &menu, false, false);
                assert!(open, "the bar holds while the confirm waits");
            });
        }
        assert!(
            egui::Popup::is_id_open(&ctx, audio::more_popup_id(&id)),
            "the siren's confirm opened the More menu"
        );
        // A click outside the menu closes it, and that cancels the siren.
        let mut got = Vec::new();
        for pressed in [true, false] {
            theme::run_headless(
                &ctx,
                grid::tests::click_frame(egui::pos2(5.0, 700.0), pressed),
                |ui| {
                    let (msgs, _, _) = tile_actions(ui, &st, &id, &tile, &menu, true, false);
                    got.extend(msgs);
                },
            );
        }
        assert!(
            got.iter()
                .any(|m| matches!(m, Msg::Quick(QuickMsg::CancelSiren))),
            "{got:?}"
        );
    }

    #[test]
    fn enter_on_a_pinned_siren_moves_the_focus_to_the_confirms_cancel() {
        use crate::actions::{ActionId, pins};
        use crate::quick::QuickMsg;
        use camdeck_core::caps::QuickControl;
        use egui::accesskit::Role;
        use egui_kittest::kittest::Queryable;

        struct S {
            st: AppState,
            menu: audio::MoreMenu,
            msgs: Vec<Msg>,
        }
        let id = DeviceId::lan("cam-1");
        let mut st = shell_state();
        st.settings.shortcuts = pins::toggled(&st.settings.shortcuts, ActionId::QuickSiren);
        let _ = crate::state::update(
            &mut st,
            Msg::Quick(QuickMsg::Read(id.clone(), QuickControl::Siren, Some(false))),
        );
        let mut menu = audio::MoreMenu::audio(audio::TileAudio::Ready);
        menu.quick = vec![QuickControl::Siren];
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(520.0, 520.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui_state(
                |ui, s: &mut S| {
                    let id = DeviceId::lan("cam-1");
                    let (msgs, _, _) =
                        tile_actions(ui, &s.st, &id, &hovered_tile(), &s.menu, false, false);
                    s.msgs.extend(msgs);
                },
                S {
                    st,
                    menu,
                    msgs: Vec::new(),
                },
            );
        h.run();
        let siren = i18n::quick_control(QuickControl::Siren).1;
        assert!(
            !egui::Popup::is_id_open(&h.ctx, audio::more_popup_id(&id)),
            "More starts closed"
        );
        h.get_by_role_and_label(Role::Button, siren).focus();
        h.run();
        h.key_press(egui::Key::Enter);
        h.run();
        // The app applies what the bar sent: the siren now waits for its confirm.
        let s = h.state_mut();
        for m in std::mem::take(&mut s.msgs) {
            if matches!(m, Msg::Quick(_)) {
                let _ = crate::state::update(&mut s.st, m);
            }
        }
        assert_eq!(s.st.quick.confirm_siren.as_ref(), Some(&id));
        h.run();
        assert!(
            h.get_by_role_and_label(Role::Button, i18n::cancel())
                .is_focused(),
            "the confirm takes the focus on Cancel, so Enter does not start the siren"
        );
    }

    // -----------------------------------------------------------------------------------------
    // The whole frame: `draw` itself
    // -----------------------------------------------------------------------------------------

    /// Runs the real [`draw`], not a copy of its panels, one frame at a time on one context.
    struct WholeFrame {
        ctx: egui::Context,
        frame: eframe::Frame,
        runtime: tokio::runtime::Runtime,
        home: tempfile::TempDir,
        data_dir: DataDir,
        store: Arc<dyn SecretStore>,
        states: bridges::StateLookup,
        login_steps: Arc<Mutex<HashMap<String, LoginStep>>>,
    }

    impl WholeFrame {
        fn new() -> Self {
            let home = tempfile::tempdir().expect("tempdir");
            let ctx = egui::Context::default();
            i18n::install_fonts(&ctx);
            theme::install(&ctx);
            Self {
                ctx,
                frame: eframe::Frame::_new_kittest(),
                runtime: tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("runtime"),
                data_dir: DataDir::resolve(Some(home.path().join("data").into()), home.path()),
                home,
                store: Arc::new(camdeck_core::secret::InMemorySecretStore::new()),
                states: Arc::new(|_| None),
                login_steps: Arc::new(Mutex::new(HashMap::new())),
            }
        }

        /// One frame at `time` seconds with `events`. The messages are returned, not applied.
        fn run(
            &mut self,
            time: f64,
            events: Vec<egui::Event>,
            state: &AppState,
            ui_state: &mut UiState,
        ) -> Vec<Msg> {
            self.run_with(&shell::tests::NoTiles, time, events, state, ui_state)
        }

        /// [`WholeFrame::run`] with the given tiles.
        fn run_with(
            &mut self,
            tiles: &dyn TileSource,
            time: f64,
            events: Vec<egui::Event>,
            state: &AppState,
            ui_state: &mut UiState,
        ) -> Vec<Msg> {
            let bridges_root = self.home.path().join("bridges");
            let dialogs = DialogContext {
                data_dir: &self.data_dir,
                store: &self.store,
                discovery: None,
                runtime_handle: self.runtime.handle(),
                bridges_root: &bridges_root,
                bridge_states: &self.states,
                login_steps: &self.login_steps,
            };
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    shell::tests::SCREEN,
                )),
                time: Some(time),
                events,
                ..egui::RawInput::default()
            };
            let mut msgs = Vec::new();
            let frame = &mut self.frame;
            let mut out = self.ctx.run_ui(input, |ui| {
                msgs = draw(ui, frame, state, tiles, &dialogs, ui_state);
            });
            out.textures_delta.clear();
            msgs
        }
    }

    fn key_press(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// A state with one camera shown fullscreen, with the system title bar so the frame needs no
    /// native window.
    fn fullscreen_state() -> AppState {
        let mut st = shell::tests::state_with(&[(&DeviceId::lan("cam-1"), "Gate")], false);
        st.settings.system_title_bar = true;
        st.fullscreen = Some(0);
        st
    }

    #[test]
    fn a_shortcut_key_in_fullscreen_wakes_the_bars_through_the_whole_frame() {
        let st = fullscreen_state();
        let mut ui_state = UiState::default();
        let mut whole = WholeFrame::new();
        whole.run(0.0, Vec::new(), &st, &mut ui_state);
        whole.run(10.0, Vec::new(), &st, &mut ui_state);
        assert!(
            !ui_state.grid.fullscreen.shown(10.0, false),
            "left alone for a while, the bars are hidden"
        );
        // F is the Fullscreen action's own key: the shortcuts take the event away, so only
        // `KeyState::activity` can still tell the fullscreen view that a key went down.
        let msgs = whole.run(11.0, vec![key_press(egui::Key::F)], &st, &mut ui_state);
        assert!(
            msgs.iter().any(|m| matches!(m, Msg::ToggleFullscreen(_))),
            "the shortcut took the key: {msgs:?}"
        );
        assert!(
            ui_state.grid.fullscreen.shown(11.5, false),
            "a key the shortcuts took still wakes the bars"
        );
        whole.run(11.6, Vec::new(), &st, &mut ui_state);
        assert!(
            !ui_state.grid.fullscreen.shown(15.0, false),
            "and they hide again"
        );
    }

    /// Every camera can talk, so the tile reads the talk key.
    struct TalkTiles;

    impl TileSource for TalkTiles {
        fn view(&self, _id: &DeviceId) -> Option<TileView> {
            None
        }
        fn take_frame(&self, _id: &DeviceId) -> Option<DecodedFrame> {
            None
        }
        fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
        fn set_target(&self, _id: &DeviceId, _size: TileSize) {}
        fn capabilities(&self, _id: &DeviceId) -> Option<Capabilities> {
            Some(Capabilities {
                audio: Some(camdeck_core::caps::AudioCaps {
                    listen: true,
                    talk: true,
                }),
                ..Capabilities::default()
            })
        }
    }

    /// Holds Space for a few frames over one selected camera that can talk, and returns every
    /// message the frames produced.
    fn hold_the_talk_key(open_dialog: Option<Dialog>) -> Vec<Msg> {
        let cam = DeviceId::lan("cam-1");
        let mut st = shell::tests::state_with(&[(&cam, "Gate")], false);
        st.settings.system_title_bar = true;
        st.dialogs.open = open_dialog;
        let mut ui_state = UiState::default();
        ui_state.grid.selected = Some(cam);
        let mut whole = WholeFrame::new();
        let mut msgs = Vec::new();
        for (i, events) in [Vec::new(), Vec::new(), vec![key_press(egui::Key::Space)]]
            .into_iter()
            .chain([Vec::new(), Vec::new()])
            .enumerate()
        {
            msgs.extend(whole.run_with(&TalkTiles, i as f64 * 0.1, events, &st, &mut ui_state));
        }
        msgs
    }

    #[test]
    fn holding_the_talk_key_talks_only_when_nothing_covers_the_window() {
        let free = hold_the_talk_key(None);
        assert!(
            free.iter().any(|m| matches!(m, Msg::TalkHold(Some(_)))),
            "the held Space talks to the selected camera: {free:?}"
        );
        let behind_a_dialog = hold_the_talk_key(Some(Dialog::About));
        assert!(
            !behind_a_dialog
                .iter()
                .any(|m| matches!(m, Msg::TalkHold(Some(_)))),
            "Space behind a dialog does not talk: {behind_a_dialog:?}"
        );
    }
}
