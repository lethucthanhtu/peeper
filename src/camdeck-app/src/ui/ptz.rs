//! UI: PTZ overlay of one tile.
//!
//! A round pad (bottom-right of the tile, shown on hover) and the keyboard (arrows, `+`/`-`
//! for zoom) drive continuous PTZ. A press sends `Move`, holding repeats it every [`REPEAT`]
//! (each repeat is one bounded `continuous_move` in wiring), and release sends `Stop`. If the
//! app loses focus egui clears the held keys, which sends `Stop`; the move timeout stops the
//! camera otherwise. The speed pill picks how fast the camera turns.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use eframe::egui::accesskit::Role as AkRole;
use eframe::egui::{self, Align, CornerRadius, Layout, Rect, Stroke, Vec2};

use camdeck_config::model::PresetViewMode;
use camdeck_core::caps::Capabilities;
use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::traits::{Preset, PtzVelocity};

mod failure;
mod preset_delete;

use super::grid::OverlayCtx;
use super::icons::{self, Icon};
use super::menu;
use super::theme::{self, color, radius, size, space, text};
use super::zoom::{TileZoom, screen_to_video, video_to_screen};
use crate::i18n::{self, Key};
use crate::preset_thumbs::PresetThumbCache;
use crate::state::{AppState, Msg, PtzCmd};

/// How often a held direction is sent again.
pub const REPEAT: Duration = Duration::from_millis(500);

/// Minimum interval between consecutive tap-to-point commands per tile.
pub const POINT_RATE_LIMIT: Duration = Duration::from_millis(500);

/// How long the tap-to-point visual click marker stays visible.
pub const POINT_MARKER_TTL: Duration = Duration::from_millis(800);

/// Speed on every axis before the user picks another.
pub const SPEED: f32 = 0.5;

/// Directions held by the keyboard or the pad.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeldKeys {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    pub zoom_in: bool,
    pub zoom_out: bool,
}

impl HeldKeys {
    fn union(self, o: HeldKeys) -> HeldKeys {
        HeldKeys {
            up: self.up || o.up,
            down: self.down || o.down,
            left: self.left || o.left,
            right: self.right || o.right,
            zoom_in: self.zoom_in || o.zoom_in,
            zoom_out: self.zoom_out || o.zoom_out,
        }
    }
}

/// How fast the pad and the arrow keys turn the camera.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PtzSpeed {
    Slow,
    #[default]
    Medium,
    Fast,
}

impl PtzSpeed {
    pub fn value(self) -> f32 {
        match self {
            PtzSpeed::Slow => 0.25,
            PtzSpeed::Medium => SPEED,
            PtzSpeed::Fast => 1.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PtzSpeed::Slow => i18n::t(i18n::Key::PtzSpeedSlow),
            PtzSpeed::Medium => i18n::t(i18n::Key::PtzSpeedMedium),
            PtzSpeed::Fast => i18n::t(i18n::Key::PtzSpeedFast),
        }
    }

    pub fn next(self) -> PtzSpeed {
        match self {
            PtzSpeed::Slow => PtzSpeed::Medium,
            PtzSpeed::Medium => PtzSpeed::Fast,
            PtzSpeed::Fast => PtzSpeed::Slow,
        }
    }
}

/// Which tile the arrow keys drive: the one under the pointer, else the selected one.
pub fn keyboard_target(hovered: Option<usize>, selected: Option<usize>) -> Option<usize> {
    hovered.or(selected)
}

/// The direction of a press on the round pad. `offset` is from the pad centre (egui y points
/// down); the centre 30 % of the radius moves nothing. Eight sectors, so a press between two
/// arrows moves diagonally.
pub fn pad_direction(offset: Vec2, radius: f32) -> HeldKeys {
    const DEAD_ZONE: f32 = 0.3;
    if radius <= 0.0 || offset.length() < radius * DEAD_ZONE {
        return HeldKeys::default();
    }
    let angle = (-offset.y).atan2(offset.x); // counter-clockwise from the right, y up
    let sector = ((angle / std::f32::consts::FRAC_PI_4).round() as i32).rem_euclid(8);
    let (right, up, left, down) = match sector {
        0 => (true, false, false, false),
        1 => (true, true, false, false),
        2 => (false, true, false, false),
        3 => (false, true, true, false),
        4 => (false, false, true, false),
        5 => (false, false, true, true),
        6 => (false, false, false, true),
        _ => (true, false, false, true),
    };
    HeldKeys {
        up,
        down,
        left,
        right,
        ..HeldKeys::default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PtzControls {
    pub arrows: bool,
    pub presets: bool,
    pub tap_to_point: bool,
}

pub fn ptz_controls(caps: &Capabilities) -> PtzControls {
    caps.ptz.map_or_else(PtzControls::default, |p| PtzControls {
        arrows: p.continuous,
        presets: p.presets,
        tap_to_point: p.tap_to_point,
    })
}

/// Validates and maps a click on a tile for tap-to-point PTZ.
///
/// Returns normalized `(x, y)` in `0.0..=1.0` only when tap-to-point mode is active, the
/// camera supports it, the per-tile [`POINT_RATE_LIMIT`] has elapsed, and `click` falls
/// inside the fitted `video_rect` (mapped through `zoom`).
pub fn try_tap_to_point(
    point_mode: bool,
    tap_cap: bool,
    click: egui::Pos2,
    video_rect: Rect,
    zoom: TileZoom,
    last_sent: Option<Duration>,
    now: Duration,
) -> Option<(f32, f32)> {
    if !point_mode || !tap_cap {
        return None;
    }
    if last_sent.is_some_and(|t| now.saturating_sub(t) < POINT_RATE_LIMIT) {
        return None;
    }
    screen_to_video(click, video_rect, zoom)
}

/// The velocity for the held keys at [`SPEED`], or `None` when nothing (or only opposite
/// keys) is held.
pub fn velocity_for(keys: HeldKeys) -> Option<PtzVelocity> {
    velocity_at(keys, SPEED)
}

/// The velocity for the held keys at `speed` (clamped to 0..=1 on every axis).
pub fn velocity_at(keys: HeldKeys, speed: f32) -> Option<PtzVelocity> {
    let speed = speed.clamp(0.0, 1.0);
    let axis = |neg: bool, pos: bool| match (neg, pos) {
        (true, false) => -speed,
        (false, true) => speed,
        _ => 0.0,
    };
    let v = PtzVelocity {
        pan: axis(keys.left, keys.right),
        tilt: axis(keys.down, keys.up),
        zoom: axis(keys.zoom_out, keys.zoom_in),
    };
    (v != PtzVelocity::default()).then_some(v)
}

/// What to send this frame: `Move` on press and every [`REPEAT`] while held, `Stop` once
/// on release (`last_sent` is the time of the last `Move`, `None` after a `Stop`).
pub fn ptz_tick(held: HeldKeys, last_sent: Option<Duration>, now: Duration) -> Option<PtzCmd> {
    ptz_tick_at(held, SPEED, last_sent, now)
}

/// [`ptz_tick`] at a chosen speed.
pub fn ptz_tick_at(
    held: HeldKeys,
    speed: f32,
    last_sent: Option<Duration>,
    now: Duration,
) -> Option<PtzCmd> {
    match (velocity_at(held, speed), last_sent) {
        (Some(v), None) => Some(PtzCmd::Move(v)),
        (Some(v), Some(last)) if now.saturating_sub(last) >= REPEAT => Some(PtzCmd::Move(v)),
        (Some(_), Some(_)) => None,
        (None, Some(_)) => Some(PtzCmd::Stop),
        (None, None) => None,
    }
}

/// Brief visual target painted where the user clicked in tap-to-point mode.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PointMarker {
    x: f32,
    y: f32,
    at: Duration,
}

/// Active inline rename editor inside the preset picker popup.
#[derive(Clone, Debug)]
pub(crate) struct InlinePresetEdit {
    preset: PresetId,
    buf: String,
    focus_first: bool,
}

/// Per-tile PTZ state kept between frames.
#[derive(Clone, Debug, Default)]
struct PtzMemory {
    held: HeldKeys,
    speed: PtzSpeed,
    last_sent: Option<Duration>,
    presets_open: bool,
    /// The preset picked last, shown in the closed dropdown.
    last_preset: Option<PresetId>,
    /// Inline rename editor open inside the preset picker, if any.
    editing: Option<InlinePresetEdit>,
    /// Preset whose card should receive focus on the frame after cancelling an inline edit.
    restore_focus: Option<PresetId>,
    /// The "delete this position?" question, open while a schedule still uses the position.
    delete: Option<preset_delete::Confirm>,
    /// Tap-to-point mode toggle for this tile.
    point_mode: bool,
    /// Time of the last dispatched tap-to-point command (rate-limit gate).
    last_point_at: Option<Duration>,
    /// Active fading marker for the last tap-to-point click.
    marker: Option<PointMarker>,
    /// Keyboard focus was inside the PTZ chrome last frame. A widget that is not drawn cannot
    /// hold focus, so the chrome stays drawn while this is set.
    chrome_focused: bool,
}

/// Typed PTZ UI state owned by the app.
#[derive(Clone, Debug, Default)]
pub struct PtzState {
    pub speed: PtzSpeed,
    tiles: HashMap<DeviceId, PtzMemory>,
    /// In-memory LRU cache of uploaded preset preview textures (ADR-0056).
    thumbs: PresetThumbCache,
}

impl PtzState {
    pub fn retain(&mut self, keep: impl Fn(&DeviceId) -> bool) {
        self.tiles.retain(|id, _| keep(id));
        self.thumbs.retain_cameras(keep);
    }
}

/// Whether the PTZ chrome is drawn. Besides the pointer, it stays while a move runs, while the
/// presets popup is open, while the tile has keyboard focus (so Tab can reach it) and while
/// focus is inside the chrome itself (ui-dna 3.1: controls stay while focused).
fn chrome_visible(
    hovered: bool,
    tile_focused: bool,
    moving: bool,
    presets_open: bool,
    focus_inside: bool,
) -> bool {
    hovered || tile_focused || moving || presets_open || focus_inside
}

/// PTZ overlay of one tile, drawn over the tile rect.
pub fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    caps: Option<&Capabilities>,
    tile: &OverlayCtx,
    ptz_state: &mut PtzState,
    keymap: &crate::actions::Keymap,
) -> Vec<Msg> {
    let controls = caps.map(ptz_controls).unwrap_or_default();
    let mut msgs = Vec::new();
    let rect = tile.rect;
    let ctx = ui.ctx().clone();
    let speed_now = ptz_state.speed;
    let now = Duration::from_secs_f64(ctx.input(|i| i.time).max(0.0));
    let mem = ptz_state.tiles.entry(id.clone()).or_default();
    let thumbs = &mut ptz_state.thumbs;
    if !controls.tap_to_point {
        mem.point_mode = false;
    }
    let show_chrome = chrome_visible(
        tile.hovered,
        tile.focused,
        mem.last_sent.is_some(),
        mem.presets_open,
        mem.chrome_focused,
    );
    // Set when a widget of the chrome holds the keyboard focus this frame.
    let mut focus_in = false;
    msgs.extend(failure::show(ui, state, id, rect));
    msgs.extend(preset_delete::announce_undo(&ctx, state, id));

    if mem.point_mode
        && let Some(vrect) = tile.video_rect
    {
        if tile.hovered
            && ctx
                .input(|i| i.pointer.hover_pos())
                .is_some_and(|p| vrect.contains(p))
        {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if let Some(click) = tile.video_click
            && let Some((x, y)) = try_tap_to_point(
                mem.point_mode,
                controls.tap_to_point,
                click,
                vrect,
                tile.zoom,
                mem.last_point_at,
                now,
            )
        {
            mem.last_point_at = Some(now);
            mem.marker = Some(PointMarker { x, y, at: now });
            msgs.push(Msg::Ptz(id.clone(), PtzCmd::Point { x, y }));
        }
    }

    if let Some(m) = mem.marker {
        let elapsed = now.saturating_sub(m.at);
        if elapsed >= POINT_MARKER_TTL {
            mem.marker = None;
        } else if let Some(vrect) = tile.video_rect
            && let Some(pt) = video_to_screen(m.x, m.y, vrect, tile.zoom)
        {
            let frac =
                1.0 - (elapsed.as_secs_f32() / POINT_MARKER_TTL.as_secs_f32()).clamp(0.0, 1.0);
            paint_point_marker(&ui.painter_at(vrect), pt, frac);
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }

    if controls.presets && show_chrome {
        let at = Rect::from_min_size(
            egui::pos2(
                rect.min.x + space::SM,
                rect.max.y - size::BUTTON_H_SM - space::SM,
            ),
            egui::vec2(PRESETS_W, size::BUTTON_H_SM),
        );
        let list = state.presets.get(id).map_or(&[][..], Vec::as_slice);
        let user_names = state.preset_names_for(id);
        let chosen = state.active_preset.get(id).or(mem.last_preset.as_ref());
        let out = ui
            .scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
                presets(
                    ui,
                    state,
                    id,
                    list,
                    user_names,
                    chosen,
                    mem.presets_open,
                    &mut mem.editing,
                    &mut mem.restore_focus,
                    thumbs,
                )
            })
            .inner;
        mem.presets_open = out.open;
        if !out.open {
            mem.editing = None;
            mem.restore_focus = None;
        }
        focus_in |= out.focused;
        match out.action {
            Some(PresetAction::Goto(p)) => {
                mem.last_preset = Some(p.id.clone());
                msgs.push(preset_goto(id, p));
            }
            Some(PresetAction::CommitRename { preset, name }) => {
                msgs.push(Msg::RenamePreset {
                    device: id.clone(),
                    preset,
                    name,
                });
            }
            Some(PresetAction::Delete(preset)) => {
                match preset_delete::ask(state, id, list, user_names, &preset) {
                    Some(question) => mem.delete = Some(question),
                    None => msgs.push(preset_delete::delete(mem, thumbs, id, preset)),
                }
            }
            Some(PresetAction::Save { default_index }) => {
                msgs.push(Msg::OpenSavePreset {
                    device: id.clone(),
                    default_index,
                });
            }
            Some(PresetAction::SetViewMode(mode)) => {
                msgs.push(Msg::SetPresetViewMode(mode));
            }
            None => {}
        }
    } else {
        mem.presets_open = false;
        mem.editing = None;
        mem.restore_focus = None;
    }
    match preset_delete::show(ui, rect, id, &mut mem.delete) {
        Some(preset_delete::Answer::Delete(preset)) => {
            msgs.push(preset_delete::delete(mem, thumbs, id, preset));
        }
        Some(preset_delete::Answer::Keep) | None => {}
    }
    if !controls.arrows {
        if controls.tap_to_point && (show_chrome || mem.point_mode) {
            let anchor_right = rect.max.x - space::MD;
            let anchor_bottom = rect.max.y - space::MD;
            focus_in |= point_mode_pill(
                ui,
                id,
                rect,
                anchor_right,
                anchor_bottom,
                &mut mem.point_mode,
            );
        }
        mem.chrome_focused = focus_in;
        return msgs;
    }

    let keys = if tile.keyboard
        && !mem.presets_open
        && !keyboard_blocked(state)
        && !ctx.egui_wants_keyboard_input()
    {
        keyboard(&ctx, keymap)
    } else {
        HeldKeys::default()
    };
    let mut next_speed = speed_now;
    let held = if show_chrome {
        let (pad_held, pad_focused) = pad(
            ui,
            id,
            rect,
            speed_now,
            &mut next_speed,
            controls.tap_to_point.then_some(&mut mem.point_mode),
        );
        focus_in |= pad_focused;
        keys.union(pad_held)
    } else {
        if controls.tap_to_point && mem.point_mode {
            focus_in |= point_mode_pill(
                ui,
                id,
                rect,
                rect.max.x - space::MD,
                speed_row_bottom(pad_rect_of(rect)),
                &mut mem.point_mode,
            );
        }
        keys
    };
    mem.chrome_focused = focus_in;

    if (held != mem.held || speed_now != mem.speed) && velocity_for(held).is_some() {
        // A new direction or speed is sent at once, not at the next repeat.
        mem.last_sent = None;
    }
    match ptz_tick_at(held, speed_now.value(), mem.last_sent, now) {
        Some(PtzCmd::Move(v)) => {
            mem.last_sent = Some(now);
            msgs.push(Msg::Ptz(id.clone(), PtzCmd::Move(v)));
        }
        Some(cmd) => {
            mem.last_sent = None;
            msgs.push(Msg::Ptz(id.clone(), cmd));
        }
        None => {}
    }
    mem.held = held;
    mem.speed = speed_now;
    if mem.last_sent.is_some() {
        ctx.request_repaint_after(REPEAT);
    }
    ptz_state.speed = next_speed;
    msgs
}

/// Suppresses keyboard PTZ while a modal dialog or the alarm picture lightbox is open so arrow
/// keys (for example lightbox previous/next) never pan a camera underneath.
fn keyboard_blocked(state: &AppState) -> bool {
    state.dialogs.open.is_some() || state.notifications.viewing_picture.is_some()
}

