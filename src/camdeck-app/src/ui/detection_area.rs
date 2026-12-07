//! UI: the detection area layer (ADR-0027). A translucent overlay of the camera's active
//! cells over a tile, the More menu section that switches it on, and the editor window.
//!
//! Kept apart from the tile drawing so other overlays (object detection boxes) stack
//! beside it. Pure geometry is in [`cell_rect`] and [`cell_at`]; colours come from
//! `ui/theme.rs`, labels from `i18n`.

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke};

use camdeck_core::area::{DetectionArea, DetectionZone};
use camdeck_core::caps::QuickControl;
use camdeck_core::ids::{DeviceId, PresetId};

use super::TileSource;
use super::icons::Icon;
use super::modal::{self, ModalSpec};
use super::theme::{self, space, text};
use super::zoom::TileZoom;
use crate::detection_area::{AreaMsg, Editor, EditorPhase};
use crate::gl_upload::TileTextures;
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg, PtzCmd};

/// What a tile's camera allows with its detection area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AreaOffer {
    /// Shown, not written (ONVIF cell motion).
    ReadOnly,
    /// Shown and editable.
    Editable,
}

/// Screen rect of cell (`row`, `col`) of a `rows`×`cols` grid over `video`, the screen rect
/// of the whole picture, seen through `zoom`'s crop. `None` when the cell is out of view.
pub fn cell_rect(
    row: u8,
    col: u8,
    rows: u8,
    cols: u8,
    video: Rect,
    zoom: TileZoom,
) -> Option<Rect> {
    if rows == 0 || cols == 0 || row >= rows || col >= cols {
        return None;
    }
    let uv = zoom.uv_rect();
    if uv.width() <= 0.0 || uv.height() <= 0.0 {
        return None;
    }
    let (rf, cf) = (f32::from(rows), f32::from(cols));
    let to_x = |u: f32| video.left() + (u - uv.left()) / uv.width() * video.width();
    let to_y = |v: f32| video.top() + (v - uv.top()) / uv.height() * video.height();
    let r = Rect::from_min_max(
        egui::pos2(to_x(f32::from(col) / cf), to_y(f32::from(row) / rf)),
        egui::pos2(to_x(f32::from(col + 1) / cf), to_y(f32::from(row + 1) / rf)),
    )
    .intersect(video);
    (r.width() > 0.0 && r.height() > 0.0).then_some(r)
}

/// The cell under `pos` in a `rows`×`cols` grid filling `rect` (no zoom).
pub fn cell_at(pos: Pos2, rect: Rect, rows: u8, cols: u8) -> Option<(u8, u8)> {
    if rows == 0 || cols == 0 || !rect.contains(pos) || rect.width() <= 0.0 {
        return None;
    }
    let fx = (pos.x - rect.left()) / rect.width();
    let fy = (pos.y - rect.top()) / rect.height();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let pick = |f: f32, n: u8| ((f * f32::from(n)).floor() as u8).min(n - 1);
    Some((pick(fy, rows), pick(fx, cols)))
}

/// A key the picture of the editor answers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridKey {
    Left,
    Right,
    Up,
    Down,
    /// Marks or unmarks the cell under the cursor.
    Toggle,
    SelectAll,
}

impl GridKey {
    /// The keys pressed this frame, in the order they were pressed.
    fn pressed(input: &egui::InputState) -> Vec<Self> {
        const KEYS: [(egui::Key, GridKey); 6] = [
            (egui::Key::ArrowLeft, GridKey::Left),
            (egui::Key::ArrowRight, GridKey::Right),
            (egui::Key::ArrowUp, GridKey::Up),
            (egui::Key::ArrowDown, GridKey::Down),
            (egui::Key::Space, GridKey::Toggle),
            (egui::Key::A, GridKey::SelectAll),
        ];
        input
            .events
            .iter()
            .filter_map(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if !modifiers.alt => KEYS.iter().find(|(k, _)| k == key).map(|(_, g)| *g),
                _ => None,
            })
            .collect()
    }
}

/// The cell the keyboard works on. It stops at the edges instead of wrapping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellCursor {
    pub row: u8,
    pub col: u8,
}

impl CellCursor {
    /// This cursor moved inside a `rows` x `cols` grid (a smaller grid pulls it back in).
    fn clamped(self, rows: u8, cols: u8) -> Self {
        Self {
            row: self.row.min(rows.saturating_sub(1)),
            col: self.col.min(cols.saturating_sub(1)),
        }
    }

    /// The cursor after `key`; Toggle and SelectAll leave it where it is.
    pub fn step(self, key: GridKey, rows: u8, cols: u8) -> Self {
        let at = self.clamped(rows, cols);
        match key {
            GridKey::Left => Self {
                col: at.col.saturating_sub(1),
                ..at
            },
            GridKey::Right => Self {
                col: (at.col + 1).min(cols.saturating_sub(1)),
                ..at
            },
            GridKey::Up => Self {
                row: at.row.saturating_sub(1),
                ..at
            },
            GridKey::Down => Self {
                row: (at.row + 1).min(rows.saturating_sub(1)),
                ..at
            },
            GridKey::Toggle | GridKey::SelectAll => at,
        }
    }
}

/// Applies `keys` in order to `area`'s editor: the new cursor and what to ask of the editor.
pub fn apply_keys(
    mut cursor: CellCursor,
    keys: &[GridKey],
    area: &DetectionArea,
) -> (CellCursor, Vec<AreaMsg>) {
    let (rows, cols) = (area.rows(), area.cols());
    let mut out = Vec::new();
    // A cell marked by an earlier key of the same frame is not yet in `area`.
    let mut toggled: Option<(u8, u8, bool)> = None;
    for &key in keys {
        cursor = cursor.step(key, rows, cols);
        match key {
            GridKey::Toggle if rows > 0 && cols > 0 => {
                let was = match toggled {
                    Some((r, c, v)) if (r, c) == (cursor.row, cursor.col) => v,
                    _ => area.get(cursor.row, cursor.col),
                };
                toggled = Some((cursor.row, cursor.col, !was));
                out.push(AreaMsg::Paint {
                    row: cursor.row,
                    col: cursor.col,
                    on: !was,
                });
            }
            GridKey::SelectAll => out.push(AreaMsg::Fill(true)),
            _ => {}
        }
    }
    (cursor, out)
}

