//! The scheduled PTZ preset editor: a camera column on the left and, for the picked camera, the
//! master switch, the next run, the day strip and the schedule rows on the right.
//!
//! State, validation, the day strip and the next-run rule live in [`crate::preset_schedule`]; this
//! module only draws them and turns clicks into [`Msg`]s.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::accesskit::Live;
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Layout, Rect, RichText, Sense, Stroke, pos2, vec2,
};

use camdeck_config::model::Weekday;
use camdeck_core::ids::DeviceId;
use camdeck_core::traits::Preset;

use super::TileSource;
use super::icons::{self, Icon};
use super::ptz::resolve_preset_name;
use super::theme::{self, ButtonKind, DialogAction, Palette, radius, size, space, text};
use crate::camera_label::{camera_label, camera_labels_for};
use crate::i18n::{self, Key};
use crate::preset_schedule::{
    DAY_MINUTES, EditorRow, FocusTarget, ScheduleEditorState, StripSegment, day_span, day_strip,
    next_run, resolve_preset_id, shadowed_days,
};
use crate::state::{AppState, Msg, PtzCmd};
use crate::wiring::serials_match;

/// Weekday toggle buttons meet the UI DNA 28 x 28 minimum hit target with the standard 4 px gap.
const DAY_BTN_W: f32 = size::BUTTON_H_SM;
const DAY_BTN_H: f32 = size::BUTTON_H_SM;
const DAY_GAP: f32 = space::XS;
const ICON_BTN: f32 = size::BUTTON_H_SM;
/// A camera in the left column: 40 high, with a 40 x 24 thumbnail and 6 px between rows.
const CAMERA_ROW_H: f32 = 40.0;
const CAMERA_GAP: f32 = space::S6;
const THUMB_W: f32 = 40.0;
const THUMB_H: f32 = 24.0;
/// Height of the controls inside a row (every control including day buttons is 28 high).
const CONTROL_H: f32 = size::BUTTON_H_SM;
/// Vertical breathing room above and below controls inside a schedule card (border + inner pad).
const ROW_PAD_Y: f32 = space::XS;
/// A schedule row is one line of 36 px (28 px controls + 4 px top/bottom); rows sit 40 px apart.
const ROW_H: f32 = CONTROL_H + 2.0 * ROW_PAD_Y;
const ROW_GAP: f32 = space::XS;
const TIME_W: f32 = 72.0;
/// Width the preset field needs at least: the number and the start of its name.
#[cfg(test)]
const PRESET_MIN_W: f32 = 120.0;
const STRIP_H: f32 = 30.0;
const TICK_H: f32 = 16.0;
/// Upper bound of the preset field. Above the valid 255 so a bad number can be typed and flagged.
const PRESET_INPUT_MAX: u16 = 999;
/// Pane width from which the title and the master switch share a line.
const WIDE_PANE_W: f32 = 520.0;
/// Row width from which everything sits on one line: see [`single_line_min_w`].
const WIDE_ROW_W: f32 = 564.0;
/// How often the next-run line is refreshed while nobody touches the dialog.
const REFRESH: Duration = Duration::from_secs(30);

/// Result of rendering the dialog body, carried into the footer so Enter can trigger Save.
#[derive(Default)]
pub struct BodyOutcome {
    pub msgs: Vec<Msg>,
    pub field_enter: bool,
    pub popup_was_open: bool,
}

// ---------------------------------------------------------------------------------------------
// Pure helpers
// ---------------------------------------------------------------------------------------------

/// Height of a schedule row: 36 on one line; when the weekday buttons wrap below, 36 + 4 + 28 + 4.
fn row_height(narrow: bool) -> f32 {
    if narrow {
        ROW_H + space::XS + DAY_BTN_H + space::XS
    } else {
        ROW_H
    }
}

/// Width of the seven weekday buttons with their gaps.
fn days_w() -> f32 {
    7.0 * DAY_BTN_W + 6.0 * DAY_GAP
}

/// Row width needed for one line: switch, time, preset, weekdays, run now, remove, the gaps
/// between them and the card's padding and border.
#[cfg(test)]
fn single_line_min_w() -> f32 {
    let controls =
        size::TOGGLE_W + TIME_W + PRESET_MIN_W + days_w() + 2.0 * ICON_BTN + 5.0 * space::SM;
    controls + 2.0 * ROW_PAD_X + 2.0
}

/// Side padding of a row, inside its 1 px border: 8 in all (blueprint 5.6).
const ROW_PAD_X: f32 = space::SM - 1.0;

/// Whether a row `width` wide has its weekday buttons on the same line.
fn row_is_single_line(width: f32) -> bool {
    width >= WIDE_ROW_W
}

/// x offset of `minute` on a strip `width` wide.
fn minute_to_x(minute: u16, width: f32) -> f32 {
    width * f32::from(minute) / f32::from(DAY_MINUTES)
}

/// The minute under offset `x` of a strip `width` wide, clamped into the day.
fn x_to_minute(x: f32, width: f32) -> u16 {
    if width <= 0.0 {
        return 0;
    }
    let minute = (x / width * f32::from(DAY_MINUTES)).floor();
    minute.clamp(0.0, f32::from(DAY_MINUTES - 1)) as u16
}

/// "07:05"; 1440 reads "24:00" so the strip's right edge has a label.
fn hhmm(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

/// The colour of a preset on the strip: a small cycle of palette tones, so one preset keeps its
/// colour in the strip, its tooltip and the legend.
fn tone_for(p: &Palette, preset: u16) -> Color32 {
    [p.accent, p.online, p.warning, p.text_muted][usize::from(preset % 4)]
}

/// The name of preset number `number` on this camera, when the camera has one.
fn preset_name(
    presets: Option<&[Preset]>,
    names: Option<&BTreeMap<String, String>>,
    number: u16,
) -> Option<String> {
    let list = presets?;
    let id = resolve_preset_id(list, number)?;
    let (pos, preset) = list.iter().enumerate().find(|(_, p)| p.id == id)?;
    Some(resolve_preset_name(pos, preset, names))
}

/// "#3 Door", or "#3" when the camera has no such preset.
fn preset_title(
    presets: Option<&[Preset]>,
    names: Option<&BTreeMap<String, String>>,
    number: u16,
) -> String {
    match preset_name(presets, names, number) {
        Some(name) if !name.is_empty() => format!("#{number} {name}"),
        _ => format!("#{number}"),
    }
}

/// "Next run: 17:00 today, goes to #3 Door". `None` while the local time is unknown (no claim
/// about "today" can be made), the "nothing planned" line when no run is left.
fn next_run_line(
    mem: &ScheduleEditorState,
    now: Option<(Weekday, u16)>,
    title: &dyn Fn(u16) -> String,
) -> Option<String> {
    let (today, minute) = now?;
    Some(match next_run(&mem.rows, mem.enabled, today, minute) {
        Some(run) => {
            let when = i18n::preset_schedule_when(&run.time.to_string(), run.days_ahead, run.day);
            i18n::preset_schedule_next_run(&when, &title(run.preset))
        }
        None => i18n::t(Key::PresetScheduleNextNone).to_owned(),
    })
}

/// What a camera's row in the column shows: how many schedules it has and whether they are on.
/// The camera being edited reads from the editor, the others from the saved settings.
fn camera_summary(state: &AppState, mem: &ScheduleEditorState, id: &DeviceId) -> (usize, bool) {
    if mem.device.as_ref() == Some(id) {
        return (mem.rows.len(), mem.enabled && !mem.rows.is_empty());
    }
    state
        .settings
        .preset_schedules
        .get(id.as_str())
        .map_or((0, false), |s| {
            (s.entries.len(), s.enabled && !s.entries.is_empty())
        })
}

/// The messages that switch the dialog from camera `from` to `to`.
///
/// Nothing while the editor holds a row that cannot be saved: leaving would lose it, so the user
/// fixes it first. The edits are saved only when they differ from what is stored, since a save
/// closes the dialog and the open message that follows brings it back for `to`.
fn switch_msgs(
    state: &AppState,
    mem: &ScheduleEditorState,
    from: &DeviceId,
    to: &DeviceId,
) -> Vec<Msg> {
    if from == to || !mem.can_save() {
        return Vec::new();
    }
    let mut msgs = Vec::new();
    if let Some(schedule) = mem.to_schedule()
        && schedule != state.preset_schedule_for(from)
    {
        msgs.push(Msg::SavePresetSchedule {
            device: from.clone(),
            schedule,
        });
    }
    msgs.push(Msg::OpenPresetSchedule(to.clone()));
    msgs
}

/// The preset a "Run now" click moves to, when the camera has that preset.
fn run_now_target(
    presets: Option<&[Preset]>,
    row: &EditorRow,
) -> Option<camdeck_core::ids::PresetId> {
    if !row.preset_in_range() {
        return None;
    }
    resolve_preset_id(presets?, row.preset)
}

/// Why "Run now" cannot fire for `row`, or `None` when it is ready to run.
fn run_now_disabled_reason(presets: Option<&[Preset]>, row: &EditorRow) -> Option<String> {
    if !row.preset_in_range() {
        return Some(i18n::t(Key::PresetScheduleInvalidPreset).to_owned());
    }
    let Some(list) = presets else {
        return Some(i18n::t(Key::PtzNoPresets).to_owned());
    };
    if list.is_empty() {
        return Some(i18n::t(Key::PtzNoPresets).to_owned());
    }
    if resolve_preset_id(list, row.preset).is_none() {
        return Some(i18n::t(Key::PadNoPreset).replace("{n}", &row.preset.to_string()));
    }
    None
}

/// First validation reason blocking save, if any row is invalid.
fn first_invalid_reason(rows: &[EditorRow]) -> Option<&'static str> {
    for row in rows {
        if row.parsed_time().is_none() {
            return Some(i18n::t(Key::PresetScheduleInvalidTime));
        }
        if !row.preset_in_range() {
            return Some(i18n::t(Key::PresetScheduleInvalidPreset));
        }
        if !row.has_any_day() {
            return Some(i18n::t(Key::PresetScheduleNoDays));
        }
    }
    None
}

