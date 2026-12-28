//! Pure energy voice-activity baseline for ADR-0079 S2.
//!
//! The constants here are hypotheses. Decision 8's corpus sweep must replace them before
//! Peeper makes any detection-quality claim.

use std::collections::VecDeque;

/// The analysis rate required by the S2 analyzer.
pub const SAMPLE_RATE: usize = 16_000;
/// Short frames keep the evidence calculation independent from packet boundaries.
const FRAME_SAMPLES: usize = 160;
/// Hypothesis: a 60-second rolling floor is enough to follow ordinary room noise.
const FLOOR_FRAMES: usize = 6_000;
/// Hypothesis: do not classify during the first second because the floor is unknown.
const FLOOR_WARMUP_FRAMES: usize = 100;
/// Hypothesis: samples near full scale are low quality, never evidence of quiet. G.711 cannot
/// reach 1.0: its loudest code decodes to 0.9803 (mu-law) or 0.9844 (A-law), and the next one
/// down to at most 0.9532.
const CLIPPED_PEAK: f32 = 0.98;
/// Hypothesis: 1.5 seconds of evidence in a three-second window is required.
const EVIDENCE_FRAMES: usize = 300;
const EVIDENCE_MIN_SPEECH_FRAMES: usize = 150;
/// Hypothesis: loud frames whose levels spread (90th minus 10th percentile) less than 6 dB
/// are steady noise such as a fan, not speech, which changes level all the time.
const STEADY_SPREAD_DB: f32 = 6.0;

/// How far above the noise floor a frame must be to count as speech.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sensitivity {
    High,
    #[default]
    Normal,
    Low,
}

impl Sensitivity {
    /// Hypotheses. The evidence share stays at 1.5 of 3 seconds for every preset, because the
    /// Settings meter marks that one value.
    fn margin_db(self) -> f32 {
        match self {
            Sensitivity::High => 6.0,
            Sensitivity::Normal => 9.0,
            Sensitivity::Low => 12.0,
        }
    }
}

/// Quality of one analyzed frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Unknown,
    Low,
    Good,
}

/// Result of one 10 ms analysis frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub speech: bool,
    /// Share of the last three seconds that is speech, 0-100 %. Audio not heard yet, or lost,
    /// is not speech, so evidence never holds below 50 %.
    pub speech_share: u8,
    pub snr_db: Option<f32>,
    pub quality: Quality,
    pub evidence: bool,
}

/// Stateful 16 kHz mono energy VAD. It neither owns threads nor stores audio.
#[derive(Debug, Default)]
pub struct EnergyVad {
    sensitivity: Sensitivity,
    partial: Vec<f32>,
    floor: VecDeque<f32>,
    /// Level of each speech candidate in the evidence window; `None` for any other frame.
    candidates: VecDeque<Option<f32>>,
}

impl EnergyVad {
    pub fn new(sensitivity: Sensitivity) -> Self {
        Self {
            sensitivity,
            ..Self::default()
        }
    }

    /// Adds 16 kHz mono samples and returns complete analysis frames.
    pub fn push(&mut self, samples: &[f32]) -> Vec<Frame> {
        self.partial.extend_from_slice(samples);
        let mut out = Vec::new();
        while self.partial.len() >= FRAME_SAMPLES {
            let frame: Vec<f32> = self.partial.drain(..FRAME_SAMPLES).collect();
            out.push(self.analyze(&frame));
        }
        out
    }

    /// A decoder or queue loss is unknown, never quiet; it does not train the floor.
    pub fn gap(&mut self) {
        self.partial.clear();
        self.candidates.clear();
    }

    /// Forgets the learned room level after a long stream outage.
    pub fn reset_floor(&mut self) {
        self.floor.clear();
        self.gap();
    }

