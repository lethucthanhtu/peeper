//! Plane-to-plane homography by normalised DLT (task A2).

/// A 3x3 projective transform between two planes, acting on homogeneous `[x, y, 1]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Homography(pub [[f64; 3]; 3]);

type Mat3 = [[f64; 3]; 3];

/// Smallest ratio of the second-smallest to the largest eigenvalue of the DLT normal matrix
/// below which the configuration counts as degenerate (collinear or coincident points).
const DEGENERATE_RATIO: f64 = 1e-12;
/// Smallest determinant of the unit-norm normalised fit that still counts as invertible.
const MIN_DET: f64 = 1e-10;

impl Homography {
    /// Fits the homography mapping each pair's first point onto its second by the normalised
    /// direct linear transform (Hartley normalisation, least squares over all pairs).
    ///
    /// Returns `None` for fewer than four pairs, non-finite input, or a degenerate
    /// configuration (collinear or coincident points).
    pub fn from_points(pairs: &[([f64; 2], [f64; 2])]) -> Option<Self> {
        if pairs.len() < 4 {
            return None;
        }
        let ta = normaliser(pairs.iter().map(|p| p.0))?;
        let tb = normaliser(pairs.iter().map(|p| p.1))?;
        let mut normal = [[0.0; 9]; 9];
        for &(a, b) in pairs {
            let (x, y) = (ta[0][0] * a[0] + ta[0][2], ta[1][1] * a[1] + ta[1][2]);
            let (u, v) = (tb[0][0] * b[0] + tb[0][2], tb[1][1] * b[1] + tb[1][2]);
            let rows = [
                [-x, -y, -1.0, 0.0, 0.0, 0.0, u * x, u * y, u],
                [0.0, 0.0, 0.0, -x, -y, -1.0, v * x, v * y, v],
            ];
            for r in &rows {
                for i in 0..9 {
                    for j in 0..9 {
                        normal[i][j] += r[i] * r[j];
                    }
                }
            }
        }
        let (values, vectors) = jacobi_eigen(normal);
        let mut order: [usize; 9] = [0, 1, 2, 3, 4, 5, 6, 7, 8];
        order.sort_by(|&i, &j| values[i].total_cmp(&values[j]));
        let (smallest, second, largest) = (order[0], order[1], order[8]);
        if !values.iter().all(|v| v.is_finite())
            || values[largest] <= 0.0
            || values[second] < DEGENERATE_RATIO * values[largest]
        {
            return None;
        }
        let h = &vectors[smallest];
        let norm = h.iter().map(|v| v * v).sum::<f64>().sqrt();
        let unit = [
            [h[0] / norm, h[1] / norm, h[2] / norm],
            [h[3] / norm, h[4] / norm, h[5] / norm],
            [h[6] / norm, h[7] / norm, h[8] / norm],
        ];
        if det(&unit).abs() < MIN_DET {
            return None;
        }
        let full = mul(&mul(&invert_normaliser(&tb), &unit), &ta);
        let scale = full[2][2];
        let h = if scale.abs() > 1e-12 {
            full.map(|row| row.map(|v| v / scale))
        } else {
            full
        };
        h.iter().flatten().all(|v| v.is_finite()).then_some(Self(h))
    }

    /// Maps a point; `None` when it lands at infinity or the result is not finite.
    pub fn apply(&self, p: [f64; 2]) -> Option<[f64; 2]> {
        let h = &self.0;
        let w = h[2][0] * p[0] + h[2][1] * p[1] + h[2][2];
        if w.abs() < 1e-12 {
            return None;
        }
        let out = [
            (h[0][0] * p[0] + h[0][1] * p[1] + h[0][2]) / w,
            (h[1][0] * p[0] + h[1][1] * p[1] + h[1][2]) / w,
        ];
        out.iter().all(|v| v.is_finite()).then_some(out)
    }

