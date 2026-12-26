//! UI: grid.
//!
//! The 1/4/9/16 grid of the current page. It tells each tile its size in physical pixels,
//! which tiles are visible and which stream to play, and uploads new frames to GL textures.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use eframe::egui;

use camdeck_config::model::{Grid, Layout, SharperZoom};
use camdeck_core::caps::{Capabilities, LiveQuality, StreamId};
use camdeck_core::frame::{CropRect, TileSize};
use camdeck_core::ids::DeviceId;
use camdeck_media::path::{DecodePath, TileView};
use camdeck_media::select::{LayoutKind, STABLE_FOR, StreamChooser, choose_stream};

use super::theme::{self, color, radius, size, space, text};
use super::zoom::{DecodeCrop, TileZoom, ZoomState};
use super::{GAP, TileSource, tile};
use crate::eco;
use crate::gl_upload::TileTextures;
use crate::i18n;
use crate::state::{AppState, CameraView, Msg};
use crate::wiring::serials_match;

/// Smallest target size sent to a tile, so a collapsed window never asks for 0×0.
const MIN_TARGET_PX: u32 = 16;

/// The `choose_stream` layout for the grid, or `Fullscreen` when a tile fills the grid.
pub fn layout_kind(grid: Grid, fullscreen: bool) -> LayoutKind {
    match (fullscreen, grid) {
        (true, _) => LayoutKind::Fullscreen,
        (false, Grid::G1) => LayoutKind::One,
        (false, Grid::G4) => LayoutKind::Four,
        (false, Grid::G9) => LayoutKind::Nine,
        (false, Grid::G16) => LayoutKind::Sixteen,
    }
}

/// Visibility of every device in the layout: visible only when it sits on the current page,
/// is not hidden behind a fullscreen tile, and the window is not minimised.
pub fn visibility(
    layout: &Layout,
    page: usize,
    fullscreen: Option<usize>,
    minimized: bool,
) -> HashMap<DeviceId, bool> {
    let mut out = HashMap::new();
    for (p, slots) in layout.pages.iter().enumerate() {
        for (slot, id) in slots.iter().enumerate() {
            let Some(id) = id else { continue };
            let shown = !minimized && p == page && fullscreen.is_none_or(|f| f == slot);
            *out.entry(id.clone()).or_insert(false) |= shown;
        }
    }
    out
}

/// Columns of a square grid of `tiles`: the smallest `c` with `c * c >= tiles`.
pub(super) fn cols(tiles: usize) -> usize {
    (1..=tiles).find(|c| c * c >= tiles).unwrap_or(1)
}

/// Screen rect of every drawn slot: the whole grid, or only the fullscreen slot.
///
/// The cells split `area` evenly into columns x rows (a [`GAP`] between neighbours) and fill all
/// of it, whatever the window's shape, so no empty strip is left at the bottom or the sides. A
/// cell is not tied to an aspect: the picture is fitted inside it, centred, with black bars for
/// the spare space (blueprint 5.1, [`super::zoom::fit`]).
pub fn tile_rects(
    area: egui::Rect,
    grid: Grid,
    fullscreen: Option<usize>,
) -> Vec<(usize, egui::Rect)> {
    let n = grid.tiles();
    if let Some(slot) = fullscreen.filter(|s| *s < n) {
        return vec![(slot, area)];
    }
    let cols = cols(n);
    let rows = n.div_ceil(cols);
    let w = ((area.width() - GAP * (cols as f32 - 1.0)) / cols as f32).max(0.0);
    let h = ((area.height() - GAP * (rows as f32 - 1.0)) / rows as f32).max(0.0);
    (0..n)
        .map(|i| {
            let (r, c) = (i / cols, i % cols);
            let min = egui::pos2(
                area.min.x + c as f32 * (w + GAP),
                area.min.y + r as f32 * (h + GAP),
            );
            (i, egui::Rect::from_min_size(min, egui::vec2(w, h)))
        })
        .collect()
}

/// The part of a cell the picture covers: the frame (`frame` pixels wide and high) fitted inside
/// `cell`, centred and keeping its aspect. Without a frame yet, or a placeholder one, the whole
/// cell. This is the rect the overlays map picture coordinates through.
pub fn picture_rect(cell: egui::Rect, frame: Option<(u32, u32)>) -> egui::Rect {
    match frame {
        Some((w, h)) if w > 1 && h > 1 => super::zoom::fit(cell, w, h),
        _ => cell,
    }
}

/// The size of `rect` in physical pixels, never below the smallest stream target.
pub fn physical_size(rect: egui::Rect, pixels_per_point: f32) -> TileSize {
    let px = |v: f32| ((v * pixels_per_point).round().max(0.0) as u32).max(MIN_TARGET_PX);
    TileSize {
        w: px(rect.width()),
        h: px(rect.height()),
    }
}

/// What a tile in `cell` asks of its stream, given the decoded `texture` size: the decoder target
/// and the height in physical pixels of the picture shown.
///
/// The target is the whole cell. The decoder already fits the frame inside it keeping the aspect,
/// so the decoded picture is the fitted one. A target taken from the fitted picture would follow
/// the decoded size, which the decoder rounds a pixel differently from frame to frame, and the
/// picture would shake. The stream choice uses the shown height, not the black bars around it.
pub fn stream_sizes(
    cell: egui::Rect,
    texture: Option<(u32, u32)>,
    pixels_per_point: f32,
) -> (TileSize, u32) {
    let target = physical_size(cell, pixels_per_point);
    let shown = physical_size(picture_rect(cell, texture), pixels_per_point).h;
    (target, shown)
}

/// The stream a tile should play now. Capabilities win over the camera config when known.
/// A live quality the user picked for the camera overrides the tile-size rule; the runner
/// still opens on the main stream and upgrades to the chosen one in the background.
///
/// With Eco mode on (ADR-0034), `Auto` always means the sub stream, in a fullscreen or one-up tile
/// too; a camera without a sub stream stays on main. `High` and `Smooth` still mean what the user
/// picked.
pub fn want_stream(
    kind: LayoutKind,
    tile_h_px: u32,
    view: Option<&TileView>,
    caps: Option<&Capabilities>,
    camera: Option<&CameraView>,
    quality: LiveQuality,
    eco: bool,
) -> StreamId {
    let streams = caps.and_then(|c| c.live.as_ref()).map(|l| &l.streams);
    let sub = streams.and_then(|s| s.iter().find(|i| i.id == StreamId::Sub));
    let has_sub = match streams {
        Some(_) => sub.is_some(),
        None => camera.is_some_and(|c| c.sub_path.is_some()),
    };
    let path = view.and_then(|v| v.path).unwrap_or(DecodePath::Hw);
    let auto = if eco && has_sub {
        StreamId::Sub
    } else {
        choose_stream(kind, tile_h_px, sub.and_then(|s| s.height), path, has_sub)
    };
    quality.stream(auto, has_sub)
}

/// One [`StreamChooser`] per device; turns a stable change of choice into a message.
#[derive(Debug, Default)]
pub struct Choosers {
    map: HashMap<DeviceId, StreamChooser>,
}

impl Choosers {
    pub fn observe(&mut self, id: &DeviceId, want: StreamId, now: Instant) -> Option<Msg> {
        let chooser = self.map.entry(id.clone()).or_default();
        chooser
            .observe(want, now)
            .map(|s| Msg::StreamChosen(id.clone(), s))
    }

    pub fn retain(&mut self, keep: impl Fn(&DeviceId) -> bool) {
        self.map.retain(|id, _| keep(id));
    }
}

/// What the grid remembers between frames.
#[derive(Default)]
pub struct GridMemory {
    pub textures: TileTextures,
    pub choosers: Choosers,
    /// Last size and visibility sent per device, so the tile is told only on change.
    targets: HashMap<DeviceId, TileSize>,
    visible: HashMap<DeviceId, bool>,
    /// F3 debug overlay.
    pub debug: bool,
    /// The selected camera: the toolbar's snapshot and the arrow keys act on it.
    pub selected: Option<DeviceId>,
    /// Session-password field buffers, cleared as soon as they are submitted.
    passwords: HashMap<DeviceId, String>,
    /// Per-tile app-side digital zoom and pan.
    pub zooms: ZoomState,
    /// What each tile asks its decoder to crop for the zoomed view (ADR-0053).
    pub crops: HashMap<DeviceId, DecodeCrop>,
    /// The tile the user zoomed or panned last: the one that may scale sharp.
    pub zoom_focus: Option<DeviceId>,
    /// One frame of gamepad zoom for a tile: zoom factor and screen-space pan.
    pub pad_nudge: Option<(DeviceId, f32, egui::Vec2)>,
    /// Local detection: worker, fading boxes and notification throttle (ADR-0025).
    pub detect: super::detect_overlay::DetectUi,
    /// The fullscreen view's bars: hide timer and talk hold (ADR-0041).
    pub fullscreen: super::fullscreen::FullscreenMemory,
}

