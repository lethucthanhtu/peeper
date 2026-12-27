use std::sync::{Arc, Mutex};

use super::{Detector, Outcome, lock};

pub(super) struct StoryGate {
    wakeup: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    tracking: Mutex<Tracking>,
}

#[derive(Default)]
struct Tracking {
    generation: u64,
    enabled: bool,
}

impl Default for StoryGate {
    fn default() -> Self {
        Self {
            wakeup: Mutex::new(None),
            tracking: Mutex::new(Tracking::default()),
        }
    }
}

impl StoryGate {
    pub(super) fn stamp(&self) -> (u64, bool) {
        let tracking = lock(&self.tracking);
        (tracking.generation, tracking.enabled)
    }

    pub(super) fn set_wakeup(
        &self,
        wakeup: Arc<dyn Fn() + Send + Sync>,
        pending: &Mutex<Vec<Outcome>>,
    ) {
        let newly_installed = {
            let mut installed = lock(&self.wakeup);
            let newly_installed = installed.is_none();
            *installed = Some(wakeup);
            newly_installed
        };
        let has_story = lock(pending).iter().any(|outcome| outcome.story.is_some());
        if newly_installed && has_story {
            self.notify();
        }
    }

    pub(super) fn set_tracking(&self, enabled: bool, pending: &Mutex<Vec<Outcome>>) {
        let mut pending = lock(pending);
        let mut tracking = lock(&self.tracking);
        if tracking.enabled != enabled {
            tracking.generation = tracking.generation.wrapping_add(1);
            tracking.enabled = enabled;
        }
        if !enabled {
            for outcome in &mut *pending {
                outcome.story = None;
            }
        }
    }

    pub(super) fn accepts(&self, generation: u64) -> bool {
        let tracking = lock(&self.tracking);
        tracking.enabled && tracking.generation == generation
    }

    pub(super) fn notify(&self) {
        let wakeup = lock(&self.wakeup).clone();
        if let Some(wakeup) = wakeup {
            wakeup();
        }
    }
}

impl Detector {
    /// Installs a UI-independent wake-up and closes the race with a result already queued.
    pub fn set_wakeup(&self, wakeup: Arc<dyn Fn() + Send + Sync>) {
        self.shared.story.set_wakeup(wakeup, &self.shared.out);
    }

    /// Invalidates queued and in-flight story work when tracking is switched off.
    pub fn set_story_tracking(&self, enabled: bool) {
        self.shared.story.set_tracking(enabled, &self.shared.out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn tracking_off_invalidates_in_flight_story_generation() {
        let gate = StoryGate::default();
        let pending = Mutex::new(Vec::new());
        gate.set_tracking(true, &pending);
        let generation = gate.stamp().0;
        gate.set_tracking(false, &pending);
        assert!(!gate.accepts(generation));
    }

    #[test]
    fn tracking_off_clears_queued_story_payloads() {
        let gate = StoryGate::default();
        let pending = Mutex::new(vec![Outcome {
            id: camdeck_core::ids::DeviceId::new("cam"),
            at: std::time::Instant::now(),
            mode: camdeck_config::model::DetectMode::Motion,
            detections: Vec::new(),
            preview: None,
            scene_jump: false,
            story: Some(crate::story::Feed::default()),
        }]);

        gate.set_tracking(false, &pending);

        assert!(lock(&pending).iter().all(|outcome| outcome.story.is_none()));
    }

    #[test]
    fn installing_wakeup_notifies_for_an_already_queued_story() {
        let gate = StoryGate::default();
        let pending = Mutex::new(vec![Outcome {
            id: camdeck_core::ids::DeviceId::new("cam"),
            at: std::time::Instant::now(),
            mode: camdeck_config::model::DetectMode::Motion,
            detections: Vec::new(),
            preview: None,
            scene_jump: false,
            story: Some(crate::story::Feed::default()),
        }]);
        let calls = Arc::new(AtomicU64::new(0));
        let recorded = Arc::clone(&calls);

        gate.set_wakeup(
            Arc::new(move || {
                recorded.fetch_add(1, Ordering::Relaxed);
            }),
            &pending,
        );

        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn notify_releases_the_wakeup_lock_before_calling_back() {
        let gate = Arc::new(StoryGate::default());
        let pending = Arc::new(Mutex::new(Vec::new()));
        let reentrant_gate = Arc::clone(&gate);
        let reentrant_pending = Arc::clone(&pending);
        gate.set_wakeup(
            Arc::new(move || {
                reentrant_gate.set_wakeup(Arc::new(|| {}), &reentrant_pending);
            }),
            &pending,
        );

        gate.notify();
    }
}
