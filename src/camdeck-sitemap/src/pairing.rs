//! Which sighting in one camera is the same person as which sighting in another (ADR-0067).
//!
//! Two cues, both pure:
//! - **Look** ([`pair_seen`]): people two cameras see at the same moment are paired by their
//!   colour histograms, when the owner left appearance on. With appearance off (or a look
//!   missing) only the old rule is left: one person in each camera is one person.
//!   [`same_person`] applies the same look test to a hand-off between cameras.
//! - **Motion** ([`transit_hypothesis`], [`consensus`]): a person who left one camera and showed
//!   up in the next walked on at about the same speed, so the hand-off says how the second camera
//!   is turned and shifted. Impossible hand-offs (speed changed, time ran backwards) are dropped,
//!   and only the largest group of hand-offs that agree on one turn and shift is kept;
//!   [`agreed_offset`] turns that group into a pose the solver can use directly.
//!
//! Nothing here stores a histogram or a position: callers pass them in and get indices and a
//! confidence back.

use crate::appearance::Hist;

mod motion;

pub use motion::{Hypothesis, Motion, agreed_offset, consensus, transit_hypothesis};

/// Confidence of a pairing made only because each camera saw one person.
pub const LONE_CONFIDENCE: f32 = 0.5;
/// Least histogram similarity for two sightings to be one person.
const MIN_SIMILARITY: f32 = 0.6;
/// Least lead of the best match over the runner-up (both ways) in a crowd.
const MIN_MARGIN: f32 = 0.15;

/// Sighting `a` of the first camera and sighting `b` of the second are one person.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pairing {
    /// Index into the first camera's sightings.
    pub a: usize,
    /// Index into the second camera's sightings.
    pub b: usize,
    /// How far the pairing is trusted, `0 < confidence <= 1`.
    pub confidence: f32,
}

/// Pairs the people two cameras saw at the same moment. `a` and `b` hold each sighting's look
/// (`None` when no histogram was taken). `appearance` is the owner's setting: when off, looks are
/// ignored.
pub fn pair_seen(a: &[Option<&Hist>], b: &[Option<&Hist>], appearance: bool) -> Vec<Pairing> {
    match (appearance, all_looks(a), all_looks(b)) {
        (true, Some(la), Some(lb)) => by_look(&la, &lb),
        _ if a.len() == 1 && b.len() == 1 => vec![Pairing {
            a: 0,
            b: 0,
            confidence: LONE_CONFIDENCE,
        }],
        _ => Vec::new(),
    }
}

/// Whether a hand-off (`from` ended, `to` started) can be one person by their looks. With
/// appearance off or a look missing the look cannot tell, so the hand-off stands.
pub fn same_person(from: Option<&Hist>, to: Option<&Hist>, appearance: bool) -> bool {
    match (appearance, from, to) {
        (true, Some(a), Some(b)) => a.similarity(b) >= MIN_SIMILARITY,
        _ => true,
    }
}

/// Every look of `s`, or `None` when one is missing.
fn all_looks<'h>(s: &[Option<&'h Hist>]) -> Option<Vec<&'h Hist>> {
    s.iter().copied().collect()
}

/// Mutual best matches that are similar enough and clearly ahead of the runner-up.
fn by_look(a: &[&Hist], b: &[&Hist]) -> Vec<Pairing> {
    let sim: Vec<Vec<f32>> = a
        .iter()
        .map(|ha| b.iter().map(|hb| ha.similarity(hb)).collect())
        .collect();
    let mut out = Vec::new();
    for (i, row) in sim.iter().enumerate() {
        let Some((j, best)) = top(row.iter().copied()) else {
            continue;
        };
        let column = sim.iter().map(|r| r[j]);
        if top(column).map(|(k, _)| k) != Some(i) || best < MIN_SIMILARITY {
            continue;
        }
        let margin = lead(row.iter().copied(), j).min(lead(sim.iter().map(|r| r[j]), i));
        if margin < MIN_MARGIN {
            continue;
        }
        let lone = a.len() == 1 && b.len() == 1;
        // A lone pair that also looks alike beats both cues alone; in a crowd the look is all.
        let confidence = if lone {
            LONE_CONFIDENCE + (1.0 - LONE_CONFIDENCE) * best
        } else {
            best * margin.min(1.0)
        };
        out.push(Pairing {
            a: i,
            b: j,
            confidence: confidence.clamp(f32::EPSILON, 1.0),
        });
    }
    out
}

/// Index and value of the largest item.
fn top(v: impl Iterator<Item = f32>) -> Option<(usize, f32)> {
    v.enumerate().max_by(|x, y| x.1.total_cmp(&y.1))
}

/// How far item `at` leads every other item (itself when it is alone).
fn lead(v: impl Iterator<Item = f32>, at: usize) -> f32 {
    let items: Vec<f32> = v.collect();
    let runner_up = items
        .iter()
        .enumerate()
        .filter(|(k, _)| *k != at)
        .map(|(_, s)| *s)
        .fold(0.0_f32, f32::max);
    items.get(at).map_or(0.0, |best| best - runner_up)
}

#[cfg(test)]
mod tests;