/// The PTZ chords from the keymap (arrows and `+`/`=`/`-` unless the user changed them). Extra
/// modifiers don't stop a held key, unless that modified chord is bound to another action.
fn keyboard(ctx: &egui::Context, keymap: &crate::actions::Keymap) -> HeldKeys {
    use crate::actions::ActionId as A;
    ctx.input(|i| {
        let down = |a: A| keymap.is_held(a, i.modifiers, |k| i.key_down(k));
        HeldKeys {
            up: down(A::PtzUp),
            down: down(A::PtzDown),
            left: down(A::PtzLeft),
            right: down(A::PtzRight),
            zoom_in: down(A::PtzZoomIn),
            zoom_out: down(A::PtzZoomOut),
        }
    })
}

pub fn pad_radius(tile: Rect) -> f32 {
    (tile.width().min(tile.height()) * 0.22).clamp(28.0, 48.0)
}

/// The square the round pad fills, in the bottom-right corner of the tile.
fn pad_rect_of(tile: Rect) -> Rect {
    let r = pad_radius(tile);
    let centre = tile.max - egui::vec2(space::MD + r, space::MD + r);
    Rect::from_center_size(centre, egui::vec2(2.0 * r, 2.0 * r))
}

/// Gap between a scrim pill's edge and the controls it holds (the 3 px Inset Rule).
const PILL_INSET: f32 = 3.0;
/// Side of one zoom button: the small-button hit target.
const ZOOM_BTN: f32 = size::BUTTON_H_SM;

/// The scrim pill that holds both zoom buttons, left of the pad and bottom-aligned with it.
fn zoom_pill_rect(pad_rect: Rect) -> Rect {
    let w = ZOOM_BTN + 2.0 * PILL_INSET;
    let h = 2.0 * ZOOM_BTN + space::XXS + 2.0 * PILL_INSET;
    Rect::from_min_size(
        egui::pos2(pad_rect.min.x - space::SM - w, pad_rect.max.y - h),
        egui::vec2(w, h),
    )
}

/// The zoom-in (top) and zoom-out (bottom) button rects, inset by [`PILL_INSET`] in `pill`.
fn zoom_button_rects(pill: Rect) -> (Rect, Rect) {
    let inner = pill.shrink(PILL_INSET);
    let side = egui::vec2(ZOOM_BTN, ZOOM_BTN);
    (
        Rect::from_min_size(inner.min, side),
        Rect::from_min_size(egui::pos2(inner.min.x, inner.max.y - ZOOM_BTN), side),
    )
}

/// Bottom edge of the speed and tap-to-point row: above the pad and above the (taller) zoom
/// pill, so the row never covers either.
fn speed_row_bottom(pad_rect: Rect) -> f32 {
    pad_rect.min.y.min(zoom_pill_rect(pad_rect).min.y) - space::XS
}

/// Side of the check mark shown in the tap-to-point pill while it is on.
const PILL_CHECK: f32 = 14.0;

/// Size of a text pill: the content plus [`space::MD`] either side, at least one small button
/// tall so it is a proper hit target.
fn pill_size(content: Vec2) -> Vec2 {
    egui::vec2(
        content.x + 2.0 * space::MD,
        (content.y + 2.0 * space::S6).max(size::BUTTON_H_SM),
    )
}

/// Content size of the tap-to-point pill: the label, preceded by a check mark while on, so the
/// ON state is not told by colour alone.
fn point_pill_content(label: Vec2, on: bool) -> Vec2 {
    if on {
        egui::vec2(label.x + PILL_CHECK + space::XS, label.y.max(PILL_CHECK))
    } else {
        label
    }
}

/// A pill of `size` whose right and bottom edges sit at `(right_x, bottom_y)`.
fn pill_rect(right_x: f32, bottom_y: f32, size: Vec2) -> Rect {
    Rect::from_min_size(egui::pos2(right_x - size.x, bottom_y - size.y), size)
}

/// The round pad, the zoom buttons, speed pill and optional tap-to-point toggle in the
/// bottom-right corner of the tile; returns what is held this frame and whether the keyboard
/// focus sits on one of them.
fn pad(
    ui: &mut egui::Ui,
    id: &DeviceId,
    tile: Rect,
    speed_now: PtzSpeed,
    next_speed: &mut PtzSpeed,
    point_mode: Option<&mut bool>,
) -> (HeldKeys, bool) {
    let r = pad_radius(tile);
    let pad_rect = pad_rect_of(tile);
    let centre = pad_rect.center();
    let resp = ui
        .interact(
            pad_rect,
            egui::Id::unique(("camdeck.ptz.pad", id)),
            egui::Sense::click_and_drag(),
        )
        .on_hover_text(i18n::ptz_pad());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, i18n::ptz_pad()));
    let mut focused = resp.has_focus();
    let pressed = resp.is_pointer_button_down_on();
    let aim = ui
        .input(|i| i.pointer.interact_pos())
        .map(|p| pad_direction(p - centre, r))
        .unwrap_or_default();
    let mut held = if pressed { aim } else { HeldKeys::default() };

    let painter = ui.painter_at(tile);
    painter.circle_filled(centre, r, color::SCRIM);
    painter.circle_stroke(centre, r, Stroke::new(1.0, color::PAD_STROKE));
    if resp.has_focus() {
        painter.circle_stroke(centre, r, Stroke::new(2.0, theme::dark().accent));
    }
    // Light the arrows under the pointer, or being pressed.
    let lit = if pressed || resp.hovered() {
        aim
    } else {
        HeldKeys::default()
    };
    let s = (r * 0.42).max(12.0);
    for (dir, icon, on) in [
        (egui::vec2(0.0, -1.0), Icon::ChevronUp, lit.up),
        (egui::vec2(0.0, 1.0), Icon::ChevronDown, lit.down),
        (egui::vec2(-1.0, 0.0), Icon::ChevronLeft, lit.left),
        (egui::vec2(1.0, 0.0), Icon::ChevronRight, lit.right),
    ] {
        let fg = if on {
            theme::dark().accent
        } else {
            color::TEXT
        };
        let c = centre + dir * (r * 0.62);
        icons::paint(
            &painter,
            Rect::from_center_size(c, egui::vec2(s, s)),
            icon,
            fg,
        );
    }
    painter.circle_filled(centre, r * 0.12, color::PAD_DOT);

    // Zoom buttons stacked left of the pad, inset on one scrim pill (Inset Rule).
    let zoom_pill = zoom_pill_rect(pad_rect);
    painter.rect_filled(zoom_pill, CornerRadius::same(radius::CONTROL), color::SCRIM);
    let (zoom_in_rect, zoom_out_rect) = zoom_button_rects(zoom_pill);
    for (at, icon, tip, zoom_in) in [
        (zoom_in_rect, Icon::Plus, i18n::ptz_zoom_in(), true),
        (zoom_out_rect, Icon::Minus, i18n::ptz_zoom_out(), false),
    ] {
        let btn = ui
            .scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
                icons::button_on_dark(ui, icon, tip, true, false, ZOOM_BTN)
            })
            .inner;
        focused |= btn.has_focus();
        let down = btn.is_pointer_button_down_on() || btn.clicked();
        if zoom_in {
            held.zoom_in = down;
        } else {
            held.zoom_out = down;
        }
    }

    // Speed pill above the pad.
    let label = speed_now.label();
    let galley = painter.layout_no_wrap(label.to_owned(), theme::font(text::CAPTION), color::TEXT);
    let pill = pill_rect(
        pad_rect.max.x,
        speed_row_bottom(pad_rect),
        pill_size(galley.size()),
    );
    let tip = i18n::ptz_speed(label);
    let pr = ui
        .interact(
            pill,
            egui::Id::unique(("camdeck.ptz.speed", id)),
            egui::Sense::click(),
        )
        .on_hover_text(&tip);
    pr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &tip));
    focused |= pr.has_focus();
    let bg = if pr.hovered() {
        color::BG_ACTIVE
    } else {
        color::SCRIM
    };
    let rr = CornerRadius::same(radius::PILL);
    painter.rect_filled(pill, rr, bg);
    if pr.has_focus() {
        painter.rect_stroke(
            pill,
            rr,
            Stroke::new(2.0, theme::dark().accent),
            egui::StrokeKind::Inside,
        );
    }
    painter.galley(pill.center() - galley.size() / 2.0, galley, color::TEXT);
    if pr.clicked() {
        *next_speed = speed_now.next();
    }
    if let Some(on) = point_mode {
        focused |= point_mode_pill(ui, id, tile, pill.min.x - space::XS, pill.max.y, on);
    }
    (held, focused)
}

/// Compact toggle pill for tap-to-point PTZ mode, right-aligned to `(right_x, bottom_y)`.
/// While on it shows a check mark before the label, so the state is not colour alone.
/// Returns whether the keyboard focus sits on it.
fn point_mode_pill(
    ui: &mut egui::Ui,
    id: &DeviceId,
    tile: Rect,
    right_x: f32,
    bottom_y: f32,
    on: &mut bool,
) -> bool {
    let painter = ui.painter_at(tile);
    let label = i18n::ptz_point_mode();
    let fg = if *on {
        theme::dark().on_accent
    } else {
        color::TEXT
    };
    let galley = painter.layout_no_wrap(label.to_owned(), theme::font(text::CAPTION), fg);
    let pill = pill_rect(
        right_x,
        bottom_y,
        pill_size(point_pill_content(galley.size(), *on)),
    );
    let tip = i18n::ptz_point_tip();
    let resp = ui
        .interact(
            pill,
            egui::Id::unique(("camdeck.ptz.point", id)),
            egui::Sense::click(),
        )
        .on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, *on, label));
    let bg = match (*on, resp.hovered()) {
        (true, true) => theme::dark().accent_fill_hover,
        (true, false) => theme::dark().accent_fill,
        (false, true) => color::BG_ACTIVE,
        (false, false) => color::SCRIM,
    };
    let rr = CornerRadius::same(radius::PILL);
    painter.rect_filled(pill, rr, bg);
    if resp.has_focus() {
        painter.rect_stroke(
            pill,
            rr,
            Stroke::new(2.0, theme::dark().accent),
            egui::StrokeKind::Inside,
        );
    }
    let mut x = pill.min.x + space::MD;
    if *on {
        let at = Rect::from_center_size(
            egui::pos2(x + PILL_CHECK / 2.0, pill.center().y),
            egui::vec2(PILL_CHECK, PILL_CHECK),
        );
        icons::paint(&painter, at, Icon::Check, fg);
        x += PILL_CHECK + space::XS;
    }
    painter.galley(
        egui::pos2(x, pill.center().y - galley.size().y / 2.0),
        galley,
        fg,
    );
    if resp.clicked() {
        *on = !*on;
    }
    resp.has_focus()
}

/// Fading ring and crosshair painted where the user clicked in tap-to-point mode.
fn paint_point_marker(painter: &egui::Painter, at: egui::Pos2, alpha: f32) {
    let c = theme::dark().accent.gamma_multiply(alpha);
    let r = 8.0 + (1.0 - alpha) * 14.0;
    let stroke = Stroke::new(2.0, c);
    painter.circle_stroke(at, r, stroke);
    painter.circle_filled(at, 2.5, c);
    let arm = 5.0;
    let gap = 4.0;
    painter.line_segment(
        [at - egui::vec2(gap + arm, 0.0), at - egui::vec2(gap, 0.0)],
        stroke,
    );
    painter.line_segment(
        [at + egui::vec2(gap, 0.0), at + egui::vec2(gap + arm, 0.0)],
        stroke,
    );
    painter.line_segment(
        [at - egui::vec2(0.0, gap + arm), at - egui::vec2(0.0, gap)],
        stroke,
    );
    painter.line_segment(
        [at + egui::vec2(0.0, gap), at + egui::vec2(0.0, gap + arm)],
        stroke,
    );
}

pub fn preset_goto(id: &DeviceId, preset: &Preset) -> Msg {
    Msg::Ptz(id.clone(), PtzCmd::Goto(preset.id.clone()))
}

/// Cleans an untrusted preset name from a camera, cloud bridge, or local config: strips control
/// characters and invisible characters (`camdeck_bridge::text::is_invisible`), collapses runs of
/// whitespace (including line/paragraph separators) to a single space, and trims ends. The result
/// is capped at [`MAX_PRESET_NAME_CHARS`] characters (not bytes), so a hostile camera cannot
/// make giant labels or tooltips.
pub fn sanitize_preset_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_PRESET_NAME_CHARS * 4));
    let mut pending_space = false;
    let mut count = 0usize;
    for c in raw.chars() {
        if count >= MAX_PRESET_NAME_CHARS {
            break;
        }
        if c.is_control() || camdeck_bridge::text::is_invisible(c) {
            continue;
        }
        if c.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if pending_space {
            // No space as the last kept character.
            if count + 1 >= MAX_PRESET_NAME_CHARS {
                break;
            }
            out.push(' ');
            pending_space = false;
            count += 1;
        }
        out.push(c);
        count += 1;
    }
    out
}

/// The longest preset name shown, in characters (the same cap EZVIZ cloud names use).
pub const MAX_PRESET_NAME_CHARS: usize = 64;

/// Resolves the display label of a preset: the provider name is canonical, with a local
/// user-assigned name used only when the provider has no name. All untrusted text is stripped of
/// control and invisible characters before display.
pub fn resolve_preset_name(
    index: usize,
    p: &Preset,
    user_names: Option<&BTreeMap<String, String>>,
) -> String {
    let provider = sanitize_preset_name(&p.name);
    if !provider.is_empty() {
        return provider;
    }
    if let Some(custom) = user_names
        .and_then(|m| m.get(p.id.as_str()))
        .map(|s| sanitize_preset_name(s))
        .filter(|s| !s.is_empty())
    {
        return custom;
    }
    i18n::ptz_preset_numbered(index + 1)
}

/// Where a preset's visible name came from, shown in the Table view's Source column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetSource {
    /// Reported by the camera itself (LAN / ONVIF) or by the bridge that drives it.
    Camera,
    /// Read from a cloud account's preset list (EZVIZ cloud names) or borrowed from a linked
    /// cloud twin (ADR-0059).
    Cloud,
    /// Saved locally in Peeper (`config.preset_names`) when the provider has no name.
    Local,
    /// Unnamed preset falling back to `"Position N"`.
    Default,
}

impl PresetSource {
    pub fn label(self) -> &'static str {
        match self {
            PresetSource::Camera => i18n::t(Key::PtzPresetSourceCamera),
            PresetSource::Cloud => i18n::t(Key::PtzPresetSourceCloud),
            PresetSource::Local => i18n::t(Key::PtzPresetSourceLocal),
            PresetSource::Default => i18n::t(Key::PtzPresetSourceNone),
        }
    }

    pub fn tooltip(self) -> &'static str {
        match self {
            PresetSource::Camera => i18n::t(Key::PtzPresetSourceCameraTip),
            PresetSource::Cloud => i18n::t(Key::PtzPresetSourceCloudTip),
            PresetSource::Local => i18n::t(Key::PtzPresetSourceLocalTip),
            PresetSource::Default => i18n::t(Key::PtzPresetSourceNoneTip),
        }
    }
}

/// Resolves where `p`'s display name originated on `device`.
pub fn resolve_preset_source(
    state: &AppState,
    device: &DeviceId,
    p: &Preset,
    user_names: Option<&BTreeMap<String, String>>,
) -> PresetSource {
    if state.is_cloud_named_preset(device, &p.id) {
        return PresetSource::Cloud;
    }
    // Only names known to come from a cloud account say "Cloud"; any other provider name
    // (LAN or a bridge) is labelled as reported by the camera.
    if !sanitize_preset_name(&p.name).is_empty() {
        return PresetSource::Camera;
    }
    if user_names
        .and_then(|m| m.get(p.id.as_str()))
        .is_some_and(|s| !sanitize_preset_name(s).is_empty())
    {
        return PresetSource::Local;
    }
    PresetSource::Default
}

/// Compact summary of scheduled moves targeting one preset, for the Table view's Schedule column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetScheduleSummary {
    pub short: String,
    pub tooltip: Option<String>,
    pub active: bool,
}

/// Summarises the preset schedule entries targeting `p` on `device` (sharing schedules across
/// linked twins via `AppState::preset_schedule_for`).
pub fn preset_schedule_summary(
    state: &AppState,
    device: &DeviceId,
    p: &Preset,
) -> PresetScheduleSummary {
    let parsed = p.id.as_str().parse::<u16>().ok().filter(|&n| {
        crate::preset_schedule::preset_number_in_range(n) && n.to_string() == p.id.as_str()
    });
    let Some(num) = parsed else {
        return PresetScheduleSummary {
            short: "—".to_owned(),
            tooltip: None,
            active: false,
        };
    };
    let sched = state.preset_schedule_for(device);
    let matching: Vec<_> = sched.entries.iter().filter(|e| e.preset == num).collect();
    if matching.is_empty() {
        return PresetScheduleSummary {
            short: "—".to_owned(),
            tooltip: None,
            active: false,
        };
    }
    let detail_lines: Vec<String> = matching
        .iter()
        .map(|e| {
            let days = e
                .days
                .iter()
                .map(|d| i18n::weekday_short(*d))
                .collect::<Vec<_>>()
                .join(", ");
            if days.is_empty() {
                e.time.to_string()
            } else {
                format!("{} ({days})", e.time)
            }
        })
        .collect();
    let active_times: Vec<String> = if sched.enabled {
        matching
            .iter()
            .filter(|e| e.enabled && !e.days.is_empty())
            .map(|e| e.time.to_string())
            .collect()
    } else {
        Vec::new()
    };
    let short = match active_times.as_slice() {
        [] => i18n::t(Key::PtzPresetSchedulePaused).to_owned(),
        [one] => one.clone(),
        [a, b] => format!("{a}, {b}"),
        [first, rest @ ..] => format!("{first} +{}", rest.len()),
    };
    PresetScheduleSummary {
        short,
        tooltip: Some(detail_lines.join("\n")),
        active: !active_times.is_empty(),
    }
}

