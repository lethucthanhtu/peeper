//! Owner: V2 UI. Recorded-video playback view.
//!
//! Replaces the live grid in the central panel while active: top bar with back/camera/date
//! picker, centre video viewport with state overlays, and a 24-hour clickable timeline at the
//! bottom: recorded stretches, the day's alarms as markers, and jump-to-event chips.

use eframe::egui::{self, Align, Align2, Color32, Layout, Pos2, Rect, RichText, Sense, Stroke};
use time::{
    Date, Duration as TimeDuration, Month, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset,
};

use camdeck_core::caps::EventKind;
use camdeck_core::frame::TileSize;
use camdeck_core::ids::DeviceId;

use super::TileSource;
use super::grid::physical_size;
use super::icons::{self, Icon};
use super::theme::{self, color, radius, size, space, text};
use super::tile::{self, TileAction};
use crate::gl_upload::TileTextures;
use crate::i18n;
use crate::state::{AlarmView, AppState, Msg, PlaybackState, PlaybackStatus};

const TOP_BAR_H: f32 = 40.0;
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
/// Opacity of the recorded band (Hearth: accent at .55).
const BAND_ALPHA: f32 = 0.55;
const CHIP_H: f32 = 22.0;
/// Below this width the playback bars swap their text buttons and legend for icons
/// with tooltips.
const COMPACT_W: f32 = 720.0;
/// The least room an hour label on the ruler gets, so labels never touch.
const RULER_LABEL_W: f32 = 44.0;
const DAY_SECS: i64 = 86_400;
/// Snap clicks within 5 minutes of a segment to that segment.
const SNAP_SECS: i64 = 300;
/// Minimum visual width of a segment bar on the 24-hour track, in points.
const MIN_BAR_W: f32 = 3.0;

#[derive(Default)]
pub struct PlaybackUiState {
    textures: TileTextures,
    last_target: Option<TileSize>,
    last_key: Option<(DeviceId, Option<(i64, i64)>)>,
    card_actions_width: f32,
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

pub fn format_day(day: (i32, u8, u8)) -> String {
    format!("{:02}/{:02}/{:04}", day.2, day.1, day.0)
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

/// Hours between two ruler labels: the smallest step that gives each label
/// [`RULER_LABEL_W`] points.
pub fn ruler_step(width: f32) -> u32 {
    [1, 2, 3, 4, 6, 8, 12]
        .into_iter()
        .find(|&step| width * step as f32 / 24.0 >= RULER_LABEL_W)
        .unwrap_or(24)
}

/// Height of the timeline panel: its rows, gaps, the chips' scroll bar gutter and the
/// frame margins, so nothing spills out of it.
fn timeline_height(style: &egui::Style) -> f32 {
    let header = style.spacing.interact_size.y;
    let scroll = &style.spacing.scroll;
    let gutter = scroll.bar_width + scroll.bar_inner_margin + scroll.bar_outer_margin;
    // The chips sit in a horizontal row, which is never shorter than `interact_size.y`.
    let chips = CHIP_H.max(header);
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

    if !ctx.egui_wants_keyboard_input()
        && state.dialogs.open.is_none()
        && !egui::Popup::is_any_open(&ctx)
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        msgs.push(Msg::ClosePlayback);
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

    msgs.extend(top_bar(ui, top_rect, state, pb, tiles).0);
    msgs.extend(video_area(ui, frame, video_rect, pb, tiles, mem));
    if show_timeline {
        let events = day_events(&state.notifications.alarms, &pb.device, pb.day_start_unix);
        msgs.extend(timeline_panel(ui, bottom_rect, pb, &events));
    }

    ui.allocate_rect(full, Sense::hover());
    msgs
}

/// Which top-bar tools the playback view offers.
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
        snapshot: pb.playing.is_some(),
        export: clip_export.then_some(!pb.segments.is_empty() && !clip.busy()),
    }
}

/// Where the top bar put the back button and camera name, and the tools.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(not(test), allow(dead_code))]
struct TopBarRects {
    title: Rect,
    tools: Rect,
}

