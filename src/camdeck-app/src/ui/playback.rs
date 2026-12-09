//! Recorded-video playback view.
//!
//! Replaces the live grid in the central panel while active: the Hearth header (back,
//! camera, date picker, recording source; see [`playback_header`]), centre video viewport
//! with state overlays, and a 24-hour clickable timeline at the bottom: recorded stretches, the day's alarms as markers, and jump-to-event chips.

use eframe::egui::{self, Align, Align2, Color32, Layout, Pos2, Rect, RichText, Sense, Stroke};
use time::{
    Date, Duration as TimeDuration, Month, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset,
};

use camdeck_core::caps::{EventKind, PlaybackCaps};
use camdeck_core::frame::TileSize;
use camdeck_core::ids::DeviceId;

use super::TileSource;
use super::grid::physical_size;
use super::icons::{self, Icon};
use super::playback_header::{self, HeaderAction, HeaderInput};
use super::theme::{self, color, radius, size, space, text};
use super::tile::{self, TileAction};
use crate::gl_upload::TileTextures;
use crate::i18n;
use crate::state::{AlarmView, AppState, Msg, PlaybackState, PlaybackStatus};

mod zoom;

const TOP_BAR_H: f32 = playback_header::HEADER_H;
/// The 24-hour strip: hour labels inside along its bottom edge, recordings as a band in the
/// middle, alarms as tall markers (Hearth `.tl`).
const TRACK_H: f32 = 56.0;
/// Height of the hour tick and its label at the bottom of the strip.
const TICK_H: f32 = 14.0;
/// The recorded band: `BAND_H` points tall, `BAND_TOP` below the strip's top edge.
const BAND_TOP: f32 = 20.0;
const BAND_H: f32 = 16.0;
/// An alarm marker: `MARKER_W` x `MARKER_H` points, `MARKER_TOP` below the top edge.
const MARKER_TOP: f32 = 8.0;
const MARKER_W: f32 = 4.0;
const MARKER_H: f32 = 40.0;
/// The playhead's grip on top of the strip.
const HANDLE_W: f32 = 12.0;
const HANDLE_H: f32 = 8.0;
const CHIP_H: f32 = size::BUTTON_H_SM;
/// Below this width the playback bars swap their text buttons and legend for icons
/// with tooltips.
const COMPACT_W: f32 = 720.0;
const DAY_SECS: i64 = 86_400;
/// Snap clicks within 5 minutes of a segment to that segment.
const SNAP_SECS: i64 = 300;
/// Minimum visual width of a segment bar on the 24-hour track, in points.
const MIN_BAR_W: f32 = 3.0;
/// Seconds the back and forward buttons (and the arrow keys) skip.
pub const SKIP_SECS: i64 = 10;
/// Height of the play bar above the strip (Hearth `.pctl`); also the round pause button.
const PLAYBAR_H: f32 = 40.0;
/// Below this width the play bar shows the selection actions as icons.
const PLAYBAR_WIDE_W: f32 = 1000.0;
/// A drag that starts this close to an edge of the selection moves that edge.
const HANDLE_GRAB: f32 = 6.0;
/// The selection's edge grips.
const GRIP_W: f32 = 6.0;
const GRIP_H: f32 = 24.0;
/// The shortest selection kept, in seconds.
const MIN_SELECTION_SECS: i64 = 1;

#[derive(Default)]
pub struct PlaybackUiState {
    textures: TileTextures,
    last_target: Option<TileSize>,
    /// The device and whether a range plays; the picture is dropped when it changes.
    last_key: Option<(DeviceId, bool)>,
    /// The playing range the viewport size was last sent for.
    last_range: Option<(i64, i64)>,
    card_actions_width: f32,
    clock: PlayClock,
    /// The fixed end of the selection being dragged on the strip.
    drag_anchor: Option<i64>,
}

/// Estimates where in the recording playback is. The stream carries no timestamps, so the
/// position is the start of the playing range plus the time between its first and latest
/// decoded frame. It moves only when frames arrive, so it never asks for a repaint itself.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlayClock {
    /// The playing range and its [`PlaybackState::open_gen`].
    range: Option<(i64, i64)>,
    open_gen: u64,
    first: Option<f64>,
    last: f64,
}

impl PlayClock {
    /// Starts over on every open, also of the same range (a resume or a skip back to a
    /// recording's start reopens the range it was playing).
    pub fn on_open(&mut self, pb: &PlaybackState) {
        if (self.range, self.open_gen) != (pb.playing, pb.open_gen) {
            *self = Self {
                range: pb.playing,
                open_gen: pb.open_gen,
                ..Self::default()
            };
        }
    }

    /// A frame of the playing range was decoded at `now` (seconds, the UI clock).
    pub fn on_frame(&mut self, now: f64) {
        if self.range.is_some() {
            let first = *self.first.get_or_insert(now);
            self.last = now.max(first);
        }
    }

    /// The position in unix seconds: where the user paused, else the estimate within the
    /// playing range. `None` when nothing plays.
    pub fn position(&self, pb: &PlaybackState) -> Option<i64> {
        if let Some(at) = pb.paused {
            return Some(at);
        }
        let (from, to) = pb.playing?;
        let elapsed = match self.first {
            Some(first) if self.range == pb.playing => (self.last - first).max(0.0).floor() as i64,
            _ => 0,
        };
        Some((from + elapsed).min(to))
    }
}

/// The range [`SKIP_SECS`] before `pos`: from there to the end of its recording. Inside the
/// first seconds of a recording it goes to that recording's start, at a recording's start to
/// the last seconds of the one before. `None` when nothing is recorded before `pos`.
pub fn skip_back(segments: &[(i64, i64)], pos: i64) -> Option<(i64, i64)> {
    let t = pos - SKIP_SECS;
    if let Some(&(_, e)) = segments.iter().find(|&&(s, e)| s <= t && t < e) {
        return Some((t, e));
    }
    if let Some(&seg) = segments.iter().find(|&&(s, e)| s < pos && pos <= e) {
        return Some(seg);
    }
    segments
        .iter()
        .filter(|&&(s, e)| s < e && e <= pos)
        .max_by_key(|&&(_, e)| e)
        .map(|&(s, e)| ((e - SKIP_SECS).max(s), e))
}

/// The range [`SKIP_SECS`] after `pos`, or the start of the next recording when the skip lands
/// in a gap. `None` when nothing is recorded after `pos`.
pub fn skip_forward(segments: &[(i64, i64)], pos: i64) -> Option<(i64, i64)> {
    let t = pos + SKIP_SECS;
    if let Some(&(_, e)) = segments.iter().find(|&&(s, e)| s <= t && t < e) {
        return Some((t, e));
    }
    segments
        .iter()
        .filter(|&&(s, e)| s < e && s > pos)
        .min_by_key(|&&(s, _)| s)
        .copied()
}

/// What the play bar offers right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayBar {
    /// Pause/resume works: a range is open and no clip is being saved.
    pub toggle: bool,
    /// The stream is paused, so the button resumes.
    pub paused: bool,
    /// What −10 s and +10 s play; `None` disables the button.
    pub back: Option<(i64, i64)>,
    pub forward: Option<(i64, i64)>,
    /// The speed control works; otherwise it is greyed with a tooltip.
    pub speed: bool,
}

impl PlayBar {
    /// What the pause/resume button (or Space) sends.
    pub fn toggle_msg(&self, position: Option<i64>) -> Option<Msg> {
        if !self.toggle {
            None
        } else if self.paused {
            Some(Msg::PlaybackResume)
        } else {
            position.map(Msg::PlaybackPause)
        }
    }
}

/// The play bar's enable rules. `rate_supported`: the source can change playback speed
/// (none can today, see ADR 0036).
pub fn play_bar(
    pb: &PlaybackState,
    clip_busy: bool,
    position: Option<i64>,
    rate_supported: bool,
) -> PlayBar {
    let live = pb.playing.is_some() && pb.status == PlaybackStatus::Ready && !clip_busy;
    let pos = position.filter(|_| live);
    PlayBar {
        toggle: live,
        paused: pb.paused.is_some(),
        back: pos.and_then(|p| skip_back(&pb.segments, p)),
        forward: pos.and_then(|p| skip_forward(&pb.segments, p)),
        speed: live && rate_supported,
    }
}

/// The instant under `x` on the 24-hour `track`.
pub fn time_at_x(track: Rect, day_start_unix: i64, x: f32) -> i64 {
    let f = ((x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0);
    day_start_unix + (f64::from(f) * DAY_SECS as f64).round() as i64
}

/// The recording that holds `t`, or the nearest one within [`SNAP_SECS`].
fn segment_near(segments: &[(i64, i64)], t: i64) -> Option<(i64, i64)> {
    segments
        .iter()
        .filter(|&&(s, e)| s < e)
        .map(|&(s, e)| {
            let dist = if t < s { s - t } else { (t - e).max(0) };
            (dist, (s, e))
        })
        .filter(|&(dist, _)| dist <= SNAP_SECS)
        .min_by_key(|&(dist, _)| dist)
        .map(|(_, seg)| seg)
}

/// The selection a drag from `anchor` to `t` makes: kept inside the recording at (or near)
/// the anchor and at most [`crate::clip::MAX_CLIP_SECS`] long. `None` when there is no
/// recording there or the drag is shorter than a second.
pub fn drag_selection(segments: &[(i64, i64)], anchor: i64, t: i64) -> Option<(i64, i64)> {
    let (s, e) = segment_near(segments, anchor)?;
    let a = anchor.clamp(s, e);
    let b = t.clamp(s, e);
    let max = crate::clip::MAX_CLIP_SECS;
    let (lo, hi) = if b < a {
        (b.max(a - max), a)
    } else {
        (a, b.min(a + max))
    };
    (hi - lo >= MIN_SELECTION_SECS).then_some((lo, hi))
}

/// When `x` is within [`HANDLE_GRAB`] of an edge of `sel` on `track`, the other edge, which
/// stays put while that edge is dragged.
pub fn hit_handle(track: Rect, day_start_unix: i64, sel: (i64, i64), x: f32) -> Option<i64> {
    let (x0, x1) = segment_bar_x(track, day_start_unix, sel.0, sel.1);
    let (d0, d1) = ((x - x0).abs(), (x - x1).abs());
    if d0.min(d1) > HANDLE_GRAB {
        None
    } else if d0 < d1 {
        Some(sel.1)
    } else {
        Some(sel.0)
    }
}

/// What "Play from start of selection" plays.
pub fn play_selection(pb: &PlaybackState) -> Option<Msg> {
    let (from, _) = pb.selection?;
    target_at_time(&pb.segments, from)
        .map(|(from_unix, to_unix)| Msg::PlaybackPlay { from_unix, to_unix })
}

fn playback_tex_id() -> DeviceId {
    DeviceId::new("playback:active")
}

fn local_offset() -> UtcOffset {
    OffsetDateTime::now_local().map_or(UtcOffset::UTC, OffsetDateTime::offset)
}

fn day_start_with_offset(day: (i32, u8, u8), offset: UtcOffset) -> i64 {
    let month = Month::try_from(day.1).unwrap_or(Month::January);
    let date = Date::from_calendar_date(day.0, month, day.2)
        .unwrap_or_else(|_| OffsetDateTime::now_utc().date());
    PrimitiveDateTime::new(date, Time::MIDNIGHT)
        .assume_offset(offset)
        .unix_timestamp()
}

/// The local UTC offset in force at `unix`, the current one when the system cannot say.
fn offset_at(unix: i64) -> UtcOffset {
    OffsetDateTime::from_unix_timestamp(unix)
        .ok()
        .and_then(|t| UtcOffset::local_offset_at(t).ok())
        .unwrap_or_else(local_offset)
}

/// The end of the local day that starts at `day_start_unix`: the local midnight of the next
/// day, so a 23 h or 25 h day (clocks changing) is not cut or padded to 86 400 s
/// (ADR-0037). The offset is the viewed day's own, not today's.
pub fn day_end_unix(day_start_unix: i64) -> i64 {
    day_end_with(day_start_unix, offset_at)
}

/// [`day_end_unix`] with the offset lookup injected: `offset_of(unix)` is the local offset
/// in force at that instant.
fn day_end_with(day_start_unix: i64, offset_of: impl Fn(i64) -> UtcOffset) -> i64 {
    let Ok(start) = OffsetDateTime::from_unix_timestamp(day_start_unix) else {
        return day_start_unix.saturating_add(DAY_SECS);
    };
    let date = start.to_offset(offset_of(day_start_unix)).date();
    let Some(next) = date.next_day() else {
        return day_start_unix.saturating_add(DAY_SECS);
    };
    let midnight = |offset| {
        PrimitiveDateTime::new(next, Time::MIDNIGHT)
            .assume_offset(offset)
            .unix_timestamp()
    };
    // The next midnight can sit across a clock change, so ask for the offset it has.
    let guess = midnight(offset_of(day_start_unix));
    midnight(offset_of(guess))
}

/// Today's local calendar date `(year, month, day)` and local midnight in UTC unix seconds.
pub fn today_local() -> ((i32, u8, u8), i64) {
    let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
    let d = now.date();
    let day = (d.year(), u8::from(d.month()), d.day());
    (day, day_start_with_offset(day, now.offset()))
}

/// Shifts a calendar day by `delta_days` and returns `(new_day, local_midnight_unix)`.
pub fn shift_day(day: (i32, u8, u8), delta_days: i64) -> ((i32, u8, u8), i64) {
    shift_day_with_offset(day, delta_days, local_offset())
}

/// The calendar date `(year, month, day)` and local midnight in UTC unix seconds for a given `SystemTime`.
pub fn day_of_time(t: std::time::SystemTime) -> ((i32, u8, u8), i64) {
    let offset = local_offset();
    let odt = OffsetDateTime::from(t).to_offset(offset);
    let d = odt.date();
    let day = (d.year(), u8::from(d.month()), d.day());
    (day, day_start_with_offset(day, offset))
}

fn shift_day_with_offset(
    day: (i32, u8, u8),
    delta_days: i64,
    offset: UtcOffset,
) -> ((i32, u8, u8), i64) {
    let month = Month::try_from(day.1).unwrap_or(Month::January);
    let date = Date::from_calendar_date(day.0, month, day.2)
        .unwrap_or_else(|_| OffsetDateTime::now_utc().date());
    let shifted = date
        .checked_add(TimeDuration::days(delta_days))
        .unwrap_or(date);
    let out = (shifted.year(), u8::from(shifted.month()), shifted.day());
    (out, day_start_with_offset(out, offset))
}

/// `day` in the active language's date style; a day that is not a real date keeps the numeric
/// `dd/MM/yyyy` form.
pub fn format_day(day: (i32, u8, u8)) -> String {
    Month::try_from(day.1)
        .ok()
        .and_then(|m| Date::from_calendar_date(day.0, m, day.2).ok())
        .map_or_else(
            || format!("{:02}/{:02}/{:04}", day.2, day.1, day.0),
            |date| i18n::date_text(i18n::current(), date),
        )
}

/// Formats `unix` as `HH:MM:SS` relative to `day_start_unix`, clamped to `00:00:00..=24:00:00`.
pub fn format_hms(unix: i64, day_start_unix: i64) -> String {
    let rel = (unix - day_start_unix).clamp(0, DAY_SECS);
    let h = rel / 3600;
    let m = (rel % 3600) / 60;
    let s = rel % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

fn format_hm(unix: i64, day_start_unix: i64) -> String {
    let rel = (unix - day_start_unix).clamp(0, DAY_SECS);
    let h = rel / 3600;
    let m = (rel % 3600) / 60;
    format!("{h:02}:{m:02}")
}

/// Picks the playback range `(from_unix, to_unix)` for a click at `fraction` (`0.0..=1.0`)
/// along the 24-hour track.
///
/// Clicking inside a segment seeks to the exact clicked second through that segment's end.
/// Clicking in a gap within [`SNAP_SECS`] (5 min) snaps to the nearest segment.
pub fn seek_target_at(
    segments: &[(i64, i64)],
    day_start_unix: i64,
    fraction: f32,
) -> Option<(i64, i64)> {
    let f = f64::from(fraction.clamp(0.0, 1.0));
    target_at_time(
        segments,
        day_start_unix + (f * DAY_SECS as f64).round() as i64,
    )
}

/// Picks the playback range `(from_unix, to_unix)` for the instant `t` (unix seconds): the
/// exact second through the end of the segment that contains it, or the nearest segment
/// within [`SNAP_SECS`]. See [`seek_target_at`].
pub fn target_at_time(segments: &[(i64, i64)], t: i64) -> Option<(i64, i64)> {
    for &(s, e) in segments {
        if s <= t && t < e {
            return Some((t, e));
        }
    }
    let mut best: Option<(i64, (i64, i64))> = None;
    for &(s, e) in segments {
        if s >= e {
            continue;
        }
        let dist = if t < s { s - t } else { t - e };
        if dist <= SNAP_SECS && best.is_none_or(|(d, _)| dist < d) {
            best = Some((dist, (s, e)));
        }
    }
    best.map(|(_, seg)| seg)
}

/// How far before an event its recording starts playing, so the moment itself is not missed.
pub const EVENT_PRE_ROLL_SECS: i64 = 5;

/// Recordings this close together (or overlapping) count as one continuous recording, so an
/// event near the start of one can take its lead-in from the one before.
pub const ADJACENT_GAP_SECS: i64 = 2;

/// The playback range for an event at `t`: a few seconds before it, but never before the
/// continuous recording that holds it starts. Segments that touch, overlap or are at most
/// [`ADJACENT_GAP_SECS`] apart form one recording, so the lead-in may reach back into the
/// previous segment; across a larger gap it stops at the start of the event's own recording.
/// An event in a gap snaps to the nearest recording's start.
pub fn event_target(segments: &[(i64, i64)], t: i64) -> Option<(i64, i64)> {
    let (from, to) = target_at_time(segments, t)?;
    let mut sorted: Vec<(i64, i64)> = segments.iter().copied().filter(|(s, e)| s < e).collect();
    sorted.sort_unstable();
    // Start of the continuous run that holds `from`.
    let mut run_start = None;
    let mut run_end = i64::MIN;
    for (s, e) in sorted {
        if run_start.is_none() || s > run_end + ADJACENT_GAP_SECS {
            if run_start.is_some() && run_end > from {
                break;
            }
            run_start = Some(s);
        }
        run_end = run_end.max(e);
    }
    let start = run_start.map_or(from, |s| s.min(from));
    Some(((from - EVENT_PRE_ROLL_SECS).max(start), to))
}
/// The parts of the cloud recordings that the SD card does not cover, sorted. The timeline
/// draws SD on top, so these are the stretches only the cloud has.
pub fn cloud_only(sd: &[(i64, i64)], cloud: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut sd: Vec<(i64, i64)> = sd.iter().copied().filter(|(s, e)| s < e).collect();
    sd.sort_unstable();
    let mut cloud: Vec<(i64, i64)> = cloud.iter().copied().filter(|(s, e)| s < e).collect();
    cloud.sort_unstable();
    let mut out = Vec::new();
    for (mut s, e) in cloud {
        for &(a, b) in &sd {
            if b <= s || a >= e {
                continue;
            }
            if a > s {
                out.push((s, a));
            }
            s = s.max(b);
            if s >= e {
                break;
            }
        }
        if s < e {
            out.push((s, e));
        }
    }
    out
}

/// Whether second `t` lies in one of `segments`.
fn covers(segments: &[(i64, i64)], t: i64) -> bool {
    segments.iter().any(|&(s, e)| s <= t && t < e)
}

/// Maps a `[from, to]` segment onto `[track.left(), track.right()]`, keeping at least
/// [`MIN_BAR_W`] points of width.
pub fn segment_bar_x(track: Rect, day_start_unix: i64, from: i64, to: i64) -> (f32, f32) {
    let w = track.width().max(0.0);
    if w <= 0.0 {
        return (track.left(), track.left());
    }
    let f0 = ((from - day_start_unix) as f32 / DAY_SECS as f32).clamp(0.0, 1.0);
    let f1 = ((to - day_start_unix) as f32 / DAY_SECS as f32).clamp(0.0, 1.0);
    let mut x0 = track.left() + f0 * w;
    let mut x1 = track.left() + f1 * w;
    let min_w = MIN_BAR_W.min(w);
    if x1 - x0 < min_w {
        x1 = (x0 + min_w).min(track.right());
        x0 = (x1 - min_w).max(track.left());
    }
    (x0, x1)
}

fn playback_action_msg(action: TileAction, device: &DeviceId) -> Msg {
    match action {
        TileAction::Retry | TileAction::RetryNow => Msg::PlaybackRetry,
        TileAction::EnterVerificationCode => Msg::OpenVerifyCode(device.clone()),
        TileAction::OpenBridges => Msg::OpenBridges,
        TileAction::AddCamera => Msg::OpenAddCamera,
    }
}

/// The bars drop their text buttons for icons below this width.
pub fn compact(width: f32) -> bool {
    width < COMPACT_W
}

/// Height of the timeline panel: its rows, gaps, the chips' scroll bar gutter and the
/// frame margins, so nothing spills out of it.
fn timeline_height(style: &egui::Style) -> f32 {
    let header = PLAYBAR_H.max(style.spacing.interact_size.y);
    let scroll = &style.spacing.scroll;
    let gutter = scroll.bar_width + scroll.bar_inner_margin + scroll.bar_outer_margin;
    // The chips sit in a horizontal row, which is never shorter than `interact_size.y`.
    let chips = CHIP_H.max(style.spacing.interact_size.y);
    let gaps = 2.0 * space::XS;
    let margins = 2.0 * space::SM + 2.0;
    header + TRACK_H + chips + gutter + gaps + margins
}

/// Draws the recorded-video playback screen inside the central panel.
pub fn show(
    ui: &mut egui::Ui,
    frame: &mut eframe::Frame,
    state: &AppState,
    pb: &PlaybackState,
    tiles: &dyn TileSource,
    mem: &mut PlaybackUiState,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let ctx = ui.ctx().clone();
    mem.clock.on_open(pb);

    let keys_free = !ctx.egui_wants_keyboard_input()
        && state.dialogs.open.is_none()
        && !egui::Popup::is_any_open(&ctx);
    if keys_free && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        msgs.push(escape_msg(pb));
    }

    let full = ui.available_rect_before_wrap();
    let timeline_h = timeline_height(ui.style());
    let show_timeline = pb.status != PlaybackStatus::Unsupported;
    let top_rect = Rect::from_min_size(full.min, egui::vec2(full.width(), TOP_BAR_H));
    let bottom_space = if show_timeline {
        timeline_h + space::XS
    } else {
        0.0
    };
    let video_top = (top_rect.bottom() + space::XS).min(full.bottom());
    let video_bottom = (full.bottom() - bottom_space).max(video_top);
    let video_rect = Rect::from_min_max(
        Pos2::new(full.left(), video_top),
        Pos2::new(full.right(), video_bottom),
    );
    let bottom_rect = Rect::from_min_max(
        Pos2::new(full.left(), (full.bottom() - timeline_h).max(video_bottom)),
        full.max,
    );

    msgs.extend(header(ui, top_rect, state, pb, tiles));
    msgs.extend(video_area(ui, frame, video_rect, pb, tiles, mem));
    let position = mem.clock.position(pb);
    // No source can change playback speed yet (ADR 0036).
    let bar = play_bar(pb, state.clip.busy(), position, false);
    if keys_free {
        msgs.extend(play_keys(&ctx, &bar, position));
    }
    if show_timeline {
        // The in-app history plus the camera's own alarm list for the day (ADR-0037).
        let events = crate::day_events::merge(
            day_events(&state.notifications.alarms, &pb.device, pb.day_start_unix),
            state.day_events.get(&pb.device, pb.day_start_unix),
        );
        let tl = Timeline {
            events: &events,
            position,
            bar,
            clip_export: tiles.clip_export(&pb.device),
            clip_busy: state.clip.busy(),
            tools: playback_tools(&state.clip, pb, tiles.clip_export(&pb.device)),
            loading: state.day_events.load(&pb.device, pb.day_start_unix)
                == crate::day_events::Load::Loading,
        };
        msgs.extend(timeline_panel(
            ui,
            bottom_rect,
            pb,
            &tl,
            &mut mem.drag_anchor,
        ));
    }

    ui.allocate_rect(full, Sense::hover());
    msgs
}

/// Esc drops the clip selection first, then leaves playback.
pub fn escape_msg(pb: &PlaybackState) -> Msg {
    if pb.selection.is_some() {
        Msg::PlaybackSelect(None)
    } else {
        Msg::ClosePlayback
    }
}

/// Space pauses or resumes, the left and right arrows skip [`SKIP_SECS`]. Each skip is a
/// new `playback.open`, so a held arrow skips once (its key repeats are dropped), and of
/// several presses in one frame only the last opens. Nothing while a widget (the clip
/// dialog's time fields) has keyboard focus.
fn play_keys(ctx: &egui::Context, bar: &PlayBar, position: Option<i64>) -> Vec<Msg> {
    if ctx.memory(|m| m.focused().is_some()) {
        return Vec::new();
    }
    use egui::Key::{ArrowLeft, ArrowRight, Space};
    let (mut space, mut skip) = (false, None);
    ctx.input_mut(|i| {
        i.events.retain(|e| match e {
            egui::Event::Key {
                key: key @ (Space | ArrowLeft | ArrowRight),
                pressed,
                repeat,
                modifiers,
                ..
            } if modifiers.is_none() => {
                if *pressed && !*repeat {
                    if *key == Space {
                        space = !space;
                    } else {
                        skip = Some(*key);
                    }
                }
                false
            }
            _ => true,
        });
    });
    let mut out = Vec::new();
    if space {
        out.extend(bar.toggle_msg(position));
    }
    let target = match skip {
        Some(ArrowLeft) => bar.back,
        Some(_) => bar.forward,
        None => None,
    };
    if let Some((from_unix, to_unix)) = target {
        out.push(Msg::PlaybackPlay { from_unix, to_unix });
    }
    out
}

/// Which play-bar tools the playback view offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaybackTools {
    /// Save picture: enabled while a range plays.
    pub snapshot: bool,
    /// Save clip: `None` hides it (the device can't export), `Some(enabled)` otherwise.
    pub export: Option<bool>,
}

