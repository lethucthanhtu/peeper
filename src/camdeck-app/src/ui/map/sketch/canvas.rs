//! The sketch canvas: the calm surface, the dot grid, the area regions and the camera markers.

use std::collections::HashMap;

use camdeck_config::areas::ResolvedAreaRect;
use camdeck_config::map_placement::{WallPlacement, drop_area};
use camdeck_core::ids::DeviceId;
use eframe::egui::{self, CornerRadius, Sense, Stroke, Vec2};

use super::Map2dState;
use super::area_region::show_area_region;
use super::drag::ActiveDrag;
use super::grid::paint_grid;
use super::marker::show_camera_marker;
use super::transform::MapTransform;
use super::wall;
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::ui::TileSource;
use crate::ui::theme::{self, radius, space, text};
use crate::ui::tile::{self, TileState};

/// Draws the canvas fed by the map layout. Returns the drop hint the footer should announce
/// while a camera is dragged.
pub(super) fn show_canvas(
    ui: &mut egui::Ui,
    state: &AppState,
    tiles: &dyn TileSource,
    label_of: &impl Fn(&DeviceId) -> String,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) -> String {
    let pal = theme::palette();
    // 5. 2D Sketch Map Canvas (fills remaining central space above the rename error slot + footer)
    let rename_err_h = if mem.renaming.is_some() { 26.0 } else { 0.0 };
    let footer_h = 26.0;
    let canvas_h = (ui.available_height() - rename_err_h - footer_h - space::SM).max(220.0);
    let canvas_w = ui.available_width().max(260.0);
    let (canvas_rect, _canvas_resp) =
        ui.allocate_exact_size(Vec2::new(canvas_w, canvas_h), Sense::hover());

    // Paint calm canvas surface + architectural dot grid.
    let painter = ui.painter_at(canvas_rect);
    painter.rect(
        canvas_rect,
        CornerRadius::same(radius::TILE),
        pal.bg_panel,
        Stroke::new(1.0, pal.border),
        egui::StrokeKind::Inside,
    );
    let xform = MapTransform::fit(canvas_rect);
    paint_grid(&painter, xform);

    let layout = state.map_layout();

    // Compute live area rects (incorporating any active area move/resize drag).
    let live_areas: Vec<ResolvedAreaRect> = layout
        .areas
        .iter()
        .map(|a| {
            let rect = match &mem.drag {
                Some(ActiveDrag::MoveArea {
                    id, current_rect, ..
                })
                | Some(ActiveDrag::ResizeArea {
                    id, current_rect, ..
                }) if id == &a.id => *current_rect,
                _ => a.rect,
            };
            ResolvedAreaRect {
                id: a.id.clone(),
                rect,
                is_custom: a.is_custom,
            }
        })
        .collect();

    // The area a dragged camera would belong to if dropped now, and where it would land.
    let dragging_cam_target: Option<(&DeviceId, Option<&str>, _)> = match &mem.drag {
        Some(ActiveDrag::Camera {
            id,
            current_world,
            moved: true,
            ..
        }) => {
            let cam = layout.cameras.iter().find(|c| c.id == *id);
            let current = cam.and_then(|c| c.area_id.as_deref());
            let target = drop_area(&live_areas, *current_world, current);
            cam.map(|c| (&c.id, target, *current_world))
        }
        _ => None,
    };
    // An area lights up as the drop target only when the camera would land in it or on its wall.
    let highlighted = dragging_cam_target
        .filter(|(_, target, pos)| {
            wall::placement(&live_areas, *target, *pos) != Some(WallPlacement::Outside)
        })
        .and_then(|(_, target, _)| target);

    // Paint unassigned band guide when present.
    if let Some(band) = layout.unassigned_band {
        let band_rect = xform.rect_to_screen(band);
        painter.rect(
            band_rect,
            CornerRadius::same(radius::CONTROL),
            pal.bg_app,
            Stroke::new(1.0, pal.border),
            egui::StrokeKind::Inside,
        );
        painter.text(
            band_rect.left_top() + Vec2::new(space::MD, space::SM),
            egui::Align2::LEFT_TOP,
            i18n::t(Key::MapUnassignedBand),
            theme::font_semibold(text::CAPTION),
            pal.text_muted,
        );
    }

    // Build name/count lookups for areas.
    let area_summaries = state.area_groups();
    let area_info: HashMap<&str, (&str, usize)> = area_summaries
        .iter()
        .map(|s| (s.id.as_str(), (s.name.as_str(), s.cameras.len())))
        .collect();

    // Render areas and camera markers inside a detached child Ui bound to `canvas_rect` so
    // positioned child widgets (inline rename, Edit icon) never rewind the parent `ui` cursor.
    let mut canvas_ui = ui.new_child(egui::UiBuilder::new().max_rect(canvas_rect));

    // Render area regions (background, title bar, drag-to-move, inline rename, resize handle).
    for area in &live_areas {
        let (area_name, cam_count) = area_info.get(area.id.as_str()).copied().unwrap_or(("", 0));
        let is_drop_target = highlighted == Some(area.id.as_str());
        show_area_region(
            &mut canvas_ui,
            state,
            xform,
            area,
            area_name,
            cam_count,
            is_drop_target,
            mem,
            msgs,
        );
    }

    // Render camera markers on top of areas.
    let area_names: HashMap<&str, &str> = area_summaries
        .iter()
        .map(|s| (s.id.as_str(), s.name.as_str()))
        .collect();
    // Leaders first, so every marker pill sits on top of them.
    for cam in &layout.cameras {
        // A dragged camera leads to the area it would join if dropped now.
        let (area_id, pos) = match dragging_cam_target {
            Some((id, target, pos)) if *id == cam.id => (target, pos),
            _ => (cam.area_id.as_deref(), cam.pos),
        };
        wall::paint_leader(&painter, xform, &live_areas, area_id, pos);
    }
    for cam in &layout.cameras {
        let cam_name = label_of(&cam.id);
        let tile_state = TileState::of(tile::view_now(state, tiles, &cam.id).as_ref(), false);
        let current_area_name = cam
            .area_id
            .as_deref()
            .and_then(|aid| area_names.get(aid).copied());
        show_camera_marker(
            &mut canvas_ui,
            xform,
            &live_areas,
            &area_names,
            cam.id.clone(),
            &cam_name,
            tile_state,
            cam.pos,
            cam.area_id.as_deref(),
            current_area_name,
            mem,
            msgs,
        );
    }

    dragging_cam_target
        .map(|(_, target, pos)| wall::drop_hint(&live_areas, &area_names, target, pos))
        .unwrap_or_default()
}
