//! A rigid-ish link between two camera frames with its uncertainty, and chaining of links.

use crate::estimate::Method;

/// 2x2 covariance matrix.
pub(super) type Cov2 = [[f64; 2]; 2];

/// Maps a child camera's ground frame into its parent's:
/// `p_parent = scale * R(yaw) * p_child + t` (clockwise-positive `R`), with the uncertainty of
/// `t` (the child camera's position in the parent frame) and of `yaw`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Link {
    pub t: [f64; 2],
    pub yaw: f64,
    pub scale: f64,
    pub cov: Cov2,
    pub yaw_var: f64,
    /// Method that contributed the least reliable part of the chain.
    pub method: Method,
    /// Whether overlap or the owner pins the heading along the whole chain; false as soon as one
    /// step is a hand-off across unseen ground (see `heading`).
    pub yaw_seen: bool,
    /// The point of the child frame a pinned heading turns the child about (see
    /// `heading::pinned`): for a hand-off, halfway along the unseen walk, where an unseen bend
    /// most likely was. The child itself, `[0, 0]`, when nothing better is known.
    pub pivot: [f64; 2],
}

/// Rotation by `yaw` (clockwise-positive) of a vector, the solver's convention.
pub fn rotate(v: [f64; 2], yaw: f64) -> [f64; 2] {
    let (s, c) = yaw.sin_cos();
    [v[0] * c + v[1] * s, -v[0] * s + v[1] * c]
}

/// `R C R^T` for the rotation `R(yaw)`.
fn rotate_cov(c: Cov2, yaw: f64) -> Cov2 {
    let (s, co) = yaw.sin_cos();
    let r = [[co, s], [-s, co]];
    let mut rc = [[0.0; 2]; 2];
    let mut out = [[0.0; 2]; 2];
    for i in 0..2 {
        for j in 0..2 {
            rc[i][j] = r[i][0] * c[0][j] + r[i][1] * c[1][j];
        }
    }
    for i in 0..2 {
        for j in 0..2 {
            out[i][j] = rc[i][0] * r[j][0] + rc[i][1] * r[j][1];
        }
    }
    out
}

/// Position covariance caused by a heading error of variance `yaw_var` acting on the lever arm
/// `v`: the error is perpendicular to `v` and has length `|v| * sigma_yaw`.
pub(super) fn lever_cov(v: [f64; 2], yaw_var: f64) -> Cov2 {
    let n = [-v[1], v[0]];
    [
        [yaw_var * n[0] * n[0], yaw_var * n[0] * n[1]],
        [yaw_var * n[1] * n[0], yaw_var * n[1] * n[1]],
    ]
}

pub(super) fn add_cov(a: Cov2, b: Cov2) -> Cov2 {
    [
        [a[0][0] + b[0][0], a[0][1] + b[0][1]],
        [a[1][0] + b[1][0], a[1][1] + b[1][1]],
    ]
}

fn scale_cov(a: Cov2, k: f64) -> Cov2 {
    a.map(|row| row.map(|v| v * k))
}

pub(super) fn trace(c: Cov2) -> f64 {
    c[0][0] + c[1][1]
}

/// Wraps an angle to `(-pi, pi]`.
pub fn wrap(a: f64) -> f64 {
    let tau = core::f64::consts::TAU;
    let r = a.rem_euclid(tau);
    if r > core::f64::consts::PI {
        r - tau
    } else {
        r
    }
}

impl Link {
    /// The anchor camera: the origin, heading 0, no uncertainty.
    pub fn anchor() -> Self {
        Self {
            t: [0.0, 0.0],
            yaw: 0.0,
            scale: 1.0,
            cov: [[0.0; 2]; 2],
            yaw_var: 0.0,
            method: Method::SharedFeatures,
            yaw_seen: true,
            pivot: [0.0, 0.0],
        }
    }

    /// The same link seen from the other camera (parent frame into child frame).
    pub fn inverse(&self) -> Self {
        let scale = 1.0 / self.scale;
        let back = rotate(self.t, -self.yaw);
        let t = [-scale * back[0], -scale * back[1]];
        let cov = add_cov(
            scale_cov(rotate_cov(self.cov, -self.yaw), scale * scale),
            lever_cov(t, self.yaw_var),
        );
        // The same ground point, now in the parent frame, which is the child of the inverse.
        let spun = rotate(self.pivot, self.yaw);
        let pivot = [
            self.scale * spun[0] + self.t[0],
            self.scale * spun[1] + self.t[1],
        ];
        Self {
            t,
            yaw: -self.yaw,
            scale,
            cov,
            yaw_var: self.yaw_var,
            method: self.method,
            yaw_seen: self.yaw_seen,
            pivot,
        }
    }

    /// The same link with its uncertainty divided by `confidence` (`0 < confidence <= 1`).
    pub fn trusted(&self, confidence: f64) -> Self {
        Self {
            cov: scale_cov(self.cov, 1.0 / confidence),
            yaw_var: self.yaw_var / confidence,
            ..*self
        }
    }

    /// Chains `rel` (grandchild into child frame) onto `self` (child into world frame): the
    /// result maps the grandchild frame into the world frame.
    pub fn then(&self, rel: &Self) -> Self {
        let lever = rotate(rel.t, self.yaw);
        let lever = [self.scale * lever[0], self.scale * lever[1]];
        let cov = add_cov(
            add_cov(
                self.cov,
                scale_cov(rotate_cov(rel.cov, self.yaw), self.scale * self.scale),
            ),
            lever_cov(lever, self.yaw_var),
        );
        Self {
            t: [self.t[0] + lever[0], self.t[1] + lever[1]],
            yaw: self.yaw + rel.yaw,
            scale: self.scale * rel.scale,
            cov,
            yaw_var: self.yaw_var + rel.yaw_var,
            method: if matches!(rel.method, Method::Transit) {
                Method::Transit
            } else {
                self.method
            },
            yaw_seen: self.yaw_seen && rel.yaw_seen,
            pivot: rel.pivot,
        }
    }
}