/// The closed dropdown's text: the last picked preset, else the placeholder.
fn presets_title(
    list: &[Preset],
    user_names: Option<&BTreeMap<String, String>>,
    chosen: Option<&PresetId>,
) -> String {
    chosen
        .and_then(|c| list.iter().position(|p| &p.id == c))
        .map_or_else(
            || i18n::ptz_preset().to_owned(),
            |i| resolve_preset_name(i, &list[i], user_names),
        )
}

/// Preferred content width of the two-column preset thumbnail grid (2 × 170 + 8 gap) and list.
pub(crate) const PRESET_GRID_W: f32 = 348.0;
/// Preferred content width of the structured preset table (clamped to viewport by `anchored_wide`).
pub(crate) const PRESET_TABLE_W: f32 = 480.0;
/// Preferred popup width for a given preset view mode.
pub(crate) fn preset_popup_width(mode: PresetViewMode) -> f32 {
    match mode {
        PresetViewMode::Cards | PresetViewMode::List => PRESET_GRID_W,
        PresetViewMode::Table => PRESET_TABLE_W,
    }
}
/// Minimum popup content width to show two columns side by side; narrower viewports use one.
const PRESET_TWO_COL_MIN_W: f32 = 224.0;
/// Side of a row button in the presets picker: the small-button hit target.
const PRESET_ICON: f32 = size::BUTTON_H_SM;
/// Height of a compact row in List and Table views (>= 28 px hit target with calm breathing room).
const PRESET_ROW_H: f32 = 34.0;
/// Width of the closed presets trigger button over the video.
const PRESETS_W: f32 = 150.0;

/// What a click inside a preset picker asks for.
pub(crate) enum PresetAction<'a> {
    Goto(&'a Preset),
    CommitRename { preset: PresetId, name: String },
    Delete(PresetId),
    Save { default_index: usize },
    SetViewMode(PresetViewMode),
}

/// What the presets picker reports for one frame.
struct PresetsOut<'a> {
    action: Option<PresetAction<'a>>,
    open: bool,
    /// The keyboard focus sits on the closed trigger button.
    focused: bool,
}

/// Center-crops `tex_size` to cover `target_size` without stretching.
fn thumb_uv_cover(tex_size: Vec2, target_size: Vec2) -> Rect {
    if tex_size.x <= 0.0 || tex_size.y <= 0.0 || target_size.x <= 0.0 || target_size.y <= 0.0 {
        return Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    }
    let tex_aspect = tex_size.x / tex_size.y;
    let dst_aspect = target_size.x / target_size.y;
    if tex_aspect > dst_aspect {
        let keep = (dst_aspect / tex_aspect).clamp(0.0, 1.0);
        let pad = 0.5 * (1.0 - keep);
        Rect::from_min_max(egui::pos2(pad, 0.0), egui::pos2(1.0 - pad, 1.0))
    } else {
        let keep = (tex_aspect / dst_aspect).clamp(0.0, 1.0);
        let pad = 0.5 * (1.0 - keep);
        Rect::from_min_max(egui::pos2(0.0, pad), egui::pos2(1.0, 1.0 - pad))
    }
}

/// Paints a double focus ring (accent outer + white inner) so keyboard focus stays readable
/// over both bright and dark camera thumbnails (ui-dna §3.1).
fn paint_thumb_focus_ring(ui: &egui::Ui, resp: &egui::Response, corner: u8) {
    if !resp.has_focus() {
        return;
    }
    let pal = theme::palette();
    let painter = ui.painter();
    painter.rect_stroke(
        resp.rect.shrink(1.0),
        CornerRadius::same(corner),
        Stroke::new(2.0, pal.accent),
        egui::StrokeKind::Inside,
    );
    painter.rect_stroke(
        resp.rect.shrink(3.0),
        CornerRadius::same(corner.saturating_sub(2)),
        Stroke::new(2.0, theme::dark().white),
        egui::StrokeKind::Inside,
    );
}

/// Draws the closed dark-over-video trigger button for the preset picker.
fn preset_trigger(ui: &mut egui::Ui, label: &str, open: bool) -> egui::Response {
    let dark = theme::dark();
    let style = TriggerStyle {
        pal: dark,
        rest: dark.scrim,
        size: egui::vec2(ui.available_width().min(PRESETS_W), size::BUTTON_H_SM),
        a11y_label: i18n::ptz_preset(),
        invalid: false,
    };
    preset_trigger_styled(ui, &style, label, open)
}

/// How the closed button of a preset picker looks and reads.
pub(crate) struct TriggerStyle<'a> {
    /// Colours: the dark palette over video, the active theme inside a dialog.
    pub pal: &'static theme::Palette,
    /// Fill at rest (not hovered, not open).
    pub rest: egui::Color32,
    pub size: Vec2,
    /// The accessible name and tooltip; the visible text becomes the AccessKit value.
    pub a11y_label: &'a str,
    /// The value names something the camera no longer has: danger border.
    pub invalid: bool,
}

/// The closed button of a preset picker: `label` truncated with "…", a chevron, a combo box for
/// AccessKit. Shared by the PTZ picker over video and the preset schedule dialog.
pub(crate) fn preset_trigger_styled(
    ui: &mut egui::Ui,
    style: &TriggerStyle<'_>,
    label: &str,
    open: bool,
) -> egui::Response {
    let dark = style.pal;
    let (rect, resp) = ui.allocate_exact_size(style.size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if resp.is_pointer_button_down_on() {
            dark.bg_active
        } else if open || resp.hovered() {
            dark.bg_hover
        } else {
            style.rest
        };
        let border = if open {
            Stroke::new(1.5, dark.accent)
        } else if style.invalid {
            Stroke::new(2.0, dark.danger)
        } else {
            Stroke::new(1.0, dark.border_strong)
        };
        let painter = ui.painter();
        painter.rect(
            rect,
            CornerRadius::same(radius::MD),
            fill,
            border,
            egui::StrokeKind::Inside,
        );
        let icon_side = 12.0;
        let pad_x = space::SM;
        let text_right = (rect.max.x - pad_x - icon_side - space::XS).max(rect.min.x + pad_x);
        let text_w = (text_right - (rect.min.x + pad_x)).max(0.0);
        let galley = ui.fonts_mut(|f| {
            f.layout_job(egui::text::LayoutJob {
                text: label.to_owned(),
                sections: vec![egui::text::LayoutSection {
                    leading_space: 0.0,
                    byte_range: egui::text::ByteIndex(0)..egui::text::ByteIndex(label.len()),
                    format: egui::TextFormat {
                        font_id: egui::FontId::proportional(text::BODY_SM),
                        color: dark.text,
                        ..Default::default()
                    },
                }],
                wrap: egui::text::TextWrapping {
                    max_width: text_w,
                    max_rows: 1,
                    break_anywhere: true,
                    overflow_character: Some('…'),
                },
                ..Default::default()
            })
        });
        let text_pos = egui::pos2(rect.min.x + pad_x, rect.center().y - 0.5 * galley.size().y);
        painter.galley(text_pos, galley, dark.text);

        let chev = Rect::from_center_size(
            egui::pos2(rect.max.x - pad_x - 0.5 * icon_side, rect.center().y),
            egui::vec2(icon_side, icon_side),
        );
        icons::paint(painter, chev, Icon::ChevronDown, dark.text_muted);
    }
    let resp = resp.on_hover_text(style.a11y_label);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, style.a11y_label));
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_value(label);
        node.set_expanded(open);
    });
    theme::paint_focus_ring(ui, &resp, radius::MD);
    resp
}

/// Renders one preset card inside the thumbnail grid. `chip` is the corner number. With
/// `editing` the card also offers rename and delete; without it the card only picks.
#[allow(clippy::too_many_arguments)]
fn preset_card<'a>(
    ui: &mut egui::Ui,
    p: &'a Preset,
    chip: &str,
    label: &str,
    selected: bool,
    card_w: f32,
    tex: Option<&egui::TextureHandle>,
    mut editing: Option<&mut Option<InlinePresetEdit>>,
    restore_focus: &mut Option<PresetId>,
    focus_card_initial: bool,
    idx: usize,
    total: usize,
    nav_cols: usize,
    nav_ids: &[PresetId],
) -> Option<PresetAction<'a>> {
    let pal = theme::palette();
    let dark = theme::dark();
    let mut action = None;
    let is_editing = editing
        .as_ref()
        .is_some_and(|e| e.as_ref().is_some_and(|e| e.preset == p.id));

    let frame_fill = if selected {
        pal.accent_soft
    } else {
        pal.bg_card
    };
    let frame_stroke = if selected {
        Stroke::new(1.5, pal.accent)
    } else {
        Stroke::new(1.0, pal.border)
    };
    let inner_pad = space::XS;
    let inner_w = (card_w - 2.0 * inner_pad).max(48.0);
    let thumb_h = (inner_w * 9.0 / 16.0).round().max(48.0);
    // Nested corner radius: outer CARD (10) minus inner_pad (4) = MD (6).
    let thumb_r = radius::MD;

    egui::Frame::new()
        .fill(frame_fill)
        .stroke(frame_stroke)
        .corner_radius(CornerRadius::same(radius::CARD))
        .inner_margin(egui::Margin::same(inner_pad as i8))
        .show(ui, |ui| {
            ui.set_width(inner_w);
            ui.spacing_mut().item_spacing.y = space::XS;

            // 16:9 preview thumbnail (primary keyboard-focusable Goto target).
            let (thumb_rect, thumb_resp) =
                ui.allocate_exact_size(egui::vec2(inner_w, thumb_h), egui::Sense::click());
            let should_focus = focus_card_initial || restore_focus.as_ref() == Some(&p.id);
            if should_focus {
                theme::focus_if(ui, &thumb_resp, true);
                if restore_focus.as_ref() == Some(&p.id) {
                    *restore_focus = None;
                }
            }
            thumb_resp.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Button, true, selected, label)
            });
            if ui.is_rect_visible(thumb_rect) {
                let painter = ui.painter();
                painter.rect_filled(thumb_rect, CornerRadius::same(thumb_r), dark.bg_tile);
                if let Some(tex) = tex {
                    let uv = thumb_uv_cover(tex.size_vec2(), thumb_rect.size());
                    egui::Image::new(tex)
                        .uv(uv)
                        .corner_radius(CornerRadius::same(thumb_r))
                        .paint_at(ui, thumb_rect);
                } else {
                    painter.rect_stroke(
                        thumb_rect,
                        CornerRadius::same(thumb_r),
                        Stroke::new(1.0, dark.border),
                        egui::StrokeKind::Inside,
                    );
                    let icon_rect =
                        Rect::from_center_size(thumb_rect.center(), egui::vec2(20.0, 20.0));
                    icons::paint(painter, icon_rect, Icon::Camera, dark.border_strong);
                }
                if thumb_resp.hovered() {
                    painter.rect_stroke(
                        thumb_rect,
                        CornerRadius::same(thumb_r),
                        Stroke::new(1.5, pal.accent),
                        egui::StrokeKind::Inside,
                    );
                }

                // Top-left position chip (links visual card to preset number).
                let chip_galley = ui.fonts_mut(|f| {
                    f.layout_no_wrap(
                        chip.to_owned(),
                        egui::FontId::proportional(text::CAPTION),
                        theme::dark().white,
                    )
                });
                let chip_size = egui::vec2(
                    (chip_galley.size().x + 2.0 * space::S6).max(20.0),
                    (chip_galley.size().y + 2.0).max(18.0),
                );
                let chip_rect = Rect::from_min_size(
                    thumb_rect.min + egui::vec2(space::XS, space::XS),
                    chip_size,
                );
                painter.rect_filled(chip_rect, CornerRadius::same(radius::MD), dark.scrim_soft);
                painter.galley(
                    chip_rect.center() - 0.5 * chip_galley.size(),
                    chip_galley,
                    theme::dark().white,
                );

                // Top-right check badge when selected (shape + colour, never colour alone).
                if selected {
                    let badge_side = 18.0;
                    let badge_rect = Rect::from_min_size(
                        egui::pos2(
                            thumb_rect.max.x - space::XS - badge_side,
                            thumb_rect.min.y + space::XS,
                        ),
                        egui::vec2(badge_side, badge_side),
                    );
                    painter.rect_filled(
                        badge_rect,
                        CornerRadius::same(radius::PILL),
                        pal.accent_fill,
                    );
                    icons::paint(painter, badge_rect.shrink(3.5), Icon::Check, pal.on_accent);
                }

                paint_thumb_focus_ring(ui, &thumb_resp, thumb_r);
            }
            let hover_tip = if tex.is_some() {
                label.to_owned()
            } else {
                format!("{label} — {}", i18n::ptz_preset_no_preview())
            };
            let thumb_resp = thumb_resp.on_hover_text(hover_tip);
            if thumb_resp.has_focus() && !is_editing {
                lock_preset_arrows(ui, thumb_resp.id, nav_cols > 1);
                if let Some(next) = preset_nav_target(ui.ctx(), idx, total, nav_cols)
                    && next != idx
                {
                    *restore_focus = Some(nav_ids[next].clone());
                    ui.ctx().request_repaint();
                }
            }
            if thumb_resp.clicked() {
                action = Some(PresetAction::Goto(p));
                ui.close();
            }

            // Bottom row: either inline rename editor or name + Edit / Delete icon buttons.
            if let Some(editing) = editing.as_deref_mut().filter(|_| is_editing) {
                let mut finish: Option<Option<String>> = None;
                ui.horizontal(|ui| {
                    let gap = space::XS;
                    ui.spacing_mut().item_spacing.x = gap;
                    let edit_w = (inner_w - 2.0 * (PRESET_ICON + gap)).max(48.0);
                    let edit_label =
                        i18n::ptz_preset_action_for(i18n::t(Key::PtzPresetRename), label);
                    if let Some(edit) = editing.as_mut() {
                        let te = ui.add_sized(
                            egui::vec2(edit_w, PRESET_ICON),
                            egui::TextEdit::singleline(&mut edit.buf)
                                .hint_text(i18n::t(Key::PtzPresetNameHint)),
                        );
                        te.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::TextInput, true, &edit_label)
                        });
                        theme::focus_if(ui, &te, std::mem::take(&mut edit.focus_first));
                        if theme::text_edit_enter(ui, &te) {
                            finish = Some(Some(edit.buf.clone()));
                        }
                    }
                    let save_label = i18n::t(Key::Save);
                    if icons::button_sized(ui, Icon::Check, save_label, true, false, PRESET_ICON)
                        .clicked()
                    {
                        finish = Some(editing.as_ref().map(|e| e.buf.clone()));
                    }
                    if icons::button_sized(
                        ui,
                        Icon::Close,
                        i18n::t(Key::Cancel),
                        true,
                        false,
                        PRESET_ICON,
                    )
                    .clicked()
                    {
                        finish = Some(None);
                    }
                });
                if let Some(maybe_name) = finish {
                    if let Some(name) = maybe_name {
                        action = Some(PresetAction::CommitRename {
                            preset: p.id.clone(),
                            name,
                        });
                    }
                    *editing = None;
                    *restore_focus = Some(p.id.clone());
                }
            } else if let Some(editing) = editing {
                ui.horizontal(|ui| {
                    let gap = space::XXS;
                    ui.spacing_mut().item_spacing.x = gap;
                    let name_w = (inner_w - 2.0 * (PRESET_ICON + gap)).max(40.0);
                    // Plain text: the go-to button above is the card's single control, so the
                    // name takes no focus and shows no click target.
                    ui.add_sized(
                        egui::vec2(name_w, PRESET_ICON),
                        egui::Label::new(
                            egui::RichText::new(label)
                                .size(text::BODY_SM)
                                .color(pal.text),
                        )
                        .truncate()
                        .selectable(false)
                        .sense(egui::Sense::hover()),
                    )
                    .on_hover_text(label);

                    let rename_tip =
                        i18n::ptz_preset_action_for(i18n::t(Key::PtzPresetRename), label);
                    if icons::button_sized(ui, Icon::Edit, &rename_tip, true, false, PRESET_ICON)
                        .clicked()
                    {
                        *editing = Some(InlinePresetEdit {
                            preset: p.id.clone(),
                            buf: label.to_owned(),
                            focus_first: true,
                        });
                    }

                    let delete_tip =
                        i18n::ptz_preset_action_for(i18n::t(Key::PtzPresetDelete), label);
                    if icons::button_sized(ui, Icon::Trash, &delete_tip, true, false, PRESET_ICON)
                        .clicked()
                    {
                        action = Some(PresetAction::Delete(p.id.clone()));
                        ui.close();
                    }
                });
            } else {
                // Pick-only card: the name takes the whole row.
                ui.add_sized(
                    egui::vec2(inner_w, PRESET_ICON),
                    egui::Label::new(
                        egui::RichText::new(label)
                            .size(text::BODY_SM)
                            .color(pal.text),
                    )
                    .truncate()
                    .selectable(false)
                    .sense(egui::Sense::hover()),
                )
                .on_hover_text(label);
            }
        });
    action
}

