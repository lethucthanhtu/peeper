//! Where the owner put each camera on the 2D sketch, as the mount estimate reads it (ADR-0075):
//! inside its area's frame, on the frame, or outside. The placement is worked out from the
//! layout every time and never stored.

use std::collections::BTreeMap;

use camdeck_config::areas::{Area, MapPoint, ResolvedAreaRect, ResolvedCameraPos};
use camdeck_config::map_placement::{self, WallPlacement};
use camdeck_core::ids::DeviceId;
use camdeck_sitemap::CameraKey;
use camdeck_sitemap::mount::{Sketch, SketchCue};

use crate::state::AppState;

/// The sketch placements, kept while what the layout is worked out from stays the same. The
/// layout is a walk over every area and camera with several allocations, so an idle frame must
/// not redo it: [`Sketches::of`] compares the few inputs in place and works the layout out only
/// when one differs.
#[derive(Debug, Default)]
pub struct Sketches {
    inputs: Option<Inputs>,
    cues: BTreeMap<CameraKey, SketchCue>,
    /// How many times the layout was worked out (tests only).
    #[cfg(test)]
    pub(super) runs: u32,
}

/// Everything `AppState::map_layout` reads: the saved areas, the saved camera spots, and the
/// cameras with the serial that links twins into one.
#[derive(Debug, PartialEq)]
struct Inputs {
    areas: Vec<Area>,
    spots: BTreeMap<String, MapPoint>,
    cameras: Vec<(DeviceId, Option<String>)>,
}

impl Inputs {
    fn of(state: &AppState) -> Self {
        Self {
            areas: state.settings.areas.clone(),
            spots: state.settings.map_cameras.clone(),
            cameras: state
                .cameras
                .iter()
                .map(|c| (c.id.clone(), serial(state, &c.id).map(str::to_owned)))
                .collect(),
        }
    }

    /// Whether `state` still has these inputs; no allocation.
    fn is_current(&self, state: &AppState) -> bool {
        self.areas == state.settings.areas
            && self.spots == state.settings.map_cameras
            && self.cameras.len() == state.cameras.len()
            && self
                .cameras
                .iter()
                .zip(&state.cameras)
                .all(|((id, was), c)| *id == c.id && was.as_deref() == serial(state, &c.id))
    }
}

fn serial<'a>(state: &'a AppState, id: &DeviceId) -> Option<&'a str> {
    state.names.get(id)?.serial.as_deref()
}

impl Sketches {
    /// The sketch placement of every camera, worked out again only when the layout's inputs
    /// changed since the last call.
    pub fn of(&mut self, state: &AppState) -> &BTreeMap<CameraKey, SketchCue> {
        if !self.inputs.as_ref().is_some_and(|i| i.is_current(state)) {
            self.inputs = Some(Inputs::of(state));
            self.cues = cues(state);
            #[cfg(test)]
            {
                self.runs += 1;
            }
        }
        &self.cues
    }
}

/// The sketch placement of every camera that sits in an area. A camera in no area (the
/// unassigned band) has none.
fn cues(state: &AppState) -> BTreeMap<CameraKey, SketchCue> {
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
    use crate::ui::sitemap_view::tests::iso::spatial_map;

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

    #[test]
    fn an_idle_frame_does_not_work_the_layout_out_again() {
        let state = spatial_map();
        let mut sketches = Sketches::default();
        let first = sketches.of(&state).clone();
        for _ in 0..5 {
            assert_eq!(sketches.of(&state), &first);
        }
        assert_eq!(sketches.runs, 1, "five more frames reuse the first answer");
    }

    #[test]
    fn a_moved_marker_or_a_new_camera_works_the_layout_out_again() {
        let mut state = spatial_map();
        let mut sketches = Sketches::default();
        sketches.of(&state);
        state
            .settings
            .map_cameras
            .insert("cam-0".into(), MapPoint { x: 10.0, y: 10.0 });
        sketches.of(&state);
        assert_eq!(sketches.runs, 2, "a saved marker position");
        let Some(first) = state.cameras.first().cloned() else {
            panic!("the fixture has cameras");
        };
        let mut other = first;
        other.id = DeviceId::lan("another");
        state.cameras.push(other);
        sketches.of(&state);
        assert_eq!(sketches.runs, 3, "a camera added");
        sketches.of(&state);
        assert_eq!(sketches.runs, 3);
    }

    #[test]
    fn a_changed_area_works_the_layout_out_again() {
        let mut state = spatial_map();
        let mut sketches = Sketches::default();
        sketches.of(&state);
        state.settings.areas.push(Area {
            id: "yard".into(),
            name: "Yard".into(),
            cameras: Vec::new(),
            map_rect: None,
        });
        sketches.of(&state);
        assert_eq!(sketches.runs, 2, "an area added");
    }

    #[test]
    fn a_changed_serial_works_the_layout_out_again() {
        let mut state = spatial_map();
        let mut sketches = Sketches::default();
        sketches.of(&state);
        let Some(id) = state.cameras.first().map(|c| c.id.clone()) else {
            panic!("the fixture has cameras");
        };
        let serial = |s: &str| crate::names::VendorInfo {
            serial: Some(s.into()),
            ..Default::default()
        };
        state.names.insert(id.clone(), serial("TESTSERIAL1"));
        sketches.of(&state);
        assert_eq!(sketches.runs, 2, "a serial learned");
        state.names.insert(id, serial("TESTSERIAL2"));
        sketches.of(&state);
        assert_eq!(sketches.runs, 3, "a serial changed");
    }
}
