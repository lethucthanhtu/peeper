//! Small 2D vector helpers for the cue estimator.

/// A point or direction on the ground plane.
pub(super) type V2 = [f32; 2];

pub(super) fn sub(a: V2, b: V2) -> V2 {
    [a[0] - b[0], a[1] - b[1]]
}

pub(super) fn add(a: V2, b: V2) -> V2 {
    [a[0] + b[0], a[1] + b[1]]
}

pub(super) fn scale(a: V2, k: f32) -> V2 {
    [a[0] * k, a[1] * k]
}

pub(super) fn dot(a: V2, b: V2) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

pub(super) fn cross(a: V2, b: V2) -> f32 {
    a[0] * b[1] - a[1] * b[0]
}

pub(super) fn norm(a: V2) -> f32 {
    a[0].hypot(a[1])
}

pub(super) fn dist(a: V2, b: V2) -> f32 {
    norm(sub(a, b))
}

/// `a` scaled to length one; `None` for a (near) zero vector.
pub(super) fn unit(a: V2) -> Option<V2> {
    let n = norm(a);
    (n > 1e-6 && n.is_finite()).then(|| scale(a, 1.0 / n))
}

/// Site bearing of `to` seen from `from`, radians clockwise from +y.
pub(super) fn bearing(from: V2, to: V2) -> f32 {
    let d = sub(to, from);
    d[0].atan2(d[1])
}

/// Parameters `(t, u)` where `a + t (b - a) = c + u (d - c)`; `None` for parallel segments.
pub(super) fn crossing(a: V2, b: V2, c: V2, d: V2) -> Option<(f32, f32)> {
    let (r, s) = (sub(b, a), sub(d, c));
    let den = cross(r, s);
    if den.abs() < 1e-6 {
        return None;
    }
    let q = sub(c, a);
    Some((cross(q, s) / den, cross(q, r) / den))
}

/// An infinite line through `origin` along the unit vector `dir`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Line {
    pub origin: V2,
    pub dir: V2,
}

impl Line {
    /// The line through `a` and `b`; `None` when they coincide.
    pub fn through(a: V2, b: V2) -> Option<Self> {
        unit(sub(b, a)).map(|dir| Self { origin: a, dir })
    }

    /// Distance of `p` from the line.
    pub fn offset(&self, p: V2) -> f32 {
        cross(self.dir, sub(p, self.origin)).abs()
    }

    /// Position of `p`'s foot along the line.
    pub fn along(&self, p: V2) -> f32 {
        dot(self.dir, sub(p, self.origin))
    }

    /// The point `s` along the line.
    pub fn at(&self, s: f32) -> V2 {
        add(self.origin, scale(self.dir, s))
    }

    /// Acute angle between the line and direction `d`, radians.
    pub fn angle_to(&self, d: V2) -> f32 {
        match unit(d) {
            Some(d) => cross(self.dir, d).abs().min(1.0).asin(),
            None => core::f32::consts::FRAC_PI_2,
        }
    }

    /// Weighted total-least-squares line through `points` (`(point, weight)`); `None` when the
    /// weights are not positive.
    pub fn fit(points: &[(V2, f32)]) -> Option<Self> {
        let w: f32 = points.iter().map(|(_, w)| w).sum();
        if !(w > 0.0 && w.is_finite()) {
            return None;
        }
        let c = points
            .iter()
            .fold([0.0, 0.0], |acc, &(p, pw)| add(acc, scale(p, pw / w)));
        let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
        for &(p, pw) in points {
            let d = sub(p, c);
            sxx += pw * d[0] * d[0];
            syy += pw * d[1] * d[1];
            sxy += pw * d[0] * d[1];
        }
        let theta = 0.5 * (2.0 * sxy).atan2(sxx - syy);
        Some(Self {
            origin: c,
            dir: [theta.cos(), theta.sin()],
        })
    }
}
