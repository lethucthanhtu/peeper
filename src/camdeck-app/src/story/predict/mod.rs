//! Ephemeral geometry and transit chips for the 2D prediction layer (ADR-0078 S2).

use std::time::Instant;

use super::Hub;
use super::hub::PredictionCamera;
use crate::state::AppState;
use camdeck_sitemap::pose::{CameraPose, PoseState};
use camdeck_sitemap::story::{StoryId, StoryState};
use camdeck_sitemap::{CameraKey, Likelihood, Story, View, ViewKey};

mod chips;
mod geometry;
mod paths;

const MAX_CHIPS: usize = 3;
const CHORD_START_HALF_WIDTH_M: f32 = 0.5;
const CHORD_END_PER_LENGTH: f32 = 0.15;
const CHORD_MAX_HALF_WIDTH_M: f32 = 5.0;

struct GeometryContext<'a, F> {
    cameras: &'a [PredictionCamera<'a>],
    poses: &'a std::collections::BTreeMap<ViewKey, PoseState>,
    placed: &'a F,
    elapsed_s: f32,
    from: &'a CameraKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ZoneFailure {
    DestinationUnplaced,
    ExitUnplaced,
    PoseUntrusted,
    NoPicture,
    ZoneOutOfRange,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Endpoint {
    Destination,
    Exit,
}

pub(super) fn select_failure(
    destination: ZoneFailure,
    exit: ZoneFailure,
) -> (Endpoint, ZoneFailure) {
    let stage = |failure| match failure {
        ZoneFailure::DestinationUnplaced => 0,
        ZoneFailure::ExitUnplaced => 0,
        ZoneFailure::PoseUntrusted => 1,
        ZoneFailure::NoPicture => 2,
        ZoneFailure::ZoneOutOfRange => 3,
    };
    if destination == ZoneFailure::DestinationUnplaced || stage(destination) <= stage(exit) {
        (Endpoint::Destination, destination)
    } else {
        (Endpoint::Exit, exit)
    }
}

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

/// A story and its descending-share, capped chips (source order breaks ties).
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
    /// One of the learned blind spots; `near` names a camera but supplies no map position.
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

/// Where the map draws a destination chip, or why it has no camera geometry.
#[derive(Clone, Debug, PartialEq)]
pub enum Geometry {
    /// Straight exit-to-entry geometry, in site metres.
    Chord(Chord),
    /// The destination camera is not placed, so show its chip in the tray.
    Tray { camera: CameraKey },
    /// Drawn at `camera`, which is placed; `about` names the endpoint whose geometry failed.
    AtDestination {
        camera: CameraKey,
        reason: GeometryReason,
        about: CameraKey,
    },
    /// Sinks and blind spots have no map position or tray anchor.
    None,
}

/// Why a placed destination has no chord yet. `Overdue` uses the destination for `about`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeometryReason {
    /// The usual arrival time has passed.
    Overdue,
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
    /// Build prediction output once per map frame. `placed` matches
    /// `ui::sitemap_view::badge::drawn_at(site, camera).is_some()` and uses saved map placement,
    /// independent of the current live pose.
    pub fn prediction(
        &self,
        state: &AppState,
        now: Instant,
        placed: impl Fn(&CameraKey) -> bool,
    ) -> PredictionState {
        build(self, state, now, placed)
    }
}

fn build(
    hub: &Hub,
    state: &AppState,
    now: Instant,
    placed: impl Fn(&CameraKey) -> bool,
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
        .flat_map(|camera| paths::track_paths(camera, &state.sitemap.poses, &placed))
        .collect();
    let stories = hub
        .stories()
        .iter()
        .map(|story| chips::story_prediction(story, hub, &cameras, &state.sitemap.poses, &placed))
        .collect();
    PredictionState::On(Prediction { paths, stories })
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
mod path_tests;

#[cfg(test)]
mod tests;
