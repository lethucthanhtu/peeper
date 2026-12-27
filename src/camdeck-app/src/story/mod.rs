//! The cross-camera tracking story (ADR-0064), wired to the detection pipeline.
//!
//! The detection worker hands every analysed frame's object boxes to [`tap::feed`] *before* the
//! class filter and the preset's detection area, so a person is followed even when only vehicles
//! raise alarms and even outside the alarm area. [`Hub`] turns those feeds into tracks and stories
//! on the UI thread, keyed by the canonical camera (a LAN camera and its cloud twin are one).
//!
//! Everything here lives in RAM only: tracks, stories and appearance histograms are never
//! written, logged, synced or offered to MCP, and the engine wipes them after ten minutes.
//!
//! Tracking defaults off, but a fresh install turns `story_tracking` on; while it is off the detection
//! worker collects nothing and the hub stays empty.

pub mod tap;

mod hists;
mod hub;
pub use hub::Hub;
pub(crate) use hub::preset_slot;
mod predict;
pub use predict::{
    Assessment, Chip, Chord, Geometry, GeometryReason, Prediction, PredictionState,
    StoryPrediction, Target, TrackPath,
};
pub mod site;

pub use tap::Feed;

#[cfg(test)]
pub(crate) mod tests;
