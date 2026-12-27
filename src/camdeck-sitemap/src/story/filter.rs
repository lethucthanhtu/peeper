//! The forward filter: where is a person who left through zone A and was not seen again?

use std::collections::{BTreeMap, BTreeSet};

use crate::story::{Likelihood, Node, RankedNode};
use crate::zones::ZoneId;

/// One learned route out of the exit zone.
pub(super) struct Route {
    /// Destination zone.
    pub zone: ZoneId,
    /// Share of the people leaving that arrive here, 0..1.
    pub share: f32,
    /// Share of those who take longer than the time elapsed, 0..1.
    pub survival: f32,
}

/// Mass the three sinks share at least, even when the routes explain everything.
const SINK_FLOOR: f32 = 0.1;
/// A node at or above this mass is the likely place.
pub const LIKELY_AT: f32 = 0.5;
/// A node below this mass is not shown.
pub const POSSIBLE_AT: f32 = 0.15;
/// Nodes shown at most.
pub(super) const SHOWN: usize = 3;

/// Posterior over nodes, summing to 1.
///
/// Closed form of a small forward filter: each route keeps its prior `share` times the chance
/// that the person is still on the way (`survival`); a route's mass is split equally between its
/// destination zone and the blind spots on the way. The sinks (left the site, went indoors,
/// standing still) share whatever the routes do not explain, at least [`SINK_FLOOR`], so a
/// person who is long overdue drifts to the sinks instead of staying in a blind spot.
pub(super) fn posterior(routes: &[Route], blind: &[u32]) -> Vec<(Node, f32)> {
    let mut mass: BTreeMap<Node, f32> = BTreeMap::new();
    let explained: f32 = routes.iter().map(|r| r.share.max(0.0)).sum();
    let sink = (1.0 - explained).max(SINK_FLOOR) / 3.0;
    for n in [Node::LeftSite, Node::Indoors, Node::StandingStill] {
        *mass.entry(n).or_default() += sink;
    }
    let spots: BTreeSet<u32> = blind.iter().copied().collect();
    for r in routes {
        let w = r.share.max(0.0) * r.survival.clamp(0.0, 1.0);
        let part = w / (1 + spots.len()) as f32;
        *mass.entry(Node::Zone(r.zone)).or_default() += part;
        for &s in &spots {
            *mass.entry(Node::BlindSpot(s)).or_default() += part;
        }
    }
    let total: f32 = mass.values().sum();
    mass.into_iter()
        .filter(|(_, m)| *m > 0.0)
        .map(|(n, m)| (n, m / total))
        .collect()
}

/// Turn a posterior share into its visible ordinal band.
pub fn band(share: f32) -> Option<Likelihood> {
    (share >= POSSIBLE_AT).then_some(if share >= LIKELY_AT {
        Likelihood::Likely
    } else {
        Likelihood::Possible
    })
}

/// Order every visible node by mass (ties by node order) and label each likelihood band.
pub(super) fn rank_all(post: &[(Node, f32)]) -> Vec<RankedNode> {
    let mut v = post.to_vec();
    v.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    v.into_iter()
        .filter_map(|(node, share)| {
            Some(RankedNode {
                node,
                share,
                band: band(share)?,
            })
        })
        .collect()
}

#[cfg(test)]
/// Keep the three nodes the compact story view can show.
pub(super) fn rank(post: &[(Node, f32)]) -> Vec<RankedNode> {
    rank_all(post).into_iter().take(SHOWN).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sum(p: &[(Node, f32)]) -> f32 {
        p.iter().map(|(_, m)| m).sum()
    }

    #[test]
    fn forward_filter_conserves_mass_with_sinks() {
        let cases: Vec<(Vec<Route>, Vec<u32>)> = vec![
            (vec![], vec![]),
            (
                vec![Route {
                    zone: ZoneId(2),
                    share: 1.0,
                    survival: 1.0,
                }],
                vec![],
            ),
            (
                vec![Route {
                    zone: ZoneId(2),
                    share: 1.0,
                    survival: 0.0,
                }],
                vec![7],
            ),
            (
                vec![
                    Route {
                        zone: ZoneId(2),
                        share: 0.6,
                        survival: 0.9,
                    },
                    Route {
                        zone: ZoneId(3),
                        share: 0.3,
                        survival: 0.2,
                    },
                ],
                vec![7, 8],
            ),
            (
                vec![Route {
                    zone: ZoneId(2),
                    share: 1.3,
                    survival: 0.5,
                }],
                vec![7, 7],
            ),
        ];
        for (routes, blind) in cases {
            let p = posterior(&routes, &blind);
            assert!((sum(&p) - 1.0).abs() < 1e-5, "sum {}", sum(&p));
            assert!(p.iter().all(|(_, m)| *m >= 0.0));
        }
    }

    #[test]
    fn sinks_always_keep_some_mass() {
        let r = [Route {
            zone: ZoneId(2),
            share: 1.0,
            survival: 1.0,
        }];
        let p = posterior(&r, &[]);
        let left = p
            .iter()
            .find(|(n, _)| *n == Node::LeftSite)
            .map(|(_, m)| *m)
            .unwrap_or(0.0);
        assert!(left > 0.02, "{left}");
    }

    #[test]
    fn rank_labels_ordinally() {
        let post = vec![
            (Node::Zone(ZoneId(2)), 0.6),
            (Node::LeftSite, 0.2),
            (Node::Indoors, 0.12),
            (Node::StandingStill, 0.08),
        ];
        let r = rank(&post);
        assert_eq!(r[0].node, Node::Zone(ZoneId(2)));
        assert_eq!(r[0].band, Likelihood::Likely);
        assert_eq!(r[1].node, Node::LeftSite);
        assert_eq!(r[1].band, Likelihood::Possible);
        let flat = vec![
            (Node::LeftSite, 0.34),
            (Node::Indoors, 0.33),
            (Node::StandingStill, 0.33),
        ];
        assert!(
            rank(&flat)
                .iter()
                .all(|ranked| ranked.band == Likelihood::Possible)
        );
    }
}
