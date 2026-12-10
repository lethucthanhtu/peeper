//! Pairwise camera placement from shared points and transits (task A4).

use crate::estimate::{Estimate, Source};
use evidence::link_of;
use fuse::fuse;
pub use heading::{FixedHeading, Heading};
use heading::{owner_yaws, pinned};
use link::{Link, trace};
pub use link::{rotate, wrap};

mod evidence;
mod fuse;
mod heading;
mod link;
mod similarity;

/// Planar similarity mapping a camera's ground frame into another frame:
/// `p' = scale * R(yaw) * p + (tx, ty)`, where `R(yaw)` turns headings clockwise by `yaw`
/// (heading 0 is +y, heading pi/2 is +x).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Similarity2 {
    /// Translation x in metres.
    pub tx: f32,
    /// Translation y in metres.
    pub ty: f32,
    /// Rotation in radians (clockwise positive).
    pub yaw: f32,
    /// Uniform scale.
    pub scale: f32,
}

/// What links the ground frames of two cameras `a` and `b`.
#[derive(Clone, Debug, PartialEq)]
pub enum PairEvidence {
    /// Ground points seen by both cameras: `(point in a's frame, same point in b's frame)`.
    SharedPoints(Vec<([f32; 2], [f32; 2])>),
    /// People who left `a` and showed up in `b` later (headings in radians, 0 = +y, clockwise).
    Transit {
        /// Where the walkers left `a`'s view, in `a`'s frame.
        exit_a: [f32; 2],
        /// Their heading there, in `a`'s frame.
        dir_a: f32,
        /// Where they appeared in `b`'s view, in `b`'s frame.
        entry_b: [f32; 2],
        /// Their heading there, in `b`'s frame.
        dir_b: f32,
        /// Seconds each walker took between the exit and the entry.
        seconds: Vec<f32>,
    },
    /// `b`'s pose in `a`'s frame measured directly, for example from the hand-offs of walkers
    /// whose speed and heading were seen on both sides (`camdeck_sitemap::pairing`).
    Offset {
        /// Position of `b` in `a`'s frame, metres.
        shift: [f32; 2],
        /// Heading of `b` in `a`'s frame, radians (clockwise).
        yaw: f32,
        /// Variance of each coordinate of `shift`, square metres (must be above zero).
        shift_var: f32,
        /// Variance of `yaw`, square radians (must be above zero).
        yaw_var: f32,
        /// The point of `b`'s frame a heading set later turns `b` about: for a hand-off, halfway
        /// along the unseen walk, where a bend the cameras missed most likely was (the walk is
        /// right up to there); `[0.0, 0.0]` (`b` itself) when unknown.
        pivot: [f32; 2],
    },
}

/// Where the solve put one camera, in camera 0's ground frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// Camera position in metres with its 2x2 covariance.
    pub position: Estimate<[f32; 2]>,
    /// Camera heading in radians (clockwise from camera 0's +y).
    pub yaw: f32,
    /// Variance of `yaw`.
    pub yaw_var: f32,
    /// What the heading rests on; [`Heading::needs_owner`] flags a guessed one.
    pub heading: Heading,
}

/// Pairwise evidence with how far the pairing behind it is trusted.
#[derive(Clone, Debug, PartialEq)]
pub struct WeightedEvidence {
    /// One camera.
    pub a: usize,
    /// The other camera.
    pub b: usize,
    /// What links their frames.
    pub evidence: PairEvidence,
    /// Trust in the pairing, `0..=1`: the link's uncertainty is divided by it, so weak pairings
    /// count less and lose to firm ones when they disagree. Zero or less drops the evidence.
    pub confidence: f32,
}

/// Places every camera in camera 0's frame (camera 0 at the origin, heading 0); `None` for a
/// camera with no chain of evidence back to camera 0. Every piece of evidence is fully trusted;
/// see [`solve_weighted`].
pub fn solve_poses(
    cams: usize,
    evidence: &[(usize, usize, PairEvidence)],
) -> Vec<Option<Placement>> {
    let weighted: Vec<WeightedEvidence> = evidence
        .iter()
        .map(|(a, b, ev)| WeightedEvidence {
            a: *a,
            b: *b,
            evidence: ev.clone(),
            confidence: 1.0,
        })
        .collect();
    solve_weighted(cams, &weighted)
}

