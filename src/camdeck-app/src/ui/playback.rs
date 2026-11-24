//! Owner: V2 UI. Recorded-video playback view.
//!
//! Replaces the live grid in the central panel while active: top bar with back/camera/date
//! picker, centre video viewport with state overlays, and a 24-hour clickable timeline with
//! segment chips at the bottom.

use std::sync::{Arc, Mutex, PoisonError};

use eframe::egui::{self, Align, Align2, Color32, Layout, Pos2, Rect, RichText, Sense, Stroke};
use time::{
    Date, Duration as TimeDuration, Month, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset,
};

use camdeck_core::frame::TileSize;
use camdeck_core::ids::DeviceId;

use super::grid::physical_size;
use super::icons::{self, Icon};
use super::theme::{self, color, radius, size, space, text};
use super::tile::{self, TileAction};
use super::{TileSource, primary_button};
use crate::gl_upload::TileTextures;
use crate::i18n;
use crate::state::{AppState, Msg, PlaybackState, PlaybackStatus};

const TOP_BAR_H: f32 = 40.0;
const TIMELINE_H: f32 = 112.0;
const TRACK_H: f32 = 28.0;
const DAY_SECS: i64 = 86_400;
/// Snap clicks within 5 minutes of a segment to that segment.
const SNAP_SECS: i64 = 300;
/// Minimum visual width of a segment bar on the 24-hour track, in points.
const MIN_BAR_W: f32 = 3.0;

#[derive(Default)]
struct PlaybackMemory {
    textures: TileTextures,
    last_target: Option<TileSize>,
    last_key: Option<(DeviceId, Option<(i64, i64)>)>,
}

type Shared = Arc<Mutex<PlaybackMemory>>;

fn memory(ctx: &egui::Context) -> Shared {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Shared>(egui::Id::unique("camdeck.playback.mem"))
            .clone()
    })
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

/// Formats a calendar day as `DD/MM/YYYY`.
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
    let t = day_start_unix + (f * DAY_SECS as f64).round() as i64;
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
        TileAction::Retry => Msg::PlaybackRetry,
        TileAction::EnterVerificationCode => Msg::OpenVerifyCode(device.clone()),
        TileAction::OpenBridges => Msg::OpenBridges,
        TileAction::AddCamera => Msg::OpenAddCamera,
    }
}

/// Draws the recorded-video playback screen inside the central panel.
pub fn show(
    ui: &mut egui::Ui,
    frame: &mut eframe::Frame,
    state: &AppState,
    pb: &PlaybackState,
    tiles: &dyn TileSource,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let ctx = ui.ctx().clone();

    if !ctx.egui_wants_keyboard_input()
        && state.dialogs.open.is_none()
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        msgs.push(Msg::ClosePlayback);
    }

    let full = ui.available_rect_before_wrap();
    let show_timeline = pb.status != PlaybackStatus::Unsupported;
    let top_rect = Rect::from_min_size(full.min, egui::vec2(full.width(), TOP_BAR_H));
    let bottom_space = if show_timeline {
        TIMELINE_H + space::XS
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
        Pos2::new(full.left(), (full.bottom() - TIMELINE_H).max(video_bottom)),
        full.max,
    );

    msgs.extend(top_bar(ui, top_rect, state, pb, tiles));
    msgs.extend(video_area(ui, frame, video_rect, pb, tiles));
    if show_timeline {
        msgs.extend(timeline_panel(ui, bottom_rect, pb));
    }

    ui.allocate_rect(full, Sense::hover());
    msgs
}

