//! The fullscreen view (ADR-0041, mockup `#screen=full`).
//!
//! When a tile is fullscreen its picture fills the whole area and two bars float over it on
//! dark scrims: a top bar ("Back to grid", the camera's name, its state, resolution and REC
//! chips and a clock) and a bottom strip with the tool pill (snapshot, record,
//! talk, speaker, playback, preset schedule) in the middle and a filmstrip of the page's other
//! cameras at the right. The bars fade out after [`HIDE_AFTER_SECS`] without pointer movement
//! and come back with it. The exit button (and a PTZ button for a camera that has PTZ) sit in
//! the corner on their own pill and outlast the bars ([`exit_overlay`]). The tile's hover actions and PTZ pad sit on the video between the
//! bars ([`Parts::safe`], ADR-0033).
//!
//! The bars overlay the picture, so it never changes size (and the stream choice stays put)
//! when they fade.

use std::time::Duration;

use eframe::egui::{self, Align, Layout, Rect};

use camdeck_core::ids::DeviceId;

use super::audio::SpeakerButton;
use super::icons::{self, Icon};
use super::motion;
use super::record::RecordButton;
use super::theme::{self, color, radius, space, text};
use super::tile::{self, TileState};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};

mod exit_overlay;

/// Height of the top bar.
pub const TOP_H: f32 = 52.0;
/// Height of the bottom strip: a thumbnail and its padding.
pub const BOTTOM_H: f32 = THUMB_H + 2.0 * space::MD;
/// Filmstrip thumbnail size (16:9).
pub const THUMB_W: f32 = 128.0;
pub const THUMB_H: f32 = 72.0;
/// Side of a tool pill button (round).
pub const TOOL: f32 = 42.0;
/// Padding inside the tool pill.
pub const PILL_PAD: f32 = space::S6;
/// The bars hide after this long without pointer movement.
pub const HIDE_AFTER_SECS: f64 = 3.0;

/// What the fullscreen view remembers between frames.
#[derive(Debug, Default)]
pub struct FullscreenMemory {
    /// `ctx` time of the last pointer movement, press or key press.
    last_activity: f64,
    last_pos: Option<egui::Pos2>,
    /// The slot that was fullscreen last frame, to start the hide timer when it changes.
    open_slot: Option<usize>,
    /// The fullscreen tool bar's talk button is held on this camera this frame. `ui/mod.rs`
    /// takes it into the push-to-talk hold.
    pub mic: Option<DeviceId>,
    /// A key went down this frame. `ui/mod.rs` sets it before the shortcuts take their key
    /// events, so a key bound to an action still wakes the bars.
    pub key_activity: bool,
    /// The shown camera can pan and tilt: the corner gets a "PTZ controls" button. `grid.rs`
    /// sets it each frame; a camera with presets gets the button even when it is not set.
    pub ptz: bool,
}

impl FullscreenMemory {
    /// Notes the input of this frame at time `now`: a pointer that moved, a button or key that
    /// went down counts as activity.
    pub fn observe(&mut self, now: f64, pos: Option<egui::Pos2>, pressed: bool) {
        let moved = pos.is_some() && pos != self.last_pos;
        if moved || pressed {
            self.last_activity = now;
        }
        self.last_pos = pos;
    }

    /// Starts the hide timer afresh, for example when fullscreen opens.
    pub fn wake(&mut self, now: f64) {
        self.last_activity = now;
    }

    /// Follows which slot is fullscreen. Opening or switching shows the bars afresh, and the
    /// talk hold of the last frame is let go.
    pub fn track(&mut self, slot: Option<usize>, now: f64) {
        if slot != self.open_slot && slot.is_some() {
            self.wake(now);
        }
        self.open_slot = slot;
        self.mic = None;
    }

    /// Whether the bars show at `now`. `pinned`: the pointer is on a bar or the keyboard focus
    /// is in one, so they must stay.
    pub fn shown(&self, now: f64, pinned: bool) -> bool {
        chrome_shown(self.last_activity, now, pinned)
    }

    /// Seconds until the bars hide, for a repaint at that moment.
    pub fn hides_in(&self, now: f64) -> f64 {
        (self.last_activity + HIDE_AFTER_SECS - now).max(0.0)
    }

    /// When to repaint so the bars hide on time: once, at the hide deadline, while they show
    /// and are not pinned. `None` while pinned or already hidden; pointer and key events wake
    /// the app on their own, so nothing needs to tick then.
    pub fn repaint_in(&self, now: f64, pinned: bool) -> Option<f64> {
        let left = self.hides_in(now);
        (!pinned && left > 0.0).then_some(left)
    }
}

/// The bars show while the last activity is less than [`HIDE_AFTER_SECS`] old or they are
/// pinned.
pub fn chrome_shown(last_activity: f64, now: f64, pinned: bool) -> bool {
    pinned || now - last_activity < HIDE_AFTER_SECS
}

/// The parts of the fullscreen area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parts {
    /// The top bar, over the top of the picture.
    pub top: Rect,
    /// The picture: the whole area.
    pub tile: Rect,
    /// The bottom strip, over the bottom of the picture.
    pub bottom: Rect,
    /// The picture between the bars, where the tile's own controls (PTZ pad, presets, hover
    /// actions, badges) go so the bars never cover them.
    pub safe: Rect,
}

/// Lays the bars over `area`: the tile is all of it, the top bar and the bottom strip float on
/// its edges. On a window too short for both bars, they share at most half the height.
pub fn parts(area: Rect) -> Parts {
    let want = TOP_H + BOTTOM_H;
    let room = (area.height() * 0.5).min(want).max(0.0);
    let scale = if want > 0.0 { room / want } else { 0.0 };
    let (top_h, bottom_h) = (TOP_H * scale, BOTTOM_H * scale);
    let top = Rect::from_min_max(area.min, egui::pos2(area.max.x, area.min.y + top_h));
    let bottom = Rect::from_min_max(egui::pos2(area.min.x, area.max.y - bottom_h), area.max);
    let safe = Rect::from_min_max(
        egui::pos2(area.min.x, top.max.y),
        egui::pos2(area.max.x, bottom.min.y),
    );
    Parts {
        top,
        tile: area,
        bottom,
        safe,
    }
}

