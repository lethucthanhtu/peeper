//! Ephemeral geometry and transit chips for the 2D prediction layer (ADR-0078 S2).

use camdeck_geo::ConfidenceLabel;
use camdeck_sitemap::pose::{CameraPose, PoseState};
use camdeck_sitemap::story::{StoryId, StoryState, rounded_window};
use camdeck_sitemap::{CameraKey, Likelihood, Node, PairState, Story, View, ViewKey, ZoneId};
use std::collections::HashSet;

const MAX_CHIPS: usize = 3;

use super::Hub;
use crate::state::AppState;

type PredictionCamera<'a> = (
    &'a CameraKey,
    &'a camdeck_sitemap::Tracker,
    Option<View>,
    Option<[f32; 2]>,
    bool,
);

/// Whether the prediction layer is visible, or which setting currently hides it.
pub enum PredictionState {
    /// The map's prediction switch is off; tracking and learning continue.
    Off,
    /// Story tracking is disabled in Settings, independent of the map switch.
    TrackingOff,
    /// Live prediction output. Geometry exists only in RAM.
    On(Prediction),
}

/// Geometry and transit predictions for one map frame.
pub struct Prediction {
    /// Live people with a usable within-view path.
    pub paths: Vec<TrackPath>,
    /// Stories, including states that intentionally have no arrival window.
    pub stories: Vec<StoryPrediction>,
}

/// A live person's current ground point and four predicted ground points, in site metres.
pub struct TrackPath {
    /// Canonical camera.
    pub camera: CameraKey,
    /// Camera view that produced this path.
    pub view: View,
    /// Current point in site metres.
    pub start: [f32; 2],
    /// The 0.5, 1, 1.5 and 2 second points in site metres.
    pub points: [[f32; 2]; 4],
}

/// A story and its ordered, capped chips.
#[derive(Clone, Debug, PartialEq)]
pub struct StoryPrediction {
    /// Story identity, held in memory only.
    pub id: StoryId,
    /// State that explains whether a window still applies.
    pub state: StoryState,
    /// Up to three chips, in the story filter's order.
    pub chips: Vec<Chip>,
}

/// A target shown for one story.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A learned entry zone on a camera.
    Camera { camera: CameraKey, view: View },
    /// One of the learned blind spots.
    BlindSpot(u32),
    /// A person may have left the site.
    LeftSite,
    /// A person may have gone indoors.
    Indoors,
    /// A person may be standing still.
    StandingStill,
}

/// Pair learning or the rounded transit estimate attached to a chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Assessment {
    /// The ordered zone pair has not yet reached its own learning count.
    Learning { k: u32, n: u32 },
    /// Rounded share of exits and the pair's whole-second arrival window.
    Ready { percent: u32, window_s: (u32, u32) },
    /// This state no longer has a valid arrival window.
    NoWindow,
}

/// One ranked story chip. A chord is present only when both endpoint cameras are placed.
#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    /// Where the filter places the person.
    pub target: Target,
    /// The story filter's existing likelihood band; learning pairs have no band yet.
    pub band: Option<Likelihood>,
    /// Learning or the pair's rounded estimate.
    pub assessment: Assessment,
    /// Straight exit-to-entry geometry, in site metres.
    pub chord: Option<Chord>,
    /// Whether an unplaced camera means the chip belongs in the tray.
    pub tray: bool,
}

/// Straight chord between an exit and entry point in site metres.
#[derive(Clone, PartialEq)]
pub struct Chord {
    /// Exit point in site metres.
    pub from: [f32; 2],
    /// Entry point in site metres.
    pub to: [f32; 2],
    /// A learning chord must be drawn as uncertain, not as a ready route.
    pub learning: bool,
}

impl Hub {
    /// Build the prediction view-model. `placed` is the caller's existing map placement rule.
    pub fn prediction(
        &self,
        state: &AppState,
        placed: impl for<'a, 'b> Fn(&'a CameraKey, &'b CameraPose) -> bool,
    ) -> PredictionState {
        build(self, state, placed)
    }
}