fn top_bar(
    ui: &mut egui::Ui,
    rect: Rect,
    state: &AppState,
    pb: &PlaybackState,
    tiles: &dyn TileSource,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let (today_day, today_start) = today_local();
    let cam_name = state
        .camera(&pb.device)
        .map_or(pb.device.as_str(), |c| c.name.as_str());
    let via_cloud = tiles.playback_via_cloud(&pb.device);
    let badge = if via_cloud {
        i18n::playback_via_cloud_badge()
    } else {
        i18n::playback_sd_badge()
    };

    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        egui::Frame::new()
            .fill(color::BG_PANEL)
            .stroke(Stroke::new(1.0, color::BORDER))
            .corner_radius(radius::MD)
            .inner_margin(egui::Margin::symmetric(space::SM as i8, 0))
            .show(ui, |ui| {
                ui.set_height(rect.height() - 2.0);
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = space::SM;

                    if back_button(ui, i18n::playback_back_to_live()).clicked() {
                        msgs.push(Msg::ClosePlayback);
                    }

                    ui.label(
                        RichText::new(cam_name)
                            .font(theme::font(text::TITLE))
                            .color(color::TEXT)
                            .strong(),
                    );

                    badge_pill(
                        ui,
                        badge,
                        if via_cloud {
                            color::INFO_BG
                        } else {
                            color::BG_ACTIVE
                        },
                        if via_cloud {
                            color::ACCENT
                        } else {
                            color::TEXT_MUTED
                        },
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = space::XS;

                        if icons::button(ui, Icon::Refresh, i18n::playback_refresh(), true, false)
                            .clicked()
                        {
                            msgs.push(Msg::PlaybackSelectDay {
                                day: pb.day,
                                day_start_unix: pb.day_start_unix,
                            });
                        }

                        let is_today = pb.day == today_day;
                        if ui
                            .add_enabled(
                                !is_today,
                                egui::Button::new(
                                    RichText::new(i18n::playback_today())
                                        .font(theme::font(text::CAPTION))
                                        .color(if is_today {
                                            color::TEXT_FAINT
                                        } else {
                                            color::TEXT
                                        }),
                                )
                                .corner_radius(radius::MD)
                                .min_size(egui::vec2(0.0, size::ICON_BUTTON)),
                            )
                            .clicked()
                        {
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

                        ui.label(
                            RichText::new(format_day(pb.day))
                                .font(theme::font(text::BODY))
                                .color(color::TEXT)
                                .strong(),
                        );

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
                    });
                });
            });
    });

    msgs
}

fn back_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), theme::font(text::BODY), color::TEXT);
    let pad = space::SM;
    let icon_w = 14.0;
    let w = pad + icon_w + space::XS + galley.size().x + pad;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, size::ICON_BUTTON), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let bg = if resp.is_pointer_button_down_on() {
            color::BORDER_STRONG
        } else if resp.hovered() {
            color::BG_HOVER
        } else {
            Color32::TRANSPARENT
        };
        p.rect_filled(rect, egui::CornerRadius::same(radius::MD), bg);
        if resp.has_focus() {
            p.rect_stroke(
                rect,
                egui::CornerRadius::same(radius::MD),
                Stroke::new(2.0, color::ACCENT),
                egui::StrokeKind::Inside,
            );
        }
        let fg = if resp.hovered() {
            color::TEXT
        } else {
            color::TEXT_MUTED
        };
        let icon_rect = Rect::from_center_size(
            Pos2::new(rect.left() + pad + icon_w / 2.0, rect.center().y),
            egui::vec2(icon_w, icon_w),
        );
        icons::paint(p, icon_rect, Icon::ChevronLeft, fg);
        p.galley(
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
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let ctx = ui.ctx().clone();
    let shared = memory(&ctx);
    let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
    let mem = &mut *guard;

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
        painter.image(tex, tile::fit(rect, w, h), uv, Color32::WHITE);
    }

    drop(guard);

    match &pb.status {
        PlaybackStatus::Unsupported => {
            msgs.extend(state_card(
                ui,
                rect,
                CardSpec {
                    icon: Some((Icon::CloudOff, color::ACCENT)),
                    busy: None,
                    title: i18n::playback_unsupported_title(),
                    detail: Some(i18n::playback_unsupported_detail()),
                    dim: false,
                    actions: vec![
                        (i18n::playback_back_to_live(), Msg::ClosePlayback),
                        (i18n::open_bridges(), Msg::OpenBridges),
                    ],
                },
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
                    icon: Some((Icon::Playback, color::ACCENT)),
                    busy: None,
                    title: i18n::playback_pick_segment(),
                    detail: None,
                    dim: false,
                    actions,
                },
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

fn state_card(ui: &mut egui::Ui, rect: Rect, spec: CardSpec<'_>) -> Vec<Msg> {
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
                    let row_id = ui.scope_id().with("playback.card.actions");
                    let prev_w: f32 = ui.data(|d| d.get_temp(row_id)).unwrap_or(0.0);
                    ui.add_space(((ui.available_width() - prev_w) / 2.0).max(0.0));
                    let start = ui.cursor().left();
                    for (i, (label, msg)) in spec.actions.into_iter().enumerate() {
                        let btn = if i == 0 {
                            primary_button(label)
                        } else {
                            egui::Button::new(RichText::new(label).color(color::TEXT))
                                .corner_radius(radius::MD)
                                .min_size(egui::vec2(0.0, size::ICON_BUTTON))
                        };
                        if ui.add(btn).clicked() {
                            msgs.push(msg);
                        }
                    }
                    let used = ui.min_rect().right() - start;
                    ui.data_mut(|d| d.insert_temp(row_id, used));
                });
            }
        });
    });
    msgs
}