/// The hardware serial of `id`, from live tiles first and `state.names` as fallback.
fn device_serial(
    state: &AppState,
    tiles: Option<&dyn TileSource>,
    id: &DeviceId,
) -> Option<String> {
    tiles
        .and_then(|t| t.serial(id))
        .or_else(|| state.names.get(id).and_then(|v| v.serial.clone()))
}

/// Whether `id` currently advertises or holds presets.
fn device_has_presets(state: &AppState, tiles: Option<&dyn TileSource>, id: &DeviceId) -> bool {
    state.presets.get(id).is_some_and(|p| !p.is_empty())
        || tiles
            .and_then(|t| t.capabilities(id))
            .and_then(|c| c.ptz)
            .is_some_and(|p| p.presets)
}

/// Groups configured cameras by physical device: two entries whose serials match via
/// [`serials_match`] (e.g. an ONVIF LAN camera and its linked EZVIZ cloud twin) belong to one
/// group.
fn physical_camera_groups(state: &AppState, tiles: Option<&dyn TileSource>) -> Vec<Vec<DeviceId>> {
    let mut groups: Vec<(Vec<DeviceId>, Vec<String>)> = Vec::new();
    for cam in &state.cameras {
        let serial = device_serial(state, tiles, &cam.id);
        let matched = serial.as_deref().and_then(|s| {
            groups
                .iter_mut()
                .find(|(_, serials)| serials.iter().any(|existing| serials_match(existing, s)))
        });
        if let Some((members, serials)) = matched {
            members.push(cam.id.clone());
            if let Some(s) = serial {
                serials.push(s);
            }
        } else {
            groups.push((vec![cam.id.clone()], serial.into_iter().collect()));
        }
    }
    groups.into_iter().map(|(members, _)| members).collect()
}

/// Picks the canonical provider for one physical camera group:
/// 1. Prefer a provider that has presets (so schedules bind to the preset-capable device).
/// 2. Prefer the LAN tile over a cloud bridge (matches `hidden_bridge_cameras` and `Tiles::preset_device`).
/// 3. Prefer an entry that already holds a saved schedule.
/// 4. Keep list order on ties.
fn pick_group_provider(
    state: &AppState,
    tiles: Option<&dyn TileSource>,
    members: &[DeviceId],
) -> Option<DeviceId> {
    members
        .iter()
        .enumerate()
        .max_by_key(|(idx, id)| {
            (
                device_has_presets(state, tiles, id),
                !id.is_bridge(),
                state.settings.preset_schedules.contains_key(id.as_str()),
                std::cmp::Reverse(*idx),
            )
        })
        .map(|(_, id)| id.clone())
}

/// The deduplicated physical camera ids, in list order, each bound to its canonical provider.
pub fn camera_ids_with_tiles(state: &AppState, tiles: Option<&dyn TileSource>) -> Vec<DeviceId> {
    physical_camera_groups(state, tiles)
        .into_iter()
        .filter_map(|members| pick_group_provider(state, tiles, &members))
        .collect()
}

/// Resolves `device` to the canonical provider of its physical camera group (for example,
/// mapping a linked cloud twin to its preset-capable LAN tile).
pub fn canonical_device(
    state: &AppState,
    tiles: Option<&dyn TileSource>,
    device: &DeviceId,
) -> DeviceId {
    physical_camera_groups(state, tiles)
        .into_iter()
        .find(|members| members.contains(device))
        .and_then(|members| pick_group_provider(state, tiles, &members))
        .unwrap_or_else(|| device.clone())
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

/// `text` laid out on one line that ends in an ellipsis instead of running past `max_w`.
fn one_line(
    ui: &egui::Ui,
    text: &str,
    font: egui::FontId,
    color: Color32,
    max_w: f32,
) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, color, max_w.max(0.0));
    job.wrap.max_rows = 1;
    ui.painter().layout_job(job)
}

/// One camera in the left column: icon tile, name, schedule count and a dot when it runs.
fn camera_row(
    ui: &mut egui::Ui,
    name: &str,
    subtitle: &str,
    active: bool,
    selected: bool,
    blocked: bool,
) -> egui::Response {
    let p = theme::palette();
    let sense = if blocked {
        Sense::hover()
    } else {
        Sense::click()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), CAMERA_ROW_H), sense);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, !blocked, selected, name));
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_description(subtitle);
    });
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let r = CornerRadius::same(radius::LG);
    if selected {
        ui.painter().rect_filled(rect, r, p.accent_soft);
        ui.painter().rect_filled(
            theme::selected_row_bar(rect),
            CornerRadius::same(2),
            p.accent,
        );
    } else if resp.hovered() && !blocked {
        ui.painter().rect_filled(rect, r, p.bg_active);
    }
    theme::paint_focus_ring(ui, &resp, radius::LG);

    let tile = Rect::from_min_size(
        pos2(
            rect.left() + space::SM + 2.0,
            rect.center().y - THUMB_H / 2.0,
        ),
        vec2(THUMB_W, THUMB_H),
    );
    let tile_r = CornerRadius::same(radius::MD);
    ui.painter().rect_filled(tile, tile_r, p.bg_card);
    ui.painter().rect_stroke(
        tile,
        tile_r,
        Stroke::new(1.0, p.border),
        egui::StrokeKind::Inside,
    );
    let icon_fg = if selected { p.accent } else { p.text_muted };
    icons::paint(
        ui.painter(),
        Rect::from_center_size(tile.center(), vec2(14.0, 14.0)),
        Icon::Camera,
        icon_fg,
    );

    let text_x = tile.right() + space::S10;
    let max_w = rect.right() - space::XL - text_x;
    let name_fg = if blocked { p.text_muted } else { p.text };
    let name_font = if selected {
        theme::font_semibold(text::BODY)
    } else {
        theme::font(text::BODY)
    };
    let title = one_line(ui, name, name_font, name_fg, max_w);
    let sub = one_line(
        ui,
        subtitle,
        theme::font(text::CAPTION),
        p.text_muted,
        max_w,
    );
    let top = rect.center().y - (title.size().y + sub.size().y + 1.0) / 2.0;
    let sub_y = top + title.size().y + 1.0;
    ui.painter().galley(pos2(text_x, top), title, name_fg);
    ui.painter().galley(pos2(text_x, sub_y), sub, p.text_muted);

    if active {
        ui.painter().circle_filled(
            pos2(rect.right() - space::S14, rect.center().y),
            4.0,
            p.accent,
        );
    }
    if !blocked {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// The deduplicated ids of every physical camera, in list order (using `state.names`).
#[cfg(test)]
fn camera_ids(state: &AppState) -> Vec<DeviceId> {
    camera_ids_with_tiles(state, None)
}

/// The left column: one entry per physical camera, the open one picked.
fn camera_column(
    ui: &mut egui::Ui,
    state: &AppState,
    ids: &[DeviceId],
    device: &DeviceId,
    mem: &ScheduleEditorState,
    avail_h: f32,
    msgs: &mut Vec<Msg>,
) {
    let p = theme::palette();
    egui::ScrollArea::vertical()
        .id_salt("camdeck.preset_schedule.cameras")
        .max_height(avail_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::new()
                .fill(p.bg_rail)
                .inner_margin(egui::Margin::symmetric(space::S10 as i8, space::MD as i8))
                .show(ui, |ui| {
                    ui.set_min_height((avail_h - space::XL).max(0.0));
                    ui.spacing_mut().item_spacing.y = CAMERA_GAP;
                    ui.add_space(space::XXS);
                    let heading = i18n::t(Key::PresetScheduleCameras);
                    ui.label(
                        RichText::new(heading)
                            .size(text::CAPTION)
                            .color(p.text_muted),
                    );
                    ui.add_space(space::XS);
                    let blocked = !mem.can_save();
                    let labels = camera_labels_for(state, ids);
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .accessibility_role(egui::Role::TabList)
                            .accessibility_label(heading),
                        |ui| {
                            ui.spacing_mut().item_spacing.y = CAMERA_GAP;
                            for (cam_id, name) in ids.iter().zip(labels) {
                                let selected = cam_id == device;
                                let (count, active) = camera_summary(state, mem, cam_id);
                                let sub = i18n::preset_schedule_count(count);
                                let cant_leave = blocked && !selected;
                                let resp =
                                    camera_row(ui, &name, &sub, active, selected, cant_leave);
                                let tip = if cant_leave {
                                    i18n::t(Key::PresetScheduleUnsavedKept).to_owned()
                                } else {
                                    name.clone()
                                };
                                if resp.on_hover_text(tip).clicked() && !cant_leave {
                                    msgs.extend(switch_msgs(state, mem, device, cam_id));
                                }
                            }
                        },
                    );
                });
        });
}