/// One card of a preset grid: the preset, its visible name and its corner chip.
pub(crate) struct GridCard<'a> {
    pub preset: &'a Preset,
    pub label: String,
    pub chip: String,
}

/// Locks arrow keys on a focused preset item/row/cell so pressing arrows moves between presets
/// instead of letting egui shift focus out of the list or grid.
fn lock_preset_arrows(ui: &egui::Ui, id: egui::Id, horizontal: bool) {
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            egui::EventFilter {
                vertical_arrows: true,
                horizontal_arrows: horizontal,
                ..Default::default()
            },
        );
    });
}

/// Handles keyboard navigation (`ArrowUp`/`ArrowDown`, plus `ArrowLeft`/`ArrowRight` in 2-col
/// Cards, plus `Home`/`End`) on a focused preset at `idx` of `count`.
fn preset_nav_target(ctx: &egui::Context, idx: usize, count: usize, cols: usize) -> Option<usize> {
    if count <= 1 {
        return None;
    }
    let cols = cols.max(1);
    ctx.input_mut(|i| {
        let none = egui::Modifiers::NONE;
        if i.consume_key(none, egui::Key::ArrowDown) {
            Some((idx + cols).min(count - 1))
        } else if i.consume_key(none, egui::Key::ArrowUp) {
            Some(idx.saturating_sub(cols))
        } else if cols > 1 && i.consume_key(none, egui::Key::ArrowRight) {
            Some((idx + 1).min(count - 1))
        } else if cols > 1 && i.consume_key(none, egui::Key::ArrowLeft) {
            Some(idx.saturating_sub(1))
        } else if i.consume_key(none, egui::Key::Home) {
            Some(0)
        } else if i.consume_key(none, egui::Key::End) {
            Some(count - 1)
        } else {
            None
        }
    })
}

/// One of the three Cards / List / Table switches in the preset picker header: matches the camera
/// sidebar's 26 px view toggle pattern (ADR-0058, ui-dna §3.2.2).
fn preset_view_toggle(ui: &mut egui::Ui, icon: Icon, label: &str, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));
    let resp = resp.on_hover_text(label);
    if ui.is_rect_visible(rect) {
        let pal = theme::palette();
        let p = ui.painter();
        let r = CornerRadius::same(radius::CONTROL);
        if active {
            p.rect_filled(rect, r, pal.accent_soft);
        } else if resp.hovered() {
            p.rect_filled(rect, r, pal.bg_hover);
        }
        icons::paint(
            p,
            Rect::from_center_size(rect.center(), egui::vec2(16.0, 16.0)),
            icon,
            if active { pal.accent } else { pal.text_muted },
        );
        theme::paint_focus_ring(ui, &resp, radius::CONTROL);
    }
    resp
}

/// Compact header at the top of a preset picker popup: title on the left, Cards / List / Table
/// view mode toggles on the right (visual order == Tab order). Fixed height avoids egui's
/// `ScrollArea` height-measurement oscillation on the first frame.
fn preset_view_header(ui: &mut egui::Ui, mode: PresetViewMode) -> Option<PresetViewMode> {
    const HEADER_H: f32 = 26.0;
    let pal = theme::palette();
    let mut picked = None;
    let w = ui.available_width();
    ui.allocate_ui_with_layout(
        egui::vec2(w, HEADER_H),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.label(
                egui::RichText::new(i18n::ptz_preset())
                    .font(theme::font_semibold(text::CAPTION))
                    .color(pal.text_muted),
            );
            let toggle_w = 3.0 * 26.0 + 2.0 * 2.0;
            let slack = (ui.available_width() - toggle_w).max(0.0);
            if slack > 0.0 {
                ui.add_space(slack);
            }
            ui.spacing_mut().item_spacing.x = 2.0;
            for (m, icon, key) in [
                (PresetViewMode::Cards, Icon::Cards, Key::PtzPresetViewCards),
                (PresetViewMode::List, Icon::ListRows, Key::PtzPresetViewList),
                (PresetViewMode::Table, Icon::Table, Key::PtzPresetViewTable),
            ] {
                if preset_view_toggle(ui, icon, i18n::t(key), mode == m).clicked() && mode != m {
                    picked = Some(m);
                }
            }
        },
    );
    picked
}

/// Paints a single-line ellipsized label inside `rect` (left-aligned, vertically centred) and
/// returns whether the text was truncated.
fn paint_truncated_text(
    ui: &egui::Ui,
    rect: Rect,
    text_str: &str,
    font_id: egui::FontId,
    color: egui::Color32,
) -> bool {
    let galley = ui.fonts_mut(|f| {
        f.layout_job(egui::text::LayoutJob {
            text: text_str.to_owned(),
            sections: vec![egui::text::LayoutSection {
                leading_space: 0.0,
                byte_range: egui::text::ByteIndex(0)..egui::text::ByteIndex(text_str.len()),
                format: egui::TextFormat {
                    font_id,
                    color,
                    ..Default::default()
                },
            }],
            wrap: egui::text::TextWrapping {
                max_width: rect.width().max(0.0),
                max_rows: 1,
                break_anywhere: true,
                overflow_character: Some('…'),
            },
            ..Default::default()
        })
    });
    let elided = galley.elided;
    let pos = egui::pos2(rect.min.x, rect.center().y - 0.5 * galley.size().y);
    ui.painter().galley(pos, galley, color);
    elided
}

/// Shared inline rename controls (`TextEdit` + Save + Cancel) used in List and Table modes.
fn inline_rename_controls<'a>(
    ui: &mut egui::Ui,
    p: &'a Preset,
    label: &str,
    avail_w: f32,
    editing: &mut Option<InlinePresetEdit>,
    restore_focus: &mut Option<PresetId>,
) -> Option<PresetAction<'a>> {
    let mut action = None;
    let mut finish: Option<Option<String>> = None;
    ui.horizontal(|ui| {
        let gap = space::XS;
        ui.spacing_mut().item_spacing.x = gap;
        let edit_w = (avail_w - 2.0 * (PRESET_ICON + gap)).max(56.0);
        let edit_label = i18n::ptz_preset_action_for(i18n::t(Key::PtzPresetRename), label);
        if let Some(edit) = editing.as_mut() {
            let te = ui.add_sized(
                egui::vec2(edit_w, PRESET_ICON),
                egui::TextEdit::singleline(&mut edit.buf)
                    .hint_text(i18n::t(Key::PtzPresetNameHint)),
            );
            te.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, &edit_label));
            theme::focus_if(ui, &te, std::mem::take(&mut edit.focus_first));
            if theme::text_edit_enter(ui, &te) {
                finish = Some(Some(edit.buf.clone()));
            }
        }
        if icons::button_sized(
            ui,
            Icon::Check,
            i18n::t(Key::Save),
            true,
            false,
            PRESET_ICON,
        )
        .clicked()
        {
            finish = Some(editing.as_ref().map(|e| e.buf.clone()));
        }
        if icons::button_sized(
            ui,
            Icon::Close,
            i18n::t(Key::Cancel),
            true,
            false,
            PRESET_ICON,
        )
        .clicked()
        {
            finish = Some(None);
        }
    });
    if let Some(maybe_name) = finish {
        if let Some(name) = maybe_name {
            action = Some(PresetAction::CommitRename {
                preset: p.id.clone(),
                name,
            });
        }
        *editing = None;
        *restore_focus = Some(p.id.clone());
    }
    action
}

/// Compact list view of presets: one row per position with index, ellipsized name (tooltip on
/// hover), explicit Go button, and optional Rename / Delete actions. Supports ArrowUp/ArrowDown,
/// Home/End, and Enter/Space to go to the focused preset.
#[allow(clippy::too_many_arguments)]
fn preset_list<'a>(
    ui: &mut egui::Ui,
    cards: &[GridCard<'a>],
    chosen: Option<&PresetId>,
    focus: Option<&PresetId>,
    mut editing: Option<&mut Option<InlinePresetEdit>>,
    restore_focus: &mut Option<PresetId>,
) -> Option<PresetAction<'a>> {
    let pal = theme::palette();
    let mut action = None;
    let nav_ids: Vec<PresetId> = cards.iter().map(|c| c.preset.id.clone()).collect();
    let editable = editing.is_some();
    let go_verb = if editable {
        i18n::t(Key::PtzPresetGo)
    } else {
        i18n::t(Key::PtzPresetSelect)
    };
    let width = ui.available_width();
    let btn_count: f32 = if editable { 3.0 } else { 1.0 };
    let gap = space::XS;
    let actions_w = btn_count * PRESET_ICON + (btn_count - 1.0) * gap;

    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt("preset_list")
            .accessibility_role(AkRole::List)
            .accessibility_label(i18n::ptz_preset()),
        |ui| {
            ui.spacing_mut().item_spacing.y = space::XS;
            for (idx, card) in cards.iter().enumerate() {
                let p = card.preset;
                let selected = chosen == Some(&p.id);
                let is_editing = editing
                    .as_ref()
                    .is_some_and(|e| e.as_ref().is_some_and(|e| e.preset == p.id));

                ui.push_id(p.id.as_str(), |ui| {
                    if let Some(ed) = editing.as_deref_mut().filter(|_| is_editing) {
                        if let Some(a) =
                            inline_rename_controls(ui, p, &card.label, width, ed, restore_focus)
                        {
                            action = Some(a);
                        }
                        return;
                    }

                    ui.allocate_ui_with_layout(
                        egui::vec2(width, PRESET_ROW_H),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            let main_w = (width - actions_w - gap).max(80.0);
                            let (row_rect, row_resp) = ui.allocate_exact_size(
                                egui::vec2(main_w, PRESET_ROW_H),
                                egui::Sense::click(),
                            );
                            let should_focus =
                                focus == Some(&p.id) || restore_focus.as_ref() == Some(&p.id);
                            if should_focus {
                                theme::focus_if(ui, &row_resp, true);
                                if restore_focus.as_ref() == Some(&p.id) {
                                    *restore_focus = None;
                                }
                            }
                            row_resp.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::Role::ListItem,
                                    true,
                                    selected,
                                    &card.label,
                                )
                            });
                            if ui.is_rect_visible(row_rect) {
                                let fill = if selected {
                                    pal.accent_soft
                                } else if row_resp.is_pointer_button_down_on() {
                                    pal.bg_active
                                } else if row_resp.hovered() {
                                    pal.bg_hover
                                } else {
                                    pal.bg_card
                                };
                                let stroke = if selected {
                                    Stroke::new(1.5, pal.accent)
                                } else {
                                    Stroke::new(1.0, pal.border)
                                };
                                ui.painter().rect(
                                    row_rect,
                                    CornerRadius::same(radius::MD),
                                    fill,
                                    stroke,
                                    egui::StrokeKind::Inside,
                                );
                                let mut x = row_rect.min.x + space::SM;
                                if selected {
                                    let ck = Rect::from_center_size(
                                        egui::pos2(x + 7.0, row_rect.center().y),
                                        egui::vec2(14.0, 14.0),
                                    );
                                    icons::paint(ui.painter(), ck, Icon::Check, pal.accent);
                                    x += 14.0 + space::XS;
                                }
                                let idx_galley = ui.painter().layout_no_wrap(
                                    format!("#{}", card.chip),
                                    egui::FontId::monospace(text::MONO),
                                    pal.text_muted,
                                );
                                ui.painter().galley(
                                    egui::pos2(x, row_rect.center().y - 0.5 * idx_galley.size().y),
                                    idx_galley.clone(),
                                    pal.text_muted,
                                );
                                x += idx_galley.size().x + space::SM;
                                let name_rect = Rect::from_min_max(
                                    egui::pos2(x, row_rect.min.y),
                                    egui::pos2((row_rect.max.x - space::SM).max(x), row_rect.max.y),
                                );
                                paint_truncated_text(
                                    ui,
                                    name_rect,
                                    &card.label,
                                    egui::FontId::proportional(text::BODY_SM),
                                    pal.text,
                                );
                                theme::paint_focus_ring(ui, &row_resp, radius::MD);
                            }
                            let row_resp = row_resp.on_hover_text(&card.label);
                            if row_resp.has_focus() {
                                lock_preset_arrows(ui, row_resp.id, false);
                                if let Some(next) = preset_nav_target(ui.ctx(), idx, cards.len(), 1)
                                    && next != idx
                                {
                                    *restore_focus = Some(nav_ids[next].clone());
                                    ui.ctx().request_repaint();
                                }
                            }
                            if row_resp.clicked() {
                                action = Some(PresetAction::Goto(p));
                                ui.close();
                            }

                            // Explicit Go / Select action button.
                            let go_tip = i18n::ptz_preset_action_for(go_verb, &card.label);
                            if icons::button_sized(
                                ui,
                                Icon::ArrowRight,
                                &go_tip,
                                true,
                                false,
                                PRESET_ICON,
                            )
                            .clicked()
                            {
                                action = Some(PresetAction::Goto(p));
                                ui.close();
                            }

                            if let Some(ed) = editing.as_deref_mut() {
                                let rename_tip = i18n::ptz_preset_action_for(
                                    i18n::t(Key::PtzPresetRename),
                                    &card.label,
                                );
                                if icons::button_sized(
                                    ui,
                                    Icon::Edit,
                                    &rename_tip,
                                    true,
                                    false,
                                    PRESET_ICON,
                                )
                                .clicked()
                                {
                                    *ed = Some(InlinePresetEdit {
                                        preset: p.id.clone(),
                                        buf: card.label.clone(),
                                        focus_first: true,
                                    });
                                }
                                let delete_tip = i18n::ptz_preset_action_for(
                                    i18n::t(Key::PtzPresetDelete),
                                    &card.label,
                                );
                                if icons::button_sized(
                                    ui,
                                    Icon::Trash,
                                    &delete_tip,
                                    true,
                                    false,
                                    PRESET_ICON,
                                )
                                .clicked()
                                {
                                    action = Some(PresetAction::Delete(p.id.clone()));
                                    ui.close();
                                }
                            }
                        },
                    );
                });
            }
        },
    );
    action
}