    fn analyze(&mut self, samples: &[f32]) -> Frame {
        let peak = samples
            .iter()
            .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
        if peak >= CLIPPED_PEAK {
            self.push_candidate(None);
            return Frame {
                speech: false,
                speech_share: self.window().speech_share,
                snr_db: None,
                quality: Quality::Low,
                evidence: false,
            };
        }

        let rms = (samples.iter().map(|sample| sample * sample).sum::<f32>()
            / samples.len() as f32)
            .sqrt()
            .max(f32::MIN_POSITIVE);
        let db = 20.0 * rms.log10();
        if self.floor.len() < FLOOR_WARMUP_FRAMES {
            self.floor.push_back(db);
            return Frame {
                speech: false,
                speech_share: 0,
                snr_db: None,
                quality: Quality::Unknown,
                evidence: false,
            };
        }
        let floor = percentile_20(&self.floor);
        let snr_db = db - floor;
        let candidate = snr_db >= self.sensitivity.margin_db();
        self.push_candidate(candidate.then_some(db));
        let window = self.window();
        let speech = candidate && !window.steady;
        if !speech {
            self.floor.push_back(db);
            if self.floor.len() > FLOOR_FRAMES {
                self.floor.pop_front();
            }
        }
        Frame {
            speech,
            speech_share: window.speech_share,
            snr_db: Some(snr_db),
            quality: Quality::Good,
            evidence: window.evidence,
        }
    }

    /// Judges the last three seconds. With too few candidates to judge, a candidate counts as
    /// speech, but is not evidence yet.
    fn window(&self) -> Window {
        let spread = candidate_spread_db(&self.candidates);
        let steady = spread.is_some_and(|spread| spread < STEADY_SPREAD_DB);
        let speech_frames = if steady {
            0
        } else {
            self.candidates.iter().flatten().count()
        };
        Window {
            steady,
            evidence: spread.is_some() && !steady,
            speech_share: u8::try_from(speech_frames * 100 / EVIDENCE_FRAMES).unwrap_or(100),
        }
    }

    fn push_candidate(&mut self, level: Option<f32>) {
        self.candidates.push_back(level);
        if self.candidates.len() > EVIDENCE_FRAMES {
            self.candidates.pop_front();
        }
    }
}

/// Verdict on the evidence window.
struct Window {
    steady: bool,
    evidence: bool,
    speech_share: u8,
}

fn percentile_20(values: &VecDeque<f32>) -> f32 {
    let mut values: Vec<f32> = values.iter().copied().collect();
    let index = (values.len() - 1) / 5;
    *values.select_nth_unstable_by(index, f32::total_cmp).1
}