/// The scrim behind the top bar: the bar and as much again below it, as the mockup's
/// gradient runs past the bar's content.
pub fn top_scrim(p: &Parts) -> Rect {
    Rect::from_min_max(
        p.top.min,
        egui::pos2(
            p.top.max.x,
            (p.top.max.y + p.top.height() * 0.5).min(p.safe.center().y),
        ),
    )
}

/// The scrim behind the bottom strip, likewise reaching a little above it.
pub fn bottom_scrim(p: &Parts) -> Rect {
    Rect::from_min_max(
        egui::pos2(
            p.bottom.min.x,
            (p.bottom.min.y - p.bottom.height() * 0.5).max(p.safe.center().y),
        ),
        p.bottom.max,
    )
}

/// The tool pill for `n` tools in `strip`: centred in it, or at its left edge when the strip is
/// too narrow to centre it.
pub fn pill_rect(strip: Rect, n: usize) -> Rect {
    let n = n as f32;
    let gap = space::XS;
    let w = n * TOOL + (n - 1.0).max(0.0) * gap + RULE_W + 2.0 * PILL_PAD;
    let h = TOOL + 2.0 * PILL_PAD;
    let x = (strip.center().x - w / 2.0).max(strip.min.x);
    Rect::from_min_size(egui::pos2(x, strip.center().y - h / 2.0), egui::vec2(w, h))
}

/// Width of the line between the live tools and playback, with its margins.
const RULE_W: f32 = space::MD;

/// The fill of a tool while it is on: REC turns red, the others a light glass.
pub fn tool_on_fill(t: Tool) -> egui::Color32 {
    match t {
        Tool::Record => theme::dark().danger_fill,
        _ => color::FULLSCREEN_TOOL_ON,
    }
}

/// The filmstrip: the other filled slots of the page, in slot order, without hidden cameras.
pub fn others(
    slots: &[Option<DeviceId>],
    current: usize,
    hidden: impl Fn(&DeviceId) -> bool,
) -> Vec<(usize, DeviceId)> {
    slots
        .iter()
        .enumerate()
        .filter(|(slot, _)| *slot != current)
        .filter_map(|(slot, id)| id.clone().map(|id| (slot, id)))
        .filter(|(_, id)| !hidden(id))
        .collect()
}

/// `HH:MM:SS`, the top bar clock.
pub fn clock_text(h: u8, m: u8, s: u8) -> String {
    format!("{h:02}:{m:02}:{s:02}")
}

/// The local wall clock as `HH:MM:SS`.
fn clock_now() -> String {
    let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    clock_text(now.hour(), now.minute(), now.second())
}

/// One button of the fullscreen tool bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Snapshot,
    Record,
    Mic,
    Speaker,
    Playback,
    Schedule,
}

/// The tool bar's buttons, in order. Snapshot, record and playback are always there; talk only
/// when the camera can talk back, the speaker only when it has audio, and the preset schedule
/// only when it has presets. A line separates the live tools from playback and schedule.
pub fn tools(can_talk: bool, speaker: SpeakerButton, presets: bool) -> Vec<Tool> {
    let mut out = vec![Tool::Snapshot, Tool::Record];
    if can_talk {
        out.push(Tool::Mic);
    }
    if speaker != SpeakerButton::Hidden {
        out.push(Tool::Speaker);
    }
    out.push(Tool::Playback);
    if presets {
        out.push(Tool::Schedule);
    }
    out
}

/// What the top bar shows about the camera.
pub struct TopInfo<'a> {
    pub slot: usize,
    pub name: &'a str,
    pub state: TileState,
    pub resolution: Option<String>,
    pub recording: Option<Duration>,
}

/// What the tool bar needs to know about the camera.
pub struct ToolInfo<'a> {
    pub id: &'a DeviceId,
    pub can_talk: bool,
    pub speaker: SpeakerButton,
    pub presets: bool,
}

/// One filmstrip entry.
pub struct Thumb {
    pub slot: usize,
    pub id: DeviceId,
    pub name: String,
    pub tone: tile::Tone,
    pub texture: Option<(egui::TextureId, (u32, u32))>,
}

/// Draws the bars of the fullscreen view over `parts` and returns their messages. `opacity`
/// fades them; at 0 nothing is drawn, so nothing hidden takes a click or a Tab stop.
pub fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    parts: Parts,
    top: &TopInfo<'_>,
    tool: &ToolInfo<'_>,
    thumbs: &[Thumb],
    mem: &mut FullscreenMemory,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let ctx = ui.ctx().clone();
    let now = ctx.input(|i| i.time);
    let (pos, pressed) = ctx.input(|i| {
        (
            i.pointer.latest_pos(),
            i.pointer.any_pressed() || i.events.iter().any(is_key_down),
        )
    });
    let pressed = pressed || std::mem::take(&mut mem.key_activity);
    mem.observe(now, pos, pressed);
    let on_bar = pos.is_some_and(|p| parts.top.contains(p) || parts.bottom.contains(p));
    let focus_in_bar = ctx
        .memory(|m| m.focused())
        .and_then(|f| ctx.read_response(f))
        .is_some_and(|r| parts.top.intersects(r.rect) || parts.bottom.intersects(r.rect));
    let pinned = on_bar || focus_in_bar;
    let shown = mem.shown(now, pinned);
    let scope = ui.scope_id();
    let opacity = motion::animate_bool(&ctx, scope.with("camdeck.fullscreen.chrome"), shown);
    // The corner buttons outlast the bars and stay when motion is reduced.
    let reduced = motion::reduced(&ctx);
    let ptz = mem.ptz || tool.presets;
    let pill = exit_overlay::rect(parts.top, ptz);
    let corner_shown = exit_overlay::shown(mem.last_activity, now, pinned, reduced);
    let corner_opacity =
        motion::animate_bool(&ctx, scope.with("camdeck.fullscreen.corner"), corner_shown);
    // Repaint only for real deadlines: when the bars and the corner buttons are due to hide.
    // Pointer and key events wake the app on their own.
    for secs in [
        mem.repaint_in(now, pinned),
        exit_overlay::repaint_in(mem.last_activity, now, pinned, reduced),
    ]
    .into_iter()
    .flatten()
    {
        ctx.request_repaint_after(Duration::from_secs_f64(secs));
    }
    if opacity > 0.0 {
        // The clock and the REC timer change once a second, so the next repaint is at the next
        // whole second while the bars show.
        ctx.request_repaint_after(until_next_second(clock_subsec_nanos()));
        let fade = |c: egui::Color32| c.gamma_multiply(opacity);
        let painter = ui.painter();
        theme::paint_vertical_fade(
            painter,
            top_scrim(&parts),
            fade(color::FULLSCREEN_SCRIM_TOP),
            false,
        );
        theme::paint_vertical_fade(
            painter,
            bottom_scrim(&parts),
            fade(color::FULLSCREEN_SCRIM_BOTTOM),
            true,
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(parts.top), |ui| {
            ui.set_opacity(opacity);
            msgs.extend(top_bar(ui, parts.top, top, pill.width()));
        });
    }
    // Drawn while shown, not only once it has faded in, so the key press that wakes it can
    // already move the focus onto it.
    if corner_shown || corner_opacity > 0.0 {
        // The camera tile's click area, drawn by the grid with this same id (`grid.rs`).
        let tile_id = scope.with(("camdeck.tile", top.slot));
        msgs.extend(exit_overlay::show(
            ui,
            pill,
            top.slot,
            tile_id,
            ptz,
            corner_opacity,
        ));
    }
    if opacity > 0.0 {
        ui.scope_builder(egui::UiBuilder::new().max_rect(parts.bottom), |ui| {
            ui.set_opacity(opacity);
            let inner = parts.bottom.shrink2(egui::vec2(space::MD, space::MD));
            let tools_r = tool_bar(ui, state, inner, tool, &mut msgs, mem);
            let strip = Rect::from_min_max(
                egui::pos2(tools_r.max.x + space::LG, inner.min.y),
                inner.max,
            );
            msgs.extend(filmstrip(ui, strip, thumbs));
        });
    }
    msgs
}