/// Structured table view of presets with AccessKit grid semantics (`Role::Grid` → `Role::Row` →
/// `Role::ColumnHeader` / `Role::GridCell`) and five columns: `#`, `Name`, `Source`, `Schedule`,
/// and `Actions`. Scrolls horizontally in narrow popups so no column overlaps or drops.
#[allow(clippy::too_many_arguments)]
fn preset_table<'a>(
    ui: &mut egui::Ui,
    state: &AppState,
    source: &DeviceId,
    user_names: Option<&BTreeMap<String, String>>,
    cards: &[GridCard<'a>],
    chosen: Option<&PresetId>,
    focus: Option<&PresetId>,
    mut editing: Option<&mut Option<InlinePresetEdit>>,
    restore_focus: &mut Option<PresetId>,
) -> Option<PresetAction<'a>> {
    const COL_IDX_W: f32 = 34.0;
    const COL_NAME_MIN_W: f32 = 132.0;
    const COL_SOURCE_W: f32 = 68.0;
    const COL_SCHED_W: f32 = 88.0;
    const HEADER_H: f32 = 28.0;

    let pal = theme::palette();
    let mut action = None;
    let nav_ids: Vec<PresetId> = cards.iter().map(|c| c.preset.id.clone()).collect();
    let editable = editing.is_some();
    let go_verb = if editable {
        i18n::t(Key::PtzPresetGo)
    } else {
        i18n::t(Key::PtzPresetSelect)
    };
    let col_gap = space::S6;
    let row_pad_x = space::SM;
    let btn_gap = space::XS;
    let actions_w = if editable {
        3.0 * PRESET_ICON + 2.0 * btn_gap
    } else {
        PRESET_ICON
    };
    let fixed_w =
        COL_IDX_W + COL_SOURCE_W + COL_SCHED_W + actions_w + 4.0 * col_gap + 2.0 * row_pad_x;
    let min_table_w = fixed_w + COL_NAME_MIN_W;
    let table_w = ui.available_width().max(min_table_w);
    let name_w = (table_w - fixed_w).max(COL_NAME_MIN_W);

    egui::ScrollArea::horizontal()
        .id_salt(("preset_table_hscroll", source))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Frame::new()
                .fill(pal.bg_panel)
                .stroke(Stroke::new(1.0, pal.border))
                .corner_radius(CornerRadius::same(radius::CONTROL))
                .inner_margin(egui::Margin::ZERO)
                .show(ui, |ui| {
                    ui.set_width(table_w);
                    ui.spacing_mut().item_spacing.y = 0.0;

                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .id_salt("preset_table_grid")
                            .accessibility_role(AkRole::Grid)
                            .accessibility_label(i18n::ptz_preset()),
                        |ui| {
                            // Header row
                            let header_cols: [(&str, f32); 5] = [
                                (i18n::t(Key::PtzPresetColIndex), COL_IDX_W),
                                (i18n::t(Key::PtzPresetColName), name_w),
                                (i18n::t(Key::PtzPresetColSource), COL_SOURCE_W),
                                (i18n::t(Key::PtzPresetColSchedule), COL_SCHED_W),
                                (i18n::t(Key::PtzPresetColActions), actions_w),
                            ];
                            ui.scope_builder(
                                egui::UiBuilder::new()
                                    .id_salt("header_row")
                                    .accessibility_role(AkRole::Row),
                                |ui| {
                                    let row_start = ui.cursor().min;
                                    let row_rect = Rect::from_min_size(
                                        row_start,
                                        egui::vec2(table_w, HEADER_H),
                                    );
                                    if ui.is_rect_visible(row_rect) {
                                        ui.painter().rect_filled(
                                            row_rect,
                                            CornerRadius {
                                                nw: radius::CONTROL,
                                                ne: radius::CONTROL,
                                                sw: 0,
                                                se: 0,
                                            },
                                            pal.bg_rail,
                                        );
                                        ui.painter().line_segment(
                                            [
                                                egui::pos2(row_rect.min.x, row_rect.max.y),
                                                egui::pos2(row_rect.max.x, row_rect.max.y),
                                            ],
                                            Stroke::new(1.0, pal.border),
                                        );
                                    }
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(table_w, HEADER_H),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = col_gap;
                                            ui.add_space(row_pad_x - col_gap);
                                            for (col_i, &(title, col_w)) in
                                                header_cols.iter().enumerate()
                                            {
                                                let (cell_rect, resp) = ui.allocate_exact_size(
                                                    egui::vec2(col_w, HEADER_H),
                                                    egui::Sense::hover(),
                                                );
                                                resp.widget_info(|| {
                                                    egui::WidgetInfo::labeled(
                                                        egui::Role::Label,
                                                        true,
                                                        title,
                                                    )
                                                });
                                                ui.ctx().accesskit_node_builder(resp.id, |node| {
                                                    node.set_role(AkRole::ColumnHeader);
                                                    node.set_label(title.to_owned());
                                                    node.set_column_index(col_i);
                                                });
                                                if ui.is_rect_visible(cell_rect) {
                                                    paint_truncated_text(
                                                        ui,
                                                        cell_rect,
                                                        title,
                                                        theme::font_semibold(text::CAPTION),
                                                        pal.text_muted,
                                                    );
                                                }
                                            }
                                        },
                                    );
                                },
                            );

                            // Data rows
                            for (idx, card) in cards.iter().enumerate() {
                                let p = card.preset;
                                let selected = chosen == Some(&p.id);
                                let is_editing = editing
                                    .as_ref()
                                    .is_some_and(|e| e.as_ref().is_some_and(|e| e.preset == p.id));
                                let src_kind = resolve_preset_source(state, source, p, user_names);
                                let sched = preset_schedule_summary(state, source, p);

                                ui.scope_builder(
                                    egui::UiBuilder::new()
                                        .id_salt(("row", p.id.as_str()))
                                        .accessibility_role(AkRole::Row)
                                        .accessibility_label(&card.label),
                                    |ui| {
                                        let row_start = ui.cursor().min;
                                        let row_rect = Rect::from_min_size(
                                            row_start,
                                            egui::vec2(table_w, PRESET_ROW_H),
                                        );
                                        let is_last = idx + 1 == cards.len();
                                        if ui.is_rect_visible(row_rect) {
                                            let bg = if selected {
                                                pal.accent_soft
                                            } else {
                                                pal.bg_panel
                                            };
                                            let cr = if is_last {
                                                CornerRadius {
                                                    nw: 0,
                                                    ne: 0,
                                                    sw: radius::CONTROL,
                                                    se: radius::CONTROL,
                                                }
                                            } else {
                                                CornerRadius::ZERO
                                            };
                                            ui.painter().rect_filled(row_rect, cr, bg);
                                            if idx > 0 {
                                                ui.painter().line_segment(
                                                    [
                                                        egui::pos2(row_rect.min.x, row_rect.min.y),
                                                        egui::pos2(row_rect.max.x, row_rect.min.y),
                                                    ],
                                                    Stroke::new(1.0, pal.border),
                                                );
                                            }
                                        }

                                        ui.allocate_ui_with_layout(
                                            egui::vec2(table_w, PRESET_ROW_H),
                                            Layout::left_to_right(Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = col_gap;
                                                ui.add_space(row_pad_x - col_gap);

                                                // Col 0: #/index
                                                let (idx_rect, idx_resp) = ui.allocate_exact_size(
                                                    egui::vec2(COL_IDX_W, PRESET_ROW_H),
                                                    egui::Sense::hover(),
                                                );
                                                idx_resp.widget_info(|| {
                                                    egui::WidgetInfo::labeled(
                                                        egui::Role::Label,
                                                        true,
                                                        &card.chip,
                                                    )
                                                });
                                                ui.ctx().accesskit_node_builder(
                                                    idx_resp.id,
                                                    |node| {
                                                        node.set_role(AkRole::GridCell);
                                                        node.set_label(card.chip.clone());
                                                        node.set_row_index(idx + 1);
                                                        node.set_column_index(0);
                                                    },
                                                );
                                                if ui.is_rect_visible(idx_rect) {
                                                    paint_truncated_text(
                                                        ui,
                                                        idx_rect,
                                                        &card.chip,
                                                        egui::FontId::monospace(text::MONO),
                                                        pal.text_muted,
                                                    );
                                                }

                                                // Col 1: Name (GridCell containing an actionable Button so screen readers announce it as clickable, or inline rename)
                                                if let Some(ed) =
                                                    editing.as_deref_mut().filter(|_| is_editing)
                                                {
                                                    let cell = ui.scope_builder(
                                                        egui::UiBuilder::new()
                                                            .id_salt("name_edit")
                                                            .accessibility_role(AkRole::GridCell),
                                                        |ui| {
                                                            ui.set_width(name_w);
                                                            if let Some(a) = inline_rename_controls(
                                                                ui,
                                                                p,
                                                                &card.label,
                                                                name_w,
                                                                ed,
                                                                restore_focus,
                                                            ) {
                                                                action = Some(a);
                                                            }
                                                        },
                                                    );
                                                    ui.ctx().accesskit_node_builder(
                                                        cell.response.id,
                                                        |node| {
                                                            node.set_row_index(idx + 1);
                                                            node.set_column_index(1);
                                                        },
                                                    );
                                                } else {
                                                    let cell = ui.scope_builder(
                                                        egui::UiBuilder::new()
                                                            .id_salt("name_cell")
                                                            .accessibility_role(AkRole::GridCell),
                                                        |ui| {
                                                            let (name_rect, name_resp) = ui
                                                                .allocate_exact_size(
                                                                    egui::vec2(
                                                                        name_w,
                                                                        PRESET_ROW_H,
                                                                    ),
                                                                    egui::Sense::click(),
                                                                );
                                                            let should_focus = focus
                                                                == Some(&p.id)
                                                                || restore_focus.as_ref()
                                                                    == Some(&p.id);
                                                            if should_focus {
                                                                theme::focus_if(
                                                                    ui,
                                                                    &name_resp,
                                                                    true,
                                                                );
                                                                if restore_focus.as_ref()
                                                                    == Some(&p.id)
                                                                {
                                                                    *restore_focus = None;
                                                                }
                                                            }
                                                            name_resp.widget_info(|| {
                                                                egui::WidgetInfo::selected(
                                                                    egui::Role::Button,
                                                                    true,
                                                                    selected,
                                                                    &card.label,
                                                                )
                                                            });
                                                            ui.ctx().accesskit_node_builder(
                                                                name_resp.id,
                                                                |node| {
                                                                    node.add_action(
                                                                        egui::accesskit::Action::Click,
                                                                    );
                                                                },
                                                            );
                                                            if ui.is_rect_visible(name_rect) {
                                                                if name_resp.hovered() && !selected
                                                                {
                                                                    ui.painter().rect_filled(
                                                                        name_rect,
                                                                        CornerRadius::same(
                                                                            radius::MD,
                                                                        ),
                                                                        pal.bg_hover,
                                                                    );
                                                                }
                                                                let mut tx =
                                                                    name_rect.min.x + space::XS;
                                                                if selected {
                                                                    let ck = Rect::from_center_size(
                                                                        egui::pos2(
                                                                            tx + 6.5,
                                                                            name_rect.center().y,
                                                                        ),
                                                                        egui::vec2(13.0, 13.0),
                                                                    );
                                                                    icons::paint(
                                                                        ui.painter(),
                                                                        ck,
                                                                        Icon::Check,
                                                                        pal.accent,
                                                                    );
                                                                    tx += 13.0 + space::XS;
                                                                }
                                                                let text_rect = Rect::from_min_max(
                                                                    egui::pos2(tx, name_rect.min.y),
                                                                    egui::pos2(
                                                                        (name_rect.max.x
                                                                            - space::XS)
                                                                            .max(tx),
                                                                        name_rect.max.y,
                                                                    ),
                                                                );
                                                                paint_truncated_text(
                                                                    ui,
                                                                    text_rect,
                                                                    &card.label,
                                                                    egui::FontId::proportional(
                                                                        text::BODY_SM,
                                                                    ),
                                                                    pal.text,
                                                                );
                                                                theme::paint_focus_ring(
                                                                    ui,
                                                                    &name_resp,
                                                                    radius::MD,
                                                                );
                                                            }
                                                            let name_resp = name_resp
                                                                .on_hover_text(&card.label);
                                                            if name_resp.has_focus() {
                                                                lock_preset_arrows(
                                                                    ui,
                                                                    name_resp.id,
                                                                    false,
                                                                );
                                                                if let Some(next) =
                                                                    preset_nav_target(
                                                                        ui.ctx(),
                                                                        idx,
                                                                        cards.len(),
                                                                        1,
                                                                    )
                                                                    && next != idx
                                                                {
                                                                    *restore_focus = Some(
                                                                        nav_ids[next].clone(),
                                                                    );
                                                                    ui.ctx().request_repaint();
                                                                }
                                                            }
                                                            if name_resp.clicked() {
                                                                action =
                                                                    Some(PresetAction::Goto(p));
                                                                ui.close();
                                                            }
                                                        },
                                                    );
                                                    ui.ctx().accesskit_node_builder(
                                                        cell.response.id,
                                                        |node| {
                                                            node.set_row_index(idx + 1);
                                                            node.set_column_index(1);
                                                        },
                                                    );
                                                }

                                                // Col 2: Source
                                                let (src_rect, src_resp) = ui.allocate_exact_size(
                                                    egui::vec2(COL_SOURCE_W, PRESET_ROW_H),
                                                    egui::Sense::hover(),
                                                );
                                                let src_label = src_kind.label();
                                                src_resp.widget_info(|| {
                                                    egui::WidgetInfo::labeled(
                                                        egui::Role::Label,
                                                        true,
                                                        src_label,
                                                    )
                                                });
                                                ui.ctx().accesskit_node_builder(
                                                    src_resp.id,
                                                    |node| {
                                                        node.set_role(AkRole::GridCell);
                                                        node.set_label(src_label.to_owned());
                                                        node.set_row_index(idx + 1);
                                                        node.set_column_index(2);
                                                    },
                                                );
                                                if ui.is_rect_visible(src_rect) {
                                                    paint_truncated_text(
                                                        ui,
                                                        src_rect,
                                                        src_label,
                                                        egui::FontId::proportional(text::CAPTION),
                                                        pal.text_muted,
                                                    );
                                                }
                                                let _ = src_resp.on_hover_text(src_kind.tooltip());

                                                // Col 3: Schedule
                                                let (sch_rect, sch_resp) = ui.allocate_exact_size(
                                                    egui::vec2(COL_SCHED_W, PRESET_ROW_H),
                                                    egui::Sense::hover(),
                                                );
                                                let sch_a11y = if sched.tooltip.is_some() {
                                                    sched.short.clone()
                                                } else {
                                                    i18n::t(Key::PtzPresetScheduleNone).to_owned()
                                                };
                                                sch_resp.widget_info(|| {
                                                    egui::WidgetInfo::labeled(
                                                        egui::Role::Label,
                                                        true,
                                                        &sch_a11y,
                                                    )
                                                });
                                                ui.ctx().accesskit_node_builder(
                                                    sch_resp.id,
                                                    |node| {
                                                        node.set_role(AkRole::GridCell);
                                                        node.set_label(sch_a11y.clone());
                                                        node.set_row_index(idx + 1);
                                                        node.set_column_index(3);
                                                    },
                                                );
                                                if ui.is_rect_visible(sch_rect) {
                                                    paint_truncated_text(
                                                        ui,
                                                        sch_rect,
                                                        &sched.short,
                                                        egui::FontId::proportional(text::CAPTION),
                                                        if sched.active {
                                                            pal.text
                                                        } else {
                                                            pal.text_muted
                                                        },
                                                    );
                                                }
                                                let _ = sch_resp.on_hover_text(
                                                    sched.tooltip.as_deref().unwrap_or(i18n::t(
                                                        Key::PtzPresetScheduleNone,
                                                    )),
                                                );

                                                // Col 4: Actions
                                                ui.scope_builder(
                                                    egui::UiBuilder::new()
                                                        .id_salt("actions")
                                                        .accessibility_role(AkRole::GridCell),
                                                    |ui| {
                                                        ui.set_width(actions_w);
                                                        ui.horizontal(|ui| {
                                                            ui.spacing_mut().item_spacing.x =
                                                                btn_gap;
                                                            let go_tip =
                                                                i18n::ptz_preset_action_for(
                                                                    go_verb,
                                                                    &card.label,
                                                                );
                                                            if icons::button_sized(
                                                                ui,
                                                                Icon::ArrowRight,
                                                                &go_tip,
                                                                !is_editing,
                                                                false,
                                                                PRESET_ICON,
                                                            )
                                                            .clicked()
                                                            {
                                                                action =
                                                                    Some(PresetAction::Goto(p));
                                                                ui.close();
                                                            }
                                                            if let Some(ed) = editing.as_deref_mut()
                                                            {
                                                                let rename_tip =
                                                                    i18n::ptz_preset_action_for(
                                                                        i18n::t(
                                                                            Key::PtzPresetRename,
                                                                        ),
                                                                        &card.label,
                                                                    );
                                                                if icons::button_sized(
                                                                    ui,
                                                                    Icon::Edit,
                                                                    &rename_tip,
                                                                    !is_editing,
                                                                    false,
                                                                    PRESET_ICON,
                                                                )
                                                                .clicked()
                                                                {
                                                                    *ed = Some(InlinePresetEdit {
                                                                        preset: p.id.clone(),
                                                                        buf: card.label.clone(),
                                                                        focus_first: true,
                                                                    });
                                                                }
                                                                let delete_tip =
                                                                    i18n::ptz_preset_action_for(
                                                                        i18n::t(
                                                                            Key::PtzPresetDelete,
                                                                        ),
                                                                        &card.label,
                                                                    );
                                                                if icons::button_sized(
                                                                    ui,
                                                                    Icon::Trash,
                                                                    &delete_tip,
                                                                    !is_editing,
                                                                    false,
                                                                    PRESET_ICON,
                                                                )
                                                                .clicked()
                                                                {
                                                                    action =
                                                                        Some(PresetAction::Delete(
                                                                            p.id.clone(),
                                                                        ));
                                                                    ui.close();
                                                                }
                                                            }
                                                        });
                                                    },
                                                );
                                            },
                                        );
                                    },
                                );
                            }
                        },
                    );
                });
        });
    action
}

