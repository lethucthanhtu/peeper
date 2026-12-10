//! The in-flight pointer drag of a camera marker, an area or an area resize handle.

use camdeck_config::areas::{MapPoint, MapRect};
use camdeck_core::ids::DeviceId;
use eframe::egui::Pos2;

/// Pointer travel in logical pixels before a click becomes a drag.
pub(super) const DRAG_THRESHOLD_PX: f32 = 4.0;

#[derive(Clone, Debug)]
pub(super) enum ActiveDrag {
    Camera {
        id: DeviceId,
        current_world: MapPoint,
        origin_screen: Pos2,
        moved: bool,
    },
    MoveArea {
        id: String,
        start_rect: MapRect,
        current_rect: MapRect,
        origin_screen: Pos2,
        moved: bool,
    },
    ResizeArea {
        id: String,
        start_rect: MapRect,
        current_rect: MapRect,
        origin_screen: Pos2,
        moved: bool,
    },
}