/// Inner corner radius of a strip segment, inset 3 px inside its `radius::MD` frame.
const STRIP_SEG_RADIUS: u8 = radius::MD.saturating_sub(3);

/// The strip of one day: where the schedule parks the camera, with a marker for now, the hour
/// ticks and a legend of the presets in use.
fn day_strip_view(
    ui: &mut egui::Ui,
    rows: &[EditorRow],
    enabled: bool,
    now: Option<(Weekday, u16)>,
    title: &dyn Fn(u16) -> String,
) {
    let p = theme::palette();
    let heading = match now {
        Some((day, _)) => format!(
            "{} \u{b7} {}",
            i18n::t(Key::PresetScheduleStripLabel),
            i18n::weekday_full(day)
        ),
        None => i18n::t(Key::PresetScheduleStripLabel).to_owned(),
    };
    ui.label(
        RichText::new(&heading)
            .size(text::CAPTION)
            .color(p.text_muted),
    );
    ui.add_space(space::XS);

    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), STRIP_H), Sense::hover());
    let frame_r = CornerRadius::same(radius::MD);
    ui.painter().rect_filled(rect, frame_r, p.bg_input);
    ui.painter().rect_stroke(
        rect,
        frame_r,
        Stroke::new(1.0, p.border),
        egui::StrokeKind::Inside,
    );

    if !enabled {
        let off_note = i18n::t(Key::PresetScheduleNextNone);
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            off_note,
            theme::font(text::CAPTION),
            p.text_muted,
        );
        let summary = format!("{heading}: {off_note}");
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, summary.clone()));
        return;
    }

    let day = now.map_or(Weekday::Mon, |(d, _)| d);
    let now_minute = now.map(|(_, m)| m);
    let segments = day_strip(rows, day);
    let summary_parts: Vec<String> = segments
        .iter()
        .filter(|s| s.preset.is_some())
        .map(|s| strip_tooltip(s, title))
        .collect();
    let strip_summary = if summary_parts.is_empty() {
        format!("{heading}: {}", i18n::t(Key::PresetScheduleNextNone))
    } else {
        format!("{heading}: {}", summary_parts.join(", "))
    };
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, strip_summary.clone()));

    let seg_r = CornerRadius::same(STRIP_SEG_RADIUS);
    for seg in &segments {
        let Some(preset) = seg.preset else { continue };
        let x0 = rect.left() + minute_to_x(seg.start, rect.width());
        let x1 = rect.left() + minute_to_x(seg.end, rect.width());
        let cell = Rect::from_min_max(
            pos2(x0 + 1.0, rect.top() + 3.0),
            pos2(x1 - 1.0, rect.bottom() - 3.0),
        );
        if cell.width() < 1.0 {
            continue;
        }
        let tone = tone_for(p, preset);
        ui.painter()
            .rect_filled(cell, seg_r, tone.gamma_multiply(0.45));
        ui.painter().rect_stroke(
            cell,
            seg_r,
            Stroke::new(1.0, tone),
            egui::StrokeKind::Inside,
        );
        let label = format!("#{preset}");
        let galley = ui
            .painter()
            .layout_no_wrap(label, theme::font(text::CAPTION), p.text);
        if galley.size().x + space::SM <= cell.width() {
            ui.painter()
                .galley(cell.center() - galley.size() / 2.0, galley, p.text);
        }
    }
    if let Some(minute) = now_minute {
        let x = rect.left() + minute_to_x(minute, rect.width());
        ui.painter()
            .vline(x, rect.y_range(), Stroke::new(2.0, p.accent));
        let tri = vec![
            pos2(x - 3.0, rect.top()),
            pos2(x + 3.0, rect.top()),
            pos2(x, rect.top() + 5.0),
        ];
        ui.painter()
            .add(egui::Shape::convex_polygon(tri, p.accent, Stroke::NONE));
    }
    if let Some(pos) = resp.hover_pos() {
        let minute = x_to_minute(pos.x - rect.left(), rect.width());
        if let Some(seg) = segments.iter().find(|s| (s.start..s.end).contains(&minute)) {
            let tip = strip_tooltip(seg, title);
            resp.on_hover_text(tip);
        }
    }

    // Hour ticks under the strip.
    let (ticks, _) = ui.allocate_exact_size(vec2(rect.width(), TICK_H), Sense::hover());
    for hour in [0_u16, 6, 12, 18, 24] {
        let x = ticks.left() + minute_to_x(hour * 60, ticks.width());
        ui.painter().vline(
            x.clamp(ticks.left() + 0.5, ticks.right() - 0.5),
            ticks.top()..=(ticks.top() + 3.0),
            Stroke::new(1.0, p.border_strong),
        );
        let align = match hour {
            0 => Align2::LEFT_TOP,
            24 => Align2::RIGHT_TOP,
            _ => Align2::CENTER_TOP,
        };
        ui.painter().text(
            pos2(x, ticks.top() + 3.0),
            align,
            hhmm(hour * 60),
            theme::font(text::CAPTION),
            p.text_muted,
        );
    }

    // Legend: each preset the day uses, once, in the colour of its stretch.
    let mut used: Vec<u16> = segments.iter().filter_map(|s| s.preset).collect();
    used.sort_unstable();
    used.dedup();
    if !used.is_empty() {
        ui.add_space(space::XS);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(space::MD, space::XXS);
            for preset in used {
                let (swatch, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                let tone = tone_for(p, preset);
                ui.painter().rect_filled(
                    swatch,
                    CornerRadius::same(STRIP_SEG_RADIUS),
                    tone.gamma_multiply(0.7),
                );
                ui.painter().rect_stroke(
                    swatch,
                    CornerRadius::same(STRIP_SEG_RADIUS),
                    Stroke::new(1.0, tone),
                    egui::StrokeKind::Inside,
                );
                ui.label(
                    RichText::new(title(preset))
                        .size(text::CAPTION)
                        .color(p.text_muted),
                );
            }
        });
    }
}

/// "07:00 - 12:30 \u{b7} #2 Door" for a stretch of the strip; just the range before the first run.
fn strip_tooltip(seg: &StripSegment, title: &dyn Fn(u16) -> String) -> String {
    let range = format!("{} - {}", hhmm(seg.start), hhmm(seg.end));
    match seg.preset {
        Some(preset) => format!("{range} \u{b7} {}", title(preset)),
        None => range,
    }
}

/// Fill, letter and outline of a weekday toggle chip across active, off-row, hover, pressed and
/// missing-days states. Every pair is opaque and meets WCAG AA (>= 4.5:1 text, >= 3:1 UI).
fn day_chip_look(
    p: &Palette,
    on: bool,
    row_off: bool,
    hovered: bool,
    pressed: bool,
    missing_days: bool,
) -> (Color32, Color32, Stroke) {
    if on {
        if row_off {
            let fill = if hovered || pressed {
                p.bg_hover
            } else {
                p.bg_active
            };
            (fill, p.text, Stroke::new(1.0, p.border_strong))
        } else {
            let fill = if hovered || pressed {
                p.accent_fill_hover
            } else {
                p.accent_fill
            };
            (fill, p.on_accent, Stroke::NONE)
        }
    } else {
        let fill = if pressed {
            p.bg_active
        } else if hovered {
            p.bg_hover
        } else {
            p.transparent
        };
        let letter = if hovered || pressed {
            p.text
        } else {
            p.text_muted
        };
        let border = if missing_days {
            p.danger
        } else {
            p.border_strong
        };
        (fill, letter, Stroke::new(1.0, border))
    }
}

/// The seven weekday toggle chips of a row inside a named AccessKit group.
fn day_chips(ui: &mut egui::Ui, row: &mut EditorRow) {
    let p = theme::palette();
    let off = !row.enabled;
    let missing_days = !row.has_any_day();
    ui.horizontal(|ui| {
        ui.spacing_mut().interact_size.y = DAY_BTN_H;
        ui.scope_builder(
            egui::UiBuilder::new()
                .layout(Layout::left_to_right(Align::Center))
                .accessibility_role(egui::Role::Group)
                .accessibility_label(i18n::t(Key::PresetScheduleDays)),
            |ui| {
                ui.spacing_mut().item_spacing.x = DAY_GAP;
                for (day_i, &wd) in Weekday::ALL.iter().enumerate() {
                    let on = row.days[day_i];
                    let short = i18n::weekday_short(wd);
                    let day_name = i18n::weekday_full(wd);
                    let font = if on {
                        theme::font_semibold(text::CAPTION)
                    } else {
                        theme::font(text::CAPTION)
                    };
                    let measure =
                        ui.painter()
                            .layout_no_wrap(short.to_owned(), font.clone(), p.text);
                    let w = (measure.size().x + 2.0 * space::XS).ceil().max(DAY_BTN_W);
                    let (rect, resp) = ui.allocate_exact_size(vec2(w, DAY_BTN_H), Sense::click());
                    let resp = resp
                        .on_hover_text(day_name)
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    resp.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, on, day_name)
                    });
                    if ui.is_rect_visible(rect) {
                        let (fill, fg, stroke) = day_chip_look(
                            p,
                            on,
                            off,
                            resp.hovered(),
                            resp.is_pointer_button_down_on(),
                            missing_days,
                        );
                        let r = CornerRadius::same(radius::MD);
                        ui.painter().rect_filled(rect, r, fill);
                        if stroke != Stroke::NONE {
                            ui.painter()
                                .rect_stroke(rect, r, stroke, egui::StrokeKind::Inside);
                        }
                        let galley = ui.painter().layout_no_wrap(short.to_owned(), font, fg);
                        ui.painter()
                            .galley(rect.center() - galley.size() / 2.0, galley, fg);
                        theme::paint_focus_ring(ui, &resp, radius::MD);
                    }
                    if resp.clicked() {
                        row.days[day_i] = !row.days[day_i];
                    }
                }
            },
        );
    });
}