/// Where a per-tile overlay draws and how the user is pointing at that tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayCtx {
    pub rect: egui::Rect,
    pub slot: usize,
    /// The pointer is over the tile: show hover chrome.
    pub hovered: bool,
    /// The tile is the selected one.
    pub selected: bool,
    /// The tile has the keyboard focus (Tab, or the gamepad's focus move).
    pub focused: bool,
    /// How far the hover actions have faded in, 0 to 1.
    pub reveal: f32,
    /// The arrow keys drive this tile (see [`super::ptz::keyboard_target`]).
    pub keyboard: bool,
    /// Fitted (letterboxed/pillarboxed) video rect inside `rect`, when a frame is shown.
    pub video_rect: Option<egui::Rect>,
    /// Current digital zoom crop for this tile.
    pub zoom: TileZoom,
    /// Primary single-click position on the tile below the top bar (for tap-to-point PTZ).
    pub video_click: Option<egui::Pos2>,
}

/// Per-tile overlay drawn on top of a tile (PTZ, snapshot), from `ui/mod.rs`.
pub type Overlay<'a> =
    dyn FnMut(&mut egui::Ui, &DeviceId, &OverlayCtx, Option<&Capabilities>) -> Vec<Msg> + 'a;

impl GridMemory {
    /// The tile was last told it is visible.
    pub fn shown(&self, id: &DeviceId) -> bool {
        self.visible.get(id).copied().unwrap_or(false)
    }

    /// Playback owns the screen: hide every live tile, through the same memory the grid uses,
    /// so the grid (or Eco's background pass) shows them again when playback closes.
    pub fn hide_all(&mut self, tiles: &dyn TileSource, state: &AppState) {
        for cam in &state.cameras {
            self.set_visible(tiles, &cam.id, false);
        }
    }

    /// Tells the tile its visibility, only when it changed since the last call.
    fn set_visible(&mut self, tiles: &dyn TileSource, id: &DeviceId, visible: bool) {
        if self.visible.get(id) != Some(&visible) {
            tiles.set_visible(id, visible);
            self.visible.insert(id.clone(), visible);
        }
    }
}

/// Eco mode with the window hidden (ADR-0034). eframe skips `App::ui` then, so this runs from
/// `App::logic`: cameras with local detection keep a headless stream and their frames go to the
/// detector without a texture upload; every other camera is stopped. Returns what the
/// detector's poll wants dispatched, so alerts keep flowing. Does nothing while the window is
/// shown, Eco is off or playback owns the tiles; `show_with` handles those.
pub(crate) fn background(
    state: &AppState,
    tiles: &dyn TileSource,
    mem: &mut GridMemory,
    window: eco::Window,
    ctx: &egui::Context,
) -> Vec<Msg> {
    if !state.settings.eco || !window.hidden || state.playback.is_some() {
        return Vec::new();
    }
    let vis = visibility(&state.layout, state.page, state.fullscreen, false);
    let hidden = hidden_bridge_cameras(state, tiles);
    let cfg = &state.settings.detection;
    for cam in &state.cameras {
        let keep = super::detect_overlay::detecting(cfg, &cam.id)
            && vis.get(&cam.id).copied().unwrap_or(false)
            && !hidden.contains(&cam.id);
        mem.set_visible(tiles, &cam.id, keep);
        if keep {
            feed_detection(state, tiles, mem, &cam.id, ctx);
        }
    }
    mem.detect.poll(state, ctx)
}

/// Keeps local detection fed while the window is hidden in the tray and Eco is off (so `App::ui`
/// does not run, and [`background`] returned early). Leaves tile visibility unchanged so live
/// streams keep running for MCP snapshots and instant reopen.
pub(crate) fn background_detect(
    state: &AppState,
    tiles: &dyn TileSource,
    mem: &mut GridMemory,
    ctx: &egui::Context,
) -> Vec<Msg> {
    if state.settings.eco || state.playback.is_some() {
        return Vec::new();
    }
    let vis = visibility(&state.layout, state.page, state.fullscreen, false);
    let hidden = hidden_bridge_cameras(state, tiles);
    let cfg = &state.settings.detection;
    for cam in &state.cameras {
        let keep = super::detect_overlay::detecting(cfg, &cam.id)
            && vis.get(&cam.id).copied().unwrap_or(false)
            && !hidden.contains(&cam.id);
        if keep {
            feed_detection(state, tiles, mem, &cam.id, ctx);
        }
    }
    mem.detect.poll(state, ctx)
}

/// Hands the latest frame of a detecting camera to the detector while the window is hidden.
/// `show_with` does not run then, so nothing else puts a zoomed tile's decoder back on the full
/// frame: do it here (ADR-0053), and drop any cropped frame still in flight, since detection on
/// a crop misses motion outside it and puts the boxes in the wrong place.
fn feed_detection(
    state: &AppState,
    tiles: &dyn TileSource,
    mem: &mut GridMemory,
    id: &DeviceId,
    ctx: &egui::Context,
) {
    if let Some((crop, sharp)) = mem.crops.get_mut(id).and_then(|dc| dc.full_frame()) {
        tiles.set_zoom_crop(id, crop, sharp);
    }
    if let Some(f) = tiles.take_frame(id)
        && f.crop.is_full()
    {
        let view = state.detect_view(id);
        mem.detect.offer_in_with_wakeup(
            &state.settings.detection,
            state.settings.eco,
            id,
            f,
            view,
            ctx,
        );
    }
}

pub fn show(
    ui: &mut egui::Ui,
    frame: &mut eframe::Frame,
    state: &AppState,
    tiles: &dyn TileSource,
    mem: &mut GridMemory,
) -> Vec<Msg> {
    show_with(ui, frame, state, tiles, mem, &mut |_, _, _, _| Vec::new())
}

/// A bridge camera is the same camera as a LAN one when their serials match.
pub fn hidden_by_lan(bridge_serial: Option<&str>, lan_serials: &[String]) -> bool {
    bridge_serial.is_some_and(|b| lan_serials.iter().any(|l| serials_match(l, b)))
}

/// The bridge cameras that are the same camera as a LAN camera of the grid.
pub(crate) fn hidden_bridge_cameras(state: &AppState, tiles: &dyn TileSource) -> HashSet<DeviceId> {
    let lan: Vec<String> = state
        .cameras
        .iter()
        .filter(|c| c.provider.is_lan())
        .filter_map(|c| tiles.serial(&c.id))
        .collect();
    if lan.is_empty() {
        return HashSet::new();
    }
    state
        .cameras
        .iter()
        .filter(|c| c.provider.bridge_id().is_some())
        .filter(|c| hidden_by_lan(tiles.serial(&c.id).as_deref(), &lan))
        .map(|c| c.id.clone())
        .collect()
}