pub fn playback_tools(
    clip: &crate::clip::ClipState,
    pb: &PlaybackState,
    clip_export: bool,
) -> PlaybackTools {
    PlaybackTools {
        snapshot: pb.playing.is_some() && pb.paused.is_none(),
        export: clip_export.then_some(!pb.segments.is_empty() && !clip.busy()),
    }
}

/// What the header shows for this playback. Playback plays the SD card (through the
/// matching cloud device when [`TileSource::playback_via_cloud`]); cloud recordings are
/// listed on the timeline but cannot play yet, so SD is always the selected source. A
/// camera known to have no card (`sd_card` is `Some(false)`) has its SD chip disabled, and a
/// source the camera does not have gets no chip at all ([`playback_header::Listed`]).
pub fn header_input<'a>(
    camera: &'a str,
    pb: &PlaybackState,
    today: (i32, u8, u8),
    via_cloud: bool,
    caps: Option<PlaybackCaps>,
) -> HeaderInput<'a> {
    let sd_card = caps.and_then(|caps| caps.sd_card);
    HeaderInput {
        camera,
        day: pb.day,
        today,
        source: playback_header::Source::Sd,
        listed: playback_header::Listed::of(caps, via_cloud, !pb.cloud_segments.is_empty()),
        sd: sd_card != Some(false),
        sd_card,
        cloud: !pb.cloud_segments.is_empty(),
        sd_hint: via_cloud.then(i18n::playback_via_cloud_badge),
        recorded: &[],
    }
}

/// What the camera reports about playback: `None` while it is unknown.
fn playback_caps_of(tiles: &dyn TileSource, id: &DeviceId) -> Option<PlaybackCaps> {
    tiles.capabilities(id).and_then(|caps| caps.playback)
}

/// What the camera reports about its SD card: `None` while it is unknown.
fn sd_card_of(tiles: &dyn TileSource, id: &DeviceId) -> Option<bool> {
    playback_caps_of(tiles, id).and_then(|playback| playback.sd_card)
}

/// The title and detail of the empty day: a camera with no card says so instead of
/// suggesting a recording is missing.
fn empty_texts(sd_card: Option<bool>) -> (&'static str, Option<&'static str>) {
    if sd_card == Some(false) {
        (i18n::playback_no_card_title(), None)
    } else {
        (
            i18n::playback_empty_title(),
            Some(i18n::playback_empty_detail()),
        )
    }
}

/// The message for a header action. Picking the cloud explains, as a click on a
/// cloud-only stretch of the timeline does, that cloud recordings can't play yet.
pub fn header_msg(action: HeaderAction) -> Option<Msg> {
    match action {
        HeaderAction::Source(playback_header::Source::Cloud) => Some(cloud_not_playable()),
        HeaderAction::Source(playback_header::Source::Sd) => None,
        other => other.msg(),
    }
}

fn cloud_not_playable() -> Msg {
    Msg::Banner(crate::state::Banner {
        kind: crate::state::BannerKind::Info,
        text: i18n::playback_cloud_not_playable().to_owned(),
    })
}

fn header(
    ui: &mut egui::Ui,
    rect: Rect,
    state: &AppState,
    pb: &PlaybackState,
    tiles: &dyn TileSource,
) -> Vec<Msg> {
    let camera = state.display_name(&pb.device);
    let mut input = header_input(
        &camera,
        pb,
        today_local().0,
        tiles.playback_via_cloud(&pb.device),
        playback_caps_of(tiles, &pb.device),
    );
    // The calendar marks the days opened here that had recordings.
    if pb.status == PlaybackStatus::Ready && (!pb.segments.is_empty() || input.cloud) {
        playback_header::note_recorded(ui.ctx(), &pb.device, pb.day);
    }
    let recorded = playback_header::recorded_days(ui.ctx(), &pb.device);
    input.recorded = &recorded;
    playback_header::show(ui, rect, &input)
        .into_iter()
        .filter_map(header_msg)
        .collect()
}

fn video_area(
    ui: &mut egui::Ui,
    frame: &mut eframe::Frame,
    rect: Rect,
    pb: &PlaybackState,
    tiles: &dyn TileSource,
    mem: &mut PlaybackUiState,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let ctx = ui.ctx().clone();

    let gl = frame.gl().cloned();
    let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
    // A seek or a pause keeps the last picture up until the new range sends one; another
    // camera or the end of playback drops it.
    let key = (pb.device.clone(), pb.playing.is_some());
    if mem.last_key.as_ref() != Some(&key) {
        if let Some(gl) = &gl {
            mem.textures.retain(gl, |_| false);
        }
        mem.last_key = Some(key);
        mem.last_target = None;
    }
    if mem.last_range != pb.playing {
        mem.last_range = pb.playing;
        mem.last_target = None;
    }

    let tex_key = playback_tex_id();
    if pb.playing.is_some() && pb.paused.is_none() {
        let target = physical_size(rect, ctx.pixels_per_point());
        if mem.last_target != Some(target) {
            tiles.set_playback_target(target);
            mem.last_target = Some(target);
        }
        if let Some(f) = tiles.take_playback_frame() {
            mem.clock.on_frame(ctx.input(|i| i.time));
            if !minimized
                && let Some(gl) = &gl
                && let Err(e) = mem.textures.upload(gl, frame, &tex_key, &f)
            {
                tracing::debug!("playback frame upload skipped: {e}");
            }
        }
    }

    let painter = ui.painter_at(rect);
    let r = egui::CornerRadius::same(radius::TILE);
    painter.rect_filled(rect, r, color::BG_TILE);

    let texture = mem
        .textures
        .get(&tex_key)
        .map(|t| (t.texture_id(), t.size()));
    let picture = matches!(texture, Some((_, (w, h))) if w > 1 && h > 1);
    if pb.playing.is_some()
        && let Some((tex, (w, h))) = texture.filter(|_| picture)
    {
        paint_rounded_video(&painter, rect, super::zoom::fit(rect, w, h), tex);
    }

    msgs.extend(video_status(
        ui,
        rect,
        pb,
        tiles,
        picture,
        &mut mem.card_actions_width,
    ));
    msgs
}

/// Paints `tex` over `picture`, clipped to `rect` rounded by [`radius::TILE`], so the video
/// never pokes past the rounded viewport corners.
fn paint_rounded_video(painter: &egui::Painter, rect: Rect, picture: Rect, tex: egui::TextureId) {
    let outline = tile::picture_outline(rect, picture, f32::from(radius::TILE));
    if outline.len() < 3 || picture.width() <= 0.0 || picture.height() <= 0.0 {
        return;
    }
    let mut path = egui::epaint::tessellator::Path::default();
    path.add_line_loop(&outline);
    let mut mesh = egui::Mesh::with_texture(tex);
    let feathering = 1.0 / painter.pixels_per_point();
    path.fill_with_uv(
        feathering,
        color::IMAGE_TINT,
        tex,
        |p| {
            let t = (p - picture.min) / picture.size();
            Pos2::new(t.x, t.y)
        },
        &mut mesh,
    );
    painter.add(egui::Shape::mesh(mesh));
}

/// The card or text over the video: what playback waits for, or why it can't play.
fn video_status(
    ui: &mut egui::Ui,
    rect: Rect,
    pb: &PlaybackState,
    tiles: &dyn TileSource,
    picture: bool,
    card_actions_width: &mut f32,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let painter = ui.painter_at(rect);
    match &pb.status {
        PlaybackStatus::Unsupported => {
            msgs.extend(state_card(
                ui,
                rect,
                CardSpec {
                    icon: Some((Icon::CloudOff, theme::dark().accent)),
                    title: i18n::playback_unsupported_title(),
                    detail: Some(i18n::playback_unsupported_detail()),
                    dim: false,
                    actions: vec![
                        (i18n::playback_back_to_live(), Msg::ClosePlayback),
                        (i18n::open_bridges(), Msg::OpenBridges),
                    ],
                },
                card_actions_width,
            ));
        }
        PlaybackStatus::Loading => {
            msgs.extend(state_card(
                ui,
                rect,
                CardSpec {
                    icon: Some((Icon::Playback, color::WARNING)),
                    title: i18n::playback_loading(),
                    detail: None,
                    dim: false,
                    actions: Vec::new(),
                },
                card_actions_width,
            ));
        }
        PlaybackStatus::Failed(err) => {
            msgs.extend(state_card(
                ui,
                rect,
                CardSpec {
                    icon: Some((Icon::Warning, color::DANGER)),
                    title: i18n::playback_failed_title(),
                    detail: Some(err.as_str()),
                    dim: false,
                    actions: vec![
                        (i18n::retry(), Msg::PlaybackRetry),
                        (i18n::playback_back_to_live(), Msg::ClosePlayback),
                    ],
                },
                card_actions_width,
            ));
        }
        PlaybackStatus::Ready if pb.segments.is_empty() => {
            let (title, detail) = empty_texts(sd_card_of(tiles, &pb.device));
            msgs.extend(state_card(
                ui,
                rect,
                CardSpec {
                    icon: Some((Icon::Playback, color::TEXT_FAINT)),
                    title,
                    detail,
                    dim: false,
                    actions: Vec::new(),
                },
                card_actions_width,
            ));
        }
        PlaybackStatus::Ready if pb.playing.is_none() => {
            let mut actions = Vec::new();
            if let Some(&(from_unix, to_unix)) = pb.segments.last() {
                actions.push((
                    i18n::playback_play_latest(),
                    Msg::PlaybackPlay { from_unix, to_unix },
                ));
            }
            msgs.extend(state_card(
                ui,
                rect,
                CardSpec {
                    icon: Some((Icon::Playback, theme::dark().accent)),
                    title: i18n::playback_pick_segment(),
                    detail: None,
                    dim: false,
                    actions,
                },
                card_actions_width,
            ));
        }
        // Paused: the stream is closed; a still badge, nothing that animates.
        PlaybackStatus::Ready if pb.paused.is_some() => paused_badge(&painter, rect, picture),
        PlaybackStatus::Ready => {
            if let Some(v) = tiles.playback_view() {
                if let Some(o) = tile::overlay_for(&v) {
                    let actions = o
                        .actions
                        .iter()
                        .map(|&a| (a.label(), playback_action_msg(a, &pb.device)))
                        .collect();
                    msgs.extend(state_card(
                        ui,
                        rect,
                        CardSpec {
                            icon: Some((o.icon, o.tone.color())),
                            title: o.title,
                            detail: o.detail,
                            dim: picture,
                            actions,
                        },
                        card_actions_width,
                    ));
                } else if !picture {
                    painter.text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        i18n::waiting_for_picture(),
                        theme::font(text::BODY),
                        color::TEXT_FAINT,
                    );
                }
            } else if !picture {
                msgs.extend(state_card(
                    ui,
                    rect,
                    CardSpec {
                        icon: Some((Icon::Playback, color::WARNING)),
                        title: i18n::waiting_for_picture(),
                        detail: None,
                        dim: false,
                        actions: Vec::new(),
                    },
                    card_actions_width,
                ));
            }
        }
    }

    msgs
}