/// Blueprint 5.7: a selected cell is the accent at alpha 96.
const SELECTED_ALPHA: u8 = 96;
/// Blueprint 5.7: the selected cell's border (1.4.1: not shown by colour alone).
const SELECTED_BORDER: f32 = 2.0;
/// Blueprint 5.7: the check glyph in the selected cell's corner.
const SELECTED_CHECK: f32 = 12.0;
/// Gap between the check glyph and the cell's corner, inside the border.
const SELECTED_CHECK_INSET: f32 = 4.0;

fn fill_color() -> Color32 {
    theme::dark()
        .accent
        .gamma_multiply(f32::from(SELECTED_ALPHA) / 255.0)
}

/// The faint grid lines over the picture. The picture stays dark in both modes, so every canvas
/// colour comes from the dark palette, never from the active (maybe light) one.
fn grid_line_color() -> Color32 {
    theme::dark().text.gamma_multiply(0.45)
}

/// The keyboard cursor's ring around one cell.
fn focus_ring_color() -> Color32 {
    theme::dark().accent
}

/// Where the editor marks a selected `cell`: the border rect (the stroke sits
/// inside the cell, so neighbours never overlap) and the check glyph at the
/// top-right corner, left out when the cell is too small to hold it.
fn selected_cell_marks(cell: Rect) -> (Rect, Option<Rect>) {
    let border = cell.shrink(SELECTED_BORDER / 2.0);
    let need = SELECTED_CHECK + 2.0 * SELECTED_CHECK_INSET + SELECTED_BORDER;
    let check = (cell.width() >= need && cell.height() >= need).then(|| {
        let corner = egui::pos2(
            cell.right() - SELECTED_BORDER - SELECTED_CHECK_INSET,
            cell.top() + SELECTED_BORDER + SELECTED_CHECK_INSET,
        );
        Rect::from_min_max(
            egui::pos2(corner.x - SELECTED_CHECK, corner.y),
            egui::pos2(corner.x, corner.y + SELECTED_CHECK),
        )
    });
    (border, check)
}

/// Fills the active cells of `area` over the picture at `video`, through `zoom`.
pub fn paint_overlay(painter: &egui::Painter, video: Rect, zoom: TileZoom, area: &DetectionArea) {
    let painter = painter.with_clip_rect(painter.clip_rect().intersect(video));
    let fill = fill_color();
    for r in 0..area.rows() {
        for c in 0..area.cols() {
            if area.get(r, c)
                && let Some(cell) = cell_rect(r, c, area.rows(), area.cols(), video, zoom)
            {
                painter.rect_filled(cell, 0.0, fill);
            }
        }
    }
}

/// The editor's picture: active cells plus faint grid lines.
fn paint_grid(painter: &egui::Painter, video: Rect, area: &DetectionArea) {
    paint_overlay(painter, video, TileZoom::default(), area);
    // 1.4.11: grid lines are part of the picture's meaning, so they need 3:1 against it.
    let line = Stroke::new(1.0, grid_line_color());
    let (rows, cols) = (area.rows(), area.cols());
    for c in 1..cols {
        let x = video.left() + video.width() * f32::from(c) / f32::from(cols);
        painter.line_segment(
            [egui::pos2(x, video.top()), egui::pos2(x, video.bottom())],
            line,
        );
    }
    for r in 1..rows {
        let y = video.top() + video.height() * f32::from(r) / f32::from(rows);
        painter.line_segment(
            [egui::pos2(video.left(), y), egui::pos2(video.right(), y)],
            line,
        );
    }
    // 1.4.1: selected cells also get a border and a check, not only a tint.
    let pal = theme::dark();
    for r in 0..rows {
        for c in 0..cols {
            if area.get(r, c)
                && let Some(cell) = cell_rect(r, c, rows, cols, video, TileZoom::default())
            {
                let (border, check) = selected_cell_marks(cell);
                painter.rect_stroke(
                    border,
                    0.0,
                    Stroke::new(SELECTED_BORDER, pal.accent),
                    egui::StrokeKind::Middle,
                );
                if let Some(check) = check {
                    painter.circle_filled(check.center(), SELECTED_CHECK / 2.0, pal.accent);
                    super::icons::paint(
                        painter,
                        check.shrink(2.0),
                        super::icons::Icon::Check,
                        pal.on_accent,
                    );
                }
            }
        }
    }
}

/// The More menu section: the overlay switch and the editor entry.
pub fn menu_section(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    offer: AreaOffer,
) -> Vec<Msg> {
    let mut out = Vec::new();
    // The heading, switch and notes sit in by the menu row inset; the edit action below is a
    // full-width menu row that insets its own icon by the same amount, so the two line up.
    super::menu::inset(ui, |ui| {
        super::menu::heading(ui, i18n::t(Key::AreaGroup));
        let mut on = state.area.shown(id);
        if theme::toggle_row(ui, i18n::t(Key::AreaShow), None, &mut on)
            .on_hover_text(i18n::t(Key::AreaShowTip))
            .changed()
        {
            out.push(Msg::Area(AreaMsg::Toggle(id.clone())));
        }
        if let Some(e) = state.area.overlay_error(id) {
            ui.label(
                RichText::new(i18n::area_read_failed(e))
                    .size(text::CAPTION)
                    .color(theme::palette().danger),
            );
        }
    });
    match offer {
        AreaOffer::Editable => {
            let busy = state.area.editor().is_some_and(|e| e.busy());
            let edit = ui.add_enabled_ui(!busy, |ui| {
                super::menu::action(ui, Icon::Edit, i18n::t(Key::AreaEdit))
            });
            if edit.inner.clicked() {
                out.push(Msg::Area(AreaMsg::Edit(id.clone())));
                ui.close();
            }
        }
        AreaOffer::ReadOnly => {
            super::menu::inset(ui, |ui| {
                ui.label(
                    RichText::new(i18n::t(Key::AreaReadOnlyHint))
                        .size(text::CAPTION)
                        .color(theme::palette().text_muted),
                );
            });
        }
    }
    out
}