/// What a row asks for besides editing itself.
enum RowAction {
    Remove,
    RunNow(camdeck_core::ids::PresetId),
}

/// Circles `resp` in the 2 px danger border: the field holds a value that cannot be saved.
fn flag_invalid(ui: &egui::Ui, resp: &egui::Response) {
    ui.painter().rect_stroke(
        resp.rect,
        CornerRadius::same(radius::CONTROL),
        Stroke::new(2.0, theme::palette().danger),
        egui::StrokeKind::Inside,
    );
}

/// One schedule, 36 px high on one line: switch, time, preset, weekdays, run now and remove. When
/// the row is too narrow for that the weekday buttons drop to a second line inside the same card.
/// Complaints follow below.
#[allow(clippy::too_many_arguments)]
fn schedule_row(
    ui: &mut egui::Ui,
    idx: usize,
    row: &mut EditorRow,
    focus_target: &mut Option<FocusTarget>,
    field_enter: &mut bool,
    shadowed: Option<[bool; 7]>,
    presets: Option<&[Preset]>,
    names: Option<&BTreeMap<String, String>>,
) -> Option<RowAction> {
    let p = theme::palette();
    let mut action = None;
    let row_valid = row.is_valid();
    let border = if !row_valid {
        p.danger
    } else if shadowed.is_some() {
        p.warning
    } else {
        p.border
    };
    let single = row_is_single_line(ui.available_width());
    let pad_y = (ROW_PAD_Y - 1.0).max(0.0) as i8;
    let row_summary = format!(
        "{} \u{b7} {}",
        row.time_text.trim(),
        preset_title(presets, names, row.preset)
    );
    ui.scope_builder(
        egui::UiBuilder::new()
            .accessibility_role(egui::Role::Group)
            .accessibility_label(row_summary),
        |ui| {
            egui::Frame::new()
                .fill(p.bg_card)
                .stroke(Stroke::new(1.0, border))
                .corner_radius(CornerRadius::same(radius::LG))
                .inner_margin(egui::Margin::symmetric(ROW_PAD_X as i8, pad_y))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(row_height(!single) - 2.0 * (f32::from(pad_y) + 1.0));
                    // Lines are placed by hand below, and every control on the first line is 28 high.
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.spacing_mut().interact_size.y = CONTROL_H;
                    // The theme's tall button padding would push the number field past 28.
                    ui.spacing_mut().button_padding.y = 3.0;
                    let sub_fg = p.text_muted;
                    let time_ok = row.parsed_time().is_some();
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = space::SM;
                        let switch_label = i18n::t(Key::PresetScheduleRowEnabled);
                        theme::toggle_switch(ui, &mut row.enabled, switch_label)
                            .on_hover_text(switch_label);

                        let time_label = i18n::t(Key::PresetScheduleTime);
                        let edit = ui
                            .add(
                                egui::TextEdit::singleline(&mut row.time_text)
                                    .font(egui::TextStyle::Monospace)
                                    .hint_text("07:00")
                                    .desired_width(TIME_W)
                                    .min_size(vec2(TIME_W, CONTROL_H)),
                            )
                            .on_hover_text(time_label);
                        ui.ctx().accesskit_node_builder(edit.id, |node| {
                            node.set_label(time_label);
                        });
                        let want_focus = matches!(
                            *focus_target,
                            Some(FocusTarget::FirstControl) if idx == 0
                        ) || matches!(
                            *focus_target,
                            Some(FocusTarget::RowTime(i)) if i == idx
                        );
                        if want_focus {
                            *focus_target = None;
                            theme::focus_if(ui, &edit, true);
                        }
                        if theme::text_edit_enter(ui, &edit) {
                            *field_enter = true;
                        }
                        if !time_ok {
                            flag_invalid(ui, &edit);
                        }

                        let preset_ok = row.preset_in_range();
                        let target = run_now_target(presets, row);
                        let name = preset_ok
                            .then(|| preset_name(presets, names, row.preset))
                            .flatten();

                        // Wider than the valid range on purpose: an out-of-range number stays visible and
                        // is flagged below instead of being clamped silently.
                        let preset_label = i18n::t(Key::PresetSchedulePreset);
                        let preset_resp = ui
                            .add(
                                egui::DragValue::new(&mut row.preset)
                                    .range(0..=PRESET_INPUT_MAX)
                                    .prefix("#"),
                            )
                            .on_hover_text(preset_label);
                        ui.ctx().accesskit_node_builder(preset_resp.id, |node| {
                            node.set_label(preset_label);
                            if let Some(ref desc) = name {
                                node.set_description(desc.as_str());
                            }
                        });
                        if !preset_ok {
                            flag_invalid(ui, &preset_resp);
                        } else {
                            theme::paint_focus_ring(ui, &preset_resp, radius::CONTROL);
                        }

                        // Trailing controls are laid out strictly left-to-right so keyboard Tab
                        // order matches visual order: [weekdays] -> Run now -> Remove.
                        let trailing = 2.0 * ICON_BTN
                            + space::SM
                            + if single { days_w() + space::SM } else { 0.0 };
                        if let Some(name) = name {
                            let max_w = (ui.available_width() - trailing - space::SM).max(0.0);
                            if max_w > 16.0 {
                                ui.scope(|ui| {
                                    ui.set_max_width(max_w);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&name).size(text::CAPTION).color(sub_fg),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&name);
                                });
                            }
                        }

                        let slack = (ui.available_width() - trailing).max(0.0);
                        if slack > 0.0 {
                            ui.add_space(slack);
                        }
                        if single {
                            day_chips(ui, row);
                        }
                        let run_label = i18n::t(Key::PresetScheduleRunNow);
                        let disabled_reason = target
                            .is_none()
                            .then(|| run_now_disabled_reason(presets, row))
                            .flatten();
                        let run_tip = disabled_reason.as_deref().unwrap_or(run_label);
                        let run = icons::button_sized(
                            ui,
                            Icon::Play,
                            run_tip,
                            target.is_some(),
                            false,
                            ICON_BTN,
                        );
                        if let Some(ref reason) = disabled_reason {
                            ui.ctx().accesskit_node_builder(run.id, |node| {
                                node.set_label(run_label);
                                node.set_description(reason.as_str());
                            });
                        }
                        if run.clicked()
                            && let Some(id) = target
                        {
                            action = Some(RowAction::RunNow(id));
                        }
                        let remove = icons::button_sized(
                            ui,
                            Icon::Trash,
                            i18n::t(Key::PresetScheduleRemove),
                            true,
                            false,
                            ICON_BTN,
                        );
                        if remove.clicked() {
                            action = Some(RowAction::Remove);
                        }
                    });

                    if !single {
                        ui.add_space(space::XS);
                        day_chips(ui, row);
                        ui.add_space(space::XS);
                    }

                    let complaints = [
                        (!time_ok, Key::PresetScheduleInvalidTime),
                        (!row.preset_in_range(), Key::PresetScheduleInvalidPreset),
                        (!row.has_any_day(), Key::PresetScheduleNoDays),
                    ];
                    for (show, key) in complaints {
                        if show {
                            ui.add_space(space::XS);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = space::XS;
                                icons::glyph(ui, Icon::Warning, 12.0, p.danger);
                                let lbl = ui.label(
                                    RichText::new(i18n::t(key))
                                        .size(text::CAPTION)
                                        .color(p.danger),
                                );
                                ui.ctx().accesskit_node_builder(lbl.id, |node| {
                                    node.set_live(Live::Polite);
                                });
                            });
                        }
                    }
                    if let Some(days) = shadowed {
                        ui.add_space(space::XS);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = space::XS;
                            icons::glyph(ui, Icon::Warning, 14.0, p.warning);
                            let lbl = ui.label(
                                RichText::new(i18n::preset_schedule_shadowed(&day_span(&days)))
                                    .size(text::CAPTION)
                                    .color(p.warning),
                            );
                            ui.ctx().accesskit_node_builder(lbl.id, |node| {
                                node.set_live(Live::Polite);
                            });
                        });
                    }
                });
        },
    );
    action
}