/// Esc leaves fullscreen, unless a popup or dialog or a text field takes the key first.
fn escape_fullscreen(ctx: &egui::Context, state: &AppState, popup_was_open: bool) -> Option<Msg> {
    let fs = state.fullscreen?;
    (!popup_was_open
        && !egui::Popup::is_any_open(ctx)
        && state.dialogs.open.is_none()
        && !ctx.egui_wants_keyboard_input()
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
    .then_some(Msg::ToggleFullscreen(fs))
}

pub fn show_with(
    ui: &mut egui::Ui,
    frame: &mut eframe::Frame,
    state: &AppState,
    tiles: &dyn TileSource,
    mem: &mut GridMemory,
    overlay: &mut Overlay<'_>,
) -> Vec<Msg> {
    let ctx = ui.ctx().clone();
    let popup_was_open = egui::Popup::is_any_open(&ctx);
    let mut msgs = Vec::new();

    if ctx.input(|i| i.key_pressed(egui::Key::F3)) {
        mem.debug = !mem.debug;
    }
    let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
    let known = |id: &DeviceId| state.camera(id).is_some();

    mem.targets.retain(|id, _| known(id));
    mem.visible.retain(|id, _| known(id));
    mem.passwords.retain(|id, _| known(id));
    mem.choosers.retain(known);
    mem.zooms.retain(known);
    mem.crops.retain(|id, _| known(id));
    if mem.zoom_focus.as_ref().is_some_and(|id| !known(id)) {
        mem.zoom_focus = None;
    }
    let modal_open = state.dialogs.open.is_some()
        || state.notifications.open
        || state.maint.open.is_some()
        || state.area.editor().is_some()
        || popup_was_open
        || egui::Popup::is_any_open(&ctx);
    if mem.selected.as_ref().is_some_and(|id| !known(id)) {
        mem.selected = None;
    }
    msgs.extend(mem.detect.poll(state, ui.ctx()));
    let gl = frame.gl().cloned();
    if let Some(gl) = &gl {
        mem.textures.retain(gl, known);
    }

    let vis = visibility(&state.layout, state.page, state.fullscreen, minimized);
    let hidden = hidden_bridge_cameras(state, tiles);
    let window = eco::Window::read(&ctx);
    for cam in &state.cameras {
        // Eco stops the stream of a camera nobody watches and local detection does not need.
        let idle = eco::idle(
            state.settings.eco,
            window,
            super::detect_overlay::detecting(&state.settings.detection, &cam.id),
        );
        let v = vis.get(&cam.id).copied().unwrap_or(false) && !hidden.contains(&cam.id) && !idle;
        mem.set_visible(tiles, &cam.id, v);
    }

    let area = ui.available_rect_before_wrap();
    // Fullscreen: the tile sits between the top bar and the bottom strip on a dark backdrop.
    mem.fullscreen
        .track(state.fullscreen, ctx.input(|i| i.time));
    let fs_parts = state.fullscreen.map(|_| super::fullscreen::parts(area));
    if fs_parts.is_some() {
        ui.painter().rect_filled(area, 0.0, color::FULLSCREEN_BG);
    }
    let tile_area = fs_parts.map_or(area, |p| p.tile);
    let ppp = ctx.pixels_per_point();
    let kind = layout_kind(state.layout.grid, state.fullscreen.is_some());
    let now = Instant::now();
    let slots = state.page_slots();
    let rects = tile_rects(tile_area, state.layout.grid, state.fullscreen);
    let sel = mem.selected.clone();
    let filled = |slot: usize| {
        slots
            .get(slot)
            .cloned()
            .flatten()
            .filter(|id| !hidden.contains(id))
    };
    let hovered_slot = rects
        .iter()
        .find(|(slot, r)| filled(*slot).is_some() && ui.rect_contains_pointer(*r))
        .map(|(slot, _)| *slot);
    let selected_slot = rects
        .iter()
        .find(|(slot, _)| sel.is_some() && filled(*slot) == sel)
        .map(|(slot, _)| *slot);
    let keyboard_slot = super::ptz::keyboard_target(hovered_slot, selected_slot);
    msgs.extend(escape_fullscreen(&ctx, state, popup_was_open));
    let assignable: Vec<&CameraView> = state
        .cameras
        .iter()
        .filter(|c| !hidden.contains(&c.id))
        .collect();
    let mut any = false;
    // The fullscreen camera's state and resolution, for the top bar.
    let mut fs_top: Option<(tile::TileState, Option<String>)> = None;
    // The tiles sit in one named group, and the arrow keys move between them.
    let mut group = ui.new_child(super::grid_nav::group(area));
    let (outer, ui) = (ui, &mut group);
    let choices: Vec<DeviceId> = assignable.iter().map(|c| c.id.clone()).collect();
    let cells: Vec<super::grid_nav::Cell> = rects
        .iter()
        .map(|(slot, _)| super::grid_nav::Cell {
            id: super::grid_nav::tile_id(ui.scope_id(), *slot),
            focusable: filled(*slot).is_some() || !choices.is_empty(),
        })
        .collect();
    super::grid_nav::drive(&ctx, cols(rects.len()), &cells);
    for (slot, rect) in rects {
        let tile_id = super::grid_nav::tile_id(ui.scope_id(), slot);
        let Some(id) = filled(slot) else {
            msgs.extend(super::assign_slot::show(
                ui,
                rect,
                tile_id,
                (state.page, slot),
                &choices,
                |d| state.display_name(d),
            ));
            continue;
        };
        let click = ui.interact(rect, tile_id, egui::Sense::click_and_drag());
        super::menu::list(
            egui::Popup::context_menu(&click),
            &ctx,
            ("camdeck.tile.menu", slot),
            |ui| msgs.extend(tile_menu(ui, state.page, slot, &id)),
        );
        any = true;
        if !minimized
            && let Some(gl) = &gl
            && let Some(f) = tiles.take_frame(&id)
        {
            if let Err(e) = mem.textures.upload(gl, frame, &id, &f) {
                tracing::debug!(device = %id.as_str(), "frame upload skipped: {e}");
            }
            // Detection reads only full frames: a cropped one still in flight when detection
            // turned on would put the boxes in the wrong place.
            if f.crop.is_full() {
                let view = state.detect_view(&id);
                mem.detect
                    .offer_in(&state.settings.detection, state.settings.eco, &id, f, view);
            }
        }
        // The picture sits fitted inside the cell. The decoder is sized to the cell (stable), the
        // stream choice to the picture shown.
        let texture = mem.textures.get(&id).map(|t| (t.texture_id(), t.size()));
        let picture = matches!(texture, Some((_, (w, h))) if w > 1 && h > 1);
        let video_rect = picture.then(|| picture_rect(rect, texture.map(|(_, s)| s)));
        let (size, shown_h) = stream_sizes(rect, texture.map(|(_, s)| s), ppp);
        if mem.targets.get(&id) != Some(&size) {
            tiles.set_target(&id, size);
            mem.targets.insert(id.clone(), size);
        }
        let view = tile::view_now(state, tiles, &id);
        let caps = tiles.capabilities(&id);
        let camera = state.camera(&id);
        let display_name = state.display_name(&id);
        let quality = state.live_quality(&id);
        let want = want_stream(
            kind,
            shown_h,
            view.as_ref(),
            caps.as_ref(),
            camera,
            quality,
            state.settings.eco,
        );
        msgs.extend(mem.choosers.observe(&id, want, now));

        let has_card = state.maint.restarting(&id)
            || state.quick.privacy_on(&id)
            || view.as_ref().and_then(tile::overlay_for).is_some();
        let gestures_ok = video_rect.is_some() && !has_card && !modal_open;
        let is_hovered = hovered_slot == Some(slot);
        let mut video_click = None;
        let zoom_before = mem.zooms.get(&id);
        let zoom_val = {
            let zoom = mem.zooms.get_mut(&id);
            if gestures_ok && let Some(vrect) = video_rect {
                if is_hovered {
                    let (scroll_y, pinch, hover_pos) = ctx.input(|i| {
                        (
                            i.smooth_scroll_delta.y,
                            i.zoom_delta(),
                            i.pointer.hover_pos(),
                        )
                    });
                    // A scroll on the pinned speaker is its volume, not a zoom. A pinch over
                    // the bar still zooms: no button uses it, and a pinch is a zoom gesture.
                    let on_speaker = tile::over_volume(&ctx, &id, hover_pos);
                    if (pinch - 1.0).abs() > 1e-4 {
                        zoom.zoom_at(pinch, hover_pos, vrect);
                    } else if scroll_y.abs() > 0.1 && !on_speaker {
                        zoom.zoom_at(super::zoom::scroll_factor(scroll_y), hover_pos, vrect);
                    }
                }
                if let Some((_, factor, pan)) = mem.pad_nudge.take_if(|(n, ..)| *n == id) {
                    zoom.zoom_at(factor, None, vrect);
                    zoom.pan_by(pan, vrect);
                }
                if zoom.is_zoomed() && click.dragged_by(egui::PointerButton::Primary) {
                    zoom.pan_by(click.drag_delta(), vrect);
                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                } else if zoom.is_zoomed() && is_hovered {
                    ctx.set_cursor_icon(egui::CursorIcon::Grab);
                }
            }
            if click.double_clicked() {
                if zoom.is_zoomed() {
                    zoom.reset();
                } else {
                    msgs.push(Msg::ToggleFullscreen(slot));
                }
            } else if click.clicked() {
                mem.selected = Some(id.clone());
                if gestures_ok
                    && let Some(pos) = click.interact_pointer_pos()
                    && pos.y >= rect.min.y + size::TILE_BAR_H
                {
                    video_click = Some(pos);
                }
            }
            *zoom
        };
        if zoom_val != zoom_before {
            mem.zoom_focus = Some(id.clone());
        }
        let detecting = super::detect_overlay::detecting(&state.settings.detection, &id);
        // The "Sharp" chip goes under the zoom pill, which shows over a picture only, and
        // only past the 1.25x threshold (any tile: the shader runs on every zoomed tile).
        let past = mem
            .crops
            .entry(id.clone())
            .or_default()
            .past_threshold(zoom_val);
        let chip = super::sharp_chip::SharpChip::of(
            state.settings.sharper_zoom,
            past,
            crate::gl_sharp::available(),
            detecting,
        )
        .filter(|_| picture && !has_card);
        {
            // Crop-aware decode only while local detection is off: detection needs the full
            // frame and there is one decode per tile (ADR-0053).
            let crop_ok = state.settings.sharper_zoom == SharperZoom::Auto && !detecting;
            let focused = state.fullscreen.is_some() || mem.zoom_focus.as_ref() == Some(&id);
            let dc = mem.crops.entry(id.clone()).or_default();
            if let Some((crop, sharp)) = dc.update(zoom_val, crop_ok, focused, now) {
                tiles.set_zoom_crop(&id, crop, sharp);
            }
            if dc.pending() {
                ctx.request_repaint_after(std::time::Duration::from_millis(160));
            }
        }

        // The hover actions fade in over 120 ms; the header chips fade out by the same amount.
        // They stay while the pointer is on the tile, the tile or one of the buttons has the
        // keyboard focus, or the overflow menu is open.
        let reveal = super::motion::animate_bool(
            &ctx,
            ui.scope_id().with(("camdeck.tile.reveal", slot)),
            is_hovered || click.has_focus() || tile::actions_pinned(&ctx, &id),
        );
        let ctx_tile = OverlayCtx {
            rect: chrome_rect(rect, fs_parts),
            slot,
            hovered: is_hovered,
            selected: selected_slot == Some(slot),
            focused: click.has_focus(),
            reveal,
            keyboard: keyboard_slot == Some(slot),
            video_rect,
            zoom: zoom_val,
            video_click,
        };
        // A detection alarm on the camera right now (the same rule the alarm border follows).
        let alarm = !has_card
            && super::detect_overlay::recent_alarm(
                &state.notifications.alarms,
                &id,
                state.started_at,
                std::time::SystemTime::now(),
            )
            .is_some();
        if alarm {
            // The chip goes away again without other input.
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        let tile_state = tile::TileState::of(view.as_ref(), alarm);
        let sign_in = super::bridges::tile_hint::sign_in(state, &id, view.as_ref());
        super::grid_nav::name_tile(&click, &display_name, tile_state);
        let input = tile::TileInput {
            id: &id,
            name: &display_name,
            view: view.as_ref(),
            texture,
            crop: mem.textures.get(&id).map_or(CropRect::FULL, |t| t.crop()),
            caps: caps.as_ref(),
            debug: mem.debug,
            ptz_probe_failed: tiles.ptz_probe_failed(&id),
            ptz_cloud: tiles.ptz_cloud_name(&id),
            source: camera.map_or(tile::Source::Lan, |c| tile::Source::of(&c.provider)),
            selected: ctx_tile.selected,
            recording: state.recordings.get(&id).map(|t| t.elapsed()),
            talking: state.talk.phase(&id),
            privacy_on: state.quick.privacy_on(&id),
            restarting: state.maint.restarting(&id),
            siren_on: state.quick.siren_on(&id),
            speaker: tile::Speaker::of(super::audio::speaker_button(state, &id, tiles.audio(&id))),
            zoom: zoom_val,
            sharp: crate::gl_sharp::wants(state.settings.sharper_zoom, zoom_val),
            sharp_chip: chip,
            detection_area: state.area.overlay(&id),
            alarm,
            focused: ctx_tile.focused,
            reveal,
            header: fs_parts.is_none(),
            sign_in: sign_in.as_deref(),
        };
        if fs_parts.is_some() {
            let res = view
                .as_ref()
                .and_then(|v| super::tile_res::stream_label(caps.as_ref(), &v.stream));
            fs_top = Some((tile_state, res));
        }
        let password = mem.passwords.entry(id.clone()).or_default();
        // Detection boxes go above the picture and below the name bar, badges and hover bar.
        let detect = &mem.detect;
        let boxes = |painter: &egui::Painter| {
            if let Some(video) = video_rect.filter(|_| !has_card) {
                let cfg = &state.settings.detection;
                detect.paint(painter, cfg, &id, rect, video, zoom_val);
            }
        };
        let (tile_msgs, badges_bottom) =
            tile::show(ui, rect, &input, password, ctx_tile.hovered, boxes);
        msgs.extend(tile_msgs);
        if !has_card {
            // The detection badge and the alarm border mark the whole tile, like the selection
            // border, so they stay on top. The badge stacks under the record and siren badges.
            let painter = ui.painter_at(rect);
            let top = badges_bottom + space::XS;
            mem.detect
                .paint_problem(&painter, &state.settings.detection, &id, rect, top);
            if super::detect_overlay::paint_alarm(&painter, state, &id, rect, top) {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        if zoom_val.is_zoomed() && picture && !has_card {
            let out = zoom_indicator(
                ui,
                ctx_tile.rect,
                &id,
                zoom_val,
                state.settings.sharper_zoom,
                chip,
            );
            if out.reset {
                mem.zooms.reset(&id);
            }
            msgs.extend(out.msg);
        }
        msgs.extend(overlay(ui, &id, &ctx_tile, caps.as_ref()));
    }
    if let (Some(fs), Some(p), Some((tile_state, resolution))) =
        (state.fullscreen, fs_parts, fs_top)
        && let Some(id) = filled(fs)
    {
        msgs.extend(fullscreen_bars(
            ui, state, tiles, mem, p, fs, &id, tile_state, resolution, slots, &hidden,
        ));
    }
    outer.allocate_rect(area, egui::Sense::hover());
    if mem.detect.animating() || mem.detect.running() {
        // Boxes fade and new results arrive without other input.
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
    if any {
        // Lets a pending stream choice become stable without other input.
        ctx.request_repaint_after(STABLE_FOR);
    }
    msgs
}

/// The bars of the fullscreen view around tile `slot` (camera `id`): top bar, tool bar and the
/// filmstrip of the page's other cameras with their last picture.
#[allow(clippy::too_many_arguments)]
fn fullscreen_bars(
    ui: &mut egui::Ui,
    state: &AppState,
    tiles: &dyn TileSource,
    mem: &mut GridMemory,
    parts: super::fullscreen::Parts,
    slot: usize,
    id: &DeviceId,
    tile_state: tile::TileState,
    resolution: Option<String>,
    slots: &[Option<DeviceId>],
    hidden: &HashSet<DeviceId>,
) -> Vec<Msg> {
    use super::fullscreen as fs;
    let name = state.display_name(id);
    let caps = tiles.capabilities(id);
    let top = fs::TopInfo {
        slot,
        name: &name,
        state: tile_state,
        resolution,
        recording: state.recordings.get(id).map(|t| t.elapsed()),
    };
    let tool = fs::ToolInfo {
        id,
        can_talk: super::talk::can_talk(caps.as_ref()),
        speaker: super::audio::speaker_button(state, id, tiles.audio(id)),
        presets: caps.as_ref().and_then(|c| c.ptz).is_some_and(|p| p.presets),
    };
    let thumbs: Vec<fs::Thumb> = fs::others(slots, slot, |d| hidden.contains(d))
        .into_iter()
        .map(|(slot, other)| {
            let view = tile::view_now(state, tiles, &other);
            fs::Thumb {
                slot,
                name: state.display_name(&other),
                tone: tile::TileState::of(view.as_ref(), false).tone(),
                texture: mem.textures.get(&other).map(|t| (t.texture_id(), t.size())),
                id: other,
            }
        })
        .collect();
    mem.fullscreen.ptz = caps.as_ref().is_some_and(|c| c.ptz.is_some());
    fs::show(ui, state, parts, &top, &tool, &thumbs, &mut mem.fullscreen)
}

/// Where a tile's own controls go (hover actions, PTZ pad, presets, talk, the zoom pill): the
/// tile, or in fullscreen the picture between the floating bars, so the bars never cover them.
pub fn chrome_rect(tile: egui::Rect, fs: Option<super::fullscreen::Parts>) -> egui::Rect {
    fs.map_or(tile, |p| p.safe.intersect(tile))
}

/// What the zoom pill, its menu and the "Sharp" chip asked for this frame.
#[derive(Debug, Default)]
struct ZoomPillOut {
    /// Reset the zoom back to 1×.
    reset: bool,
    /// A Sharper zoom change.
    msg: Option<Msg>,
}

/// Compact digital-zoom indicator pill at top-right below the tile name bar, with the "Sharp"
/// chip under it. Clicking the pill resets zoom back to 1×; its right-click menu resets the zoom
/// or turns Sharper zoom on and off. Clicking the chip turns Sharper zoom off.
fn zoom_indicator(
    ui: &mut egui::Ui,
    tile_rect: egui::Rect,
    id: &DeviceId,
    zoom: TileZoom,
    setting: SharperZoom,
    chip: Option<super::sharp_chip::SharpChip>,
) -> ZoomPillOut {
    let mut out = ZoomPillOut::default();
    let painter = ui.painter_at(tile_rect);
    let label = zoom.label();
    let galley = painter.layout_no_wrap(label, theme::font(text::CAPTION), color::TEXT);
    let pad = egui::vec2(12.0, 5.0);
    let pill = egui::Rect::from_min_size(
        egui::pos2(
            tile_rect.max.x - space::SM - galley.size().x - pad.x,
            tile_rect.min.y + size::TILE_BAR_H + space::SM,
        ),
        galley.size() + pad,
    );
    let tip = i18n::zoom_reset_tip();
    let pill_id = ui.scope_id().with(("camdeck.tile.zoom", id));
    let resp = ui
        .interact(pill, pill_id, egui::Sense::click())
        .on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    let bg = if resp.hovered() {
        color::BG_ACTIVE
    } else {
        color::SCRIM
    };
    let rr = egui::CornerRadius::same(radius::MD);
    painter.rect_filled(pill, rr, bg);
    if resp.has_focus() {
        painter.rect_stroke(
            pill,
            rr,
            egui::Stroke::new(2.0, theme::dark().accent),
            egui::StrokeKind::Inside,
        );
    }
    painter.galley(pill.min + pad * 0.5, galley, color::TEXT);
    out.reset = resp.clicked();
    let ctx = ui.ctx().clone();
    super::menu::list(
        egui::Popup::context_menu(&resp),
        &ctx,
        ("camdeck.tile.zoom.menu", id),
        |ui| {
            let z = zoom_menu(ui, setting);
            out.reset |= z.reset;
            out.msg = out.msg.take().or(z.msg);
        },
    );
    if let Some(chip) = chip {
        let chip_id = ui.scope_id().with(("camdeck.tile.sharp", id));
        // A clear gap under the pill: the chip's 24 px click target reaches 2 px above it.
        let top = pill.max.y + space::SM;
        let c = super::sharp_chip::show(ui, tile_rect, pill.max.x, top, chip_id, chip);
        if c.clicked() {
            out.msg = Some(Msg::SetSharperZoom(SharperZoom::Off));
            // The chip goes away with Off: keep a keyboard user's focus on the zoom pill
            // instead of losing it.
            if c.has_focus() {
                ui.memory_mut(|m| m.request_focus(pill_id));
            }
        }
    }
    out
}

/// Right-click menu of the zoom pill: reset the zoom, or turn Sharper zoom on or off.
fn zoom_menu(ui: &mut egui::Ui, setting: SharperZoom) -> ZoomPillOut {
    use super::icons::Icon;
    let mut out = ZoomPillOut::default();
    if super::menu::action(ui, Icon::Refresh, i18n::t(i18n::Key::ZoomMenuReset)).clicked() {
        out.reset = true;
    }
    let on = setting == SharperZoom::Auto;
    let label = i18n::t(i18n::Key::SettingsSharperZoom);
    if super::menu::choice_action(ui, Icon::Eye, label, on).clicked() {
        let next = if on {
            SharperZoom::Off
        } else {
            SharperZoom::Auto
        };
        out.msg = Some(Msg::SetSharperZoom(next));
    }
    out
}

/// Right-click menu of a filled tile: "Gỡ khỏi lưới" empties the slot and keeps the camera.
/// It shows the "Camera removed" toast with Undo, like the remove button on the tile.
fn tile_menu(ui: &mut egui::Ui, page: usize, slot: usize, device: &DeviceId) -> Option<Msg> {
    let btn = super::menu::item(ui, i18n::remove_from_grid());
    btn.clicked()
        .then(|| super::tile_undo::remove(ui.ctx(), page, slot, device))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Duration;

    use super::*;

    /// One headless frame with the pointer at `at`, pressed or released.
    pub(crate) fn click_frame(at: egui::Pos2, pressed: bool) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events: vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..egui::RawInput::default()
        }
    }

    fn esc() -> egui::RawInput {
        egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        }
    }

    #[test]
    fn esc_leaves_fullscreen_unless_a_popup_holds_it() {
        let (a, b) = (dev(0), dev(1));
        let mut state = crate::ui::shell::tests::state_with(&[(&a, "Gate"), (&b, "Shed")], false);
        crate::state::update(&mut state, Msg::ToggleFullscreen(1));
        assert_eq!(state.fullscreen, Some(1));
        let ctx = egui::Context::default();
        let mut got = None;
        theme::run_headless(&ctx, esc(), |ui| {
            got = escape_fullscreen(ui.ctx(), &state, false);
        });
        assert!(matches!(got, Some(Msg::ToggleFullscreen(1))), "{got:?}");
        crate::state::update(&mut state, got.take().unwrap());
        assert_eq!(state.fullscreen, None, "Esc is back to the grid");

        // A popup that was open takes the key; so does a grid with nothing fullscreen.
        crate::state::update(&mut state, Msg::ToggleFullscreen(1));
        theme::run_headless(&ctx, esc(), |ui| {
            got = escape_fullscreen(ui.ctx(), &state, true);
        });
        assert!(got.is_none(), "{got:?}");
        crate::state::update(&mut state, Msg::ToggleFullscreen(1));
        theme::run_headless(&ctx, esc(), |ui| {
            got = escape_fullscreen(ui.ctx(), &state, false);
        });
        assert!(got.is_none(), "{got:?}");
    }

    #[test]
    fn tile_menu_removes_the_camera_from_its_slot() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut area = egui::Rect::NOTHING;
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let _ = tile_menu(ui, 1, 3, &dev(0));
            area = ui.min_rect();
        });
        assert!(area.is_positive(), "the menu draws an entry");
        let mut got = Vec::new();
        for pressed in [true, false] {
            theme::run_headless(&ctx, click_frame(area.center(), pressed), |ui| {
                got.extend(tile_menu(ui, 1, 3, &dev(0)));
            });
        }
        assert!(matches!(
            got.as_slice(),
            [Msg::AssignTile {
                page: 1,
                slot: 3,
                device: None
            }]
        ));
    }

    fn dev(i: usize) -> DeviceId {
        DeviceId::lan(&format!("cam-{i}"))
    }

    /// Two G4 pages filled with devices 0..8.
    fn two_pages() -> Layout {
        Layout {
            grid: Grid::G4,
            pages: vec![
                (0..4).map(|i| Some(dev(i))).collect(),
                (4..8).map(|i| Some(dev(i))).collect(),
            ],
            ..Layout::default()
        }
    }

    #[test]
    fn bridge_tile_hidden_when_serial_matches_lan() {
        let lan = vec!["ABC123".to_string(), "  xyz9 ".to_string()];
        assert!(hidden_by_lan(Some("abc123"), &lan));
        assert!(hidden_by_lan(Some("XYZ9"), &lan));
        assert!(!hidden_by_lan(Some("OTHER"), &lan));
        // Unknown serial on either side never hides a tile.
        assert!(!hidden_by_lan(None, &lan));
        assert!(!hidden_by_lan(Some("ABC123"), &[]));
        assert!(!hidden_by_lan(Some(""), &["".to_string()]));
    }

    fn visible(map: &HashMap<DeviceId, bool>) -> Vec<DeviceId> {
        let mut v: Vec<DeviceId> = map
            .iter()
            .filter(|(_, v)| **v)
            .map(|(id, _)| id.clone())
            .collect();
        v.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        v
    }

    #[test]
    fn visible_set_for_page() {
        let map = visibility(&two_pages(), 1, None, false);
        assert_eq!(map.len(), 8, "every layout device gets a value");
        assert_eq!(visible(&map), (4..8).map(dev).collect::<Vec<_>>());
    }

    #[test]
    fn fullscreen_hides_others() {
        let map = visibility(&two_pages(), 0, Some(2), false);
        assert_eq!(visible(&map), vec![dev(2)]);
    }

    #[test]
    fn minimised_hides_all() {
        let map = visibility(&two_pages(), 0, None, true);
        assert!(visible(&map).is_empty());
    }

    /// A tile source that records what the grid tells it.
    #[derive(Default)]
    struct Rec {
        visible: std::sync::Mutex<Vec<(DeviceId, bool)>>,
        taken: std::sync::Mutex<Vec<DeviceId>>,
        /// Hand out a small decoded frame from `take_frame` instead of none.
        frames: bool,
        /// The crop the handed-out frames carry; `None` is the full frame.
        frame_crop: Option<camdeck_core::frame::CropRect>,
        zoom_crops: std::sync::Mutex<Vec<(DeviceId, camdeck_core::frame::CropRect, bool)>>,
    }

    impl Rec {
        fn visible(&self) -> Vec<(DeviceId, bool)> {
            self.visible.lock().unwrap().clone()
        }
        fn taken(&self) -> Vec<DeviceId> {
            self.taken.lock().unwrap().clone()
        }
        fn zoom_crops(&self) -> Vec<(DeviceId, camdeck_core::frame::CropRect, bool)> {
            self.zoom_crops.lock().unwrap().clone()
        }
    }

    impl TileSource for Rec {
        fn view(&self, _id: &DeviceId) -> Option<TileView> {
            None
        }
        fn take_frame(&self, id: &DeviceId) -> Option<camdeck_core::frame::DecodedFrame> {
            self.taken.lock().unwrap().push(id.clone());
            self.frames.then(|| {
                let pool = camdeck_core::frame::BufPool::new(2);
                let (v, stride) = crate::detect::testutil::solid(64, 32, [9, 9, 9]);
                let mut data = pool.get(v.len());
                data.copy_from_slice(&v);
                camdeck_core::frame::DecodedFrame {
                    seq: 0,
                    width: 64,
                    height: 32,
                    stride: stride as u32,
                    crop: self
                        .frame_crop
                        .unwrap_or(camdeck_core::frame::CropRect::FULL),
                    data,
                }
            })
        }
        fn set_visible(&self, id: &DeviceId, visible: bool) {
            self.visible.lock().unwrap().push((id.clone(), visible));
        }
        fn set_zoom_crop(&self, id: &DeviceId, crop: camdeck_core::frame::CropRect, sharp: bool) {
            self.zoom_crops
                .lock()
                .unwrap()
                .push((id.clone(), crop, sharp));
        }
        fn set_target(&self, _id: &DeviceId, _size: TileSize) {}
        fn capabilities(&self, _id: &DeviceId) -> Option<Capabilities> {
            None
        }
    }

    /// Two cameras on one page, Eco on, local detection on cam-0 only.
    fn eco_state() -> (AppState, DeviceId, DeviceId) {
        use camdeck_config::model::{CameraDetection, DetectMode};
        let (watched, plain) = (dev(0), dev(1));
        let mut st =
            super::super::shell::tests::state_with(&[(&watched, "Gate"), (&plain, "Shed")], false);
        st.settings.eco = true;
        st.settings.detection.enabled = true;
        st.settings.detection.set_camera(
            &watched,
            CameraDetection {
                mode: DetectMode::Objects,
                ..CameraDetection::default()
            },
        );
        (st, watched, plain)
    }

    const HIDDEN: eco::Window = eco::Window {
        hidden: true,
        unfocused: true,
    };

    #[test]
    fn a_hidden_eco_window_keeps_only_the_detection_camera_streaming() {
        let (st, watched, plain) = eco_state();
        let (tiles, mut mem) = (Rec::default(), GridMemory::default());
        let msgs = background(&st, &tiles, &mut mem, HIDDEN, &egui::Context::default());
        assert!(msgs.is_empty(), "nothing to report yet: {msgs:?}");
        let mut seen = tiles.visible();
        seen.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
        assert_eq!(seen, vec![(watched.clone(), true), (plain.clone(), false)]);
        assert!(mem.shown(&watched) && !mem.shown(&plain));
        assert_eq!(
            tiles.taken(),
            vec![watched],
            "only the detection camera's frames are taken, and they are not uploaded"
        );
        // A second pass changes nothing: the tiles are told only on change.
        background(&st, &tiles, &mut mem, HIDDEN, &egui::Context::default());
        assert_eq!(tiles.visible().len(), 2);
    }

    /// Regression: the hidden, non-Eco path offered frames without the camera's view, so the
    /// preset's detection area and the settle after a move were ignored there.
    #[test]
    fn a_hidden_window_with_eco_off_offers_frames_with_the_camera_view() {
        let (mut st, watched, _) = eco_state();
        st.settings.eco = false;
        st.ptz_moves.insert(watched.clone(), 7);
        let tiles = Rec {
            frames: true,
            ..Rec::default()
        };
        let mut mem = GridMemory::default();
        background_detect(&st, &tiles, &mut mem, &egui::Context::default());
        assert_eq!(tiles.taken(), vec![watched.clone()]);
        assert_eq!(
            mem.detect.settle_moves(&watched),
            Some(7),
            "the frame went in with `state.detect_view`, not a default view"
        );
    }

    #[test]
    fn a_grid_frame_offer_installs_its_story_wakeup_before_submission() {
        let (mut st, watched, _) = eco_state();
        st.settings.eco = false;
        st.settings.detection.story_tracking = true;
        let tiles = Rec {
            frames: true,
            ..Rec::default()
        };
        let mut mem = GridMemory::default();
        let ctx = egui::Context::default();
        let delays = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded = std::sync::Arc::clone(&delays);
        ctx.set_request_repaint_callback(move |info| recorded.lock().unwrap().push(info.delay));

        feed_detection(&st, &tiles, &mut mem, &watched, &ctx);
        mem.detect
            .push_outcome_for_test(crate::detect::worker::Outcome {
                id: watched,
                at: Instant::now(),
                mode: camdeck_config::model::DetectMode::Objects,
                detections: Vec::new(),
                preview: None,
                scene_jump: false,
                story: Some(crate::story::tests::feed_of(&[
                    crate::story::tests::person_at(0.2),
                ])),
            });

        assert!(
            delays
                .lock()
                .unwrap()
                .iter()
                .any(|delay| *delay <= Duration::from_millis(1)),
            "queued story data wakes the UI without another frame or poll"
        );
        mem.detect.shutdown();
    }

    /// A decode crop that is on: the tile zoomed 3x, past the debounce.
    fn zoomed_crop() -> (
        super::super::zoom::DecodeCrop,
        camdeck_core::frame::CropRect,
    ) {
        let z = super::super::zoom::TileZoom {
            scale: 3.0,
            center: egui::vec2(0.5, 0.5),
        };
        let start = std::time::Instant::now();
        let mut dc = super::super::zoom::DecodeCrop::default();
        dc.update(z, true, true, start);
        let (crop, _) = dc
            .update(z, true, true, start + std::time::Duration::from_millis(150))
            .unwrap();
        assert!(!crop.is_full());
        (dc, crop)
    }

    /// QC regression: the hidden paths fed detection a frame still cropped for a zoomed tile,
    /// so it missed motion outside the crop and put the boxes in the wrong place.
    #[test]
    fn a_hidden_window_never_offers_a_cropped_frame_to_detection() {
        let (mut st, watched, _) = eco_state();
        let (_, crop) = zoomed_crop();
        let tiles = Rec {
            frames: true,
            frame_crop: Some(crop),
            ..Rec::default()
        };
        // Eco on, hidden.
        let mut mem = GridMemory::default();
        background(&st, &tiles, &mut mem, HIDDEN, &egui::Context::default());
        assert_eq!(tiles.taken(), vec![watched.clone()]);
        assert_eq!(
            mem.detect.settle_moves(&watched),
            None,
            "the cropped frame was dropped"
        );
        // Eco off, hidden in the tray.
        st.settings.eco = false;
        let mut mem = GridMemory::default();
        background_detect(&st, &tiles, &mut mem, &egui::Context::default());
        assert_eq!(tiles.taken().len(), 2);
        assert_eq!(
            mem.detect.settle_moves(&watched),
            None,
            "the cropped frame was dropped"
        );
    }

    /// QC regression: `show_with` is what puts a zoomed decoder back on the full frame when
    /// detection turns on, and it does not run while the window is hidden, so detection got
    /// only cropped frames (all dropped) for as long as the window stayed hidden.
    #[test]
    fn a_hidden_window_puts_a_zoomed_detection_camera_back_on_the_full_frame() {
        use camdeck_core::frame::CropRect;
        for eco in [true, false] {
            let (mut st, watched, plain) = eco_state();
            st.settings.eco = eco;
            let tiles = Rec::default();
            let mut mem = GridMemory::default();
            mem.crops.insert(watched.clone(), zoomed_crop().0);
            mem.crops.insert(plain.clone(), zoomed_crop().0);
            let run = |mem: &mut GridMemory| {
                if eco {
                    background(&st, &tiles, mem, HIDDEN, &egui::Context::default())
                } else {
                    background_detect(&st, &tiles, mem, &egui::Context::default())
                }
            };
            run(&mut mem);
            assert_eq!(
                tiles.zoom_crops(),
                vec![(watched.clone(), CropRect::FULL, false)],
                "eco {eco}: only the detecting camera is reset, the other keeps its crop"
            );
            // Told once, not every pass.
            run(&mut mem);
            assert_eq!(tiles.zoom_crops().len(), 1, "eco {eco}");
        }
    }

    /// Regression: playback hid the tiles behind the grid memory's back, so closing it while
    /// the Eco window was hidden left the detection camera stopped.
    #[test]
    fn closing_playback_in_a_hidden_eco_window_restarts_the_detection_camera() {
        let (mut st, watched, plain) = eco_state();
        let (tiles, mut mem) = (Rec::default(), GridMemory::default());
        background(&st, &tiles, &mut mem, HIDDEN, &egui::Context::default());
        st.playback = Some(super::super::shell::tests::playback_of(&watched));
        mem.hide_all(&tiles, &st);
        assert!(!mem.shown(&watched) && !mem.shown(&plain));
        st.playback = None;
        background(&st, &tiles, &mut mem, HIDDEN, &egui::Context::default());
        assert!(mem.shown(&watched), "the detection camera streams again");
        assert_eq!(tiles.visible().last(), Some(&(watched, true)));
    }

    #[test]
    fn detection_off_stops_every_stream_of_a_hidden_eco_window() {
        let (mut st, watched, plain) = eco_state();
        st.settings.detection.enabled = false;
        let (tiles, mut mem) = (Rec::default(), GridMemory::default());
        background(&st, &tiles, &mut mem, HIDDEN, &egui::Context::default());
        assert!(!mem.shown(&watched) && !mem.shown(&plain));
        assert!(tiles.taken().is_empty());
    }

    #[test]
    fn a_detection_camera_off_the_current_page_is_not_kept_awake() {
        let (mut st, watched, _) = eco_state();
        st.layout.pages = vec![Vec::new(), vec![Some(watched.clone())]];
        st.page = 0;
        let (tiles, mut mem) = (Rec::default(), GridMemory::default());
        background(&st, &tiles, &mut mem, HIDDEN, &egui::Context::default());
        assert!(!mem.shown(&watched), "it is not on the visible page");
    }

    #[test]
    fn device_on_two_pages_is_visible_if_either_is_shown() {
        let mut layout = two_pages();
        layout.pages[1][3] = Some(dev(0));
        let map = visibility(&layout, 0, None, false);
        assert_eq!(map.get(&dev(0)), Some(&true));
    }

    #[test]
    fn stream_chooser_sends_only_on_change() {
        let mut c = Choosers::default();
        let id = dev(0);
        let t0 = Instant::now();
        let want = || {
            want_stream(
                LayoutKind::Four,
                300,
                None,
                None,
                None,
                LiveQuality::Auto,
                false,
            )
        };
        let mut sent = Vec::new();
        for ms in [0, 600, 1200, 1800] {
            sent.extend(c.observe(&id, want(), t0 + Duration::from_millis(ms)));
        }
        assert_eq!(sent.len(), 1, "same tile size gives one StreamChosen");
        assert!(matches!(&sent[0], Msg::StreamChosen(d, StreamId::Main) if d == &id));

        // A real change (9-up wants the sub stream) is sent once it is stable.
        let has_sub = |kind| {
            let cam = CameraView {
                sub_path: Some("/sub".into()),
                ..camera(&id)
            };
            want_stream(kind, 300, None, None, Some(&cam), LiveQuality::Auto, false)
        };
        let t1 = t0 + Duration::from_secs(3);
        assert!(c.observe(&id, has_sub(LayoutKind::Nine), t1).is_none());
        let m = c.observe(&id, has_sub(LayoutKind::Nine), t1 + STABLE_FOR);
        assert!(matches!(m, Some(Msg::StreamChosen(_, StreamId::Sub))));
    }

    #[test]
    fn a_chosen_live_quality_overrides_the_tile_size_rule() {
        let id = dev(0);
        let with_sub = CameraView {
            sub_path: Some("/sub".into()),
            ..camera(&id)
        };
        let no_sub = camera(&id);
        let want =
            |kind, cam: &CameraView, q| want_stream(kind, 300, None, None, Some(cam), q, false);
        // Nine tiles would pick the sub stream; High forces the main stream.
        assert_eq!(
            want(LayoutKind::Nine, &with_sub, LiveQuality::Auto),
            StreamId::Sub
        );
        assert_eq!(
            want(LayoutKind::Nine, &with_sub, LiveQuality::High),
            StreamId::Main
        );
        // A single tile would pick main; Smooth forces the sub stream.
        assert_eq!(
            want(LayoutKind::One, &with_sub, LiveQuality::Auto),
            StreamId::Main
        );
        assert_eq!(
            want(LayoutKind::One, &with_sub, LiveQuality::Smooth),
            StreamId::Sub
        );
        // A camera without a sub stream stays on main whatever was chosen.
        assert_eq!(
            want(LayoutKind::Nine, &no_sub, LiveQuality::Smooth),
            StreamId::Main
        );
    }

    #[test]
    fn eco_makes_auto_the_sub_stream_and_respects_an_explicit_quality() {
        let id = dev(0);
        let with_sub = CameraView {
            sub_path: Some("/sub".into()),
            ..camera(&id)
        };
        let no_sub = camera(&id);
        let eco =
            |kind, cam: &CameraView, q| want_stream(kind, 2000, None, None, Some(cam), q, true);
        let normal =
            |kind, cam: &CameraView, q| want_stream(kind, 2000, None, None, Some(cam), q, false);
        // Without Eco, one-up and fullscreen play main on Auto.
        for kind in [LayoutKind::One, LayoutKind::Fullscreen, LayoutKind::Four] {
            assert_eq!(
                normal(kind, &with_sub, LiveQuality::Auto),
                StreamId::Main,
                "{kind:?}"
            );
            // With Eco, every layout plays the sub stream on Auto, fullscreen included.
            assert_eq!(
                eco(kind, &with_sub, LiveQuality::Auto),
                StreamId::Sub,
                "{kind:?}"
            );
            // An explicit pick wins over Eco in both directions.
            assert_eq!(
                eco(kind, &with_sub, LiveQuality::High),
                StreamId::Main,
                "{kind:?}"
            );
            assert_eq!(
                eco(kind, &with_sub, LiveQuality::Smooth),
                StreamId::Sub,
                "{kind:?}"
            );
            // A camera without a sub stream has nothing cheaper to play.
            assert_eq!(
                eco(kind, &no_sub, LiveQuality::Auto),
                StreamId::Main,
                "{kind:?}"
            );
        }
    }

    #[test]
    fn layout_kind_follows_grid_and_fullscreen() {
        assert_eq!(layout_kind(Grid::G1, false), LayoutKind::One);
        assert_eq!(layout_kind(Grid::G4, false), LayoutKind::Four);
        assert_eq!(layout_kind(Grid::G9, false), LayoutKind::Nine);
        assert_eq!(layout_kind(Grid::G16, false), LayoutKind::Sixteen);
        assert_eq!(layout_kind(Grid::G16, true), LayoutKind::Fullscreen);
    }

    #[test]
    fn grid_columns() {
        assert_eq!([1, 4, 9, 16].map(cols), [1, 2, 3, 4]);
    }

    #[test]
    fn in_fullscreen_the_tile_controls_sit_between_the_floating_bars() {
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
        assert_eq!(
            chrome_rect(area, None),
            area,
            "a grid tile keeps its own rect"
        );
        let p = super::super::fullscreen::parts(area);
        let r = chrome_rect(p.tile, Some(p));
        assert_eq!(r, p.safe);
        assert!(!r.intersects(p.top.shrink(0.5)) && !r.intersects(p.bottom.shrink(0.5)));
        // The PTZ pad sits at the chrome rect's bottom right, so it clears the bottom strip.
        let pad = super::super::ptz::pad_radius(r);
        assert!(r.max.y - pad >= p.top.max.y && r.max.y <= p.bottom.min.y);
    }

    /// The union of the cells must be exactly `area`: nothing left over at any edge.
    fn assert_fills(area: egui::Rect, cells: &[(usize, egui::Rect)]) {
        let union = cells
            .iter()
            .fold(egui::Rect::NOTHING, |acc, (_, r)| acc.union(*r));
        assert!(
            (union.min - area.min).length() < 1e-3,
            "{union:?} vs {area:?}"
        );
        assert!(
            (union.max - area.max).length() < 1e-3,
            "{union:?} vs {area:?}"
        );
    }

    #[test]
    fn tile_rects_fill_a_wide_area_and_the_fullscreen_slot() {
        let area = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1204.0, 604.0));
        let r = tile_rects(area, Grid::G4, None);
        assert_eq!(r.len(), 4);
        assert_fills(area, &r);
        let (w, h) = ((1204.0 - GAP) / 2.0, (604.0 - GAP) / 2.0);
        for (_, rect) in &r {
            assert!((rect.width() - w).abs() < 1e-3 && (rect.height() - h).abs() < 1e-3);
        }
        assert_eq!(r[0].1.min, egui::pos2(0.0, 0.0));
        assert!((r[1].1.min.x - (w + GAP)).abs() < 1e-3);
        assert!((r[3].1.min.y - (h + GAP)).abs() < 1e-3);
        assert_eq!(tile_rects(area, Grid::G4, Some(1)), vec![(1, area)]);
    }

    #[test]
    fn tile_rects_fill_a_tall_area_with_no_strip_at_the_bottom() {
        // 928 wide, very tall window: three rows reach the bottom edge (the 0.5.0 bug left a strip).
        let area = egui::Rect::from_min_size(egui::pos2(10.0, 8.0), egui::vec2(928.0, 2000.0));
        let r = tile_rects(area, Grid::G9, None);
        assert_eq!(r.len(), 9);
        assert_fills(area, &r);
        assert_eq!(r[0].1.min, egui::pos2(10.0, 8.0));
        assert!((r[0].1.width() - (928.0 - 2.0 * GAP) / 3.0).abs() < 1e-3);
        assert!((r[0].1.height() - (2000.0 - 2.0 * GAP) / 3.0).abs() < 1e-3);
        assert!((r[1].1.min.x - r[0].1.max.x - GAP).abs() < 1e-3);
        assert!((r[3].1.min.y - r[0].1.max.y - GAP).abs() < 1e-3);
        assert!((r[8].1.max.y - area.max.y).abs() < 1e-3);
    }

    #[test]
    fn tile_rects_of_a_collapsed_area_do_not_go_negative() {
        let area = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(4.0, 4.0));
        for (_, rect) in tile_rects(area, Grid::G16, None) {
            assert!(rect.width() >= 0.0 && rect.height() >= 0.0);
        }
    }

    #[test]
    fn the_picture_is_fitted_and_centred_in_its_cell() {
        let cell = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(400.0, 600.0));
        // 16:9 frame in a tall cell: full width, bars above and below, centred.
        let p = picture_rect(cell, Some((1920, 1080)));
        assert!((p.width() - 400.0).abs() < 1e-3);
        assert!((p.width() / p.height() - 16.0 / 9.0).abs() < 1e-3);
        assert!((p.center() - cell.center()).length() < 1e-3);
        assert!(cell.contains_rect(p));
        // The same frame in a wide cell: full height, bars at the sides.
        let wide = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1000.0, 300.0));
        let p = picture_rect(wide, Some((1920, 1080)));
        assert!((p.height() - 300.0).abs() < 1e-3);
        assert!((p.center() - wide.center()).length() < 1e-3);
        // A 4:3 camera keeps its own shape.
        let p = picture_rect(wide, Some((640, 480)));
        assert!((p.width() / p.height() - 4.0 / 3.0).abs() < 1e-3);
        // No frame yet, or the 1x1 placeholder: the whole cell.
        assert_eq!(picture_rect(cell, None), cell);
        assert_eq!(picture_rect(cell, Some((1, 1))), cell);
    }

    #[test]
    fn overlays_map_through_the_picture_rect_not_the_cell() {
        use super::super::zoom::{TileZoom, screen_to_video, video_to_screen};
        let cell = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 600.0));
        let pic = picture_rect(cell, Some((1920, 1080)));
        let zoom = TileZoom::default();
        // The picture's centre is the frame's centre, and its corners are the frame's corners.
        let (cx, cy) = screen_to_video(pic.center(), pic, zoom).expect("centre is inside");
        assert!((cx - 0.5).abs() < 1e-3 && (cy - 0.5).abs() < 1e-3);
        let (x, y) = screen_to_video(pic.min + egui::vec2(0.5, 0.5), pic, zoom).expect("corner");
        assert!(x < 0.01 && y < 0.01);
        // A click on a black bar (inside the cell, outside the picture) hits nothing.
        let bar = egui::pos2(cell.center().x, cell.min.y + 5.0);
        assert!(cell.contains(bar) && !pic.contains(bar));
        assert_eq!(screen_to_video(bar, pic, zoom), None);
        // Mapping back lands on the picture, never on a bar.
        let back = video_to_screen(0.0, 0.0, pic, zoom).expect("top left");
        assert!((back - pic.min).length() < 1e-3);
        // The detection box of the whole frame covers exactly the picture.
        let full = super::super::detect_overlay::to_screen(
            crate::detect::NormRect::new(0.0, 0.0, 1.0, 1.0),
            pic,
            zoom,
        );
        assert_eq!(full, Some(pic));
    }

    /// Regression (0.5.1): the decoder target was the fitted picture, which follows the decoded
    /// size. The decoder rounds that size a pixel differently from frame to frame, so the target
    /// and the picture went back and forth and the live picture shook.
    #[test]
    fn the_decoder_target_does_not_follow_the_decoded_size() {
        let cell = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(160.0, 150.0));
        let (first, _) = stream_sizes(cell, None, 1.25);
        for texture in [(199, 112), (200, 112), (1920, 1080), (704, 576)] {
            let (target, _) = stream_sizes(cell, Some(texture), 1.25);
            assert_eq!(target, first, "texture {texture:?}");
        }
        assert_eq!(first, physical_size(cell, 1.25));
    }

    #[test]
    fn the_stream_choice_follows_the_shown_picture_not_the_bars() {
        // A 16:9 picture in a tall 400x600 cell is 400x225 points, not 400x600.
        let cell = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 600.0));
        assert_eq!(stream_sizes(cell, Some((1920, 1080)), 1.0).1, 225);
        assert_eq!(stream_sizes(cell, None, 1.0).1, 600);
        assert_eq!(
            stream_sizes(cell, Some((1920, 1080)), 1.0).0,
            TileSize { w: 400, h: 600 }
        );
    }

    #[test]
    fn physical_size_scales_by_dpi() {
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 300.0));
        assert_eq!(physical_size(rect, 1.5), TileSize { w: 600, h: 450 });
        assert_eq!(
            physical_size(egui::Rect::NOTHING, 1.0),
            TileSize {
                w: MIN_TARGET_PX,
                h: MIN_TARGET_PX
            }
        );
    }

    fn camera(id: &DeviceId) -> CameraView {
        CameraView {
            id: id.clone(),
            name: "Cổng".into(),
            provider: camdeck_core::ids::ProviderId::lan(),
            preset: camdeck_core::ids::PresetKey::new("generic"),
            host: "127.0.0.1".into(),
            rtsp_port: 554,
            onvif_port: 80,
            username: None,
            main_path: Some("/main".into()),
            sub_path: None,
            needs_secret: false,
        }
    }
}