fn build(
    hub: &Hub,
    state: &AppState,
    placed: impl Fn(&CameraKey, &CameraPose) -> bool,
) -> PredictionState {
    if !state.settings.map.prediction {
        return PredictionState::Off;
    }
    if !state.settings.detection.story_tracking {
        return PredictionState::TrackingOff;
    }

    let cameras: Vec<_> = hub.prediction_cameras(state).collect();
    let paths = cameras
        .iter()
        .flat_map(|(key, tracker, view, image_px, degraded)| {
            track_paths(
                key,
                tracker,
                *view,
                *image_px,
                *degraded,
                &state.sitemap.poses,
                &placed,
            )
        })
        .collect();
    let stories = hub
        .stories()
        .iter()
        .map(|story| story_prediction(story, hub, &cameras, &state.sitemap.poses, &placed))
        .collect();
    PredictionState::On(Prediction { paths, stories })
}

fn track_paths(
    key: &CameraKey,
    tracker: &camdeck_sitemap::Tracker,
    view: Option<View>,
    image_px: Option<[f32; 2]>,
    degraded: bool,
    poses: &std::collections::BTreeMap<ViewKey, PoseState>,
    placed: &impl Fn(&CameraKey, &CameraPose) -> bool,
) -> Vec<TrackPath> {
    if degraded {
        return Vec::new();
    }
    let (Some(view), Some(image_px)) = (view, image_px) else {
        return Vec::new();
    };
    let view_key = ViewKey {
        camera: key.clone(),
        view,
    };
    let Some(PoseState::Known {
        view: pose_view,
        pose,
    }) = poses.get(&view_key)
    else {
        return Vec::new();
    };
    if *pose_view != view
        || pose.yaw_deg.label() == ConfidenceLabel::Low
        || !pose.yaw_deg.value.is_finite()
        || !pose.xy.value.iter().all(|v| v.is_finite())
        || !placed(key, pose)
    {
        return Vec::new();
    }

    tracker
        .ids()
        .filter(|id| tracker.class(*id) == Some(camdeck_sitemap::Class::Person))
        .filter_map(|id| {
            let motion = tracker.motion(id)?;
            let points =
                camdeck_sitemap::predict::predicted_path(poses.get(&view_key)?, image_px, &motion)?;
            let start = camdeck_sitemap::predict::ground_point(
                poses.get(&view_key)?,
                image_px,
                motion.foot,
            )?;
            Some(TrackPath {
                camera: key.clone(),
                view,
                start: site_point(start, pose),
                points: points.map(|point| site_point(point, pose)),
            })
        })
        .collect()
}