/// 90th minus 10th percentile of the candidate levels, or `None` below the evidence size.
fn candidate_spread_db(candidates: &VecDeque<Option<f32>>) -> Option<f32> {
    let mut levels: Vec<f32> = candidates.iter().copied().flatten().collect();
    if levels.len() < EVIDENCE_MIN_SPEECH_FRAMES {
        return None;
    }
    levels.sort_by(f32::total_cmp);
    let last = levels.len() - 1;
    Some(levels[last * 9 / 10] - levels[last / 10])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(value: f32, count: usize) -> Vec<f32> {
        vec![value; FRAME_SAMPLES * count]
    }

    #[test]
    fn silence_warms_then_stays_quiet() {
        let mut vad = EnergyVad::default();
        let out = vad.push(&frames(0.001, FLOOR_WARMUP_FRAMES + 1));
        assert_eq!(out[0].quality, Quality::Unknown);
        assert!(!out.last().expect("frame").speech);
    }

    #[test]
    fn speech_like_burst_reaches_evidence() {
        let mut vad = EnergyVad::default();
        vad.push(&frames(0.001, FLOOR_WARMUP_FRAMES));
        let out = vad.push(&Signal::new(1).speech(0.001, 0.15, EVIDENCE_FRAMES));
        assert!(out.last().expect("frame").evidence);
    }

    #[test]
    fn clipping_is_low_quality_not_quiet() {
        let mut vad = EnergyVad::default();
        let out = vad.push(&frames(1.0, 1));
        assert_eq!(out[0].quality, Quality::Low);
    }

    #[test]
    fn speech_share_rolls_over_three_seconds() {
        let mut vad = EnergyVad::default();
        vad.push(&frames(0.001, FLOOR_WARMUP_FRAMES));
        // Levels 12 dB apart, so the burst is speech and not steady noise.
        let burst: Vec<f32> = (0..EVIDENCE_MIN_SPEECH_FRAMES)
            .flat_map(|n| frames(if n % 2 == 0 { 0.4 } else { 0.1 }, 1))
            .collect();
        let rising = vad.push(&burst);
        assert_eq!(rising[29].speech_share, 10);
        assert_eq!(rising[148].speech_share, 49);
        assert!(!rising[148].evidence);
        assert_eq!(rising[149].speech_share, 50);
        assert!(rising[149].evidence);

        // The burst stays in the window for 1.5 s of quiet, then leaves it frame by frame.
        let falling = vad.push(&frames(0.001, EVIDENCE_FRAMES));
        assert_eq!(falling[149].speech_share, 50);
        assert_eq!(falling[179].speech_share, 40);
        assert_eq!(falling[299].speech_share, 0);
    }

    #[test]
    fn steady_noise_has_no_speech_share() {
        let mut vad = EnergyVad::default();
        vad.push(&frames(0.001, FLOOR_WARMUP_FRAMES));
        let out = vad.push(&frames(0.1, EVIDENCE_FRAMES));
        assert_eq!(out[299].speech_share, 0);
    }

    #[test]
    fn sensitivity_sets_the_snr_margin() {
        let heard = |sensitivity, gain_db: f32| {
            let mut vad = EnergyVad::new(sensitivity);
            vad.push(&frames(0.001, FLOOR_WARMUP_FRAMES));
            vad.push(&frames(0.001 * 10.0_f32.powf(gain_db / 20.0), 1))[0].speech
        };
        let all = |gain_db| {
            [Sensitivity::High, Sensitivity::Normal, Sensitivity::Low]
                .map(|sensitivity| heard(sensitivity, gain_db))
        };
        assert_eq!(all(5.0), [false, false, false]);
        assert_eq!(all(7.5), [true, false, false]);
        assert_eq!(all(10.5), [true, true, false]);
        assert_eq!(all(13.0), [true, true, true]);
    }

    #[test]
    fn gap_clears_evidence() {
        let mut vad = EnergyVad::default();
        vad.push(&frames(0.001, FLOOR_WARMUP_FRAMES));
        let before = vad.push(&Signal::new(2).speech(0.001, 0.15, EVIDENCE_FRAMES));
        assert!(before.last().expect("frame").evidence);
        vad.gap();
        let out = vad.push(&frames(0.1, 1));
        assert!(!out[0].evidence);
    }

    #[test]
    fn noise_step_gives_no_evidence_and_trains_the_floor() {
        let mut signal = Signal::new(3);
        let mut vad = EnergyVad::default();
        vad.push(&signal.noise(QUIET, FLOOR_FRAMES));

        let mut adapted_after = None;
        let mut speech_frames = 0;
        for n in 1..=FLOOR_FRAMES {
            let frame = vad.push(&signal.noise(LOUD, 1))[0];
            assert!(!frame.evidence, "evidence {n} frames after the step");
            speech_frames += usize::from(frame.speech);
            if adapted_after.is_none() && floor_error_db(&vad, LOUD) < 1.0 {
                adapted_after = Some(n);
            }
        }
        let adapted_after = adapted_after.expect("floor reaches the new level");
        println!("floor adapted after {adapted_after} frames; {speech_frames} speech frames");
        // Only the onset, before the window can be judged, is still called speech.
        assert!(speech_frames < EVIDENCE_MIN_SPEECH_FRAMES);
        // 80% of a full 60 s floor must be replaced before its 20th percentile moves.
        assert!((4_800..=5_100).contains(&adapted_after));
    }

    #[test]
    fn speech_is_found_before_during_and_after_adaptation_and_after_step_down() {
        let mut signal = Signal::new(4);
        let mut vad = EnergyVad::default();

        vad.push(&signal.noise(QUIET, FLOOR_FRAMES));
        assert_burst_found(&mut vad, &mut signal, QUIET, "before the step");

        vad.push(&signal.noise(LOUD, EVIDENCE_FRAMES));
        assert!(
            floor_error_db(&vad, QUIET) < 1.0,
            "floor still at the old level"
        );
        assert_burst_found(&mut vad, &mut signal, LOUD, "right after the step");

        vad.push(&signal.noise(LOUD, FLOOR_FRAMES));
        assert!(floor_error_db(&vad, LOUD) < 1.0, "floor at the new level");
        assert_burst_found(&mut vad, &mut signal, LOUD, "after adaptation");

        let out = vad.push(&signal.noise(QUIET, FLOOR_FRAMES));
        assert!(!out.last().expect("frame").evidence);
        assert!(floor_error_db(&vad, QUIET) < 1.0, "floor back down");
        assert_burst_found(&mut vad, &mut signal, QUIET, "after the step down");
    }

    #[test]
    fn steady_spread_separates_noise_from_speech_like_signals() {
        let mut signal = Signal::new(5);
        let noise = spread_range(&signal.noise(LOUD, 6_000), QUIET);
        let rumble = spread_range(&signal.rumble(LOUD, 6_000), QUIET);
        let speech = spread_range(&signal.speech(QUIET, SPEECH, 6_000), QUIET);
        let noisy_speech = spread_range(&signal.speech(LOUD, SPEECH, 6_000), LOUD);
        println!("spread dB (min, max) over 3 s windows, limit {STEADY_SPREAD_DB}:");
        println!("  white noise {noise:?}");
        println!("  low-pass rumble {rumble:?}");
        println!("  speech-like over quiet {speech:?}");
        println!("  speech-like over loud noise {noisy_speech:?}");
        assert!(noise.1 < STEADY_SPREAD_DB);
        assert!(rumble.1 < STEADY_SPREAD_DB);
        assert!(speech.0 > STEADY_SPREAD_DB);
        assert!(noisy_speech.0 > STEADY_SPREAD_DB);
    }

    const QUIET: f32 = 0.001;
    const LOUD: f32 = 0.01;
    const SPEECH: f32 = 0.15;

    fn floor_error_db(vad: &EnergyVad, rms: f32) -> f32 {
        (percentile_20(&vad.floor) - 20.0 * rms.log10()).abs()
    }

    fn assert_burst_found(vad: &mut EnergyVad, signal: &mut Signal, noise: f32, when: &str) {
        let out = vad.push(&signal.speech(noise, SPEECH, EVIDENCE_FRAMES));
        assert!(out.iter().any(|frame| frame.evidence), "missed {when}");
    }

    /// Smallest and largest candidate spread over every full window, for a fixed floor.
    fn spread_range(samples: &[f32], floor_rms: f32) -> (f32, f32) {
        let threshold = 20.0 * floor_rms.log10() + Sensitivity::Normal.margin_db();
        let (frames, _) = samples.as_chunks::<FRAME_SAMPLES>();
        let levels: Vec<Option<f32>> = frames
            .iter()
            .map(|frame| {
                let power = frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32;
                Some(10.0 * power.log10()).filter(|db| *db >= threshold)
            })
            .collect();
        let spreads: Vec<f32> = levels
            .windows(EVIDENCE_FRAMES)
            .filter_map(|window| candidate_spread_db(&window.iter().copied().collect()))
            .collect();
        assert!(!spreads.is_empty(), "no window has enough candidates");
        spreads
            .into_iter()
            .fold((f32::MAX, f32::MIN), |(min, max), spread| {
                (min.min(spread), max.max(spread))
            })
    }

    /// Deterministic test signals from a seeded xorshift generator.
    struct Signal {
        state: u64,
    }

    impl Signal {
        fn new(seed: u64) -> Self {
            Self {
                state: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15),
            }
        }

        /// Roughly Gaussian with unit variance (sum of 12 uniform values).
        fn gaussian(&mut self) -> f32 {
            let mut sum = -6.0;
            for _ in 0..12 {
                self.state ^= self.state << 13;
                self.state ^= self.state >> 7;
                self.state ^= self.state << 17;
                sum += (self.state >> 40) as f32 / (1_u64 << 24) as f32;
            }
            sum
        }

        fn noise(&mut self, rms: f32, count: usize) -> Vec<f32> {
            (0..count * FRAME_SAMPLES)
                .map(|_| rms * self.gaussian())
                .collect()
        }

        /// Noise through a one-pole 200 Hz low-pass, like a fan or a motor.
        fn rumble(&mut self, rms: f32, count: usize) -> Vec<f32> {
            let pole = (-std::f32::consts::TAU * 200.0 / SAMPLE_RATE as f32).exp();
            let gain = rms * (1.0 - pole * pole).sqrt();
            let mut last = 0.0;
            (0..count * FRAME_SAMPLES)
                .map(|_| {
                    last = pole * last + gain * self.gaussian();
                    last
                })
                .collect()
        }

        /// Noise with a 4 Hz syllable envelope, 20 dB deep, over background noise.
        fn speech(&mut self, noise: f32, peak: f32, count: usize) -> Vec<f32> {
            (0..count * FRAME_SAMPLES)
                .map(|n| {
                    let phase = std::f32::consts::TAU * 4.0 * n as f32 / SAMPLE_RATE as f32;
                    let envelope = 10.0_f32.powf(-0.5 * (1.0 - phase.cos()));
                    noise * self.gaussian() + peak * envelope * self.gaussian()
                })
                .collect()
        }
    }
}
