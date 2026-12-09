//! The P0c cues on the engine's hand-offs before they reach the solver (ADR-0067): a hand-off
//! whose two looks differ is dropped, and of the rest only the largest group per camera pair that
//! agrees on one turn and shift of the second camera is kept. That group's mean turn and shift
//! is the camera pair's offset for the solver.

use std::collections::BTreeMap;

use camdeck_geo::PinholeCamera;
use camdeck_geo::solve::WeightedEvidence;
use camdeck_sitemap::pairing::{agreed_offset, consensus, same_person, transit_hypothesis};

use crate::evidence::{Handoff, MIN_TRANSIT_S, end_motion};
use crate::story_run::{Run, look};

/// Fewest agreeing hand-offs before a camera pair gets an offset.
const MIN_AGREED: usize = 3;

/// The hand-offs that survived the cues.
#[derive(Debug, Default)]
pub struct Cued {
    /// Hand-offs whose look matches and whose motion agrees with the rest of their camera pair.
    pub handoffs: Vec<Handoff>,
    /// Per ordered camera pair with enough agreeing hand-offs, the second camera's pose in the
    /// first one's frame, trusted by the share of the pair's hand-offs that agreed.
    pub offsets: Vec<WeightedEvidence>,
}

/// Applies the look veto (when `appearance` is on) and the motion consensus to `handoffs`.
pub fn cue(
    run: &Run,
    handoffs: &[Handoff],
    cams: &[Option<PinholeCamera>],
    appearance: bool,
) -> Cued {
    let mut groups: BTreeMap<(usize, usize), Vec<&Handoff>> = BTreeMap::new();
    for h in handoffs.iter().filter(|h| h.seconds >= MIN_TRANSIT_S) {
        let (from, to) = (&run.tracks[h.from], &run.tracks[h.to]);
        let (a, b) = (look(from.last_colour), look(to.first_colour));
        if same_person(a.as_ref(), b.as_ref(), appearance) {
            groups.entry((from.cam, to.cam)).or_default().push(h);
        }
    }
    let mut out = Cued::default();
    for ((a, b), hs) in groups {
        let hyps: Vec<(&Handoff, _)> = hs
            .iter()
            .filter_map(|h| {
                let exit = end_motion(&run.tracks[h.from], cams[a].as_ref(), false)?;
                let entry = end_motion(&run.tracks[h.to], cams[b].as_ref(), true)?;
                Some((*h, transit_hypothesis(&exit, &entry, h.seconds)?))
            })
            .collect();
        let all: Vec<_> = hyps.iter().map(|(_, y)| *y).collect();
        let keep = consensus(&all);
        if keep.is_empty() {
            continue;
        }
        out.handoffs.extend(keep.iter().map(|&i| *hyps[i].0));
        if keep.len() >= MIN_AGREED {
            let confidence = keep.len() as f32 / hs.len() as f32;
            out.offsets
                .extend(agreed_offset(&all, &keep).map(|evidence| WeightedEvidence {
                    a,
                    b,
                    evidence,
                    confidence,
                }));
        }
    }
    out
}

/// How many of `found` are true hand-offs (same ended and started track as one in `truth`).
pub fn true_count(found: &[Handoff], truth: &[Handoff]) -> usize {
    found
        .iter()
        .filter(|f| truth.iter().any(|t| t.from == f.from && t.to == f.to))
        .count()
}

#[cfg(test)]
mod tests;