fn top_bar(
    ui: &mut egui::Ui,
    rect: Rect,
    state: &AppState,
    pb: &PlaybackState,
    tiles: &dyn TileSource,
) -> (Vec<Msg>, TopBarRects) {
    let mut msgs = Vec::new();
    let mut laid_out = TopBarRects {
        title: Rect::NOTHING,
        tools: Rect::NOTHING,
    };
    let cam_name = state.display_name(&pb.device);
    let via_cloud = tiles.playback_via_cloud(&pb.device);
    let badge = if via_cloud {
        i18n::playback_via_cloud_badge()
    } else {
        i18n::playback_sd_badge()
    };

    let p = theme::palette();
    let compact = compact(rect.width());
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        egui::Frame::new()
            .fill(p.bg_panel)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(radius::MD)
            .inner_margin(egui::Margin::symmetric(space::SM as i8, 0))
            .show(ui, |ui| {
                ui.set_height(rect.height() - 2.0);
                let inner = ui.available_rect_before_wrap();
                // The tools take their room first; the camera name gets what is left.
                let right = ui
                    .scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(inner)
                            .layout(Layout::right_to_left(Align::Center)),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = space::XS;
                            let day_tip = compact.then_some(badge);
                            msgs.extend(top_bar_tools(ui, state, pb, tiles, compact, day_tip));
                            if !compact {
                                ui.add_space(space::XS);
                                badge_pill(
                                    ui,
                                    badge,
                                    if via_cloud { p.info_bg } else { p.bg_active },
                                    if via_cloud { p.info } else { p.text_muted },
                                );
                            }
                        },
                    )
                    .response
                    .rect;
                let left = Rect::from_min_max(
                    inner.min,
                    Pos2::new((right.left() - space::SM).max(inner.left()), inner.bottom()),
                );
                let title = ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(left)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        ui.set_clip_rect(left.intersect(ui.clip_rect()));
                        ui.spacing_mut().item_spacing.x = space::SM;
                        let label = i18n::playback_back_to_live();
                        let back = if compact {
                            icons::button(ui, Icon::ChevronLeft, label, true, false)
                        } else {
                            back_button(ui, label)
                        };
                        if back.clicked() {
                            msgs.push(Msg::ClosePlayback);
                        }
                        ui.add(
                            egui::Label::new(
                                RichText::new(cam_name)
                                    .font(theme::font(text::TITLE))
                                    .color(p.text)
                                    .strong(),
                            )
                            .truncate(),
                        );
                    },
                );
                laid_out = TopBarRects {
                    title: title.response.rect,
                    tools: right,
                };
            });
    });

    (msgs, laid_out)
}

