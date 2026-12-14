//! How often the guess is right on a synthetic neighbourhood of cameras, and whether its
//! confidence means what it says. Two sets are measured apart: a clean one that follows the
//! model the estimator assumes, and a hard one that breaks it on purpose (a missing or wrong
//! footprint, a camera on a wall, a window that shows sky, a camera with no real position). Both
//! go through the real path: [`fill`] on the build's cues, then [`apply_sketch`] on the view's.
//! Run with `--nocapture` to see the numbers.

use std::collections::BTreeMap;

use camdeck_geo::Source;

use super::tests::{at, cam, cues, house, mounts, site};
use super::*;

/// Trials per set; the generator is seeded, so the numbers are the same every run.
const TRIALS: usize = 4000;
/// The 3D view asks below this confidence.
const ASK_BELOW: f32 = super::ASK_BELOW;
/// Bands the decided calls (confidence from the ask line to 1) are split in.
const BANDS: usize = 4;
/// A band with at least this many calls must keep its promise.
const BAND_MIN_CALLS: usize = 30;
/// How far below its promise a band may fall, as a share of calls, on the clean set.
const CLEAN_SLACK: f32 = 0.10;
/// The same on the hard set, where every camera breaks the model the weights assume: no weight
/// can make the weakest calls (a single signal) keep a promise made for the clean world.
const HARD_SLACK: f32 = 0.16;
/// Every kind of case with at least [`BAND_MIN_CALLS`] decided calls must be right this often,
/// so a kind the model breaks cannot hide behind the slack of a band the other kinds fill.
const KIND_FLOOR: f32 = 0.5;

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

    fn pick(&mut self, n: usize) -> usize {
        ((self.next() * n as f32) as usize).min(n - 1)
    }

    fn normal(&mut self) -> f32 {
        let u = self.next().max(1e-6);
        let v = self.next();
        (-2.0 * u.ln()).sqrt() * (std::f32::consts::TAU * v).cos()
    }
}

/// One camera as the build and the view would see it.
struct Case {
    /// What the set breaks in this camera, or `clean`.
    kind: &'static str,
    outdoor: bool,
    spatial: Spatial,
    xy: Estimate<[f32; 2]>,
    sky: Option<f32>,
    sketch: SketchCue,
}

/// A position of the 10 m by 8 m house's neighbourhood, outdoors or in.
fn truth_at(rng: &mut Rng, outdoor: bool) -> [f32; 2] {
    if !outdoor {
        return [rng.range(0.0, 10.0), rng.range(0.0, 8.0)];
    }
    // Out from one of the four walls, often close to it.
    let d = if rng.chance(0.3) {
        rng.range(0.0, 0.5)
    } else {
        rng.range(0.5, 6.0)
    };
    match rng.pick(4) {
        0 => [-d, rng.range(0.0, 8.0)],
        1 => [10.0 + d, rng.range(0.0, 8.0)],
        2 => [rng.range(0.0, 10.0), -d],
        _ => [rng.range(0.0, 10.0), 8.0 + d],
    }
}

/// The position the build would measure for a camera really at `truth`.
fn measured(rng: &mut Rng, truth: [f32; 2]) -> Estimate<[f32; 2]> {
    let sigma = [0.3, 1.0, 3.0][rng.pick(3)];
    at(
        truth[0] + sigma * rng.normal(),
        truth[1] + sigma * rng.normal(),
        sigma,
    )
}

/// The share of sky the pictures of an ordinary camera show.
fn sky_of(rng: &mut Rng, outdoor: bool) -> Option<f32> {
    match (outdoor, rng.chance(0.2)) {
        (_, true) => None,
        (true, _) if rng.chance(0.6) => Some(rng.range(0.1, 0.6)),
        (true, _) => Some(rng.range(0.0, 0.04)),
        (false, _) if rng.chance(0.1) => Some(rng.range(0.05, 0.2)),
        (false, _) => Some(rng.range(0.0, 0.02)),
    }
}

/// The sketch of a camera: half of the time the owner placed it, right nine times in ten.
fn sketch_of(rng: &mut Rng, outdoor: bool, on_wall: f32) -> SketchCue {
    if !rng.chance(0.5) {
        return SketchCue {
            placement: Sketch::Inside,
            by_owner: false,
        };
    }
    let right = rng.chance(0.9);
    let placement = match (outdoor == right, rng.chance(on_wall)) {
        (_, true) if rng.chance(0.5) => Sketch::OnWall,
        (true, _) => Sketch::Outside,
        (false, _) => Sketch::Inside,
    };
    SketchCue {
        placement,
        by_owner: true,
    }
}