/// The right pane: header, day strip, schedule rows and the add button.
#[allow(clippy::too_many_arguments)]
fn editor_pane(
    ui: &mut egui::Ui,
    state: &AppState,
    ids: &[DeviceId],
    device: &DeviceId,
    mem: &mut ScheduleEditorState,
    now: Option<(Weekday, u16)>,
    inner_w: f32,
    field_enter: &mut bool,
    msgs: &mut Vec<Msg>,
) {
    let p = theme::palette();
    let presets = state.presets.get(device).map(Vec::as_slice);
    let names = state.preset_names_for(device);
    let title = |n: u16| preset_title(presets, names, n);

    // Header: camera name and next run, with the master switch.
    let next = next_run_line(mem, now, &title);
    let header = |ui: &mut egui::Ui| {
        ui.label(
            RichText::new(camera_label(state, ids, device))
                .font(theme::font_semibold(text::TITLE))
                .color(p.text),
        );
        if let Some(line) = &next {
            ui.label(RichText::new(line).size(text::BODY_SM).color(p.text_muted));
        }
    };
    let master_label = i18n::t(Key::PresetScheduleEnable);
    if inner_w >= WIDE_PANE_W {
        ui.horizontal(|ui| {
            ui.scope(|ui| {
                ui.set_max_width((inner_w - 230.0).max(120.0));
                ui.vertical(header);
            });
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                theme::toggle_switch(ui, &mut mem.enabled, master_label);
                ui.label(
                    RichText::new(master_label)
                        .size(text::BODY_SM)
                        .color(p.text_muted),
                );
            });
        });
    } else {
        header(ui);
        ui.add_space(space::XS);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(master_label)
                    .size(text::BODY_SM)
                    .color(p.text_muted),
            );
            theme::toggle_switch(ui, &mut mem.enabled, master_label);
        });
    }
    ui.add_space(space::MD);

    day_strip_view(ui, &mem.rows, mem.enabled, now, &title);
    ui.add_space(space::LG);

    if mem.rows.is_empty() {
        ui.label(
            RichText::new(i18n::t(Key::PresetScheduleEmpty))
                .size(text::BODY)
                .color(p.text_muted),
        );
        ui.add_space(space::SM);
    } else {
        let shadowed = shadowed_days(&mem.rows);
        let mut remove_idx = None;
        ui.spacing_mut().item_spacing.y = ROW_GAP;
        for (idx, row) in mem.rows.iter_mut().enumerate() {
            let acted = ui
                .push_id(("preset_schedule_row", idx), |ui| {
                    schedule_row(
                        ui,
                        idx,
                        row,
                        &mut mem.focus_target,
                        field_enter,
                        shadowed.get(idx).copied().flatten(),
                        presets,
                        names,
                    )
                })
                .inner;
            match acted {
                Some(RowAction::Remove) => remove_idx = Some(idx),
                Some(RowAction::RunNow(id)) => {
                    msgs.push(Msg::Ptz(device.clone(), PtzCmd::Goto(id)));
                }
                None => {}
            }
        }
        if let Some(i) = remove_idx {
            mem.remove_row(i);
        }
        ui.add_space(space::SM - ROW_GAP);
    }

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(space::MD, space::XS);
        let add = theme::icon_text_button(
            ui,
            ButtonKind::Secondary,
            Some(Icon::Plus),
            i18n::t(Key::PresetScheduleAdd),
            false,
            true,
        );
        let want_add_focus = matches!(mem.focus_target, Some(FocusTarget::AddButton))
            || (mem.rows.is_empty() && matches!(mem.focus_target, Some(FocusTarget::FirstControl)));
        if want_add_focus {
            mem.focus_target = None;
            theme::focus_if(ui, &add, true);
        }
        if add.clicked() {
            mem.add_row();
        }
        ui.label(
            RichText::new(i18n::t(Key::PresetScheduleHoldHint))
                .size(text::CAPTION)
                .color(p.text_muted),
        );
    });
}

/// Renders the body of the Preset Schedule dialog using live tile metadata (for linked-camera
/// deduplication and preset-provider resolution). Returns [`BodyOutcome`] for the footer.
pub fn show_body_with_tiles(
    ui: &mut egui::Ui,
    state: &AppState,
    tiles: Option<&dyn TileSource>,
    device: &DeviceId,
    mem: &mut ScheduleEditorState,
    now: Option<(Weekday, u16)>,
) -> BodyOutcome {
    let p = theme::palette();
    ui.ctx().request_repaint_after(REFRESH);
    let popup_was_open = egui::Popup::is_any_open(ui.ctx());
    let total = ui.available_size();
    let avail_h = total.y.max(64.0);
    let nav_min = 176.0_f32.min(total.x * 0.4);
    let nav_w = (total.x * 0.34).clamp(nav_min, 244.0);
    let content_w = (total.x - nav_w - 1.0).max(0.0);

    let ids = camera_ids_with_tiles(state, tiles);
    let active_device = canonical_device(state, tiles, device);

    let mut msgs = Vec::new();
    let mut field_enter = false;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;

        let nav_size = vec2(nav_w, avail_h);
        ui.allocate_ui_with_layout(nav_size, Layout::top_down(Align::Min), |ui| {
            ui.set_min_size(nav_size);
            ui.set_max_size(nav_size);
            camera_column(ui, state, &ids, &active_device, mem, avail_h, &mut msgs);
        });

        let (div, _) = ui.allocate_exact_size(vec2(1.0, avail_h), Sense::hover());
        ui.painter()
            .vline(div.center().x, div.y_range(), Stroke::new(1.0, p.border));

        let pad_x: i8 = if content_w >= 560.0 {
            space::XL as i8
        } else {
            space::LG as i8
        };
        let pane_size = vec2(content_w, avail_h);
        ui.allocate_ui_with_layout(pane_size, Layout::top_down(Align::Min), |ui| {
            ui.set_min_size(pane_size);
            ui.set_max_size(pane_size);
            egui::ScrollArea::both()
                .id_salt("camdeck.preset_schedule.pane")
                .max_width(content_w)
                .max_height(avail_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Frame::new()
                        .fill(p.bg_panel)
                        .inner_margin(egui::Margin::symmetric(pad_x, space::LG as i8))
                        .show(ui, |ui| {
                            // Measured inside the frame and scroll area, which keep room for margins and the bar.
                            // Rounded down by a pixel: the bar's width is fractional, and a
                            // content a hair wider than the area would push the pane out of it.
                            let inner_w = (ui.available_width().floor() - 1.0).max(160.0);
                            ui.set_width(inner_w);
                            editor_pane(
                                ui,
                                state,
                                &ids,
                                &active_device,
                                mem,
                                now,
                                inner_w,
                                &mut field_enter,
                                &mut msgs,
                            );
                        });
                });
        });
    });
    BodyOutcome {
        msgs,
        field_enter,
        popup_was_open,
    }
}

/// Renders the body of the Preset Schedule dialog without live tile metadata (uses `state.names`).
pub fn show_body(
    ui: &mut egui::Ui,
    state: &AppState,
    device: &DeviceId,
    mem: &mut ScheduleEditorState,
    now: Option<(Weekday, u16)>,
) -> Vec<Msg> {
    show_body_with_tiles(ui, state, None, device, mem, now).msgs
}

/// The footer's buttons, in the order [`theme::dialog_actions`] reports clicks.
const FOOTER_CANCEL: usize = 0;
const FOOTER_DONE: usize = 1;

/// What a click on footer button `clicked` does. Cancel drops the edits and closes, the same as
/// the title bar's X and Esc (which clear the editor when the dialog closes). Done saves when
/// every row is valid; the dialog closes once the save is applied.
fn footer_click(
    clicked: Option<usize>,
    device: &DeviceId,
    mem: &mut ScheduleEditorState,
    msgs: &mut Vec<Msg>,
) {
    match clicked {
        Some(FOOTER_CANCEL) => {
            mem.clear();
            msgs.push(Msg::CloseDialog);
        }
        Some(FOOTER_DONE) if mem.can_save() => {
            if let Some(schedule) = mem.to_schedule() {
                msgs.push(Msg::SavePresetSchedule {
                    device: device.clone(),
                    schedule,
                });
                mem.clear();
            }
        }
        _ => {}
    }
}

/// Renders the footer with Enter-to-save support from [`show_body_with_tiles`].
pub fn show_footer_outcome(
    ui: &mut egui::Ui,
    device: &DeviceId,
    mem: &mut ScheduleEditorState,
    body: BodyOutcome,
) -> Vec<Msg> {
    let p = theme::palette();
    let can_save = mem.can_save();
    let disabled_tip = first_invalid_reason(&mem.rows);
    let mut primary = DialogAction::primary(i18n::t(Key::PresetScheduleDone)).enabled(can_save);
    if let Some(tip) = disabled_tip {
        primary = primary.disabled_tip(tip);
    }
    let actions = [DialogAction::ghost(i18n::cancel()), primary];
    let mut msgs = body.msgs;
    ui.horizontal(|ui| {
        let buttons_w = 2.0 * (size::DIALOG_BUTTON_MIN_W + 32.0) + space::SM;
        let note_w = (ui.available_width() - buttons_w - space::MD).max(0.0);
        ui.scope(|ui| {
            ui.set_max_width(note_w);
            ui.label(
                RichText::new(i18n::t(Key::PresetScheduleHint))
                    .size(text::CAPTION)
                    .color(p.text_muted),
            );
        });
        let clicked = theme::dialog_actions(ui, &actions);
        let triggered = clicked.or_else(|| {
            (can_save && theme::dialog_enter(ui, body.field_enter, body.popup_was_open))
                .then_some(FOOTER_DONE)
        });
        footer_click(triggered, device, mem, &mut msgs);
    });
    msgs
}

