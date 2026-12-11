//! Where a camera marker sits relative to its area's walls on the 2D sketch map.
//!
//! A camera keeps its area membership wherever it is drawn: inside the area, on one of its
//! walls (an outdoor camera mounted on the house), or outside it (a camera on a pole in the
//! yard). The placement is derived from the saved position, never stored separately.

use crate::areas::{MapPoint, MapRect, ResolvedAreaRect, area_at_point};

/// Distance in world units within which a marker centre counts as being on an area wall,
/// and onto which a pointer drop snaps. Smaller than every interior inset of
/// [`MapRect::clamp_point_inside`], so positions saved by older versions stay `Inside`.
pub const MAP_WALL_SNAP: f32 = 12.0;

/// A camera marker's placement relative to its area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallPlacement {
    Inside,
    OnWall,
    Outside,
}

/// Classifies `p` against `rect`: on the wall when within [`MAP_WALL_SNAP`] of its edge.
#[must_use]
pub fn classify(rect: MapRect, p: MapPoint) -> WallPlacement {
    if edge_distance(rect, p) <= MAP_WALL_SNAP {
        WallPlacement::OnWall
    } else if rect.contains(p) {
        WallPlacement::Inside
    } else {
        WallPlacement::Outside
    }
}

/// The point on the edge of `rect` closest to `p` (from inside or outside).
#[must_use]
pub fn nearest_wall_point(rect: MapRect, p: MapPoint) -> MapPoint {
    if !rect.contains(p) {
        return MapPoint {
            x: p.x.clamp(rect.x, rect.right()),
            y: p.y.clamp(rect.y, rect.bottom()),
        };
    }
    let to_left = p.x - rect.x;
    let to_right = rect.right() - p.x;
    let to_top = p.y - rect.y;
    let to_bottom = rect.bottom() - p.y;
    let nearest = to_left.min(to_right).min(to_top).min(to_bottom);
    if nearest == to_left {
        MapPoint { x: rect.x, y: p.y }
    } else if nearest == to_right {
        MapPoint {
            x: rect.right(),
            y: p.y,
        }
    } else if nearest == to_top {
        MapPoint { x: p.x, y: rect.y }
    } else {
        MapPoint {
            x: p.x,
            y: rect.bottom(),
        }
    }
}

/// Final position of a camera dropped at `p` for an area at `rect`: a drop near the wall snaps
/// onto it, a drop inside keeps clear of the title header as before, a drop outside stays put.
/// Every result is clamped to the map canvas.
#[must_use]
pub fn settle_drop(rect: MapRect, p: MapPoint) -> MapPoint {
    let p = p.sanitize().unwrap_or(p);
    match classify(rect, p) {
        WallPlacement::OnWall => nearest_wall_point(rect, p),
        WallPlacement::Inside => rect.clamp_point_inside(p),
        WallPlacement::Outside => p,
    }
}

/// New position of a member camera when its area is resized from `prev` to `next`: inside
/// cameras stay inside, wall cameras stay on the wall, outside cameras do not move.
#[must_use]
pub fn follow_resize(prev: MapRect, next: MapRect, p: MapPoint) -> MapPoint {
    match classify(prev, p) {
        WallPlacement::Inside => next.clamp_point_inside(p),
        WallPlacement::OnWall => nearest_wall_point(next, p),
        WallPlacement::Outside => p,
    }
}

/// The area a camera belongs to after a move to `p`: the area under `p`, else an area whose
/// wall `p` is on, else the camera's current area (moving outside never unassigns it).
#[must_use]
pub fn drop_area<'a>(
    areas: &'a [ResolvedAreaRect],
    p: MapPoint,
    current: Option<&'a str>,
) -> Option<&'a str> {
    area_at_point(areas, p)
        .or_else(|| {
            areas
                .iter()
                .rev()
                .find(|a| classify(a.rect, p) == WallPlacement::OnWall)
                .map(|a| a.id.as_str())
        })
        .or(current)
}