fn timeline_panel(ui: &mut egui::Ui, rect: Rect, pb: &PlaybackState) -> Vec<Msg> {
    let mut msgs = Vec::new();
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        egui::Frame::new()
            .fill(color::BG_PANEL)
            .stroke(Stroke::new(1.0, color::BORDER))
            .corner_radius(radius::MD)
            .inner_margin(egui::Margin::symmetric(space::MD as i8, space::SM as i8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = space::XS;

                // Row 1: segment count + currently playing range.
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(i18n::playback_segments_count(pb.segments.len()))
                            .font(theme::font(text::CAPTION))
                            .color(color::TEXT_MUTED),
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
                                    .font(theme::font(text::CAPTION))
                                    .color(color::ACCENT)
                                    .strong(),
                            );
                        });
                    }
                });

                // Row 2: 24-hour ruler ticks.
                let track_w = ui.available_width();
                let (ruler_rect, _) =
                    ui.allocate_exact_size(egui::vec2(track_w, 16.0), Sense::hover());
                paint_ruler(ui.painter(), ruler_rect);

                // Row 3: clickable 24-hour segment track.
                let (track_rect, mut resp) =
                    ui.allocate_exact_size(egui::vec2(track_w, TRACK_H), Sense::click());
                paint_track(ui.painter(), track_rect, pb);

                if let Some(pos) = resp.hover_pos() {
                    let frac =
                        ((pos.x - track_rect.left()) / track_rect.width().max(1.0)).clamp(0.0, 1.0);
                    let hover_t =
                        pb.day_start_unix + (f64::from(frac) * DAY_SECS as f64).round() as i64;
                    let x = pos.x.clamp(track_rect.left(), track_rect.right());
                    ui.painter().vline(
                        x,
                        track_rect.y_range(),
                        Stroke::new(1.0, color::TEXT_MUTED),
                    );
                    resp = resp.on_hover_text(format_hms(hover_t, pb.day_start_unix));
                }

                if resp.clicked()
                    && let Some(pos) = resp.interact_pointer_pos()
                {
                    let frac =
                        ((pos.x - track_rect.left()) / track_rect.width().max(1.0)).clamp(0.0, 1.0);
                    if let Some((from_unix, to_unix)) =
                        seek_target_at(&pb.segments, pb.day_start_unix, frac)
                    {
                        msgs.push(Msg::PlaybackPlay { from_unix, to_unix });
                    }
                }

                // Row 4: horizontal scrollable strip of segment chips.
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
                                let fg = if active {
                                    color::ON_ACCENT
                                } else {
                                    color::TEXT
                                };
                                let bg = if active {
                                    color::ACCENT_FILL
                                } else {
                                    color::BG_HOVER
                                };
                                let btn = egui::Button::new(
                                    RichText::new(label)
                                        .font(theme::font(text::CAPTION))
                                        .color(fg),
                                )
                                .fill(bg)
                                .stroke(if active {
                                    Stroke::new(1.0, color::ACCENT)
                                } else {
                                    Stroke::NONE
                                })
                                .corner_radius(radius::SM)
                                .min_size(egui::vec2(0.0, 22.0));
                                if ui.add(btn).clicked() {
                                    msgs.push(Msg::PlaybackPlay {
                                        from_unix: s,
                                        to_unix: e,
                                    });
                                }
                            }
                        });
                    });
            });
    });
    msgs
}

