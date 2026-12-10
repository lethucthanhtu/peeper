//! Wave correction (Brown and Lowe): turns the whole scene so the horizon is level, then turns
//! it about the vertical so the first frame looks at yaw 0.

use crate::geom::Pose;
use crate::geom::mat3::{self, Mat3, Vec3};

/// Levels `rotations` in place. A scene with no sideways spread (every frame looks the same
/// way) has no defined horizon and is only given the yaw reference.
pub fn level(rotations: &mut [Mat3]) {
    if let Some(w) = leveling_rotation(rotations) {
        for r in rotations.iter_mut() {
            *r = mat3::mul(&w, r);
        }
    }
    let yaw = Pose::from_rotation(&rotations[0]).yaw.to_radians();
    let (s, c) = yaw.sin_cos();
    let undo = [[c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c]];
    for r in rotations.iter_mut() {
        *r = mat3::mul(&undo, r);
    }
}

fn column(r: &Mat3, k: usize) -> Vec3 {
    [r[0][k], r[1][k], r[2][k]]
}

/// The rotation taking the old world axes to ones with a vertical "up", or `None` when the
/// frames' right-hand axes do not span a plane.
fn leveling_rotation(rotations: &[Mat3]) -> Option<Mat3> {
    let mut c = [[0.0; 3]; 3];
    for r in rotations {
        let x = column(r, 0);
        for (a, row) in c.iter_mut().enumerate() {
            for (b, cell) in row.iter_mut().enumerate() {
                *cell += x[a] * x[b];
            }
        }
    }
    let (values, vectors) = eigen_symmetric(c);
    if values[1] < 1e-4 * rotations.len() as f64 {
        return None;
    }
    let mut up = vectors[0];
    // Up is the side the cameras' tops point to.
    let tops: f64 = rotations.iter().map(|r| -mat3::dot(column(r, 1), up)).sum();
    if tops < 0.0 {
        up = up.map(|v| -v);
    }
    let down = up.map(|v| -v);
    let mean_forward = rotations.iter().fold([0.0; 3], |acc, r| {
        let z = column(r, 2);
        [acc[0] + z[0], acc[1] + z[1], acc[2] + z[2]]
    });
    let along = mat3::dot(mean_forward, down);
    let forward = mat3::normalize([
        mean_forward[0] - along * down[0],
        mean_forward[1] - along * down[1],
        mean_forward[2] - along * down[2],
    ])?;
    let right = mat3::cross(down, forward);
    Some([right, down, forward])
}

/// Eigenvalues (ascending) and unit eigenvectors of a symmetric 3x3 matrix by Jacobi rotations.
fn eigen_symmetric(mut a: Mat3) -> ([f64; 3], [Vec3; 3]) {
    let mut v = mat3::IDENTITY;
    for _ in 0..50 {
        let off = a[0][1].powi(2) + a[0][2].powi(2) + a[1][2].powi(2);
        if off < 1e-30 {
            break;
        }
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if a[p][q].abs() < 1e-300 {
                continue;
            }
            let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
            let t = if theta == 0.0 {
                1.0
            } else {
                theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt())
            };
            let c = 1.0 / (t * t + 1.0).sqrt();
            let s = t * c;
            for row in &mut a {
                let (x, y) = (row[p], row[q]);
                row[p] = c * x - s * y;
                row[q] = s * x + c * y;
            }
            for k in 0..3 {
                let (x, y) = (a[p][k], a[q][k]);
                a[p][k] = c * x - s * y;
                a[q][k] = s * x + c * y;
            }
            for row in &mut v {
                let (x, y) = (row[p], row[q]);
                row[p] = c * x - s * y;
                row[q] = s * x + c * y;
            }
        }
    }
    let mut order = [0usize, 1, 2];
    order.sort_by(|&i, &j| a[i][i].total_cmp(&a[j][j]));
    (order.map(|k| a[k][k]), order.map(|k| column(&v, k)))
}

#[cfg(test)]
mod tests;