/// Renders the footer: the note on the left, "Cancel" and "Done" (save and close) on the right.
/// `msgs` are the body's messages, passed on.
pub fn show_footer(
    ui: &mut egui::Ui,
    device: &DeviceId,
    mem: &mut ScheduleEditorState,
    msgs: Vec<Msg>,
) -> Vec<Msg> {
    show_footer_outcome(
        ui,
        device,
        mem,
        BodyOutcome {
            msgs,
            field_enter: false,
            popup_was_open: false,
        },
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use camdeck_config::model::{CameraConfig, Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::ids::{PresetId, PresetKey, ProviderId};

    use super::*;

    /// Body width inside the narrowest dialog.
    const NARROW: (f32, f32) = (560.0, 420.0);
    const WIDE: (f32, f32) = (820.0, 520.0);

    fn two_cameras() -> (AppState, DeviceId, DeviceId) {
        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let (a, b) = (DeviceId::lan("cam1"), DeviceId::lan("cam2"));
        let mut cfg = Config::default();
        for (id, name) in [(&a, "Front gate"), (&b, "Garden")] {
            cfg.camera.push(CameraConfig::new(
                id.clone(),
                name,
                ProviderId::lan(),
                PresetKey::new("ezviz-h8c"),
                "192.0.2.10",
            ));
        }
        (AppState::new(&dir, &cfg, Layout::default()), a, b)
    }

    #[test]
    fn two_cameras_with_one_name_get_different_labels_in_the_column() {
        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let (a, b) = (
            DeviceId::lan("cam1"),
            DeviceId::bridge("ezviz", "FAKE123456789"),
        );
        let mut cfg = Config::default();
        for (id, provider) in [(&a, ProviderId::lan()), (&b, ProviderId::bridge("ezviz"))] {
            cfg.camera.push(CameraConfig::new(
                id.clone(),
                "Door",
                provider,
                PresetKey::new("ezviz-h8c"),
                "192.0.2.10",
            ));
        }
        let state = AppState::new(&dir, &cfg, Layout::default());
        let ids = camera_ids(&state);
        let labels = camera_labels_for(&state, &ids);
        assert_eq!(labels, ["Door · LAN", "Door · ezviz"]);
        assert_eq!(
            camera_label(&state, &ids, &b),
            labels[1],
            "the header agrees"
        );
        assert!(
            labels
                .iter()
                .all(|l| !l.contains("FAKE123456789") && !l.contains("192.0.2.10"))
        );
    }

    #[test]
    fn a_unique_camera_name_stays_as_it_is_in_the_column() {
        let (state, a, _) = two_cameras();
        let ids = camera_ids(&state);
        assert_eq!(camera_labels_for(&state, &ids), ["Front gate", "Garden"]);
        assert_eq!(camera_label(&state, &ids, &a), "Front gate");
    }

    fn presets() -> Vec<Preset> {
        ["1", "3"]
            .iter()
            .map(|t| Preset {
                id: PresetId::new(*t),
                name: String::new(),
                position: None,
            })
            .collect()
    }

    /// Puts the process-wide language back when the test ends, also when an assertion panics.
    struct RestoreLang(i18n::Lang);

    impl Drop for RestoreLang {
        fn drop(&mut self) {
            i18n::set_lang(self.0);
        }
    }

    fn loaded(state: &AppState, id: &DeviceId) -> ScheduleEditorState {
        let mut mem = ScheduleEditorState::default();
        mem.load(id.clone(), &state.preset_schedule_for(id));
        mem
    }

    #[test]
    fn strip_geometry_round_trips_and_clamps() {
        assert_eq!(minute_to_x(0, 240.0), 0.0);
        assert_eq!(minute_to_x(DAY_MINUTES, 240.0), 240.0);
        assert_eq!(minute_to_x(720, 240.0), 120.0);
        assert_eq!(x_to_minute(0.0, 240.0), 0);
        assert_eq!(x_to_minute(120.0, 240.0), 720);
        assert_eq!(x_to_minute(-5.0, 240.0), 0, "left of the strip");
        assert_eq!(
            x_to_minute(900.0, 240.0),
            DAY_MINUTES - 1,
            "right of the strip"
        );
        assert_eq!(x_to_minute(10.0, 0.0), 0, "no width, no panic");
        for minute in [0, 59, 600, 1439] {
            assert_eq!(
                x_to_minute(minute_to_x(minute, 960.0) + 0.01, 960.0),
                minute
            );
        }
    }

    #[test]
    fn times_read_as_clock_faces() {
        assert_eq!(hhmm(0), "00:00");
        assert_eq!(hhmm(425), "07:05");
        assert_eq!(hhmm(DAY_MINUTES), "24:00");
    }

    #[test]
    fn neighbouring_presets_get_different_tones() {
        let _ = i18n::current();
        let p = theme::palette();
        let tones: Vec<_> = (1..=4).map(|n| tone_for(p, n)).collect();
        for (i, a) in tones.iter().enumerate() {
            for b in &tones[i + 1..] {
                assert_ne!(a, b);
            }
        }
        assert_eq!(tone_for(p, 1), tone_for(p, 5), "the cycle repeats");
    }

    #[test]
    fn preset_titles_carry_the_name_when_the_camera_has_one() {
        let list = presets();
        let mut names = BTreeMap::new();
        names.insert("3".to_owned(), "Door".to_owned());
        assert_eq!(preset_title(Some(&list), Some(&names), 3), "#3 Door");
        // Preset 1 has no name of its own: the numbered fallback label is used.
        assert!(preset_title(Some(&list), Some(&names), 1).starts_with("#1 "));
        assert_eq!(
            preset_title(Some(&list), Some(&names), 2),
            "#2",
            "no such preset"
        );
        assert_eq!(preset_title(None, None, 7), "#7", "presets not loaded yet");
    }

    #[test]
    fn the_next_run_line_names_when_and_where() {
        let _restore = RestoreLang(i18n::current());
        i18n::set_lang(i18n::Lang::En);
        let (state, a, _) = two_cameras();
        let mut mem = loaded(&state, &a);
        mem.add_row(); // 07:00 every day, preset 1
        let title = |n: u16| format!("#{n}");
        let line = |mem: &ScheduleEditorState, now| next_run_line(mem, now, &title);

        assert_eq!(
            line(&mem, Some((Weekday::Mon, 6 * 60))).as_deref(),
            Some("Next run: 07:00 today, goes to #1")
        );
        assert_eq!(
            line(&mem, Some((Weekday::Mon, 8 * 60))).as_deref(),
            Some("Next run: 07:00 tomorrow, goes to #1")
        );
        assert_eq!(line(&mem, None), None, "no claim without a clock");
        mem.enabled = false;
        assert_eq!(
            line(&mem, Some((Weekday::Mon, 0))).as_deref(),
            Some(i18n::t(Key::PresetScheduleNextNone))
        );
    }

    #[test]
    fn a_camera_row_counts_the_open_edit_and_the_saved_rest() {
        let (state, a, b) = two_cameras();
        let mut mem = loaded(&state, &a);
        assert_eq!(camera_summary(&state, &mem, &a), (0, false));
        mem.add_row();
        mem.add_row();
        assert_eq!(camera_summary(&state, &mem, &a), (2, true));
        mem.enabled = false;
        assert_eq!(camera_summary(&state, &mem, &a), (2, false), "switched off");
        assert_eq!(
            camera_summary(&state, &mem, &b),
            (0, false),
            "the other is saved state"
        );
    }

    #[test]
    fn switching_camera_saves_only_real_changes() {
        let (state, a, b) = two_cameras();
        let mut mem = loaded(&state, &a);
        let msgs = switch_msgs(&state, &mem, &a, &b);
        assert!(
            matches!(msgs.as_slice(), [Msg::OpenPresetSchedule(d)] if d == &b),
            "nothing edited: just open the other camera"
        );
        assert!(switch_msgs(&state, &mem, &a, &a).is_empty(), "same camera");

        mem.add_row();
        let msgs = switch_msgs(&state, &mem, &a, &b);
        assert_eq!(msgs.len(), 2);
        assert!(matches!(&msgs[0], Msg::SavePresetSchedule { device, .. } if device == &a));
        assert!(matches!(&msgs[1], Msg::OpenPresetSchedule(d) if d == &b));
    }

    #[test]
    fn a_row_that_cannot_be_saved_keeps_the_user_on_the_camera() {
        let (state, a, b) = two_cameras();
        let mut mem = loaded(&state, &a);
        mem.add_row();
        mem.rows[0].time_text = "25:99".to_owned();
        assert!(switch_msgs(&state, &mem, &a, &b).is_empty());
    }

    #[test]
    fn run_now_needs_a_preset_the_camera_has() {
        let list = presets();
        let mut row = EditorRow::new_default();
        row.preset = 3;
        assert_eq!(run_now_target(Some(&list), &row), Some(PresetId::new("3")));
        row.preset = 2;
        assert_eq!(run_now_target(Some(&list), &row), None, "no such preset");
        row.preset = 3;
        assert_eq!(run_now_target(None, &row), None, "presets not loaded");
        row.preset = 999;
        assert_eq!(run_now_target(Some(&list), &row), None, "out of range");
    }

    #[test]
    fn the_strip_tooltip_gives_range_and_preset() {
        let title = |n: u16| format!("#{n} Door");
        let seg = |preset| StripSegment {
            start: 420,
            end: 750,
            preset,
        };
        assert_eq!(
            strip_tooltip(&seg(Some(3)), &title),
            "07:00 - 12:30 \u{b7} #3 Door"
        );
        assert_eq!(strip_tooltip(&seg(None), &title), "07:00 - 12:30");
    }

    /// Draws the body and footer once and returns the width the body used and its messages.
    fn render(
        ctx: &egui::Context,
        state: &AppState,
        id: &DeviceId,
        mem: &mut ScheduleEditorState,
        (w, h): (f32, f32),
        now: Option<(Weekday, u16)>,
    ) -> (f32, Vec<Msg>) {
        let mut used = 0.0_f32;
        let mut out = Vec::new();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(w + 40.0, h + 120.0),
            )),
            ..Default::default()
        };
        theme::run_headless(ctx, input, |ui| {
            let body = ui.scope(|ui| {
                ui.set_max_size(vec2(w, h));
                ui.set_min_size(vec2(w, h));
                show_body(ui, state, id, mem, now)
            });
            used = body.response.rect.width();
            out = show_footer(ui, id, mem, body.inner);
        });
        (used, out)
    }

    fn install_look(ctx: &egui::Context) {
        i18n::install_fonts(ctx);
        theme::install(ctx);
    }

    /// Height a row takes when drawn `w` wide, with the editor row `idx` of `mem`.
    fn drawn_row_height(
        ctx: &egui::Context,
        state: &AppState,
        mem: &mut ScheduleEditorState,
        w: f32,
        with_name: bool,
    ) -> f32 {
        let presets = presets();
        let names = BTreeMap::new();
        let mut h = 0.0_f32;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(w + 40.0, 300.0))),
            ..Default::default()
        };
        let _ = state;
        theme::run_headless(ctx, input, |ui| {
            let mut focus = None;
            let mut enter = false;
            let shown = ui.scope(|ui| {
                ui.set_width(w);
                schedule_row(
                    ui,
                    1,
                    &mut mem.rows[0],
                    &mut focus,
                    &mut enter,
                    None,
                    with_name.then_some(presets.as_slice()),
                    with_name.then_some(&names),
                )
            });
            h = shown.response.rect.height();
        });
        h
    }

    #[test]
    fn the_row_sizes_follow_the_ui_dna_minimums() {
        assert_eq!(ROW_H, 36.0);
        assert_eq!(ROW_H + ROW_GAP, 40.0, "rows sit 40 px apart");
        assert_eq!(row_height(false), 36.0);
        assert_eq!(
            row_height(true),
            72.0,
            "36 + 4 + 28 + 4 when the weekdays wrap"
        );
        assert_eq!((DAY_BTN_W, DAY_BTN_H), (28.0, 28.0));
        assert_eq!(DAY_GAP, space::XS);
        assert_eq!(ICON_BTN, size::BUTTON_H_SM);
        assert_eq!(days_w(), 220.0, "seven 28 px buttons with 4 px gaps");
        assert_eq!((CAMERA_ROW_H, THUMB_W, THUMB_H), (40.0, 40.0, 24.0));
        assert_eq!(CAMERA_GAP, 6.0);
        // What a one-line row holds has to fit where it is chosen.
        assert!(
            single_line_min_w() <= WIDE_ROW_W,
            "a one-line row needs {} px",
            single_line_min_w()
        );
        assert!(row_is_single_line(WIDE_ROW_W));
        assert!(!row_is_single_line(WIDE_ROW_W - 1.0));
    }

    #[test]
    fn a_drawn_row_is_36_high_on_one_line_and_72_when_the_days_wrap() {
        let (state, a, _) = two_cameras();
        let mut mem = loaded(&state, &a);
        mem.add_row();
        let ctx = egui::Context::default();
        install_look(&ctx);
        for with_name in [false, true] {
            let wide = drawn_row_height(&ctx, &state, &mut mem, 600.0, with_name);
            assert!((wide - 36.0).abs() < 0.5, "wide row is {wide} high");
            let narrow = drawn_row_height(&ctx, &state, &mut mem, 400.0, with_name);
            assert!((narrow - 72.0).abs() < 0.5, "narrow row is {narrow} high");
        }
        // A switched-off row keeps its layout.
        mem.rows[0].enabled = false;
        let off = drawn_row_height(&ctx, &state, &mut mem, 600.0, true);
        assert!((off - 36.0).abs() < 0.5, "off row is {off} high");
    }

    #[test]
    fn off_row_and_day_chip_colors_meet_wcag_aa_in_both_modes_and_accents() {
        use camdeck_config::model::AccentPref;
        use theme::{ThemeMode, contrast};

        let prev_mode = theme::current_mode();
        let prev_accent = theme::current_accent();
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            theme::set_mode(mode);
            for accent in [
                AccentPref::Blue,
                AccentPref::Rose,
                AccentPref::Amber,
                AccentPref::Green,
                AccentPref::Graphite,
            ] {
                theme::set_accent(accent);
                let p = theme::palette_for(mode);
                // Active selected day chip
                let (fill, fg, stroke) = day_chip_look(p, true, false, false, false, false);
                assert_eq!(
                    (fill, fg, stroke),
                    (p.accent_fill, p.on_accent, Stroke::NONE)
                );
                assert!(
                    contrast(fg, fill) >= 4.5,
                    "{mode:?} {accent:?} active day chip text contrast {}",
                    contrast(fg, fill)
                );
                // Switched-off row selected day chip (opaque contrast-safe tokens)
                let (fill, fg, stroke) = day_chip_look(p, true, true, false, false, false);
                assert_eq!(fill, p.bg_active);
                assert_eq!(fg, p.text);
                assert!(
                    contrast(fg, fill) >= 4.5,
                    "{mode:?} {accent:?} off-row selected chip text contrast {}",
                    contrast(fg, fill)
                );
                assert!(
                    contrast(stroke.color, p.bg_card) >= 3.0,
                    "{mode:?} {accent:?} off-row selected chip border contrast {}",
                    contrast(stroke.color, p.bg_card)
                );
                // Unselected day chip on bg_card
                let (_, fg, stroke) = day_chip_look(p, false, false, false, false, false);
                assert!(
                    contrast(fg, p.bg_card) >= 4.5,
                    "{mode:?} {accent:?} unselected chip text contrast {}",
                    contrast(fg, p.bg_card)
                );
                assert!(
                    contrast(stroke.color, p.bg_card) >= 3.0,
                    "{mode:?} {accent:?} unselected chip border contrast {}",
                    contrast(stroke.color, p.bg_card)
                );
                // Missing-days error outline
                let (_, _, err_stroke) = day_chip_look(p, false, false, false, false, true);
                assert_eq!(err_stroke, Stroke::new(1.0, p.danger));
                // Selected camera row: p.text on p.accent_soft must stay >= 4.5:1 across all accents
                assert!(
                    contrast(p.text, p.accent_soft) >= 4.5,
                    "{mode:?} {accent:?} selected camera row text contrast {}",
                    contrast(p.text, p.accent_soft)
                );
            }
        }
        theme::set_mode(prev_mode);
        theme::set_accent(prev_accent);
    }

    #[test]
    fn disabled_done_and_run_now_carry_reason_tooltips() {
        let _restore = RestoreLang(i18n::current());
        i18n::set_lang(i18n::Lang::En);
        let list = presets();
        let mut row = EditorRow::new_default();
        row.preset = 3;
        assert_eq!(run_now_disabled_reason(Some(&list), &row), None);

        row.preset = 2;
        assert_eq!(
            run_now_disabled_reason(Some(&list), &row).as_deref(),
            Some("No preset 2")
        );
        row.preset = 3;
        assert_eq!(
            run_now_disabled_reason(None, &row).as_deref(),
            Some(i18n::t(Key::PtzNoPresets))
        );
        row.preset = 0;
        assert_eq!(
            run_now_disabled_reason(Some(&list), &row).as_deref(),
            Some(i18n::t(Key::PresetScheduleInvalidPreset))
        );

        let mut bad_time = EditorRow::new_default();
        bad_time.time_text = "99:99".into();
        assert_eq!(
            first_invalid_reason(&[bad_time]),
            Some(i18n::t(Key::PresetScheduleInvalidTime))
        );
        let mut no_days = EditorRow::new_default();
        no_days.days = [false; 7];
        assert_eq!(
            first_invalid_reason(&[no_days]),
            Some(i18n::t(Key::PresetScheduleNoDays))
        );
    }

    #[test]
    fn canonical_device_maps_linked_twin_to_preset_provider() {
        use crate::names::VendorInfo;

        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let lan = DeviceId::lan("cam1");
        let cloud = DeviceId::bridge("ezviz", "EEEE5555");
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            lan.clone(),
            "Gate",
            ProviderId::lan(),
            PresetKey::new("ezviz-h8c"),
            "192.0.2.10",
        ));
        cfg.camera.push(CameraConfig::new(
            cloud.clone(),
            "Gate",
            ProviderId::bridge("ezviz"),
            PresetKey::new("ezviz-h8c"),
            "192.0.2.10",
        ));
        let mut state = AppState::new(&dir, &cfg, Layout::default());
        state.names.insert(
            lan.clone(),
            VendorInfo {
                name: Some("Gate".into()),
                model: None,
                serial: Some("CS-H8c-R100-EEEE5555".into()),
            },
        );
        state.names.insert(
            cloud.clone(),
            VendorInfo {
                name: Some("Gate".into()),
                model: None,
                serial: Some("EEEE5555".into()),
            },
        );
        state.presets.insert(lan.clone(), presets());

        assert_eq!(canonical_device(&state, None, &cloud), lan);
        assert_eq!(canonical_device(&state, None, &lan), lan);
    }

    #[test]
    fn enter_saves_when_valid_and_does_nothing_when_invalid() {
        let (state, a, _) = two_cameras();
        let ctx = egui::Context::default();
        install_look(&ctx);

        let mut mem = loaded(&state, &a);
        mem.add_row();
        let mut out = Vec::new();
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            out = show_footer_outcome(
                ui,
                &a,
                &mut mem,
                BodyOutcome {
                    msgs: Vec::new(),
                    field_enter: true,
                    popup_was_open: false,
                },
            );
        });
        assert!(matches!(
            out.as_slice(),
            [Msg::SavePresetSchedule { device, .. }] if *device == a
        ));

        let mut bad = loaded(&state, &a);
        bad.add_row();
        bad.rows[0].time_text = "99:99".into();
        let mut out_bad = Vec::new();
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            out_bad = show_footer_outcome(
                ui,
                &a,
                &mut bad,
                BodyOutcome {
                    msgs: Vec::new(),
                    field_enter: true,
                    popup_was_open: false,
                },
            );
        });
        assert!(out_bad.is_empty(), "invalid row must not save on Enter");
    }

    #[test]
    fn narrow_and_short_viewports_never_overflow() {
        let (state, a, _) = two_cameras();
        let ctx = egui::Context::default();
        install_look(&ctx);
        let mut mem = loaded(&state, &a);
        mem.add_row();
        let (used, msgs) = render(&ctx, &state, &a, &mut mem, (340.0, 260.0), None);
        assert!(used <= 340.5, "narrow viewport overflowed: {used}");
        assert!(msgs.is_empty());
    }

    #[test]
    fn cancel_drops_the_edits_and_closes_without_saving() {
        let (state, a, _) = two_cameras();
        let mut mem = loaded(&state, &a);
        mem.add_row();
        let mut msgs = Vec::new();
        footer_click(Some(FOOTER_CANCEL), &a, &mut mem, &mut msgs);
        assert!(matches!(msgs.as_slice(), [Msg::CloseDialog]));
        assert_eq!(mem, {
            let mut cleared = ScheduleEditorState::default();
            cleared.clear();
            cleared
        });
    }

    #[test]
    fn done_saves_only_valid_rows_and_no_click_does_nothing() {
        let (state, a, _) = two_cameras();
        let mut mem = loaded(&state, &a);
        mem.add_row();
        let mut msgs = Vec::new();
        footer_click(None, &a, &mut mem, &mut msgs);
        assert!(msgs.is_empty());
        assert_eq!(mem.rows.len(), 1, "nothing clicked keeps the edits");

        mem.rows[0].preset = 0;
        assert!(!mem.can_save());
        footer_click(Some(FOOTER_DONE), &a, &mut mem, &mut msgs);
        assert!(msgs.is_empty(), "an invalid row is not saved");

        mem.rows[0].preset = 3;
        footer_click(Some(FOOTER_DONE), &a, &mut mem, &mut msgs);
        assert!(matches!(
            msgs.as_slice(),
            [Msg::SavePresetSchedule { device, .. }] if *device == a
        ));
        assert!(mem.device.is_none(), "saving clears the editor");
    }

    #[test]
    fn the_editor_renders_headlessly_in_both_languages_and_widths() {
        let _restore = RestoreLang(i18n::current());
        let (mut state, a, _) = two_cameras();
        state.presets.insert(a.clone(), presets());
        let mut mem = loaded(&state, &a);
        mem.add_row();
        mem.add_row();
        // Two rows at the same time: the first one is overridden and flagged.
        mem.rows[1].preset = 3;

        let ctx = egui::Context::default();
        install_look(&ctx);
        for lang in [i18n::Lang::En, i18n::Lang::Vi] {
            i18n::set_lang(lang);
            for size in [NARROW, WIDE] {
                for now in [Some((Weekday::Wed, 9 * 60)), None] {
                    let (used, msgs) = render(&ctx, &state, &a, &mut mem, size, now);
                    assert!(
                        used <= size.0 + 0.5,
                        "{lang:?} {size:?}: body is {used} px wide"
                    );
                    assert!(msgs.is_empty(), "drawing alone sends nothing");
                }
            }
        }
        assert_eq!(mem.rows.len(), 2);
        assert!(shadowed_days(&mem.rows)[0].is_some());
    }

    #[test]
    fn linked_cameras_dedupe_five_entries_to_three_physical_cameras() {
        use crate::names::VendorInfo;

        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let lan_a = DeviceId::lan("cam1");
        let lan_b = DeviceId::lan("cam2");
        let cloud_a = DeviceId::bridge("ezviz", "AAAA1111");
        let cloud_b = DeviceId::bridge("ezviz", "BBBB2222");
        let cloud_c = DeviceId::bridge("imou", "CCCC3333");

        let mut cfg = Config::default();
        for (id, name, provider) in [
            (&lan_a, "Front gate", ProviderId::lan()),
            (&lan_b, "Backyard", ProviderId::lan()),
            (&cloud_a, "Front gate", ProviderId::bridge("ezviz")),
            (&cloud_b, "Backyard", ProviderId::bridge("ezviz")),
            (&cloud_c, "Porch", ProviderId::bridge("imou")),
        ] {
            cfg.camera.push(CameraConfig::new(
                id.clone(),
                name,
                provider,
                PresetKey::new("ezviz-h8c"),
                "192.0.2.10",
            ));
        }
        let mut state = AppState::new(&dir, &cfg, Layout::default());
        state.names.insert(
            lan_a.clone(),
            VendorInfo {
                name: Some("Front gate".into()),
                model: Some("CS-H8c".into()),
                serial: Some("CS-H8c-R100-AAAA1111".into()),
            },
        );
        state.names.insert(
            cloud_a.clone(),
            VendorInfo {
                name: Some("Front gate".into()),
                model: Some("CS-H8c".into()),
                serial: Some("AAAA1111".into()),
            },
        );
        state.names.insert(
            lan_b.clone(),
            VendorInfo {
                name: Some("Backyard".into()),
                model: Some("CS-H8c".into()),
                serial: Some("BBBB2222".into()),
            },
        );
        state.names.insert(
            cloud_b.clone(),
            VendorInfo {
                name: Some("Backyard".into()),
                model: Some("CS-H8c".into()),
                serial: Some("BBBB2222".into()),
            },
        );
        state.names.insert(
            cloud_c.clone(),
            VendorInfo {
                name: Some("Porch".into()),
                model: Some("Cruiser".into()),
                serial: Some("CCCC3333".into()),
            },
        );
        state.presets.insert(lan_a.clone(), presets());
        state.presets.insert(lan_b.clone(), presets());

        let ids = camera_ids(&state);
        assert_eq!(
            ids,
            vec![lan_a, lan_b, cloud_c],
            "5 entries with 2 linked pairs must dedupe to 3 physical cameras"
        );
    }

    #[test]
    fn linked_pair_keeps_the_provider_that_has_presets() {
        use crate::names::VendorInfo;

        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let lan = DeviceId::lan("cam1");
        let cloud = DeviceId::bridge("imou", "DDDD4444");
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            lan.clone(),
            "Driveway",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        cfg.camera.push(CameraConfig::new(
            cloud.clone(),
            "Driveway",
            ProviderId::bridge("imou"),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        let mut state = AppState::new(&dir, &cfg, Layout::default());
        for id in [&lan, &cloud] {
            state.names.insert(
                id.clone(),
                VendorInfo {
                    name: Some("Driveway".into()),
                    model: None,
                    serial: Some("DDDD4444".into()),
                },
            );
        }
        // Only the cloud provider has presets; the schedule must bind to it.
        state.presets.insert(cloud.clone(), presets());

        let ids = camera_ids(&state);
        assert_eq!(ids, vec![cloud]);
    }

    #[test]
    fn weekday_buttons_meet_ui_dna_minimum_size_and_gap() {
        const {
            assert!(DAY_BTN_W >= size::BUTTON_H_SM);
            assert!(DAY_BTN_H >= size::BUTTON_H_SM);
            assert!(DAY_GAP >= space::XS);
        }
    }

    #[test]
    fn the_editor_renders_with_no_rows_and_a_bad_row() {
        let (state, a, _) = two_cameras();
        let ctx = egui::Context::default();
        install_look(&ctx);
        let mut mem = loaded(&state, &a);
        let (_, msgs) = render(&ctx, &state, &a, &mut mem, NARROW, Some((Weekday::Sun, 0)));
        assert!(msgs.is_empty());
        mem.add_row();
        mem.rows[0].time_text = "nope".to_owned();
        mem.rows[0].days = [false; 7];
        let (_, msgs) = render(&ctx, &state, &a, &mut mem, NARROW, None);
        assert!(msgs.is_empty());
        assert!(!mem.can_save());
    }
}
