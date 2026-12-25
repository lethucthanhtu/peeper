//! Ephemeral geometry and transit chips for the 2D prediction layer (ADR-0078 S2).

use camdeck_sitemap::pose::{CameraPose, PoseState};
use camdeck_sitemap::story::{StoryId, StoryState, band_for_share, rounded_window};
use camdeck_sitemap::{CameraKey, Likelihood, Node, PairState, Story, View, ViewKey, ZoneId};
use std::collections::HashSet;
use std::time::Instant;

const MAX_CHIPS: usize = 3;
const CHORD_START_HALF_WIDTH_M: f32 = 0.5;
const CHORD_END_PER_LENGTH: f32 = 0.15;
const CHORD_MAX_HALF_WIDTH_M: f32 = 5.0;

type ZoneGroup = (usize, CameraKey, View, f32, f32, ZoneId, Option<(u32, u32)>);

struct GeometryContext<'a, F> {
    cameras: &'a [PredictionCamera<'a>],
    poses: &'a std::collections::BTreeMap<ViewKey, PoseState>,
    placed: &'a F,
    state: StoryState,
    elapsed_s: f32,
}

use super::Hub;
use super::hub::PredictionCamera;
use crate::state::AppState;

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
    /// Camera the person left, for blind-spot wording.
    pub from: CameraKey,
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
    BlindSpot { id: u32, near: CameraKey },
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
    /// The one place or geometry A3 draws for this chip.
    pub geometry: Geometry,
}

/// How a destination chip is located on the map.
#[derive(Clone, Debug, PartialEq)]
pub enum Geometry {
    /// Straight exit-to-entry geometry, in site metres.
    Chord(Chord),
    /// The destination camera is not placed, so show its chip in the tray.
    Tray { camera: CameraKey },
    /// The destination is placed but a specific camera cannot supply geometry.
    AtDestination {
        camera: CameraKey,
        reason: GeometryReason,
    },
    /// Sinks and blind spots have no camera-to-camera geometry.
    None,
}

/// Why a placed destination has no chord yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeometryReason {
    /// The exit camera is not placed.
    ExitUnplaced,
    /// The exit or destination pose is not trusted.
    PoseUntrusted,
    /// A live picture size or matching view is not available.
    NoPicture,
    /// The zone projects beyond the trustworthy ground range.
    ZoneOutOfRange,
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
    /// Start and end half-widths for Ready chords; Learning chords intentionally have none.
    pub widths_m: Option<(f32, f32)>,
}

impl Hub {
    /// Build the prediction view-model once per map frame. `placed` is the map placement rule.
    pub fn prediction(
        &self,
        state: &AppState,
        now: Instant,
        placed: impl for<'a, 'b> Fn(&'a CameraKey, &'b CameraPose) -> bool,
    ) -> PredictionState {
        build(self, state, now, placed)
    }
}

fn build(
    hub: &Hub,
    state: &AppState,
    now: Instant,
    placed: impl Fn(&CameraKey, &CameraPose) -> bool,
) -> PredictionState {
    if !state.settings.detection.story_tracking {
        return PredictionState::TrackingOff;
    }
    if !state.settings.map.prediction {
        return PredictionState::Off;
    }

    let cameras: Vec<_> = hub.prediction_cameras(state, now).collect();
    let paths = cameras
        .iter()
        .flat_map(|camera| track_paths(camera, &state.sitemap.poses, &placed))
        .collect();
    let stories = hub
        .stories()
        .iter()
        .map(|story| story_prediction(story, hub, &cameras, &state.sitemap.poses, &placed))
        .collect();
    PredictionState::On(Prediction { paths, stories })
}

