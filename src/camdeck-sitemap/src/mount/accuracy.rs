//! How often the guess is right on a synthetic neighbourhood of cameras, and whether its
//! confidence means what it says. Run with `--nocapture` to see the numbers.

use serde_json::Map;

use super::tests::{at, house};
use super::*;
use crate::model::PoseBasis;

/// Trials per run; the generator is seeded, so the numbers are the same every run.
const TRIALS: usize = 4000;

/// A small seeded xorshift generator, so the test needs no crate and never changes.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next()
    }

    fn chance(&mut self, p: f32) -> bool {
        self.next() < p
    }

    fn normal(&mut self) -> f32 {
        let u = self.next().max(1e-6);
        let v = self.next();
        (-2.0 * u.ln()).sqrt() * (std::f32::consts::TAU * v).cos()
    }
}

/// One camera: whether it is really outdoors, and the guess the build and view would show.
fn trial(rng: &mut Rng) -> (bool, Option<Guess>) {
    let outdoor = rng.chance(0.5);
    let spatial = house(rng.range(0.4, 1.0));
    let truth = if outdoor {
        // Out from one of the four walls of the 10 m by 8 m house, often close to it.
        let d = if rng.chance(0.3) {
            rng.range(0.0, 0.5)
        } else {
            rng.range(0.5, 6.0)
        };
        match (rng.next() * 4.0) as u32 {
            0 => [-d, rng.range(0.0, 8.0)],
            1 => [10.0 + d, rng.range(0.0, 8.0)],
            2 => [rng.range(0.0, 10.0), -d],
            _ => [rng.range(0.0, 10.0), 8.0 + d],
        }
    } else {
        [rng.range(0.0, 10.0), rng.range(0.0, 8.0)]
    };
    let sigma = [0.3, 1.0, 3.0][(rng.next() * 3.0) as usize % 3];
    let seen = at(
        truth[0] + sigma * rng.normal(),
        truth[1] + sigma * rng.normal(),
        sigma,
    );
    let sky = match (outdoor, rng.chance(0.2)) {
        (_, true) => None,
        (true, _) if rng.chance(0.6) => Some(rng.range(0.1, 0.6)),
        (true, _) => Some(rng.range(0.0, 0.04)),
        (false, _) if rng.chance(0.1) => Some(rng.range(0.05, 0.2)),
        (false, _) => Some(rng.range(0.0, 0.02)),
    };
    let sketch = if rng.chance(0.5) {
        let right = rng.chance(0.9);
        let placement = match (outdoor == right, rng.chance(0.6)) {
            (true, true) => Sketch::Outside,
            (true, false) => Sketch::OnWall,
            (false, _) => Sketch::Inside,
        };
        SketchCue {
            placement,
            by_owner: true,
        }
    } else {
        SketchCue {
            placement: Sketch::Inside,
            by_owner: false,
        }
    };
    let built = guess(&spatial, &seen, Cues { sky });
    let stored = (built.mount != Mount::Unknown).then(|| MountEstimate {
        height_m: Estimate {
            value: 2.5,
            cov: 0.25,
            source: camdeck_geo::Source::Default,
        },
        tilt_deg: Estimate {
            value: 30.0,
            cov: 0.25,
            source: camdeck_geo::Source::Default,
        },
        mount: built.mount,
        confidence: built.confidence,
        basis: PoseBasis {
            xy: seen.value,
            yaw_deg: 0.0,
        },
        extra: Map::new(),
    });
    (outdoor, with_sketch(stored.as_ref(), Some(sketch)))
}

#[test]
fn the_guess_is_right_when_it_does_not_ask() {
    /// The 3D view asks below this confidence (`LOW_CONFIDENCE` in the app).
    const ASK_BELOW: f32 = 0.5;
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let (mut decided, mut right) = (0usize, 0usize);
    // Per confidence band: calls, right calls, summed promise `(1 + c) / 2`.
    let mut bands = [(0usize, 0usize, 0.0f32); 5];
    for _ in 0..TRIALS {
        let (outdoor, g) = trial(&mut rng);
        let Some(g) = g.filter(|g| g.mount != Mount::Unknown) else {
            continue;
        };
        let ok = (g.mount == Mount::Outdoor) == outdoor;
        let band = &mut bands[((g.confidence * 5.0) as usize).min(4)];
        band.0 += 1;
        band.1 += usize::from(ok);
        band.2 += (1.0 + g.confidence) / 2.0;
        if g.confidence >= ASK_BELOW {
            decided += 1;
            right += usize::from(ok);
        }
    }
    let share = decided as f32 / TRIALS as f32;
    let accuracy = right as f32 / decided.max(1) as f32;
    println!("mount guess on {TRIALS} synthetic cameras:");
    println!("  decided without asking: {:.1}%", share * 100.0);
    println!("  right among decided:    {:.1}%", accuracy * 100.0);
    for (i, (n, ok, promise)) in bands.iter().enumerate() {
        if *n > 0 {
            println!(
                "  confidence {:.1}-{:.1}: {n:4} calls, right {:.1}%, promised {:.1}%",
                i as f32 / 5.0,
                (i + 1) as f32 / 5.0,
                100.0 * *ok as f32 / *n as f32,
                100.0 * promise / *n as f32,
            );
        }
    }
    assert!(share >= 0.5, "decides too rarely: {share}");
    assert!(accuracy >= 0.9, "wrong too often: {accuracy}");
}