/// "Paused" over the last picture, or centred when there is none. Static, so a paused view
/// asks for no repaints.
fn paused_badge(painter: &egui::Painter, rect: Rect, picture: bool) {
    if !picture {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            i18n::playback_paused(),
            theme::font(text::BODY),
            color::TEXT_FAINT,
        );
        return;
    }
    let fg = theme::dark().text;
    let galley = painter.layout_no_wrap(
        i18n::playback_paused().to_owned(),
        theme::font(text::BODY_SM),
        fg,
    );
    let pad = egui::vec2(space::SM, space::XS);
    let badge = Rect::from_min_size(
        rect.min + egui::vec2(space::SM, space::SM),
        galley.size() + 2.0 * pad,
    );
    painter.rect_filled(badge, egui::CornerRadius::same(radius::MD), color::SCRIM);
    painter.galley(badge.min + pad, galley, fg);
}

struct CardSpec<'a> {
    icon: Option<(Icon, Color32)>,
    title: &'a str,
    detail: Option<&'a str>,
    dim: bool,
    actions: Vec<(&'static str, Msg)>,
}

fn state_card(
    ui: &mut egui::Ui,
    rect: Rect,
    spec: CardSpec<'_>,
    actions_width: &mut f32,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let painter = ui.painter_at(rect);
    if spec.dim {
        painter.rect_filled(rect, egui::CornerRadius::same(radius::TILE), color::SCRIM);
    }
    let width = (rect.width() - 2.0 * space::LG).clamp(160.0, 420.0);
    let area = Rect::from_center_size(rect.center(), egui::vec2(width, rect.height().min(240.0)));
    ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
        ui.with_layout(Layout::top_down(Align::Center), |ui| {
            let est = 120.0;
            ui.add_space(((area.height() - est) / 2.0).max(0.0));
            ui.spacing_mut().item_spacing.y = space::SM;
            if let Some((icon, c)) = spec.icon {
                let (r, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), Sense::hover());
                icons::paint(ui.painter(), r, icon, c);
            }
            ui.add(
                egui::Label::new(
                    RichText::new(spec.title)
                        .font(theme::font_semibold(text::TITLE))
                        .color(color::TEXT),
                )
                .halign(Align::Center)
                .wrap(),
            );
            if let Some(detail) = spec.detail {
                ui.add(
                    egui::Label::new(
                        RichText::new(detail)
                            .font(theme::font(text::BODY))
                            .color(color::TEXT_MUTED),
                    )
                    .halign(Align::Center)
                    .wrap(),
                );
            }
            if !spec.actions.is_empty() {
                ui.add_space(space::XS);
                ui.horizontal(|ui| {
                    ui.add_space(((ui.available_width() - *actions_width) / 2.0).max(0.0));
                    let start = ui.cursor().left();
                    let kinds: Vec<theme::ButtonKind> = (0..spec.actions.len())
                        .map(|i| {
                            if i == 0 {
                                theme::ButtonKind::Primary
                            } else {
                                theme::ButtonKind::Secondary
                            }
                        })
                        .collect();
                    let order = theme::dialog_button_order(&kinds);
                    let mut actions: Vec<Option<(&'static str, Msg)>> =
                        spec.actions.into_iter().map(Some).collect();
                    for idx in order {
                        let Some((label, msg)) = actions[idx].take() else {
                            continue;
                        };
                        let kind = kinds[idx];
                        let dark = theme::dark();
                        let btn = theme::button_with_palette(dark, kind, label);
                        let resp = theme::add_kind(ui, kind, btn, true);
                        if resp.has_focus() {
                            // Over always-dark BG_TILE video, use the dark accent in both modes.
                            ui.painter().rect_stroke(
                                resp.rect,
                                egui::CornerRadius::same(radius::CONTROL),
                                Stroke::new(2.0, dark.accent),
                                egui::StrokeKind::Inside,
                            );
                        }
                        if resp.clicked() {
                            msgs.push(msg);
                        }
                    }
                    *actions_width = ui.min_rect().right() - start;
                });
            }
        });
    });
    msgs
}

/// The day's alarms for `device` as `(unix seconds, kind)`, oldest first, from the
/// in-app notification history (the camera's own list is merged in by the caller). One
/// marker per second and kind.
pub fn day_events(
    alarms: &[AlarmView],
    device: &DeviceId,
    day_start_unix: i64,
) -> Vec<(i64, EventKind)> {
    let day_end = day_end_unix(day_start_unix);
    let mut out: Vec<(i64, EventKind)> = alarms
        .iter()
        .filter(|a| &a.device_id == device)
        .filter_map(|a| {
            let t = a.at.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
            let t = i64::try_from(t).ok()?;
            (day_start_unix <= t && t < day_end).then(|| (t, a.kind.clone()))
        })
        .collect();
    out.sort_by_key(|(t, _)| *t);
    out.dedup();
    out
}

/// People (and faces) are marked red, every other kind amber, as in the Hearth legend.
pub fn event_is_person(kind: &EventKind) -> bool {
    matches!(kind, EventKind::Person | EventKind::Face)
}

fn event_color(kind: &EventKind) -> Color32 {
    let p = theme::palette();
    if event_is_person(kind) {
        p.danger
    } else {
        p.warning
    }
}

/// What a jump-to-event chip sends: remember the alarm time (clip export starts there) and
/// play the recording at it. Empty when nothing is recorded at or near that time.
pub fn jump_to_event(pb: &PlaybackState, t: i64) -> Vec<Msg> {
    match event_target(&pb.segments, t) {
        Some((from_unix, to_unix)) => vec![
            Msg::PlaybackAlarm(t),
            Msg::PlaybackPlay { from_unix, to_unix },
        ],
        None => Vec::new(),
    }
}

fn mono() -> egui::FontId {
    egui::FontId::new(text::MONO, egui::FontFamily::Monospace)
}

/// What the timeline panel needs besides the playback state.
struct Timeline<'a> {
    events: &'a [(i64, EventKind)],
    /// The playhead: the paused or estimated position.
    position: Option<i64>,
    bar: PlayBar,
    clip_export: bool,
    clip_busy: bool,
    /// Save picture, Save clip and Refresh at the right end of the play bar.
    tools: PlaybackTools,
    /// The camera's alarm list for the day is being read (ADR-0037).
    loading: bool,
}

fn timeline_panel(
    ui: &mut egui::Ui,
    rect: Rect,
    pb: &PlaybackState,
    tl: &Timeline<'_>,
    drag_anchor: &mut Option<i64>,
) -> Vec<Msg> {
    let events = tl.events;
    let p = theme::palette();
    let mut msgs = Vec::new();
    let compact = compact(rect.width());
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        egui::Frame::new()
            .fill(p.bg_panel)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(radius::MODAL)
            .inner_margin(egui::Margin::symmetric(space::MD as i8, space::SM as i8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = space::XS;

                play_bar_row(ui, pb, tl, &mut msgs);

                let track_w = ui.available_width();
                let (track_rect, mut resp) =
                    ui.allocate_exact_size(egui::vec2(track_w, TRACK_H), Sense::click_and_drag());
                resp.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Slider,
                        !pb.segments.is_empty(),
                        format!(
                            "{} · {}",
                            i18n::playback(),
                            i18n::playback_segments_count(pb.segments.len())
                        ),
                    )
                });
                ui.ctx().accesskit_node_builder(resp.id, |node| {
                    let numeric = tl.position.map_or(0.0, |pos| {
                        (pos - pb.day_start_unix).clamp(0, DAY_SECS) as f64
                    });
                    let value = tl.position.map_or_else(
                        || "--:--:--".to_owned(),
                        |pos| format_hms(pos, pb.day_start_unix),
                    );
                    node.set_min_numeric_value(0.0);
                    node.set_max_numeric_value(DAY_SECS as f64);
                    node.set_numeric_value_step(SKIP_SECS as f64);
                    node.set_numeric_value(numeric);
                    node.set_value(value);
                });
                // Zoomed in, the 24-hour track is wider than the strip; `track` is that track.
                let zoom_key = (&pb.device, pb.day_start_unix);
                let mut zoom = zoom::load(ui.ctx(), resp.id, zoom_key);
                zoom::apply_input(ui, &resp, &mut zoom);
                let track = zoom.virtual_track(track_rect);
                msgs.extend(track_keys(ui, &resp, pb, tl.position));
                msgs.extend(track_drag(ui, &resp, track, pb, drag_anchor));
                paint_track(
                    &ui.painter_at(track_rect),
                    track_rect,
                    track,
                    pb,
                    events,
                    tl.position,
                );
                theme::paint_focus_ring(ui, &resp, radius::MD);

                if let Some(pos) = resp.hover_pos() {
                    let frac = ((pos.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0);
                    let hover_t =
                        pb.day_start_unix + (f64::from(frac) * DAY_SECS as f64).round() as i64;
                    let x = pos.x.clamp(track_rect.left(), track_rect.right());
                    ui.painter()
                        .vline(x, track_rect.y_range(), Stroke::new(1.0, p.text_muted));
                    let mut tip = format_hms(hover_t, pb.day_start_unix);
                    if !zoom.is_zoomed() {
                        tip = format!("{tip}\n{}", i18n::t(i18n::Key::PlaybackZoomHint));
                    }
                    resp = if cloud_only_at(pb, hover_t) {
                        resp.on_hover_text(format!(
                            "{tip}\n{}",
                            i18n::playback_cloud_not_playable()
                        ))
                    } else {
                        resp.on_hover_text(tip)
                    };
                }

                if resp.clicked()
                    && let Some(pos) = resp.interact_pointer_pos()
                {
                    let frac = ((pos.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0);
                    msgs.extend(track_click(pb, frac));
                }

                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        legend(ui, pb, compact);
                        if zoom.is_zoomed() && zoom::whole_day_chip(ui) {
                            zoom.reset();
                            ui.ctx().request_repaint();
                        }
                        ui.add_space(space::SM);
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            if events.is_empty() {
                                segment_chips(ui, pb, &mut msgs);
                            } else {
                                if !compact {
                                    ui.label(
                                        RichText::new(i18n::playback_jump_to_event())
                                            .font(theme::font(text::CAPTION))
                                            .color(p.text_faint),
                                    );
                                }
                                event_chips(ui, pb, events, &mut msgs);
                            }
                        });
                    });
                });
                zoom::store(ui.ctx(), resp.id, zoom_key, zoom);
            });
    });
    msgs
}

/// Keyboard seeking while the timeline track has focus: arrows skip [`SKIP_SECS`],
/// Home jumps to the earliest valid recording, and End jumps to the last [`SKIP_SECS`]
/// of the latest valid recording.
fn track_keys(
    ui: &egui::Ui,
    resp: &egui::Response,
    pb: &PlaybackState,
    position: Option<i64>,
) -> Option<Msg> {
    if !resp.has_focus() || pb.segments.is_empty() {
        return None;
    }
    let home_target = || {
        pb.segments
            .iter()
            .filter(|&&(s, e)| s < e)
            .min_by_key(|&&(s, _)| s)
            .copied()
    };
    let end_target = || {
        pb.segments
            .iter()
            .filter(|&&(s, e)| s < e)
            .max_by_key(|&&(_, e)| e)
            .map(|&(s, e)| ((e - SKIP_SECS).max(s), e))
    };
    let target = if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Home)) {
        home_target()
    } else if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::End)) {
        end_target()
    } else if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft)) {
        position.map_or_else(end_target, |pos| skip_back(&pb.segments, pos))
    } else if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight)) {
        position.map_or_else(home_target, |pos| skip_forward(&pb.segments, pos))
    } else {
        None
    };
    target.map(|(from_unix, to_unix)| Msg::PlaybackPlay { from_unix, to_unix })
}

/// Dragging on the strip selects a stretch of one recording for a clip; a drag that starts on
/// an edge of the selection moves that edge.
fn track_drag(
    ui: &egui::Ui,
    resp: &egui::Response,
    track: Rect,
    pb: &PlaybackState,
    drag_anchor: &mut Option<i64>,
) -> Option<Msg> {
    let day = pb.day_start_unix;
    let near_edge = |x: f32| pb.selection.and_then(|sel| hit_handle(track, day, sel, x));
    if resp.dragged() || resp.hover_pos().is_some_and(|p| near_edge(p.x).is_some()) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    if resp.drag_started()
        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
    {
        // A drag from far off any recording selects nothing and keeps the selection.
        *drag_anchor = near_edge(origin.x).or_else(|| {
            let t = time_at_x(track, day, origin.x);
            segment_near(&pb.segments, t).map(|_| t)
        });
    }
    let mut out = None;
    if resp.dragged()
        && let (Some(anchor), Some(pos)) = (*drag_anchor, resp.interact_pointer_pos())
    {
        let sel = drag_selection(&pb.segments, anchor, time_at_x(track, day, pos.x));
        if sel != pb.selection {
            out = Some(Msg::PlaybackSelect(sel));
        }
    }
    if resp.drag_stopped() {
        *drag_anchor = None;
    }
    out
}

fn speed_chip_width(ui: &egui::Ui, label: &str, compact: bool) -> f32 {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), mono(), theme::palette().text);
    let pad_x = if compact { space::S6 } else { space::SM };
    (2.0 * pad_x + galley.size().x).ceil().max(CHIP_H)
}

fn speed_chips_width(ui: &egui::Ui, compact: bool) -> f32 {
    let all = [i18n::playback_speed_half(), "1×", "2×", "4×"];
    let shown = if compact { &all[1..2] } else { &all[..] };
    let chips: f32 = shown.iter().map(|l| speed_chip_width(ui, l, compact)).sum();
    chips + space::XS * shown.len().saturating_sub(1) as f32
}

fn wide_button_width(ui: &egui::Ui, label: &str) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        theme::font_semibold(text::BODY),
        theme::palette().text,
    );
    galley.size().x + ui.spacing().button_padding.x * 2.0 + 2.0
}

fn tools_width(tools: PlaybackTools, clip: bool) -> f32 {
    let n = 2 + usize::from(clip && tools.export.is_some());
    n as f32 * size::ICON_BUTTON + (n - 1) as f32 * space::XS
}

fn selection_cluster_width(
    ui: &egui::Ui,
    pb: &PlaybackState,
    tl: &Timeline<'_>,
    range: Option<&str>,
    wide: bool,
    compact: bool,
) -> f32 {
    let fg = theme::palette().text;
    if pb.selection.is_some() {
        let mut parts = Vec::new();
        if !compact && let Some(range) = range {
            parts.push(
                ui.painter()
                    .layout_no_wrap(range.to_owned(), mono(), fg)
                    .size()
                    .x,
            );
        }
        parts.push(if wide {
            wide_button_width(ui, i18n::playback_play_selection())
        } else {
            size::ICON_BUTTON
        });
        if tl.clip_export {
            parts.push(if wide {
                wide_button_width(ui, i18n::clip_export())
            } else {
                size::ICON_BUTTON
            });
        }
        parts.push(size::ICON_BUTTON);
        parts.iter().sum::<f32>() + space::XS * parts.len().saturating_sub(1) as f32
    } else if wide && !pb.segments.is_empty() {
        ui.painter()
            .layout_no_wrap(
                i18n::playback_select_hint().to_owned(),
                theme::font(text::CAPTION),
                fg,
            )
            .size()
            .x
    } else {
        0.0
    }
}

