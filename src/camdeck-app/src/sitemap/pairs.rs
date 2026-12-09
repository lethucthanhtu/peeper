//! Pairwise evidence for the solve from what two cameras saw at the same moment (spec 9.3).
//!
//! All cameras take still `n` at the same time. When two cameras each show exactly one person in
//! still `n`, the pair is taken as one person seen twice: their feet, projected onto each camera's
//! ground, are one point in two frames. A few such points that agree on one shift and turn make a
//! link; the solver (`camdeck_geo::solve`) does the agreeing and drops the rest. Cameras that do
//! not overlap give points that do not agree, so they get no link.
//!
//! The solver alone believes a pair when only 3 of its points agree, however many there are, and
//! a single-person guess pairs strangers often (the evaluation tool measures 18 % correct links
//! that way). So a pair is also required to agree on at least half of its points, which brings
//! the links to 100 % correct there.
//!
//! Transit evidence needs the live stories, which do not exist at build time, so it is not used
//! here.

use camdeck_geo::solve::{PairEvidence, Placement, solve_poses};
use camdeck_geo::{Method, Source};

use super::analysis::{CameraAnalysis, Sighting};

/// Fewest stills with one person in both cameras before the pair is offered to the solver.
const MIN_PAIRS: usize = 3;
/// Least distance, in metres, between the two farthest points of each frame. A person who
/// stood still gives points that fix the shift but not the turn.
const MIN_SPREAD_M: f32 = 1.0;

/// A shared point pair is an inlier when the placement maps it this close to its partner, metres.
pub const INLIER_M: f32 = 1.0;
/// Share of the points that must be inliers for a pair of cameras to be believed.
pub const MIN_INLIER_SHARE: f32 = 0.5;

/// Shared-point evidence for every pair of `cams` (indices into `cams`, first below second) that
/// has enough of it.
pub fn pair_evidence(cams: &[&CameraAnalysis]) -> Vec<(usize, usize, PairEvidence)> {
    let grounds: Vec<Vec<(u8, [f32; 2])>> = cams.iter().map(|c| ground_points(c)).collect();
    let mut out = Vec::new();
    for a in 0..cams.len() {
        for b in a + 1..cams.len() {
            let pairs = matched(&grounds[a], &grounds[b]);
            if pairs.len() >= MIN_PAIRS
                && spread(&pairs, 0) >= MIN_SPREAD_M
                && spread(&pairs, 1) >= MIN_SPREAD_M
                && agree(&pairs)
            {
                out.push((a, b, PairEvidence::SharedPoints(pairs)));
            }
        }
    }
    out
}

/// Whether the solver places a second camera from `pairs` and that placement maps at least
/// [`MIN_INLIER_SHARE`] of the points onto their partners.
pub fn agree(pairs: &[([f32; 2], [f32; 2])]) -> bool {
    let evidence = [(0, 1, PairEvidence::SharedPoints(pairs.to_vec()))];
    let Some(Some(p)) = solve_poses(2, &evidence).get(1).copied() else {
        return false;
    };
    p.position.source == Source::Auto(Method::SharedFeatures)
        && inlier_share(pairs, &p) >= MIN_INLIER_SHARE
}

/// Share of `pairs` whose second point, placed by `p`, lands within [`INLIER_M`] of the first.
pub fn inlier_share(pairs: &[([f32; 2], [f32; 2])], p: &Placement) -> f32 {
    let (s, c) = p.yaw.sin_cos();
    let inliers = pairs
        .iter()
        .filter(|(a, b)| {
            let x = c * b[0] + s * b[1] + p.position.value[0];
            let y = -s * b[0] + c * b[1] + p.position.value[1];
            (x - a[0]).hypot(y - a[1]) <= INLIER_M
        })
        .count();
    inliers as f32 / pairs.len().max(1) as f32
}

/// The sightings of `cam` as ground points in its own frame, keyed by still. Empty when the
/// camera model is unusable; a foot above the horizon is dropped.
fn ground_points(cam: &CameraAnalysis) -> Vec<(u8, [f32; 2])> {
    let Some(pinhole) = cam.pinhole() else {
        return Vec::new();
    };
    cam.lone
        .iter()
        .filter_map(|Sighting { still, foot }| Some((*still, pinhole.image_to_ground(*foot)?)))
        .collect()
}

/// The points of the stills both cameras have one person in.
fn matched(a: &[(u8, [f32; 2])], b: &[(u8, [f32; 2])]) -> Vec<([f32; 2], [f32; 2])> {
    a.iter()
        .filter_map(|(still, pa)| {
            let (_, pb) = b.iter().find(|(s, _)| s == still)?;
            Some((*pa, *pb))
        })
        .collect()
}

/// Largest distance between two points of frame `side` (0 for the first camera's, 1 for the
/// second's).
fn spread(pairs: &[([f32; 2], [f32; 2])], side: usize) -> f32 {
    let at = |p: &([f32; 2], [f32; 2])| if side == 0 { p.0 } else { p.1 };
    let mut far = 0.0_f32;
    for (i, p) in pairs.iter().enumerate() {
        for q in &pairs[i + 1..] {
            let (p, q) = (at(p), at(q));
            far = far.max((p[0] - q[0]).hypot(p[1] - q[1]));
        }
    }
    far
}

