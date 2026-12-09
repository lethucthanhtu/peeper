//! Camera calibration from the synthetic poles and people, and its error against the truth.

use camdeck_geo::PinholeCamera;
use camdeck_geo::calib::{self, Segment};
use camdeck_geo::synth::{self, Yard};

use crate::noise::{Noise, PERSON_OUTLIER_EVERY, POLE_OUTLIER_EVERY};

/// Mounting height assumed before the people have been measured; `height_from_people` ignores it.
const PLACEHOLDER_HEIGHT_M: f32 = 3.0;

/// A standing person as `(foot, head)` pixels.
type FootHead = ([f32; 2], [f32; 2]);

/// The estimate for one camera and how far it is off.
#[derive(Debug)]
pub struct CamCalib {
    /// The camera with estimated tilt, roll and height and the true lens (focal length, centre
    /// and distortion are taken as known); `None` when a step had too little to work with.
    pub camera: Option<PinholeCamera>,
    /// Tilt error in degrees.
    pub tilt_deg: Option<f64>,
    /// Roll error in degrees.
    pub roll_deg: Option<f64>,
    /// Height error in percent of the true height.
    pub height_pct: Option<f64>,
    /// Error of the ground scale in percent: how far the estimated camera's ground distances
    /// from the camera are off on average, over the feet of the sample people.
    pub scale_pct: Option<f64>,
}

/// Calibrates every camera of `yard` from noisy, partly spoiled inputs.
pub fn calibrate(yard: &Yard) -> Vec<CamCalib> {
    (0..yard.cameras.len()).map(|c| one(yard, c)).collect()
}

fn one(yard: &Yard, cam: usize) -> CamCalib {
    let truth = yard.cameras[cam].0;
    let (segments, people) = noisy_inputs(yard, cam);
    let mut out = CamCalib {
        camera: None,
        tilt_deg: None,
        roll_deg: None,
        height_pct: None,
        scale_pct: None,
    };
    let start = PinholeCamera {
        height_m: PLACEHOLDER_HEIGHT_M,
        ..truth
    };
    let Some((tilt, roll)) = calib::tilt_roll_from_lines(&segments, &start) else {
        return out;
    };
    out.tilt_deg = Some(f64::from((tilt.value - truth.tilt_rad).abs().to_degrees()));
    out.roll_deg = Some(f64::from((roll.value - truth.roll_rad).abs().to_degrees()));
    let tilted = PinholeCamera {
        tilt_rad: tilt.value,
        roll_rad: roll.value,
        ..start
    };
    let Some(height) = calib::height_from_people(&tilted, &people) else {
        return out;
    };
    out.height_pct = Some(f64::from(
        (height.value - truth.height_m).abs() / truth.height_m * 100.0,
    ));
    let estimated = PinholeCamera {
        height_m: height.value,
        ..tilted
    };
    out.scale_pct = scale_error_pct(&truth, &estimated, &people);
    out.camera = Some(estimated);
    out
}

/// The synthetic poles and people of camera `cam` with pixel noise, and every
/// `POLE_OUTLIER_EVERY`-th pole and `PERSON_OUTLIER_EVERY`-th person replaced or spoiled.
fn noisy_inputs(yard: &Yard, cam: usize) -> (Vec<Segment>, Vec<FootHead>) {
    let frame = synth::ground_frame(yard, cam);
    let mut noise = Noise::new(yard.seed ^ (cam as u64 + 1).wrapping_mul(0xA5A5));
    let segments = frame
        .lines
        .iter()
        .enumerate()
        .map(|(i, &(a, b))| {
            if i % POLE_OUTLIER_EVERY == POLE_OUTLIER_EVERY - 1 {
                let a = noise.point();
                let b = [
                    a[0] + noise.range(60.0, 200.0),
                    a[1] + noise.range(-20.0, 20.0),
                ];
                Segment { a, b }
            } else {
                Segment {
                    a: noise.jitter(a),
                    b: noise.jitter(b),
                }
            }
        })
        .collect();
    let people = frame
        .people
        .iter()
        .enumerate()
        .map(|(i, &(foot, head))| {
            let head = if i % PERSON_OUTLIER_EVERY == PERSON_OUTLIER_EVERY - 1 {
                [
                    head[0],
                    foot[1] - (foot[1] - head[1]) * noise.range(0.4, 1.8),
                ]
            } else {
                head
            };
            (noise.jitter(foot), noise.jitter(head))
        })
        .collect();
    (segments, people)
}

/// Mean ratio of estimated to true ground distance over the feet, minus one, in percent.
fn scale_error_pct(truth: &PinholeCamera, est: &PinholeCamera, people: &[FootHead]) -> Option<f64> {
    let ratios: Vec<f64> = people
        .iter()
        .filter_map(|(foot, _)| {
            let t = truth.image_to_ground(*foot)?;
            let e = est.image_to_ground(*foot)?;
            let tn = f64::from(t[0].hypot(t[1]));
            (tn > 0.5).then(|| f64::from(e[0].hypot(e[1])) / tn)
        })
        .collect();
    (!ratios.is_empty())
        .then(|| ((ratios.iter().sum::<f64>() / ratios.len() as f64) - 1.0).abs() * 100.0)
}