/// The Hearth play bar: −10 s, the round pause/resume button, +10 s and the time on the
/// left; the selection actions, speed chips and tools (refresh, picture, clip) on the right,
/// all laid out left to right so Tab order matches reading order.
fn play_bar_row(ui: &mut egui::Ui, pb: &PlaybackState, tl: &Timeline<'_>, msgs: &mut Vec<Msg>) {
    let p = theme::palette();
    let width = ui.available_width();
    let wide = width >= PLAYBAR_WIDE_W;
    let compact = compact(width);
    let bar = tl.bar;

    let readout = tl.position.map_or_else(
        || "--:--:--".to_owned(),
        |t| format_hms(t, pb.day_start_unix),
    );
    let readout_w = ui
        .painter()
        .layout_no_wrap(readout.clone(), mono(), p.text)
        .size()
        .x;
    let range = pb.selection.map(|(from, to)| {
        format!(
            "{} – {}",
            format_hms(from, pb.day_start_unix),
            format_hms(to, pb.day_start_unix)
        )
    });

    let gap_sel_speed = if compact { space::XS } else { space::MD };
    let gap_speed_tools = if compact { space::XS } else { space::SM };
    let sel_w = selection_cluster_width(ui, pb, tl, range.as_deref(), wide, compact);
    let speed_w_full = speed_chips_width(ui, compact);
    let tools_w = tools_width(tl.tools, pb.selection.is_none());

    let right_width = |with_speed: bool| {
        let mut w = tools_w;
        if with_speed {
            w += speed_w_full + gap_speed_tools;
        }
        if sel_w > 0.0 {
            w += sel_w
                + if with_speed {
                    gap_sel_speed
                } else {
                    gap_speed_tools
                };
        }
        w
    };

    let transport_w = 2.0 * size::ICON_BUTTON + PLAYBAR_H + 2.0 * space::XS;
    let readout_gap = if compact {
        space::XS
    } else {
        space::SM + space::XS
    };
    let mut show_speed = true;
    let mut right_w = right_width(show_speed);
    let mut show_readout = true;
    if transport_w + readout_gap + readout_w + space::XS + right_w > width {
        if !bar.speed {
            show_speed = false;
            right_w = right_width(false);
        }
        if transport_w + readout_gap + readout_w + space::XS + right_w > width {
            show_readout = false;
        }
    }

    let loading_w = if tl.loading {
        ui.painter()
            .layout_no_wrap(
                i18n::playback_events_loading().to_owned(),
                theme::font(text::CAPTION),
                p.text_faint,
            )
            .size()
            .x
    } else {
        0.0
    };

    ui.allocate_ui_with_layout(
        egui::vec2(width, PLAYBAR_H),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_size(egui::vec2(width, PLAYBAR_H));
            ui.spacing_mut().item_spacing.x = space::XS;
            let skip = |ui: &mut egui::Ui, icon, tip, target: Option<(i64, i64)>| {
                let clicked = icons::button(ui, icon, tip, target.is_some(), false).clicked();
                target
                    .filter(|_| clicked)
                    .map(|(from_unix, to_unix)| Msg::PlaybackPlay { from_unix, to_unix })
            };
            msgs.extend(skip(
                ui,
                Icon::ChevronLeft,
                i18n::playback_back_10(),
                bar.back,
            ));
            if toggle_button(ui, &bar).clicked() {
                msgs.extend(bar.toggle_msg(tl.position));
            }
            msgs.extend(skip(
                ui,
                Icon::ChevronRight,
                i18n::playback_forward_10(),
                bar.forward,
            ));
            if show_readout {
                if !compact {
                    ui.add_space(space::SM);
                }
                ui.label(
                    RichText::new(readout)
                        .font(mono())
                        .color(if tl.position.is_some() {
                            p.text
                        } else {
                            p.text_faint
                        }),
                )
                .on_hover_text(i18n::playback_segments_count(pb.segments.len()));
            }
            if tl.loading && ui.available_width() >= loading_w + space::XS + right_w {
                // Quiet: a muted hint, no spinner, no popup.
                ui.label(
                    RichText::new(i18n::playback_events_loading())
                        .font(theme::font(text::CAPTION))
                        .color(p.text_faint),
                );
            }

            let spacer = (ui.available_width() - right_w).max(0.0);
            if spacer > 0.0 {
                ui.add_space(spacer);
            }

            if pb.selection.is_some() {
                if !compact && let Some(range) = range {
                    ui.label(RichText::new(range).font(mono()).color(p.accent));
                }
                selection_actions(ui, pb, tl, wide, msgs);
                let extra = (if show_speed {
                    gap_sel_speed
                } else {
                    gap_speed_tools
                } - space::XS)
                    .max(0.0);
                if extra > 0.0 {
                    ui.add_space(extra);
                }
            } else if wide && !pb.segments.is_empty() {
                ui.label(
                    RichText::new(i18n::playback_select_hint())
                        .font(theme::font(text::CAPTION))
                        .color(p.text_faint),
                );
                let extra = (if show_speed {
                    gap_sel_speed
                } else {
                    gap_speed_tools
                } - space::XS)
                    .max(0.0);
                if extra > 0.0 {
                    ui.add_space(extra);
                }
            }

            if show_speed {
                speed_chips(ui, bar.speed, compact);
                let extra = (gap_speed_tools - space::XS).max(0.0);
                if extra > 0.0 {
                    ui.add_space(extra);
                }
            }

            // The selection has its own Save clip.
            msgs.extend(play_bar_tools(ui, pb, tl.tools, pb.selection.is_none()));
        },
    );
}

/// Refresh, Save picture and Save clip (when `clip` and the device can export), left to
/// right, as icon buttons.
fn play_bar_tools(
    ui: &mut egui::Ui,
    pb: &PlaybackState,
    tools: PlaybackTools,
    clip: bool,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    if icons::button(ui, Icon::Refresh, i18n::playback_refresh(), true, false).clicked() {
        msgs.push(Msg::PlaybackSelectDay {
            day: pb.day,
            day_start_unix: pb.day_start_unix,
        });
    }
    if icons::button(
        ui,
        Icon::Camera,
        i18n::playback_snapshot(),
        tools.snapshot,
        false,
    )
    .clicked()
    {
        msgs.push(Msg::PlaybackSnapshot);
    }
    if clip
        && let Some(enabled) = tools.export
        && icons::button(ui, Icon::Video, i18n::clip_export(), enabled, false).clicked()
    {
        msgs.push(Msg::OpenClipExport);
    }
    msgs
}

/// Play from start, Save clip and Clear for the selection, left to right; icons only when
/// the bar is narrow.
fn selection_actions(
    ui: &mut egui::Ui,
    pb: &PlaybackState,
    tl: &Timeline<'_>,
    wide: bool,
    msgs: &mut Vec<Msg>,
) {
    let play = play_selection(pb);
    let enabled = play.is_some() && !tl.clip_busy;
    let mut action = |ui: &mut egui::Ui, kind, icon, label: &str, on: bool, msg: Option<Msg>| {
        let clicked = if wide {
            theme::add_button(ui, theme::shown_kind(kind, on), label, on).clicked()
        } else {
            icons::button(ui, icon, label, on, false).clicked()
        };
        if clicked {
            msgs.extend(msg);
        }
    };
    action(
        ui,
        theme::ButtonKind::Primary,
        Icon::Play,
        i18n::playback_play_selection(),
        enabled,
        play,
    );
    if tl.clip_export {
        action(
            ui,
            theme::ButtonKind::Secondary,
            Icon::Video,
            i18n::clip_export(),
            !tl.clip_busy,
            Some(Msg::OpenClipExport),
        );
    }
    if icons::button(
        ui,
        Icon::Close,
        i18n::playback_clear_selection(),
        true,
        false,
    )
    .clicked()
    {
        msgs.push(Msg::PlaybackSelect(None));
    }
}

fn toggle_button_colors(p: &theme::Palette, enabled: bool, hovered: bool) -> (Color32, Color32) {
    match (enabled, hovered) {
        (true, true) => (p.accent_fill_hover, p.on_accent),
        (true, false) => (p.accent_fill, p.on_accent),
        (false, _) => (p.bg_hover, p.text_faint),
    }
}

/// The round pause/resume button (Hearth `.pp`).
fn toggle_button(ui: &mut egui::Ui, bar: &PlayBar) -> egui::Response {
    let p = theme::palette();
    let sense = if bar.toggle {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(PLAYBAR_H, PLAYBAR_H), sense);
    let tip = if bar.paused || !bar.toggle {
        i18n::playback_resume()
    } else {
        i18n::playback_pause()
    };
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, bar.toggle, tip));
    if ui.is_rect_visible(rect) {
        let (bg, fg) = toggle_button_colors(p, bar.toggle, resp.hovered());
        ui.painter()
            .circle_filled(rect.center(), PLAYBAR_H / 2.0, bg);
        let icon = if bar.toggle && !bar.paused {
            Icon::Pause
        } else {
            Icon::Play
        };
        let icon_rect = Rect::from_center_size(rect.center(), egui::vec2(18.0, 18.0));
        icons::paint(ui.painter(), icon_rect, icon, fg);
    }
    theme::paint_focus_ring(ui, &resp, radius::PILL);
    resp.on_hover_text(tip)
}

/// Fill, foreground and optional border of one speed chip. Keeps >= 4.5:1 contrast in both
/// themes and avoids banned pairs (such as `text_faint` on `bg_active` in dark mode).
fn speed_chip_colors(
    p: &theme::Palette,
    enabled: bool,
    selected: bool,
    hovered: bool,
) -> (Color32, Color32, Option<Color32>) {
    match (enabled, selected, hovered) {
        (true, true, true) => (p.accent_fill_hover, p.on_accent, None),
        (true, true, false) => (p.accent_fill, p.on_accent, None),
        (true, false, true) => (p.bg_active, p.text, None),
        (true, false, false) => (p.bg_rail, p.text, Some(p.border)),
        (false, true, _) => (p.bg_hover, p.text_muted, Some(p.border_strong)),
        (false, false, _) => (p.bg_panel, p.text_faint, Some(p.border)),
    }
}

/// The speed chips 0,5× 1× 2× 4× (only 1× when compact), laid out left to right inside a
/// radio group. Greyed with a tooltip while the source can't change speed.
fn speed_chips(ui: &mut egui::Ui, enabled: bool, compact: bool) {
    let p = theme::palette();
    let all = [i18n::playback_speed_half(), "1×", "2×", "4×"];
    let shown = if compact { &all[1..2] } else { &all[..] };
    ui.scope_builder(
        egui::UiBuilder::new()
            .accessibility_role(egui::Role::RadioGroup)
            .accessibility_label(i18n::playback_speed_group())
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            for &label in shown {
                let selected = label == "1×";
                let w = speed_chip_width(ui, label, compact);
                let sense = if enabled {
                    Sense::click()
                } else {
                    Sense::hover()
                };
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, CHIP_H), sense);
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::RadioButton, enabled, selected, label)
                });
                if ui.is_rect_visible(rect) {
                    let (bg, fg, border) = speed_chip_colors(p, enabled, selected, resp.hovered());
                    let r = egui::CornerRadius::same(radius::PILL);
                    ui.painter().rect_filled(rect, r, bg);
                    if let Some(edge) = border {
                        ui.painter().rect_stroke(
                            rect,
                            r,
                            Stroke::new(1.0, edge),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let galley = ui.painter().layout_no_wrap(label.to_owned(), mono(), fg);
                    ui.painter().galley(
                        Pos2::new(
                            rect.center().x - galley.size().x / 2.0,
                            rect.center().y - galley.size().y / 2.0,
                        ),
                        galley,
                        fg,
                    );
                    theme::paint_focus_ring(ui, &resp, radius::PILL);
                }
                if !enabled {
                    resp.on_hover_text(i18n::playback_speed_unsupported());
                }
            }
        },
    );
}

/// Width of the fade at a clipped end of a chip strip.
const STRIP_FADE_W: f32 = 28.0;

/// Which ends of a horizontal strip hide chips: `(left, right)`, from the scroll offset,
/// the content width and the visible width.
fn strip_fades(offset_x: f32, content_w: f32, view_w: f32) -> (bool, bool) {
    let hidden = content_w - view_w;
    if hidden <= 0.5 {
        return (false, false);
    }
    (offset_x > 0.5, offset_x < hidden - 0.5)
}

/// A horizontal chip strip that fades into the panel at each end that hides more chips,
/// so a cut chip reads as "more this way" (inspection item 15). The scroll bar stays for
/// the mouse; Tab still walks every chip.
fn chip_strip(ui: &mut egui::Ui, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    let out = egui::ScrollArea::horizontal()
        .id_salt(id)
        .auto_shrink([false, true])
        .show(ui, add);
    let view = out.inner_rect;
    let (left, right) = strip_fades(
        out.state.clamped_offset().x,
        out.content_size.x,
        view.width(),
    );
    let bg = theme::palette().bg_panel;
    let painter = ui.painter().with_clip_rect(view);
    if left {
        let r = Rect::from_x_y_ranges(view.left()..=view.left() + STRIP_FADE_W, view.y_range());
        theme::paint_edge_fade(&painter, r, bg, false);
    }
    if right {
        let r = Rect::from_x_y_ranges(view.right() - STRIP_FADE_W..=view.right(), view.y_range());
        theme::paint_edge_fade(&painter, r, bg, true);
    }
}

/// The recorded stretches as chips, the keyboard path to every recording when the day has
/// no alarms to jump to.
fn segment_chips(ui: &mut egui::Ui, pb: &PlaybackState, msgs: &mut Vec<Msg>) {
    let p = theme::palette();
    chip_strip(ui, "camdeck.playback.chips", |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            for &(s, e) in &pb.segments {
                let active = pb
                    .playing
                    .is_some_and(|(pf, pt)| pf >= s && pf < e && pt == e);
                let label = format!(
                    "{} – {}",
                    format_hm(s, pb.day_start_unix),
                    format_hm(e, pb.day_start_unix)
                );
                let fg = if active { p.on_accent } else { p.text };
                let galley = ui.painter().layout_no_wrap(label.clone(), mono(), fg);
                let pad_x = space::SM;
                let size = egui::vec2((2.0 * pad_x + galley.size().x).ceil(), CHIP_H);
                let (rect, chip_resp) = ui.allocate_exact_size(size, Sense::click());
                chip_resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, active, &label)
                });
                if ui.is_rect_visible(rect) {
                    let r = egui::CornerRadius::same(radius::PILL);
                    let bg = if active {
                        p.accent_fill
                    } else if chip_resp.hovered() {
                        p.bg_active
                    } else {
                        p.bg_hover
                    };
                    ui.painter().rect_filled(rect, r, bg);
                    if active {
                        ui.painter().rect_stroke(
                            rect,
                            r,
                            Stroke::new(1.0, p.accent),
                            egui::StrokeKind::Inside,
                        );
                    }
                    ui.painter().galley(
                        Pos2::new(
                            rect.center().x - galley.size().x / 2.0,
                            rect.center().y - galley.size().y / 2.0,
                        ),
                        galley,
                        fg,
                    );
                }
                theme::paint_focus_ring(ui, &chip_resp, radius::PILL);
                if chip_resp.clicked() {
                    msgs.push(Msg::PlaybackPlay {
                        from_unix: s,
                        to_unix: e,
                    });
                }
            }
        });
    });
}

/// One chip per alarm of the day: its kind's icon and time. The chip of the alarm being
/// watched is highlighted; alarms with no recording near them are disabled.
fn event_chips(
    ui: &mut egui::Ui,
    pb: &PlaybackState,
    events: &[(i64, EventKind)],
    msgs: &mut Vec<Msg>,
) {
    chip_strip(ui, "camdeck.playback.events", |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            for (t, kind) in events {
                let jump = jump_to_event(pb, *t);
                let active = pb.alarm_unix == Some(*t);
                let time = format_hm(*t, pb.day_start_unix);
                let resp = event_chip(ui, kind, &time, active, !jump.is_empty());
                if resp.clicked() {
                    msgs.extend(jump);
                }
            }
        });
    });
}

fn event_chip(
    ui: &mut egui::Ui,
    kind: &EventKind,
    time: &str,
    active: bool,
    enabled: bool,
) -> egui::Response {
    let p = theme::palette();
    let fg = if enabled { p.text } else { p.text_faint };
    let galley = ui.painter().layout_no_wrap(time.to_owned(), mono(), fg);
    let icon_side = 12.0;
    let pad = space::SM;
    let size = egui::vec2(pad + icon_side + space::XS + galley.size().x + pad, CHIP_H);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let label = format!("{} {time}", i18n::event_kind_label(kind));
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, active, &label));
    if ui.is_rect_visible(rect) {
        let r = egui::CornerRadius::same(radius::PILL);
        let bg = if active {
            p.accent_soft
        } else if enabled && resp.hovered() {
            p.bg_active
        } else {
            p.bg_hover
        };
        ui.painter().rect_filled(rect, r, bg);
        if active {
            ui.painter().rect_stroke(
                rect,
                r,
                Stroke::new(1.0, p.accent),
                egui::StrokeKind::Inside,
            );
        }
        let icon_rect = Rect::from_center_size(
            Pos2::new(rect.left() + pad + icon_side / 2.0, rect.center().y),
            egui::vec2(icon_side, icon_side),
        );
        let icon_fg = if enabled {
            event_color(kind)
        } else {
            p.text_faint
        };
        icons::paint(
            ui.painter(),
            icon_rect,
            icons::event_kind_icon(kind),
            icon_fg,
        );
        ui.painter().galley(
            Pos2::new(
                icon_rect.right() + space::XS,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            fg,
        );
    }
    theme::paint_focus_ring(ui, &resp, radius::PILL);
    resp.on_hover_text(label)
}

/// The recorded stretches and their legend swatch: the solid accent. At the mockup's
/// .55 opacity over the dark track a warm accent turned a dull maroon that was hard to
/// tell from the Person marker, and the swatch (over the panel, not the track) did not
/// match the band.
fn recorded_fill(p: &theme::Palette) -> Color32 {
    p.accent
}

