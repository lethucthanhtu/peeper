//! Where the owner put each camera on the 2D sketch, as the mount estimate reads it (ADR-0075):
//! inside its area's frame, on the frame, or outside. The placement is worked out from the
//! layout every time and never stored.

use std::collections::BTreeMap;

use camdeck_config::areas::{ResolvedAreaRect, ResolvedCameraPos};
use camdeck_config::map_placement::{self, WallPlacement};
use camdeck_sitemap::CameraKey;
use camdeck_sitemap::mount::{Sketch, SketchCue};

use crate::state::AppState;

/// The sketch placement of every camera that sits in an area. A camera in no area (the
/// unassigned band) has none.
pub fn cues(state: &AppState) -> BTreeMap<CameraKey, SketchCue> {
    let layout = state.map_layout();
    layout
        .cameras
        .iter()
        .filter_map(|cam| {
            let key = CameraKey(cam.id.as_str().to_owned());
            Some((key, cue(&layout.areas, cam)?))
        })
        .collect()
}

/// The cue of one camera against its area; `None` when it has no area on the layout.
fn cue(areas: &[ResolvedAreaRect], cam: &ResolvedCameraPos) -> Option<SketchCue> {
    let area = areas
        .iter()
        .find(|a| Some(a.id.as_str()) == cam.area_id.as_deref())?;
    let placement = match map_placement::classify(area.rect, cam.pos) {
        WallPlacement::Inside => Sketch::Inside,
        WallPlacement::OnWall => Sketch::OnWall,
        WallPlacement::Outside => Sketch::Outside,
    };
    Some(SketchCue {
        placement,
        by_owner: cam.is_custom,
    })
}

#[cfg(test)]
mod tests {
    use camdeck_config::areas::{MapPoint, MapRect};
    use camdeck_core::ids::DeviceId;

    use super::*;

    fn areas() -> Vec<ResolvedAreaRect> {
        vec![ResolvedAreaRect {
            id: "house".into(),
            rect: MapRect {
                x: 100.0,
                y: 100.0,
                w: 300.0,
                h: 200.0,
            },
            is_custom: false,
        }]
    }

    fn camera(area: Option<&str>, x: f32, y: f32, custom: bool) -> ResolvedCameraPos {
        ResolvedCameraPos {
            id: DeviceId::lan("gate"),
            area_id: area.map(str::to_owned),
            pos: MapPoint { x, y },
            is_custom: custom,
        }
    }

    #[test]
    fn a_camera_is_read_against_its_own_area() {
        let at = |x, y| cue(&areas(), &camera(Some("house"), x, y, true));
        let placement = |x, y| at(x, y).map(|c| c.placement);
        assert_eq!(placement(250.0, 200.0), Some(Sketch::Inside));
        assert_eq!(placement(100.0, 200.0), Some(Sketch::OnWall));
        assert_eq!(placement(450.0, 200.0), Some(Sketch::Outside));
    }

    #[test]
    fn the_owner_flag_follows_the_saved_position() {
        let by = |custom| cue(&areas(), &camera(Some("house"), 450.0, 200.0, custom));
        assert_eq!(by(true).map(|c| c.by_owner), Some(true));
        assert_eq!(by(false).map(|c| c.by_owner), Some(false));
    }

    #[test]
    fn a_camera_in_no_known_area_has_no_cue() {
        assert_eq!(cue(&areas(), &camera(None, 250.0, 200.0, true)), None);
        assert_eq!(
            cue(&areas(), &camera(Some("gone"), 250.0, 200.0, true)),
            None
        );
    }
}