fn story_prediction(
    story: &Story,
    hub: &Hub,
    cameras: &[PredictionCamera<'_>],
    poses: &std::collections::BTreeMap<ViewKey, PoseState>,
    placed: &impl Fn(&CameraKey, &CameraPose) -> bool,
) -> StoryPrediction {
    let exit = hub.engine().exit_zone(story.id);
    let mut chips: Vec<_> = story
        .top
        .iter()
        .take(MAX_CHIPS)
        .filter_map(|(node, band)| {
            let target = target(*node, hub)?;
            let assessment = assessment(story, *node, exit, hub);
            let (chord, tray) = match *node {
                Node::Zone(entry) => {
                    let pair =
                        exit.and_then(|exit| zone_chord(exit, entry, hub, cameras, poses, placed));
                    let tray = exit
                        .is_none_or(|exit| !zone_cameras_placed(exit, entry, hub, poses, placed));
                    (pair, tray)
                }
                _ => (None, false),
            };
            Some(Chip {
                target,
                band: Some(*band),
                assessment,
                chord,
                tray,
            })
        })
        .collect();
    let top_zones: HashSet<_> = story
        .top
        .iter()
        .filter_map(|(node, _)| match node {
            Node::Zone(zone) => Some(*zone),
            _ => None,
        })
        .collect();
    if matches!(
        story.state,
        StoryState::Learning { .. } | StoryState::Expected { .. } | StoryState::Overdue
    ) {
        let learning: Vec<_> = exit
            .into_iter()
            .flat_map(|exit| hub.engine().transit().routes_from(exit))
            .filter_map(|(zone, state)| match state {
                PairState::Learning { k, n } if !top_zones.contains(&zone) => Some((zone, k, n)),
                _ => None,
            })
            .collect();
        for (entry, k, n) in select_learning_routes(chips.len(), learning) {
            let (chord, tray) = if let Some(exit) = exit {
                let chord =
                    zone_chord(exit, entry, hub, cameras, poses, placed).map(|mut chord| {
                        chord.learning = true;
                        chord
                    });
                let tray = !zone_cameras_placed(exit, entry, hub, poses, placed);
                (chord, tray)
            } else {
                (None, true)
            };
            if let Some(target) = target(Node::Zone(entry), hub) {
                chips.push(Chip {
                    target,
                    band: None,
                    assessment: Assessment::Learning { k, n },
                    chord,
                    tray,
                });
            }
        }
    }
    StoryPrediction {
        id: story.id,
        state: story.state,
        chips,
    }
}

fn select_learning_routes(
    chip_count: usize,
    mut routes: Vec<(ZoneId, u32, u32)>,
) -> Vec<(ZoneId, u32, u32)> {
    routes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    routes
        .into_iter()
        .take(MAX_CHIPS.saturating_sub(chip_count))
        .collect()
}

fn target(node: Node, hub: &Hub) -> Option<Target> {
    match node {
        Node::Zone(zone) => {
            let view = hub.engine().zones().view_of(zone)?;
            Some(Target::Camera {
                camera: view.camera.clone(),
                view: view.view,
            })
        }
        Node::BlindSpot(spot) => Some(Target::BlindSpot(spot)),
        Node::LeftSite => Some(Target::LeftSite),
        Node::Indoors => Some(Target::Indoors),
        Node::StandingStill => Some(Target::StandingStill),
    }
}

fn assessment(story: &Story, node: Node, exit: Option<ZoneId>, hub: &Hub) -> Assessment {
    let Some(exit) = exit else {
        return Assessment::NoWindow;
    };
    let Node::Zone(zone) = node else {
        return Assessment::NoWindow;
    };
    assessment_from_pair(story.state, Some(hub.engine().transit().state(exit, zone)))
}

fn assessment_from_pair(story_state: StoryState, pair: Option<PairState>) -> Assessment {
    if !matches!(
        story_state,
        StoryState::Learning { .. } | StoryState::Expected { .. } | StoryState::Overdue
    ) {
        return Assessment::NoWindow;
    }
    match pair {
        Some(PairState::Learning { k, n }) => Assessment::Learning { k, n },
        Some(PairState::Ready {
            window_s, share, ..
        }) if matches!(story_state, StoryState::Expected { .. }) => Assessment::Ready {
            percent: (share * 100.0).round() as u32,
            window_s: rounded_window(window_s),
        },
        _ => match story_state {
            StoryState::Learning { k, n } => Assessment::Learning { k, n },
            _ => Assessment::NoWindow,
        },
    }
}

fn zone_chord(
    exit: ZoneId,
    entry: ZoneId,
    hub: &Hub,
    cameras: &[PredictionCamera<'_>],
    poses: &std::collections::BTreeMap<ViewKey, PoseState>,
    placed: &impl Fn(&CameraKey, &CameraPose) -> bool,
) -> Option<Chord> {
    let zones = hub.engine().zones();
    let exit_view = zones.view_of(exit)?;
    let entry_view = zones.view_of(entry)?;
    let exit_pose = known_pose(exit_view, poses)?;
    let entry_pose = known_pose(entry_view, poses)?;
    if !placed(&exit_view.camera, exit_pose) || !placed(&entry_view.camera, entry_pose) {
        return None;
    }
    let exit_px = image_px(&exit_view.camera, cameras)?;
    let entry_px = image_px(&entry_view.camera, cameras)?;
    let exit_point = zones
        .zones(exit_view)
        .iter()
        .find(|zone| zone.id == exit)?
        .centre;
    let entry_point = zones
        .zones(entry_view)
        .iter()
        .find(|zone| zone.id == entry)?
        .centre;
    let exit_ground =
        camdeck_sitemap::predict::ground_point(pose_state(exit_view, poses)?, exit_px, exit_point)?;
    let entry_ground = camdeck_sitemap::predict::ground_point(
        pose_state(entry_view, poses)?,
        entry_px,
        entry_point,
    )?;
    Some(Chord {
        from: site_point(exit_ground, exit_pose),
        to: site_point(entry_ground, entry_pose),
        learning: false,
    })
}

fn zone_cameras_placed(
    exit: ZoneId,
    entry: ZoneId,
    hub: &Hub,
    poses: &std::collections::BTreeMap<ViewKey, PoseState>,
    placed: &impl Fn(&CameraKey, &CameraPose) -> bool,
) -> bool {
    let zones = hub.engine().zones();
    let Some(exit_view) = zones.view_of(exit) else {
        return false;
    };
    let Some(entry_view) = zones.view_of(entry) else {
        return false;
    };
    pose_for_view(exit_view, poses).is_some_and(|pose| placed(&exit_view.camera, pose))
        && pose_for_view(entry_view, poses).is_some_and(|pose| placed(&entry_view.camera, pose))
}

fn pose_state<'a>(
    view: &ViewKey,
    poses: &'a std::collections::BTreeMap<ViewKey, PoseState>,
) -> Option<&'a PoseState> {
    poses.get(view)
}