/// Swatches for what the strip shows: recordings, people, other alarms and, when there are
/// any, cloud-only recordings. Laid out right to left; text drops to tooltips when compact.
fn legend(ui: &mut egui::Ui, pb: &PlaybackState, compact: bool) {
    let p = theme::palette();
    let mut items: Vec<(Color32, &str, Option<&str>)> = vec![
        (recorded_fill(p), i18n::playback_legend_recorded(), None),
        (p.danger, i18n::playback_legend_person(), None),
        (p.warning, i18n::playback_legend_other(), None),
    ];
    if !pb.cloud_segments.is_empty() {
        items.push((
            p.cloud_segment,
            i18n::playback_cloud_legend(),
            Some(i18n::playback_cloud_not_playable()),
        ));
    }
    ui.spacing_mut().item_spacing.x = space::XS;
    for (fill, name, note) in items.into_iter().rev() {
        let tip = note.map_or_else(|| name.to_owned(), |n| format!("{name}\n{n}"));
        if !compact {
            let label = ui.label(
                RichText::new(name)
                    .font(theme::font(text::CAPTION))
                    .color(p.text_muted),
            );
            if note.is_some() {
                label.on_hover_text(&tip);
            }
        }
        let (sw, swatch) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
        ui.painter()
            .rect_filled(sw, egui::CornerRadius::same(2), fill);
        if compact || note.is_some() {
            swatch.on_hover_text(tip);
        }
        ui.add_space(space::XS);
    }
}

/// Second `t` has a cloud recording but no SD one.
fn cloud_only_at(pb: &PlaybackState, t: i64) -> bool {
    covers(&pb.cloud_segments, t) && !covers(&pb.segments, t)
}

/// What a click at `fraction` of the track does: play the SD recording there, or say that
/// the cloud recording there can't play yet.
pub fn track_click(pb: &PlaybackState, fraction: f32) -> Option<Msg> {
    let f = f64::from(fraction.clamp(0.0, 1.0));
    let t = pb.day_start_unix + (f * DAY_SECS as f64).round() as i64;
    if cloud_only_at(pb, t) {
        return Some(cloud_not_playable());
    }
    seek_target_at(&pb.segments, pb.day_start_unix, fraction)
        .map(|(from_unix, to_unix)| Msg::PlaybackPlay { from_unix, to_unix })
}

/// Time ticks inside the strip along its bottom edge: a short line and the label to its
/// right. `track` is the whole day and `view` the part of it on screen.
fn paint_ticks(painter: &egui::Painter, track: Rect, view: Rect) {
    let p = theme::palette();
    let visible = (
        (view.left() - track.left()) / track.width(),
        (view.right() - track.left()) / track.width(),
    );
    for m in zoom::tick_minutes(track.width(), visible) {
        let x = track.left() + m as f32 / 1440.0 * track.width();
        if m > 0 {
            painter.vline(
                x,
                (track.bottom() - TICK_H)..=track.bottom(),
                Stroke::new(1.0, p.border_strong),
            );
        }
        painter.text(
            Pos2::new(x + 4.0, track.bottom() - TICK_H / 2.0),
            Align2::LEFT_CENTER,
            format!("{:02}:{:02}", m / 60, m % 60),
            mono(),
            p.text_muted,
        );
    }
}

/// Where an alarm at `t` is drawn on `track`: a [`MARKER_W`]-wide bar centred on its time.
pub fn marker_rect(track: Rect, day_start_unix: i64, t: i64) -> Rect {
    let f = ((t - day_start_unix) as f32 / DAY_SECS as f32).clamp(0.0, 1.0);
    let x = (track.left() + f * track.width()).clamp(
        track.left() + MARKER_W / 2.0,
        track.right() - MARKER_W / 2.0,
    );
    Rect::from_center_size(
        Pos2::new(x, track.top() + MARKER_TOP + MARKER_H / 2.0),
        egui::vec2(MARKER_W, MARKER_H),
    )
}

/// The recorded band for `[from, to]` on `track`.
pub fn band_rect(track: Rect, day_start_unix: i64, from: i64, to: i64) -> Rect {
    let (x0, x1) = segment_bar_x(track, day_start_unix, from, to);
    Rect::from_min_max(
        Pos2::new(x0, track.top() + BAND_TOP),
        Pos2::new(x1, track.top() + BAND_TOP + BAND_H),
    )
}