    /// The inverse transform; `None` for a singular matrix.
    pub fn inverse(&self) -> Option<Self> {
        let d = det(&self.0);
        if !d.is_finite() || d.abs() < 1e-300 {
            return None;
        }
        let m = &self.0;
        let cof = |r0: usize, c0: usize, r1: usize, c1: usize| {
            m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0]
        };
        let inv = [
            [
                cof(1, 1, 2, 2) / d,
                -cof(0, 1, 2, 2) / d,
                cof(0, 1, 1, 2) / d,
            ],
            [
                -cof(1, 0, 2, 2) / d,
                cof(0, 0, 2, 2) / d,
                -cof(0, 0, 1, 2) / d,
            ],
            [
                cof(1, 0, 2, 1) / d,
                -cof(0, 0, 2, 1) / d,
                cof(0, 0, 1, 1) / d,
            ],
        ];
        inv.iter()
            .flatten()
            .all(|v| v.is_finite())
            .then_some(Self(inv))
    }
}

/// Hartley similarity moving the centroid to the origin and the mean distance to `sqrt(2)`;
/// `None` for non-finite input or points that all coincide.
fn normaliser(points: impl Iterator<Item = [f64; 2]> + Clone) -> Option<Mat3> {
    let n = points.clone().count() as f64;
    let (sx, sy) = points
        .clone()
        .fold((0.0, 0.0), |a, p| (a.0 + p[0], a.1 + p[1]));
    let (cx, cy) = (sx / n, sy / n);
    let mean = points.map(|p| (p[0] - cx).hypot(p[1] - cy)).sum::<f64>() / n;
    if !mean.is_finite() || mean < 1e-12 {
        return None;
    }
    let s = core::f64::consts::SQRT_2 / mean;
    Some([[s, 0.0, -s * cx], [0.0, s, -s * cy], [0.0, 0.0, 1.0]])
}

/// Inverse of a matrix built by [`normaliser`].
fn invert_normaliser(t: &Mat3) -> Mat3 {
    let s = t[0][0];
    [
        [1.0 / s, 0.0, -t[0][2] / s],
        [0.0, 1.0 / s, -t[1][2] / s],
        [0.0, 0.0, 1.0],
    ]
}

fn mul(a: &Mat3, b: &Mat3) -> Mat3 {
    let mut out = [[0.0; 3]; 3];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

fn det(m: &Mat3) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

/// Eigen-decomposition of a symmetric 9x9 matrix by cyclic Jacobi rotations. Returns the
/// eigenvalues and, for each, its unit eigenvector (`vectors[k]` belongs to `values[k]`).
fn jacobi_eigen(mut a: [[f64; 9]; 9]) -> ([f64; 9], [[f64; 9]; 9]) {
    let mut v = [[0.0; 9]; 9];
    for (i, row) in v.iter_mut().enumerate() {
        row[i] = 1.0;
    }
    for _ in 0..60 {
        let off: f64 = (0..9)
            .flat_map(|i| (0..i).map(move |j| (i, j)))
            .map(|(i, j)| a[i][j] * a[i][j])
            .sum();
        if off < 1e-30 {
            break;
        }
        for p in 0..8 {
            for q in p + 1..9 {
                if a[p][q].abs() < 1e-300 {
                    continue;
                }
                let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let t = if theta == 0.0 { 1.0 } else { t };
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for row in &mut a {
                    let (akp, akq) = (row[p], row[q]);
                    row[p] = c * akp - s * akq;
                    row[q] = s * akp + c * akq;
                }
                for k in 0..9 {
                    let (apk, aqk) = (a[p][k], a[q][k]);
                    a[p][k] = c * apk - s * aqk;
                    a[q][k] = s * apk + c * aqk;
                }
                for row in &mut v {
                    let (vkp, vkq) = (row[p], row[q]);
                    row[p] = c * vkp - s * vkq;
                    row[q] = s * vkp + c * vkq;
                }
            }
        }
    }
    let values = core::array::from_fn(|i| a[i][i]);
    let vectors = core::array::from_fn(|k| core::array::from_fn(|i| v[i][k]));
    (values, vectors)
}

#[cfg(test)]
mod tests;
