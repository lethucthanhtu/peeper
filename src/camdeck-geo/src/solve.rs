//! Pairwise camera placement from shared points and transits (task A4).

use crate::estimate::{Estimate, Source};
use evidence::link_of;
use link::{Link, trace};

mod evidence;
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
}

/// Places every camera in camera 0's frame (camera 0 at the origin, heading 0); `None` for a
/// camera with no chain of evidence back to camera 0.
///
/// Every usable piece of evidence is a link between two cameras. The cameras are placed by a
/// spanning tree grown from camera 0 that always adds the camera whose chained position
/// covariance is smallest, so shared points beat transits and short chains beat long ones.
/// Evidence about cameras out of range, about a camera and itself, or too thin to use is ignored.
pub fn solve_poses(
    cams: usize,
    evidence: &[(usize, usize, PairEvidence)],
) -> Vec<Option<Placement>> {
    // Links are stored in both directions: (from placed camera, to new camera, new into placed).
    let mut edges: Vec<(usize, usize, Link)> = Vec::new();
    for (a, b, ev) in evidence {
        if a == b || *a >= cams || *b >= cams {
            continue;
        }
        if let Some(link) = link_of(ev) {
            edges.push((*a, *b, link));
            edges.push((*b, *a, link.inverse()));
        }
    }
    let mut world: Vec<Option<Link>> = vec![None; cams];
    if cams > 0 {
        world[0] = Some(Link::anchor());
    }
    while let Some(next) = best_next(&world, &edges) {
        let (to, link) = next;
        world[to] = Some(link);
    }
    world
        .iter()
        .enumerate()
        .map(|(i, l)| l.as_ref().map(|l| placement(i, l)))
        .collect()
}

/// The unplaced camera reachable with the smallest position variance, with its world link.
fn best_next(world: &[Option<Link>], edges: &[(usize, usize, Link)]) -> Option<(usize, Link)> {
    edges
        .iter()
        .filter(|(from, to, _)| world[*from].is_some() && world[*to].is_none())
        .filter_map(|(from, to, rel)| world[*from].map(|w| (*to, w.then(rel))))
        .min_by(|a, b| trace(a.1.cov).total_cmp(&trace(b.1.cov)))
}

fn placement(index: usize, link: &Link) -> Placement {
    let c = link.cov;
    let source = if index == 0 {
        Source::Default
    } else {
        Source::Auto(link.method)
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
