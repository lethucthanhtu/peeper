//! UI: PTZ overlay of one tile.
//!
//! A round pad (bottom-right of the tile, shown on hover) and the keyboard (arrows, `+`/`-`
//! for zoom) drive continuous PTZ. A press sends `Move`, holding repeats it every [`REPEAT`]
//! (each repeat is one bounded `continuous_move` in wiring), and release sends `Stop`. If the
//! app loses focus egui clears the held keys, which sends `Stop`; the move timeout stops the
//! camera otherwise. The speed pill picks how fast the camera turns.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use eframe::egui::{self, CornerRadius, Rect, Stroke, Vec2};

use camdeck_core::caps::Capabilities;
use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::traits::{Preset, PtzVelocity};

use super::grid::OverlayCtx;
use super::icons::{self, Icon};
use super::menu;
use super::modal;
use super::theme::{self, color, radius, size, space, text};
use super::zoom::{TileZoom, screen_to_video, video_to_screen};
use crate::i18n::{self, Key};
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

/// Per-tile PTZ state kept between frames.
#[derive(Clone, Debug, Default)]
struct PtzMemory {
    held: HeldKeys,
    speed: PtzSpeed,
    last_sent: Option<Duration>,
    presets_open: bool,
    /// The preset picked last, shown in the closed dropdown.
    last_preset: Option<PresetId>,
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
}

