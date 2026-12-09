use super::*;
use crate::estimate::{ConfidenceLabel, Method, Source};

/// Deterministic uniform generator so the fixtures never change.
struct Lcg(u64);

impl Lcg {
    /// Uniform in `[lo, hi)`.
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let unit = (self.0 >> 40) as f32 / (1u64 << 24) as f32;
        lo + (hi - lo) * unit
    }
}

fn camera(height_m: f32, tilt_deg: f32, roll_deg: f32) -> PinholeCamera {
    PinholeCamera {
        f_px: 1000.0,
        cx: 960.0,
        cy: 540.0,
        k1: 0.0,
        k2: 0.0,
        height_m,
        tilt_rad: tilt_deg.to_radians(),
        roll_rad: roll_deg.to_radians(),
    }
}

/// Pixel of the point `up_m` above the ground at ground position `g`.
fn project(cam: &PinholeCamera, g: [f32; 2], up_m: f32) -> [f32; 2] {
    let at_height = PinholeCamera {
        height_m: cam.height_m - up_m,
        ..*cam
    };
    at_height
        .ground_to_image(g)
        .expect("in front of the camera")
}

fn noisy(p: [f32; 2], noise_px: f32, rng: &mut Lcg) -> [f32; 2] {
    [
        p[0] + rng.range(-noise_px, noise_px),
        p[1] + rng.range(-noise_px, noise_px),
    ]
}

/// `n` vertical 2 m poles on the ground plus `outliers` random segments.
fn pole_lines(cam: &PinholeCamera, n: usize, outliers: usize, rng: &mut Lcg) -> Vec<Segment> {
    let mut lines: Vec<Segment> = (0..n)
        .map(|_| {
            let g = [rng.range(-8.0, 8.0), rng.range(6.0, 30.0)];
            Segment {
                a: noisy(project(cam, g, 0.0), 0.5, rng),
                b: noisy(project(cam, g, 2.0), 0.5, rng),
            }
        })
        .collect();
    for _ in 0..outliers {
        let a = [rng.range(0.0, 1920.0), rng.range(0.0, 1080.0)];
        let b = [a[0] + rng.range(60.0, 200.0), a[1] + rng.range(-20.0, 20.0)];
        lines.push(Segment { a, b });
    }
    lines
}

#[test]
fn tilt_from_synthetic_lines_within_1deg() {
    let cam = camera(3.1, 32.0, 2.0);
    let mut rng = Lcg(7);
    let lines = pole_lines(&cam, 38, 2, &mut rng);
    assert_eq!(lines.len(), 40);

    let (tilt, roll) = tilt_roll_from_lines(&lines, &cam).expect("vanishing point found");
    assert!(
        (tilt.value.to_degrees() - 32.0).abs() < 1.0,
        "{}",
        tilt.value.to_degrees()
    );
    assert!(
        (roll.value.to_degrees() - 2.0).abs() < 1.0,
        "{}",
        roll.value.to_degrees()
    );
    assert_eq!(tilt.source, Source::Auto(Method::VanishingPoint));
    assert_eq!(roll.source, Source::Auto(Method::VanishingPoint));
    assert!(tilt.cov.is_finite() && tilt.cov > 0.0);
    assert_ne!(tilt.label(), ConfidenceLabel::Rough);
}

#[test]
fn negative_roll_keeps_its_sign() {
    let cam = camera(3.1, 20.0, -5.0);
    let mut rng = Lcg(11);
    let lines = pole_lines(&cam, 30, 0, &mut rng);
    let (tilt, roll) = tilt_roll_from_lines(&lines, &cam).expect("vanishing point found");
    assert!((tilt.value.to_degrees() - 20.0).abs() < 1.0);
    assert!((roll.value.to_degrees() + 5.0).abs() < 1.0);
}

#[test]
fn the_camera_pose_is_not_an_input() {
    // The same lines with a camera that has the wrong tilt, roll and height give the same answer.
    let truth = camera(3.1, 32.0, 2.0);
    let mut rng = Lcg(7);
    let lines = pole_lines(&truth, 30, 0, &mut rng);
    let wrong = camera(9.0, 5.0, -20.0);
    let (tilt, _) = tilt_roll_from_lines(&lines, &wrong).expect("vanishing point found");
    assert!((tilt.value.to_degrees() - 32.0).abs() < 1.0);
}