#[cfg(test)]
mod zoom_pill_tests {
    use egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    use super::super::sharp_chip::SharpChip;
    use super::*;

    /// What the pill harness keeps: the setting, whether the shader works and every reset.
    struct Pill {
        setting: SharperZoom,
        shader_ok: bool,
        resets: usize,
    }

    fn pill_harness(setting: SharperZoom, shader_ok: bool) -> Harness<'static, Pill> {
        i18n::set_lang(i18n::Lang::En);
        let mut h = Harness::builder()
            .with_size(egui::vec2(480.0, 320.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui_state(
                |ui, p: &mut Pill| {
                    let id = DeviceId::lan("cam-1");
                    let zoom = TileZoom {
                        scale: 2.0,
                        ..TileZoom::default()
                    };
                    let chip = SharpChip::of(p.setting, zoom.is_zoomed(), p.shader_ok, false);
                    let tile =
                        egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(400.0, 240.0));
                    let out = zoom_indicator(ui, tile, &id, zoom, p.setting, chip);
                    p.resets += usize::from(out.reset);
                    if let Some(Msg::SetSharperZoom(mode)) = out.msg {
                        p.setting = mode;
                    }
                },
                Pill {
                    setting,
                    shader_ok,
                    resets: 0,
                },
            );
        h.run();
        h
    }