impl PtzState {
    pub fn retain(&mut self, keep: impl Fn(&DeviceId) -> bool) {
        self.tiles.retain(|id, _| keep(id));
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
        let out = ui
            .scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
                presets(
                    ui,
                    id,
                    list,
                    user_names,
                    mem.last_preset.as_ref(),
                    mem.presets_open,
                )
            })
            .inner;
        mem.presets_open = out.open;
        focus_in |= out.focused;
        match out.action {
            Some(PresetAction::Goto(p)) => {
                mem.last_preset = Some(p.id.clone());
                msgs.push(preset_goto(id, p));
            }
            Some(PresetAction::Rename { preset, initial }) => {
                msgs.push(Msg::OpenRenamePreset {
                    device: id.clone(),
                    preset,
                    initial,
                });
            }
            Some(PresetAction::Delete(preset)) => {
                if mem.last_preset.as_ref() == Some(&preset) {
                    mem.last_preset = None;
                }
                msgs.push(Msg::DeletePreset {
                    device: id.clone(),
                    preset,
                });
            }
            Some(PresetAction::Save { default_index }) => {
                msgs.push(Msg::OpenSavePreset {
                    device: id.clone(),
                    default_index,
                });
            }
            None => {}
        }
    } else {
        mem.presets_open = false;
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

    let keys = if tile.keyboard && !keyboard_blocked(state) && !ctx.egui_wants_keyboard_input() {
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

/// Resolves the display label of a preset: user-assigned name wins over the camera/bridge name,
/// falling back to the 1-based position (`"Vị trí {n}"` / `"Position {n}"`).
pub fn resolve_preset_name(
    index: usize,
    p: &Preset,
    user_names: Option<&BTreeMap<String, String>>,
) -> String {
    if let Some(custom) = user_names
        .and_then(|m| m.get(p.id.as_str()))
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        return custom.to_owned();
    }
    match p.name.trim() {
        "" => i18n::ptz_preset_numbered(index + 1),
        name => name.to_owned(),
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

/// Content width of the presets list and the side of its row buttons.
const PRESET_LIST_W: f32 = menu::LIST_WIDTH + 24.0;
/// Side of a row button in the presets list: the small-button hit target.
const PRESET_ICON: f32 = size::BUTTON_H_SM;
/// Width of the closed presets dropdown over the video.
const PRESETS_W: f32 = 150.0;

enum PresetAction<'a> {
    Goto(&'a Preset),
    Rename { preset: PresetId, initial: String },
    Delete(PresetId),
    Save { default_index: usize },
}

/// What the presets dropdown reports for one frame.
struct PresetsOut<'a> {
    action: Option<PresetAction<'a>>,
    open: bool,
    /// The keyboard focus sits on the closed dropdown button.
    focused: bool,
}

/// The presets dropdown, filled by wiring when the tile goes live. The closed button sits on the
/// video, so it uses the dark palette; the popup list keeps the active theme.
/// Shows a muted placeholder while the list is empty, per-item rename/delete icons, and a
/// "Save position" action at the bottom.
fn presets<'a>(
    ui: &mut egui::Ui,
    id: &DeviceId,
    list: &'a [Preset],
    user_names: Option<&BTreeMap<String, String>>,
    chosen: Option<&PresetId>,
    was_open: bool,
) -> PresetsOut<'a> {
    let mut action = None;
    let popup_h = modal::max_popup_height(ui.ctx().content_rect().height());
    let combo = ui
        .scope(|ui| {
            theme::apply_palette(ui.style_mut(), theme::ThemeMode::Dark);
            egui::ComboBox::from_id_salt(("camdeck.ptz.presets", id))
                .selected_text(presets_title(list, user_names, chosen))
                .height(popup_h)
                .show_ui(ui, |ui| {
                    // One fixed width (the same as the other tile lists) so a long preset name is cut
                    // with an ellipsis instead of widening the popup past the window edge.
                    let width = menu::fit_width(PRESET_LIST_W, ui.ctx().content_rect().width());
                    ui.set_width(width);
                    if list.is_empty() {
                        // Match the popup's own palette: in light mode it may inherit the dark
                        // style of the button, and the light muted grey is unreadable on it.
                        let muted = if ui.visuals().dark_mode {
                            theme::dark().text_muted
                        } else {
                            theme::palette().text_muted
                        };
                        ui.label(egui::RichText::new(i18n::ptz_no_presets()).color(muted));
                    }
                    for (i, p) in list.iter().enumerate() {
                        let label = resolve_preset_name(i, p, user_names);
                        ui.push_id(p.id.as_str(), |ui| {
                            ui.horizontal(|ui| {
                                let gap = space::XXS;
                                ui.spacing_mut().item_spacing.x = gap;
                                let name_w =
                                    (ui.available_width() - 2.0 * (PRESET_ICON + gap)).max(48.0);
                                let item = ui
                                    .add_sized(
                                        egui::vec2(name_w, PRESET_ICON),
                                        egui::Button::selectable(
                                            chosen == Some(&p.id),
                                            egui::RichText::new(&label).size(theme::text::BODY),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&label);
                                if i == 0 {
                                    theme::focus_if(ui, &item, !was_open);
                                }
                                theme::paint_focus_ring(ui, &item, radius::MD);
                                if item.clicked() {
                                    action = Some(PresetAction::Goto(p));
                                }
                                if icons::button_sized(
                                    ui,
                                    Icon::Edit,
                                    i18n::t(Key::PtzPresetRename),
                                    true,
                                    false,
                                    PRESET_ICON,
                                )
                                .clicked()
                                {
                                    action = Some(PresetAction::Rename {
                                        preset: p.id.clone(),
                                        initial: label.clone(),
                                    });
                                    ui.close();
                                }
                                if icons::button_sized(
                                    ui,
                                    Icon::Trash,
                                    i18n::t(Key::PtzPresetDelete),
                                    true,
                                    false,
                                    PRESET_ICON,
                                )
                                .clicked()
                                {
                                    action = Some(PresetAction::Delete(p.id.clone()));
                                    ui.close();
                                }
                            });
                        });
                    }
                    menu::separator(ui);
                    if menu::action(ui, Icon::Plus, i18n::t(Key::PtzPresetSave)).clicked() {
                        action = Some(PresetAction::Save {
                            default_index: list.len() + 1,
                        });
                        ui.close();
                    }
                })
        })
        .inner;
    let open = combo.inner.is_some();
    let resp = combo.response.on_hover_text(i18n::ptz_preset());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, i18n::ptz_preset()));
    theme::paint_focus_ring(ui, &resp, radius::MD);
    PresetsOut {
        action,
        open,
        focused: resp.has_focus(),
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
    fn unnamed_presets_are_labelled_by_position_and_user_name_wins() {
        assert_eq!(resolve_preset_name(0, &preset("1", "Cổng"), None), "Cổng");
        assert_eq!(resolve_preset_name(2, &preset("3", ""), None), "Vị trí 3");
        assert_eq!(resolve_preset_name(4, &preset("x", "  "), None), "Vị trí 5");

        let mut custom = BTreeMap::new();
        custom.insert("1".to_owned(), "Cửa chính".to_owned());
        custom.insert("3".to_owned(), "   ".to_owned());
        assert_eq!(
            resolve_preset_name(0, &preset("1", "Cổng"), Some(&custom)),
            "Cửa chính",
            "user name wins over camera/bridge name"
        );
        assert_eq!(
            resolve_preset_name(2, &preset("3", ""), Some(&custom)),
            "Vị trí 3",
            "blank user override falls back to numbered position"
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
            "Sân trước"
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
            let out = presets(ui, &empty_id, &[], None, None, false);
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
}
