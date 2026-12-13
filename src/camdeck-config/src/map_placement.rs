//! Where a camera marker sits relative to its area's walls on the 2D sketch map.
//!
//! A camera keeps its area membership wherever it is drawn: inside the area, on one of its
//! walls (an outdoor camera mounted on the house), or outside it (a camera on a pole in the
//! yard). The placement is derived from the saved position, never stored separately.

use crate::areas::{MAP_POINT_PAD, MapPoint, MapRect};

/// Distance in world units within which a marker centre counts as being on an area wall.
///
/// It equals [`MAP_POINT_PAD`], so a wall flush with the canvas edge still reads as a wall once
/// the saved point is clamped that far in. It stays below every interior inset of
/// [`MapRect::clamp_point_inside`] (18 at the least), so positions saved by older versions stay
/// `Inside`.
pub const MAP_WALL_SNAP: f32 = MAP_POINT_PAD;

/// A camera marker's placement relative to its area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallPlacement {
    Inside,
    OnWall,
    Outside,
}

/// One of the four walls of an area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    Top,
    Bottom,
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
fn nearest_wall_point(rect: MapRect, p: MapPoint) -> MapPoint {
    if rect.contains(p) {
        on_side(rect, nearest_side(rect, p), p)
    } else {
        MapPoint {
            x: p.x.clamp(rect.x, rect.right()),
            y: p.y.clamp(rect.y, rect.bottom()),
        }
    }
}

/// The wall of `rect` whose line is closest to `p`.
fn nearest_side(rect: MapRect, p: MapPoint) -> Side {
    [
        (Side::Left, (p.x - rect.x).abs()),
        (Side::Right, (rect.right() - p.x).abs()),
        (Side::Top, (p.y - rect.y).abs()),
        (Side::Bottom, (rect.bottom() - p.y).abs()),
    ]
    .into_iter()
    .min_by(|a, b| a.1.total_cmp(&b.1))
    .map_or(Side::Left, |(side, _)| side)
}

/// The point on `side` of `rect` level with `p`.
fn on_side(rect: MapRect, side: Side, p: MapPoint) -> MapPoint {
    let x = p.x.clamp(rect.x, rect.right());
    let y = p.y.clamp(rect.y, rect.bottom());
    match side {
        Side::Left => MapPoint { x: rect.x, y },
        Side::Right => MapPoint { x: rect.right(), y },
        Side::Top => MapPoint { x, y: rect.y },
        Side::Bottom => MapPoint {
            x,
            y: rect.bottom(),
        },
    }
}

/// Distance from `p` to the nearest point on the edge of `rect`.
fn edge_distance(rect: MapRect, p: MapPoint) -> f32 {
    let w = nearest_wall_point(rect, p);
    (p.x - w.x).hypot(p.y - w.y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::areas::{MAP_WORLD_H, MAP_WORLD_W};

    const HOUSE: MapRect = MapRect {
        x: 200.0,
        y: 100.0,
        w: 300.0,
        h: 200.0,
    };

    fn pt(x: f32, y: f32) -> MapPoint {
        MapPoint { x, y }
    }

    #[test]
    fn classifies_inside_on_wall_and_outside() {
        assert_eq!(classify(HOUSE, pt(350.0, 200.0)), WallPlacement::Inside);
        assert_eq!(classify(HOUSE, pt(200.0, 200.0)), WallPlacement::OnWall);
        assert_eq!(classify(HOUSE, pt(195.0, 200.0)), WallPlacement::OnWall);
        assert_eq!(classify(HOUSE, pt(210.0, 200.0)), WallPlacement::OnWall);
        assert_eq!(classify(HOUSE, pt(150.0, 200.0)), WallPlacement::Outside);
        assert_eq!(classify(HOUSE, pt(183.0, 200.0)), WallPlacement::Outside);
        // A corner counts by straight-line distance, not per axis.
        assert_eq!(classify(HOUSE, pt(185.0, 85.0)), WallPlacement::Outside);
        assert_eq!(classify(HOUSE, pt(195.0, 95.0)), WallPlacement::OnWall);
    }

    #[test]
    fn positions_saved_by_older_versions_stay_inside() {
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
            }
        }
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

    /// An area flush with each canvas edge: left/top at 0, right/bottom at the canvas size.
    fn flush_areas() -> [MapRect; 2] {
        [
            MapRect {
                x: 0.0,
                y: 0.0,
                w: 300.0,
                h: 200.0,
            },
            MapRect {
                x: MAP_WORLD_W - 300.0,
                y: MAP_WORLD_H - 200.0,
                w: 300.0,
                h: 200.0,
            },
        ]
    }

    #[test]
    fn a_wall_on_the_canvas_edge_stays_a_wall_after_the_save_clamp() {
        for rect in flush_areas() {
            let walls = [
                pt(rect.x, rect.y + 100.0),
                pt(rect.right(), rect.y + 100.0),
                pt(rect.x + 150.0, rect.y),
                pt(rect.x + 150.0, rect.bottom()),
            ];
            for wall in walls {
                // The saved point is what compute_map_layout shows after a reload.
                let reloaded = wall.sanitize().expect("finite");
                assert_eq!(classify(rect, reloaded), WallPlacement::OnWall, "{wall:?}");
            }
        }
    }

    #[test]
    fn the_wall_snap_never_reaches_an_older_inside_position() {
        // Older versions clamped member cameras into the usable inside; its nearest spot to each
        // wall (the bottom inset is the smallest, 18) must still read as inside.
        for far in [
            pt(0.0, 0.0),
            pt(1000.0, 0.0),
            pt(0.0, 650.0),
            pt(1000.0, 650.0),
        ] {
            let legacy = HOUSE.clamp_point_inside(far);
            assert_eq!(classify(HOUSE, legacy), WallPlacement::Inside, "{legacy:?}");
        }
    }
}
