//! Initial rotations from a maximum spanning tree of the pair graph.

use crate::geom::mat3::{self, Mat3};

use super::PairMatch;

/// The rotation `R_j^T R_i` that the homography of `pair` encodes for focal length `focal`;
/// `None` when the homography is not close to a rotation.
pub fn relative_rotation(pair: &PairMatch, focal: f64) -> Option<Mat3> {
    let scale = [focal, focal, 1.0];
    let m: Mat3 = core::array::from_fn(|a| {
        core::array::from_fn(|b| pair.homography.0[a][b] * scale[b] / scale[a])
    });
    mat3::nearest_rotation(&m)
}

/// Camera-to-world rotations with frame 0 at the identity, chaining the strongest pairs first.
/// `None` when the pairs do not connect every frame.
pub fn initial_rotations(frames: usize, pairs: &[PairMatch], focal: f64) -> Option<Vec<Mat3>> {
    let mut rotations: Vec<Option<Mat3>> = vec![None; frames];
    rotations[0] = Some(mat3::IDENTITY);
    let relative: Vec<Option<Mat3>> = pairs.iter().map(|p| relative_rotation(p, focal)).collect();
    for _ in 1..frames {
        // The strongest pair with exactly one end already placed.
        let next = pairs
            .iter()
            .enumerate()
            .filter(|(k, p)| {
                relative[*k].is_some() && rotations[p.i].is_some() != rotations[p.j].is_some()
            })
            .max_by_key(|(_, p)| p.points.len())?;
        let (k, p) = next;
        let rel = relative[k]?;
        match (rotations[p.i], rotations[p.j]) {
            // rel = R_j^T R_i, so R_j = R_i rel^T and R_i = R_j rel.
            (Some(ri), None) => rotations[p.j] = Some(mat3::mul(&ri, &mat3::transpose(&rel))),
            (None, Some(rj)) => rotations[p.i] = Some(mat3::mul(&rj, &rel)),
            _ => return None,
        }
    }
    rotations.into_iter().collect()
}
