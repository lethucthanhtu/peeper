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
/// Hypothesis: a 9 dB margin separates speech-like bursts from the learned floor.
const NORMAL_MARGIN_DB: f32 = 9.0;
/// Hypothesis: samples near full scale are low quality, never evidence of quiet.
const CLIPPED_PEAK: f32 = 0.99;
/// Hypothesis: 1.5 seconds of evidence in a three-second window is required.
const EVIDENCE_FRAMES: usize = 300;
const EVIDENCE_MIN_SPEECH_FRAMES: usize = 150;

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
    pub snr_db: Option<f32>,
    pub quality: Quality,
    pub evidence: bool,
}

/// Stateful 16 kHz mono energy VAD. It neither owns threads nor stores audio.
#[derive(Debug, Default)]
pub struct EnergyVad {
    partial: Vec<f32>,
    floor: VecDeque<f32>,
    evidence: VecDeque<bool>,
}

impl EnergyVad {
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
        self.evidence.clear();
    }

    fn analyze(&mut self, samples: &[f32]) -> Frame {
        let peak = samples
            .iter()
            .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
        if peak >= CLIPPED_PEAK {
            self.evidence.push_back(false);
            self.trim_evidence();
            return Frame {
                speech: false,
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
                snr_db: None,
                quality: Quality::Unknown,
                evidence: false,
            };
        }
        let floor = percentile_20(&self.floor);
        let snr_db = db - floor;
        let speech = snr_db >= NORMAL_MARGIN_DB;
        if !speech {
            self.floor.push_back(db);
            if self.floor.len() > FLOOR_FRAMES {
                self.floor.pop_front();
            }
        }
        self.evidence.push_back(speech);
        self.trim_evidence();
        let evidence =
            self.evidence.iter().filter(|&&frame| frame).count() >= EVIDENCE_MIN_SPEECH_FRAMES;
        Frame {
            speech,
            snr_db: Some(snr_db),
            quality: Quality::Good,
            evidence,
        }
    }

    fn trim_evidence(&mut self) {
        while self.evidence.len() > EVIDENCE_FRAMES {
            self.evidence.pop_front();
        }
    }
}

fn percentile_20(values: &VecDeque<f32>) -> f32 {
    let mut values: Vec<f32> = values.iter().copied().collect();
    values.sort_by(f32::total_cmp);
    values[(values.len() - 1) / 5]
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
        let out = vad.push(&frames(0.1, EVIDENCE_MIN_SPEECH_FRAMES));
        assert!(out.last().expect("frame").evidence);
    }

    #[test]
    fn clipping_is_low_quality_not_quiet() {
        let mut vad = EnergyVad::default();
        let out = vad.push(&frames(1.0, 1));
        assert_eq!(out[0].quality, Quality::Low);
    }

    #[test]
    fn gap_clears_evidence() {
        let mut vad = EnergyVad::default();
        vad.push(&frames(0.001, FLOOR_WARMUP_FRAMES));
        vad.push(&frames(0.1, EVIDENCE_MIN_SPEECH_FRAMES));
        vad.gap();
        let out = vad.push(&frames(0.1, 1));
        assert!(!out[0].evidence);
    }
}
