//! I gates of inside/outside with the sky cue (ADR-0078 section 5c, window-sky row): clean
//! held-out cases, each rendered by the image fixture (M2D-32) as a 364 x 180 notification JPEG,
//! read back and measured by the app's own sky share, then given to the product's mount guess
//! with and without it.

use camdeck_app::composition::sitemap::sky_share;
use camdeck_geo::synth::{CaseLabel, ContainmentCase, Decision};
use camdeck_pano::fixture::{FixtureError, Light, Place, Shot, notification_jpeg};

use super::gate::{Class, Gate, Goal, Measure, Sample, Stat};
use super::inside_out::{Cases, pct};
use super::product;

/// Rendered inside cases with a window showing sky: half of all rendered cases (5c).
const WINDOW_SKY: usize = 100;
/// Rendered inside cases with no window.
const INDOOR: usize = 50;
/// Rendered outside cases.
const OUTDOOR: usize = 50;

/// Why the I runner could not measure.
#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    /// The fixture could not encode a picture.
    #[error("fixture: {0}")]
    Fixture(#[from] FixtureError),
    /// A rendered picture could not be read back.
    #[error("decode: {0}")]
    Decode(#[from] image::ImageError),
}

/// `n` items of `items` at even steps (all of them when there are fewer).
fn spread<'a, T>(items: &[&'a T], n: usize) -> Vec<&'a T> {
    if items.len() <= n {
        return items.to_vec();
    }
    (0..n).map(|i| items[i * items.len() / n]).collect()
}

/// One rendered case.
struct Rendered<'a> {
    case: &'a ContainmentCase,
    place: Place,
    sky: Option<f32>,
}

/// The window-sky rows on the clean cases of `cases`.
pub fn gates(cases: &Cases) -> Result<Vec<(Gate, Measure)>, ImageError> {
    let rendered = render_all(&cases.clean)?;
    Ok(vec![not_worse(&rendered), sky_alone(&rendered)])
}

/// Picks the cases to render, spread evenly over the held-out seeds, and renders them,
/// alternating day and night.
fn render_all(clean: &[ContainmentCase]) -> Result<Vec<Rendered<'_>>, ImageError> {
    let labelled = |label| {
        clean
            .iter()
            .filter(|c| c.label == label)
            .collect::<Vec<_>>()
    };
    let inside = spread(&labelled(CaseLabel::Inside), WINDOW_SKY + INDOOR);
    let outside = spread(&labelled(CaseLabel::Outside), OUTDOOR);
    // Every third inside pick has no window, so both inside places cover every seed range.
    let picks = inside
        .into_iter()
        .enumerate()
        .map(|(i, c)| {
            let place = if i % 3 == 2 {
                Place::Indoor
            } else {
                Place::IndoorWindowSky
            };
            (c, place)
        })
        .chain(outside.into_iter().map(|c| (c, Place::Outdoor)));
    picks
        .enumerate()
        .map(|(i, (case, place))| {
            let shot = Shot {
                seed: case.seed ^ ((case.camera as u64) << 32) ^ case.replicate as u64,
                place,
                light: if i % 2 == 0 { Light::Day } else { Light::Night },
                yaw_deg: (case.camera * 37 % 360) as f64,
            };
            let img = image::load_from_memory(&notification_jpeg(&shot)?)?.to_rgb8();
            Ok(Rendered {
                case,
                place,
                sky: sky_share(&img),
            })
        })
        .collect()
}

/// +1 right, 0 undecided, -1 wrong.
fn score(case: &ContainmentCase, d: Decision) -> f64 {
    match case.right(d) {
        Some(true) => 1.0,
        Some(false) => -1.0,
        None => 0.0,
    }
}

/// The sky cue added to the footprint cue is not worse than the footprint cue alone: the paired
/// score difference must not drop below 0.
fn not_worse(rendered: &[Rendered]) -> (Gate, Measure) {
    let mut sample = Sample::default();
    let (mut window, mut right) = ([0usize; 2], [0usize; 2]);
    for r in rendered {
        let alone = product::decide(r.case, None);
        let with = product::decide(r.case, r.sky);
        sample
            .values
            .push(score(r.case, with) - score(r.case, alone));
        sample.asked += 1;
        sample.abstained += usize::from(with == Decision::Undecided);
        if r.place == Place::IndoorWindowSky {
            for (k, d) in [alone, with].into_iter().enumerate() {
                let ok = r.case.right(d);
                window[k] += usize::from(ok.is_some());
                right[k] += usize::from(ok == Some(true));
            }
        }
    }
    let baseline = format!(
        "window-sky {:.0}% footprint, {:.0}% with sky (earlier 53%)",
        pct(right[0], window[0]),
        pct(right[1], window[1])
    );
    let gate = Gate {
        abstain_cap: Some(0.20),
        min_n: WINDOW_SKY + INDOOR + OUTDOOR,
        baseline,
        ..Gate::new(
            Class::I,
            "inside/outside with sky, not worse than footprint (score)",
            Stat::Mean,
            Goal::AtLeast(0.0),
            "S5",
        )
    };
    (gate, Measure::Sample(sample))
}

/// The sky cue alone, with no footprint, never decides: 1 for each case left undecided.
fn sky_alone(rendered: &[Rendered]) -> (Gate, Measure) {
    let values = rendered
        .iter()
        .map(|r| {
            let bare = ContainmentCase {
                footprints: Vec::new(),
                ..r.case.clone()
            };
            f64::from(u8::from(
                product::decide(&bare, r.sky) == Decision::Undecided,
            ))
        })
        .collect();
    let gate = Gate {
        min_n: WINDOW_SKY + INDOOR + OUTDOOR,
        baseline: "none".into(),
        ..Gate::new(
            Class::I,
            "sky alone never decides (share undecided)",
            Stat::Mean,
            Goal::AtLeast(1.0),
            "S5",
        )
    };
    (gate, Measure::Sample(Sample::of(values, 0)))
}
