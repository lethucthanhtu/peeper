//! One synthetic yard with its walkers: the detections the cameras produce, frame by frame.

use camdeck_geo::synth::{self, SynthDetection, Yard};

/// Image size the synthetic cameras use, pixels.
pub const IMAGE_PX: [f32; 2] = [1280.0, 720.0];

/// Mean time between two walkers starting, seconds, unless the command line says otherwise.
pub const DEFAULT_SPACING_S: f32 = 150.0;

/// Size of the simulation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    /// People walking the route once each.
    pub walkers: usize,
    /// Detector frames per second.
    pub fps: f32,
    /// Seconds in which walkers start (they start in the first half) and are filmed.
    pub secs: f32,
}

impl Config {
    /// `walkers` people who start about `spacing_s` apart on average: they start in the first
    /// half of the filmed time, so the route (about 80 s) holds few people at once when the
    /// spacing is large and several when it is small.
    pub fn new(walkers: usize, spacing_s: f32) -> Self {
        Self {
            walkers,
            fps: 4.0,
            secs: (walkers as f32 * spacing_s * 2.0).max(120.0),
        }
    }
}

/// The yard, what its cameras detected, and the frame clock.
pub struct Scenario {
    /// The generated yard with its truth.
    pub yard: Yard,
    /// Frames per second.
    pub fps: f32,
    detections: Vec<SynthDetection>,
    /// `starts[i]` is the first detection of frame `i`; one extra entry closes the last frame.
    starts: Vec<usize>,
}

impl Scenario {
    /// Generates the yard for `seed` and walks `config.walkers` people through it.
    pub fn new(seed: u64, config: &Config) -> Self {
        Self::with_yard(synth::yard(seed), seed, config)
    }

    /// Walks `config.walkers` people through `yard`; `seed` drives the walkers.
    pub fn with_yard(yard: Yard, seed: u64, config: &Config) -> Self {
        let detections = synth::walk(&yard, config.walkers, config.fps, config.secs, seed);
        let last = detections.iter().map(|d| frame_of(d.t_s, config.fps)).max();
        let frames = last.map_or(0, |l| l + 1);
        let mut starts = vec![detections.len(); frames + 1];
        for (i, d) in detections.iter().enumerate().rev() {
            starts[frame_of(d.t_s, config.fps)] = i;
        }
        for f in (0..frames).rev() {
            starts[f] = starts[f].min(starts[f + 1]);
        }
        Self {
            yard,
            fps: config.fps,
            detections,
            starts,
        }
    }

    /// Number of frames with a detection or before one.
    pub fn frames(&self) -> usize {
        self.starts.len() - 1
    }

    /// The detections of frame `i`, ordered by camera.
    pub fn frame(&self, i: usize) -> &[SynthDetection] {
        &self.detections[self.starts[i]..self.starts[i + 1]]
    }

    /// Time of frame `i` in seconds.
    pub fn time(&self, i: usize) -> f32 {
        i as f32 / self.fps
    }

    /// Number of cameras in the yard.
    pub fn cameras(&self) -> usize {
        self.yard.cameras.len()
    }

    /// Simulated time in hours.
    pub fn hours(&self) -> f64 {
        self.frames() as f64 / f64::from(self.fps) / 3600.0
    }
}

fn frame_of(t_s: f32, fps: f32) -> usize {
    (t_s * fps).round().max(0.0) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_partition_the_detections() {
        let s = Scenario::new(2, &Config::new(6, DEFAULT_SPACING_S));
        let total: usize = (0..s.frames()).map(|i| s.frame(i).len()).sum();
        assert_eq!(total, s.detections.len());
        assert!(total > 0);
        for i in 0..s.frames() {
            for d in s.frame(i) {
                assert_eq!(frame_of(d.t_s, s.fps), i);
            }
        }
    }
}
