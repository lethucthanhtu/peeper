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

use camdeck_config::model::{PresetViewMode, Weekday};
use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::traits::Preset;

use super::icons::{self, Icon};
use super::menu;
use super::ptz::{
    GridCard, PresetAction, TriggerStyle, preset_grid, preset_popup_width, preset_trigger_styled,
    resolve_preset_name,
};
use super::theme::{self, ButtonKind, DialogAction, Palette, radius, size, space, text};
use crate::camera_label::{camera_label, camera_labels_for};
use crate::i18n::{self, Key};
use crate::preset_schedule::{
    DAY_MINUTES, EditorRow, FocusTarget, ScheduleEditorState, StripSegment, day_span, day_strip,
    next_run, preset_number_in_range, resolve_preset_id, shadowed_days,
};
use crate::preset_thumbs::PresetThumbCache;
use crate::state::{AppState, Msg, PtzCmd};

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
/// Width the preset picker needs at least: the number and the start of its name.
const PRESET_MIN_W: f32 = 120.0;
/// Width the preset picker grows to when the row has room: long names still truncate.
const PRESET_MAX_W: f32 = 240.0;
const STRIP_H: f32 = 30.0;
const TICK_H: f32 = 16.0;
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
    let preset = list.iter().find(|p| p.id == id)?;
    Some(card_name(number, preset, names))
}

/// A preset's name in the schedule: the user's name, else the camera's, else "Position N" with
/// the stored number N (not the list position), so the fallback names what the schedule stores.
fn card_name(number: u16, preset: &Preset, names: Option<&BTreeMap<String, String>>) -> String {
    resolve_preset_name(usize::from(number).saturating_sub(1), preset, names)
}

/// The number a schedule stores for `preset`: its id when that is the plain decimal 1..=255.
/// Presets with other ids cannot be scheduled and are left out of the picker.
fn schedulable_number(preset: &Preset) -> Option<u16> {
    let n: u16 = preset.id.as_str().parse().ok()?;
    (preset_number_in_range(n) && n.to_string() == preset.id.as_str()).then_some(n)
}

/// The picker's cards: every schedulable preset, chip = stored number, label = its name.
fn schedule_cards<'a>(
    presets: Option<&'a [Preset]>,
    names: Option<&BTreeMap<String, String>>,
) -> Vec<GridCard<'a>> {
    presets
        .unwrap_or_default()
        .iter()
        .filter_map(|p| {
            let n = schedulable_number(p)?;
            Some(GridCard {
                preset: p,
                label: card_name(n, p, names),
                chip: n.to_string(),
            })
        })
        .collect()
}

/// The row points at a preset the loaded list no longer has (deleted on the camera). Unknown
/// while the list is not loaded, so a slow camera never shows every row as missing.
fn preset_is_missing(presets: Option<&[Preset]>, row: &EditorRow) -> bool {
    row.preset_in_range()
        && presets.is_some_and(|list| resolve_preset_id(list, row.preset).is_none())
}

/// The picker's closed text: "#3 Door", "#7 Missing preset", or "#7" while presets load.
fn row_preset_title(
    presets: Option<&[Preset]>,
    names: Option<&BTreeMap<String, String>>,
    row: &EditorRow,
) -> String {
    if preset_is_missing(presets, row) {
        format!(
            "#{} {}",
            row.preset,
            i18n::t(Key::PresetScheduleMissingPreset)
        )
    } else {
        preset_title(presets, names, row.preset)
    }
}

/// Where a row's presets come from: the group's preset owner, so linked twins share one list.
#[derive(Clone, Copy)]
struct RowPresets<'a> {
    state: &'a AppState,
    source: &'a DeviceId,
    presets: Option<&'a [Preset]>,
    names: Option<&'a BTreeMap<String, String>>,
}

