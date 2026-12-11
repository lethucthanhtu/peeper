//! Plane geometry for structures: which side of an outline a point is on, how far it is, and
//! whether a footprint contains it. Pure functions on site metres; nothing here reads a file.

use super::{Side, Structure, StructureKind};

/// Below this, metres, a point counts as on the line and has no side.
const ON_LINE_M: f32 = 1e-4;

/// The segments of an outline; a closed one also joins the last point to the first.
fn segments(points: &[[f32; 2]], closed: bool) -> impl Iterator<Item = ([f32; 2], [f32; 2])> + '_ {
    let wrap = (closed && points.len() > 2).then(|| (points[points.len() - 1], points[0]));
    points.windows(2).map(|w| (w[0], w[1])).chain(wrap)
}

/// Whether the closed footprint `ring` contains `p` (even-odd rule). Fewer than three points
/// contain nothing.
pub fn contains(ring: &[[f32; 2]], p: [f32; 2]) -> bool {
    let mut inside = false;
    for (a, b) in segments(ring, true) {
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            if p[0] < x {
                inside = !inside;
            }
        }
    }
    inside && ring.len() > 2
}

/// Which side of the closed footprint `ring` its interior lies on, looking along its points in
/// order: `Left` when they run anticlockwise. `None` when the ring has no area.
pub fn inside_side(ring: &[[f32; 2]]) -> Option<Side> {
    if ring.len() < 3 {
        return None;
    }
    let twice_area: f32 = segments(ring, true)
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum();
    side_from(twice_area, ON_LINE_M)
}

/// Distance, metres, from `p` to the nearest segment of the outline; `None` when it has no
/// segment.
pub fn distance_to(points: &[[f32; 2]], closed: bool, p: [f32; 2]) -> Option<f32> {
    nearest_segment(points, closed, p).map(|n| n.distance)
}

/// Which side of the outline `p` is on, judged by its nearest segment. `None` when `p` is on the
/// line or the outline has no segment.
pub fn side_of(points: &[[f32; 2]], closed: bool, p: [f32; 2]) -> Option<Side> {
    let nearest = nearest_segment(points, closed, p)?;
    if nearest.distance < ON_LINE_M {
        return None;
    }
    side_from(nearest.cross, 0.0)
}

/// The mean of the outline's points; `None` when it has none.
pub fn centroid(points: &[[f32; 2]]) -> Option<[f32; 2]> {
    if points.is_empty() {
        return None;
    }
    let n = points.len() as f32;
    let [sx, sy] = points
        .iter()
        .fold([0.0, 0.0], |[x, y], q| [x + q[0], y + q[1]]);
    Some([sx / n, sy / n])
}

/// `Left` for a positive turn, `Right` for a negative one, `None` within `zero` of nothing.
fn side_from(cross: f32, zero: f32) -> Option<Side> {
    if cross > zero {
        Some(Side::Left)
    } else if cross < -zero {
        Some(Side::Right)
    } else {
        None
    }
}

/// The segment nearest to a point.
struct Nearest {
    /// Distance from the point to the segment, metres.
    distance: f32,
    /// Cross product of the segment direction and the point, per metre of segment: its sign is
    /// the side, its size the distance from the segment's infinite line.
    cross: f32,
}

/// The segment of the outline nearest to `p`. Where two segments are equally near (at a shared
/// corner) the one whose line is farther from `p` decides, which gives the side the corner
/// region is on.
fn nearest_segment(points: &[[f32; 2]], closed: bool, p: [f32; 2]) -> Option<Nearest> {
    segments(points, closed)
        .filter_map(|(a, b)| {
            let d = [b[0] - a[0], b[1] - a[1]];
            let len_sq = d[0] * d[0] + d[1] * d[1];
            if len_sq == 0.0 {
                return None;
            }
            let ap = [p[0] - a[0], p[1] - a[1]];
            let t = ((ap[0] * d[0] + ap[1] * d[1]) / len_sq).clamp(0.0, 1.0);
            let distance = (ap[0] - t * d[0]).hypot(ap[1] - t * d[1]);
            let cross = (d[0] * ap[1] - d[1] * ap[0]) / len_sq.sqrt();
            Some(Nearest { distance, cross })
        })
        .min_by(|x, y| {
            x.distance
                .total_cmp(&y.distance)
                .then(y.cross.abs().total_cmp(&x.cross.abs()))
        })
}

impl Structure {
    /// A building footprint joins its last point to the first; a wall does not.
    pub fn is_closed(&self) -> bool {
        self.kind == StructureKind::Building
    }

    /// Distance, metres, from `p` to the outline.
    pub fn distance_to(&self, p: [f32; 2]) -> Option<f32> {
        distance_to(&self.points, self.is_closed(), p)
    }

    /// Which side of the outline `p` is on.
    pub fn side_of(&self, p: [f32; 2]) -> Option<Side> {
        side_of(&self.points, self.is_closed(), p)
    }

    /// For a building, the side of its outline that is indoors; `None` for a wall.
    pub fn inside_side(&self) -> Option<Side> {
        if self.is_closed() {
            inside_side(&self.points)
        } else {
            None
        }
    }

    /// Whether a building's footprint contains `p`; a wall contains nothing.
    pub fn contains(&self, p: [f32; 2]) -> bool {
        self.is_closed() && contains(&self.points, p)
    }
}

#[cfg(test)]
mod tests;