/// The right side of the top bar, laid out right to left: clip, picture, refresh, today
/// and the day picker. `compact` turns Today into an icon with a tooltip; `day_tip`, if
/// set, is shown on the day label (the source badge when the bar is too narrow for it).
fn top_bar_tools(
    ui: &mut egui::Ui,
    state: &AppState,
    pb: &PlaybackState,
    tiles: &dyn TileSource,
    compact: bool,
    day_tip: Option<&str>,
) -> Vec<Msg> {
    let p = theme::palette();
    let mut msgs = Vec::new();
    let (today_day, today_start) = today_local();

    let tools = playback_tools(&state.clip, pb, tiles.clip_export(&pb.device));
    if let Some(enabled) = tools.export
        && icons::button(ui, Icon::Video, i18n::clip_export(), enabled, false).clicked()
    {
        msgs.push(Msg::OpenClipExport);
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
    if icons::button(ui, Icon::Refresh, i18n::playback_refresh(), true, false).clicked() {
        msgs.push(Msg::PlaybackSelectDay {
            day: pb.day,
            day_start_unix: pb.day_start_unix,
        });
    }

    let is_today = pb.day == today_day;
    let today = if compact {
        icons::button(ui, Icon::Calendar, i18n::playback_today(), !is_today, false)
    } else {
        let resp = ui.add_enabled(
            !is_today,
            egui::Button::new(
                RichText::new(i18n::playback_today())
                    .font(theme::font(text::CAPTION))
                    .color(if is_today { p.text_faint } else { p.text }),
            )
            .corner_radius(radius::MD)
            .min_size(egui::vec2(0.0, size::ICON_BUTTON)),
        );
        theme::paint_focus_ring(ui, &resp, radius::MD);
        resp
    };
    if today.clicked() {
        msgs.push(Msg::PlaybackSelectDay {
            day: today_day,
            day_start_unix: today_start,
        });
    }

    let can_next = pb.day < today_day;
    if icons::button(
        ui,
        Icon::ChevronRight,
        i18n::playback_next_day(),
        can_next,
        false,
    )
    .clicked()
    {
        let (day, day_start_unix) = shift_day(pb.day, 1);
        msgs.push(Msg::PlaybackSelectDay {
            day,
            day_start_unix,
        });
    }
    let day = ui.label(
        RichText::new(format_day(pb.day))
            .font(theme::font(text::BODY))
            .color(p.text)
            .strong(),
    );
    if let Some(tip) = day_tip {
        day.on_hover_text(tip);
    }
    if icons::button(
        ui,
        Icon::ChevronLeft,
        i18n::playback_prev_day(),
        true,
        false,
    )
    .clicked()
    {
        let (day, day_start_unix) = shift_day(pb.day, -1);
        msgs.push(Msg::PlaybackSelectDay {
            day,
            day_start_unix,
        });
    }
    msgs
}

fn back_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let p = theme::palette();
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::font(text::BODY), p.text);
    let pad = space::SM;
    let icon_w = 14.0;
    let w = pad + icon_w + space::XS + galley.size().x + pad;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, size::ICON_BUTTON), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let bg = if resp.is_pointer_button_down_on() {
            p.border_strong
        } else if resp.hovered() {
            p.bg_hover
        } else {
            p.transparent
        };
        painter.rect_filled(rect, egui::CornerRadius::same(radius::MD), bg);
        if resp.has_focus() {
            painter.rect_stroke(
                rect,
                egui::CornerRadius::same(radius::MD),
                Stroke::new(2.0, p.accent),
                egui::StrokeKind::Inside,
            );
        }
        let fg = if resp.hovered() { p.text } else { p.text_muted };
        let icon_rect = Rect::from_center_size(
            Pos2::new(rect.left() + pad + icon_w / 2.0, rect.center().y),
            egui::vec2(icon_w, icon_w),
        );
        icons::paint(painter, icon_rect, Icon::ChevronLeft, fg);
        painter.galley(
            Pos2::new(
                icon_rect.right() + space::XS,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            fg,
        );
    }
    resp
}

