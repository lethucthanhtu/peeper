//! Closed-form 2D similarity fit (Umeyama) and application.

use super::Similarity2;

/// Smallest sum of squared point offsets from the centroid for a usable fit.
const MIN_SPREAD: f64 = 1e-9;

impl Similarity2 {
    /// The identity transform.
    pub const IDENTITY: Self = Self {
        tx: 0.0,
        ty: 0.0,
        yaw: 0.0,
        scale: 1.0,
    };

    /// Maps a point.
    pub fn apply(&self, p: [f32; 2]) -> [f32; 2] {
        let (s, c) = self.yaw.sin_cos();
        [
            self.scale * (p[0] * c + p[1] * s) + self.tx,
            self.scale * (-p[0] * s + p[1] * c) + self.ty,
        ]
    }

    /// Least-squares similarity taking each pair's first point onto its second; `None` for
    /// fewer than two pairs, non-finite input, or points that all coincide.
    pub fn fit(pairs: &[([f32; 2], [f32; 2])]) -> Option<Self> {
        if pairs.len() < 2 {
            return None;
        }
        let n = pairs.len() as f64;
        let (mut cx, mut cy, mut dx, mut dy) = (0.0, 0.0, 0.0, 0.0);
        for &(from, to) in pairs {
            cx += f64::from(from[0]);
            cy += f64::from(from[1]);
            dx += f64::from(to[0]);
            dy += f64::from(to[1]);
        }
        let (cx, cy, dx, dy) = (cx / n, cy / n, dx / n, dy / n);
        let (mut dot, mut cross, mut spread) = (0.0, 0.0, 0.0);
        for &(from, to) in pairs {
            let (fx, fy) = (f64::from(from[0]) - cx, f64::from(from[1]) - cy);
            let (tx, ty) = (f64::from(to[0]) - dx, f64::from(to[1]) - dy);
            dot += tx * fx + ty * fy;
            cross += tx * fy - ty * fx;
            spread += fx * fx + fy * fy;
        }
        if !spread.is_finite() || spread < MIN_SPREAD || !dot.is_finite() || !cross.is_finite() {
            return None;
        }
        let yaw = cross.atan2(dot);
        let scale = dot.hypot(cross) / spread;
        let (s, c) = yaw.sin_cos();
        let fit = Self {
            tx: (dx - scale * (cx * c + cy * s)) as f32,
            ty: (dy - scale * (-cx * s + cy * c)) as f32,
            yaw: yaw as f32,
            scale: scale as f32,
        };
        [fit.tx, fit.ty, fit.yaw, fit.scale]
            .iter()
            .all(|v| v.is_finite())
            .then_some(fit)
    }
}