/// Shared preset picker body with the Cards / List / Table header toggle and the active view
/// renderer. Used by both the tile PTZ picker (`ui/ptz.rs`) and the schedule picker
/// (`ui/preset_schedule.rs`), sharing one persisted `state.settings.preset_view_mode`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn preset_grid<'a>(
    ui: &mut egui::Ui,
    state: &AppState,
    source: &DeviceId,
    cards: &[GridCard<'a>],
    chosen: Option<&PresetId>,
    focus: Option<&PresetId>,
    thumbs: &mut PresetThumbCache,
    mut editing: Option<&mut Option<InlinePresetEdit>>,
    restore_focus: &mut Option<PresetId>,
) -> Option<PresetAction<'a>> {
    let pal = theme::palette();
    let mode = state.settings.preset_view_mode;
    let mut action = None;
    if let Some(next_mode) = preset_view_header(ui, mode) {
        action = Some(PresetAction::SetViewMode(next_mode));
    }
    ui.add_space(space::XS);

    if cards.is_empty() {
        menu::inset(ui, |ui| {
            ui.label(
                egui::RichText::new(i18n::ptz_no_presets())
                    .size(text::BODY_SM)
                    .color(pal.text_muted),
            );
        });
        return action;
    }

    let user_names = state.preset_names_for(source);
    let body_action = match mode {
        PresetViewMode::Cards => {
            let width = ui.available_width();
            let cols = if width >= PRESET_TWO_COL_MIN_W { 2 } else { 1 };
            let gap = space::SM;
            let card_w = if cols == 2 {
                ((width - gap) / 2.0).floor()
            } else {
                width
            };
            let nav_ids: Vec<PresetId> = cards.iter().map(|c| c.preset.id.clone()).collect();
            let ctx = ui.ctx().clone();
            let mut card_action = None;
            ui.spacing_mut().item_spacing.y = gap;
            for (chunk_i, chunk) in cards.chunks(cols).enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (in_row, card) in chunk.iter().enumerate() {
                        let idx = chunk_i * cols + in_row;
                        let p = card.preset;
                        let tex = if let Some((rev, px)) = state.preset_thumb(source, &p.id) {
                            if thumbs.revision(source, &p.id) != Some(rev) {
                                Some(thumbs.insert_pixels(
                                    source.clone(),
                                    p.id.clone(),
                                    rev,
                                    px,
                                    &ctx,
                                ))
                            } else {
                                thumbs.get(source, &p.id)
                            }
                        } else {
                            None
                        };
                        ui.push_id(p.id.as_str(), |ui| {
                            if let Some(a) = preset_card(
                                ui,
                                p,
                                &card.chip,
                                &card.label,
                                chosen == Some(&p.id),
                                card_w,
                                tex.as_ref(),
                                editing.as_deref_mut(),
                                restore_focus,
                                focus == Some(&p.id),
                                idx,
                                cards.len(),
                                cols,
                                &nav_ids,
                            ) {
                                card_action = Some(a);
                            }
                        });
                    }
                });
            }
            card_action
        }
        PresetViewMode::List => preset_list(ui, cards, chosen, focus, editing, restore_focus),
        PresetViewMode::Table => preset_table(
            ui,
            state,
            source,
            user_names,
            cards,
            chosen,
            focus,
            editing,
            restore_focus,
        ),
    };
    body_action.or(action)
}