/// A camera that follows the model: a perfect footprint, a real position, honest cues.
fn clean(rng: &mut Rng) -> Case {
    let outdoor = rng.chance(0.5);
    let truth = truth_at(rng, outdoor);
    let xy = measured(rng, truth);
    Case {
        kind: "clean",
        outdoor,
        spatial: house(rng.range(0.4, 1.0)),
        xy,
        sky: sky_of(rng, outdoor),
        sketch: sketch_of(rng, outdoor, 0.4),
    }
}

/// A camera that breaks the model in one of five ways.
fn hard(rng: &mut Rng) -> Case {
    let mut case = clean(rng);
    match rng.pick(5) {
        // The build found no footprint at all.
        0 => {
            case.kind = "no footprint";
            case.spatial = Spatial::default();
        }
        // The footprint is confident but wrong: scaled and shifted; the truth is the real house.
        1 => {
            case.kind = "wrong footprint";
            let (scale, dx, dy) = (
                rng.range(0.6, 1.4),
                rng.range(2.0, 5.0),
                rng.range(-3.0, 3.0),
            );
            let wrong: Vec<[f32; 2]> = super::tests::HOUSE
                .iter()
                .map(|p| {
                    [
                        5.0 + (p[0] - 5.0) * scale + dx,
                        4.0 + (p[1] - 4.0) * scale + dy,
                    ]
                })
                .collect();
            case.spatial = Spatial {
                structures: vec![super::tests::building(&wrong, rng.range(0.6, 1.0))],
                ..Spatial::default()
            };
        }
        // Mounted on a wall of the house: on the outline, facing out or in.
        2 => {
            case.kind = "on a wall";
            let (x, y) = (rng.range(0.0, 10.0), rng.range(0.0, 8.0));
            let at_wall = [[x, 0.0], [x, 8.0], [0.0, y], [10.0, y]][rng.pick(4)];
            case.outdoor = rng.chance(0.5);
            case.xy = measured(rng, at_wall);
            case.sky = sky_of(rng, case.outdoor);
            case.sketch = sketch_of(rng, case.outdoor, 0.8);
        }
        // Indoors, behind a window that shows the sky.
        3 => {
            case.kind = "window shows sky";
            case.outdoor = false;
            let truth = truth_at(rng, false);
            case.xy = measured(rng, truth);
            case.sky = Some(rng.range(0.1, 0.3));
            case.sketch = sketch_of(rng, false, 0.4);
        }
        // Not linked to the others: the build left it at a made-up place, whatever the truth.
        _ => {
            case.kind = "unlinked";
            case.outdoor = rng.chance(0.5);
            case.xy = Estimate {
                value: [rng.range(-10.0, 30.0), rng.range(-10.0, 20.0)],
                cov: [[36.0, 0.0], [0.0, 36.0]],
                source: Source::Default,
            };
            case.sky = sky_of(rng, case.outdoor);
            case.sketch = sketch_of(rng, case.outdoor, 0.4);
        }
    }
    case
}

/// The guess the build and the view end with for `case`, or `None` when none is stored.
fn run(case: &Case) -> Option<Guess> {
    let mut site = site(&[("b", 0.0, 0.0)]);
    for pose in site.cameras.values_mut() {
        pose.xy = case.xy;
    }
    site.spatial = Some(case.spatial.clone());
    fill(&mut site, &cues(&[("b", Cues { sky: case.sky })]));
    let sketch = BTreeMap::from([(cam("b"), case.sketch)]);
    apply_sketch(&mut site, &sketch);
    mounts(&site).get(&cam("b")).map(|m| Guess {
        mount: m.mount.clone(),
        confidence: m.confidence,
    })
}

/// The numbers of one set.
struct Score {
    decided: usize,
    right: usize,
    /// Per confidence band above the ask line: calls, right calls, summed promise `(1 + c) / 2`.
    bands: [(usize, usize, f32); BANDS],
    /// Per kind of case: calls decided without asking, and right ones.
    kinds: BTreeMap<&'static str, (usize, usize)>,
}

impl Score {
    fn share(&self) -> f32 {
        self.decided as f32 / TRIALS as f32
    }

    fn accuracy(&self) -> f32 {
        self.right as f32 / self.decided.max(1) as f32
    }