fn known_pose<'a>(
    view: &ViewKey,
    poses: &'a std::collections::BTreeMap<ViewKey, PoseState>,
) -> Option<&'a CameraPose> {
    let pose = pose_for_view(view, poses)?;
    (pose.yaw_deg.label() != ConfidenceLabel::Low
        && pose.yaw_deg.value.is_finite()
        && pose.xy.value.iter().all(|v| v.is_finite()))
    .then_some(pose)
}

fn pose_for_view<'a>(
    view: &ViewKey,
    poses: &'a std::collections::BTreeMap<ViewKey, PoseState>,
) -> Option<&'a CameraPose> {
    match poses.get(view)? {
        PoseState::Known {
            view: pose_view,
            pose,
        } if *pose_view == view.view => Some(pose),
        _ => None,
    }
}

fn image_px(camera: &CameraKey, cameras: &[PredictionCamera<'_>]) -> Option<[f32; 2]> {
    cameras
        .iter()
        .find(|(key, ..)| *key == camera)
        .and_then(|(_, _, _, image_px, degraded)| (!degraded).then_some(*image_px).flatten())
}

fn site_point(point: [f32; 2], pose: &CameraPose) -> [f32; 2] {
    let rotated = camdeck_geo::solve::rotate(
        [f64::from(point[0]), f64::from(point[1])],
        f64::from(pose.yaw_deg.value.to_radians()),
    );
    [
        pose.xy.value[0] + rotated[0] as f32,
        pose.xy.value[1] + rotated[1] as f32,
    ]
}

impl std::fmt::Debug for PredictionState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Off => f.write_str("PredictionState::Off"),
            Self::TrackingOff => f.write_str("PredictionState::TrackingOff"),
            Self::On(model) => f
                .debug_struct("PredictionState::On")
                .field("paths", &model.paths.len())
                .field("stories", &model.stories.len())
                .finish(),
        }
    }
}

impl std::fmt::Debug for Prediction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Prediction")
            .field("paths", &self.paths.len())
            .field("stories", &self.stories.len())
            .finish()
    }
}

impl std::fmt::Debug for TrackPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrackPath")
            .field("points", &self.points.len().saturating_add(1))
            .finish()
    }
}

impl std::fmt::Debug for Chord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Chord")
            .field("points", &2)
            .field("learning", &self.learning)
            .finish()
    }
}

#[cfg(test)]
#[path = "predict_path_tests.rs"]
mod path_tests;

#[cfg(test)]
mod tests {
    use camdeck_sitemap::Class;

    use super::*;
    #[test]
    fn a_ready_and_learning_pair_for_one_camera_keep_their_own_state() {
        let state = StoryState::Expected { window_s: (12, 25) };
        let ready = assessment_from_pair(
            state,
            Some(PairState::Ready {
                window_s: (12.1, 24.2),
                overdue_after_s: 30.0,
                share: 0.805,
            }),
        );
        let learning = assessment_from_pair(state, Some(PairState::Learning { k: 19, n: 20 }));
        assert_eq!(
            ready,
            Assessment::Ready {
                percent: 81,
                window_s: (12, 25),
            }
        );
        assert_eq!(learning, Assessment::Learning { k: 19, n: 20 });
    }