fn badge_pill(ui: &mut egui::Ui, label: &str, bg: Color32, fg: Color32) {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::font(text::CAPTION), fg);
    let size = galley.size() + egui::vec2(12.0, 4.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, egui::CornerRadius::same(radius::SM), bg);
        p.galley(rect.min + egui::vec2(6.0, 2.0), galley, fg);
    }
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
    let key = (pb.device.clone(), pb.playing);
    if mem.last_key.as_ref() != Some(&key) {
        if let Some(gl) = &gl {
            mem.textures.retain(gl, |_| false);
        }
        mem.last_key = Some(key);
        mem.last_target = None;
    }

    let tex_key = playback_tex_id();
    if pb.playing.is_some() {
        let target = physical_size(rect, ctx.pixels_per_point());
        if mem.last_target != Some(target) {
            tiles.set_playback_target(target);
            mem.last_target = Some(target);
        }
        if !minimized
            && let (Some(gl), Some(f)) = (&gl, tiles.take_playback_frame())
            && let Err(e) = mem.textures.upload(gl, frame, &tex_key, &f)
        {
            tracing::debug!("playback frame upload skipped: {e}");
        }
    }

    let painter = ui.painter_at(rect);
    let r = egui::CornerRadius::same(radius::SM);
    painter.rect_filled(rect, r, color::BG_TILE);

    let texture = mem
        .textures
        .get(&tex_key)
        .map(|t| (t.texture_id(), t.size()));
    let picture = matches!(texture, Some((_, (w, h))) if w > 1 && h > 1);
    if pb.playing.is_some()
        && let Some((tex, (w, h))) = texture.filter(|_| picture)
    {
        let uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
        painter.image(tex, tile::fit(rect, w, h), uv, color::IMAGE_TINT);
    }

    match &pb.status {
        PlaybackStatus::Unsupported => {
            msgs.extend(state_card(
                ui,
                rect,
                CardSpec {
                    icon: Some((Icon::CloudOff, theme::dark().accent)),
                    busy: None,
                    title: i18n::playback_unsupported_title(),
                    detail: Some(i18n::playback_unsupported_detail()),
                    dim: false,
                    actions: vec![
                        (i18n::playback_back_to_live(), Msg::ClosePlayback),
                        (i18n::open_bridges(), Msg::OpenBridges),
                    ],
                },
                &mut mem.card_actions_width,
            ));
        }
        PlaybackStatus::Loading => {
            msgs.extend(state_card(
                ui,
                rect,
                CardSpec {
                    icon: None,
                    busy: Some(color::WARNING),
                    title: i18n::playback_loading(),
                    detail: None,
                    dim: false,
                    actions: Vec::new(),
                },
                &mut mem.card_actions_width,
            ));
        }
        PlaybackStatus::Failed(err) => {
            msgs.extend(state_card(
                ui,
                rect,
                CardSpec {
                    icon: Some((Icon::Warning, color::DANGER)),
                    busy: None,
                    title: i18n::playback_failed_title(),
                    detail: Some(err.as_str()),
                    dim: false,
                    actions: vec![
                        (i18n::retry(), Msg::PlaybackRetry),
                        (i18n::playback_back_to_live(), Msg::ClosePlayback),
                    ],
                },
                &mut mem.card_actions_width,
            ));
        }
        PlaybackStatus::Ready if pb.segments.is_empty() => {
            msgs.extend(state_card(
                ui,
                rect,
                CardSpec {
                    icon: Some((Icon::Playback, color::TEXT_FAINT)),
                    busy: None,
                    title: i18n::playback_empty_title(),
                    detail: Some(i18n::playback_empty_detail()),
                    dim: false,
                    actions: Vec::new(),
                },
                &mut mem.card_actions_width,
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
                    busy: None,
                    title: i18n::playback_pick_segment(),
                    detail: None,
                    dim: false,
                    actions,
                },
                &mut mem.card_actions_width,
            ));
        }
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
                            icon: (!o.busy).then_some((o.icon, o.tone.color())),
                            busy: o.busy.then_some(o.tone.color()),
                            title: o.title,
                            detail: o.detail,
                            dim: picture,
                            actions,
                        },
                        &mut mem.card_actions_width,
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
                        icon: None,
                        busy: Some(color::WARNING),
                        title: i18n::waiting_for_picture(),
                        detail: None,
                        dim: false,
                        actions: Vec::new(),
                    },
                    &mut mem.card_actions_width,
                ));
            }
        }
    }

    msgs
}