#[cfg(test)]
mod tests {
    use camdeck_geo::PinholeCamera;
    use camdeck_geo::solve::solve_poses;
    use camdeck_sitemap::CameraKey;

    use super::*;

    const SIZE: (u32, u32) = (1280, 720);

    /// A camera with the default lens, mounted 3 m up and tilted 30 degrees (its unmeasured
    /// defaults), that saw a person at each of `feet` (pixels) in stills 0, 1, 2...
    fn camera(name: &str, feet: &[[f32; 2]]) -> CameraAnalysis {
        let mut c = CameraAnalysis::unmeasured(CameraKey(name.to_owned()));
        c.size = SIZE;
        c.lone = feet
            .iter()
            .enumerate()
            .map(|(i, &foot)| Sighting {
                still: i as u8,
                foot,
            })
            .collect();
        c
    }

    /// The pixel in which `cam` sees the ground point `g`.
    fn pixel(cam: &CameraAnalysis, g: [f32; 2]) -> [f32; 2] {
        let p: PinholeCamera = cam.pinhole().unwrap();
        p.ground_to_image(g).unwrap()
    }

    /// Camera `b` stands `shift` metres to the right of `a`, looking the same way.
    fn walk() -> [[f32; 2]; 4] {
        [[-1.0, 4.0], [0.5, 5.0], [2.0, 6.5], [3.0, 5.5]]
    }

    #[test]
    fn a_person_seen_by_both_cameras_links_them_at_the_true_offset() {
        let base = camera("a", &[]);
        let shift = [4.0, 0.0];
        let a_feet: Vec<[f32; 2]> = walk().iter().map(|&g| pixel(&base, g)).collect();
        let b_feet: Vec<[f32; 2]> = walk()
            .iter()
            .map(|g| pixel(&base, [g[0] - shift[0], g[1] - shift[1]]))
            .collect();
        let (a, b) = (camera("a", &a_feet), camera("b", &b_feet));
        let evidence = pair_evidence(&[&a, &b]);
        assert_eq!(evidence.len(), 1);
        let placed = solve_poses(2, &evidence);
        let p = placed[1].expect("camera b is placed").position.value;
        assert!(
            (p[0] - shift[0]).abs() < 0.3 && (p[1] - shift[1]).abs() < 0.3,
            "{p:?}"
        );
    }

    #[test]
    fn strangers_that_do_not_move_together_make_no_link() {
        let base = camera("a", &[]);
        let a_feet: Vec<[f32; 2]> = walk().iter().map(|&g| pixel(&base, g)).collect();
        // Camera b saw somebody else, walking in another order and another direction.
        let order = [[3.0, 6.5], [-2.0, 4.0], [1.0, 8.0], [-1.0, 5.0]];
        let b_feet: Vec<[f32; 2]> = order.iter().map(|&g| pixel(&base, g)).collect();
        let (a, b) = (camera("a", &a_feet), camera("b", &b_feet));
        assert!(pair_evidence(&[&a, &b]).is_empty());
    }

    #[test]
    fn too_few_shared_stills_make_no_link() {
        let base = camera("a", &[]);
        let feet: Vec<[f32; 2]> = walk().iter().take(2).map(|&g| pixel(&base, g)).collect();
        let (a, b) = (camera("a", &feet), camera("b", &feet));
        assert!(pair_evidence(&[&a, &b]).is_empty());
    }

    #[test]
    fn a_person_who_stood_still_makes_no_link() {
        let base = camera("a", &[]);
        let still = pixel(&base, [0.0, 5.0]);
        let (a, b) = (camera("a", &[still; 4]), camera("b", &[still; 4]));
        assert!(pair_evidence(&[&a, &b]).is_empty());
    }

    #[test]
    fn stills_are_matched_by_number_not_by_position() {
        let base = camera("a", &[]);
        let mut a = camera("a", &[]);
        let mut b = camera("b", &[]);
        for (i, g) in walk().iter().enumerate() {
            // Camera b missed still 1.
            a.lone.push(Sighting {
                still: i as u8,
                foot: pixel(&base, *g),
            });
            if i != 1 {
                b.lone.push(Sighting {
                    still: i as u8,
                    foot: pixel(&base, *g),
                });
            }
        }
        let evidence = pair_evidence(&[&a, &b]);
        let Some((_, _, PairEvidence::SharedPoints(pairs))) = evidence.first() else {
            panic!("no link");
        };
        assert_eq!(pairs.len(), 3);
    }

    #[test]
    fn a_camera_without_a_picture_size_gives_no_points() {
        let mut a = camera("a", &[[640.0, 500.0]; 4]);
        a.size = (0, 0);
        let b = camera("b", &[[640.0, 500.0]; 4]);
        assert!(pair_evidence(&[&a, &b]).is_empty());
    }
}