/// Paints the strip `view`; `track` is the 24-hour track under it, wider than `view` while zoomed.
fn paint_track(
    painter: &egui::Painter,
    view: Rect,
    track: Rect,
    pb: &PlaybackState,
    events: &[(i64, EventKind)],
    head: Option<i64>,
) {
    let p = theme::palette();
    let r = egui::CornerRadius::same(radius::MD);
    painter.rect_filled(view, r, p.bg_input);

    let bar_r = egui::CornerRadius::same(2);
    for (s, e) in cloud_only(&pb.segments, &pb.cloud_segments) {
        painter.rect_filled(
            band_rect(track, pb.day_start_unix, s, e),
            bar_r,
            p.cloud_segment,
        );
    }
    let band = recorded_fill(p);
    for &(s, e) in &pb.segments {
        painter.rect_filled(band_rect(track, pb.day_start_unix, s, e), bar_r, band);
    }

    // `.sel2`: the clip selection, else the playing range.
    if let Some((sf, st)) = pb.selection.or(pb.playing) {
        let (x0, x1) = segment_bar_x(track, pb.day_start_unix, sf, st);
        let sel = Rect::from_x_y_ranges(x0..=x1, track.y_range());
        painter.rect_filled(sel, 0.0, p.accent_soft);
        let edge = Stroke::new(2.0, p.accent);
        painter.vline(x0 + 1.0, track.y_range(), edge);
        painter.vline(x1 - 1.0, track.y_range(), edge);
        if pb.selection.is_some() {
            for x in [x0 + 1.0, x1 - 1.0] {
                let grip = Rect::from_center_size(
                    Pos2::new(x, track.top() + BAND_TOP + BAND_H / 2.0),
                    egui::vec2(GRIP_W, GRIP_H),
                );
                painter.rect_filled(grip, egui::CornerRadius::same(3), p.accent);
            }
        }
    }

    paint_ticks(painter, track, view);

    for (t, kind) in events {
        painter.rect_filled(
            marker_rect(track, pb.day_start_unix, *t),
            egui::CornerRadius::same(2),
            event_color(kind),
        );
    }

    if let Some(at) = head {
        let head_f = ((at - pb.day_start_unix) as f32 / DAY_SECS as f32).clamp(0.0, 1.0);
        let head_x = track.left() + head_f * track.width();
        painter.vline(head_x, track.y_range(), Stroke::new(2.0, p.text));
        let handle = Rect::from_center_size(
            Pos2::new(head_x, track.top() + HANDLE_H / 2.0),
            egui::vec2(HANDLE_W, HANDLE_H),
        );
        painter.rect_filled(handle, egui::CornerRadius::same(2), p.text);
    }

    painter.rect_stroke(
        view,
        r,
        Stroke::new(1.0, p.border),
        egui::StrokeKind::Inside,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pb(segments: Vec<(i64, i64)>, cloud: Vec<(i64, i64)>) -> PlaybackState {
        PlaybackState {
            device: DeviceId::new("cam"),
            day: (2026, 11, 24),
            day_start_unix: 0,
            status: PlaybackStatus::Ready,
            segments,
            playing: None,
            request_id: 1,
            cloud_segments: cloud,
            alarm_unix: None,
            paused: None,
            selection: None,
            open_gen: 0,
        }
    }

    #[test]
    fn cloud_only_subtracts_the_sd_recordings() {
        assert_eq!(cloud_only(&[], &[(10, 20)]), vec![(10, 20)]);
        assert_eq!(
            cloud_only(&[(0, 100)], &[(10, 20)]),
            Vec::<(i64, i64)>::new()
        );
        // SD in the middle splits the cloud range; unsorted and empty input is fine.
        assert_eq!(
            cloud_only(
                &[(40, 50), (14, 16), (30, 30)],
                &[(60, 70), (10, 20), (5, 5)]
            ),
            vec![(10, 14), (16, 20), (60, 70)]
        );
        // Overlap at either edge.
        assert_eq!(
            cloud_only(&[(0, 12), (18, 30)], &[(10, 20)]),
            vec![(12, 18)]
        );
        assert!(cloud_only(&[(1, 2)], &[]).is_empty());
    }

    #[test]
    fn a_click_on_cloud_only_time_explains_instead_of_playing() {
        let day = DAY_SECS as f32;
        let p = pb(vec![(0, 3600)], vec![(1800, 7200)]);
        // 01:30 is cloud-only.
        match track_click(&p, 5400.0 / day) {
            Some(Msg::Banner(b)) => assert_eq!(b.text, i18n::playback_cloud_not_playable()),
            other => panic!("banner expected, got {other:?}"),
        }
        // 00:40 has both: SD wins and plays.
        assert!(matches!(
            track_click(&p, 2400.0 / day),
            Some(Msg::PlaybackPlay { .. })
        ));
        // Nothing recorded far away: no cloud banner.
        assert!(!matches!(track_click(&p, 0.9), Some(Msg::Banner(_))));
    }

    #[test]
    fn tools_follow_capability_recordings_and_a_running_export() {
        let mut clip = crate::clip::ClipState::default();
        let mut p = pb(vec![(0, 60)], Vec::new());
        assert_eq!(playback_tools(&clip, &p, false).export, None);
        assert_eq!(playback_tools(&clip, &p, true).export, Some(true));
        assert!(!playback_tools(&clip, &p, true).snapshot);
        p.playing = Some((0, 60));
        assert!(playback_tools(&clip, &p, true).snapshot);
        // A paused stream has no picture to save.
        p.paused = Some(20);
        assert!(!playback_tools(&clip, &p, true).snapshot);
        p.paused = None;
        clip.job = Some(crate::clip::ClipJob {
            seq: 1,
            device: DeviceId::new("cam"),
            from_unix: 0,
            to_unix: 30,
            written: std::time::Duration::ZERO,
        });
        assert_eq!(playback_tools(&clip, &p, true).export, Some(false));
        clip.job = None;
        p.segments.clear();
        assert_eq!(playback_tools(&clip, &p, true).export, Some(false));
    }

    fn alarm(device: &str, at: i64, kind: EventKind) -> AlarmView {
        AlarmView {
            id: camdeck_core::ids::AlarmId::new(format!("a{at}")),
            device_id: DeviceId::new(device),
            camera_name: "Cam".into(),
            kind,
            at: std::time::UNIX_EPOCH + std::time::Duration::from_secs(at as u64),
            has_picture: false,
            read: false,
            detail: None,
        }
    }

    #[test]
    fn day_events_keeps_this_camera_and_day_oldest_first() {
        let (_, day) =
            day_of_time(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_780_000_000));
        let alarms = vec![
            // Newest first, as the notification centre keeps them.
            alarm("cam", day + 7200, EventKind::Motion),
            alarm("other", day + 5000, EventKind::Person),
            alarm("cam", day + 3600, EventKind::Person),
            alarm("cam", day + 3600, EventKind::Person),
            alarm("cam", day_end_unix(day), EventKind::Motion),
            alarm("cam", day - 1, EventKind::Motion),
        ];
        assert_eq!(
            day_events(&alarms, &DeviceId::new("cam"), day),
            vec![
                (day + 3600, EventKind::Person),
                (day + 7200, EventKind::Motion)
            ]
        );
    }

    #[test]
    fn people_are_red_and_other_alarms_amber() {
        assert!(event_is_person(&EventKind::Person));
        assert!(event_is_person(&EventKind::Face));
        assert!(!event_is_person(&EventKind::Motion));
        assert!(!event_is_person(&EventKind::Vehicle));
        let p = theme::palette();
        assert_eq!(event_color(&EventKind::Person), p.danger);
        assert_eq!(event_color(&EventKind::Pir), p.warning);
    }

    #[test]
    fn jump_to_event_remembers_the_alarm_and_plays_its_recording() {
        let p = pb(vec![(3600, 7200)], vec![]);
        let msgs = jump_to_event(&p, 4000);
        assert!(matches!(msgs[0], Msg::PlaybackAlarm(4000)));
        assert!(matches!(
            msgs[1],
            Msg::PlaybackPlay {
                from_unix: 3995,
                to_unix: 7200
            }
        ));
        // A gap within 5 minutes snaps to the recording; further away there is nothing.
        assert!(matches!(
            jump_to_event(&p, 3500)[1],
            Msg::PlaybackPlay {
                from_unix: 3600,
                to_unix: 7200
            }
        ));
        assert!(jump_to_event(&p, 20_000).is_empty());
    }

    #[test]
    fn strip_geometry_follows_the_hearth_timeline() {
        let track = Rect::from_min_size(Pos2::new(10.0, 100.0), egui::vec2(960.0, TRACK_H));
        // Recorded band: 16 points tall, 20 below the top, from 01:00 to 02:00.
        let band = band_rect(track, 0, 3600, 7200);
        assert_eq!(band.top(), 120.0);
        assert_eq!(band.height(), 16.0);
        assert_eq!(band.left(), 50.0);
        assert_eq!(band.right(), 90.0);
        // Marker: 4 x 40 centred on 12:00, 8 below the top.
        let m = marker_rect(track, 0, DAY_SECS / 2);
        assert_eq!(m.center().x, 490.0);
        assert_eq!((m.width(), m.height(), m.top()), (4.0, 40.0, 108.0));
        // Markers at the day's edges stay inside the strip.
        assert!(track.contains_rect(marker_rect(track, 0, 0)));
        assert!(track.contains_rect(marker_rect(track, 0, DAY_SECS)));
        // The band sits above the hour labels.
        assert!(band.bottom() <= track.bottom() - TICK_H);
    }

    #[test]
    fn the_bars_go_compact_below_a_width() {
        assert!(compact(400.0) && !compact(1280.0));
    }

    struct Fake;
    impl TileSource for Fake {
        fn view(&self, _id: &DeviceId) -> Option<camdeck_media::path::TileView> {
            None
        }
        fn take_frame(&self, _id: &DeviceId) -> Option<camdeck_core::frame::DecodedFrame> {
            None
        }
        fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
        fn set_target(&self, _id: &DeviceId, _size: TileSize) {}
        fn capabilities(&self, _id: &DeviceId) -> Option<camdeck_core::caps::Capabilities> {
            None
        }
        fn playback_via_cloud(&self, _id: &DeviceId) -> bool {
            true
        }
        fn clip_export(&self, _id: &DeviceId) -> bool {
            true
        }
    }

    /// A labelled accessibility node: label, bounds, enabled.
    type Node = (String, Rect, bool);

    /// Lays the header and timeline out at `width` and returns the header and timeline
    /// rects with the space each of them took, plus every labelled node of the last pass.
    fn lay_out(
        width: f32,
        mode: theme::ThemeMode,
        selection: Option<(i64, i64)>,
    ) -> ([(Rect, Rect); 2], Vec<Node>) {
        use camdeck_config::model::{CameraConfig, Config, Layout as GridLayout};
        use camdeck_core::ids::{PresetKey, ProviderId};
        let id = DeviceId::new("lan:0f8e2c4a");
        let dir = camdeck_config::paths::DataDir::resolve(
            Some("E:\\unused".into()),
            std::path::Path::new("E:\\unused"),
        );
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            id.clone(),
            "Cổng trước nhà, camera có tên rất dài để thử cắt chữ",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        let state = AppState::new(&dir, &cfg, GridLayout::default());
        let mut pb = pb(vec![(3600, 7200), (36_000, 39_600)], vec![(50_000, 60_000)]);
        pb.device = id;
        pb.day = (2020, 1, 1);
        pb.playing = Some((3600, 7200));
        pb.selection = selection;
        let events: Vec<(i64, EventKind)> = (0..40)
            .map(|i| {
                let kind = if i % 3 == 0 {
                    EventKind::Person
                } else {
                    EventKind::Motion
                };
                (3600 + i * 900, kind)
            })
            .collect();

        let ctx = egui::Context::default();
        theme::install(&ctx);
        theme::set_mode(mode);
        ctx.set_theme(match mode {
            theme::ThemeMode::Dark => egui::Theme::Dark,
            theme::ThemeMode::Light => egui::Theme::Light,
        });
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 600.0))),
            ..Default::default()
        };
        ctx.enable_accesskit();
        let mut areas = [(Rect::NOTHING, Rect::NOTHING); 2];
        let mut nodes = Vec::new();
        // Several passes a second apart, so animated parts (the chips' scrollbar sliding in)
        // reach their final size.
        for pass in 0..6 {
            let input = egui::RawInput {
                time: Some(f64::from(pass)),
                ..input.clone()
            };
            let mut frame = ctx.run_ui(input, |ui| {
                let full = ui.available_rect_before_wrap();
                let top = Rect::from_min_size(full.min, egui::vec2(full.width(), TOP_BAR_H));
                let h = timeline_height(ui.style());
                let bottom =
                    Rect::from_min_max(Pos2::new(full.left(), full.bottom() - h), full.max);
                let top_used = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(top), |ui| {
                        header(ui, top, &state, &pb, &Fake);
                    })
                    .response
                    .rect;
                let bottom_used = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(bottom), |ui| {
                        let tl = Timeline {
                            events: &events,
                            position: Some(4000),
                            bar: play_bar(&pb, false, Some(4000), false),
                            clip_export: true,
                            clip_busy: false,
                            tools: playback_tools(&state.clip, &pb, true),
                            loading: false,
                        };
                        timeline_panel(ui, bottom, &pb, &tl, &mut None);
                    })
                    .response
                    .rect;
                areas = [(top, top_used), (bottom, bottom_used)];
            });
            frame.textures_delta.clear();
            nodes = frame
                .platform_output
                .accesskit_update
                .map(|u| {
                    u.nodes
                        .iter()
                        .filter_map(|(_, n)| {
                            let b = n.bounds()?;
                            let r = Rect::from_min_max(
                                Pos2::new(b.x0 as f32, b.y0 as f32),
                                Pos2::new(b.x1 as f32, b.y1 as f32),
                            );
                            n.label().map(|l| (l.to_owned(), r, !n.is_disabled()))
                        })
                        .collect()
                })
                .unwrap_or_default();
        }
        theme::set_mode(theme::ThemeMode::Dark);
        (areas, nodes)
    }

    fn node<'a>(nodes: &'a [Node], label: &str) -> Option<&'a Node> {
        nodes.iter().find(|(l, _, _)| l == label)
    }

    #[test]
    fn playback_bars_fit_their_rects_from_narrow_to_4k() {
        for mode in [theme::ThemeMode::Dark, theme::ThemeMode::Light] {
            for width in [400.0, 800.0, 1280.0, 3840.0] {
                let (areas, nodes) = lay_out(width, mode, Some((3900, 4500)));
                for (rect, used) in areas {
                    assert!(
                        rect.expand(0.5).contains_rect(used),
                        "{width}: {used:?} spills out of {rect:?}"
                    );
                }
                let (top, bottom) = (areas[0].0, areas[1].0);
                let close = node(&nodes, i18n::pb_header_close()).expect("header close");
                assert!(top.contains_rect(close.1), "{width}: close {:?}", close.1);
                let playbar_labels = [
                    i18n::playback_back_10(),
                    i18n::playback_pause(),
                    i18n::playback_forward_10(),
                    i18n::playback_play_selection(),
                    i18n::clip_export(),
                    i18n::playback_clear_selection(),
                    i18n::playback_refresh(),
                    i18n::playback_snapshot(),
                ];
                let mut rects = Vec::new();
                for tool in playbar_labels {
                    let (_, r, _) = node(&nodes, tool).expect(tool);
                    assert!(bottom.contains_rect(*r), "{width}: {tool} at {r:?}");
                    rects.push((tool, *r));
                }
                for pair in rects.windows(2) {
                    assert!(
                        pair[0].1.right() <= pair[1].1.left() + 0.5,
                        "{width}: {} ({:?}) overlaps or is out of order with {} ({:?})",
                        pair[0].0,
                        pair[0].1,
                        pair[1].0,
                        pair[1].1
                    );
                }
            }
        }
    }

    #[test]
    fn the_play_bar_carries_picture_clip_and_refresh() {
        let (areas, nodes) = lay_out(1280.0, theme::ThemeMode::Light, None);
        let bottom = areas[1].0;
        for tool in [
            i18n::clip_export(),
            i18n::playback_snapshot(),
            i18n::playback_refresh(),
        ] {
            let (_, r, on) = node(&nodes, tool).expect(tool);
            assert!(bottom.contains_rect(*r), "{tool} sits in the play bar");
            assert!(*on, "{tool} is enabled while a range plays");
        }
        // The header has no tools of its own any more.
        let top = areas[0].0;
        for tool in [i18n::playback_snapshot(), i18n::playback_refresh()] {
            assert_eq!(
                nodes
                    .iter()
                    .filter(|(l, r, _)| l == tool && top.intersects(*r))
                    .count(),
                0
            );
        }
        // With a selection, its own Save clip is the only one.
        let (_, nodes) = lay_out(1280.0, theme::ThemeMode::Light, Some((3900, 4500)));
        let clips = nodes
            .iter()
            .filter(|(l, _, _)| l == i18n::clip_export())
            .count();
        assert_eq!(clips, 1);
    }

    #[test]
    fn a_chip_strip_fades_only_at_the_ends_that_hide_chips() {
        // Everything fits: no fade.
        assert_eq!(strip_fades(0.0, 300.0, 400.0), (false, false));
        // At the start of a long strip: fade on the right only.
        assert_eq!(strip_fades(0.0, 900.0, 400.0), (false, true));
        // In the middle: both ends.
        assert_eq!(strip_fades(200.0, 900.0, 400.0), (true, true));
        // Scrolled to the end: fade on the left only.
        assert_eq!(strip_fades(500.0, 900.0, 400.0), (true, false));
    }

    #[test]
    fn recorded_stretches_and_their_swatch_are_the_solid_accent() {
        for mode in [theme::ThemeMode::Dark, theme::ThemeMode::Light] {
            let p = theme::palette_for(mode);
            assert_eq!(recorded_fill(p), p.accent);
            assert_eq!(recorded_fill(p).a(), 255);
            assert_ne!(
                recorded_fill(p),
                p.danger,
                "recorded must not read as Person"
            );
        }
    }

    #[test]
    fn header_actions_map_to_playback_messages() {
        use playback_header::Source;
        assert!(matches!(
            header_msg(HeaderAction::Close),
            Some(Msg::ClosePlayback)
        ));
        assert!(matches!(
            header_msg(HeaderAction::SelectDay {
                day: (2026, 3, 9),
                day_start_unix: 42,
            }),
            Some(Msg::PlaybackSelectDay {
                day: (2026, 3, 9),
                day_start_unix: 42,
            })
        ));
        // Cloud recordings can't play yet: the same note as a click on a cloud-only stretch.
        let cloud = header_msg(HeaderAction::Source(Source::Cloud));
        match (cloud, track_click(&pb(vec![], vec![(0, 86_400)]), 0.5)) {
            (Some(Msg::Banner(a)), Some(Msg::Banner(b))) => assert_eq!(a, b),
            other => panic!("expected two banners, got {other:?}"),
        }
        assert!(header_msg(HeaderAction::Source(Source::Sd)).is_none());
    }

    #[test]
    fn header_input_shows_sd_and_the_days_cloud_recordings() {
        use playback_header::Source;
        let mut p = pb(vec![(10, 20)], vec![]);
        let i = header_input("Gate", &p, (2026, 12, 1), false, None);
        assert_eq!((i.camera, i.day, i.today), ("Gate", p.day, (2026, 12, 1)));
        assert_eq!(i.source, Source::Sd);
        assert!(i.sd && !i.cloud);
        assert_eq!(i.sd_hint, None);
        p.cloud_segments = vec![(30, 40)];
        let i = header_input("Gate", &p, (2026, 12, 1), true, None);
        assert!(i.cloud);
        assert_eq!(i.sd_hint, Some(i18n::playback_via_cloud_badge()));
    }

    fn caps(sd: bool, sd_card: Option<bool>) -> Option<PlaybackCaps> {
        Some(PlaybackCaps {
            sd,
            cloud: false,
            sd_card,
        })
    }

    #[test]
    fn the_header_lists_only_the_sources_the_camera_has() {
        let mut p = pb(vec![(10, 20)], vec![]);
        let lan = header_input("Gate", &p, (2026, 12, 1), false, caps(true, None));
        assert_eq!(
            lan.listed,
            playback_header::Listed {
                sd: true,
                cloud: false
            }
        );
        // A matching cloud device, or the day's cloud recordings, add the Cloud chip.
        let matched = header_input("Gate", &p, (2026, 12, 1), true, caps(true, None));
        assert_eq!(matched.listed, playback_header::Listed::BOTH);
        p.cloud_segments = vec![(30, 40)];
        let recorded = header_input("Gate", &p, (2026, 12, 1), false, caps(true, None));
        assert_eq!(recorded.listed, playback_header::Listed::BOTH);
    }

    #[test]
    fn sd_chip_disabled_when_camera_has_no_card() {
        let p = pb(vec![], vec![(30, 40)]);
        let i = header_input("Gate", &p, (2026, 12, 1), false, caps(true, Some(false)));
        assert!(!i.sd);
        assert_eq!(i.sd_card, Some(false));
        assert!(i.cloud);
    }

    #[test]
    fn sd_chip_enabled_when_unknown() {
        let p = pb(vec![], vec![]);
        for sd_card in [None, Some(true)] {
            let i = header_input("Gate", &p, (2026, 12, 1), false, caps(true, sd_card));
            assert!(i.sd, "{sd_card:?}");
            assert_eq!(i.sd_card, sd_card);
        }
    }

    #[test]
    fn empty_state_says_no_sd_card_when_card_is_known_absent() {
        assert_eq!(
            empty_texts(Some(false)),
            (i18n::playback_no_card_title(), None)
        );
        for sd_card in [None, Some(true)] {
            assert_eq!(
                empty_texts(sd_card),
                (
                    i18n::playback_empty_title(),
                    Some(i18n::playback_empty_detail())
                )
            );
        }
        assert_ne!(i18n::playback_no_card_title(), i18n::playback_empty_title());
    }

    #[test]
    fn the_card_state_comes_from_the_camera_capabilities() {
        struct Caps(Option<camdeck_core::caps::Capabilities>);
        impl TileSource for Caps {
            fn view(&self, _id: &DeviceId) -> Option<camdeck_media::path::TileView> {
                None
            }
            fn take_frame(&self, _id: &DeviceId) -> Option<camdeck_core::frame::DecodedFrame> {
                None
            }
            fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
            fn set_target(&self, _id: &DeviceId, _size: TileSize) {}
            fn capabilities(&self, _id: &DeviceId) -> Option<camdeck_core::caps::Capabilities> {
                self.0.clone()
            }
        }
        let with_card = |sd_card: Option<bool>| {
            Caps(Some(camdeck_core::caps::Capabilities {
                playback: Some(camdeck_core::caps::PlaybackCaps {
                    sd: true,
                    cloud: false,
                    sd_card,
                }),
                ..camdeck_core::caps::Capabilities::default()
            }))
        };
        let id = DeviceId::new("cam");
        assert_eq!(sd_card_of(&with_card(Some(false)), &id), Some(false));
        assert_eq!(sd_card_of(&with_card(Some(true)), &id), Some(true));
        assert_eq!(sd_card_of(&with_card(None), &id), None);
        assert_eq!(sd_card_of(&Caps(None), &id), None);
    }

    #[test]
    fn the_clock_counts_decoded_frames_from_the_range_start() {
        let mut p = pb(vec![(100, 200)], vec![]);
        let mut clock = PlayClock::default();
        assert_eq!(clock.position(&p), None);
        p.playing = Some((100, 200));
        p.open_gen = 1;
        clock.on_open(&p);
        // No frame yet: the start of the range.
        assert_eq!(clock.position(&p), Some(100));
        clock.on_frame(50.0);
        clock.on_frame(57.9);
        assert_eq!(clock.position(&p), Some(107));
        // Never past the end of the range.
        clock.on_frame(500.0);
        assert_eq!(clock.position(&p), Some(200));
        // Paused: where the user paused, whatever the frames said.
        p.paused = Some(130);
        assert_eq!(clock.position(&p), Some(130));
        p.paused = None;
        // A seek starts the count over; frames of the same open keep counting.
        p.playing = Some((150, 200));
        p.open_gen = 2;
        clock.on_open(&p);
        assert_eq!(clock.position(&p), Some(150));
        clock.on_frame(600.0);
        clock.on_open(&p);
        clock.on_frame(602.0);
        assert_eq!(clock.position(&p), Some(152));
        // Reopening the same range starts over too.
        p.open_gen = 3;
        clock.on_open(&p);
        assert_eq!(clock.position(&p), Some(150));
        // A frame of no range counts for nothing.
        let mut idle = PlayClock::default();
        idle.on_frame(1.0);
        assert_eq!(idle, PlayClock::default());
    }

    /// The messages `play_keys` makes for one frame of `events`, after a text field that
    /// has keyboard focus when `typing`.
    fn keys_msgs(events: Vec<egui::Event>, typing: bool) -> Vec<Msg> {
        keys_msgs_over(vec![events], typing)
    }

    /// The messages `play_keys` makes over several frames, one `Vec` of events each.
    fn keys_msgs_over(frames: Vec<Vec<egui::Event>>, typing: bool) -> Vec<Msg> {
        let mut p = pb(vec![(100, 200)], vec![]);
        p.playing = Some((100, 200));
        let bar = play_bar(&p, false, Some(150), false);
        let ctx = egui::Context::default();
        let mut text = String::new();
        let mut msgs = Vec::new();
        for (pass, events) in std::iter::once(vec![]).chain(frames).enumerate() {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            theme::run_headless(&ctx, input, |ui| {
                let field = ui.text_edit_singleline(&mut text);
                if typing && pass == 0 {
                    field.request_focus();
                }
                if pass > 0 {
                    msgs.extend(play_keys(ui.ctx(), &bar, Some(150)));
                }
            });
        }
        msgs
    }

    fn key(key: egui::Key, pressed: bool, repeat: bool) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn play_keys_pause_and_skip_once_per_press() {
        use egui::Key::{ArrowLeft, ArrowRight, Space};
        let msgs = keys_msgs(vec![key(Space, true, false)], false);
        assert!(
            matches!(msgs.as_slice(), [Msg::PlaybackPause(150)]),
            "{msgs:?}"
        );
        let msgs = keys_msgs(vec![key(ArrowLeft, true, false)], false);
        assert!(
            matches!(
                msgs.as_slice(),
                [Msg::PlaybackPlay {
                    from_unix: 140,
                    to_unix: 200
                }]
            ),
            "{msgs:?}"
        );
        // A held arrow jumps once: its repeats in later frames open nothing.
        let press = key(ArrowRight, true, false);
        let repeat = key(ArrowRight, true, true);
        let msgs = keys_msgs_over(
            vec![
                vec![press],
                vec![repeat.clone()],
                vec![repeat.clone(), repeat],
            ],
            false,
        );
        assert!(
            matches!(
                msgs.as_slice(),
                [Msg::PlaybackPlay {
                    from_unix: 160,
                    to_unix: 200
                }]
            ),
            "{msgs:?}"
        );
        // Several presses in one frame: only the last opens.
        let msgs = keys_msgs(
            vec![
                key(ArrowLeft, true, false),
                key(ArrowLeft, false, false),
                key(ArrowRight, true, false),
            ],
            false,
        );
        assert!(
            matches!(
                msgs.as_slice(),
                [Msg::PlaybackPlay {
                    from_unix: 160,
                    to_unix: 200
                }]
            ),
            "{msgs:?}"
        );
    }

    #[test]
    fn play_keys_do_nothing_while_a_text_field_has_focus() {
        use egui::Key::{ArrowLeft, ArrowRight, Space};
        for k in [Space, ArrowLeft, ArrowRight] {
            let msgs = keys_msgs(vec![key(k, true, false)], true);
            assert!(msgs.is_empty(), "{k:?}: {msgs:?}");
            assert!(
                !keys_msgs(vec![key(k, true, false)], false).is_empty(),
                "{k:?}"
            );
        }
    }

    #[test]
    fn a_drag_far_from_any_recording_keeps_the_selection() {
        let mut p = pb(vec![(3600, 7200)], vec![]);
        p.selection = Some((4000, 4500));
        // From 20:00, hours from the only recording.
        let msgs = drag_on_track(&p, 72_000, 75_000);
        assert!(msgs.is_empty(), "{msgs:?}");
    }

    #[test]
    fn skips_stay_on_recorded_time() {
        let segs = [(100, 200), (300, 400)];
        assert_eq!(skip_back(&segs, 150), Some((140, 200)));
        // In the first seconds of a recording: its start; at its start: the one before.
        assert_eq!(skip_back(&segs, 305), Some((300, 400)));
        assert_eq!(skip_back(&segs, 300), Some((190, 200)));
        assert_eq!(skip_back(&segs, 250), Some((190, 200)));
        assert_eq!(skip_back(&segs, 100), None);
        assert_eq!(skip_back(&[(100, 105)], 300), Some((100, 105)));
        assert_eq!(skip_forward(&segs, 150), Some((160, 200)));
        // Into the gap: the next recording; past the last one: nothing.
        assert_eq!(skip_forward(&segs, 195), Some((300, 400)));
        assert_eq!(skip_forward(&segs, 395), None);
        assert_eq!(skip_forward(&[], 0), None);
    }

    #[test]
    fn the_play_bar_works_only_while_a_range_is_open() {
        let mut p = pb(vec![(100, 200), (300, 400)], vec![]);
        let idle = play_bar(&p, false, None, true);
        assert_eq!(
            idle,
            PlayBar {
                toggle: false,
                paused: false,
                back: None,
                forward: None,
                speed: false,
            }
        );
        assert!(idle.toggle_msg(Some(150)).is_none());

        p.playing = Some((150, 200));
        let bar = play_bar(&p, false, Some(150), false);
        assert!(bar.toggle && !bar.paused && !bar.speed);
        assert_eq!(bar.back, Some((140, 200)));
        assert_eq!(bar.forward, Some((160, 200)));
        assert!(matches!(
            bar.toggle_msg(Some(150)),
            Some(Msg::PlaybackPause(150))
        ));
        assert!(bar.toggle_msg(None).is_none());
        // Speed only when the source can change it.
        assert!(play_bar(&p, false, Some(150), true).speed);

        // Saving a clip or still loading: everything greyed.
        let busy = play_bar(&p, true, Some(150), true);
        assert!(!busy.toggle && busy.back.is_none() && busy.forward.is_none() && !busy.speed);
        p.status = PlaybackStatus::Loading;
        assert!(!play_bar(&p, false, Some(150), true).toggle);
        p.status = PlaybackStatus::Ready;

        // Paused: the button resumes, and the skips start from the paused position.
        p.paused = Some(170);
        let bar = play_bar(&p, false, Some(170), false);
        assert!(bar.paused);
        assert!(matches!(
            bar.toggle_msg(Some(170)),
            Some(Msg::PlaybackResume)
        ));
        assert_eq!(bar.forward, Some((180, 200)));
    }

    #[test]
    fn pointer_x_maps_to_the_time_of_day() {
        let track = Rect::from_min_size(Pos2::new(100.0, 0.0), egui::vec2(864.0, TRACK_H));
        assert_eq!(time_at_x(track, 1000, 100.0), 1000);
        assert_eq!(time_at_x(track, 1000, 532.0), 1000 + DAY_SECS / 2);
        assert_eq!(time_at_x(track, 1000, 101.0), 1100);
        // Outside the strip: clamped to the day.
        assert_eq!(time_at_x(track, 1000, 0.0), 1000);
        assert_eq!(time_at_x(track, 1000, 2000.0), 1000 + DAY_SECS);
    }

    #[test]
    fn a_drag_selects_inside_one_recording() {
        let segs = [(1000, 2000), (3000, 5000)];
        assert_eq!(drag_selection(&segs, 1200, 1500), Some((1200, 1500)));
        assert_eq!(drag_selection(&segs, 1500, 1200), Some((1200, 1500)));
        // Clamped to the recording at the anchor, even when the pointer crosses a gap.
        assert_eq!(drag_selection(&segs, 1800, 3500), Some((1800, 2000)));
        // Starting just outside a recording snaps onto it.
        assert_eq!(drag_selection(&segs, 990, 1100), Some((1000, 1100)));
        // Far from any recording, or shorter than a second: nothing.
        assert_eq!(drag_selection(&segs, 2500, 2600), None);
        assert_eq!(drag_selection(&segs, 1200, 1200), None);
        // At most one clip long, from the anchor.
        let max = crate::clip::MAX_CLIP_SECS;
        assert_eq!(drag_selection(&segs, 3100, 4900), Some((3100, 3100 + max)));
        assert_eq!(drag_selection(&segs, 4900, 3100), Some((4900 - max, 4900)));
    }

    #[test]
    fn a_press_on_an_edge_grabs_it() {
        let track = Rect::from_min_size(Pos2::ZERO, egui::vec2(864.0, TRACK_H));
        // 100 s per point: the selection spans x 10..20.
        let sel = (1000, 2000);
        assert_eq!(hit_handle(track, 0, sel, 11.0), Some(2000));
        assert_eq!(hit_handle(track, 0, sel, 19.0), Some(1000));
        assert_eq!(hit_handle(track, 0, sel, 40.0), None);
    }

    #[test]
    fn esc_clears_the_selection_before_closing() {
        let mut p = pb(vec![(0, 100)], vec![]);
        assert!(matches!(escape_msg(&p), Msg::ClosePlayback));
        p.selection = Some((10, 20));
        assert!(matches!(escape_msg(&p), Msg::PlaybackSelect(None)));
    }

    #[test]
    fn play_selection_starts_at_its_first_second() {
        let mut p = pb(vec![(0, 100), (200, 300)], vec![]);
        assert!(play_selection(&p).is_none());
        p.selection = Some((210, 250));
        assert!(matches!(
            play_selection(&p),
            Some(Msg::PlaybackPlay {
                from_unix: 210,
                to_unix: 300
            })
        ));
    }

    /// Drags on an 8640-point strip (10 s a point) from time `from` to time `to` and returns
    /// the messages it sent.
    fn drag_on_track(p: &PlaybackState, from: i64, to: i64) -> Vec<Msg> {
        let ctx = egui::Context::default();
        let width = 8640.0;
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(9000.0, 400.0));
        let mut track = Rect::NOTHING;
        let mut anchor = None;
        let mut msgs = Vec::new();
        let mut events: Vec<Vec<egui::Event>> = vec![vec![]];
        let x = |t: i64, track: Rect| track.left() + t as f32 / 10.0;
        for pass in 0..6 {
            if pass == 1 {
                let at = Pos2::new(x(from, track), track.center().y);
                events.push(vec![
                    egui::Event::PointerMoved(at),
                    egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
                let mid = Pos2::new((x(from, track) + x(to, track)) / 2.0, at.y);
                events.push(vec![egui::Event::PointerMoved(mid)]);
                let end = Pos2::new(x(to, track), at.y);
                events.push(vec![egui::Event::PointerMoved(end)]);
                events.push(vec![egui::Event::PointerButton {
                    pos: end,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }]);
                events.push(vec![]);
            }
            let input = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(pass as f64 * 0.1),
                events: events[pass].clone(),
                ..Default::default()
            };
            theme::run_headless(&ctx, input, |ui| {
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(width, TRACK_H), Sense::click_and_drag());
                track = rect;
                msgs.extend(track_drag(ui, &resp, rect, p, &mut anchor));
            });
        }
        assert_eq!(anchor, None, "the drag ended");
        msgs
    }

    #[test]
    fn dragging_on_the_strip_selects_and_moves_an_edge() {
        let mut p = pb(vec![(3600, 7200)], vec![]);
        let msgs = drag_on_track(&p, 4000, 4500);
        assert!(
            matches!(msgs.last(), Some(Msg::PlaybackSelect(Some((4000, 4500))))),
            "{msgs:?}"
        );
        // A drag from the left edge moves it and keeps the right one.
        p.selection = Some((4000, 4500));
        let msgs = drag_on_track(&p, 4000, 4200);
        assert!(
            matches!(msgs.last(), Some(Msg::PlaybackSelect(Some((4200, 4500))))),
            "{msgs:?}"
        );
    }

    /// How long a frame of the video status asks to wait before the next one.
    fn status_repaint_delay(p: &PlaybackState, picture: bool) -> std::time::Duration {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut delay = std::time::Duration::ZERO;
        for _ in 0..6 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(640.0, 360.0));
                let mut w = 0.0;
                video_status(ui, rect, p, &Fake, picture, &mut w);
            });
            out.textures_delta.clear();
            delay = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        }
        delay
    }

    #[test]
    fn a_paused_view_asks_for_no_repaints() {
        let mut p = pb(vec![(0, 100)], vec![]);
        p.playing = Some((0, 100));
        p.paused = Some(40);
        assert_eq!(status_repaint_delay(&p, true), std::time::Duration::MAX);
        // Loading and waiting for picture use a static icon, not a spinner.
        p.paused = None;
        p.status = PlaybackStatus::Loading;
        assert_eq!(status_repaint_delay(&p, false), std::time::Duration::MAX);
        p.status = PlaybackStatus::Ready;
        assert_eq!(status_repaint_delay(&p, false), std::time::Duration::MAX);
    }

    #[test]
    fn toggle_button_hover_uses_accent_fill_hover_with_aa_contrast() {
        use camdeck_config::model::AccentPref;
        for accent in [AccentPref::Blue, AccentPref::Rose] {
            theme::set_accent(accent);
            for mode in [theme::ThemeMode::Dark, theme::ThemeMode::Light] {
                let p = theme::palette_for(mode);
                let (bg, fg) = toggle_button_colors(p, true, true);
                assert_eq!(
                    (bg, fg),
                    (p.accent_fill_hover, p.on_accent),
                    "{accent:?} {mode:?}"
                );
                assert!(
                    theme::contrast(fg, bg) >= 4.5,
                    "{accent:?} {mode:?}: contrast {}",
                    theme::contrast(fg, bg)
                );
                assert_eq!(
                    toggle_button_colors(p, true, false),
                    (p.accent_fill, p.on_accent)
                );
                assert_eq!(
                    toggle_button_colors(p, false, true),
                    (p.bg_hover, p.text_faint)
                );
            }
        }
        theme::set_accent(AccentPref::Blue);
    }

    #[test]
    fn state_card_places_secondary_before_primary() {
        let mut p = pb(vec![], vec![]);
        p.status = PlaybackStatus::Failed("boom".into());
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        let mut nodes = std::collections::HashMap::new();
        let mut focused = Vec::new();
        let mut w = 0.0;
        for pass in 0..4 {
            let events = if pass >= 2 {
                vec![key(egui::Key::Tab, true, false)]
            } else {
                vec![]
            };
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(640.0, 360.0))),
                    events,
                    time: Some(pass as f64 * 0.1),
                    ..Default::default()
                },
                |ui| {
                    let rect = ui.available_rect_before_wrap();
                    video_status(ui, rect, &p, &Fake, false, &mut w);
                },
            );
            out.textures_delta.clear();
            if let Some(u) = out.platform_output.accesskit_update {
                let focus = u.focus;
                for (id, n) in u.nodes {
                    nodes.insert(id, n);
                }
                if pass >= 2
                    && let Some(n) = nodes.get(&focus)
                    && let (Some(l), Some(b)) = (n.label(), n.bounds())
                {
                    let r = Rect::from_min_max(
                        Pos2::new(b.x0 as f32, b.y0 as f32),
                        Pos2::new(b.x1 as f32, b.y1 as f32),
                    );
                    focused.push((l.to_owned(), r));
                }
            }
        }
        assert_eq!(
            focused.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(),
            vec![i18n::playback_back_to_live(), i18n::retry()],
            "Secondary should precede Primary in Tab order: {focused:?}"
        );
        assert!(
            focused[0].1.left() < focused[1].1.left(),
            "Secondary should sit left of Primary: {:?} vs {:?}",
            focused[0].1,
            focused[1].1
        );
    }

    #[test]
    fn paint_rounded_video_clips_vertices_inside_tile_radius() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(320.0, 180.0));
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ui| {
                paint_rounded_video(ui.painter(), rect, rect, egui::TextureId::Managed(0));
            },
        );
        out.textures_delta.clear();
        let meshes: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Mesh(m) => Some(m),
                _ => None,
            })
            .collect();
        assert!(!meshes.is_empty(), "expected a video mesh");
        let r = f32::from(radius::TILE);
        let centers = [
            Pos2::new(rect.left() + r, rect.top() + r),
            Pos2::new(rect.right() - r, rect.top() + r),
            Pos2::new(rect.left() + r, rect.bottom() - r),
            Pos2::new(rect.right() - r, rect.bottom() - r),
        ];
        for mesh in meshes {
            assert!(!mesh.vertices.is_empty());
            for v in &mesh.vertices {
                let p = v.pos;
                let in_left = p.x < rect.left() + r;
                let in_right = p.x > rect.right() - r;
                let in_top = p.y < rect.top() + r;
                let in_bottom = p.y > rect.bottom() - r;
                let corner = match (in_left, in_right, in_top, in_bottom) {
                    (true, _, true, _) => Some(centers[0]),
                    (_, true, true, _) => Some(centers[1]),
                    (true, _, _, true) => Some(centers[2]),
                    (_, true, _, true) => Some(centers[3]),
                    _ => None,
                };
                if let Some(c) = corner {
                    let dist = p.distance(c);
                    assert!(
                        dist <= r + 1.5,
                        "vertex {p:?} pokes outside radius::TILE corner arc (dist={dist}, r={r})"
                    );
                }
            }
        }
    }

    #[test]
    fn playback_chips_and_track_accessibility_and_height() {
        use eframe::egui::accesskit::{Role, Toggled};

        let run_panel = |events: &[(i64, EventKind)], alarm_unix: Option<i64>| {
            let mut p = pb(vec![(3600, 7200), (36_000, 39_600)], vec![]);
            p.playing = Some((3600, 7200));
            p.alarm_unix = alarm_unix;
            let ctx = egui::Context::default();
            theme::install(&ctx);
            ctx.enable_accesskit();
            let mut all_nodes = std::collections::HashMap::new();
            for pass in 0..3 {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            egui::vec2(1280.0, 400.0),
                        )),
                        time: Some(f64::from(pass)),
                        ..Default::default()
                    },
                    |ui| {
                        let rect = Rect::from_min_size(
                            Pos2::ZERO,
                            egui::vec2(1280.0, timeline_height(ui.style())),
                        );
                        let tl = Timeline {
                            events,
                            position: Some(4000),
                            bar: play_bar(&p, false, Some(4000), false),
                            clip_export: true,
                            clip_busy: false,
                            tools: PlaybackTools {
                                snapshot: true,
                                export: Some(true),
                            },
                            loading: false,
                        };
                        timeline_panel(ui, rect, &p, &tl, &mut None);
                    },
                );
                out.textures_delta.clear();
                if let Some(u) = out.platform_output.accesskit_update {
                    for (id, n) in u.nodes {
                        all_nodes.insert(id, n);
                    }
                }
            }
            all_nodes
        };

        // 1. With events: speed_chips, event_chip, and timeline track slider.
        let events = vec![(4000, EventKind::Person), (37_000, EventKind::Motion)];
        let nodes = run_panel(&events, Some(4000));
        let min_h = theme::size::BUTTON_H_SM;

        assert!(
            nodes.values().any(|n| {
                n.role() == Role::RadioGroup && n.label() == Some(i18n::playback_speed_group())
            }),
            "speed chips should sit inside a labelled RadioGroup"
        );
        for &lbl in &[i18n::playback_speed_half(), "1×", "2×", "4×"] {
            let n = nodes
                .values()
                .find(|n| n.label() == Some(lbl))
                .unwrap_or_else(|| panic!("missing speed chip {lbl}"));
            let b = n.bounds().expect("bounds");
            assert!(
                (b.y1 - b.y0) as f32 >= min_h - 0.5,
                "speed chip {lbl} height {}",
                b.y1 - b.y0
            );
            assert_eq!(n.role(), Role::RadioButton, "speed chip {lbl} role");
            assert!(n.is_disabled(), "speed chip {lbl} disabled");
            let want = if lbl == "1×" {
                Some(Toggled::True)
            } else {
                Some(Toggled::False)
            };
            assert_eq!(n.toggled(), want, "speed chip {lbl} toggled");
        }

        let active_ev_label = format!("{} {}", i18n::event_kind_label(&EventKind::Person), "01:06");
        let inactive_ev_label =
            format!("{} {}", i18n::event_kind_label(&EventKind::Motion), "10:16");
        let active_ev = nodes
            .values()
            .find(|n| n.label() == Some(active_ev_label.as_str()))
            .expect("active event chip");
        assert!(
            (active_ev.bounds().unwrap().y1 - active_ev.bounds().unwrap().y0) as f32 >= min_h - 0.5
        );
        assert_eq!(active_ev.toggled(), Some(Toggled::True));
        let inactive_ev = nodes
            .values()
            .find(|n| n.label() == Some(inactive_ev_label.as_str()))
            .expect("inactive event chip");
        assert_eq!(inactive_ev.toggled(), Some(Toggled::False));

        let slider = nodes
            .values()
            .find(|n| n.role() == Role::Slider)
            .expect("timeline track should expose Role::Slider");
        assert!(!slider.is_disabled());
        assert_eq!(slider.min_numeric_value(), Some(0.0));
        assert_eq!(slider.max_numeric_value(), Some(DAY_SECS as f64));
        assert_eq!(slider.numeric_value_step(), Some(SKIP_SECS as f64));
        assert_eq!(slider.numeric_value(), Some(4000.0));
        assert_eq!(slider.value(), Some(format_hms(4000, 0).as_str()));

        // 2. Without events: segment_chips height and toggled state.
        let nodes = run_panel(&[], None);
        let active_seg = nodes
            .values()
            .find(|n| n.label() == Some("01:00 – 02:00"))
            .expect("active segment chip");
        assert!(
            (active_seg.bounds().unwrap().y1 - active_seg.bounds().unwrap().y0) as f32
                >= min_h - 0.5
        );
        assert_eq!(active_seg.toggled(), Some(Toggled::True));
        let inactive_seg = nodes
            .values()
            .find(|n| n.label() == Some("10:00 – 11:00"))
            .expect("inactive segment chip");
        assert_eq!(inactive_seg.toggled(), Some(Toggled::False));
    }

    #[test]
    fn timeline_track_keyboard_control_and_slider_value() {
        use eframe::egui::accesskit::Role;
        use egui::Key::{ArrowLeft, ArrowRight, End, Home, Tab};

        let day = 1_700_000_000;
        let run_key = |segments: Vec<(i64, i64)>,
                       position: Option<i64>,
                       focus_slider: bool,
                       k: egui::Key|
         -> (Vec<Msg>, std::collections::HashMap<_, _>) {
            let mut p = pb(segments, vec![]);
            p.day_start_unix = day;
            p.playing = p.segments.first().copied();
            let ctx = egui::Context::default();
            theme::install(&ctx);
            ctx.enable_accesskit();
            let mut all_nodes = std::collections::HashMap::new();
            let mut pass = 0usize;

            let mut step = |events: Vec<egui::Event>| -> (Vec<Msg>, Option<Role>) {
                let mut msgs = Vec::new();
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            egui::vec2(1280.0, 400.0),
                        )),
                        events,
                        time: Some(pass as f64 * 0.1),
                        ..Default::default()
                    },
                    |ui| {
                        let rect = Rect::from_min_size(
                            Pos2::ZERO,
                            egui::vec2(1280.0, timeline_height(ui.style())),
                        );
                        let tl = Timeline {
                            events: &[],
                            position,
                            bar: play_bar(&p, false, position, false),
                            clip_export: true,
                            clip_busy: false,
                            tools: PlaybackTools {
                                snapshot: true,
                                export: Some(true),
                            },
                            loading: false,
                        };
                        msgs = timeline_panel(ui, rect, &p, &tl, &mut None);
                    },
                );
                pass += 1;
                out.textures_delta.clear();
                let mut focused_role = None;
                if let Some(u) = out.platform_output.accesskit_update {
                    let focus = u.focus;
                    for (id, n) in u.nodes {
                        all_nodes.insert(id, n);
                    }
                    focused_role = all_nodes.get(&focus).map(|n| n.role());
                }
                (msgs, focused_role)
            };

            // Settle initial layout.
            step(vec![]);
            let (_, mut focused_role) = step(vec![]);
            if focus_slider {
                for _ in 0..20 {
                    if focused_role == Some(Role::Slider) {
                        break;
                    }
                    focused_role = step(vec![key(Tab, true, false)]).1;
                }
                assert_eq!(
                    focused_role,
                    Some(Role::Slider),
                    "Tab should reach the timeline slider"
                );
            }
            let (msgs, _) = step(vec![key(k, true, false)]);
            (msgs, all_nodes)
        };

        let segs = vec![(day + 3600, day + 7200), (day + 36_000, day + 39_600)];

        // Focused with a current position: Left/Right skip 10s, Home/End jump to ends.
        let (msgs, nodes) = run_key(segs.clone(), Some(day + 4000), true, ArrowLeft);
        assert!(
            matches!(
                msgs.as_slice(),
                [Msg::PlaybackPlay { from_unix, to_unix }]
                    if *from_unix == day + 3990 && *to_unix == day + 7200
            ),
            "ArrowLeft: {msgs:?}"
        );
        let slider = nodes
            .values()
            .find(|n| n.role() == Role::Slider)
            .expect("slider node");
        assert_eq!(slider.min_numeric_value(), Some(0.0));
        assert_eq!(slider.max_numeric_value(), Some(DAY_SECS as f64));
        assert_eq!(slider.numeric_value_step(), Some(SKIP_SECS as f64));
        assert_eq!(slider.numeric_value(), Some(4000.0));
        assert_eq!(slider.value(), Some(format_hms(day + 4000, day).as_str()));

        let (msgs, _) = run_key(segs.clone(), Some(day + 4000), true, ArrowRight);
        assert!(
            matches!(
                msgs.as_slice(),
                [Msg::PlaybackPlay { from_unix, to_unix }]
                    if *from_unix == day + 4010 && *to_unix == day + 7200
            ),
            "ArrowRight: {msgs:?}"
        );
        let (msgs, _) = run_key(segs.clone(), Some(day + 4000), true, Home);
        assert!(
            matches!(
                msgs.as_slice(),
                [Msg::PlaybackPlay { from_unix, to_unix }]
                    if *from_unix == day + 3600 && *to_unix == day + 7200
            ),
            "Home: {msgs:?}"
        );
        let (msgs, _) = run_key(segs.clone(), Some(day + 4000), true, End);
        assert!(
            matches!(
                msgs.as_slice(),
                [Msg::PlaybackPlay { from_unix, to_unix }]
                    if *from_unix == day + 39_590 && *to_unix == day + 39_600
            ),
            "End: {msgs:?}"
        );

        // Focused with no current position: Left -> end, Right -> home, AccessKit falls back cleanly.
        let (msgs, nodes) = run_key(segs.clone(), None, true, ArrowRight);
        assert!(
            matches!(
                msgs.as_slice(),
                [Msg::PlaybackPlay { from_unix, to_unix }]
                    if *from_unix == day + 3600 && *to_unix == day + 7200
            ),
            "ArrowRight (position=None): {msgs:?}"
        );
        let slider = nodes
            .values()
            .find(|n| n.role() == Role::Slider)
            .expect("slider node");
        assert_eq!(slider.numeric_value(), Some(0.0));
        assert_eq!(slider.value(), Some("--:--:--"));

        let (msgs, _) = run_key(segs.clone(), None, true, ArrowLeft);
        assert!(
            matches!(
                msgs.as_slice(),
                [Msg::PlaybackPlay { from_unix, to_unix }]
                    if *from_unix == day + 39_590 && *to_unix == day + 39_600
            ),
            "ArrowLeft (position=None): {msgs:?}"
        );

        // Unfocused: keys do nothing.
        for k in [ArrowLeft, ArrowRight, Home, End] {
            let (msgs, _) = run_key(segs.clone(), Some(day + 4000), false, k);
            assert!(msgs.is_empty(), "unfocused {k:?}: {msgs:?}");
        }

        // Focused with no segments: keys do nothing.
        for k in [ArrowLeft, ArrowRight, Home, End] {
            let (msgs, _) = run_key(vec![], None, true, k);
            assert!(msgs.is_empty(), "empty segments {k:?}: {msgs:?}");
        }
    }

    #[test]
    fn zooming_the_track_offers_a_whole_day_chip_that_resets_it() {
        use eframe::egui::accesskit::Role;

        let p = pb(vec![(3600, 7200)], vec![]);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        let mut pass = 0usize;
        let mut step = |events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 400.0))),
                    events,
                    time: Some(pass as f64 * 0.1),
                    ..Default::default()
                },
                |ui| {
                    let rect = Rect::from_min_size(
                        Pos2::ZERO,
                        egui::vec2(1280.0, timeline_height(ui.style())),
                    );
                    let tl = Timeline {
                        events: &[],
                        position: None,
                        bar: play_bar(&p, false, None, false),
                        clip_export: true,
                        clip_busy: false,
                        tools: PlaybackTools {
                            snapshot: true,
                            export: Some(true),
                        },
                        loading: false,
                    };
                    timeline_panel(ui, rect, &p, &tl, &mut None);
                },
            );
            pass += 1;
            out.textures_delta.clear();
            let update = out.platform_output.accesskit_update?;
            let slider_focused = update
                .nodes
                .iter()
                .any(|(id, n)| *id == update.focus && n.role() == Role::Slider);
            let chip = update.nodes.iter().any(|(_, n)| {
                n.role() == Role::Button && n.label() == Some(i18n::t(i18n::Key::PlaybackZoomReset))
            });
            Some((slider_focused, chip))
        };

        step(vec![]);
        let mut state = step(vec![]);
        for _ in 0..20 {
            if state.is_some_and(|(slider, _)| slider) {
                break;
            }
            state = step(vec![key(egui::Key::Tab, true, false)]);
        }
        assert_eq!(state, Some((true, false)), "the whole day needs no chip");
        step(vec![key(egui::Key::Plus, true, false)]);
        let zoomed = step(vec![]);
        assert_eq!(
            zoomed.map(|s| s.1),
            Some(true),
            "a zoomed track offers the whole day"
        );
        step(vec![key(egui::Key::Num0, true, false)]);
        let reset = step(vec![]);
        assert_eq!(
            reset.map(|s| s.1),
            Some(false),
            "0 goes back to the whole day"
        );
    }

    #[test]
    fn play_bar_tab_order_is_strictly_left_to_right() {
        let step_play_bar = |selection: Option<(i64, i64)>, expected: &[&str]| {
            let mut p = pb(vec![(3600, 7200)], vec![]);
            p.playing = Some((3600, 7200));
            p.selection = selection;
            let ctx = egui::Context::default();
            theme::install(&ctx);
            ctx.enable_accesskit();
            let mut nodes = std::collections::HashMap::new();
            let mut got = Vec::new();
            // First settle 2 frames, then press Tab once per expected widget.
            for pass in 0..(2 + expected.len()) {
                let events = if pass >= 2 {
                    vec![key(egui::Key::Tab, true, false)]
                } else {
                    vec![]
                };
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            egui::vec2(1280.0, 120.0),
                        )),
                        events,
                        time: Some(pass as f64 * 0.1),
                        ..Default::default()
                    },
                    |ui| {
                        let tl = Timeline {
                            events: &[],
                            position: Some(4000),
                            bar: play_bar(&p, false, Some(4000), false),
                            clip_export: true,
                            clip_busy: false,
                            tools: PlaybackTools {
                                snapshot: true,
                                export: Some(true),
                            },
                            loading: false,
                        };
                        let mut msgs = Vec::new();
                        play_bar_row(ui, &p, &tl, &mut msgs);
                    },
                );
                out.textures_delta.clear();
                if let Some(u) = out.platform_output.accesskit_update {
                    let focus = u.focus;
                    for (id, n) in u.nodes {
                        nodes.insert(id, n);
                    }
                    if pass >= 2 {
                        let focused = nodes
                            .get(&focus)
                            .and_then(|n| Some((n.label()?.to_owned(), n.bounds()?.x0 as f32)));
                        got.push(focused);
                    }
                }
            }
            let labels: Vec<&str> = got
                .iter()
                .map(|o| o.as_ref().map_or("", |(l, _)| l.as_str()))
                .collect();
            assert_eq!(labels, expected, "selection={selection:?}");
            let xs: Vec<f32> = got
                .iter()
                .filter_map(|o| o.as_ref().map(|(_, x)| *x))
                .collect();
            assert!(
                xs.windows(2).all(|w| w[0] < w[1]),
                "x-coordinates must strictly increase: {got:?}"
            );
        };

        step_play_bar(
            Some((3900, 4500)),
            &[
                i18n::playback_back_10(),
                i18n::playback_pause(),
                i18n::playback_forward_10(),
                i18n::playback_play_selection(),
                i18n::clip_export(),
                i18n::playback_clear_selection(),
                i18n::playback_refresh(),
                i18n::playback_snapshot(),
            ],
        );
        step_play_bar(
            None,
            &[
                i18n::playback_back_10(),
                i18n::playback_pause(),
                i18n::playback_forward_10(),
                i18n::playback_refresh(),
                i18n::playback_snapshot(),
                i18n::clip_export(),
            ],
        );
    }

    #[test]
    fn format_day_follows_the_language() {
        i18n::set_lang(i18n::Lang::Vi);
        assert_eq!(format_day((2026, 11, 24)), "24/11/2026");
        assert_eq!(format_day((2026, 1, 5)), "05/01/2026");
        i18n::set_lang(i18n::Lang::En);
        assert_eq!(format_day((2026, 11, 24)), "Nov 24, 2026");
        assert_eq!(format_day((2026, 1, 5)), "Jan 5, 2026");
        // Not a real date: the numbers are kept rather than dropped.
        assert_eq!(format_day((2026, 2, 30)), "30/02/2026");
        i18n::set_lang(i18n::Lang::Vi);
    }

    #[test]
    fn shift_day_crosses_month_and_leap_year_boundaries() {
        let utc = UtcOffset::UTC;
        let (d, ts) = shift_day_with_offset((2024, 2, 28), 1, utc);
        assert_eq!(d, (2024, 2, 29));
        let (d2, ts2) = shift_day_with_offset(d, 1, utc);
        assert_eq!(d2, (2024, 3, 1));
        assert_eq!(ts2 - ts, DAY_SECS);

        let (prev, ts_prev) = shift_day_with_offset((2026, 1, 1), -1, utc);
        assert_eq!(prev, (2025, 12, 31));
        assert_eq!(day_start_with_offset((2026, 1, 1), utc) - ts_prev, DAY_SECS);

        // Positive offset (+07:00) shifts midnight 7 hours earlier in UTC.
        let plus7 = UtcOffset::from_hms(7, 0, 0).unwrap();
        let (_, ts_utc) = shift_day_with_offset((2026, 11, 24), 0, utc);
        let (_, ts_vn) = shift_day_with_offset((2026, 11, 24), 0, plus7);
        assert_eq!(ts_utc - ts_vn, 7 * 3600);
    }

    /// A fake zone like Paris: +01:00 until `change` (UTC unix), then +02:00, or the
    /// reverse for a clock that goes back.
    fn fake_zone(change: i64, before_h: i8, after_h: i8) -> impl Fn(i64) -> UtcOffset {
        move |t| UtcOffset::from_hms(if t < change { before_h } else { after_h }, 0, 0).unwrap()
    }

    #[test]
    fn a_day_ends_at_the_next_local_midnight_even_when_it_has_23_or_25_hours() {
        use time::macros::datetime;
        // Plain day, fixed offset: 24 h.
        let fixed = |_| UtcOffset::from_hms(7, 0, 0).unwrap();
        let start = day_start_with_offset((2026, 11, 24), fixed(0));
        assert_eq!(day_end_with(start, fixed), start + DAY_SECS);

        // Clocks go forward at 01:00 UTC on 2026-03-29: that local day has 23 h.
        let change = datetime!(2026-03-29 01:00 UTC).unix_timestamp();
        let zone = fake_zone(change, 1, 2);
        let start = day_start_with_offset((2026, 3, 29), zone(0));
        assert_eq!(start, datetime!(2026-03-28 23:00 UTC).unix_timestamp());
        let end = day_end_with(start, &zone);
        assert_eq!(end, datetime!(2026-03-29 22:00 UTC).unix_timestamp());
        assert_eq!(end - start, 23 * 3_600);
        // The next day starts where this one ends.
        assert_eq!(day_start_with_offset((2026, 3, 30), zone(end)), end);

        // Clocks go back at 01:00 UTC on 2026-10-25: that local day has 25 h.
        let change = datetime!(2026-10-25 01:00 UTC).unix_timestamp();
        let zone = fake_zone(change, 2, 1);
        let start = day_start_with_offset((2026, 10, 25), zone(0));
        assert_eq!(start, datetime!(2026-10-24 22:00 UTC).unix_timestamp());
        let end = day_end_with(start, &zone);
        assert_eq!(end, datetime!(2026-10-25 23:00 UTC).unix_timestamp());
        assert_eq!(end - start, 25 * 3_600);
    }

    #[test]
    fn day_events_uses_the_days_real_bounds() {
        let device = DeviceId::new("ezviz:cam");
        let (_, start) =
            day_of_time(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_780_000_000));
        let end = day_end_unix(start);
        assert!((23 * 3_600..=25 * 3_600).contains(&(end - start)));
        let alarms = [
            alarm("ezviz:cam", start, EventKind::Motion),
            alarm("ezviz:cam", end - 1, EventKind::Motion),
            alarm("ezviz:cam", end, EventKind::Motion),
            alarm("ezviz:cam", start - 1, EventKind::Motion),
        ];
        let got = day_events(&alarms, &device, start);
        assert_eq!(got.len(), 2, "[start, end) only");
        assert_eq!(got[0].0, start);
        assert_eq!(got[1].0, end - 1);
    }

    #[test]
    fn format_hms_clamps_to_day_bounds() {
        let base = 1_700_000_000;
        assert_eq!(format_hms(base - 10, base), "00:00:00");
        assert_eq!(format_hms(base, base), "00:00:00");
        assert_eq!(format_hms(base + 3661, base), "01:01:01");
        assert_eq!(format_hms(base + DAY_SECS, base), "24:00:00");
        assert_eq!(format_hms(base + DAY_SECS + 99, base), "24:00:00");
    }

    #[test]
    fn seek_target_handles_inside_snap_and_far_gaps() {
        let base = 1_700_000_000;
        let seg = (base + 6 * 3600, base + 7 * 3600);
        let segs = [seg];

        let mid_frac = 6.5 / 24.0;
        assert_eq!(
            seek_target_at(&segs, base, mid_frac),
            Some((base + 6 * 3600 + 1800, seg.1))
        );

        let near_before = (6.0 * 3600.0 - 120.0) / DAY_SECS as f32;
        assert_eq!(seek_target_at(&segs, base, near_before), Some(seg));

        let near_after = (7.0 * 3600.0 + 240.0) / DAY_SECS as f32;
        assert_eq!(seek_target_at(&segs, base, near_after), Some(seg));

        assert_eq!(seek_target_at(&segs, base, 0.5), None);
    }

    #[test]
    fn segment_bar_x_clamps_and_enforces_min_width() {
        let base = 1_700_000_000;
        let track = Rect::from_min_size(Pos2::new(100.0, 0.0), egui::vec2(864.0, 20.0));

        let (x0, x1) = segment_bar_x(track, base, base + 6 * 3600, base + 12 * 3600);
        assert!((x0 - (100.0 + 216.0)).abs() < 0.01);
        assert!((x1 - (100.0 + 432.0)).abs() < 0.01);

        let (x0, x1) = segment_bar_x(track, base, base + 1000, base + 1001);
        assert!((x1 - x0 - MIN_BAR_W).abs() < 0.01);

        let (x0, x1) = segment_bar_x(track, base, base + DAY_SECS, base + DAY_SECS + 10);
        assert!((x1 - track.right()).abs() < 0.01);
        assert!((x1 - x0 - MIN_BAR_W).abs() < 0.01);

        let (x0, x1) = segment_bar_x(track, base, base - 3600, base + DAY_SECS + 3600);
        assert!((x0 - track.left()).abs() < 0.01);
        assert!((x1 - track.right()).abs() < 0.01);
    }

    #[test]
    fn playback_action_maps_all_tile_actions() {
        let id = DeviceId::bridge("ezviz", "CAM1");
        assert!(matches!(
            playback_action_msg(TileAction::Retry, &id),
            Msg::PlaybackRetry
        ));
        assert!(matches!(
            playback_action_msg(TileAction::EnterVerificationCode, &id),
            Msg::OpenVerifyCode(d) if d == id
        ));
        assert!(matches!(
            playback_action_msg(TileAction::OpenBridges, &id),
            Msg::OpenBridges
        ));
        assert!(matches!(
            playback_action_msg(TileAction::AddCamera, &id),
            Msg::OpenAddCamera
        ));
    }

    #[test]
    fn speed_chip_colors_meet_aa_contrast_and_avoid_banned_pairs() {
        use camdeck_config::model::AccentPref;
        for accent in [AccentPref::Blue, AccentPref::Rose] {
            theme::set_accent(accent);
            for mode in [theme::ThemeMode::Dark, theme::ThemeMode::Light] {
                let p = theme::palette_for(mode);
                for enabled in [false, true] {
                    for selected in [false, true] {
                        for hovered in [false, true] {
                            let (bg, fg, _) = speed_chip_colors(p, enabled, selected, hovered);
                            if mode == theme::ThemeMode::Dark {
                                assert!(
                                    !(fg == p.text_faint && bg == p.bg_active),
                                    "banned dark pair text_faint on bg_active ({accent:?}, enabled={enabled}, selected={selected}, hovered={hovered})"
                                );
                            }
                            let ratio = theme::contrast(fg, bg);
                            assert!(
                                ratio >= 4.5,
                                "speed chip contrast {ratio:.2} < 4.5 ({accent:?} {mode:?} enabled={enabled} selected={selected} hovered={hovered})"
                            );
                        }
                    }
                }
            }
        }
        theme::set_accent(AccentPref::Blue);
    }
}