struct CardSpec<'a> {
    icon: Option<(Icon, Color32)>,
    busy: Option<Color32>,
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
        painter.rect_filled(rect, egui::CornerRadius::same(radius::SM), color::SCRIM);
    }
    let width = (rect.width() - 2.0 * space::LG).clamp(160.0, 420.0);
    let area = Rect::from_center_size(rect.center(), egui::vec2(width, rect.height().min(240.0)));
    ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
        ui.with_layout(Layout::top_down(Align::Center), |ui| {
            let est = 120.0;
            ui.add_space(((area.height() - est) / 2.0).max(0.0));
            ui.spacing_mut().item_spacing.y = space::SM;
            if let Some(c) = spec.busy {
                ui.add(egui::Spinner::new().size(24.0).color(c));
            } else if let Some((icon, c)) = spec.icon {
                let (r, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), Sense::hover());
                icons::paint(ui.painter(), r, icon, c);
            }
            ui.add(
                egui::Label::new(
                    RichText::new(spec.title)
                        .font(theme::font(text::TITLE))
                        .color(color::TEXT)
                        .strong(),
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
                    for (i, (label, msg)) in spec.actions.into_iter().enumerate() {
                        let kind = if i == 0 {
                            theme::ButtonKind::Primary
                        } else {
                            theme::ButtonKind::Secondary
                        };
                        let btn = theme::button_with_palette(theme::dark(), kind, label);
                        let resp = theme::add_kind(ui, kind, btn, true);
                        theme::paint_focus_ring(ui, &resp, radius::MD);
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
/// notification history. One marker per second and kind.
pub fn day_events(
    alarms: &[AlarmView],
    device: &DeviceId,
    day_start_unix: i64,
) -> Vec<(i64, EventKind)> {
    let mut out: Vec<(i64, EventKind)> = alarms
        .iter()
        .filter(|a| &a.device_id == device)
        .filter_map(|a| {
            let t = a.at.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
            let t = i64::try_from(t).ok()?;
            (day_start_unix <= t && t < day_start_unix + DAY_SECS).then(|| (t, a.kind.clone()))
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
    match target_at_time(&pb.segments, t) {
        Some((from_unix, to_unix)) => vec![
            Msg::PlaybackAlarm(t),
            Msg::PlaybackPlay { from_unix, to_unix },
        ],
        None => Vec::new(),
    }
}

fn mono(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Monospace)
}

fn timeline_panel(
    ui: &mut egui::Ui,
    rect: Rect,
    pb: &PlaybackState,
    events: &[(i64, EventKind)],
) -> Vec<Msg> {
    let p = theme::palette();
    let mut msgs = Vec::new();
    let compact = compact(rect.width());
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        egui::Frame::new()
            .fill(p.bg_panel)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(radius::MD)
            .inner_margin(egui::Margin::symmetric(space::MD as i8, space::SM as i8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = space::XS;

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(i18n::playback_segments_count(pb.segments.len()))
                            .font(theme::font(text::CAPTION))
                            .color(p.text_muted),
                    );
                    if let Some((from, to)) = pb.playing {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let range = format!(
                                "{} – {}",
                                format_hms(from, pb.day_start_unix),
                                format_hms(to, pb.day_start_unix)
                            );
                            ui.label(
                                RichText::new(range)
                                    .font(mono(text::CAPTION))
                                    .color(p.accent)
                                    .strong(),
                            );
                        });
                    }
                });

                let track_w = ui.available_width();
                let (track_rect, mut resp) =
                    ui.allocate_exact_size(egui::vec2(track_w, TRACK_H), Sense::click());
                paint_track(&ui.painter_at(track_rect), track_rect, pb, events);

                if let Some(pos) = resp.hover_pos() {
                    let frac =
                        ((pos.x - track_rect.left()) / track_rect.width().max(1.0)).clamp(0.0, 1.0);
                    let hover_t =
                        pb.day_start_unix + (f64::from(frac) * DAY_SECS as f64).round() as i64;
                    let x = pos.x.clamp(track_rect.left(), track_rect.right());
                    ui.painter()
                        .vline(x, track_rect.y_range(), Stroke::new(1.0, p.text_muted));
                    let tip = format_hms(hover_t, pb.day_start_unix);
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
                    let frac =
                        ((pos.x - track_rect.left()) / track_rect.width().max(1.0)).clamp(0.0, 1.0);
                    msgs.extend(track_click(pb, frac));
                }

                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        legend(ui, pb, compact);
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
            });
    });
    msgs
}