    fn print(&self, name: &str) {
        println!("mount guess, {name} set, {TRIALS} synthetic cameras:");
        println!("  decided without asking: {:.1}%", self.share() * 100.0);
        println!("  right among decided:    {:.1}%", self.accuracy() * 100.0);
        for (kind, (n, ok)) in &self.kinds {
            println!(
                "  {kind:16} decided {n:4}, right {:.1}%",
                100.0 * *ok as f32 / *n as f32
            );
        }
        for (i, (n, ok, promise)) in self.bands.iter().enumerate() {
            if *n > 0 {
                println!(
                    "  confidence {:.2}-{:.2}: {n:4} calls, right {:.1}%, promised {:.1}%",
                    band_start(i),
                    band_start(i + 1),
                    100.0 * *ok as f32 / *n as f32,
                    100.0 * promise / *n as f32,
                );
            }
        }
    }

    /// Every band with enough calls is right as often as it says, within the slack.
    fn assert_calibrated(&self, name: &str, slack: f32) {
        for (i, (n, ok, promise)) in self.bands.iter().enumerate() {
            if *n >= BAND_MIN_CALLS {
                let (right, promised) = (*ok as f32 / *n as f32, promise / *n as f32);
                assert!(
                    right >= promised - slack,
                    "{name} set, band {i}: right {right:.3}, promised {promised:.3} on {n} calls"
                );
            }
        }
    }

    /// Every kind with enough decided calls is right at least [`KIND_FLOOR`] of the time.
    fn assert_kinds(&self, name: &str) {
        for (kind, (n, ok)) in &self.kinds {
            let right = *ok as f32 / *n as f32;
            assert!(
                *n < BAND_MIN_CALLS || right >= KIND_FLOOR,
                "{name} set, {kind}: right {right:.3} on {n} calls"
            );
        }
    }
}

/// Where band `i` starts.
fn band_start(i: usize) -> f32 {
    ASK_BELOW + (1.0 - ASK_BELOW) * i as f32 / BANDS as f32
}

fn score(seed: u64, make: fn(&mut Rng) -> Case) -> Score {
    let mut rng = Rng(seed);
    let mut score = Score {
        decided: 0,
        right: 0,
        bands: [(0, 0, 0.0); BANDS],
        kinds: BTreeMap::new(),
    };
    for _ in 0..TRIALS {
        let case = make(&mut rng);
        let Some(g) = run(&case).filter(|g| g.mount != Mount::Unknown) else {
            continue;
        };
        let ok = (g.mount == Mount::Outdoor) == case.outdoor;
        if g.confidence >= ASK_BELOW {
            let at = (g.confidence - ASK_BELOW) / (1.0 - ASK_BELOW);
            let band = &mut score.bands[((at * BANDS as f32) as usize).min(BANDS - 1)];
            band.0 += 1;
            band.1 += usize::from(ok);
            band.2 += (1.0 + g.confidence) / 2.0;
            score.decided += 1;
            score.right += usize::from(ok);
            let kind = score.kinds.entry(case.kind).or_default();
            kind.0 += 1;
            kind.1 += usize::from(ok);
        }
    }
    score
}

#[test]
fn the_guess_is_right_when_it_does_not_ask() {
    let clean = score(0x9E37_79B9_7F4A_7C15, clean);
    clean.print("clean");
    clean.assert_calibrated("clean", CLEAN_SLACK);
    clean.assert_kinds("clean");
    assert!(
        clean.share() >= 0.5,
        "decides too rarely: {}",
        clean.share()
    );
    assert!(
        clean.accuracy() >= 0.9,
        "wrong too often: {}",
        clean.accuracy()
    );
}

#[test]
fn the_guess_keeps_its_promise_when_the_model_is_broken() {
    let hard = score(0xD1B5_4A32_D192_ED03, hard);
    hard.print("hard");
    hard.assert_calibrated("hard", HARD_SLACK);
    hard.assert_kinds("hard");
    assert!(
        hard.accuracy() >= 0.78,
        "wrong too often: {}",
        hard.accuracy()
    );
}

#[test]
#[should_panic(expected = "weak kind")]
fn a_weak_kind_fails_even_when_every_band_keeps_its_promise() {
    let calls = 100;
    let score = Score {
        decided: 2 * calls,
        right: calls + calls * 2 / 5,
        bands: [
            (2 * calls, calls + calls * 2 / 5, 2.0 * calls as f32 * 0.85),
            (0, 0, 0.0),
            (0, 0, 0.0),
            (0, 0, 0.0),
        ],
        kinds: BTreeMap::from([
            ("strong kind", (calls, calls)),
            ("weak kind", (calls, calls * 2 / 5)),
        ]),
    };
    score.assert_calibrated("made up", HARD_SLACK);
    score.assert_kinds("made up");
}
