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
//! Without the `story-preview` feature [`Feed`] and [`Hub`] are empty and every call is a no-op,
//! so the default build pays nothing for the wiring.

pub mod tap;

#[cfg(feature = "story-preview")]
mod hists;
#[cfg(feature = "story-preview")]
mod hub;
#[cfg(feature = "story-preview")]
pub use hub::Hub;
#[cfg(feature = "story-preview")]
pub mod site;

#[cfg(not(feature = "story-preview"))]
mod off;
#[cfg(not(feature = "story-preview"))]
pub use off::Hub;

pub use tap::Feed;

#[cfg(all(test, feature = "story-preview"))]
mod tests;
