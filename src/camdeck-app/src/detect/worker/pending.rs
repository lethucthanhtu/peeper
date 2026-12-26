use std::time::{Duration, Instant};

use camdeck_sitemap::RETENTION;

use super::{Detector, Outcome};

impl Detector {
    /// Drops every queued story payload while preserving alert and box results.
    pub fn clear_pending_story(&self) {
        self.shared.story.clear(&self.shared.out);
    }

    /// Discards expired story payloads without changing alert or box processing, and returns the
    /// next pending story expiry.
    pub fn expire_pending_story(&self, now: Instant) -> Option<Duration> {
        let mut pending = super::lock(&self.shared.out);
        next_story_expiry(&mut pending, now)
    }

    #[cfg(test)]
    pub(crate) fn push_outcome_for_test(&self, outcome: Outcome) {
        let story_ready = outcome
            .story
            .as_ref()
            .is_some_and(|story| story.image_px.is_some() || !story.seen.is_empty());
        super::lock(&self.shared.out).push(outcome);
        if story_ready {
            self.shared.story.notify();
        }
    }
}

fn next_story_expiry(pending: &mut [Outcome], now: Instant) -> Option<Duration> {
    let mut next = None;
    for outcome in pending {
        let age = now.saturating_duration_since(outcome.at);
        if age >= RETENTION {
            outcome.story = None;
        } else if outcome.story.is_some() {
            let remaining = RETENTION - age;
            next = Some(next.map_or(remaining, |current: Duration| current.min(remaining)));
        }
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_config::model::DetectMode;
    use camdeck_core::ids::DeviceId;

    #[test]
    fn pending_story_payloads_expire_without_dropping_alert_results() {
        let at = Instant::now();
        let mut outcomes = vec![
            Outcome {
                id: DeviceId::new("a"),
                at,
                mode: DetectMode::Motion,
                detections: Vec::new(),
                preview: None,
                scene_jump: false,
                story: Some(crate::story::Feed::default()),
            },
            Outcome {
                id: DeviceId::new("b"),
                at: at + Duration::from_secs(1),
                mode: DetectMode::Motion,
                detections: Vec::new(),
                preview: None,
                scene_jump: false,
                story: Some(crate::story::Feed::default()),
            },
        ];
        let now = at + RETENTION - Duration::from_secs(1);
        assert_eq!(
            next_story_expiry(&mut outcomes, now),
            Some(Duration::from_secs(1))
        );
        assert!(outcomes.iter().all(|outcome| outcome.story.is_some()));

        let now = at + RETENTION;
        assert_eq!(
            next_story_expiry(&mut outcomes, now),
            Some(Duration::from_secs(1))
        );
        assert!(outcomes[0].story.is_none());
        assert!(outcomes[1].story.is_some());

        let now = at + RETENTION + Duration::from_secs(1);
        assert_eq!(next_story_expiry(&mut outcomes, now), None);
        assert!(outcomes.iter().all(|outcome| outcome.story.is_none()));
        assert_eq!(outcomes.len(), 2, "alerts and boxes remain queued");
    }
}
