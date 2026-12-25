//! Camera poses per (camera, view) and their known/unknown state (task M1/M2).
//!
//! Positions are site metres with z up. Every value is an [`Estimate`], so the owner sees ranges
//! and a rough / fair / good label, never a bare number.

use std::time::Instant;

use camdeck_geo::Estimate;
use serde::{Deserialize, Serialize};

use crate::key::View;

/// Where one camera view sits in the site and how it looks at the ground.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraPose {
    /// Position on the ground plane, metres.
    pub xy: Estimate<[f32; 2]>,
    /// Height of the lens above the ground, metres.
    pub height_m: Estimate<f32>,
    /// Heading in the site frame (+y along the first camera's home yaw), degrees.
    pub yaw_deg: Estimate<f32>,
    /// Downward tilt from the horizon, degrees.
    pub tilt_deg: Estimate<f32>,
    /// Horizontal field of view, degrees.
    pub hfov_deg: Estimate<f32>,
    /// Radial lens distortion `[k1, k2]`.
    pub distortion: [f32; 2],
    /// How far the camera sees the ground, metres, when the owner set it. `None` leaves it to be
    /// worked out from the height, the tilt and the field of view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach_set_m: Option<f32>,
}

/// Whether the pose of a camera can be trusted right now.
///
/// A fixed camera stays [`PoseState::Known`]. A PTZ camera that moves leaves it until it has
/// settled and its picture matched the stored reference still of a view again.
#[derive(Clone, Debug, PartialEq)]
pub enum PoseState {
    /// The camera moved and no stored view matches; stays so until the next build.
    Unknown {
        /// When the move that made the pose stale happened.
        since: Instant,
    },
    /// The camera moved and is being re-validated once the picture settles.
    Settling {
        /// When the latest move happened.
        since: Instant,
        /// The view the move aimed at, when it was a preset recall.
        expect: Option<View>,
    },
    /// The pose of `view` applies to what the camera shows.
    Known {
        /// The view the pose belongs to.
        view: View,
        /// Its pose.
        pose: CameraPose,
    },
}

impl PoseState {
    /// Whether map-space tracks and zone learning may use this camera.
    pub fn is_known(&self) -> bool {
        matches!(self, Self::Known { .. })
    }

    /// The pose to draw and project with, if it can be trusted.
    pub fn pose(&self) -> Option<&CameraPose> {
        match self {
            Self::Known { pose, .. } => Some(pose),
            _ => None,
        }
    }
}
