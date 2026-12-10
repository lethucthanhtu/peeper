//! Shared fixtures: a synthetic scene and sweeps recorded with their true poses.

// Included by test crates that already allow expect() in test code.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use camdeck_core::traits::PtzVelocity;
use camdeck_pano::geom::Pose;
use camdeck_pano::manifest::{Pulse, ScanManifest};
use camdeck_pano::synth::{FakePtzCamera, FakePtzConfig, Panorama, ViewOptions, write_scan};
use image::RgbImage;

pub fn scene() -> Arc<Panorama> {
    Arc::new(Panorama::generate(11, 3600, 1800))
}

pub fn camera(pano: &Arc<Panorama>, speed_error: f64, jitter: f64) -> FakePtzCamera {
    let mut config = FakePtzConfig::basic();
    config.speed_error = speed_error;
    config.jitter = jitter;
    config.view = ViewOptions {
        noise_sigma: 2.0,
        vignette: 0.15,
        gain: 1.0,
        seed: 4,
    };
    FakePtzCamera::new(pano.clone(), config)
}

/// One frame per entry of `holds_ms`: the first at the start pose, each next after a full-speed
/// pan pulse of that many milliseconds. Returns frames, the pulse before each and the true pose.
pub fn sweep(cam: &FakePtzCamera, holds_ms: &[u64]) -> (Vec<(RgbImage, Option<Pulse>)>, Vec<Pose>) {
    let mut frames = vec![(cam.frame(), None)];
    let mut truth = vec![cam.true_pose()];
    for &ms in holds_ms {
        cam.pulse(
            PtzVelocity {
                pan: 1.0,
                tilt: 0.0,
                zoom: 0.0,
            },
            Duration::from_millis(ms),
        );
        frames.push((
            cam.frame(),
            Some(Pulse {
                pan: 1.0,
                tilt: 0.0,
                millis: ms as u32,
            }),
        ));
        truth.push(cam.true_pose());
    }
    (frames, truth)
}

pub fn write(dir: &Path, frames: &[(RgbImage, Option<Pulse>)]) -> ScanManifest {
    write_scan(dir, frames, 60.0).expect("write scan")
}