fn paint_ruler(painter: &egui::Painter, rect: Rect) {
    let step = if rect.width() < 480.0 { 6 } else { 3 };
    let mut h = 0;
    while h <= 24 {
        let frac = h as f32 / 24.0;
        let x = rect.left() + frac * rect.width();
        painter.vline(
            x,
            (rect.bottom() - 4.0)..=rect.bottom(),
            Stroke::new(1.0, color::BORDER_STRONG),
        );
        let align = if h == 0 {
            Align2::LEFT_TOP
        } else if h == 24 {
            Align2::RIGHT_TOP
        } else {
            Align2::CENTER_TOP
        };
        painter.text(
            Pos2::new(x, rect.top()),
            align,
            format!("{h:02}:00"),
            theme::font(10.5),
            color::TEXT_FAINT,
        );
        h += step;
    }
}

fn paint_track(painter: &egui::Painter, track: Rect, pb: &PlaybackState) {
    let r = egui::CornerRadius::same(radius::MD);
    painter.rect_filled(track, r, color::BG_INPUT);
    painter.rect_stroke(
        track,
        r,
        Stroke::new(1.0, color::BORDER),
        egui::StrokeKind::Inside,
    );

    let inner = track.shrink2(egui::vec2(1.0, 3.0));
    let bar_r = egui::CornerRadius::same(radius::SM);
    for &(s, e) in &pb.segments {
        let (x0, x1) = segment_bar_x(inner, pb.day_start_unix, s, e);
        let bar = Rect::from_min_max(Pos2::new(x0, inner.top()), Pos2::new(x1, inner.bottom()));
        painter.rect_filled(bar, bar_r, color::ACCENT_FILL);
    }

    if let Some((pf, pt)) = pb.playing {
        let (x0, x1) = segment_bar_x(inner, pb.day_start_unix, pf, pt);
        let bar = Rect::from_min_max(Pos2::new(x0, inner.top()), Pos2::new(x1, inner.bottom()));
        painter.rect_filled(bar, bar_r, color::ACCENT);

        let head_f = ((pf - pb.day_start_unix) as f32 / DAY_SECS as f32).clamp(0.0, 1.0);
        let head_x = inner.left() + head_f * inner.width();
        painter.vline(head_x, track.y_range(), Stroke::new(2.0, color::ON_ACCENT));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        // One segment from 06:00 to 07:00 (fraction 0.25 .. 0.29166...)
        let seg = (base + 6 * 3600, base + 7 * 3600);
        let segs = [seg];

        // Inside segment at 06:30 (fraction = 6.5 / 24): seeks from 06:30 to 07:00.
        let mid_frac = 6.5 / 24.0;
        assert_eq!(
            seek_target_at(&segs, base, mid_frac),
            Some((base + 6 * 3600 + 1800, seg.1))
        );

        // 2 minutes before segment start (within 5 min snap): snaps to full segment.
        let near_before = (6.0 * 3600.0 - 120.0) / DAY_SECS as f32;
        assert_eq!(seek_target_at(&segs, base, near_before), Some(seg));

        // 4 minutes after segment end (within 5 min snap): snaps to full segment.
        let near_after = (7.0 * 3600.0 + 240.0) / DAY_SECS as f32;
        assert_eq!(seek_target_at(&segs, base, near_after), Some(seg));

        // Far gap at 12:00 (5 hours away): None.
        assert_eq!(seek_target_at(&segs, base, 0.5), None);
    }

    #[test]
    fn segment_bar_x_clamps_and_enforces_min_width() {
        let base = 1_700_000_000;
        let track = Rect::from_min_size(Pos2::new(100.0, 0.0), egui::vec2(864.0, 20.0));

        // Normal 6-hour segment: 06:00..12:00 => 25%..50%.
        let (x0, x1) = segment_bar_x(track, base, base + 6 * 3600, base + 12 * 3600);
        assert!((x0 - (100.0 + 216.0)).abs() < 0.01);
        assert!((x1 - (100.0 + 432.0)).abs() < 0.01);

        // Tiny 1-second segment still gets MIN_BAR_W.
        let (x0, x1) = segment_bar_x(track, base, base + 1000, base + 1001);
        assert!((x1 - x0 - MIN_BAR_W).abs() < 0.01);

        // Out-of-range segment clamps to track bounds and preserves min width at right edge.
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