/// The row's preset picker: a combo box showing "#N Name" that opens the shared preset picker
/// (Cards / List / Table, sharing `state.settings.preset_view_mode`). Picking a preset stores its
/// number; the id never changes shape on disk. Returns any view-mode change to persist.
fn preset_picker(
    ui: &mut egui::Ui,
    idx: usize,
    row: &mut EditorRow,
    src: RowPresets<'_>,
    width: f32,
    invalid: bool,
) -> (egui::Response, Option<PresetViewMode>) {
    let p = theme::palette();
    let popup_id = ui.make_persistent_id(("preset_schedule_picker", idx));
    let was_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let title = row_preset_title(src.presets, src.names, row);
    let style = TriggerStyle {
        pal: p,
        rest: p.bg_input,
        size: vec2(width, CONTROL_H),
        a11y_label: i18n::t(Key::PresetSchedulePreset),
        invalid,
    };
    let trigger = preset_trigger_styled(ui, &style, &title, was_open);
    let hint = if !row.preset_in_range() {
        Some(i18n::t(Key::PresetScheduleInvalidPreset))
    } else if preset_is_missing(src.presets, row) {
        Some(i18n::t(Key::PresetScheduleMissingPresetHint))
    } else {
        None
    };
    if let Some(hint) = hint {
        ui.ctx().accesskit_node_builder(trigger.id, |node| {
            node.set_description(hint);
        });
    }

    let focus_id = ui.make_persistent_id(("preset_schedule_focus", idx));
    let popup_w = preset_popup_width(src.state.settings.preset_view_mode);
    let mut mode_change = None;
    let picked = menu::anchored_wide(&trigger, popup_id, popup_w, |ui| {
        let cards = schedule_cards(src.presets, src.names);
        let chosen = run_now_target(src.presets, row);
        // On opening, keyboard focus lands on the stored preset, else the first card.
        let focus = (!was_open)
            .then(|| {
                chosen
                    .as_ref()
                    .or_else(|| cards.first().map(|c| &c.preset.id))
            })
            .flatten()
            .cloned();
        let cache_id = ui.make_persistent_id("preset_schedule_thumbs");
        let mut thumbs = ui
            .data_mut(|d| d.remove_temp::<PresetThumbCache>(cache_id))
            .unwrap_or_default();
        let mut restore_focus = ui
            .data_mut(|d| d.remove_temp::<Option<PresetId>>(focus_id))
            .flatten();
        let action = preset_grid(
            ui,
            src.state,
            src.source,
            &cards,
            chosen.as_ref(),
            focus.as_ref(),
            &mut thumbs,
            None,
            &mut restore_focus,
        );
        ui.data_mut(|d| d.insert_temp(cache_id, thumbs));
        if restore_focus.is_some() {
            ui.data_mut(|d| d.insert_temp(focus_id, restore_focus));
        }
        match action {
            Some(PresetAction::Goto(preset)) => (schedulable_number(preset), None),
            Some(PresetAction::SetViewMode(m)) => (None, Some(m)),
            _ => (None, None),
        }
    });
    if picked.is_none() {
        ui.data_mut(|d| d.remove::<Option<PresetId>>(focus_id));
    }
    if let Some((num, mode)) = picked {
        if let Some(n) = num {
            row.preset = n;
            // Focus goes back to the closed picker so keyboard users keep their place.
            trigger.request_focus();
        }
        mode_change = mode;
    }
    (trigger, mode_change)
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
/// The physical camera being edited reads from the editor, the others from the group's saved state.
fn camera_summary_for_group(
    state: &AppState,
    mem: &ScheduleEditorState,
    primary: &DeviceId,
    members: &[DeviceId],
) -> (usize, bool) {
    if mem.device.as_ref().is_some_and(|d| members.contains(d)) {
        return (mem.rows.len(), mem.enabled && !mem.rows.is_empty());
    }
    let s = state.group_preset_schedule(primary, members);
    (s.entries.len(), s.enabled && !s.entries.is_empty())
}

#[cfg(test)]
fn camera_summary(state: &AppState, mem: &ScheduleEditorState, id: &DeviceId) -> (usize, bool) {
    camera_summary_for_group(state, mem, id, std::slice::from_ref(id))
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
    if mem.is_dirty()
        && let Some(schedule) = mem.to_schedule()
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

/// Whether `id` has loaded presets in `state.presets`.
fn device_has_loaded_presets(state: &AppState, id: &DeviceId) -> bool {
    state.presets.get(id).is_some_and(|p| !p.is_empty())
}

/// Each physical camera group with its canonical device, from [`AppState::schedule_canonical`]:
/// the same choice the ticker, the PTZ observer and save-time cleanup make.
fn canonical_groups(state: &AppState) -> Vec<(DeviceId, Vec<DeviceId>)> {
    state
        .physical_camera_groups()
        .into_iter()
        .filter_map(|members| Some((state.schedule_canonical(&members)?, members)))
        .collect()
}

/// Preset data for one physical camera group, read from the device that owns it.
struct GroupPresets<'a> {
    presets: Option<&'a [Preset]>,
    names: Option<&'a BTreeMap<String, String>>,
    source: DeviceId,
}

/// Resolves preset list, preset names, and the `DeviceId` that owns those presets for a physical
/// camera group: checks `primary` first, then falls back to any linked twin in `members` that has
/// loaded presets so preset display and "Run now" always match real preset data.
fn group_presets<'a>(
    state: &'a AppState,
    primary: &DeviceId,
    members: &[DeviceId],
) -> GroupPresets<'a> {
    let source = if device_has_loaded_presets(state, primary) {
        primary
    } else {
        members
            .iter()
            .find(|id| device_has_loaded_presets(state, id))
            .unwrap_or(primary)
    };
    let presets = state.presets.get(source).map(Vec::as_slice);
    let names = state.preset_names_for(source).or_else(|| {
        state
            .preset_names_for(primary)
            .or_else(|| members.iter().find_map(|id| state.preset_names_for(id)))
    });
    GroupPresets {
        presets,
        names,
        source: source.clone(),
    }
}