/// How long until the wall clock shows the next second, given the nanoseconds into this one.
/// Never zero, so a repaint is never asked for "now".
fn until_next_second(subsec_nanos: u32) -> Duration {
    Duration::from_nanos(1_000_000_000 - u64::from(subsec_nanos.min(999_999_999)))
}

/// Nanoseconds into the current wall-clock second.
fn clock_subsec_nanos() -> u32 {
    time::OffsetDateTime::now_utc().nanosecond()
}

fn is_key_down(e: &egui::Event) -> bool {
    matches!(e, egui::Event::Key { pressed: true, .. })
}

/// The top bar: "Back to grid", the name and chips at the left; the clock at the right, with
/// `corner_w` left free after it for the corner buttons ([`exit_overlay`]).
fn top_bar(ui: &mut egui::Ui, rect: Rect, top: &TopInfo<'_>, corner_w: f32) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let inner = rect.shrink2(egui::vec2(space::MD, 0.0));
    let clock = clock_now();
    let clock_galley =
        ui.painter()
            .layout_no_wrap(clock, egui::FontId::monospace(text::MONO), color::TEXT);
    let right_w = clock_galley.size().x + space::MD + corner_w;
    let right = Rect::from_min_max(egui::pos2(inner.max.x - right_w, inner.min.y), inner.max);
    let left = Rect::from_min_max(inner.min, egui::pos2(right.min.x - space::MD, inner.max.y));
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(left)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = space::SM;
            let back = theme::icon_label_button(
                ui,
                Icon::ChevronLeft,
                i18n::t(Key::FsBack),
                None,
                theme::IconButtonTone::OnDark,
            );
            if back.clicked() {
                msgs.push(Msg::ToggleFullscreen(top.slot));
            }
            ui.add_space(space::SM);
            let chips = chip_list(top);
            let chips_w: f32 = chips
                .iter()
                .map(|c| chip_width(ui, &c.text) + space::SM)
                .sum();
            let name_w = (ui.available_width() - chips_w).max(48.0);
            let mut job = egui::text::LayoutJob::simple_singleline(
                top.name.to_owned(),
                theme::font(text::HEADING),
                color::TEXT,
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(name_w);
            let galley = ui.painter().layout_job(job);
            let elided = galley.elided;
            let (r, name_resp) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
            ui.painter().galley(r.min, galley, color::TEXT);
            // A cut name shows in full on hover (ui-dna §2.7).
            if elided {
                name_resp.on_hover_text(top.name);
            }
            for c in &chips {
                chip(ui, c);
            }
        },
    );
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(right)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = space::MD;
            let (r, _) = ui.allocate_exact_size(clock_galley.size(), egui::Sense::hover());
            ui.painter().galley(r.min, clock_galley, color::TEXT);
        },
    );
    msgs
}

/// A chip of the top bar.
#[derive(Clone, Debug, PartialEq)]
pub struct TopChip {
    pub text: String,
    pub fg: egui::Color32,
    pub bg: egui::Color32,
    /// A status dot before the text.
    pub dot: Option<egui::Color32>,
}

/// The chips after the name: the state with its dot, the resolution when a picture shows, and
/// REC with its timer while recording. Each says it in words; colour only supports it.
pub fn chip_list(top: &TopInfo<'_>) -> Vec<TopChip> {
    let mut out = vec![TopChip {
        text: top.state.label().to_owned(),
        fg: color::TEXT,
        bg: color::SCRIM,
        dot: Some(top.state.tone().color()),
    }];
    if let Some(res) = &top.resolution {
        out.push(TopChip {
            text: res.clone(),
            fg: color::TEXT,
            bg: color::SCRIM,
            dot: None,
        });
    }
    if let Some(elapsed) = top.recording {
        let dark = theme::dark();
        out.push(TopChip {
            text: i18n::rec_badge(elapsed),
            fg: dark.on_danger,
            bg: dark.danger_fill,
            dot: Some(dark.on_danger),
        });
    }
    out
}

const CHIP_H: f32 = 24.0;
const CHIP_PAD: f32 = space::S10;
const CHIP_DOT: f32 = space::S6;

fn chip_width(ui: &egui::Ui, label: &str) -> f32 {
    let g = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::font(text::CAPTION), color::TEXT);
    g.size().x + 2.0 * CHIP_PAD + CHIP_DOT + space::XS
}

