//! The story hub when the `story-preview` feature is off: holds nothing and does nothing.

use std::time::Instant;

use camdeck_core::ids::DeviceId;

use super::Feed;
use crate::state::AppState;

/// Stand-in for the story hub; every call is a no-op.
#[derive(Debug, Default)]
pub struct Hub {
    _off: (),
}

impl Hub {
    /// Does nothing without the `story-preview` feature.
    #[inline]
    pub fn feed(&mut self, _state: &AppState, _id: &DeviceId, _feed: Feed, _t: Instant) {}

    /// Tracking is never on without the `story-preview` feature.
    #[inline]
    pub fn follow_settings(&mut self, _state: &AppState) -> bool {
        false
    }
}