    #[test]
    fn sink_chips_do_not_borrow_a_camera_pairs_estimate() {
        let story = Story {
            id: StoryId::new(4),
            class: Class::Person,
            linked: false,
            from: CameraKey("gate".into()),
            toward: Some(CameraKey("yard".into())),
            state: StoryState::Expected { window_s: (8, 15) },
            top: vec![(Node::LeftSite, Likelihood::Likely)],
        };
        assert_eq!(
            assessment(&story, Node::LeftSite, Some(ZoneId(1)), &Hub::default()),
            Assessment::NoWindow
        );
    }

    #[test]
    fn chips_keep_story_order_and_never_exceed_three() {
        let story = Story {
            id: StoryId::new(4),
            class: Class::Person,
            linked: false,
            from: CameraKey("gate".into()),
            toward: None,
            state: StoryState::Expected { window_s: (8, 15) },
            top: vec![
                (Node::LeftSite, Likelihood::Likely),
                (Node::Indoors, Likelihood::Possible),
                (Node::StandingStill, Likelihood::Possible),
                (Node::BlindSpot(7), Likelihood::Possible),
            ],
        };
        let hub = Hub::default();
        let chips = story_prediction(
            &story,
            &hub,
            &[],
            &std::collections::BTreeMap::new(),
            &|_, _| true,
        )
        .chips;
        assert_eq!(chips.len(), 3);
        assert_eq!(
            chips
                .iter()
                .map(|chip| chip.target.clone())
                .collect::<Vec<_>>(),
            [Target::LeftSite, Target::Indoors, Target::StandingStill]
        );
        assert!(chips.iter().all(|chip| chip.band.is_some()));
    }

    #[test]
    fn learning_candidates_sort_by_count_then_zone_and_fill_only_open_slots() {
        let routes = vec![(ZoneId(4), 7, 20), (ZoneId(2), 7, 20), (ZoneId(3), 9, 20)];
        assert_eq!(
            select_learning_routes(1, routes.clone()),
            [(ZoneId(3), 9, 20), (ZoneId(2), 7, 20)]
        );
        assert!(select_learning_routes(3, routes).is_empty());
    }

    #[test]
    fn a_story_without_a_valid_arrival_window_does_not_retain_one() {
        for state in [
            StoryState::Overdue,
            StoryState::Arrived,
            StoryState::Paused,
            StoryState::Ended,
        ] {
            assert_eq!(
                assessment_from_pair(
                    state,
                    Some(PairState::Ready {
                        window_s: (8.1, 15.2),
                        overdue_after_s: 20.0,
                        share: 0.9,
                    })
                ),
                Assessment::NoWindow,
                "{state:?}"
            );
        }
    }

    #[test]
    fn path_and_chord_debug_output_never_contains_coordinates() {
        let path = TrackPath {
            camera: CameraKey("gate".into()),
            view: View::Home,
            start: [9876.5, -9876.5],
            points: [[9876.5, -9876.5]; 4],
        };
        let chord = Chord {
            from: [9876.5, -9876.5],
            to: [12345.75, -12345.75],
            learning: false,
        };
        let debug = format!("{path:?} {chord:?}");
        for coordinate in ["9876.5", "12345.75"] {
            assert!(!debug.contains(coordinate), "{debug}");
        }
        assert!(debug.contains("points: 5"));
        assert!(debug.contains("points: 2"));
    }

    #[test]
    fn prediction_off_and_tracking_off_are_distinct_states() {
        let dir = crate::test_home::data_dir();
        let mut state = AppState::new(
            &dir,
            &camdeck_config::model::Config::default(),
            camdeck_config::model::Layout::default(),
        );
        let hub = Hub::default();
        state.settings.map.prediction = false;
        assert!(matches!(
            hub.prediction(&state, |_, _| true),
            PredictionState::Off
        ));

        state.settings.map.prediction = true;
        state.settings.detection.story_tracking = false;
        assert!(matches!(
            hub.prediction(&state, |_, _| true),
            PredictionState::TrackingOff
        ));
    }
}