fn chip(ui: &mut egui::Ui, c: &TopChip) {
    let galley = ui
        .painter()
        .layout_no_wrap(c.text.clone(), theme::font(text::CAPTION), c.fg);
    let dot_w = if c.dot.is_some() {
        CHIP_DOT + space::XS
    } else {
        0.0
    };
    let size = egui::vec2(galley.size().x + 2.0 * CHIP_PAD + dot_w, CHIP_H);
    let (r, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, egui::CornerRadius::same(radius::PILL), c.bg);
    let mut x = r.min.x + CHIP_PAD;
    if let Some(dot) = c.dot {
        p.circle_filled(
            egui::pos2(x + CHIP_DOT / 2.0, r.center().y),
            CHIP_DOT / 2.0,
            dot,
        );
        x += dot_w;
    }
    p.galley(
        egui::pos2(x, r.center().y - galley.size().y / 2.0),
        galley,
        c.fg,
    );
}

/// The tool pill in the middle of the bottom strip: round buttons, REC red while recording.
/// Each says what it does in its tooltip and accessible name. Returns the pill's rect.
fn tool_bar(
    ui: &mut egui::Ui,
    state: &AppState,
    area: Rect,
    info: &ToolInfo<'_>,
    msgs: &mut Vec<Msg>,
    mem: &mut FullscreenMemory,
) -> Rect {
    let set = tools(info.can_talk, info.speaker, info.presets);
    let gap = space::XS;
    let bar = pill_rect(area, set.len());
    ui.painter().rect_filled(
        bar,
        egui::CornerRadius::same(radius::PILL),
        color::FULLSCREEN_GLASS,
    );
    let round = |ui: &mut egui::Ui, t: Tool, icon: Icon, tip: &str, enabled: bool, on: bool| {
        icons::round_on_dark(ui, icon, tip, enabled, on, tool_on_fill(t), TOOL)
    };
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(bar.shrink(PILL_PAD))
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let id = info.id;
            for t in set {
                if t == Tool::Playback {
                    let (r, _) = ui
                        .allocate_exact_size(egui::vec2(RULE_W - gap, TOOL), egui::Sense::hover());
                    ui.painter().vline(
                        r.center().x,
                        (r.top() + 8.0)..=(r.bottom() - 8.0),
                        egui::Stroke::new(1.0, color::FULLSCREEN_RULE),
                    );
                }
                match t {
                    Tool::Snapshot => {
                        let enabled = super::snapshot::snapshot_enabled(state.tiles.get(id));
                        let tip = if enabled {
                            i18n::snapshot()
                        } else {
                            i18n::snapshot_needs_live()
                        };
                        if round(ui, t, Icon::Camera, tip, enabled, false).clicked() {
                            msgs.push(Msg::Snapshot(id.clone()));
                        }
                    }
                    Tool::Record => {
                        let (tip, enabled, on) = match super::record::record_button(state, id) {
                            RecordButton::Stop => (i18n::record_stop(), true, true),
                            RecordButton::Start => (i18n::record(), true, false),
                            RecordButton::Disabled => (i18n::record_needs_live(), false, false),
                        };
                        if round(ui, t, Icon::Record, tip, enabled, on).clicked() {
                            msgs.push(Msg::ToggleRecord(id.clone()));
                        }
                    }
                    Tool::Mic => {
                        let on = state.talk.is_on(id);
                        let held = round(ui, t, Icon::Mic, i18n::talk_hold(), true, on)
                            .is_pointer_button_down_on();
                        if held {
                            mem.mic = Some(id.clone());
                        }
                    }
                    Tool::Speaker => {
                        let (icon, tip, on) = match info.speaker {
                            SpeakerButton::Mute => (Icon::Speaker, i18n::audio_mute(), true),
                            SpeakerButton::Failed => (Icon::Warning, i18n::audio_failed(), true),
                            _ => (Icon::SpeakerMuted, i18n::audio_unmute(), false),
                        };
                        if round(ui, t, icon, tip, true, on).clicked() {
                            msgs.push(Msg::ToggleAudio(id.clone()));
                        }
                    }
                    Tool::Playback => {
                        let tip = i18n::playback();
                        if round(ui, t, Icon::Playback, tip, true, false).clicked() {
                            let (day, day_start_unix) = super::playback::today_local();
                            msgs.push(Msg::OpenPlayback {
                                device: id.clone(),
                                day,
                                day_start_unix,
                            });
                        }
                    }
                    Tool::Schedule => {
                        let tip = i18n::t(Key::FsSchedule);
                        if round(ui, t, Icon::Calendar, tip, true, false).clicked() {
                            msgs.push(Msg::OpenPresetSchedule(id.clone()));
                        }
                    }
                }
            }
        },
    );
    bar
}

/// The filmstrip of the page's other cameras: a thumbnail of the last picture, a status dot and
/// the name. A click opens that camera fullscreen. It scrolls sideways when it does not fit.
fn filmstrip(ui: &mut egui::Ui, area: Rect, thumbs: &[Thumb]) -> Vec<Msg> {
    let mut msgs = Vec::new();
    if thumbs.is_empty() || area.width() < THUMB_W {
        return msgs;
    }
    // Right-align the strip by hand: a right-to-left layout around the scroll area centres
    // the row on a short line and pushes the thumbnails below the window edge.
    let n = thumbs.len() as f32;
    let content_w = n * THUMB_W + (n - 1.0) * space::SM;
    let w = content_w.min(area.width());
    let top = area.center().y - THUMB_H / 2.0;
    let strip = Rect::from_min_size(egui::pos2(area.max.x - w, top), egui::vec2(w, THUMB_H));
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(strip)
            .layout(Layout::left_to_right(Align::Min)),
        |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("camdeck.fullscreen.filmstrip")
                .max_width(w)
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = space::SM;
                        for t in thumbs {
                            if thumb(ui, t).clicked() {
                                msgs.push(Msg::ToggleFullscreen(t.slot));
                            }
                        }
                    });
                });
        },
    );
    msgs
}