/// What the editor can show for camera `id`: its own area (`None`) first, then every preset
/// with its display name.
pub fn target_choices(state: &AppState, id: &DeviceId) -> Vec<(Option<PresetId>, String)> {
    let names = state.preset_names_for(id);
    let mut out = vec![(None, i18n::t(Key::AreaTargetCamera).to_owned())];
    if let Some(list) = state.presets.get(id) {
        out.extend(list.iter().enumerate().map(|(i, p)| {
            (
                Some(p.id.clone()),
                super::ptz::resolve_preset_name(i, p, names),
            )
        }));
    }
    out
}

/// The message that shows `target` in the editor of camera `id`.
fn open_target(id: &DeviceId, target: Option<PresetId>) -> AreaMsg {
    match target {
        None => AreaMsg::Edit(id.clone()),
        Some(preset) => AreaMsg::EditPreset {
            id: id.clone(),
            preset,
            saved: None,
        },
    }
}

/// The area picker, and for a preset its note and the Move button. Opening a preset never moves
/// the camera: only the button does.
fn target_row(ui: &mut egui::Ui, state: &AppState, ed: &Editor, out: &mut Vec<Msg>) {
    let choices = target_choices(state, &ed.id);
    if choices.len() < 2 {
        return;
    }
    let p = theme::palette();
    let current = choices
        .iter()
        .find(|(t, _)| t.as_ref() == ed.preset.as_ref())
        .map_or_else(String::new, |(_, label)| label.clone());
    ui.horizontal(|ui| {
        let lbl = ui.label(RichText::new(i18n::t(Key::AreaTarget)).size(text::BODY));
        ui.add_enabled_ui(!ed.busy(), |ui| {
            // Named by the label beside it, so screen readers announce what the picker is for.
            let combo = egui::ComboBox::from_id_salt("camdeck.area.target")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for (target, label) in &choices {
                        let selected = target.as_ref() == ed.preset.as_ref();
                        if ui.selectable_label(selected, label).clicked() && !selected {
                            out.push(Msg::Area(open_target(&ed.id, target.clone())));
                        }
                    }
                });
            let _ = combo.response.labelled_by(lbl.id);
        });
        if let Some(preset) = &ed.preset {
            let kind = theme::ButtonKind::Secondary;
            if theme::add_button(ui, kind, i18n::t(Key::AreaMoveToPreset), true)
                .on_hover_text(i18n::t(Key::AreaMoveToPresetTip))
                .clicked()
            {
                out.push(Msg::Ptz(ed.id.clone(), PtzCmd::Goto(preset.clone())));
            }
        }
    });
    if ed.preset.is_some() {
        ui.label(
            RichText::new(i18n::t(Key::AreaPresetHelp))
                .size(text::CAPTION)
                .color(p.text_muted),
        );
        let was = state.settings.preset_area_sync.contains(ed.id.as_str());
        let mut on = was;
        theme::toggle_row(ui, i18n::t(Key::AreaPresetSync), None, &mut on)
            .on_hover_text(i18n::t(Key::AreaPresetSyncTip));
        if on != was {
            out.push(Msg::SetPresetAreaSync(ed.id.clone(), on));
        }
        if state.quick.get(&ed.id, QuickControl::Tracking) == Some(true) {
            ui.label(
                RichText::new(i18n::t(Key::AreaTrackingNote))
                    .size(text::CAPTION)
                    .color(p.warning),
            );
        }
    }
    ui.add_space(space::XS);
}

/// The status line of the editor: its text and colour. `preset` edits a local preset area.
pub fn status(phase: &EditorPhase, preset: bool) -> Option<(String, Color32)> {
    let p = theme::palette();
    match phase {
        EditorPhase::Loading => Some((i18n::t(Key::AreaLoading).to_owned(), p.text_muted)),
        EditorPhase::ReadFailed(e) => Some((i18n::area_read_failed(e), p.danger)),
        EditorPhase::Ready => None,
        EditorPhase::Saving(_) => Some((i18n::t(Key::AreaSaving).to_owned(), p.text_muted)),
        EditorPhase::Saved if preset => Some((i18n::t(Key::AreaPresetSaved).to_owned(), p.success)),
        EditorPhase::Saved => Some((i18n::t(Key::AreaSaved).to_owned(), p.success)),
        EditorPhase::SaveFailed(e) => Some((i18n::area_save_failed(e), p.danger)),
    }
}

/// Which way the current drag paints, kept for the drag's length.
fn drag_mode_id() -> egui::Id {
    egui::Id::unique("camdeck.area.drag_mode")
}