/// Distance from `p` to the nearest point on the edge of `rect`.
fn edge_distance(rect: MapRect, p: MapPoint) -> f32 {
    let w = nearest_wall_point(rect, p);
    (p.x - w.x).hypot(p.y - w.y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::areas::{MAP_AREA_HEADER_H, MAP_WORLD_H, MAP_WORLD_W};

    const HOUSE: MapRect = MapRect {
        x: 200.0,
        y: 100.0,
        w: 300.0,
        h: 200.0,
    };

    fn pt(x: f32, y: f32) -> MapPoint {
        MapPoint { x, y }
    }

    fn area(id: &str, rect: MapRect) -> ResolvedAreaRect {
        ResolvedAreaRect {
            id: id.into(),
            rect,
            is_custom: true,
        }
    }

    #[test]
    fn classifies_inside_on_wall_and_outside() {
        assert_eq!(classify(HOUSE, pt(350.0, 200.0)), WallPlacement::Inside);
        assert_eq!(classify(HOUSE, pt(200.0, 200.0)), WallPlacement::OnWall);
        assert_eq!(classify(HOUSE, pt(195.0, 200.0)), WallPlacement::OnWall);
        assert_eq!(classify(HOUSE, pt(210.0, 200.0)), WallPlacement::OnWall);
        assert_eq!(classify(HOUSE, pt(150.0, 200.0)), WallPlacement::Outside);
        // A corner counts by straight-line distance, not per axis.
        assert_eq!(classify(HOUSE, pt(190.0, 90.0)), WallPlacement::Outside);
        assert_eq!(classify(HOUSE, pt(195.0, 95.0)), WallPlacement::OnWall);
    }

    #[test]
    fn positions_saved_by_older_versions_stay_inside_and_unchanged() {
        // Older versions saved every member camera through clamp_point_inside.
        let corners = [
            pt(0.0, 0.0),
            pt(MAP_WORLD_W, 0.0),
            pt(0.0, MAP_WORLD_H),
            pt(MAP_WORLD_W, MAP_WORLD_H),
            pt(350.0, 200.0),
        ];
        let narrow = MapRect {
            x: 40.0,
            y: 40.0,
            w: 160.0,
            h: 112.0,
        };
        for rect in [HOUSE, narrow] {
            for c in corners {
                let legacy = rect.clamp_point_inside(c);
                assert_eq!(classify(rect, legacy), WallPlacement::Inside, "{legacy:?}");
                assert_eq!(settle_drop(rect, legacy), legacy);
                assert_eq!(follow_resize(rect, rect, legacy), legacy);
            }
        }
    }

    #[test]
    fn a_drop_near_the_wall_snaps_onto_it_from_either_side() {
        assert_eq!(settle_drop(HOUSE, pt(192.0, 220.0)), pt(200.0, 220.0));
        assert_eq!(settle_drop(HOUSE, pt(208.0, 220.0)), pt(200.0, 220.0));
        assert_eq!(settle_drop(HOUSE, pt(300.0, 305.0)), pt(300.0, 300.0));
        assert_eq!(settle_drop(HOUSE, pt(505.0, 150.0)), pt(500.0, 150.0));
    }

    #[test]
    fn a_drop_outside_stays_put_within_the_canvas() {
        assert_eq!(settle_drop(HOUSE, pt(100.0, 200.0)), pt(100.0, 200.0));
        let far = settle_drop(HOUSE, pt(-50.0, 5000.0));
        assert!(far.x >= 0.0 && far.x <= MAP_WORLD_W && far.y <= MAP_WORLD_H);
        assert_eq!(classify(HOUSE, far), WallPlacement::Outside);
    }

    #[test]
    fn a_drop_inside_keeps_clear_of_the_title_header() {
        let p = settle_drop(HOUSE, pt(350.0, 120.0));
        assert!(p.y >= HOUSE.y + MAP_AREA_HEADER_H, "{p:?}");
        assert_eq!(classify(HOUSE, p), WallPlacement::Inside);
    }

    #[test]
    fn nearest_wall_point_lies_on_the_edge() {
        assert_eq!(nearest_wall_point(HOUSE, pt(100.0, 50.0)), pt(200.0, 100.0));
        assert_eq!(
            nearest_wall_point(HOUSE, pt(350.0, 290.0)),
            pt(350.0, 300.0)
        );
        assert_eq!(
            nearest_wall_point(HOUSE, pt(490.0, 200.0)),
            pt(500.0, 200.0)
        );
        assert_eq!(
            nearest_wall_point(HOUSE, pt(350.0, 105.0)),
            pt(350.0, 100.0)
        );
    }

    #[test]
    fn a_resize_keeps_each_camera_on_its_side_of_the_wall() {
        let smaller = MapRect {
            x: 200.0,
            y: 100.0,
            w: 200.0,
            h: 150.0,
        };
        let inside = follow_resize(HOUSE, smaller, pt(450.0, 250.0));
        assert_eq!(classify(smaller, inside), WallPlacement::Inside);
        let wall = follow_resize(HOUSE, smaller, pt(500.0, 150.0));
        assert_eq!(wall, pt(400.0, 150.0));
        let outside = pt(80.0, 400.0);
        assert_eq!(follow_resize(HOUSE, smaller, outside), outside);
    }

    #[test]
    fn moving_outside_keeps_the_area_and_a_wall_or_inside_picks_that_area() {
        let shed = MapRect {
            x: 600.0,
            y: 100.0,
            w: 200.0,
            h: 150.0,
        };
        let areas = [area("house", HOUSE), area("shed", shed)];
        assert_eq!(
            drop_area(&areas, pt(100.0, 400.0), Some("house")),
            Some("house")
        );
        assert_eq!(drop_area(&areas, pt(100.0, 400.0), None), None);
        assert_eq!(
            drop_area(&areas, pt(700.0, 200.0), Some("house")),
            Some("shed")
        );
        assert_eq!(
            drop_area(&areas, pt(595.0, 200.0), Some("house")),
            Some("shed")
        );
        assert_eq!(
            drop_area(&areas, pt(550.0, 200.0), Some("shed")),
            Some("shed")
        );
    }
}