fn track_paths(
    camera: &PredictionCamera<'_>,
    poses: &std::collections::BTreeMap<ViewKey, PoseState>,
    placed: &impl Fn(&CameraKey, &CameraPose) -> bool,
) -> Vec<TrackPath> {
    if camera.degraded {
        return Vec::new();
    }
    let (Some(view), Some(image_px)) = (camera.view, camera.image_px) else {
        return Vec::new();
    };
    let view_key = ViewKey {
        camera: camera.key.clone(),
        view,
    };
    let Some(pose_state) = poses.get(&view_key) else {
        return Vec::new();
    };
    let PoseState::Known {
        view: pose_view,
        pose,
    } = pose_state
    else {
        return Vec::new();
    };
    if *pose_view != view
        || !camdeck_sitemap::predict::trusted_angle(pose.yaw_deg)
        || !trusted_site_point(pose)
        || !placed(camera.key, pose)
    {
        return Vec::new();
    }

    let Some(pinhole) = camdeck_sitemap::predict::camera_for_prediction(pose_state, image_px)
    else {
        return Vec::new();
    };
    camera
        .tracker
        .ids()
        .filter(|id| camera.tracker.class(*id) == Some(camdeck_sitemap::Class::Person))
        .filter_map(|id| {
            let motion = camera.tracker.motion(id)?;
            let points = camdeck_sitemap::predict::ground_path(&pinhole, image_px, &motion)?;
            let start = camdeck_sitemap::predict::ground_point(pose_state, image_px, motion.foot)?;
            Some(TrackPath {
                camera: camera.key.clone(),
                view,
                start: site_point(start, pose)?,
                points: [
                    site_point(points[0], pose)?,
                    site_point(points[1], pose)?,
                    site_point(points[2], pose)?,
                    site_point(points[3], pose)?,
                ],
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
    if matches!(
        story.state,
        StoryState::Arrived | StoryState::Paused | StoryState::Ended
    ) {
        return StoryPrediction {
            from: story.from.clone(),
            id: story.id,
            state: story.state,
            chips: Vec::new(),
        };
    }
    let mut zones: Vec<ZoneGroup> = Vec::new();
    let mut resolved = Vec::new();
    for (order, top) in story.top.iter().enumerate() {
        let Some(target) = target(top.node, &story.from, hub) else {
            continue;
        };
        if let (Node::Zone(zone), Target::Camera { camera, view }) = (top.node, &target) {
            let window = exit
                .map(|exit| hub.engine().transit().state(exit, zone))
                .and_then(|pair| match pair {
                    PairState::Ready { window_s, .. } => Some(rounded_window(window_s)),
                    _ => None,
                })
                .unwrap_or((0, 0));
            if let Some(group) = zones
                .iter_mut()
                .find(|(_, key, dest_view, ..)| key == camera && dest_view == view)
            {
                group.3 += top.share;
                if top.share > group.4 {
                    group.4 = top.share;
                    group.5 = zone;
                }
                if window != (0, 0) {
                    group.6 = Some(group.6.map_or(window, |current| {
                        (current.0.min(window.0), current.1.max(window.1))
                    }));
                }
            } else {
                zones.push((
                    order,
                    camera.clone(),
                    *view,
                    top.share,
                    top.share,
                    zone,
                    (window != (0, 0)).then_some(window),
                ));
            }
        } else {
            resolved.push((order, top.node, top.share, top.band, target, None));
        }
    }
    for (order, camera, view, share, _, zone, window) in zones {
        let Some(band) = band_for_share(share) else {
            continue;
        };
        resolved.push((
            order,
            Node::Zone(zone),
            share,
            band,
            Target::Camera { camera, view },
            window,
        ));
    }
    resolved.sort_by_key(|candidate| candidate.0);
    let mut chips = Vec::new();
    for (_, node, share, band, target, merged_window) in resolved.into_iter().take(MAX_CHIPS) {
        let geometry = match node {
            Node::Zone(entry)
                if matches!(
                    story.state,
                    StoryState::Expected { .. } | StoryState::Learning { .. }
                ) =>
            {
                if story.state == StoryState::Overdue {
                    Geometry::None
                } else if let Some(exit) = exit {
                    zone_geometry(
                        exit,
                        entry,
                        hub,
                        &GeometryContext {
                            cameras,
                            poses,
                            placed,
                            state: story.state,
                            elapsed_s: story.elapsed_s,
                        },
                        false,
                    )
                } else {
                    Geometry::AtDestination {
                        camera: destination_camera(entry, hub)
                            .unwrap_or_else(|| story.from.clone()),
                        reason: GeometryReason::ExitUnplaced,
                    }
                }
            }
            _ => Geometry::None,
        };
        chips.push(Chip {
            target,
            band: Some(band),
            assessment: if story.state == StoryState::Overdue {
                Assessment::NoWindow
            } else {
                merged_window.map_or_else(
                    || assessment(story, node, exit, hub, share),
                    |window_s| Assessment::Ready {
                        percent: (share * 100.0).round() as u32,
                        window_s,
                    },
                )
            },
            geometry,
        });
    }
    if chips.len() < MAX_CHIPS
        && matches!(
            story.state,
            StoryState::Learning { .. } | StoryState::Expected { .. }
        )
    {
        let existing = chips
            .iter()
            .filter_map(|chip| match &chip.target {
                Target::Camera { camera, view } => Some((camera.clone(), *view)),
                _ => None,
            })
            .collect();
        let learning = exit
            .into_iter()
            .flat_map(|exit| hub.engine().transit().routes_from(exit).into_iter())
            .filter_map(|(zone, state)| match state {
                PairState::Learning { k, n } => Some((zone, k, n)),
                _ => None,
            })
            .collect();
        for (entry, k, n) in select_learning_routes(chips.len(), learning, &existing, hub) {
            let Some(target) = target(Node::Zone(entry), &story.from, hub) else {
                continue;
            };
            let geometry = exit.map_or(Geometry::None, |exit| {
                zone_geometry(
                    exit,
                    entry,
                    hub,
                    &GeometryContext {
                        cameras,
                        poses,
                        placed,
                        state: story.state,
                        elapsed_s: story.elapsed_s,
                    },
                    true,
                )
            });
            chips.push(Chip {
                target,
                band: None,
                assessment: Assessment::Learning { k, n },
                geometry,
            });
        }
    }
    StoryPrediction {
        from: story.from.clone(),
        id: story.id,
        state: story.state,
        chips,
    }
}

fn select_learning_routes(
    chip_count: usize,
    mut routes: Vec<(ZoneId, u32, u32)>,
    occupied: &HashSet<(CameraKey, View)>,
    hub: &Hub,
) -> Vec<(ZoneId, u32, u32)> {
    routes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    routes
        .into_iter()
        .filter(|(zone, ..)| {
            hub.engine()
                .zones()
                .view_of(*zone)
                .is_some_and(|view| !occupied.contains(&(view.camera.clone(), view.view)))
        })
        .take(MAX_CHIPS.saturating_sub(chip_count))
        .collect()
}

fn target(node: Node, from: &CameraKey, hub: &Hub) -> Option<Target> {
    match node {
        Node::Zone(zone) => {
            let view = hub.engine().zones().view_of(zone)?;
            Some(Target::Camera {
                camera: view.camera.clone(),
                view: view.view,
            })
        }
        Node::BlindSpot(id) => Some(Target::BlindSpot {
            id,
            near: from.clone(),
        }),
        Node::LeftSite => Some(Target::LeftSite),
        Node::Indoors => Some(Target::Indoors),
        Node::StandingStill => Some(Target::StandingStill),
    }
}

fn assessment(
    story: &Story,
    node: Node,
    exit: Option<ZoneId>,
    hub: &Hub,
    share: f32,
) -> Assessment {
    let Some(exit) = exit else {
        return Assessment::NoWindow;
    };
    let Node::Zone(zone) = node else {
        return Assessment::NoWindow;
    };
    match (story.state, hub.engine().transit().state(exit, zone)) {
        (StoryState::Expected { .. }, PairState::Ready { window_s, .. }) => Assessment::Ready {
            percent: (share * 100.0).round() as u32,
            window_s: rounded_window(window_s),
        },
        (StoryState::Learning { .. }, PairState::Learning { k, n }) => {
            Assessment::Learning { k, n }
        }
        _ => Assessment::NoWindow,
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
        from: site_point(exit_ground, exit_pose)?,
        to: site_point(entry_ground, entry_pose)?,
        learning: false,
        widths_m: None,
    })
}

fn zone_geometry<F: Fn(&CameraKey, &CameraPose) -> bool>(
    exit: ZoneId,
    entry: ZoneId,
    hub: &Hub,
    context: &GeometryContext<'_, F>,
    learning: bool,
) -> Geometry {
    let zones = hub.engine().zones();
    let Some(entry_view) = zones.view_of(entry) else {
        return Geometry::None;
    };
    let destination = entry_view.camera.clone();
    let Some(entry_pose) = pose_for_view(entry_view, context.poses) else {
        return Geometry::AtDestination {
            camera: destination,
            reason: GeometryReason::PoseUntrusted,
        };
    };
    if !(context.placed)(&entry_view.camera, entry_pose) {
        return Geometry::Tray {
            camera: destination,
        };
    }
    let Some(exit_view) = zones.view_of(exit) else {
        return Geometry::AtDestination {
            camera: destination,
            reason: GeometryReason::ExitUnplaced,
        };
    };
    let Some(exit_pose) = pose_for_view(exit_view, context.poses) else {
        return Geometry::AtDestination {
            camera: destination,
            reason: GeometryReason::PoseUntrusted,
        };
    };
    if !(context.placed)(&exit_view.camera, exit_pose) {
        return Geometry::AtDestination {
            camera: destination,
            reason: GeometryReason::ExitUnplaced,
        };
    }
    let Some(mut chord) = zone_chord(
        exit,
        entry,
        hub,
        context.cameras,
        context.poses,
        context.placed,
    ) else {
        return Geometry::AtDestination {
            camera: destination,
            reason: if image_px(&entry_view.camera, context.cameras).is_none()
                || image_px(&exit_view.camera, context.cameras).is_none()
            {
                GeometryReason::NoPicture
            } else {
                GeometryReason::ZoneOutOfRange
            },
        };
    };
    if learning {
        chord.learning = true;
    } else if let StoryState::Expected { window_s: (_, end) } = context.state {
        let length = (chord.from[0] - chord.to[0]).hypot(chord.from[1] - chord.to[1]);
        let end = (CHORD_END_PER_LENGTH * length * (context.elapsed_s / end as f32).min(1.0))
            .clamp(CHORD_START_HALF_WIDTH_M, CHORD_MAX_HALF_WIDTH_M);
        chord.widths_m = Some((CHORD_START_HALF_WIDTH_M, end));
    }
    Geometry::Chord(chord)
}

fn destination_camera(entry: ZoneId, hub: &Hub) -> Option<CameraKey> {
    hub.engine()
        .zones()
        .view_of(entry)
        .map(|view| view.camera.clone())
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
    (camdeck_sitemap::predict::trusted_angle(pose.yaw_deg) && trusted_site_point(pose))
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
        .find(|candidate| candidate.key == camera)
        .and_then(|candidate| {
            (!candidate.degraded)
                .then_some(candidate.image_px)
                .flatten()
        })
}

fn trusted_site_point(pose: &CameraPose) -> bool {
    pose.xy.value.iter().all(|value| value.is_finite())
}

fn site_point(point: [f32; 2], pose: &CameraPose) -> Option<[f32; 2]> {
    let rotated = camdeck_geo::solve::rotate(
        [f64::from(point[0]), f64::from(point[1])],
        f64::from(pose.yaw_deg.value.to_radians()),
    );
    let site = [
        pose.xy.value[0] + rotated[0] as f32,
        pose.xy.value[1] + rotated[1] as f32,
    ];
    site.iter().all(|value| value.is_finite()).then_some(site)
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
#[path = "predict_tests.rs"]
mod tests;