/// The deduplicated physical camera ids, in list order, each its group's canonical device.
pub fn camera_ids(state: &AppState) -> Vec<DeviceId> {
    canonical_groups(state)
        .into_iter()
        .map(|(c, _)| c)
        .collect()
}

/// Resolves `device` to the canonical device of its physical camera group (for example, mapping
/// a linked cloud twin to its preset-holding LAN camera). Same as [`AppState::schedule_group`].
pub fn canonical_device(state: &AppState, device: &DeviceId) -> DeviceId {
    state.schedule_group(device).0
}

/// Synchronizes `mem` with the open `Dialog::PresetSchedule(dialog_device)` and returns the
/// active device id for this frame:
/// - Loads the physical group's schedule (merged across linked twins, see
///   [`AppState::group_preset_schedule`]) so switching to a LAN twin never hides an existing
///   cloud schedule.
/// - While `mem.is_dirty()`, keeps the open device id stable if newly loaded presets change the
///   group's canonical device, so unsaved edits are never discarded or re-keyed mid-edit.
pub fn sync_open_device(
    state: &AppState,
    dialog_device: &DeviceId,
    mem: &mut ScheduleEditorState,
) -> DeviceId {
    let (canonical, members) = state.schedule_group(dialog_device);
    if let Some(open_dev) = mem.device.clone()
        && members.contains(&open_dev)
    {
        if mem.is_dirty() {
            return open_dev;
        }
        if open_dev != canonical {
            // Re-target cleanly without moving keyboard focus when presets settle.
            let prev_focus = mem.focus_target;
            let sched = state.group_preset_schedule(&canonical, &members);
            mem.load(canonical.clone(), &sched);
            mem.focus_target = prev_focus;
        }
        return canonical;
    }
    let sched = state.group_preset_schedule(&canonical, &members);
    mem.load(canonical.clone(), &sched);
    canonical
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
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tab, !blocked, name));
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_selected(selected);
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

