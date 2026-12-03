//! UI: the detection area layer (ADR-0023). A translucent overlay of the camera's active
//! cells over a tile, the More menu section that switches it on, and the editor window.
//!
//! Kept apart from the tile drawing so other overlays (object detection boxes) stack
//! beside it. Pure geometry is in [`cell_rect`] and [`cell_at`]; colours come from
//! `ui/theme.rs`, labels from `i18n`.

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke};

use camdeck_core::area::{DetectionArea, DetectionZone};
use camdeck_core::ids::DeviceId;

use super::TileSource;
use super::modal::{self, ModalSpec};
use super::theme::{self, space, text};
use super::zoom::TileZoom;
use crate::detection_area::{AreaMsg, EditorPhase};
use crate::gl_upload::TileTextures;
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};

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

fn fill_color() -> Color32 {
    theme::palette().accent.gamma_multiply(0.38)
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
    let line = Stroke::new(1.0, theme::palette().text.gamma_multiply(0.2));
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
}

/// The More menu section: the overlay switch and the editor entry.
pub fn menu_section(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    offer: AreaOffer,
) -> Vec<Msg> {
    let mut out = Vec::new();
    super::menu::heading(ui, i18n::t(Key::AreaGroup));
    let mut on = state.area.shown(id);
    if ui
        .checkbox(&mut on, i18n::t(Key::AreaShow))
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
    match offer {
        AreaOffer::Editable => {
            let kind = theme::ButtonKind::Secondary;
            let busy = state.area.editor().is_some_and(|e| e.busy());
            let label = i18n::t(Key::AreaEdit);
            if theme::add_kind(ui, kind, theme::button(kind, label), !busy).clicked() {
                out.push(Msg::Area(AreaMsg::Edit(id.clone())));
                ui.close();
            }
        }
        AreaOffer::ReadOnly => {
            ui.label(
                RichText::new(i18n::t(Key::AreaReadOnlyHint))
                    .size(text::CAPTION)
                    .color(theme::palette().text_muted),
            );
        }
    }
    out
}

/// The status line of the editor: its text and colour.
pub fn status(phase: &EditorPhase) -> Option<(String, Color32)> {
    let p = theme::palette();
    match phase {
        EditorPhase::Loading => Some((i18n::t(Key::AreaLoading).to_owned(), p.text_muted)),
        EditorPhase::ReadFailed(e) => Some((i18n::area_read_failed(e), p.danger)),
        EditorPhase::Ready => None,
        EditorPhase::Saving(_) => Some((i18n::t(Key::AreaSaving).to_owned(), p.text_muted)),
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
    if let Some((line, color)) = status(&ed.phase) {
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
    let (w, h) = tex.map_or((16, 9), |(_, s)| s);
    let width = ui.available_width().max(160.0);
    #[allow(clippy::cast_precision_loss)]
    let height = (width * h as f32 / w as f32).min(420.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, height), Sense::click_and_drag());
    let video = super::tile::fit(rect, w, h);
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
    if ed.editable() {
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
    }
    ui.add_space(space::XS);
    let total = usize::from(area.rows()) * usize::from(area.cols());
    let on = area.active_count();
    ui.label(
        RichText::new(i18n::area_cells(on, total))
            .size(text::CAPTION)
            .color(p.text_muted),
    );
    if on == 0 {
        ui.label(
            RichText::new(i18n::t(Key::AreaEmptyWarn))
                .size(text::CAPTION)
                .color(p.warning),
        );
    }
}

fn footer(ui: &mut egui::Ui, state: &AppState, out: &mut Vec<Msg>) {
    let Some(ed) = state.area.editor() else {
        return;
    };
    ui.horizontal(|ui| {
        let kind = theme::ButtonKind::Secondary;
        let editable = ed.editable();
        if theme::add_kind(
            ui,
            kind,
            theme::button(kind, i18n::t(Key::AreaSelectAll)),
            editable,
        )
        .clicked()
        {
            out.push(Msg::Area(AreaMsg::Fill(true)));
        }
        if theme::add_kind(
            ui,
            kind,
            theme::button(kind, i18n::t(Key::AreaClear)),
            editable,
        )
        .clicked()
        {
            out.push(Msg::Area(AreaMsg::Fill(false)));
        }
    });
    ui.horizontal(|ui| {
        let kind = theme::ButtonKind::Primary;
        if theme::add_kind(
            ui,
            kind,
            theme::button(kind, i18n::t(Key::Save)),
            ed.can_save(),
        )
        .clicked()
        {
            out.push(Msg::Area(AreaMsg::Save));
        }
        let kind = theme::ButtonKind::Secondary;
        let saving = matches!(ed.phase, EditorPhase::Saving(_));
        if theme::add_kind(ui, kind, theme::button(kind, i18n::cancel()), !saving).clicked() {
            out.push(Msg::Area(AreaMsg::Close));
        }
    });
}

/// Draws the open detection area editor, if any.
pub fn show(
    ctx: &egui::Context,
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
        &title,
    )
    .widths(360.0, 640.0);
    let mut out = Vec::new();
    let outcome = modal::show_window(
        ctx,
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

    #[test]
    fn every_phase_but_ready_has_a_status_line() {
        let e = camdeck_core::error::Error::Timeout;
        assert!(status(&EditorPhase::Ready).is_none());
        for phase in [
            EditorPhase::Loading,
            EditorPhase::ReadFailed(e.clone()),
            EditorPhase::Saving(1),
            EditorPhase::Saved,
            EditorPhase::SaveFailed(e),
        ] {
            assert!(status(&phase).is_some_and(|(s, _)| !s.is_empty()));
        }
    }
}
