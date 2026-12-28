//! Speech alert policy (ADR-0079 decision 4): ten-second merge, per-camera cooldown and the
//! audio-free counters. It reads no clock itself: the caller passes the time in.

use std::time::{Duration, Instant};

use crate::audio::vad::Frame;

/// Speech separated by at most this much quiet is one event.
const MERGE_GAP: Duration = Duration::from_secs(10);
const HISTOGRAM_BINS: usize = 10;
/// Width of one SNR histogram bin; the last bin also holds everything above it.
const SNR_BIN_DB: f32 = 3.0;

/// Counts since the analyzer started. Integers only: no audio and no text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AlertCounters {
    /// Decoded 10 ms frames analysed; the base of every per-hour rate.
    pub analysed_frames: u64,
    /// Times the evidence rule started to hold, before merge and cooldown.
    pub detections: u32,
    pub alerts: u32,
    /// Merged events that started while the cooldown was running.
    pub suppressed_by_cooldown: u32,
    /// `speech_share` at alert time, 10 % per bin.
    pub speech_share: [u32; HISTOGRAM_BINS],
    /// SNR over the noise floor at alert time, 3 dB per bin.
    pub snr_margin: [u32; HISTOGRAM_BINS],
}

impl AlertCounters {
    fn record_alert(&mut self, frame: &Frame) {
        self.alerts += 1;
        let share_bin = usize::from(frame.speech_share) / HISTOGRAM_BINS;
        self.speech_share[share_bin.min(HISTOGRAM_BINS - 1)] += 1;
        if let Some(snr_db) = frame.snr_db {
            // A float to integer cast saturates, so a negative margin lands in the first bin.
            let snr_bin = (snr_db / SNR_BIN_DB) as usize;
            self.snr_margin[snr_bin.min(HISTOGRAM_BINS - 1)] += 1;
        }
    }
}

/// Decides which analysed frames raise an alert.
#[derive(Debug)]
pub(super) struct AlertPolicy {
    cooldown: Duration,
    /// The previous frame had evidence.
    speaking: bool,
    last_speech: Option<Instant>,
    last_alert: Option<Instant>,
    counters: AlertCounters,
}

impl AlertPolicy {
    /// The cooldown is never shorter than the merge gap.
    pub(super) fn new(cooldown: Duration) -> Self {
        Self {
            cooldown: cooldown.max(MERGE_GAP),
            speaking: false,
            last_speech: None,
            last_alert: None,
            counters: AlertCounters::default(),
        }
    }

    /// Takes the next frame and returns whether it raises an alert. Speech that goes on past
    /// the cooldown alerts again, so a long talk gives about one alert per cooldown.
    pub(super) fn observe(&mut self, frame: &Frame, now: Instant) -> bool {
        self.counters.analysed_frames += 1;
        let was_speaking = std::mem::replace(&mut self.speaking, frame.evidence);
        if !frame.evidence {
            return false;
        }
        if !was_speaking {
            self.counters.detections += 1;
        }
        let new_event = !within(self.last_speech, MERGE_GAP, now);
        self.last_speech = Some(now);
        if self.cooling_down(now) {
            if new_event {
                self.counters.suppressed_by_cooldown += 1;
            }
            return false;
        }
        self.last_alert = Some(now);
        self.counters.record_alert(frame);
        true
    }

    pub(super) fn cooling_down(&self, now: Instant) -> bool {
        self.last_alert
            .is_some_and(|at| now.saturating_duration_since(at) < self.cooldown)
    }

    pub(super) fn counters(&self) -> AlertCounters {
        self.counters
    }
}

