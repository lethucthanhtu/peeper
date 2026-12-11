//! A camera outside its area or on the area's wall: where its marker sits, the words for it,
//! and the dashed leader from an outdoor camera to its area's nearest wall, so the membership
//! stays visible. The geometry is `camdeck_config::map_placement`.

use std::collections::HashMap;

use camdeck_config::areas::{MapPoint, ResolvedAreaRect};
use camdeck_config::map_placement::{self, WallPlacement};
use camdeck_core::ids::DeviceId;
use eframe::egui::{Painter, Shape, Stroke};

use super::drag::ActiveDrag;
use super::transform::MapTransform;
use crate::i18n::{self, Key};
use crate::ui::theme;

/// Dash and gap of the leader line, in screen points.
const LEADER_DASH: f32 = 5.0;
const LEADER_GAP: f32 = 4.0;

/// Where a marker shows: the live drag point while this camera is dragged, else its layout point.
pub(super) fn shown_pos(drag: Option<&ActiveDrag>, cam: &DeviceId, resolved: MapPoint) -> MapPoint {
    match drag {
        Some(ActiveDrag::Camera {
            id,
            current_world,
            moved: true,
            ..
        }) if id == cam => *current_world,
        _ => resolved,
    }
}

/// Where `pos` sits against the wall of `area_id`; `None` for an unassigned camera.
pub(super) fn placement(
    live: &[ResolvedAreaRect],
    area_id: Option<&str>,
    pos: MapPoint,
) -> Option<WallPlacement> {
    let area_id = area_id?;
    let area = live.iter().find(|a| a.id == area_id)?;
    Some(map_placement::classify(area.rect, pos))
}

/// Paints the dashed leader from an outdoor camera's marker to its area's nearest wall point.
/// A camera inside its area or on its wall gets none. The dash starts at the marker centre, under
/// the marker pill, so only the part between the pill and the wall shows.
pub(super) fn paint_leader(
    painter: &Painter,
    xform: MapTransform,
    live: &[ResolvedAreaRect],
    area_id: Option<&str>,
    pos: MapPoint,
) {
    let Some(area) = area_id.and_then(|id| live.iter().find(|a| a.id == id)) else {
        return;
    };
    if map_placement::classify(area.rect, pos) != WallPlacement::Outside {
        return;
    }
    let wall = map_placement::nearest_wall_point(area.rect, pos);
    let path = [xform.world_to_screen(pos), xform.world_to_screen(wall)];
    let stroke = Stroke::new(1.5, theme::palette().border_strong);
    painter.extend(Shape::dashed_line(&path, stroke, LEADER_DASH, LEADER_GAP));
}

/// The footer hint while a camera is dragged towards `target` at `pos`.
pub(super) fn drop_hint(
    live: &[ResolvedAreaRect],
    area_names: &HashMap<&str, &str>,
    target: Option<&str>,
    pos: MapPoint,
) -> String {
    let Some(name) = target.and_then(|t| area_names.get(t).copied()) else {
        return i18n::t(Key::MapDropUnassigned).to_owned();
    };
    placement(live, target, pos)
        .and_then(|p| i18n::map::wall::drop_hint(name, p))
        .unwrap_or_else(|| i18n::map_drop_in_area(name))
}

/// The status said after a camera moved to `pos` as a member of `target`.
pub(super) fn moved_status(
    live: &[ResolvedAreaRect],
    area_names: &HashMap<&str, &str>,
    cam_name: &str,
    target: Option<&str>,
    pos: MapPoint,
) -> String {
    let name = target.and_then(|t| area_names.get(t).copied());
    name.zip(placement(live, target, pos))
        .and_then(|(n, p)| i18n::map::wall::moved(cam_name, n, p))
        .unwrap_or_else(|| i18n::map_status_moved_cam(cam_name, name))
}