fn body(ui: &mut egui::Ui, state: &AppState, textures: &TileTextures, out: &mut Vec<Msg>) {
    let Some(ed) = state.area.editor() else {
        return;
    };
    let p = theme::palette();
    target_row(ui, state, ed, out);
    if let Some((line, color)) = status(&ed.phase, ed.preset.is_some()) {
        ui.label(RichText::new(line).size(text::BODY).color(color));
    }
    let Some(area) = ed.draft.as_ref() else {
        return;
    };
    ui.label(
        RichText::new(i18n::t(Key::AreaHelp))
            .size(text::CAPTION)
            .color(p.text_muted),
    );
    if area.zone() == DetectionZone::Human {
        ui.label(
            RichText::new(i18n::t(Key::AreaHumanZone))
                .size(text::CAPTION)
                .color(p.text_muted),
        );
    }
    if ed.editable() {
        ui.label(
            RichText::new(i18n::t(Key::AreaHelpKeys))
                .size(text::CAPTION)
                .color(p.text_muted),
        );
    }
    ui.add_space(space::XS);
    let tex = textures
        .get(&ed.id)
        .map(|t| (t.texture_id(), t.size()))
        .filter(|(_, (w, h))| *w > 1 && *h > 1);
    if tex.is_none() {
        ui.label(
            RichText::new(i18n::t(Key::AreaNoPicture))
                .size(text::CAPTION)
                .color(p.text_muted),
        );
    }
    editor_canvas(ui, area, ed.editable(), tex, out);
    ui.add_space(space::XS);
    let total = usize::from(area.rows()) * usize::from(area.cols());
    let on = area.active_count();
    ui.label(
        RichText::new(i18n::area_cells(on, total))
            .size(text::CAPTION)
            .color(p.text_muted),
    );
    if on == 0 {
        let warn = if ed.preset.is_some() {
            Key::AreaPresetEmptyWarn
        } else {
            Key::AreaEmptyWarn
        };
        ui.label(
            RichText::new(i18n::t(warn))
                .size(text::CAPTION)
                .color(p.warning),
        );
    }
}

/// Where the keyboard cursor of the picture is kept between frames.
fn cursor_id(grid: egui::Id) -> egui::Id {
    grid.with("cursor")
}

/// Id of the picture of the editor, inside the `ui` it is drawn in.
fn grid_id(ui: &egui::Ui) -> egui::Id {
    ui.scope_id().with("camdeck.area.grid")
}

/// Room kept below the picture for the cell count and the empty warning.
const CANVAS_RESERVE: f32 = 2.0 * (text::CAPTION * 1.4) + 3.0 * space::XS;
/// The picture is never drawn shorter than this, even in a very small dialog.
const CANVAS_MIN_HEIGHT: f32 = 120.0;
/// The picture is never drawn taller than this.
const CANVAS_MAX_HEIGHT: f32 = 420.0;

/// Height of the editor picture: the picture's own shape at `width` (`aspect` is height over
/// width), but no taller than the `visible` room so that every row of the grid can be seen.
fn canvas_height(width: f32, aspect: f32, visible: f32) -> f32 {
    (width * aspect)
        .min(CANVAS_MAX_HEIGHT)
        .min(visible)
        .max(CANVAS_MIN_HEIGHT)
}

/// The picture with its cells: drawn, named for screen readers, and worked by mouse and keyboard.
/// `tex` is the camera picture (texture and size) when there is one.
fn editor_canvas(
    ui: &mut egui::Ui,
    area: &DetectionArea,
    editable: bool,
    tex: Option<(egui::TextureId, (u32, u32))>,
    out: &mut Vec<Msg>,
) {
    let (w, h) = tex.map_or((16, 9), |(_, s)| s);
    let width = ui.available_width().max(160.0);
    // What is left of the visible body below this point: the whole grid must be seen, or its
    // bottom rows hide under the footer and cannot be unmarked.
    let visible = ui.clip_rect().bottom() - ui.cursor().top() - CANVAS_RESERVE;
    #[allow(clippy::cast_precision_loss)]
    let height = canvas_height(width, h as f32 / w as f32, visible);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    let grid = grid_id(ui);
    let resp = ui.interact(rect, grid, Sense::click_and_drag());
    let (rows, cols) = (area.rows(), area.cols());
    let total = usize::from(rows) * usize::from(cols);
    let mut cursor: CellCursor = ui.data(|d| d.get_temp(cursor_id(grid))).unwrap_or_default();
    cursor = cursor.clamped(rows, cols);
    // The arrows belong to the picture while it has focus, they must not move focus away.
    if resp.has_focus() && editable {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                grid,
                egui::EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    ..Default::default()
                },
            );
        });
        let keys = ui.input(GridKey::pressed);
        let (next, msgs) = apply_keys(cursor, &keys, area);
        cursor = next;
        out.extend(msgs.into_iter().map(Msg::Area));
    }
    ui.data_mut(|d| d.insert_temp(cursor_id(grid), cursor));
    // The picture reads as one check box: the cell under the cursor, with the totals in its name.
    let cell_on = rows > 0 && cols > 0 && area.get(cursor.row, cursor.col);
    resp.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::CheckBox,
            editable,
            cell_on,
            i18n::area_grid_label(
                cursor.row.saturating_add(1),
                cursor.col.saturating_add(1),
                area.active_count(),
                total,
            ),
        )
    });
    let video = super::zoom::fit(rect, w, h);
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, theme::color::BG_TILE);
    if let Some((tid, _)) = tex {
        painter.image(
            tid,
            video,
            Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)),
            theme::color::IMAGE_TINT,
        );
    }
    paint_grid(&painter, video, area);
    if resp.has_focus()
        && let Some(cell) = cell_rect(
            cursor.row,
            cursor.col,
            rows,
            cols,
            video,
            TileZoom::default(),
        )
    {
        painter.rect_stroke(
            cell.shrink(1.0),
            0.0,
            Stroke::new(2.0, focus_ring_color()),
            egui::StrokeKind::Inside,
        );
    }
    if editable {
        let pointer = resp.interact_pointer_pos();
        let cell = pointer.and_then(|pos| cell_at(pos, video, area.rows(), area.cols()));
        // The first cell decides: a drag that starts on a marked cell unmarks.
        if (resp.drag_started() || resp.clicked())
            && let Some((r, c)) = cell
        {
            ui.data_mut(|d| d.insert_temp(drag_mode_id(), !area.get(r, c)));
        }
        let mode: Option<bool> = ui.data(|d| d.get_temp(drag_mode_id()));
        if (resp.dragged() || resp.clicked() || resp.drag_started())
            && let (Some((row, col)), Some(on)) = (cell, mode)
            && area.get(row, col) != on
        {
            out.push(Msg::Area(AreaMsg::Paint { row, col, on }));
        }
        if resp.drag_stopped() || resp.clicked() {
            ui.data_mut(|d| d.remove::<bool>(drag_mode_id()));
        }
        // A click puts the keyboard cursor where the pointer is.
        if resp.clicked()
            && let Some((r, c)) = cell
        {
            ui.data_mut(|d| d.insert_temp(cursor_id(grid), CellCursor { row: r, col: c }));
        }
    }
}