/// Places every camera in camera 0's frame from evidence weighted by trust.
///
/// Every usable piece of evidence is a link between two cameras. Cameras are placed one at a
/// time from camera 0, always the one whose placement is most certain. A camera linked to several
/// placed cameras gets one candidate placement per link; the candidates that agree with the
/// best-supported one are averaged by their information and the others are dropped as outliers,
/// so one wrong pairing cannot drag a camera away. Evidence about cameras out of range, about a
/// camera and itself, untrusted, or too thin to use is ignored.
pub fn solve_weighted(cams: usize, evidence: &[WeightedEvidence]) -> Vec<Option<Placement>> {
    solve_fixed(cams, evidence, &[])
}

/// [`solve_weighted`] with headings the owner set: each is a hard constraint, so the camera keeps
/// exactly that heading and every camera placed from it is turned with it. A fixed heading on
/// camera 0 turns the whole map. Headings for cameras out of range or not finite are ignored;
/// none moves a camera without a chain of evidence.
pub fn solve_fixed(
    cams: usize,
    evidence: &[WeightedEvidence],
    fixed: &[FixedHeading],
) -> Vec<Option<Placement>> {
    // Links are stored in both directions: (from placed camera, to new camera, new into placed).
    let mut edges: Vec<(usize, usize, Link)> = Vec::new();
    for w in evidence {
        let usable = w.a != w.b && w.a < cams && w.b < cams;
        if !usable || w.confidence.is_nan() || w.confidence <= 0.0 {
            continue;
        }
        if let Some(link) = link_of(&w.evidence) {
            let link = link.trusted(f64::from(w.confidence.min(1.0)));
            edges.push((w.a, w.b, link));
            edges.push((w.b, w.a, link.inverse()));
        }
    }
    let owner = owner_yaws(fixed, cams);
    let pin = |cam: usize, link: Link| match owner[cam] {
        Some(yaw) => pinned(link, yaw),
        None => link,
    };
    let mut world: Vec<Option<Link>> = vec![None; cams];
    if cams > 0 {
        world[0] = Some(pin(0, Link::anchor()));
    }
    while let Some((to, link)) = best_next(&world, &edges, &pin) {
        world[to] = Some(link);
    }
    world
        .iter()
        .enumerate()
        .map(|(i, l)| l.as_ref().map(|l| placement(i, l, owner[i].is_some())))
        .collect()
}

/// The unplaced camera whose fused placement is most certain, with that placement. `pin` applies
/// the owner's heading to each candidate before fusing, so links that only disagree on a heading
/// the owner settled still agree.
fn best_next(
    world: &[Option<Link>],
    edges: &[(usize, usize, Link)],
    pin: &impl Fn(usize, Link) -> Link,
) -> Option<(usize, Link)> {
    (0..world.len())
        .filter(|&to| world[to].is_none())
        .filter_map(|to| {
            let cands: Vec<Link> = edges
                .iter()
                .filter(|(_, t, _)| *t == to)
                .filter_map(|(from, _, rel)| world[*from].map(|w| pin(to, w.then(rel))))
                .collect();
            fuse(&cands).map(|l| (to, pin(to, l)))
        })
        .min_by(|a, b| trace(a.1.cov).total_cmp(&trace(b.1.cov)))
}

fn placement(index: usize, link: &Link, owner: bool) -> Placement {
    let c = link.cov;
    let source = if index == 0 {
        Source::Default
    } else {
        Source::Auto(link.method)
    };
    let heading = if owner {
        Heading::Owner
    } else if index == 0 {
        Heading::Reference
    } else if link.yaw_seen {
        Heading::Overlap
    } else {
        Heading::HandOff
    };
    Placement {
        position: Estimate {
            value: [link.t[0] as f32, link.t[1] as f32],
            cov: [
                [c[0][0] as f32, c[0][1] as f32],
                [c[1][0] as f32, c[1][1] as f32],
            ],
            source,
        },
        yaw: link.yaw as f32,
        yaw_var: link.yaw_var as f32,
        heading,
    }
}

/// Positions only: [`solve_poses`] without the headings.
pub fn solve_layout(
    cams: usize,
    evidence: &[(usize, usize, PairEvidence)],
) -> Vec<Option<Estimate<[f32; 2]>>> {
    solve_poses(cams, evidence)
        .into_iter()
        .map(|p| p.map(|p| p.position))
        .collect()
}

#[cfg(test)]
mod tests;