/// The left column: one entry per physical camera, the open one picked.
#[allow(clippy::too_many_arguments)]
fn camera_column(
    ui: &mut egui::Ui,
    state: &AppState,
    groups: &[Vec<DeviceId>],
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
                            for ((members, cam_id), name) in
                                groups.iter().zip(ids.iter()).zip(labels)
                            {
                                let selected = members.contains(device);
                                let (count, active) =
                                    camera_summary_for_group(state, mem, cam_id, members);
                                let sub = i18n::preset_schedule_count(count);
                                let cant_leave = blocked && !selected;
                                let resp =
                                    camera_row(ui, &name, &sub, active, selected, cant_leave);
                                let tip = if cant_leave {
                                    i18n::t(Key::PresetScheduleUnsavedKept).to_owned()
                                } else {
                                    name.clone()
                                };
                                if resp.on_hover_text(tip).clicked() && !cant_leave && !selected {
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
    SetPresetViewMode(PresetViewMode),
}

/// Circles `resp` in the 2 px danger border: the field holds a value that cannot be saved. The
/// input chrome keeps its edge off the border and rings the field outside it when focused.
fn flag_invalid(ui: &egui::Ui, resp: &egui::Response) {
    theme::input::paints_own_edge(ui.ctx(), resp.id);
    ui.painter().rect_stroke(
        resp.rect,
        CornerRadius::same(radius::CONTROL),
        Stroke::new(2.0, theme::palette().danger),
        egui::StrokeKind::Inside,
    );
}

/// One schedule, 36 px high on one line: switch, time, preset, weekdays, run now and remove. When
/// the row is too narrow for that the weekday buttons drop to a second line inside the same card.
/// Complaints follow below. `blocked` is why the schedule cannot be saved (`None` when it can).
#[allow(clippy::too_many_arguments)]
fn schedule_row(
    ui: &mut egui::Ui,
    idx: usize,
    row: &mut EditorRow,
    focus_target: &mut Option<FocusTarget>,
    blocked: Option<&'static str>,
    field_enter: &mut bool,
    shadowed: Option<[bool; 7]>,
    src: RowPresets<'_>,
) -> Option<RowAction> {
    let p = theme::palette();
    let mut action = None;
    let can_save = blocked.is_none();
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
        row_preset_title(src.presets, src.names, row)
    );
    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt(("row_group", idx))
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
                    // The theme's tall button padding would push a control past 28.
                    ui.spacing_mut().button_padding.y = 3.0;
                    let time_ok = row.parsed_time().is_some();
                    let mut invalid_enter = false;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = space::SM;
                        let switch_label = i18n::t(Key::PresetScheduleRowEnabled);
                        theme::toggle_switch(ui, &mut row.enabled, switch_label)
                            .on_hover_text(switch_label);

                        let time_label = i18n::t(Key::PresetScheduleTime);
                        let mut time_edit = egui::TextEdit::singleline(&mut row.time_text)
                            .id_salt(("preset_schedule_time", idx))
                            .font(egui::TextStyle::Monospace)
                            .hint_text("07:00")
                            .desired_width(TIME_W)
                            .min_size(vec2(TIME_W, CONTROL_H));
                        // When Time (or the schedule) is invalid, disable TextEdit's return-key
                        // focus surrender so pressing Enter never drops keyboard focus.
                        if !(time_ok && can_save) {
                            time_edit = time_edit.return_key(None);
                        }
                        let edit = ui.add(time_edit).on_hover_text(time_label);
                        ui.ctx().accesskit_node_builder(edit.id, |node| {
                            node.set_label(time_label);
                            if !time_ok {
                                node.set_description(i18n::t(Key::PresetScheduleInvalidTime));
                            }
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
                        if time_ok && can_save && theme::text_edit_enter(ui, &edit) {
                            *field_enter = true;
                        } else if !(time_ok && can_save)
                            && edit.has_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                        {
                            invalid_enter = true;
                        }
                        if !time_ok {
                            flag_invalid(ui, &edit);
                        }

                        let preset_ok = row.preset_in_range();
                        let target = run_now_target(src.presets, row);
                        let missing = preset_is_missing(src.presets, row);

                        // Trailing controls are laid out strictly left-to-right so keyboard Tab
                        // order matches visual order: [weekdays] -> Run now -> Remove.
                        let trailing = 2.0 * ICON_BTN
                            + space::SM
                            + if single { days_w() + space::SM } else { 0.0 };
                        let picker_w = (ui.available_width() - trailing - space::SM)
                            .clamp(PRESET_MIN_W, PRESET_MAX_W);
                        let (_, mode_change) =
                            preset_picker(ui, idx, row, src, picker_w, !preset_ok || missing);
                        if let Some(mode) = mode_change {
                            action = Some(RowAction::SetPresetViewMode(mode));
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
                            .then(|| run_now_disabled_reason(src.presets, row))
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

                    // Enter on an unsaveable row adds an assertive alert node; every further
                    // attempt replaces it with a fresh node so screen readers announce it again.
                    let alert_key = ui.make_persistent_id(("enter_alert", idx));
                    let attempts = if time_ok && can_save {
                        ui.data_mut(|d| d.remove::<u32>(alert_key));
                        0
                    } else {
                        let n = ui.data(|d| d.get_temp::<u32>(alert_key)).unwrap_or(0);
                        let n = n + u32::from(invalid_enter);
                        ui.data_mut(|d| d.insert_temp(alert_key, n));
                        n
                    };
                    let complaints = [
                        (!time_ok, Key::PresetScheduleInvalidTime),
                        (!row.preset_in_range(), Key::PresetScheduleInvalidPreset),
                        (
                            preset_is_missing(src.presets, row),
                            Key::PresetScheduleMissingPresetHint,
                        ),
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
                    let alert = first_invalid_reason(std::slice::from_ref(row)).or(blocked);
                    if attempts > 0
                        && let Some(reason) = alert
                    {
                        ui.add_space(space::XS);
                        ui.push_id(("enter_alert", attempts), |ui| {
                            let message = i18n::preset_schedule_save_blocked(reason);
                            let lbl = ui
                                .label(RichText::new(&message).size(text::CAPTION).color(p.danger));
                            ui.ctx().accesskit_node_builder(lbl.id, |node| {
                                node.set_role(egui::accesskit::Role::Alert);
                                node.set_label(message);
                                node.set_live(Live::Assertive);
                            });
                        });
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
    label_id: &DeviceId,
    active_members: &[DeviceId],
    device: &DeviceId,
    mem: &mut ScheduleEditorState,
    now: Option<(Weekday, u16)>,
    inner_w: f32,
    field_enter: &mut bool,
    msgs: &mut Vec<Msg>,
) {
    let p = theme::palette();
    let GroupPresets {
        presets,
        names,
        source: run_now_device,
    } = group_presets(state, device, active_members);
    let title = |n: u16| preset_title(presets, names, n);

    // Header: camera name and next run, with the master switch.
    let next = next_run_line(mem, now, &title);
    let header = |ui: &mut egui::Ui| {
        ui.label(
            RichText::new(camera_label(state, ids, label_id))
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

    ui.push_id("preset_schedule_strip", |ui| {
        day_strip_view(ui, &mem.rows, mem.enabled, now, &title);
    });
    ui.add_space(space::LG);

    if mem.rows.is_empty() {
        ui.label(
            RichText::new(i18n::t(Key::PresetScheduleEmpty))
                .size(text::BODY)
                .color(p.text_muted),
        );
        ui.add_space(space::SM);
    } else {
        let blocked = first_invalid_reason(&mem.rows);
        let shadowed = shadowed_days(&mem.rows);
        let mut remove_idx = None;
        ui.push_id("preset_schedule_rows", |ui| {
            ui.spacing_mut().item_spacing.y = ROW_GAP;
            for (idx, row) in mem.rows.iter_mut().enumerate() {
                let acted = ui
                    .push_id(("preset_schedule_row", idx), |ui| {
                        schedule_row(
                            ui,
                            idx,
                            row,
                            &mut mem.focus_target,
                            blocked,
                            field_enter,
                            shadowed.get(idx).copied().flatten(),
                            RowPresets {
                                state,
                                source: &run_now_device,
                                presets,
                                names,
                            },
                        )
                    })
                    .inner;
                match acted {
                    Some(RowAction::Remove) => remove_idx = Some(idx),
                    Some(RowAction::RunNow(id)) => {
                        msgs.push(Msg::Ptz(run_now_device.clone(), PtzCmd::Goto(id)));
                    }
                    Some(RowAction::SetPresetViewMode(mode)) => {
                        msgs.push(Msg::SetPresetViewMode(mode));
                    }
                    None => {}
                }
            }
        });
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

/// Renders the body of the Preset Schedule dialog. Linked cameras are grouped and resolved to
/// their canonical device by [`AppState::schedule_group`], the same rule the ticker uses.
/// Returns [`BodyOutcome`] for the footer.
pub fn show_body_outcome(
    ui: &mut egui::Ui,
    state: &AppState,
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

    let (ids, groups): (Vec<DeviceId>, Vec<Vec<DeviceId>>) =
        canonical_groups(state).into_iter().unzip();
    let (label_id, active_members) = state.schedule_group(device);
    // Keep the open device id stable while the editor holds unsaved edits.
    let active_device = if mem.is_dirty()
        && let Some(open_dev) = mem.device.as_ref()
        && active_members.contains(open_dev)
    {
        open_dev.clone()
    } else {
        label_id.clone()
    };

    let mut msgs = Vec::new();
    let mut field_enter = false;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;

        let nav_size = vec2(nav_w, avail_h);
        ui.allocate_ui_with_layout(nav_size, Layout::top_down(Align::Min), |ui| {
            ui.set_min_size(nav_size);
            ui.set_max_size(nav_size);
            camera_column(
                ui,
                state,
                &groups,
                &ids,
                &active_device,
                mem,
                avail_h,
                &mut msgs,
            );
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
                                &label_id,
                                &active_members,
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

/// Renders the body of the Preset Schedule dialog, returning only its messages.
pub fn show_body(
    ui: &mut egui::Ui,
    state: &AppState,
    device: &DeviceId,
    mem: &mut ScheduleEditorState,
    now: Option<(Weekday, u16)>,
) -> Vec<Msg> {
    show_body_outcome(ui, state, device, mem, now).msgs
}

/// The footer's buttons, in the order [`theme::dialog_actions`] reports clicks.
const FOOTER_CANCEL: usize = 0;
const FOOTER_DONE: usize = 1;

/// What a click on footer button `clicked` does. Discard drops the edits and closes, the same as
/// the title bar's X and Esc (which clear the editor when the dialog closes). Save saves when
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

/// Renders the footer with Enter-to-save support from [`show_body_outcome`].
pub fn show_footer_outcome(
    ui: &mut egui::Ui,
    device: &DeviceId,
    mem: &mut ScheduleEditorState,
    body: BodyOutcome,
) -> Vec<Msg> {
    let p = theme::palette();
    let can_save = mem.can_save();
    let disabled_tip = first_invalid_reason(&mem.rows);
    let mut primary = DialogAction::primary(i18n::t(Key::PresetScheduleSave)).enabled(can_save);
    if let Some(tip) = disabled_tip {
        primary = primary.disabled_tip(tip);
    }
    let actions = [
        DialogAction::ghost(i18n::t(Key::PresetScheduleDiscard)),
        primary,
    ];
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

/// Renders the footer: the note on the left, "Discard changes" and "Save schedule" (save and
/// close) on the right.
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

    fn row_with(preset: u16) -> EditorRow {
        EditorRow {
            time_text: "07:00".into(),
            days: [true; 7],
            preset,
            enabled: true,
        }
    }

    fn preset(id: &str, name: &str) -> Preset {
        Preset {
            id: PresetId::new(id),
            name: name.into(),
            position: None,
        }
    }

    #[test]
    fn only_plain_in_range_ids_can_be_scheduled() {
        assert_eq!(schedulable_number(&preset("3", "")), Some(3));
        assert_eq!(schedulable_number(&preset("255", "")), Some(255));
        for id in ["03", "0", "256", "abc", "", "+3", " 3"] {
            assert_eq!(schedulable_number(&preset(id, "")), None, "{id:?}");
        }
    }

    #[test]
    fn picker_cards_name_presets_by_their_stored_number() {
        let _restore = RestoreLang(i18n::current());
        i18n::set_lang(i18n::Lang::En);
        let list = vec![
            preset("5", ""),
            preset("x", "Odd"),
            preset("2", "Porch"),
            preset("7", ""),
        ];
        let mut names = BTreeMap::new();
        names.insert("2".to_owned(), "Back door".to_owned());
        names.insert("7".to_owned(), "Garage".to_owned());
        let cards = schedule_cards(Some(&list), Some(&names));
        let got: Vec<_> = cards
            .iter()
            .map(|c| (c.chip.as_str(), c.label.as_str()))
            .collect();
        // The first card is preset 5: the fallback names 5, not the list position 1.
        // ADR-0059: the provider's name (Porch) wins over the local one; the local
        // name (Garage) is only the fallback when the provider has none.
        assert_eq!(got, [("5", "Position 5"), ("2", "Porch"), ("7", "Garage")]);
        assert!(schedule_cards(None, None).is_empty());
    }

    #[test]
    fn a_row_is_missing_only_when_the_loaded_list_lacks_its_preset() {
        let _restore = RestoreLang(i18n::current());
        i18n::set_lang(i18n::Lang::En);
        let list = presets(); // ids 1 and 3
        assert!(!preset_is_missing(Some(&list), &row_with(3)));
        assert!(preset_is_missing(Some(&list), &row_with(7)));
        assert!(!preset_is_missing(None, &row_with(7)), "not loaded yet");
        assert!(
            !preset_is_missing(Some(&list), &row_with(0)),
            "invalid, not missing"
        );
        assert_eq!(
            row_preset_title(Some(&list), None, &row_with(7)),
            "#7 Missing preset"
        );
        assert_eq!(row_preset_title(None, None, &row_with(7)), "#7");
        assert!(row_preset_title(Some(&list), None, &row_with(3)).starts_with("#3 "));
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
        let source = DeviceId::new("row-height");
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
                    None,
                    &mut enter,
                    None,
                    RowPresets {
                        state,
                        source: &source,
                        presets: with_name.then_some(presets.as_slice()),
                        names: with_name.then_some(&names),
                    },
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
    fn off_row_and_day_chip_colors_meet_wcag_aa_in_both_modes_and_all_accents() {
        use camdeck_config::model::AccentPref;
        use theme::{ThemeMode, contrast};

        let prev_mode = theme::current_mode();
        let prev_accent = theme::current_accent();
        theme::set_windows_accent(Some([0x1A, 0x73, 0xE8]));
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            theme::set_mode(mode);
            for accent in AccentPref::ALL {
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
                // Selected camera row: p.text on p.accent_soft must stay >= 4.5:1 across all 8 accents
                assert!(
                    contrast(p.text, p.accent_soft) >= 4.5,
                    "{mode:?} {accent:?} selected camera row text contrast {}",
                    contrast(p.text, p.accent_soft)
                );
            }
        }
        theme::set_windows_accent(None);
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

        assert_eq!(canonical_device(&state, &cloud), lan);
        assert_eq!(canonical_device(&state, &lan), lan);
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
    fn the_footer_buttons_are_named_by_what_they_do() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        let (state, a, _) = two_cameras();
        let h = Harness::builder()
            .with_size(egui::vec2(820.0, 120.0))
            .with_context_setup(install_look)
            .build_ui_state(
                |ui, mem: &mut ScheduleEditorState| {
                    let device = DeviceId::lan("cam1");
                    show_footer(ui, &device, mem, Vec::new());
                },
                loaded(&state, &a),
            );
        h.get_by_role_and_label(egui::Role::Button, i18n::t(Key::PresetScheduleSave));
        h.get_by_role_and_label(egui::Role::Button, i18n::t(Key::PresetScheduleDiscard));
        assert!(
            h.query_by_role_and_label(egui::Role::Button, "Done")
                .is_none(),
            "the vague \"Done\" is gone"
        );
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
    fn dialog_and_ticker_pick_the_same_canonical_device() {
        use crate::names::VendorInfo;
        use camdeck_config::model::{CameraPresetSchedule, PresetScheduleEntry, ScheduleTime};

        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let lan = DeviceId::lan("cam1");
        let cloud = DeviceId::bridge("ezviz", "FFFF6666");
        let mut cfg = Config::default();
        for (id, provider) in [
            (cloud.clone(), ProviderId::bridge("ezviz")),
            (lan.clone(), ProviderId::lan()),
        ] {
            cfg.camera.push(CameraConfig::new(
                id,
                "Gate",
                provider,
                PresetKey::new("ezviz-h8c"),
                "192.0.2.10",
            ));
        }
        cfg.preset_schedules.insert(
            cloud.as_str().to_owned(),
            CameraPresetSchedule {
                enabled: true,
                entries: vec![PresetScheduleEntry {
                    time: ScheduleTime::new(7, 0).expect("valid time"),
                    days: Weekday::ALL.to_vec(),
                    preset: 1,
                    enabled: true,
                }],
            },
        );
        let mut state = AppState::new(&dir, &cfg, Layout::default());
        for (id, serial) in [(&lan, "CS-H8c-R100-FFFF6666"), (&cloud, "FFFF6666")] {
            state.names.insert(
                id.clone(),
                VendorInfo {
                    name: Some("Gate".into()),
                    model: None,
                    serial: Some(serial.into()),
                },
            );
        }
        // Each preset-loading stage: none loaded, only the cloud twin, then both.
        let stages: [&[&DeviceId]; 3] = [&[], &[&cloud], &[&cloud, &lan]];
        for loaded in stages {
            for id in loaded {
                state.presets.insert((*id).clone(), presets());
            }
            let ticker: Vec<String> = state.effective_preset_schedules().into_keys().collect();
            assert_eq!(ticker.len(), 1, "one schedule per physical camera");
            for opened in [&lan, &cloud] {
                assert_eq!(canonical_device(&state, opened).as_str(), ticker[0]);
                let mut mem = ScheduleEditorState::default();
                assert_eq!(
                    sync_open_device(&state, opened, &mut mem).as_str(),
                    ticker[0]
                );
            }
            assert_eq!(
                camera_ids(&state)
                    .iter()
                    .map(|d| d.as_str().to_owned())
                    .collect::<Vec<_>>(),
                ticker,
            );
        }
    }

    #[test]
    fn sync_open_device_loads_twin_schedule_keeps_dirty_id_stable_and_never_runs_two_schedules() {
        use crate::names::VendorInfo;
        use crate::state::update;
        use camdeck_config::model::{CameraPresetSchedule, PresetScheduleEntry, ScheduleTime};
        use time::macros::datetime;

        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let lan = DeviceId::lan("cam1");
        let cloud = DeviceId::bridge("ezviz", "ABCD1234");
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            cloud.clone(),
            "Gate",
            ProviderId::bridge("ezviz"),
            PresetKey::new("ezviz-h8c"),
            "192.0.2.10",
        ));
        cfg.camera.push(CameraConfig::new(
            lan.clone(),
            "Gate",
            ProviderId::lan(),
            PresetKey::new("ezviz-h8c"),
            "192.0.2.10",
        ));
        let saved_entry = PresetScheduleEntry {
            time: ScheduleTime::new(7, 0).expect("valid time"),
            days: Weekday::ALL.to_vec(),
            preset: 1,
            enabled: true,
        };
        cfg.preset_schedules.insert(
            cloud.as_str().to_owned(),
            CameraPresetSchedule {
                enabled: true,
                entries: vec![saved_entry.clone()],
            },
        );
        let mut state = AppState::new(&dir, &cfg, Layout::default());
        state.names.insert(
            cloud.clone(),
            VendorInfo {
                name: Some("Gate".into()),
                model: None,
                serial: Some("ABCD1234".into()),
            },
        );
        state.names.insert(
            lan.clone(),
            VendorInfo {
                name: Some("Gate".into()),
                model: None,
                serial: Some("CS-H8c-R100-ABCD1234".into()),
            },
        );

        // 1. Only the cloud twin has loaded presets, so it is canonical: the editor opens on it.
        state.presets.insert(cloud.clone(), presets());
        let mut mem = ScheduleEditorState::default();
        let target1 = sync_open_device(&state, &cloud, &mut mem);
        assert_eq!(target1, cloud, "cloud initially holds the presets");
        assert_eq!(mem.rows.len(), 1, "cloud schedule loaded");
        assert!(!mem.is_dirty());

        // 2. User edits a row (editor becomes dirty), then LAN presets load and LAN becomes canonical.
        mem.rows[0].time_text = "08:30".into();
        assert!(mem.is_dirty());
        state.presets.insert(lan.clone(), presets());
        let target_dirty = sync_open_device(&state, &cloud, &mut mem);
        assert_eq!(
            target_dirty, cloud,
            "dirty editor must keep its open device id stable when the canonical device changes"
        );
        assert_eq!(
            mem.rows[0].time_text, "08:30",
            "unsaved edits must not be wiped when the canonical device changes"
        );

        // 3. Reopening cleanly (not dirty) with cloud id targets LAN and still loads cloud's saved schedule.
        mem.clear();
        let target_clean = sync_open_device(&state, &cloud, &mut mem);
        assert_eq!(target_clean, lan);
        assert_eq!(
            mem.rows.len(),
            1,
            "opening on LAN twin must show schedule stored on cloud twin"
        );
        assert_eq!(mem.rows[0].time_text, "07:00");

        // 4. Saving onto LAN clears the stale cloud twin entry so the camera never has two schedules.
        let sched = mem.to_schedule().expect("valid schedule");
        let _ = update(
            &mut state,
            Msg::SavePresetSchedule {
                device: lan.clone(),
                schedule: sched.clone(),
            },
        );
        assert!(state.settings.preset_schedules.contains_key(lan.as_str()));
        assert!(
            !state.settings.preset_schedules.contains_key(cloud.as_str()),
            "saving on canonical id must clear linked twin's schedule"
        );

        // 5. Even if both twins somehow have entries in config, PresetScheduleTick fires at most ONE move.
        state
            .settings
            .preset_schedules
            .insert(cloud.as_str().to_owned(), sched);
        let _ = update(
            &mut state,
            Msg::PresetScheduleTick(datetime!(2026-12-07 06:59:55 +07:00)),
        );
        let fx = update(
            &mut state,
            Msg::PresetScheduleTick(datetime!(2026-12-07 07:00:05 +07:00)),
        );
        let goto_devices: Vec<DeviceId> = fx
            .into_iter()
            .filter_map(|e| match e {
                crate::state::Effect::ScheduledGotoPreset { device, .. } => Some(device),
                _ => None,
            })
            .collect();
        assert_eq!(
            goto_devices,
            vec![lan],
            "ticker must fire at most one scheduled move per physical camera"
        );
    }

    #[test]
    fn group_presets_reads_from_preset_owner_when_capability_and_presets_differ() {
        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let lan = DeviceId::lan("cam1");
        let cloud = DeviceId::bridge("ezviz", "AAAA9999");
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
        cfg.preset_names
            .entry(lan.as_str().to_owned())
            .or_default()
            .insert("3".into(), "Driveway".into());
        let mut state = AppState::new(&dir, &cfg, Layout::default());
        state.presets.insert(lan.clone(), presets());

        // Even when primary is `cloud` (e.g. dirty editor pinned to cloud), group_presets resolves
        // to `lan`'s loaded presets, preset names, and run-now target device.
        let members = vec![lan.clone(), cloud.clone()];
        let GroupPresets {
            presets: list,
            names,
            source,
        } = group_presets(&state, &cloud, &members);
        assert_eq!(source, lan);
        assert_eq!(list.map(<[Preset]>::len), Some(2));
        assert_eq!(preset_title(list, names, 3), "#3 Driveway");
    }

    #[test]
    fn invalid_drag_value_paints_both_danger_border_and_focus_ring() {
        fn collect_strokes(shape: &egui::Shape, out: &mut Vec<Stroke>) {
            match shape {
                egui::Shape::Rect(r) => {
                    if r.stroke.width > 0.0 {
                        out.push(r.stroke);
                    }
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| collect_strokes(s, out)),
                _ => {}
            }
        }

        let (state, a, _) = two_cameras();
        let mut mem = loaded(&state, &a);
        mem.add_row();
        mem.rows[0].preset = 0; // invalid!
        let ctx = egui::Context::default();
        install_look(&ctx);
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(680.0, 200.0))),
            ..Default::default()
        };
        let draw_row = |ui: &mut egui::Ui, row: &mut EditorRow| {
            let mut focus = None;
            let mut enter = false;
            ui.set_width(600.0);
            schedule_row(
                ui,
                0,
                row,
                &mut focus,
                first_invalid_reason(std::slice::from_ref(row)),
                &mut enter,
                None,
                RowPresets {
                    state: &state,
                    source: &a,
                    presets: None,
                    names: None,
                },
            );
        };
        // Warm up, then Tab three times (Toggle -> Time -> Preset) to focus the invalid DragValue.
        theme::run_headless(&ctx, input.clone(), |ui| draw_row(ui, &mut mem.rows[0]));
        let mut tab_input = input.clone();
        for _ in 0..3 {
            tab_input.events = vec![egui::Event::Key {
                key: egui::Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }];
            theme::run_headless(&ctx, tab_input.clone(), |ui| draw_row(ui, &mut mem.rows[0]));
        }
        let mut out = ctx.run_ui(input, |ui| draw_row(ui, &mut mem.rows[0]));
        out.textures_delta.clear();
        let mut strokes = Vec::new();
        for c in &out.shapes {
            collect_strokes(&c.shape, &mut strokes);
        }
        let p = theme::palette();
        assert!(
            strokes.contains(&Stroke::new(2.0, p.danger)),
            "invalid DragValue must paint 2 px danger border: {strokes:?}"
        );
        assert!(
            strokes.contains(&Stroke::new(2.0, p.accent)),
            "focused invalid DragValue must also paint 2 px accent focus ring: {strokes:?}"
        );
    }

    #[test]
    fn rendered_weekday_chips_meet_ui_dna_minimum_size_and_gap_in_both_languages() {
        let _restore = RestoreLang(i18n::current());
        let ctx = egui::Context::default();
        install_look(&ctx);
        for lang in [i18n::Lang::En, i18n::Lang::Vi] {
            i18n::set_lang(lang);
            let mut row = EditorRow::new_default();
            let mut rect = Rect::NOTHING;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 120.0))),
                ..Default::default()
            };
            theme::run_headless(&ctx, input, |ui| {
                rect = ui.scope(|ui| day_chips(ui, &mut row)).response.rect;
            });
            assert!(
                rect.height() >= 28.0,
                "{lang:?} day_chips height {} below 28",
                rect.height()
            );
            assert!(
                rect.width() >= 7.0 * 28.0 + 6.0 * 4.0 - 0.5,
                "{lang:?} day_chips width {} below 7*28 + 6*4",
                rect.width()
            );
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
