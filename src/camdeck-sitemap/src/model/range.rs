//! How far a PTZ camera can turn, learned by turning it to both ends (ADR-0074).
//!
//! The owner starts a measurement for one camera. Peeper turns it left until it stops, then
//! right until it stops, and keeps what it learned in the site file: where the two ends are in
//! the ONVIF generic pan space when the camera reports its position, and how many degrees lie
//! between them when that is known. The facing marks use it to turn a reported pan into degrees.

use serde::{Deserialize, Serialize};

/// Degrees of pan per generic unit when nothing better is known: `-1..1` spans a full turn.
pub const DEFAULT_DEG_PER_UNIT: f32 = 180.0;

/// Where the degrees of a [`PanRange`] come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RangeSource {
    /// Read positions only: the ends are known in generic units, the degrees are not.
    Positions,
    /// Degrees from the pictures of the sweep (frame-to-frame shift and the field of view).
    Pictures,
    /// Degrees the device states for its pan range.
    Device,
    /// The camera turned all the way round.
    FullTurn,
}

/// The measured pan range of one PTZ camera.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanRange {
    /// Generic pan at the left end, when the camera reports its position.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_limit: Option<f32>,
    /// Generic pan at the right end, when the camera reports its position.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right_limit: Option<f32>,
    /// Degrees between the two ends, when known (360 for a full turn).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span_deg: Option<f32>,
    /// Degrees from where the camera started to the left end, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_deg: Option<f32>,
    /// The camera turns all the way round: it has no ends.
    #[serde(default)]
    pub full_turn: bool,
    /// Where the degrees come from.
    pub source: RangeSource,
}

impl PanRange {
    /// A camera that turned all the way round.
    pub fn full_turn() -> Self {
        Self {
            left_limit: None,
            right_limit: None,
            span_deg: Some(360.0),
            left_deg: None,
            full_turn: true,
            source: RangeSource::FullTurn,
        }
    }

    /// Degrees of pan per generic unit: the measured span over the measured ends, or the
    /// default for a full turn or when either is unknown.
    pub fn deg_per_unit(&self) -> f32 {
        if self.full_turn {
            return DEFAULT_DEG_PER_UNIT;
        }
        match (self.span_deg, self.left_limit, self.right_limit) {
            (Some(deg), Some(l), Some(r)) if (r - l).abs() > MIN_UNITS && deg > 0.0 => {
                deg / (r - l).abs()
            }
            _ => DEFAULT_DEG_PER_UNIT,
        }
    }

    /// Degrees from where the camera started to the right end, when known.
    pub fn right_deg(&self) -> Option<f32> {
        Some(self.span_deg? - self.left_deg?)
    }
}

/// Ends closer than this many generic units are no range at all (a camera that did not move).
pub const MIN_UNITS: f32 = 0.01;

/// Degrees per generic unit for an optional measured range: the default when none.
pub fn deg_per_unit(range: Option<&PanRange>) -> f32 {
    range.map_or(DEFAULT_DEG_PER_UNIT, PanRange::deg_per_unit)
}

#[cfg(test)]
mod tests;