#[test]
fn no_lines_returns_none() {
    let cam = camera(3.1, 32.0, 0.0);
    assert!(tilt_roll_from_lines(&[], &cam).is_none());

    // Too few segments, zero-length segments and a repeated segment fix no vanishing point.
    let pole = Segment {
        a: [900.0, 300.0],
        b: [910.0, 700.0],
    };
    assert!(tilt_roll_from_lines(&[pole, pole], &cam).is_none());
    assert!(tilt_roll_from_lines(&[pole; 5], &cam).is_none());
    let dots = [Segment {
        a: [5.0, 5.0],
        b: [5.0, 5.0],
    }; 6];
    assert!(tilt_roll_from_lines(&dots, &cam).is_none());
    let nan = Segment {
        a: [f32::NAN, 0.0],
        b: pole.b,
    };
    assert!(tilt_roll_from_lines(&[nan; 4], &cam).is_none());
}

#[test]
fn tilt_error_2deg_gives_about_7m_at_25m() {
    // Spec 9.1: range error from tilt is about R^2 / h per radian, 25 m and 3 m give 7.3 m for 2
    // degrees. The exact figure is 5.7 m one way and 10.4 m the other because it is not linear.
    let cam = camera(3.0, 7.0, 0.0);
    let two_deg = 2.0_f32.to_radians();
    let over = ground_error_from_tilt_error_m(&cam, 25.0, two_deg).expect("projects");
    let under = ground_error_from_tilt_error_m(&cam, 25.0, -two_deg).expect("projects");
    assert!((5.0..=7.5).contains(&over), "{over}");
    assert!((9.0..=11.0).contains(&under), "{under}");
    let first_order = 25.0_f32.powi(2) / 3.0 * two_deg;
    assert!(over < first_order && first_order < under, "{first_order}");
    assert!((first_order - 7.0).abs() < 0.5, "{first_order}");
    assert_eq!(ground_error_from_tilt_error_m(&cam, 25.0, f32::NAN), None);
}

/// People of varying height standing on the ground, as (foot, head) pixels.
fn people(
    cam: &PinholeCamera,
    n: usize,
    noise_px: f32,
    rng: &mut Lcg,
) -> Vec<([f32; 2], [f32; 2])> {
    (0..n)
        .map(|_| {
            let g = [rng.range(-6.0, 6.0), rng.range(5.0, 20.0)];
            let height = rng.range(1.55, 1.85);
            (
                noisy(project(cam, g, 0.0), noise_px, rng),
                noisy(project(cam, g, height), noise_px, rng),
            )
        })
        .collect()
}

#[test]
fn height_from_20_people_within_10pct() {
    let truth = camera(3.1, 30.0, 0.0);
    let mut rng = Lcg(3);
    let seen = people(&truth, 20, 2.0, &mut rng);
    // The caller's height is a placeholder: only focal length, tilt and roll matter.
    let guess = PinholeCamera {
        height_m: 1.0,
        ..truth
    };
    let h = height_from_people(&guess, &seen).expect("height found");
    assert!((h.value - 3.1).abs() / 3.1 < 0.10, "{}", h.value);
    assert_eq!(h.source, Source::Auto(Method::PersonHeight));
    assert_ne!(h.label(), ConfidenceLabel::Rough);
}

#[test]
fn height_from_1_person_is_rough() {
    let truth = camera(3.1, 30.0, 0.0);
    let one = [(
        project(&truth, [1.0, 10.0], 0.0),
        project(&truth, [1.0, 10.0], 1.7),
    )];
    let h = height_from_people(&truth, &one).expect("height found");
    assert!((h.value - 3.1).abs() / 3.1 < 0.10, "{}", h.value);
    assert_eq!(h.label(), ConfidenceLabel::Rough);
    assert!(h.relative_sigma() > 0.3);

    // More people tighten it.
    let mut rng = Lcg(5);
    let few = people(&truth, 5, 1.0, &mut rng);
    let h5 = height_from_people(&truth, &few).expect("height found");
    assert!(h5.cov < h.cov);
}

#[test]
fn people_who_cannot_be_standing_are_ignored() {
    let truth = camera(3.1, 30.0, 0.0);
    assert!(height_from_people(&truth, &[]).is_none());

    let foot = project(&truth, [0.0, 10.0], 0.0);
    // Head below the foot, head on the foot, head above the horizon, non-finite pixel.
    let bad = [
        (foot, [foot[0], foot[1] + 50.0]),
        (foot, foot),
        (foot, [foot[0], -5000.0]),
        (foot, [f32::NAN, 1.0]),
    ];
    assert!(height_from_people(&truth, &bad).is_none());

    // A wild detection among good ones does not move the answer.
    let mut rng = Lcg(9);
    let mut seen = people(&truth, 12, 1.0, &mut rng);
    let clean = height_from_people(&truth, &seen).expect("height found");
    seen.push((foot, [foot[0], foot[1] - 5.0]));
    let with_wild = height_from_people(&truth, &seen).expect("height found");
    assert!((with_wild.value - clean.value).abs() / clean.value < 0.05);
}