/// The presets picker, filled by wiring when the tile goes live. The closed button sits on the
/// video, so it uses the dark palette; the popup thumbnail grid keeps the active theme (ADR-0056).
#[allow(clippy::too_many_arguments)]
fn presets<'a>(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    list: &'a [Preset],
    user_names: Option<&BTreeMap<String, String>>,
    chosen: Option<&PresetId>,
    was_open: bool,
    editing: &mut Option<InlinePresetEdit>,
    restore_focus: &mut Option<PresetId>,
    thumbs: &mut PresetThumbCache,
) -> PresetsOut<'a> {
    let mut action = None;
    let title = presets_title(list, user_names, chosen);
    let trigger = preset_trigger(ui, &title, was_open);
    let popup_id = ui.make_persistent_id(("camdeck.ptz.presets", id));

    // When inline-editing a preset name inside the picker, Escape cancels the inline edit first
    // and keeps the preset popup open (ui-dna §3.1). A second Escape closes the popup normally.
    if was_open
        && editing.is_some()
        && ui
            .ctx()
            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        && let Some(ed) = editing.take()
    {
        *restore_focus = Some(ed.preset);
    }

    let popup_w = preset_popup_width(state.settings.preset_view_mode);
    let opened = menu::anchored_wide(&trigger, popup_id, popup_w, |ui| {
        let cards: Vec<GridCard<'a>> = list
            .iter()
            .enumerate()
            .map(|(i, p)| GridCard {
                preset: p,
                label: resolve_preset_name(i, p, user_names),
                chip: (i + 1).to_string(),
            })
            .collect();
        let focus = (!was_open).then(|| list.first().map(|p| &p.id)).flatten();
        action = preset_grid(
            ui,
            state,
            id,
            &cards,
            chosen,
            focus,
            thumbs,
            Some(editing),
            restore_focus,
        );
        menu::separator(ui);
        if menu::action(ui, Icon::Plus, i18n::t(Key::PtzPresetSave)).clicked() {
            action = Some(PresetAction::Save {
                default_index: list.len() + 1,
            });
            ui.close();
        }
    });

    PresetsOut {
        action,
        open: opened.is_some(),
        focused: trigger.has_focus(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::Keymap;
    use camdeck_core::caps::PtzCaps;
    use camdeck_core::ids::PresetId;

    fn moved(cmd: Option<PtzCmd>) -> bool {
        matches!(cmd, Some(PtzCmd::Move(_)))
    }

    #[test]
    fn velocity_for_diagonal() {
        let keys = HeldKeys {
            up: true,
            left: true,
            ..HeldKeys::default()
        };
        assert_eq!(
            velocity_for(keys),
            Some(PtzVelocity {
                pan: -0.5,
                tilt: 0.5,
                zoom: 0.0
            })
        );
    }

    #[test]
    fn velocity_zoom_keys() {
        let zin = HeldKeys {
            zoom_in: true,
            ..HeldKeys::default()
        };
        let zout = HeldKeys {
            zoom_out: true,
            ..HeldKeys::default()
        };
        assert_eq!(velocity_for(zin).map(|v| v.zoom), Some(SPEED));
        assert_eq!(velocity_for(zout).map(|v| v.zoom), Some(-SPEED));
    }

    #[test]
    fn velocity_none_when_released() {
        assert_eq!(velocity_for(HeldKeys::default()), None);
        let opposite = HeldKeys {
            left: true,
            right: true,
            ..HeldKeys::default()
        };
        assert_eq!(velocity_for(opposite), None);
    }

    #[test]
    fn ptz_hidden_without_capability() {
        assert_eq!(
            ptz_controls(&Capabilities::default()),
            PtzControls {
                arrows: false,
                presets: false,
                tap_to_point: false,
            }
        );
        let presets_only = Capabilities {
            ptz: Some(PtzCaps {
                presets: true,
                ..PtzCaps::default()
            }),
            ..Capabilities::default()
        };
        assert_eq!(
            ptz_controls(&presets_only),
            PtzControls {
                arrows: false,
                presets: true,
                tap_to_point: false,
            }
        );
        let full = Capabilities {
            ptz: Some(PtzCaps {
                continuous: true,
                presets: true,
                tap_to_point: true,
                ..PtzCaps::default()
            }),
            ..Capabilities::default()
        };
        assert_eq!(
            ptz_controls(&full),
            PtzControls {
                arrows: true,
                presets: true,
                tap_to_point: true,
            }
        );
    }

    fn preset(id: &str, name: &str) -> Preset {
        Preset {
            id: PresetId::new(id),
            name: name.into(),
            position: None,
        }
    }

    #[test]
    fn vendor_name_wins_and_local_name_is_fallback_for_unnamed_presets() {
        assert_eq!(resolve_preset_name(0, &preset("1", "Cổng"), None), "Cổng");
        assert_eq!(resolve_preset_name(2, &preset("3", ""), None), "Vị trí 3");
        assert_eq!(resolve_preset_name(4, &preset("x", "  "), None), "Vị trí 5");

        let mut custom = BTreeMap::new();
        custom.insert("1".to_owned(), "Cửa chính".to_owned());
        custom.insert("3".to_owned(), "Local only".to_owned());
        assert_eq!(
            resolve_preset_name(0, &preset("1", "Cổng"), Some(&custom)),
            "Cổng",
            "provider name is canonical"
        );
        assert_eq!(
            resolve_preset_name(2, &preset("3", ""), Some(&custom)),
            "Local only",
            "local name is used when provider has no name"
        );

        i18n::set_lang(i18n::Lang::En);
        assert_eq!(resolve_preset_name(0, &preset("1", ""), None), "Position 1");
        i18n::set_lang(i18n::Lang::Vi);
    }

    #[test]
    fn closed_presets_combo_shows_the_last_picked_preset() {
        let list = [preset("1", "Cổng"), preset("3", "")];
        assert_eq!(presets_title(&list, None, None), i18n::ptz_preset());
        assert_eq!(
            presets_title(&list, None, Some(&PresetId::new("1"))),
            "Cổng"
        );
        assert_eq!(
            presets_title(&list, None, Some(&PresetId::new("3"))),
            "Vị trí 2"
        );
        let mut custom = BTreeMap::new();
        custom.insert("1".to_owned(), "Sân trước".to_owned());
        assert_eq!(
            presets_title(&list, Some(&custom), Some(&PresetId::new("1"))),
            "Cổng",
            "provider name is canonical in the closed picker too"
        );
        assert_eq!(
            presets_title(&list, None, Some(&PresetId::new("gone"))),
            i18n::ptz_preset(),
            "a preset no longer in the list shows the placeholder"
        );
    }

    #[test]
    fn picking_a_preset_sends_goto() {
        let id = DeviceId::new("cam-1");
        let p = Preset {
            id: PresetId::new("7"),
            name: "Cổng".into(),
            position: None,
        };
        assert!(matches!(
            preset_goto(&id, &p),
            Msg::Ptz(d, PtzCmd::Goto(t)) if d == id && t == PresetId::new("7")
        ));
    }

    #[test]
    fn repeat_every_500ms_while_held() {
        let ms = Duration::from_millis;
        let held = HeldKeys {
            right: true,
            ..HeldKeys::default()
        };
        assert!(moved(ptz_tick(held, None, ms(0))));
        assert_eq!(ptz_tick(held, Some(ms(0)), ms(250)), None);
        assert!(moved(ptz_tick(held, Some(ms(0)), ms(500))));
        assert_eq!(ptz_tick(held, Some(ms(500)), ms(999)), None);
        assert!(moved(ptz_tick(held, Some(ms(500)), ms(1000))));
        assert_eq!(
            ptz_tick(HeldKeys::default(), Some(ms(1000)), ms(1100)),
            Some(PtzCmd::Stop)
        );
        assert_eq!(ptz_tick(HeldKeys::default(), None, ms(1200)), None);
    }

    #[test]
    fn velocity_follows_speed() {
        let right = HeldKeys {
            right: true,
            ..HeldKeys::default()
        };
        let pan = |s: f32| velocity_at(right, s).map(|v| v.pan);
        assert_eq!(pan(PtzSpeed::Slow.value()), Some(0.25));
        assert_eq!(pan(PtzSpeed::Fast.value()), Some(1.0));
        assert_eq!(pan(3.0), Some(1.0), "clamped");
        assert_eq!(
            velocity_for(right),
            velocity_at(right, PtzSpeed::Medium.value())
        );
        assert!(matches!(
            ptz_tick_at(right, 1.0, None, Duration::ZERO),
            Some(PtzCmd::Move(v)) if v.pan == 1.0
        ));
    }

    #[test]
    fn speed_cycles_through_three_steps() {
        let s = PtzSpeed::default();
        assert_eq!(s, PtzSpeed::Medium);
        assert_eq!(s.next(), PtzSpeed::Fast);
        assert_eq!(s.next().next(), PtzSpeed::Slow);
        assert_eq!(s.next().next().next(), s);
    }

    #[test]
    fn keyboard_drives_hovered_tile_then_selected() {
        assert_eq!(keyboard_target(Some(2), Some(0)), Some(2));
        assert_eq!(keyboard_target(None, Some(0)), Some(0));
        assert_eq!(keyboard_target(None, None), None);
    }

    #[test]
    fn pad_centre_is_a_dead_zone() {
        assert_eq!(
            pad_direction(egui::vec2(3.0, -3.0), 40.0),
            HeldKeys::default()
        );
        assert_eq!(
            pad_direction(egui::vec2(30.0, 0.0), 0.0),
            HeldKeys::default()
        );
    }

    #[test]
    fn pad_maps_eight_directions() {
        let d = |x: f32, y: f32| pad_direction(egui::vec2(x, y), 40.0);
        let k = |up, down, left, right| HeldKeys {
            up,
            down,
            left,
            right,
            ..HeldKeys::default()
        };
        assert_eq!(d(30.0, 0.0), k(false, false, false, true));
        assert_eq!(
            d(0.0, -30.0),
            k(true, false, false, false),
            "screen y up is tilt up"
        );
        assert_eq!(d(-30.0, 0.0), k(false, false, true, false));
        assert_eq!(d(0.0, 30.0), k(false, true, false, false));
        assert_eq!(d(20.0, -20.0), k(true, false, false, true));
        assert_eq!(d(-20.0, -20.0), k(true, false, true, false));
        assert_eq!(d(-20.0, 20.0), k(false, true, true, false));
        assert_eq!(d(20.0, 20.0), k(false, true, false, true));
        // A press dragged outside the ring keeps its direction.
        assert_eq!(d(120.0, 5.0), k(false, false, false, true));
    }

    #[test]
    fn pad_radius_is_bounded() {
        let small = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100.0, 80.0));
        let big = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        assert_eq!(pad_radius(small), 28.0);
        assert_eq!(pad_radius(big), 48.0);
    }

    #[test]
    fn presets_combobox_opens_cleanly_and_tracks_open_state() {
        use camdeck_config::model::{Config, Layout};
        use camdeck_config::paths::DataDir;

        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let mut state = AppState::new(&data_dir, &Config::default(), Layout::default());
        let id = DeviceId::lan("cam-1");
        state.presets.insert(
            id.clone(),
            vec![
                Preset {
                    id: PresetId::new("1"),
                    name: "Cổng".into(),
                    position: None,
                },
                Preset {
                    id: PresetId::new("2"),
                    name: "Sân".into(),
                    position: None,
                },
            ],
        );
        let caps = Capabilities {
            ptz: Some(PtzCaps {
                continuous: true,
                presets: true,
                ..PtzCaps::default()
            }),
            ..Capabilities::default()
        };
        let tile_rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
        let screen_rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let hovered_tile = OverlayCtx {
            rect: tile_rect,
            slot: 0,
            hovered: true,
            selected: true,
            focused: false,
            reveal: 1.0,
            keyboard: true,
            video_rect: Some(tile_rect),
            zoom: TileZoom::default(),
            video_click: None,
        };
        let unhovered_tile = OverlayCtx {
            hovered: false,
            reveal: 0.0,
            ..hovered_tile
        };
        let mut ptz_state = PtzState::default();
        let ctx = egui::Context::default();
        theme::install(&ctx);

        let raw_with = |events: Vec<egui::Event>| egui::RawInput {
            screen_rect: Some(screen_rect),
            events,
            ..egui::RawInput::default()
        };

        // Frame 1: hovered tile shows closed presets ComboBox.
        theme::run_headless(&ctx, raw_with(Vec::new()), |ui| {
            let msgs = show(
                ui,
                &state,
                &id,
                Some(&caps),
                &hovered_tile,
                &mut ptz_state,
                &Keymap::default(),
            );
            assert!(msgs.is_empty());
        });
        assert!(!ptz_state.tiles[&id].presets_open);

        // Frame 2 + 3: click the presets ComboBox trigger to open the popup.
        let click_pos = egui::pos2(
            tile_rect.min.x + space::SM + 24.0,
            tile_rect.max.y - space::SM - 14.0,
        );
        theme::run_headless(
            &ctx,
            raw_with(vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ]),
            |ui| {
                let _ = show(
                    ui,
                    &state,
                    &id,
                    Some(&caps),
                    &hovered_tile,
                    &mut ptz_state,
                    &Keymap::default(),
                );
            },
        );
        theme::run_headless(
            &ctx,
            raw_with(vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]),
            |ui| {
                let _ = show(
                    ui,
                    &state,
                    &id,
                    Some(&caps),
                    &hovered_tile,
                    &mut ptz_state,
                    &Keymap::default(),
                );
            },
        );
        assert!(
            ptz_state.tiles[&id].presets_open,
            "clicking presets ComboBox must track presets_open = true"
        );

        // Frame 4: pointer leaves tile, chrome and popup remain open.
        theme::run_headless(&ctx, raw_with(Vec::new()), |ui| {
            let _ = show(
                ui,
                &state,
                &id,
                Some(&caps),
                &unhovered_tile,
                &mut ptz_state,
                &Keymap::default(),
            );
        });
        assert!(
            ptz_state.tiles[&id].presets_open,
            "presets_open must stay true while popup is open even when unhovered"
        );

        // Frame 5: without presets capability, presets_open resets to false.
        theme::run_headless(&ctx, raw_with(Vec::new()), |ui| {
            let _ = show(
                ui,
                &state,
                &id,
                None,
                &unhovered_tile,
                &mut ptz_state,
                &Keymap::default(),
            );
        });
        assert!(!ptz_state.tiles[&id].presets_open);

        // Empty preset list renders cleanly when opened.
        let empty_id = DeviceId::lan("cam-empty");
        theme::run_headless(&ctx, raw_with(Vec::new()), |ui| {
            let mut editing = None;
            let mut restore_focus = None;
            let mut thumbs = PresetThumbCache::default();
            let out = presets(
                ui,
                &state,
                &empty_id,
                &[],
                None,
                None,
                false,
                &mut editing,
                &mut restore_focus,
                &mut thumbs,
            );
            assert!(out.action.is_none());
            assert!(!out.open);
        });
    }

    #[test]
    fn tap_to_point_gates_mode_capability_rate_limit_and_rect() {
        let vrect = Rect::from_min_size(egui::pos2(0.0, 50.0), egui::vec2(400.0, 200.0));
        let ms = Duration::from_millis;
        let inside = egui::pos2(100.0, 150.0); // (0.25, 0.5)
        let outside = egui::pos2(100.0, 10.0); // in top letterbox bar
        let z = TileZoom::default();

        // Off mode or missing capability refuses clicks.
        assert_eq!(
            try_tap_to_point(false, true, inside, vrect, z, None, ms(0)),
            None
        );
        assert_eq!(
            try_tap_to_point(true, false, inside, vrect, z, None, ms(0)),
            None
        );
        // Click outside fitted video rect is ignored.
        assert_eq!(
            try_tap_to_point(true, true, outside, vrect, z, None, ms(0)),
            None
        );
        // Valid click inside video rect maps to normalized coordinates.
        let (x, y) = try_tap_to_point(true, true, inside, vrect, z, None, ms(100)).unwrap();
        assert!((x - 0.25).abs() < 1e-4 && (y - 0.5).abs() < 1e-4);
        // Rate limit suppresses rapid clicks within POINT_RATE_LIMIT.
        assert_eq!(
            try_tap_to_point(true, true, inside, vrect, z, Some(ms(100)), ms(400)),
            None
        );
        assert!(try_tap_to_point(true, true, inside, vrect, z, Some(ms(100)), ms(600)).is_some());
        // Zoomed tile maps through the active UV crop.
        let zoomed = TileZoom {
            scale: 2.0,
            center: egui::vec2(0.5, 0.5),
        };
        let (zx, zy) = try_tap_to_point(true, true, inside, vrect, zoomed, None, ms(700)).unwrap();
        // UV x is [0.25, 0.75]; fx=0.25 -> 0.25 + 0.25*0.5 = 0.375.
        assert!((zx - 0.375).abs() < 1e-4 && (zy - 0.5).abs() < 1e-4);
    }

    #[test]
    fn tap_to_point_show_dispatches_and_clears_mode_without_cap() {
        use camdeck_config::model::{Config, Layout};
        use camdeck_config::paths::DataDir;

        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let state = AppState::new(&data_dir, &Config::default(), Layout::default());
        let id = DeviceId::bridge("ezviz", "FAKE0000001");
        let caps = Capabilities {
            ptz: Some(PtzCaps {
                continuous: true,
                tap_to_point: true,
                ..PtzCaps::default()
            }),
            ..Capabilities::default()
        };
        let tile_rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
        let vrect = Rect::from_min_size(egui::pos2(0.0, 50.0), egui::vec2(400.0, 200.0));
        let mut ptz_state = PtzState::default();
        ptz_state.tiles.entry(id.clone()).or_default().point_mode = true;
        let ctx = egui::Context::default();
        theme::install(&ctx);

        let tile = OverlayCtx {
            rect: tile_rect,
            slot: 0,
            hovered: true,
            selected: true,
            focused: false,
            reveal: 1.0,
            keyboard: true,
            video_rect: Some(vrect),
            zoom: TileZoom::default(),
            video_click: Some(egui::pos2(200.0, 150.0)),
        };
        let mut sent = Vec::new();
        theme::run_headless(
            &ctx,
            egui::RawInput {
                time: Some(1.0),
                screen_rect: Some(tile_rect),
                ..egui::RawInput::default()
            },
            |ui| {
                sent = show(
                    ui,
                    &state,
                    &id,
                    Some(&caps),
                    &tile,
                    &mut ptz_state,
                    &Keymap::default(),
                );
            },
        );
        assert!(matches!(
            sent.as_slice(),
            [Msg::Ptz(d, PtzCmd::Point { x, y })]
                if *d == id && (*x - 0.5).abs() < 1e-4 && (*y - 0.5).abs() < 1e-4
        ));
        assert!(ptz_state.tiles[&id].marker.is_some());

        // Second click 200ms later is rate-limited.
        theme::run_headless(
            &ctx,
            egui::RawInput {
                time: Some(1.2),
                screen_rect: Some(tile_rect),
                ..egui::RawInput::default()
            },
            |ui| {
                sent = show(
                    ui,
                    &state,
                    &id,
                    Some(&caps),
                    &tile,
                    &mut ptz_state,
                    &Keymap::default(),
                );
            },
        );
        assert!(sent.is_empty());

        // Losing capability forces point_mode off.
        theme::run_headless(
            &ctx,
            egui::RawInput {
                time: Some(2.0),
                screen_rect: Some(tile_rect),
                ..egui::RawInput::default()
            },
            |ui| {
                sent = show(
                    ui,
                    &state,
                    &id,
                    None,
                    &tile,
                    &mut ptz_state,
                    &Keymap::default(),
                );
            },
        );
        assert!(!ptz_state.tiles[&id].point_mode);
        assert!(ptz_state.tiles[&id].marker.is_none());
    }

    #[test]
    fn keyboard_ptz_is_ignored_while_lightbox_or_modal_dialog_is_open() {
        use camdeck_config::model::{Config, Layout};
        use camdeck_config::paths::DataDir;
        use camdeck_core::ids::AlarmId;

        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let mut state = AppState::new(&data_dir, &Config::default(), Layout::default());
        let id = DeviceId::bridge("ezviz", "FAKE0000001");
        let caps = Capabilities {
            ptz: Some(PtzCaps {
                continuous: true,
                ..PtzCaps::default()
            }),
            ..Capabilities::default()
        };
        let tile_rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
        let tile = OverlayCtx {
            rect: tile_rect,
            slot: 0,
            hovered: true,
            selected: true,
            focused: false,
            reveal: 1.0,
            keyboard: true,
            video_rect: None,
            zoom: TileZoom::default(),
            video_click: None,
        };
        let arrow_left = || egui::RawInput {
            time: Some(1.0),
            screen_rect: Some(tile_rect),
            events: vec![egui::Event::Key {
                key: egui::Key::ArrowLeft,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };

        // 1. With lightbox open, ArrowLeft must not pan the camera.
        state.notifications.viewing_picture = Some((id.clone(), AlarmId::new("a1"), None, Some(0)));
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut ptz_state = PtzState::default();
        let mut sent = Vec::new();
        theme::run_headless(&ctx, arrow_left(), |ui| {
            sent = show(
                ui,
                &state,
                &id,
                Some(&caps),
                &tile,
                &mut ptz_state,
                &Keymap::default(),
            );
        });
        assert!(
            sent.is_empty(),
            "PTZ keyboard must be suppressed while lightbox is open: {sent:?}"
        );

        // 2. With any modal dialog open, ArrowLeft must not pan the camera.
        state.notifications.viewing_picture = None;
        state.dialogs.open = Some(crate::state::Dialog::Settings);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut ptz_state = PtzState::default();
        sent.clear();
        theme::run_headless(&ctx, arrow_left(), |ui| {
            sent = show(
                ui,
                &state,
                &id,
                Some(&caps),
                &tile,
                &mut ptz_state,
                &Keymap::default(),
            );
        });
        assert!(
            sent.is_empty(),
            "PTZ keyboard must be suppressed while a modal dialog is open: {sent:?}"
        );

        // 3. With neither open, ArrowLeft pans as expected.
        state.dialogs.open = None;
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut ptz_state = PtzState::default();
        sent.clear();
        theme::run_headless(&ctx, arrow_left(), |ui| {
            sent = show(
                ui,
                &state,
                &id,
                Some(&caps),
                &tile,
                &mut ptz_state,
                &Keymap::default(),
            );
        });
        assert!(
            sent.iter()
                .any(|m| matches!(m, Msg::Ptz(d, PtzCmd::Move(_)) if *d == id)),
            "PTZ keyboard should pan when no lightbox or modal is open: {sent:?}"
        );
    }

    #[test]
    fn keyboard_ptz_follows_the_rebound_keys() {
        use crate::actions::{ActionId, Chord};
        use camdeck_config::model::{Config, Layout};
        use camdeck_config::paths::DataDir;

        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let mut state = AppState::new(&data_dir, &Config::default(), Layout::default());
        let mut map = Keymap::default();
        map.bind(ActionId::PtzLeft, Chord::key(egui::Key::J));
        state.settings.shortcuts = map.to_config(&Default::default());
        let id = DeviceId::bridge("ezviz", "FAKE0000001");
        let caps = Capabilities {
            ptz: Some(PtzCaps {
                continuous: true,
                ..PtzCaps::default()
            }),
            ..Capabilities::default()
        };
        let tile_rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
        let tile = OverlayCtx {
            rect: tile_rect,
            slot: 0,
            hovered: true,
            selected: true,
            focused: false,
            reveal: 1.0,
            keyboard: true,
            video_rect: None,
            zoom: TileZoom::default(),
            video_click: None,
        };
        let press = |key| egui::RawInput {
            time: Some(1.0),
            screen_rect: Some(tile_rect),
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        let moves = |key| {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            let mut ptz_state = PtzState::default();
            let mut sent = Vec::new();
            theme::run_headless(&ctx, press(key), |ui| {
                sent = show(
                    ui,
                    &state,
                    &id,
                    Some(&caps),
                    &tile,
                    &mut ptz_state,
                    &Keymap::from_config(&state.settings.shortcuts),
                );
            });
            sent.iter()
                .any(|m| matches!(m, Msg::Ptz(d, PtzCmd::Move(_)) if *d == id))
        };
        assert!(moves(egui::Key::J), "J is now the left key");
        assert!(!moves(egui::Key::ArrowLeft), "the old arrow no longer pans");
        assert!(
            moves(egui::Key::ArrowRight),
            "other arrows keep their defaults"
        );
    }

    /// Shows a PTZ tile for one frame with `key` pressed under `mods`; true when it pans.
    fn pans(map: &Keymap, key: egui::Key, mods: egui::Modifiers) -> bool {
        let state = test_state();
        let id = DeviceId::bridge("ezviz", "FAKE0000001");
        let caps = Capabilities {
            ptz: Some(PtzCaps {
                continuous: true,
                ..PtzCaps::default()
            }),
            ..Capabilities::default()
        };
        let tile_rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
        let tile = OverlayCtx {
            rect: tile_rect,
            slot: 0,
            hovered: true,
            selected: true,
            focused: false,
            reveal: 1.0,
            keyboard: true,
            video_rect: None,
            zoom: TileZoom::default(),
            video_click: None,
        };
        let raw = egui::RawInput {
            time: Some(1.0),
            screen_rect: Some(tile_rect),
            events: vec![
                egui::Event::ModifiersChanged(mods),
                egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: mods,
                },
            ],
            ..egui::RawInput::default()
        };
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut ptz_state = PtzState::default();
        let mut sent = Vec::new();
        theme::run_headless(&ctx, raw, |ui| {
            sent = show(ui, &state, &id, Some(&caps), &tile, &mut ptz_state, map);
        });
        sent.iter()
            .any(|m| matches!(m, Msg::Ptz(d, PtzCmd::Move(_)) if *d == id))
    }

    fn test_state() -> AppState {
        use camdeck_config::model::{Config, Layout};
        use camdeck_config::paths::DataDir;
        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        AppState::new(&data_dir, &Config::default(), Layout::default())
    }

    #[test]
    fn a_held_arrow_still_pans_with_extra_modifiers() {
        let map = Keymap::default();
        assert!(pans(&map, egui::Key::ArrowLeft, egui::Modifiers::NONE));
        assert!(pans(&map, egui::Key::ArrowLeft, egui::Modifiers::SHIFT));
        assert!(pans(&map, egui::Key::ArrowLeft, egui::Modifiers::ALT));
    }

    #[test]
    fn a_modified_chord_bound_to_another_action_does_not_pan() {
        use crate::actions::{ActionId, Chord};
        let mut map = Keymap::default();
        map.bind(ActionId::Snapshot, Chord::ctrl(egui::Key::ArrowLeft));
        assert!(!pans(&map, egui::Key::ArrowLeft, egui::Modifiers::COMMAND));
        assert!(pans(&map, egui::Key::ArrowLeft, egui::Modifiers::NONE));
        assert!(pans(&map, egui::Key::ArrowLeft, egui::Modifiers::SHIFT));
    }

    // ---- P1-10: hit targets, inset scrim pill, non-colour ON cue, focus keeps chrome ----

    use eframe::egui::accesskit::{Role, Toggled};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    struct PtzHarness {
        state: AppState,
        id: DeviceId,
        caps: Capabilities,
        tile: OverlayCtx,
        ptz: PtzState,
    }

    fn ptz_harness(
        point_mode: bool,
        tile: impl FnOnce(OverlayCtx) -> OverlayCtx,
    ) -> Harness<'static, PtzHarness> {
        let id = DeviceId::bridge("ezviz", "FAKE0000001");
        let caps = Capabilities {
            ptz: Some(PtzCaps {
                continuous: true,
                tap_to_point: true,
                ..PtzCaps::default()
            }),
            ..Capabilities::default()
        };
        let tile_rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
        let base = OverlayCtx {
            rect: tile_rect,
            slot: 0,
            hovered: true,
            selected: false,
            focused: false,
            reveal: 1.0,
            keyboard: false,
            video_rect: None,
            zoom: TileZoom::default(),
            video_click: None,
        };
        let mut ptz = PtzState::default();
        ptz.tiles.entry(id.clone()).or_default().point_mode = point_mode;
        let hs = PtzHarness {
            state: test_state(),
            id,
            caps,
            tile: tile(base),
            ptz,
        };
        let mut h = Harness::builder()
            .with_size(egui::vec2(400.0, 300.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui_state(
                |ui, hs: &mut PtzHarness| {
                    let _ = show(
                        ui,
                        &hs.state,
                        &hs.id,
                        Some(&hs.caps),
                        &hs.tile,
                        &mut hs.ptz,
                        &Keymap::default(),
                    );
                },
                hs,
            );
        h.run();
        h
    }

    #[test]
    fn zoom_buttons_and_pills_are_at_least_a_small_button_tall() {
        let h = ptz_harness(false, |t| t);
        for tip in [i18n::ptz_zoom_in(), i18n::ptz_zoom_out()] {
            let r = h.get_by_role_and_label(Role::Button, tip).rect();
            assert!(r.width() >= size::BUTTON_H_SM, "{tip}: {r:?}");
            assert!(r.height() >= size::BUTTON_H_SM, "{tip}: {r:?}");
        }
        let speed = h
            .get_by_role_and_label(Role::Button, &i18n::ptz_speed(PtzSpeed::Medium.label()))
            .rect();
        assert!(speed.height() >= size::BUTTON_H_SM, "speed pill {speed:?}");
        let point = h
            .get_by_role_and_label(Role::Button, i18n::ptz_point_mode())
            .rect();
        assert!(point.height() >= size::BUTTON_H_SM, "point pill {point:?}");
    }

    #[test]
    fn the_point_pill_announces_on_and_off_and_shows_more_than_colour_when_on() {
        let off = ptz_harness(false, |t| t);
        let on = ptz_harness(true, |t| t);
        let node = |h: &Harness<'static, PtzHarness>| {
            let n = h.get_by_role_and_label(Role::Button, i18n::ptz_point_mode());
            (n.accesskit_node().toggled(), n.rect())
        };
        let (off_state, off_rect) = node(&off);
        let (on_state, on_rect) = node(&on);
        assert_eq!(off_state, Some(Toggled::False));
        assert_eq!(on_state, Some(Toggled::True));
        // The ON pill carries a check mark, so it is wider than the OFF one (not colour alone).
        assert!(
            on_rect.width() > off_rect.width(),
            "{on_rect:?} vs {off_rect:?}"
        );
    }

    #[test]
    fn keyboard_focus_inside_the_chrome_keeps_it_visible_after_the_pointer_leaves() {
        let mut h = ptz_harness(false, |t| t);
        h.get_by_role_and_label(Role::Button, i18n::ptz_zoom_in())
            .focus();
        h.run();
        {
            let hs = h.state_mut();
            hs.tile.hovered = false;
            hs.tile.reveal = 0.0;
        }
        h.run();
        assert!(
            h.query_by_role_and_label(Role::Button, i18n::ptz_zoom_in())
                .is_some(),
            "chrome must stay while focus is inside it"
        );
        // Focus leaves: the chrome hides again.
        h.get_by_role_and_label(Role::Button, i18n::ptz_zoom_in())
            .accesskit_node();
        h.ctx
            .memory_mut(|m| m.surrender_focus(m.focused().expect("focused")));
        h.run();
        h.run();
        assert!(
            h.query_by_role_and_label(Role::Button, i18n::ptz_zoom_in())
                .is_none(),
            "chrome hides once focus is gone and the pointer is away"
        );
    }

    #[test]
    fn a_focused_tile_shows_the_chrome_so_tab_can_reach_it() {
        let h = ptz_harness(false, |t| OverlayCtx {
            hovered: false,
            reveal: 0.0,
            focused: true,
            ..t
        });
        h.get_by_role_and_label(Role::Button, i18n::ptz_zoom_in());
    }
    #[test]
    fn chrome_visible_follows_pointer_move_popup_tile_focus_or_inner_focus() {
        assert!(!chrome_visible(false, false, false, false, false));
        assert!(chrome_visible(true, false, false, false, false));
        assert!(chrome_visible(false, true, false, false, false));
        assert!(chrome_visible(false, false, true, false, false));
        assert!(chrome_visible(false, false, false, true, false));
        assert!(chrome_visible(false, false, false, false, true));
    }

    #[test]
    fn preset_row_buttons_are_a_small_button_hit_target() {
        const { assert!(PRESET_ICON >= size::BUTTON_H_SM) };
    }

    #[test]
    fn zoom_buttons_are_inset_three_pixels_in_a_pill_clear_of_the_pad_and_speed_row() {
        let tile = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 300.0));
        let pad_rect = pad_rect_of(tile);
        let pill = zoom_pill_rect(pad_rect);
        let (zin, zout) = zoom_button_rects(pill);
        for b in [zin, zout] {
            assert!(b.width() >= size::BUTTON_H_SM && b.height() >= size::BUTTON_H_SM);
            assert!(pill.contains_rect(b));
        }
        assert_eq!(zin.min.x - pill.min.x, 3.0);
        assert_eq!(pill.max.x - zin.max.x, 3.0);
        assert_eq!(zin.min.y - pill.min.y, 3.0);
        assert_eq!(pill.max.y - zout.max.y, 3.0);
        assert!(!pill.intersects(pad_rect), "zoom pill clear of the pad");
        assert!(speed_row_bottom(pad_rect) <= pill.min.y);
        assert!(speed_row_bottom(pad_rect) <= pad_rect.min.y);
    }

    // ---- ADR-0056: preset thumbnail card grid & inline rename ----

    struct PresetPickerHarness {
        state: AppState,
        id: DeviceId,
        caps: Capabilities,
        tile: OverlayCtx,
        ptz: PtzState,
        msgs: Vec<Msg>,
    }

    fn preset_picker_harness(with_thumb: bool) -> Harness<'static, PresetPickerHarness> {
        let id = DeviceId::lan("cam-1");
        let mut state = test_state();
        state.presets.insert(
            id.clone(),
            vec![
                Preset {
                    id: PresetId::new("1"),
                    name: "Gate".into(),
                    position: None,
                },
                Preset {
                    id: PresetId::new("2"),
                    name: "Yard".into(),
                    position: None,
                },
            ],
        );
        if with_thumb {
            let px = crate::state::ThumbPixels {
                size: [4, 2],
                rgba: std::sync::Arc::from([0x33u8; 4 * 2 * 4]),
            };
            state
                .preset_thumbs
                .insert((id.clone(), PresetId::new("1")), (1, px));
        }
        let caps = Capabilities {
            ptz: Some(PtzCaps {
                continuous: true,
                presets: true,
                ..PtzCaps::default()
            }),
            ..Capabilities::default()
        };
        let tile_rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(560.0, 420.0));
        let tile = OverlayCtx {
            rect: tile_rect,
            slot: 0,
            hovered: true,
            selected: true,
            focused: false,
            reveal: 1.0,
            keyboard: true,
            video_rect: Some(tile_rect),
            zoom: TileZoom::default(),
            video_click: None,
        };
        let hs = PresetPickerHarness {
            state,
            id,
            caps,
            tile,
            ptz: PtzState::default(),
            msgs: Vec::new(),
        };
        let mut h = Harness::builder()
            .with_size(egui::vec2(560.0, 420.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui_state(
                |ui, hs: &mut PresetPickerHarness| {
                    let emitted = show(
                        ui,
                        &hs.state,
                        &hs.id,
                        Some(&hs.caps),
                        &hs.tile,
                        &mut hs.ptz,
                        &Keymap::default(),
                    );
                    hs.msgs.extend(emitted);
                },
                hs,
            );
        h.run();
        h
    }

    #[test]
    fn preset_thumbnail_grid_opens_lays_out_two_columns_and_dispatches_goto() {
        let mut h = preset_picker_harness(true);
        h.get_by_role_and_label(Role::ComboBox, i18n::ptz_preset())
            .click();
        h.run();

        let gate = h.get_by_role_and_label(Role::Button, "Gate").rect();
        let yard = h.get_by_role_and_label(Role::Button, "Yard").rect();
        // Two-column layout: Gate is on the left of Yard, same row, non-overlapping.
        assert!(
            gate.max.x <= yard.min.x,
            "cards must not overlap: {gate:?} vs {yard:?}"
        );
        assert!(
            (gate.min.y - yard.min.y).abs() <= 2.0,
            "first two cards sit on the same row: {gate:?} vs {yard:?}"
        );
        // Thumbnail texture was uploaded for preset 1.
        assert_eq!(h.state().ptz.thumbs.len(), 1);

        // Rename and Delete icon buttons have unique labels and >= 28 px hit targets.
        for label in [
            i18n::ptz_preset_action_for(i18n::t(Key::PtzPresetRename), "Gate"),
            i18n::ptz_preset_action_for(i18n::t(Key::PtzPresetDelete), "Gate"),
        ] {
            let r = h.get_by_role_and_label(Role::Button, &label).rect();
            assert!(
                r.width() >= size::BUTTON_H_SM && r.height() >= size::BUTTON_H_SM,
                "{label}: {r:?}"
            );
        }

        // Clicking a preset card emits Goto and closes the popup.
        h.get_by_role_and_label(Role::Button, "Yard").click();
        h.run();
        let id = h.state().id.clone();
        assert!(
            h.state().msgs.iter().any(
                |m| matches!(m, Msg::Ptz(d, PtzCmd::Goto(p)) if d == &id && p == &PresetId::new("2"))
            ),
            "expected Goto(2), got {:?}",
            h.state().msgs
        );
        assert!(
            !h.state().ptz.tiles[&id].presets_open,
            "popup closes after selecting a preset"
        );
    }

    #[test]
    fn inline_preset_rename_supports_escape_cancel_and_enter_commit() {
        let mut h = preset_picker_harness(false);
        h.get_by_role_and_label(Role::ComboBox, i18n::ptz_preset())
            .click();
        h.run();

        let rename_gate = i18n::ptz_preset_action_for(i18n::t(Key::PtzPresetRename), "Gate");
        h.get_by_role_and_label(Role::Button, &rename_gate).click();
        h.run();

        // Inline TextEdit is visible and focused.
        assert!(
            h.query_by_role_and_label(Role::TextInput, &rename_gate)
                .is_some(),
            "inline rename field must open inside the card"
        );

        // First Escape cancels inline edit WITHOUT closing the preset popup.
        h.key_press(egui::Key::Escape);
        h.run();
        let id = h.state().id.clone();
        assert!(
            h.state().ptz.tiles[&id].presets_open,
            "first Escape must keep the preset picker open"
        );
        assert!(
            h.query_by_role_and_label(Role::TextInput, &rename_gate)
                .is_none(),
            "inline edit must close on Escape"
        );
        assert!(
            h.state().msgs.is_empty(),
            "cancelling inline edit must not emit RenamePreset"
        );

        // Open inline rename again, edit the buffer, and click Save.
        h.get_by_role_and_label(Role::Button, &rename_gate).click();
        h.run();
        if let Some(ed) = h
            .state_mut()
            .ptz
            .tiles
            .get_mut(&id)
            .and_then(|m| m.editing.as_mut())
        {
            ed.buf = "Main Gate".into();
        }
        h.run();
        h.get_by_role_and_label(Role::Button, i18n::t(Key::Save))
            .click();
        h.run();

        assert!(
            h.state().msgs.iter().any(|m| matches!(
                m,
                Msg::RenamePreset { device, preset, name }
                    if device == &id && preset == &PresetId::new("1") && name == "Main Gate"
            )),
            "expected RenamePreset(Main Gate), got {:?}",
            h.state().msgs
        );
        assert!(
            h.state().ptz.tiles[&id].presets_open,
            "committing inline rename keeps the picker open so the user sees the new name"
        );

        // Escape when not editing closes the preset popup.
        h.key_press(egui::Key::Escape);
        h.run();
        assert!(
            !h.state().ptz.tiles[&id].presets_open,
            "Escape when not editing must close the preset picker"
        );
    }

    #[test]
    fn thumb_uv_cover_preserves_aspect_ratio() {
        let same = thumb_uv_cover(egui::vec2(320.0, 180.0), egui::vec2(160.0, 90.0));
        assert!((same.min.x - 0.0).abs() < 1e-5 && (same.max.x - 1.0).abs() < 1e-5);
        assert!((same.min.y - 0.0).abs() < 1e-5 && (same.max.y - 1.0).abs() < 1e-5);

        // 4:3 source into 16:9 target crops top and bottom symmetrically.
        let tall = thumb_uv_cover(egui::vec2(400.0, 300.0), egui::vec2(160.0, 90.0));
        assert!((tall.min.x - 0.0).abs() < 1e-5 && (tall.max.x - 1.0).abs() < 1e-5);
        assert!(tall.min.y > 0.1 && (tall.min.y + tall.max.y - 1.0).abs() < 1e-5);
    }

    #[test]
    fn sanitize_preset_name_strips_control_invisible_and_folds_whitespace() {
        assert_eq!(
            sanitize_preset_name("  Front\u{200B}\u{202E}  \tGate\n\u{FEFF}\u{E0041}  "),
            "Front Gate"
        );
        assert_eq!(sanitize_preset_name("\u{200B}\u{200D}\u{FEFF} \n"), "");
        assert_eq!(sanitize_preset_name("<b>Gate</b>"), "<b>Gate</b>");

        // A provider name made only of invisible characters falls back to local or numbered name.
        let mut custom = BTreeMap::new();
        custom.insert("1".to_owned(), "Local\u{200B} Porch".to_owned());
        assert_eq!(
            resolve_preset_name(0, &preset("1", "\u{200B}\u{FEFF}"), Some(&custom)),
            "Local Porch"
        );
        assert_eq!(
            resolve_preset_name(1, &preset("2", "\u{202E}\n"), None),
            i18n::ptz_preset_numbered(2)
        );
    }

    #[test]
    fn resolve_preset_source_distinguishes_camera_cloud_local_and_default() {
        use camdeck_config::model::{CameraConfig, Config, Layout};
        use camdeck_config::paths::DataDir;
        use camdeck_core::ids::{PresetKey, ProviderId};

        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::resolve(Some(dir.path().join("data").into()), dir.path());
        let lan_id = DeviceId::lan("cam-lan");
        let cloud_id = DeviceId::new("bridge:imou:cam-cloud");
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            lan_id.clone(),
            "LAN Cam",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        cfg.camera.push(CameraConfig::new(
            cloud_id.clone(),
            "Cloud Cam",
            ProviderId::new("bridge:imou"),
            PresetKey::new("generic"),
            "",
        ));
        let mut st = AppState::new(&data, &cfg, Layout::default());
        st.cloud_named_presets.insert(
            lan_id.clone(),
            std::collections::HashSet::from([PresetId::new("2")]),
        );

        let mut local = BTreeMap::new();
        local.insert("3".to_owned(), "Saved locally".to_owned());

        assert_eq!(
            resolve_preset_source(&st, &lan_id, &preset("1", "CameraName"), Some(&local)),
            PresetSource::Camera
        );
        assert_eq!(
            resolve_preset_source(&st, &lan_id, &preset("2", "EzvizCloud"), Some(&local)),
            PresetSource::Cloud
        );
        assert_eq!(
            resolve_preset_source(&st, &lan_id, &preset("3", ""), Some(&local)),
            PresetSource::Local
        );
        assert_eq!(
            resolve_preset_source(&st, &lan_id, &preset("4", ""), Some(&local)),
            PresetSource::Default
        );
        // A bridge-reported name is not a cloud-account name unless it is in the cloud set.
        assert_eq!(
            resolve_preset_source(&st, &cloud_id, &preset("1", "ImouName"), None),
            PresetSource::Camera
        );
        st.cloud_named_presets.insert(
            cloud_id.clone(),
            std::collections::HashSet::from([PresetId::new("5")]),
        );
        assert_eq!(
            resolve_preset_source(&st, &cloud_id, &preset("5", "EzvizName"), None),
            PresetSource::Cloud
        );
    }

    #[test]
    fn sanitize_preset_name_caps_length_in_chars() {
        let long = "\u{1F600}".repeat(200);
        let out = sanitize_preset_name(&long);
        assert_eq!(out.chars().count(), MAX_PRESET_NAME_CHARS);
        let words = "ab ".repeat(100);
        let out = sanitize_preset_name(&words);
        assert_eq!(out.chars().count(), MAX_PRESET_NAME_CHARS);
        assert!(!out.ends_with(' '));
        assert_eq!(sanitize_preset_name("Gate"), "Gate");
    }

    #[test]
    fn preset_schedule_summary_reports_active_paused_and_none() {
        use camdeck_config::model::{
            CameraConfig, CameraPresetSchedule, Config, Layout, PresetScheduleEntry, ScheduleTime,
            Weekday,
        };
        use camdeck_config::paths::DataDir;
        use camdeck_core::ids::{PresetKey, ProviderId};

        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::resolve(Some(dir.path().join("data").into()), dir.path());
        let id = DeviceId::lan("cam-1");
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            id.clone(),
            "Cam",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        cfg.preset_schedules.insert(
            id.as_str().to_owned(),
            CameraPresetSchedule {
                enabled: true,
                entries: vec![
                    PresetScheduleEntry {
                        time: ScheduleTime::new(7, 0).unwrap(),
                        days: vec![Weekday::Mon, Weekday::Tue],
                        preset: 1,
                        enabled: true,
                    },
                    PresetScheduleEntry {
                        time: ScheduleTime::new(17, 30).unwrap(),
                        days: vec![Weekday::Fri],
                        preset: 1,
                        enabled: true,
                    },
                    PresetScheduleEntry {
                        time: ScheduleTime::new(22, 0).unwrap(),
                        days: vec![Weekday::Sun],
                        preset: 2,
                        enabled: false,
                    },
                ],
            },
        );
        let st = AppState::new(&data, &cfg, Layout::default());

        let s1 = preset_schedule_summary(&st, &id, &preset("1", "Gate"));
        assert_eq!(s1.short, "07:00, 17:30");
        assert!(s1.active);
        assert!(s1.tooltip.as_deref().is_some_and(|t| t.contains("07:00")));

        let s2 = preset_schedule_summary(&st, &id, &preset("2", "Yard"));
        assert_eq!(s2.short, i18n::t(Key::PtzPresetSchedulePaused));
        assert!(!s2.active);
        assert!(s2.tooltip.as_deref().is_some_and(|t| t.contains("22:00")));

        let s3 = preset_schedule_summary(&st, &id, &preset("3", "Porch"));
        assert_eq!(s3.short, "—");
        assert!(!s3.active);
        assert!(s3.tooltip.is_none());
    }

    #[test]
    fn preset_list_and_table_modes_navigate_with_arrows_and_goto_on_enter() {
        for mode in [PresetViewMode::List, PresetViewMode::Table] {
            let mut h = preset_picker_harness(false);
            h.state_mut().state.settings.preset_view_mode = mode;
            h.run();

            h.get_by_role_and_label(Role::ComboBox, i18n::ptz_preset())
                .click();
            h.run();

            // Verify AccessKit semantics per mode.
            match mode {
                PresetViewMode::List => {
                    let _ = h.get_by_role_and_label(Role::List, i18n::ptz_preset());
                    assert!(h.get_by_role_and_label(Role::ListItem, "Gate").is_focused());
                }
                PresetViewMode::Table => {
                    let _ = h.get_by_role_and_label(Role::Grid, i18n::ptz_preset());
                    let headers: Vec<_> = h.query_all_by_role(Role::ColumnHeader).collect();
                    assert_eq!(headers.len(), 5, "expected 5 column headers");
                    let gate_btn = h.get_by_role_and_label(Role::Button, "Gate");
                    assert!(
                        gate_btn
                            .accesskit_node()
                            .data()
                            .supports_action(egui::accesskit::Action::Click),
                        "table go-to control must be an actionable Button with Click"
                    );
                    assert_eq!(
                        gate_btn.parent().map(|p| p.accesskit_node().role()),
                        Some(Role::GridCell),
                        "table go-to Button must sit inside a GridCell"
                    );
                    assert!(gate_btn.is_focused());
                }
                PresetViewMode::Cards => unreachable!(),
            }

            // ArrowDown moves focus from Gate -> Yard without emitting continuous PTZ Move.
            h.state_mut().msgs.clear();
            h.key_press(egui::Key::ArrowDown);
            h.run();
            assert!(
                !h.state()
                    .msgs
                    .iter()
                    .any(|m| matches!(m, Msg::Ptz(_, PtzCmd::Move(_)))),
                "arrows inside open preset picker must never pan the camera ({mode:?})"
            );
            match mode {
                PresetViewMode::List => {
                    assert!(h.get_by_role_and_label(Role::ListItem, "Yard").is_focused());
                }
                PresetViewMode::Table => {
                    assert!(h.get_by_role_and_label(Role::Button, "Yard").is_focused());
                }
                PresetViewMode::Cards => unreachable!(),
            }

            // Enter goes to Yard and closes the popup.
            h.key_press(egui::Key::Enter);
            h.run();
            let id = h.state().id.clone();
            assert!(
                h.state().msgs.iter().any(|m| matches!(
                    m,
                    Msg::Ptz(d, PtzCmd::Goto(p)) if d == &id && p == &PresetId::new("2")
                )),
                "Enter must dispatch Goto(2) in {mode:?}: {:?}",
                h.state().msgs
            );
            assert!(
                !h.state().ptz.tiles[&id].presets_open,
                "Enter must close the preset picker in {mode:?}"
            );
        }
    }
}