fn within(since: Option<Instant>, gap: Duration, now: Instant) -> bool {
    since.is_some_and(|at| now.saturating_duration_since(at) <= gap)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::vad::Quality;

    fn frame(evidence: bool) -> Frame {
        Frame {
            speech: evidence,
            speech_share: if evidence { 50 } else { 0 },
            snr_db: Some(if evidence { 13.0 } else { 0.0 }),
            quality: Quality::Good,
            evidence,
        }
    }

    /// A policy on a fake clock that only moves when told to.
    struct Bench {
        policy: AlertPolicy,
        start: Instant,
        now: Instant,
        alerts_at: Vec<u64>,
    }

    impl Bench {
        fn new(cooldown_s: u64) -> Self {
            let start = Instant::now();
            Self {
                policy: AlertPolicy::new(Duration::from_secs(cooldown_s)),
                start,
                now: start,
                alerts_at: Vec::new(),
            }
        }

        /// One frame per second, starting now.
        fn run(&mut self, evidence: bool, seconds: u64) {
            for _ in 0..seconds {
                if self.policy.observe(&frame(evidence), self.now) {
                    self.alerts_at.push((self.now - self.start).as_secs());
                }
                self.now += Duration::from_secs(1);
            }
        }
    }

    #[test]
    fn ten_minute_talk_alerts_once_per_cooldown() {
        let mut bench = Bench::new(60);
        bench.run(true, 600);
        let expected: Vec<u64> = (0..10).map(|n| n * 60).collect();
        assert_eq!(bench.alerts_at, expected);
        let counters = bench.policy.counters();
        assert_eq!(counters.detections, 1);
        assert_eq!(counters.suppressed_by_cooldown, 0);
    }

    #[test]
    fn cooldown_follows_the_setting() {
        let mut bench = Bench::new(120);
        bench.run(true, 300);
        assert_eq!(bench.alerts_at, [0, 120, 240]);
    }

    #[test]
    fn cooldown_is_never_shorter_than_the_merge_gap() {
        let mut bench = Bench::new(1);
        bench.run(true, 21);
        assert_eq!(bench.alerts_at, [0, 10, 20]);
    }

    #[test]
    fn a_ten_second_quiet_gap_is_still_one_event() {
        let mut bench = Bench::new(60);
        bench.run(true, 1);
        // Speech at 0 s and again at 10 s.
        bench.run(false, 9);
        bench.run(true, 1);
        let counters = bench.policy.counters();
        assert_eq!(counters.detections, 2);
        assert_eq!(counters.suppressed_by_cooldown, 0);
    }

    #[test]
    fn a_longer_quiet_gap_starts_an_event_that_the_cooldown_suppresses_once() {
        let mut bench = Bench::new(60);
        bench.run(true, 1);
        // Speech at 0 s and again from 11 s.
        bench.run(false, 10);
        bench.run(true, 5);
        assert_eq!(bench.alerts_at, [0]);
        let counters = bench.policy.counters();
        assert_eq!(counters.detections, 2);
        assert_eq!(counters.suppressed_by_cooldown, 1);
    }

    #[test]
    fn quiet_never_alerts_when_the_cooldown_ends() {
        let mut bench = Bench::new(10);
        bench.run(true, 1);
        assert!(bench.policy.cooling_down(bench.now));
        bench.run(false, 9);
        assert!(!bench.policy.cooling_down(bench.now));
        bench.run(false, 60);
        assert_eq!(bench.alerts_at, [0]);
    }

    #[test]
    fn counters_bin_the_values_at_alert_time() {
        let mut policy = AlertPolicy::new(MERGE_GAP);
        let mut now = Instant::now();
        for (speech_share, snr_db) in [(50, 13.0), (100, 90.0), (59, -4.0)] {
            let alert = Frame {
                speech_share,
                snr_db: Some(snr_db),
                ..frame(true)
            };
            assert!(policy.observe(&alert, now));
            assert!(!policy.observe(&frame(false), now));
            now += MERGE_GAP;
        }
        let counters = policy.counters();
        assert_eq!(counters.analysed_frames, 6);
        assert_eq!(counters.alerts, 3);
        assert_eq!(counters.speech_share, [0, 0, 0, 0, 0, 2, 0, 0, 0, 1]);
        assert_eq!(counters.snr_margin, [1, 0, 0, 0, 1, 0, 0, 0, 0, 1]);
    }
}