/// The recorded stretches as chips, the keyboard path to every recording when the day has
/// no alarms to jump to.
fn segment_chips(ui: &mut egui::Ui, pb: &PlaybackState, msgs: &mut Vec<Msg>) {
    let p = theme::palette();
    egui::ScrollArea::horizontal()
        .id_salt("camdeck.playback.chips")
        .auto_shrink([false, true])
        .show(ui, |ui| {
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
                    let bg = if active { p.accent_fill } else { p.bg_hover };
                    let btn = egui::Button::new(RichText::new(label).font(mono(11.0)).color(fg))
                        .fill(bg)
                        .stroke(if active {
                            Stroke::new(1.0, p.accent)
                        } else {
                            Stroke::NONE
                        })
                        .corner_radius(radius::SM)
                        .min_size(egui::vec2(0.0, CHIP_H));
                    let chip_resp = ui.add(btn);
                    theme::paint_focus_ring(ui, &chip_resp, radius::SM);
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
    egui::ScrollArea::horizontal()
        .id_salt("camdeck.playback.events")
        .auto_shrink([false, true])
        .show(ui, |ui| {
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
    let galley = ui.painter().layout_no_wrap(time.to_owned(), mono(11.0), fg);
    let icon_side = 12.0;
    let pad = space::SM;
    let size = egui::vec2(pad + icon_side + 4.0 + galley.size().x + pad, CHIP_H);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let label = format!("{} {time}", i18n::event_kind_label(kind));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label));
    if ui.is_rect_visible(rect) {
        let r = egui::CornerRadius::same(radius::SM);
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
                icon_rect.right() + 4.0,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            fg,
        );
    }
    theme::paint_focus_ring(ui, &resp, radius::SM);
    resp.on_hover_text(label)
}

/// Swatches for what the strip shows: recordings, people, other alarms and, when there are
/// any, cloud-only recordings. Laid out right to left; text drops to tooltips when compact.
fn legend(ui: &mut egui::Ui, pb: &PlaybackState, compact: bool) {
    let p = theme::palette();
    let mut items: Vec<(Color32, &str, Option<&str>)> = vec![
        (
            p.accent.gamma_multiply(BAND_ALPHA),
            i18n::playback_legend_recorded(),
            None,
        ),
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
        return Some(Msg::Banner(crate::state::Banner {
            kind: crate::state::BannerKind::Info,
            text: i18n::playback_cloud_not_playable().to_owned(),
        }));
    }
    seek_target_at(&pb.segments, pb.day_start_unix, fraction)
        .map(|(from_unix, to_unix)| Msg::PlaybackPlay { from_unix, to_unix })
}

/// Hour ticks inside the strip along its bottom edge: a short line and the label to its
/// right, every [`ruler_step`] hours.
fn paint_ticks(painter: &egui::Painter, track: Rect) {
    let p = theme::palette();
    let step = ruler_step(track.width());
    let mut h = 0;
    while h < 24 {
        let x = track.left() + h as f32 / 24.0 * track.width();
        if h > 0 {
            painter.vline(
                x,
                (track.bottom() - TICK_H)..=track.bottom(),
                Stroke::new(1.0, p.border_strong),
            );
        }
        painter.text(
            Pos2::new(x + 4.0, track.bottom() - TICK_H / 2.0),
            Align2::LEFT_CENTER,
            format!("{h:02}:00"),
            mono(10.0),
            p.text_muted,
        );
        h += step;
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

fn paint_track(
    painter: &egui::Painter,
    track: Rect,
    pb: &PlaybackState,
    events: &[(i64, EventKind)],
) {
    let p = theme::palette();
    let r = egui::CornerRadius::same(radius::MD);
    painter.rect_filled(track, r, p.bg_input);

    let bar_r = egui::CornerRadius::same(2);
    for (s, e) in cloud_only(&pb.segments, &pb.cloud_segments) {
        painter.rect_filled(
            band_rect(track, pb.day_start_unix, s, e),
            bar_r,
            p.cloud_segment,
        );
    }
    let band = p.accent.gamma_multiply(BAND_ALPHA);
    for &(s, e) in &pb.segments {
        painter.rect_filled(band_rect(track, pb.day_start_unix, s, e), bar_r, band);
    }

    if let Some((pf, pt)) = pb.playing {
        let (x0, x1) = segment_bar_x(track, pb.day_start_unix, pf, pt);
        let sel = Rect::from_x_y_ranges(x0..=x1, track.y_range());
        painter.rect_filled(sel, 0.0, p.accent_soft);
        let edge = Stroke::new(2.0, p.accent);
        painter.vline(x0 + 1.0, track.y_range(), edge);
        painter.vline(x1 - 1.0, track.y_range(), edge);
    }

    paint_ticks(painter, track);

    for (t, kind) in events {
        painter.rect_filled(
            marker_rect(track, pb.day_start_unix, *t),
            egui::CornerRadius::same(2),
            event_color(kind),
        );
    }

    if let Some((pf, _)) = pb.playing {
        let head_f = ((pf - pb.day_start_unix) as f32 / DAY_SECS as f32).clamp(0.0, 1.0);
        let head_x = track.left() + head_f * track.width();
        painter.vline(head_x, track.y_range(), Stroke::new(2.0, p.text));
        let handle = Rect::from_center_size(
            Pos2::new(head_x, track.top() + HANDLE_H / 2.0),
            egui::vec2(HANDLE_W, HANDLE_H),
        );
        painter.rect_filled(handle, egui::CornerRadius::same(2), p.text);
    }

    painter.rect_stroke(
        track,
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
        let day = 1_000_000;
        let alarms = vec![
            // Newest first, as the notification centre keeps them.
            alarm("cam", day + 7200, EventKind::Motion),
            alarm("other", day + 5000, EventKind::Person),
            alarm("cam", day + 3600, EventKind::Person),
            alarm("cam", day + 3600, EventKind::Person),
            alarm("cam", day + DAY_SECS, EventKind::Motion),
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
                from_unix: 4000,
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
    fn ruler_labels_keep_their_room_at_every_width() {
        assert_eq!(ruler_step(3840.0), 1);
        assert_eq!(ruler_step(1280.0), 1);
        assert_eq!(ruler_step(400.0), 3);
        assert_eq!(ruler_step(200.0), 6);
        assert_eq!(ruler_step(10.0), 24);
        for w in [200.0, 400.0, 640.0, 1280.0, 3840.0] {
            assert!(w * ruler_step(w) as f32 / 24.0 >= RULER_LABEL_W || ruler_step(w) == 24);
        }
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

    /// Lays the top bar and timeline out at `width` and returns the bar rects, the
    /// top-bar and timeline rects, and the space each of them took.
    fn lay_out(width: f32, mode: theme::ThemeMode) -> (TopBarRects, [(Rect, Rect); 2]) {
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
        let mut out = (
            TopBarRects {
                title: Rect::NOTHING,
                tools: Rect::NOTHING,
            },
            [(Rect::NOTHING, Rect::NOTHING); 2],
        );
        // Several passes a second apart, so animated parts (the chips' scrollbar sliding in)
        // reach their final size.
        for pass in 0..6 {
            let input = egui::RawInput {
                time: Some(f64::from(pass)),
                ..input.clone()
            };
            theme::run_headless(&ctx, input, |ui| {
                let full = ui.available_rect_before_wrap();
                let top = Rect::from_min_size(full.min, egui::vec2(full.width(), TOP_BAR_H));
                let h = timeline_height(ui.style());
                let bottom =
                    Rect::from_min_max(Pos2::new(full.left(), full.bottom() - h), full.max);
                let top_used = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(top), |ui| {
                        out.0 = top_bar(ui, top, &state, &pb, &Fake).1;
                    })
                    .response
                    .rect;
                let bottom_used = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(bottom), |ui| {
                        timeline_panel(ui, bottom, &pb, &events);
                    })
                    .response
                    .rect;
                out.1 = [(top, top_used), (bottom, bottom_used)];
            });
        }
        theme::set_mode(theme::ThemeMode::Dark);
        out
    }

    #[test]
    fn playback_bars_fit_their_rects_from_narrow_to_4k() {
        for mode in [theme::ThemeMode::Dark, theme::ThemeMode::Light] {
            for width in [400.0, 3840.0] {
                let (bar, areas) = lay_out(width, mode);
                for (rect, used) in areas {
                    assert!(
                        rect.expand(0.5).contains_rect(used),
                        "{width}: {used:?} spills out of {rect:?}"
                    );
                }
                let top = areas[0].0;
                assert!(
                    top.contains_rect(bar.tools),
                    "{width}: tools {:?}",
                    bar.tools
                );
                assert!(
                    bar.title.right() <= bar.tools.left(),
                    "{width}: title {:?} overlaps tools {:?}",
                    bar.title,
                    bar.tools
                );
            }
        }
    }

    #[test]
    fn format_day_uses_dd_mm_yyyy() {
        assert_eq!(format_day((2026, 11, 24)), "24/11/2026");
        assert_eq!(format_day((2026, 1, 5)), "05/01/2026");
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
}