fn footer(ui: &mut egui::Ui, state: &AppState, out: &mut Vec<Msg>) {
    let Some(ed) = state.area.editor() else {
        return;
    };
    let editable = ed.editable();
    let saving = matches!(ed.phase, EditorPhase::Saving(_));
    ui.horizontal(|ui| {
        // Grid helpers on the left, the dialog actions on the right (Primary last).
        let ghost = theme::ButtonKind::Ghost;
        if theme::add_button(ui, ghost, i18n::t(Key::AreaSelectAll), editable).clicked() {
            out.push(Msg::Area(AreaMsg::Fill(true)));
        }
        if theme::add_button(ui, ghost, i18n::t(Key::AreaClear), editable).clicked() {
            out.push(Msg::Area(AreaMsg::Fill(false)));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let primary = theme::ButtonKind::Primary;
            if theme::add_button(ui, primary, i18n::t(Key::Save), ed.can_save()).clicked() {
                out.push(Msg::Area(AreaMsg::Save));
            }
            ui.add_space(theme::space::SM);
            let secondary = theme::ButtonKind::Secondary;
            if theme::add_button(ui, secondary, i18n::cancel(), !saving).clicked() {
                out.push(Msg::Area(AreaMsg::Close));
            }
        });
    });
}

/// Draws the open detection area editor, if any.
pub fn show(
    ctx: &egui::Context,
    popups: &mut modal::PopupManager,
    state: &AppState,
    tiles: &dyn TileSource,
    textures: &TileTextures,
) -> Vec<Msg> {
    let Some(ed) = state.area.editor() else {
        return Vec::new();
    };
    let id = ed.id.clone();
    // The camera lost its editable area (removed, or its bridge went away): close.
    if tiles.detection_area(&id) != Some(AreaOffer::Editable)
        && !matches!(ed.phase, EditorPhase::Saving(_))
    {
        return vec![Msg::Area(AreaMsg::Close)];
    }
    let title = format!("{} · {}", i18n::t(Key::AreaGroup), state.display_name(&id));
    let spec = ModalSpec::new(
        egui::Id::unique(("camdeck.dialog", "detection_area")),
        "detection_area",
        &title,
    )
    .widths(360.0, 640.0)
    .default_size(560.0, 560.0);
    let mut out = Vec::new();
    let outcome = modal::show_window(
        ctx,
        popups,
        spec,
        &mut out,
        |ui, out| body(ui, state, textures, out),
        |ui, out, ()| footer(ui, state, out),
    );
    if outcome.closed {
        out.push(Msg::Area(AreaMsg::Close));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video() -> Rect {
        Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(400.0, 200.0))
    }

    fn close(a: Rect, b: Rect) -> bool {
        (a.min - b.min).length() < 1e-3 && (a.max - b.max).length() < 1e-3
    }

    #[test]
    fn canvas_height_keeps_the_shape_but_fits_the_visible_room() {
        // Plenty of room: the picture's own shape, capped.
        assert!((canvas_height(480.0, 9.0 / 16.0, 1000.0) - 270.0).abs() < 1e-3);
        assert!((canvas_height(1200.0, 9.0 / 16.0, 1000.0) - CANVAS_MAX_HEIGHT).abs() < 1e-3);
        // Little room: no taller than what is visible, so no row hides under the footer.
        assert!((canvas_height(480.0, 9.0 / 16.0, 200.0) - 200.0).abs() < 1e-3);
        // Almost no room: still a usable picture.
        assert!((canvas_height(480.0, 9.0 / 16.0, 10.0) - CANVAS_MIN_HEIGHT).abs() < 1e-3);
    }

    #[test]
    fn a_selected_cell_gets_a_2px_border_and_a_12px_corner_check() {
        let cell = Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(100.0, 60.0));
        let (border, check) = selected_cell_marks(cell);
        // The 2 px stroke is centred on `border`, so its outer edge is the cell edge.
        assert!(close(border.expand(SELECTED_BORDER / 2.0), cell));
        let check = check.expect("a 100x60 cell holds the check");
        assert_eq!(check.size(), egui::vec2(12.0, 12.0));
        assert!((cell.right() - check.right() - 6.0).abs() < 1e-3);
        assert!((check.top() - cell.top() - 6.0).abs() < 1e-3);
        assert!(cell.contains_rect(check));
    }

    #[test]
    fn a_tiny_selected_cell_keeps_its_border_but_drops_the_check() {
        let cell = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(18.0, 40.0));
        let (border, check) = selected_cell_marks(cell);
        assert!(close(border.expand(SELECTED_BORDER / 2.0), cell));
        assert!(check.is_none());
    }

    #[test]
    fn the_selected_fill_is_the_accent_at_alpha_96() {
        assert_eq!(fill_color().a(), SELECTED_ALPHA);
    }

    #[test]
    fn cells_cover_the_picture_without_zoom() {
        let z = TileZoom::default();
        let first = cell_rect(0, 0, 2, 4, video(), z).unwrap();
        assert!(close(
            first,
            Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(100.0, 100.0))
        ));
        let last = cell_rect(1, 3, 2, 4, video(), z).unwrap();
        assert!(close(
            last,
            Rect::from_min_size(egui::pos2(400.0, 150.0), egui::vec2(100.0, 100.0))
        ));
        assert!(cell_rect(2, 0, 2, 4, video(), z).is_none());
        assert!(cell_rect(0, 4, 2, 4, video(), z).is_none());
    }

    #[test]
    fn cells_follow_the_zoom_crop() {
        // 2× on the top-left quarter: cell (0, 0) of a 2×2 grid fills the picture.
        let z = TileZoom {
            scale: 2.0,
            center: egui::vec2(0.25, 0.25),
        };
        assert!(close(cell_rect(0, 0, 2, 2, video(), z).unwrap(), video()));
        assert!(cell_rect(1, 1, 2, 2, video(), z).is_none());
        // Centred 2×: each cell shows one quarter of the picture.
        let z = TileZoom {
            scale: 2.0,
            center: egui::vec2(0.5, 0.5),
        };
        let r = cell_rect(1, 1, 2, 2, video(), z).unwrap();
        assert!(close(
            r,
            Rect::from_min_max(egui::pos2(300.0, 150.0), video().max)
        ));
    }

    #[test]
    fn cell_at_maps_pointer_to_row_and_column() {
        let v = video();
        assert_eq!(cell_at(egui::pos2(100.0, 50.0), v, 2, 4), Some((0, 0)));
        assert_eq!(cell_at(egui::pos2(499.9, 249.9), v, 2, 4), Some((1, 3)));
        assert_eq!(cell_at(egui::pos2(250.0, 160.0), v, 2, 4), Some((1, 1)));
        assert_eq!(cell_at(egui::pos2(99.0, 60.0), v, 2, 4), None);
        assert_eq!(cell_at(egui::pos2(200.0, 60.0), v, 0, 4), None);
    }

    fn grid(rows: u8, cols: u8, marked: &[(u8, u8)]) -> DetectionArea {
        let mut a = DetectionArea::new(DetectionZone::Motion, rows, cols).unwrap();
        for &(r, c) in marked {
            a.set(r, c, true);
        }
        a
    }

    #[test]
    fn arrows_move_the_cursor_and_stop_at_the_edges() {
        let at = |row, col| CellCursor { row, col };
        let c = at(1, 1);
        assert_eq!(c.step(GridKey::Left, 3, 4), at(1, 0));
        assert_eq!(c.step(GridKey::Right, 3, 4), at(1, 2));
        assert_eq!(c.step(GridKey::Up, 3, 4), at(0, 1));
        assert_eq!(c.step(GridKey::Down, 3, 4), at(2, 1));
        // No wrapping.
        assert_eq!(at(0, 0).step(GridKey::Left, 3, 4), at(0, 0));
        assert_eq!(at(0, 0).step(GridKey::Up, 3, 4), at(0, 0));
        assert_eq!(at(2, 3).step(GridKey::Right, 3, 4), at(2, 3));
        assert_eq!(at(2, 3).step(GridKey::Down, 3, 4), at(2, 3));
        // The other keys leave it, and a smaller grid pulls it back in.
        assert_eq!(c.step(GridKey::Toggle, 3, 4), c);
        assert_eq!(at(9, 9).step(GridKey::Toggle, 3, 4), at(2, 3));
        assert_eq!(at(0, 0).step(GridKey::Down, 0, 0), at(0, 0));
    }

    #[test]
    fn space_toggles_the_cell_under_the_cursor_and_a_marks_all() {
        let a = grid(2, 2, &[(0, 1)]);
        let (cur, out) = apply_keys(CellCursor::default(), &[GridKey::Toggle], &a);
        assert_eq!(cur, CellCursor { row: 0, col: 0 });
        assert_eq!(
            out,
            vec![AreaMsg::Paint {
                row: 0,
                col: 0,
                on: true
            }]
        );
        // On a marked cell it unmarks.
        let (cur, out) = apply_keys(cur, &[GridKey::Right, GridKey::Toggle], &a);
        assert_eq!(cur, CellCursor { row: 0, col: 1 });
        assert_eq!(
            out,
            vec![AreaMsg::Paint {
                row: 0,
                col: 1,
                on: false
            }]
        );
        // Two presses in one frame on the same cell undo each other.
        let (_, out) = apply_keys(
            CellCursor::default(),
            &[GridKey::Toggle, GridKey::Toggle],
            &a,
        );
        assert_eq!(
            out,
            vec![
                AreaMsg::Paint {
                    row: 0,
                    col: 0,
                    on: true
                },
                AreaMsg::Paint {
                    row: 0,
                    col: 0,
                    on: false
                },
            ]
        );
        let (cur, out) = apply_keys(CellCursor::default(), &[GridKey::SelectAll], &a);
        assert_eq!(cur, CellCursor::default());
        assert_eq!(out, vec![AreaMsg::Fill(true)]);
    }

    /// Accessibility node of the picture: role, label, toggled.
    type PictureNode = (egui::Role, String, Option<egui::accesskit::Toggled>);

    /// Draws the editor picture for a few frames; `keys_on` is the frame that gets `keys`.
    /// Returns the messages and the accessibility node of the picture.
    fn drive_canvas(
        area: &DetectionArea,
        editable: bool,
        keys: &[egui::Key],
        keys_on: usize,
    ) -> (Vec<AreaMsg>, Option<PictureNode>) {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        let mut msgs = Vec::new();
        let mut node = None;
        for frame in 0..4 {
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 300.0))),
                ..egui::RawInput::default()
            };
            if frame == keys_on {
                for &key in keys {
                    input.events.push(egui::Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
            }
            let mut out = ctx.run_ui(input, |ui| {
                let id = grid_id(ui);
                if frame == 1 {
                    ui.memory_mut(|m| m.request_focus(id));
                }
                let mut sink = Vec::new();
                editor_canvas(ui, area, editable, None, &mut sink);
                if frame == keys_on {
                    msgs = sink
                        .into_iter()
                        .filter_map(|m| match m {
                            Msg::Area(a) => Some(a),
                            _ => None,
                        })
                        .collect();
                }
            });
            out.textures_delta.clear();
            if let Some(update) = out.platform_output.accesskit_update {
                node = update
                    .nodes
                    .iter()
                    .find(|(_, n)| {
                        n.label()
                            .is_some_and(|l| l.starts_with(i18n::t(Key::AreaGridName)))
                    })
                    .map(|(_, n)| {
                        (
                            n.role(),
                            n.label().unwrap_or_default().to_owned(),
                            n.toggled(),
                        )
                    });
            }
        }
        (msgs, node)
    }

    #[test]
    fn the_picture_is_named_for_screen_readers_with_its_totals() {
        use egui::accesskit::Toggled;
        i18n::set_lang(i18n::Lang::En);
        let a = grid(3, 4, &[(0, 0), (0, 1), (2, 3)]);
        let (_, node) = drive_canvas(&a, true, &[], 99);
        let (role, label, toggled) = node.expect("the picture is in the accessibility tree");
        assert_eq!(role, egui::Role::CheckBox);
        assert_eq!(
            label,
            "Detection area grid. 3 of 12 cells marked. Row 1, column 1"
        );
        assert_eq!(toggled, Some(Toggled::True), "cell (1, 1) is marked");
        // A cell that is off reads as unchecked.
        let off = grid(3, 4, &[(2, 3)]);
        let (_, node) = drive_canvas(&off, true, &[], 99);
        assert_eq!(node.unwrap().2, Some(Toggled::False));
    }

    #[test]
    fn the_same_name_exists_in_vietnamese() {
        assert_eq!(
            i18n::area_grid_label_in(i18n::Lang::Vi, 2, 3, 5, 12),
            "Lưới vùng phát hiện. Đã đánh dấu 5 / 12 ô. Hàng 2, cột 3"
        );
    }

    #[test]
    fn keys_on_the_focused_picture_reach_the_editor() {
        i18n::set_lang(i18n::Lang::En);
        let a = grid(3, 4, &[]);
        let (msgs, _) = drive_canvas(&a, true, &[egui::Key::ArrowRight, egui::Key::Space], 2);
        assert_eq!(
            msgs,
            vec![AreaMsg::Paint {
                row: 0,
                col: 1,
                on: true
            }]
        );
        let (msgs, _) = drive_canvas(&a, true, &[egui::Key::A], 2);
        assert_eq!(msgs, vec![AreaMsg::Fill(true)]);
        // The cursor is where the arrows left it, and the name follows it.
        let (_, node) = drive_canvas(&a, true, &[egui::Key::ArrowDown, egui::Key::ArrowRight], 2);
        assert!(
            node.unwrap().1.ends_with("Row 2, column 2"),
            "name follows the cursor"
        );
    }

    #[test]
    fn a_read_only_picture_ignores_keys() {
        let a = grid(3, 4, &[]);
        let (msgs, node) = drive_canvas(&a, false, &[egui::Key::Space, egui::Key::A], 2);
        assert!(msgs.is_empty(), "{msgs:?}");
        assert!(node.is_some(), "it is still named");
    }

    #[test]
    fn the_grid_lines_are_clearly_visible() {
        // The contrast fix: the lines draw at 45% of the text colour, not the old 20%.
        let line = grid_line_color();
        assert!(line.a() >= 100, "alpha {}", line.a());
    }

    /// Every colour `draw` paints in `mode`: line strokes, rect strokes and fills, circle fills.
    fn painted_colors(mode: theme::ThemeMode, draw: impl FnOnce(&egui::Painter)) -> Vec<Color32> {
        fn walk(shape: &egui::Shape, v: &mut Vec<Color32>) {
            match shape {
                egui::Shape::LineSegment { stroke, .. } => v.push(stroke.color),
                egui::Shape::Rect(r) => {
                    if r.stroke.width > 0.0 {
                        v.push(r.stroke.color);
                    }
                    if r.fill.a() > 0 {
                        v.push(r.fill);
                    }
                }
                egui::Shape::Circle(c) => v.push(c.fill),
                egui::Shape::Vec(list) => list.iter().for_each(|s| walk(s, v)),
                _ => {}
            }
        }
        let ctx = egui::Context::default();
        theme::install(&ctx);
        theme::set_mode(mode);
        let mut draw = Some(draw);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            if let Some(draw) = draw.take() {
                draw(ui.painter());
            }
        });
        theme::set_mode(theme::ThemeMode::Dark);
        out.textures_delta.clear();
        let mut v = Vec::new();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut v));
        v
    }

    #[test]
    fn the_canvas_paints_the_dark_palette_over_video_in_light_mode() {
        let a = grid(3, 4, &[(0, 0), (2, 3)]);
        let video = Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 300.0));
        let colors = painted_colors(theme::ThemeMode::Light, |p| paint_grid(p, video, &a));
        let dark = theme::dark();
        let light = theme::palette_for(theme::ThemeMode::Light);
        assert!(
            colors.contains(&grid_line_color()),
            "grid lines: {colors:?}"
        );
        assert!(colors.contains(&dark.accent), "cell border: {colors:?}");
        assert!(colors.contains(&fill_color()), "cell fill: {colors:?}");
        assert!(
            !colors.contains(&light.accent) && !colors.contains(&light.text.gamma_multiply(0.45)),
            "a light-palette token is painted on the video: {colors:?}"
        );
    }

    #[test]
    fn the_canvas_tokens_come_from_the_dark_palette_in_light_mode() {
        theme::set_mode(theme::ThemeMode::Light);
        let (line, fill, ring) = (grid_line_color(), fill_color(), focus_ring_color());
        theme::set_mode(theme::ThemeMode::Dark);
        let dark = theme::dark();
        assert_eq!(line, dark.text.gamma_multiply(0.45));
        assert_eq!(
            fill,
            dark.accent
                .gamma_multiply(f32::from(SELECTED_ALPHA) / 255.0)
        );
        assert_eq!(ring, dark.accent);
    }

    #[test]
    fn edit_detection_area_is_a_menu_row_not_a_bordered_button() {
        i18n::set_lang(i18n::Lang::En);
        let id = DeviceId::lan("cam-area");
        let st = super::super::shell::tests::state_with(&[(&id, "Gate")], false);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        let mut roles = Vec::new();
        for _ in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let msgs = menu_section(ui, &st, &id, AreaOffer::Editable);
                assert!(msgs.is_empty());
            });
            out.textures_delta.clear();
            if let Some(update) = out.platform_output.accesskit_update {
                roles = update
                    .nodes
                    .iter()
                    .filter(|(_, n)| n.label() == Some(i18n::t(Key::AreaEdit)))
                    .map(|(_, n)| n.role())
                    .collect();
            }
        }
        assert_eq!(roles, vec![egui::Role::MenuItem]);
    }

    /// A camera with presets "1" (named "Door" in Peeper) and "2", its editor on preset "1".
    fn preset_editor(tracking: bool) -> (AppState, DeviceId) {
        use camdeck_core::traits::Preset;

        let id = DeviceId::lan("cam-area");
        let mut st = super::super::shell::tests::state_with(&[(&id, "Gate")], false);
        let preset = |n: &str| Preset {
            id: PresetId::new(n),
            name: String::new(),
            position: None,
        };
        st.presets
            .insert(id.clone(), vec![preset("1"), preset("2")]);
        st.settings
            .preset_names
            .entry(id.as_str().to_owned())
            .or_default()
            .insert("1".into(), "Door".into());
        let quick =
            crate::quick::QuickMsg::Read(id.clone(), QuickControl::Tracking, Some(tracking));
        crate::state::update(&mut st, Msg::Quick(quick));
        let open = AreaMsg::EditPreset {
            id: id.clone(),
            preset: PresetId::new("1"),
            saved: None,
        };
        crate::state::update(&mut st, Msg::Area(open));
        (st, id)
    }

    /// Draws the target row a few frames; returns the messages and the accessibility labels.
    fn drive_target_row(st: &AppState) -> (Vec<Msg>, Vec<String>) {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        let ed = st.area.editor().unwrap();
        let (mut msgs, mut labels) = (Vec::new(), Vec::new());
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(600.0, 300.0))),
                ..egui::RawInput::default()
            };
            let mut out = ctx.run_ui(input, |ui| target_row(ui, st, ed, &mut msgs));
            out.textures_delta.clear();
            if let Some(update) = out.platform_output.accesskit_update {
                labels = update
                    .nodes
                    .iter()
                    .filter_map(|(_, n)| n.label().or_else(|| n.value()).map(str::to_owned))
                    .collect();
            }
        }
        (msgs, labels)
    }

    #[test]
    fn the_editor_lists_the_camera_area_then_every_preset_by_name() {
        i18n::set_lang(i18n::Lang::En);
        let (st, id) = preset_editor(false);
        let choices = target_choices(&st, &id);
        assert_eq!(choices.len(), 3);
        assert_eq!(
            choices[0],
            (None, i18n::t(Key::AreaTargetCamera).to_owned())
        );
        assert_eq!(choices[1], (Some(PresetId::new("1")), "Door".to_owned()));
        assert_eq!(choices[2].0, Some(PresetId::new("2")));
        // Picking a target never moves the camera.
        assert_eq!(open_target(&id, None), AreaMsg::Edit(id.clone()));
        assert!(matches!(
            open_target(&id, Some(PresetId::new("2"))),
            AreaMsg::EditPreset { preset, .. } if preset == PresetId::new("2")
        ));
    }

    #[test]
    fn opening_a_preset_offers_a_move_button_but_does_not_move() {
        i18n::set_lang(i18n::Lang::En);
        let (st, _) = preset_editor(false);
        let (msgs, labels) = drive_target_row(&st);
        assert!(msgs.is_empty(), "no message without a click: {msgs:?}");
        let has = |k: Key| labels.iter().any(|l| l.contains(i18n::t(k)));
        assert!(has(Key::AreaMoveToPreset), "{labels:?}");
        assert!(has(Key::AreaPresetHelp));
        assert!(!has(Key::AreaTrackingNote));
        // With auto-tracking on, the note says the preset area is not used.
        let (st, _) = preset_editor(true);
        let (_, labels) = drive_target_row(&st);
        assert!(
            labels
                .iter()
                .any(|l| l.contains(i18n::t(Key::AreaTrackingNote)))
        );
    }

    #[test]
    fn every_phase_but_ready_has_a_status_line() {
        let e = camdeck_core::error::Error::Timeout;
        assert!(status(&EditorPhase::Ready, false).is_none());
        for phase in [
            EditorPhase::Loading,
            EditorPhase::ReadFailed(e.clone()),
            EditorPhase::Saving(1),
            EditorPhase::Saved,
            EditorPhase::SaveFailed(e),
        ] {
            assert!(status(&phase, false).is_some_and(|(s, _)| !s.is_empty()));
        }
        i18n::set_lang(i18n::Lang::En);
        let saved = |preset| status(&EditorPhase::Saved, preset).unwrap().0;
        assert_ne!(
            saved(true),
            saved(false),
            "a preset area is not saved to the camera"
        );
    }
}