    fn sharp() -> &'static str {
        SharpChip::On.label()
    }

    #[test]
    fn the_sharp_chip_shows_with_auto_and_a_click_turns_it_off() {
        let mut h = pill_harness(SharperZoom::Auto, true);
        let chip = h.get_by_role_and_label(Role::Button, sharp());
        let pill = h
            .get_by_role_and_label(Role::Button, i18n::zoom_reset_tip())
            .rect();
        let r = chip.rect();
        assert!(r.min.y >= pill.max.y, "chip under the pill: {r:?} {pill:?}");
        assert!(r.height() >= 24.0, "24 px click target: {r:?}");
        assert!(
            (r.max.x - pill.max.x).abs() < 0.5,
            "right-aligned: {r:?} {pill:?}"
        );
        chip.click();
        h.run();
        assert_eq!(h.state().setting, SharperZoom::Off);
        assert!(h.query_by_label(sharp()).is_none(), "chip hides once Off");
        assert_eq!(h.state().resets, 0, "the chip does not reset the zoom");
    }

    #[test]
    fn no_chip_while_off_and_the_pill_menu_turns_it_back_on() {
        let mut h = pill_harness(SharperZoom::Off, true);
        assert!(h.query_by_label(sharp()).is_none());
        h.get_by_role_and_label(Role::Button, i18n::zoom_reset_tip())
            .click_secondary();
        h.run();
        let item = h.get_by_role_and_label(
            Role::MenuItemCheckBox,
            i18n::t(i18n::Key::SettingsSharperZoom),
        );
        assert_eq!(
            item.accesskit_node().toggled(),
            Some(egui::accesskit::Toggled::False)
        );
        item.click();
        h.run();
        assert_eq!(h.state().setting, SharperZoom::Auto);
        h.run();
        h.get_by_role_and_label(Role::Button, sharp());
    }

    #[test]
    fn the_pill_menu_resets_the_zoom() {
        let mut h = pill_harness(SharperZoom::Auto, true);
        h.get_by_role_and_label(Role::Button, i18n::zoom_reset_tip())
            .click_secondary();
        h.run();
        h.get_by_role_and_label(Role::MenuItem, i18n::t(i18n::Key::ZoomMenuReset))
            .click();
        h.run();
        assert_eq!(h.state().resets, 1);
        assert_eq!(h.state().setting, SharperZoom::Auto);
    }

    #[test]
    fn a_failed_shader_says_so_on_the_chip() {
        let h = pill_harness(SharperZoom::Auto, false);
        assert!(h.query_by_label(sharp()).is_none());
        h.get_by_role_and_label(Role::Button, SharpChip::DecodeOnly.label());
    }

    #[test]
    fn the_chip_is_reachable_from_the_keyboard() {
        let mut h = pill_harness(SharperZoom::Auto, true);
        for _ in 0..2 {
            h.key_press(egui::Key::Tab);
            h.run();
        }
        let focused = h
            .query_all_by_role(Role::Button)
            .find(|n| n.accesskit_node().is_focused())
            .and_then(|n| n.accesskit_node().label());
        assert_eq!(focused.as_deref(), Some(sharp()));
        h.key_press(egui::Key::Enter);
        h.run();
        assert_eq!(h.state().setting, SharperZoom::Off);
        assert!(
            h.get_by_role_and_label(Role::Button, i18n::zoom_reset_tip())
                .is_focused(),
            "the focus stays on the zoom pill once the chip is gone"
        );
    }
}
