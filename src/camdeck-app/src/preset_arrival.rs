//! Where each camera is in a preset move, as local detection sees it (ADR-0027, 2026-12-09
//! update).
//!
//! A move to a known preset has two phases that matter to detection. While the camera is
//! **travelling**, the picture still swings and detection waits. Once the position observer has
//! **arrived** at the preset (two equal position reads on it), the picture is at rest, so the
//! preset's own area applies to the very next frame with no extra settle time. A camera with no
//! entry is in neither phase: its last move is unknown, and detection uses the plain settle time.

use std::collections::HashMap;

use camdeck_core::ids::DeviceId;

/// The phase of a camera's latest preset move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Travelling,
    Arrived,
}

/// The preset-move phase of every camera that has one.
#[derive(Clone, Debug, Default)]
pub struct Arrivals {
    phase: HashMap<DeviceId, Phase>,
}

impl Arrivals {
    /// Camera `id` was sent to a preset whose arrival the observer can confirm.
    pub fn depart(&mut self, id: &DeviceId) {
        self.phase.insert(id.clone(), Phase::Travelling);
    }

    /// The observer saw camera `id` resting on its active preset. True when this ends a trip.
    pub fn arrive(&mut self, id: &DeviceId) -> bool {
        self.phase.insert(id.clone(), Phase::Arrived) == Some(Phase::Travelling)
    }

    /// Camera `id` moved somewhere unknown, its observer stopped or it was removed.
    pub fn forget(&mut self, id: &DeviceId) {
        self.phase.remove(id);
    }

    /// Whether camera `id` is on its way to a preset and not seen there yet.
    #[must_use]
    pub fn travelling(&self, id: &DeviceId) -> bool {
        self.phase.get(id) == Some(&Phase::Travelling)
    }

    /// Whether camera `id` was seen resting on its active preset since its last move.
    #[must_use]
    pub fn arrived(&self, id: &DeviceId) -> bool {
        self.phase.get(id) == Some(&Phase::Arrived)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_travels_then_arrives_and_forgetting_clears_both() {
        let id = DeviceId::lan("cam-1");
        let mut a = Arrivals::default();
        assert!(!a.travelling(&id) && !a.arrived(&id));
        assert!(!a.arrive(&id), "no trip to end");
        a.depart(&id);
        assert!(a.travelling(&id) && !a.arrived(&id));
        assert!(a.arrive(&id), "the arrival ends the trip");
        assert!(!a.travelling(&id) && a.arrived(&id));
        assert!(!a.arrive(&id), "a repeated read ends nothing");
        a.depart(&id);
        assert!(a.travelling(&id), "a new move starts a new trip");
        a.forget(&id);
        assert!(!a.travelling(&id) && !a.arrived(&id));
    }
}