fn thumb(ui: &mut egui::Ui, t: &Thumb) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(THUMB_W, THUMB_H), egui::Sense::click());
    let a11y = format!("{}: {}", i18n::t(Key::FsOthers), t.name);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, a11y.clone()));
    if !ui.is_rect_visible(r) {
        return resp;
    }
    let p = ui.painter();
    let rr = egui::CornerRadius::same(radius::CONTROL);
    p.rect_filled(r, rr, color::BG_TILE);
    match t.texture.filter(|(_, (w, h))| *w > 1 && *h > 1) {
        Some((tex, (w, h))) => {
            let fitted = super::zoom::fit(r, w, h);
            p.add(
                egui::epaint::RectShape::filled(fitted, rr, color::IMAGE_TINT).with_texture(
                    tex,
                    Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                ),
            );
        }
        None => icons::paint(
            p,
            Rect::from_center_size(r.center() - egui::vec2(0.0, 6.0), egui::vec2(20.0, 20.0)),
            Icon::Video,
            color::TEXT_FAINT,
        ),
    }
    // Name bar along the bottom edge.
    let bar = Rect::from_min_max(egui::pos2(r.min.x, r.max.y - 22.0), r.max);
    p.rect_filled(
        bar,
        egui::CornerRadius {
            nw: 0,
            ne: 0,
            sw: radius::CONTROL,
            se: radius::CONTROL,
        },
        color::SCRIM,
    );
    let dot = egui::pos2(bar.min.x + space::SM + 3.0, bar.center().y);
    p.circle_filled(dot, 3.5, t.tone.color());
    let name_x = dot.x + 3.5 + space::XS + 2.0;
    let mut job = egui::text::LayoutJob::simple_singleline(
        t.name.clone(),
        theme::font(text::CAPTION),
        color::TEXT,
    );
    job.wrap =
        egui::text::TextWrapping::truncate_at_width((bar.max.x - space::SM - name_x).max(0.0));
    let g = p.layout_job(job);
    p.galley(
        egui::pos2(name_x, bar.center().y - g.size().y / 2.0),
        g,
        color::TEXT,
    );
    let stroke = if resp.hovered() {
        color::TEXT
    } else {
        color::BORDER
    };
    p.rect_stroke(
        r,
        rr,
        egui::Stroke::new(1.0, stroke),
        egui::StrokeKind::Inside,
    );
    resp.clone().on_hover_text(&t.name);
    theme::paint_focus_ring(ui, &resp, radius::CONTROL);
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(n: usize) -> DeviceId {
        DeviceId::lan(&format!("cam-{n}"))
    }

    #[test]
    fn the_bars_fade_over_the_one_ui_dna_motion_of_0_12_seconds() {
        assert_eq!(motion::FADE, 0.12);
    }

    #[test]
    fn the_chip_padding_and_dot_sit_on_the_spacing_scale() {
        let scale = [
            space::XXS,
            space::XS,
            space::S6,
            space::SM,
            space::S10,
            space::MD,
            space::S14,
            space::LG,
            space::S20,
            space::XL,
        ];
        assert!(scale.contains(&CHIP_PAD), "CHIP_PAD {CHIP_PAD}");
        assert!(scale.contains(&CHIP_DOT), "CHIP_DOT {CHIP_DOT}");
    }

    #[test]
    fn a_truncated_camera_name_shows_in_full_in_its_tooltip() {
        let long = "Front garden camera with the very long name that cannot fit";
        let info = TopInfo {
            slot: 0,
            name: long,
            state: TileState::Live,
            resolution: None,
            recording: None,
        };
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(420.0, TOP_H));
        let run = |ctx: &egui::Context, time: f64, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 200.0),
                )),
                time: Some(time),
                events,
                ..egui::RawInput::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                top_bar(ui, rect, &info, exit_overlay::rect(rect, false).width());
            });
            out.textures_delta.clear();
            out
        };
        // How many times the full name is painted: the elided label, plus the tooltip.
        let painted = |out: &egui::FullOutput| {
            let mut n = 0;
            for s in &out.shapes {
                visit_text(&s.shape, &mut |t| n += usize::from(t == long));
            }
            n
        };
        for i in 0..3 {
            run(&ctx, f64::from(i) * 0.1, vec![]);
        }
        let plain = painted(&run(&ctx, 0.3, vec![]));
        assert_eq!(plain, 1, "the name is painted once, elided, without hover");
        // The name starts right after the back button; rest the pointer on it until the tooltip
        // delay has passed.
        let pos = egui::pos2(150.0, TOP_H / 2.0);
        let mut best = plain;
        run(&ctx, 0.4, vec![egui::Event::PointerMoved(pos)]);
        for n in 1..=10 {
            best = best.max(painted(&run(&ctx, 0.4 + 0.2 * f64::from(n), vec![])));
        }
        assert!(best >= 2, "hovering the elided name shows it in full");
    }

    fn visit_text(shape: &egui::Shape, f: &mut impl FnMut(&str)) {
        match shape {
            egui::Shape::Text(t) => f(t.galley.text()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| visit_text(s, f)),
            _ => {}
        }
    }

    #[test]
    fn bars_hide_three_seconds_after_the_last_movement() {
        let mut m = FullscreenMemory::default();
        m.observe(10.0, Some(egui::pos2(5.0, 5.0)), false);
        assert!(m.shown(12.9, false));
        assert!(!m.shown(13.0, false), "hidden at 3 s");
        assert!(m.shown(20.0, true), "a pinned bar stays");
        // The same position is not movement.
        m.observe(14.0, Some(egui::pos2(5.0, 5.0)), false);
        assert!(!m.shown(14.0, false));
        // Movement, a click or a key brings the bars back.
        m.observe(15.0, Some(egui::pos2(6.0, 5.0)), false);
        assert!(m.shown(15.0, false));
        m.observe(30.0, Some(egui::pos2(6.0, 5.0)), true);
        assert!(m.shown(32.0, false));
        assert!((m.hides_in(32.0) - 1.0).abs() < 1e-9);
        m.wake(100.0);
        assert!(m.shown(102.0, false));
    }

    #[test]
    fn a_repaint_is_asked_for_only_at_the_hide_deadline_and_never_while_pinned() {
        let mut m = FullscreenMemory::default();
        m.wake(10.0);
        let left = m
            .repaint_in(11.0, false)
            .expect("one repaint to hide the bars");
        assert!((left - 2.0).abs() < 1e-9, "{left}");
        assert_eq!(m.repaint_in(11.0, true), None, "pinned bars do not change");
        assert_eq!(m.repaint_in(20.0, true), None, "not even past the deadline");
        assert_eq!(m.repaint_in(13.0, false), None, "already hidden");
    }

    #[test]
    fn opening_or_switching_shows_the_bars_and_drops_the_talk_hold() {
        let mut m = FullscreenMemory::default();
        m.track(Some(2), 50.0);
        assert!(m.shown(52.0, false), "shown on open");
        assert!(!m.shown(53.5, false));
        m.mic = Some(dev(2));
        m.track(Some(2), 60.0);
        assert!(m.mic.is_none(), "the hold is per frame");
        assert!(!m.shown(60.0, false), "the same slot does not wake");
        m.track(Some(3), 70.0);
        assert!(m.shown(71.0, false), "switching wakes");
        m.track(None, 80.0);
        m.track(Some(3), 90.0);
        assert!(m.shown(91.0, false), "reopening wakes");
    }

    #[test]
    fn the_bars_float_over_a_full_bleed_picture() {
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1200.0, 700.0));
        let p = parts(area);
        assert_eq!(p.tile, area, "the picture fills the window");
        assert_eq!(p.top.height(), TOP_H);
        assert_eq!(p.bottom.height(), BOTTOM_H);
        assert_eq!(p.top.min, area.min);
        assert_eq!(p.bottom.max, area.max);
        assert!(p.tile.contains_rect(p.top) && p.tile.contains_rect(p.bottom));
        // The tile's own controls go between the bars.
        assert_eq!(p.safe.min.y, TOP_H);
        assert_eq!(p.safe.max.y, 700.0 - BOTTOM_H);
        assert_eq!(p.safe.width(), 1200.0);
        // A short window: the bars share at most half its height.
        let short = parts(Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(800.0, 200.0),
        ));
        assert_eq!(short.tile.height(), 200.0);
        assert!((short.safe.height() - 100.0).abs() < 1e-3);
        assert!(short.top.height() > 0.0 && short.bottom.height() > 0.0);
    }

    #[test]
    fn the_scrims_cover_their_bar_and_reach_a_little_onto_the_picture() {
        let p = parts(Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1280.0, 720.0),
        ));
        let (t, b) = (top_scrim(&p), bottom_scrim(&p));
        assert!(t.contains_rect(p.top) && t.max.y > p.top.max.y);
        assert!(b.contains_rect(p.bottom) && b.min.y < p.bottom.min.y);
        assert!(t.max.y < b.min.y, "the middle of the picture stays clear");
    }

    #[test]
    fn the_tool_pill_is_centred_in_the_strip_or_kept_at_its_left_edge() {
        let strip = Rect::from_min_max(egui::pos2(12.0, 636.0), egui::pos2(1268.0, 708.0));
        let pill = pill_rect(strip, 6);
        assert!(
            (pill.center().x - strip.center().x).abs() < 1e-3,
            "{pill:?}"
        );
        assert!((pill.center().y - strip.center().y).abs() < 1e-3);
        assert_eq!(pill.height(), TOOL + 2.0 * PILL_PAD);
        let want_w = 6.0 * TOOL + 5.0 * space::XS + RULE_W + 2.0 * PILL_PAD;
        assert!((pill.width() - want_w).abs() < 1e-3);
        let narrow = Rect::from_min_max(egui::pos2(12.0, 0.0), egui::pos2(200.0, 72.0));
        assert_eq!(
            pill_rect(narrow, 6).min.x,
            12.0,
            "never off the strip's left edge"
        );
    }

    #[test]
    fn rec_turns_red_while_recording_and_the_other_tools_a_light_glass() {
        assert_eq!(tool_on_fill(Tool::Record), theme::dark().danger_fill);
        for t in [
            Tool::Snapshot,
            Tool::Mic,
            Tool::Speaker,
            Tool::Playback,
            Tool::Schedule,
        ] {
            assert_eq!(tool_on_fill(t), color::FULLSCREEN_TOOL_ON, "{t:?}");
        }
    }

    #[test]
    fn rec_tool_fill_meets_wcag_aa_contrast() {
        let dark = theme::dark();
        let fill = tool_on_fill(Tool::Record);
        assert_eq!(fill, dark.danger_fill);
        let on_danger_ratio = theme::contrast(dark.on_danger, fill);
        assert!(
            on_danger_ratio >= 4.5,
            "on_danger on REC fill contrast {on_danger_ratio:.2} < 4.5"
        );
        let text_ratio = theme::contrast(dark.text, fill);
        assert!(
            text_ratio >= 4.5,
            "dark text on REC fill contrast {text_ratio:.2} < 4.5"
        );
    }

    #[test]
    fn the_rendered_tool_pill_is_centred_under_the_picture() {
        let a = dev(0);
        let state = super::super::shell::tests::state_with(&[(&a, "Gate")], false);
        let (_, nodes) = render_nodes(&state, &a, None, &[]);
        let bounds = |want: &str| {
            nodes
                .iter()
                .find(|(l, _)| l == want)
                .and_then(|(_, r)| *r)
                .unwrap_or_else(|| panic!("{want} has bounds"))
        };
        let first = bounds(i18n::snapshot_needs_live());
        let last = bounds(i18n::t(Key::FsSchedule));
        assert_eq!(first.width(), TOOL);
        let mid = (first.min.x + last.max.x) / 2.0;
        assert!((mid - 640.0).abs() < 1.0, "pill middle {mid}");
        let p = parts(Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1280.0, 720.0),
        ));
        assert!(p.bottom.contains_rect(first) && p.bottom.contains_rect(last));
    }

    #[test]
    fn filmstrip_lists_the_other_filled_slots_in_order() {
        let slots = vec![Some(dev(0)), None, Some(dev(2)), Some(dev(3))];
        assert_eq!(others(&slots, 2, |_| false), vec![(0, dev(0)), (3, dev(3))]);
        assert_eq!(others(&slots, 0, |id| *id == dev(3)), vec![(2, dev(2))]);
        assert!(others(&[Some(dev(0))], 0, |_| false).is_empty());
    }

    #[test]
    fn tools_follow_what_the_camera_can_do() {
        assert_eq!(
            tools(false, SpeakerButton::Hidden, false),
            vec![Tool::Snapshot, Tool::Record, Tool::Playback]
        );
        assert_eq!(
            tools(true, SpeakerButton::Unmute, true),
            vec![
                Tool::Snapshot,
                Tool::Record,
                Tool::Mic,
                Tool::Speaker,
                Tool::Playback,
                Tool::Schedule
            ]
        );
    }

    #[test]
    fn clock_pads_to_two_digits() {
        assert_eq!(clock_text(7, 5, 9), "07:05:09");
        assert_eq!(clock_text(23, 59, 0), "23:59:00");
    }

    #[test]
    fn top_bar_clock_uses_monospace_mono_size() {
        fn visit_galleys(shape: &egui::Shape, f: &mut impl FnMut(&egui::Galley)) {
            match shape {
                egui::Shape::Text(t) => f(&t.galley),
                egui::Shape::Vec(v) => v.iter().for_each(|s| visit_galleys(s, f)),
                _ => {}
            }
        }
        fn is_clock(s: &str) -> bool {
            let b = s.as_bytes();
            b.len() == 8
                && b[2] == b':'
                && b[5] == b':'
                && [0, 1, 3, 4, 6, 7].iter().all(|&i| b[i].is_ascii_digit())
        }
        let info = TopInfo {
            slot: 0,
            name: "Gate",
            state: TileState::Live,
            resolution: None,
            recording: None,
        };
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, TOP_H));
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 200.0),
            )),
            ..egui::RawInput::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            top_bar(ui, rect, &info, exit_overlay::rect(rect, false).width());
        });
        out.textures_delta.clear();
        let mut clock_font = None;
        for s in &out.shapes {
            visit_galleys(&s.shape, &mut |g| {
                if is_clock(g.text()) {
                    clock_font = g.job.sections.first().map(|sec| sec.format.font_id.clone());
                }
            });
        }
        assert_eq!(
            clock_font,
            Some(egui::FontId::monospace(text::MONO)),
            "fullscreen top bar clock must use FontId::monospace(text::MONO) (12.0)"
        );
    }

    #[test]
    fn rec_chip_uses_danger_fill_and_meets_wcag_aa_contrast() {
        let dark = theme::dark();
        let top = TopInfo {
            slot: 0,
            name: "Gate",
            state: TileState::Live,
            resolution: Some("1080p".into()),
            recording: Some(Duration::from_secs(75)),
        };
        let chips = chip_list(&top);
        let rec = chips
            .iter()
            .find(|c| c.text.starts_with(i18n::t(Key::RecBadge)))
            .expect("REC chip present while recording");
        assert_eq!(rec.fg, dark.on_danger);
        assert_eq!(rec.bg, dark.danger_fill);
        let ratio = theme::contrast(rec.fg, rec.bg);
        assert!(
            ratio >= 4.5,
            "REC chip contrast {ratio:.2} must meet WCAG AA (>= 4.5)"
        );
    }

    #[test]
    fn chips_say_state_resolution_and_rec_in_words() {
        let top = TopInfo {
            slot: 0,
            name: "Gate",
            state: TileState::Live,
            resolution: Some("1080p".into()),
            recording: Some(Duration::from_secs(75)),
        };
        let chips = chip_list(&top);
        assert_eq!(chips.len(), 3);
        assert_eq!(chips[0].text, TileState::Live.label());
        assert!(chips[0].dot.is_some(), "the state has a dot and a word");
        assert_eq!(chips[1].text, "1080p");
        assert!(chips[2].text.starts_with(i18n::t(Key::RecBadge)));
        assert!(
            chips[2].dot.is_some(),
            "REC has its dot as well as its word"
        );
        let bare = TopInfo {
            resolution: None,
            recording: None,
            ..top
        };
        assert_eq!(chip_list(&bare).len(), 1);
    }

    /// Renders the bars once with the given state and returns the messages and the a11y labels.
    fn render(
        state: &AppState,
        id: &DeviceId,
        click: Option<egui::Pos2>,
        thumbs: &[Thumb],
    ) -> (Vec<Msg>, Vec<String>) {
        let (msgs, nodes) = render_nodes(state, id, click, thumbs);
        (msgs, nodes.into_iter().map(|(l, _)| l).collect())
    }

    /// Like [`render`], with each labelled node's bounds.
    fn render_nodes(
        state: &AppState,
        id: &DeviceId,
        click: Option<egui::Pos2>,
        thumbs: &[Thumb],
    ) -> (Vec<Msg>, Vec<(String, Option<Rect>)>) {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 720.0));
        let p = parts(area);
        let mut mem = FullscreenMemory::default();
        let mut msgs = Vec::new();
        let mut labels = Vec::new();
        let frames: Vec<Vec<egui::Event>> = match click {
            Some(pos) => vec![
                vec![egui::Event::PointerMoved(pos)],
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                }],
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            ],
            None => vec![vec![egui::Event::PointerMoved(egui::pos2(600.0, 300.0))]],
        };
        for events in frames {
            let input = egui::RawInput {
                screen_rect: Some(area),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let top = TopInfo {
                    slot: 1,
                    name: "Gate",
                    state: TileState::Live,
                    resolution: Some("1080p".into()),
                    recording: None,
                };
                let tool = ToolInfo {
                    id,
                    can_talk: false,
                    speaker: SpeakerButton::Hidden,
                    presets: true,
                };
                msgs.extend(show(ui, state, p, &top, &tool, thumbs, &mut mem));
            });
            out.textures_delta.clear();
            labels = out
                .platform_output
                .accesskit_update
                .map(|u| {
                    u.nodes
                        .iter()
                        .filter_map(|(_, n)| {
                            let b = n.bounds().map(|b| {
                                Rect::from_min_max(
                                    egui::pos2(b.x0 as f32, b.y0 as f32),
                                    egui::pos2(b.x1 as f32, b.y1 as f32),
                                )
                            });
                            n.label().map(|l| (l.to_owned(), b))
                        })
                        .collect()
                })
                .unwrap_or_default();
        }
        (msgs, labels)
    }

    #[test]
    fn bars_offer_back_exit_tools_and_the_filmstrip() {
        let (a, b) = (dev(0), dev(1));
        let state = super::super::shell::tests::state_with(&[(&a, "Gate"), (&b, "Shed")], false);
        let thumbs = vec![Thumb {
            slot: 0,
            id: b.clone(),
            name: "Shed".into(),
            tone: tile::Tone::Offline,
            texture: None,
        }];
        let (_, labels) = render(&state, &a, None, &thumbs);
        for want in [
            i18n::t(Key::FsBack),
            i18n::t(Key::FsExit),
            i18n::playback(),
            i18n::t(Key::FsSchedule),
        ] {
            assert!(labels.iter().any(|l| l == want), "{want} in {labels:?}");
        }
        let film = format!("{}: Shed", i18n::t(Key::FsOthers));
        assert!(labels.contains(&film), "{labels:?}");
    }

    #[test]
    fn filmstrip_thumbnails_sit_inside_the_bottom_strip() {
        let (a, b) = (dev(0), dev(1));
        let state = super::super::shell::tests::state_with(&[(&a, "Gate"), (&b, "Shed")], false);
        let thumbs = vec![Thumb {
            slot: 0,
            id: b.clone(),
            name: "Shed".into(),
            tone: tile::Tone::Offline,
            texture: None,
        }];
        let (_, nodes) = render_nodes(&state, &a, None, &thumbs);
        let film = format!("{}: Shed", i18n::t(Key::FsOthers));
        let r = nodes
            .iter()
            .find(|(l, _)| *l == film)
            .and_then(|(_, r)| *r)
            .expect("the thumbnail has bounds");
        let bottom = parts(Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1280.0, 720.0),
        ))
        .bottom;
        assert!(
            bottom.contains_rect(r),
            "thumbnail {r:?} must fit the strip {bottom:?}"
        );
        assert!(
            (r.center().y - bottom.center().y).abs() < 1.0,
            "centred like the tool bar: {r:?} in {bottom:?}"
        );
    }

    #[test]
    fn a_key_the_shortcuts_took_still_wakes_the_bars() {
        let a = dev(0);
        let state = super::super::shell::tests::state_with(&[(&a, "Gate")], false);
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 720.0));
        let p = parts(area);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut mem = FullscreenMemory::default();
        let frame = |time: f64, mem: &mut FullscreenMemory| {
            let input = egui::RawInput {
                screen_rect: Some(area),
                time: Some(time),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let top = TopInfo {
                    slot: 0,
                    name: "Gate",
                    state: TileState::Live,
                    resolution: None,
                    recording: None,
                };
                let tool = ToolInfo {
                    id: &a,
                    can_talk: false,
                    speaker: SpeakerButton::Hidden,
                    presets: false,
                };
                let _ = show(ui, &state, p, &top, &tool, &[], mem);
            });
            out.textures_delta.clear();
        };
        frame(0.0, &mut mem);
        assert!(!mem.shown(10.0, false), "idle for a while: hidden");
        // The key event itself was removed from the input; only the flag is left.
        mem.key_activity = true;
        frame(10.0, &mut mem);
        assert!(mem.shown(10.5, false), "the key press woke the bars");
        assert!(!mem.key_activity, "the flag is used once");
        frame(10.1, &mut mem);
        assert!(!mem.shown(14.0, false), "and they hide again");
    }

    #[test]
    fn the_clock_tick_waits_for_the_next_wall_clock_second() {
        assert_eq!(until_next_second(0), Duration::from_secs(1));
        assert_eq!(until_next_second(250_000_000), Duration::from_millis(750));
        let late = until_next_second(u32::MAX);
        assert!(
            late > Duration::ZERO && late <= Duration::from_secs(1),
            "{late:?}"
        );
        assert!(clock_subsec_nanos() < 1_000_000_000);
    }

    #[test]
    fn a_bar_pinned_past_the_deadline_ticks_only_for_the_clock_second() {
        let a = dev(0);
        let state = super::super::shell::tests::state_with(&[(&a, "Gate")], false);
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 720.0));
        let p = parts(area);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut mem = FullscreenMemory::default();
        let on_bar = egui::pos2(p.top.center().x, p.top.center().y);
        let mut delay = Duration::ZERO;
        // The pointer rests on the top bar long past the hide deadline.
        for (time, events) in [
            (0.0, vec![egui::Event::PointerMoved(on_bar)]),
            (10.0, Vec::new()),
            (10.1, Vec::new()),
        ] {
            let input = egui::RawInput {
                screen_rect: Some(area),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let top = TopInfo {
                    slot: 0,
                    name: "Gate",
                    state: TileState::Live,
                    resolution: None,
                    recording: None,
                };
                let tool = ToolInfo {
                    id: &a,
                    can_talk: false,
                    speaker: SpeakerButton::Hidden,
                    presets: false,
                };
                let _ = show(ui, &state, p, &top, &tool, &[], &mut mem);
            });
            out.textures_delta.clear();
            delay = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        }
        assert!(
            delay > Duration::ZERO && delay <= Duration::from_secs(1),
            "only the clock's once-a-second tick, no fast loop: {delay:?}"
        );
    }

    #[test]
    fn clicking_a_filmstrip_thumbnail_shows_that_camera() {
        let (a, b) = (dev(0), dev(1));
        let mut state =
            super::super::shell::tests::state_with(&[(&a, "Gate"), (&b, "Shed")], false);
        crate::state::update(&mut state, Msg::ToggleFullscreen(1));
        assert_eq!(state.fullscreen, Some(1));
        let thumbs = vec![Thumb {
            slot: 0,
            id: a.clone(),
            name: "Gate".into(),
            tone: tile::Tone::Offline,
            texture: None,
        }];
        let (_, nodes) = render_nodes(&state, &b, None, &thumbs);
        let film = format!("{}: Gate", i18n::t(Key::FsOthers));
        let at = nodes
            .iter()
            .find(|(l, _)| *l == film)
            .and_then(|(_, r)| *r)
            .expect("the thumbnail has bounds")
            .center();
        let (msgs, _) = render(&state, &b, Some(at), &thumbs);
        let mut switched = false;
        for m in msgs {
            if matches!(m, Msg::ToggleFullscreen(0)) {
                switched = true;
                crate::state::update(&mut state, m);
            }
        }
        assert!(switched, "the click asks for slot 0");
        assert_eq!(state.fullscreen, Some(0), "Gate is now the shown camera");
    }

    #[test]
    fn back_button_leaves_fullscreen() {
        let a = dev(0);
        let state = super::super::shell::tests::state_with(&[(&a, "Gate")], false);
        let p = parts(Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1280.0, 720.0),
        ));
        // The back button is the first thing in the top bar.
        let at = egui::pos2(p.top.min.x + space::MD + 20.0, p.top.center().y);
        let (msgs, _) = render(&state, &a, Some(at), &[]);
        assert!(
            msgs.iter().any(|m| matches!(m, Msg::ToggleFullscreen(1))),
            "{msgs:?}"
        );
    }
}
