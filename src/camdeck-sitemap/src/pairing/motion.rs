//! Hand-offs as motion: where and how fast a person left one camera and entered the next.

use camdeck_geo::solve::{self, PairEvidence};

/// Slowest walk, metres per second, that still says which way the person went.
const MIN_SPEED: f32 = 0.3;
/// Fastest plausible walk or run, metres per second.
const MAX_SPEED: f32 = 3.0;
/// Most a person's speed changes across a hand-off (ratio of the faster to the slower).
const MAX_SPEED_RATIO: f32 = 1.6;
/// Turns further apart than this disagree, radians (20 degrees).
const TURN_TOLERANCE: f32 = 0.35;
/// Shifts further apart than this disagree, metres, before the allowance for walking unseen.
const SHIFT_TOLERANCE_M: f32 = 2.0;
/// Extra shift tolerance per metre walked unseen: nobody walks a gap perfectly straight.
const SHIFT_PER_M: f32 = 0.5;
/// Least spread of one hand-off's shift, metres: nobody walks a gap exactly as assumed.
const SHIFT_FLOOR_M: f32 = 1.0;
/// Least spread of one hand-off's turn, radians (about 6 degrees).
const TURN_FLOOR: f32 = 0.1;

/// A person's ground position and velocity at one end of a track, in that camera's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    /// Foot point on the ground, metres.
    pub foot: [f32; 2],
    /// Velocity, metres per second.
    pub velocity: [f32; 2],
}

/// Where one hand-off puts the second camera in the first one's frame, assuming the person walked
/// straight on at the mean of the two speeds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hypothesis {
    /// Heading of the second camera in the first one's frame, radians (0 = +y, clockwise).
    pub yaw: f32,
    /// Position of the second camera in the first one's frame, metres.
    pub shift: [f32; 2],
    /// Metres walked unseen.
    pub reach: f32,
    /// Halfway along the unseen walk, in the second camera's frame: where an unseen bend most
    /// likely was, so the point a corrected heading turns the camera about
    /// (see `PairEvidence::Offset::pivot`).
    pub bend: [f32; 2],
}

/// The turn and shift one hand-off gives: `exit` in the first camera, `entry` in the second,
/// `gap_s` seconds apart. `None` when the hand-off is impossible: time ran backwards, someone
/// stood still, or the speed changed too much.
pub fn transit_hypothesis(exit: &Motion, entry: &Motion, gap_s: f32) -> Option<Hypothesis> {
    let (va, vb) = (exit.velocity, entry.velocity);
    let (sa, sb) = (va[0].hypot(va[1]), vb[0].hypot(vb[1]));
    let plausible = |s: f32| (MIN_SPEED..=MAX_SPEED).contains(&s);
    if !(gap_s.is_finite() && gap_s >= 0.0 && plausible(sa) && plausible(sb))
        || sa.max(sb) > MAX_SPEED_RATIO * sa.min(sb)
    {
        return None;
    }
    let yaw = wrap(va[0].atan2(va[1]) - vb[0].atan2(vb[1]));
    let reach = 0.5 * (sa + sb) * gap_s;
    let ahead = [
        exit.foot[0] + va[0] / sa * reach,
        exit.foot[1] + va[1] / sa * reach,
    ];
    let seen = rotate(entry.foot, yaw);
    Some(Hypothesis {
        yaw,
        shift: [ahead[0] - seen[0], ahead[1] - seen[1]],
        reach,
        bend: [
            entry.foot[0] - vb[0] / sb * reach / 2.0,
            entry.foot[1] - vb[1] / sb * reach / 2.0,
        ],
    })
}

/// Indices of the largest group of hypotheses that agree with one of them on turn and shift.
pub fn consensus(all: &[Hypothesis]) -> Vec<usize> {
    let group = |seed: &Hypothesis| -> Vec<usize> {
        (0..all.len()).filter(|&k| agree(seed, &all[k])).collect()
    };
    all.iter()
        .map(group)
        .max_by_key(Vec::len)
        .unwrap_or_default()
}

/// The pose of the second camera that the hand-offs `keep` (indices into `all`, usually from
/// [`consensus`]) agree on: their mean turn and shift, with the uncertainty of that mean.
/// `None` when `keep` names none of them.
pub fn agreed_offset(all: &[Hypothesis], keep: &[usize]) -> Option<PairEvidence> {
    let kept: Vec<&Hypothesis> = keep.iter().filter_map(|&i| all.get(i)).collect();
    if kept.is_empty() {
        return None;
    }
    let n = kept.len() as f32;
    let (s, c) = kept
        .iter()
        .fold((0.0, 0.0), |(s, c), h| (s + h.yaw.sin(), c + h.yaw.cos()));
    let yaw = s.atan2(c);
    let shift = [
        kept.iter().map(|h| h.shift[0]).sum::<f32>() / n,
        kept.iter().map(|h| h.shift[1]).sum::<f32>() / n,
    ];
    let pivot = [
        kept.iter().map(|h| h.bend[0]).sum::<f32>() / n,
        kept.iter().map(|h| h.bend[1]).sum::<f32>() / n,
    ];
    let dof = (n - 1.0).max(1.0);
    // Per coordinate, so the squared distance is split over two axes.
    let shift_spread = kept
        .iter()
        .map(|h| (h.shift[0] - shift[0]).powi(2) + (h.shift[1] - shift[1]).powi(2))
        .sum::<f32>()
        / (2.0 * dof);
    let turn_spread = kept.iter().map(|h| wrap(h.yaw - yaw).powi(2)).sum::<f32>() / dof;
    Some(PairEvidence::Offset {
        shift,
        yaw,
        shift_var: shift_spread.max(SHIFT_FLOOR_M * SHIFT_FLOOR_M) / n,
        yaw_var: turn_spread.max(TURN_FLOOR * TURN_FLOOR) / n,
        pivot,
    })
}

fn agree(a: &Hypothesis, b: &Hypothesis) -> bool {
    let apart = (a.shift[0] - b.shift[0]).hypot(a.shift[1] - b.shift[1]);
    let allowed = SHIFT_TOLERANCE_M + SHIFT_PER_M * 0.5 * (a.reach + b.reach);
    wrap(a.yaw - b.yaw).abs() <= TURN_TOLERANCE && apart <= allowed
}

/// Rotation by `yaw` (clockwise positive), the convention of `camdeck_geo::solve`.
fn rotate(v: [f32; 2], yaw: f32) -> [f32; 2] {
    let r = solve::rotate([f64::from(v[0]), f64::from(v[1])], f64::from(yaw));
    [r[0] as f32, r[1] as f32]
}

/// Wraps an angle to `(-pi, pi]`.
fn wrap(a: f32) -> f32 {
    solve::wrap(f64::from(a)) as f32
}
