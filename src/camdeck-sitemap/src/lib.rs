//! Image-space cross-camera tracking for ADR-0064 (spatial map and blind-spot tracking).
//!
//! entry/exit zone learning, transit-time statistics per zone pair, a forward filter that says
//! tie-breaker. It does no I/O: no files, no network, no clock reads beyond the `Instant`s the
//! caller passes in, and nothing in it logs.
//!
//! Privacy rules enforced by the types (see the spec, section 10):
//!   [`RETENTION`] (10 minutes);
//! - the only serialisable learned data are aggregates ([`TransitStats`], [`Zone`]) without
//!   timestamps or per-person rows.

use std::time::Duration;

pub mod key;
pub mod tracker;
pub mod transit;
pub mod zones;

pub use key::{CameraKey, Class, View, ViewKey};
pub use tracker::{Det, TrackEvent, TrackId, Tracker};
pub use transit::{LEARN_N, PairState, TransitModel, TransitStats};
pub use zones::{Zone, ZoneId, ZoneKind, ZoneLearner};

pub const RETENTION: Duration = Duration::from_secs(600);
