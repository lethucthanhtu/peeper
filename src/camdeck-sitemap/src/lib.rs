//! Image-space cross-camera tracking for ADR-0064 (spatial map and blind-spot tracking).
//!
//! This crate owns the pure logic of the tracking story: a per-camera multi-object tracker,
//! entry/exit zone learning, transit-time statistics per zone pair, a forward filter that says
//! where an unseen person probably is, and the short-lived appearance histograms used as a
//! tie-breaker. It does no I/O: no files, no network, no clock reads beyond the `Instant`s the
//! caller passes in, and nothing in it logs.
//!
//! Privacy rules enforced by the types (see the spec, section 10):
//! - tracks, stories and appearance histograms live in RAM only and are wiped after
//!   [`RETENTION`] (10 minutes);
//! - [`Hist`] and [`AppearanceStore`] implement neither `Serialize` nor `Debug`;
//! - likelihood is ordinal ([`Likelihood`]); transient story geometry may carry floating-point
//!   positions and elapsed seconds, but no persisted per-person data does;
//! - the only serialisable learned data are aggregates ([`TransitStats`], [`Zone`]) without
//!   timestamps or per-person rows.

use std::time::Duration;

pub mod appearance;
pub mod build;
pub mod facing;
pub mod key;
pub mod model;
pub mod mount;
pub mod pairing;
pub mod pose;
pub mod pose_watch;
pub mod predict;
pub mod sinks;
pub mod story;
pub mod tracker;
pub mod transit;
pub mod zones;

pub use appearance::{AppearanceStore, Hist};
pub use key::{CameraKey, Class, View, ViewKey};
pub use sinks::{Sink, SinkModel};
pub use story::{Likelihood, LinkReason, Node, Story, StoryEngine, StoryId, StoryState};
pub use tracker::{Det, TrackEvent, TrackId, TrackMotion, Tracker};
pub use transit::{LEARN_N, PairState, TransitModel, TransitStats};
pub use zones::{Zone, ZoneId, ZoneKind, ZoneLearner};

/// How long tracks, stories and appearance histograms are kept in RAM before they are wiped.
pub const RETENTION: Duration = Duration::from_secs(600);
