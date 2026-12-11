//! Where a camera marker sits relative to its area's walls on the 2D sketch map.
//!
//! A camera keeps its area membership wherever it is drawn: inside the area, on one of its
//! walls (an outdoor camera mounted on the house), or outside it (a camera on a pole in the
//! yard). The placement is derived from the saved position, never stored separately.

use crate::areas::{MAP_POINT_PAD, MapPoint, MapRect, ResolvedAreaRect, area_at_point};

/// Distance in world units within which a marker centre counts as being on an area wall,
/// and onto which a pointer drop snaps.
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
#[must_use]
pub fn nearest_wall_point(rect: MapRect, p: MapPoint) -> MapPoint {
    if rect.contains(p) {
        on_side(rect, nearest_side(rect, p), p)
    } else {
        MapPoint {
            x: p.x.clamp(rect.x, rect.right()),
            y: p.y.clamp(rect.y, rect.bottom()),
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
        WallPlacement::OnWall => wall_spot(rect, nearest_side(rect, p), p),
        WallPlacement::Inside => rect.clamp_point_inside(p),
        WallPlacement::Outside => p,
    }
}

/// Final position of a camera moved by an arrow key from `from` to `to` for an area at `rect`.
///
/// A step lands where asked, so it crosses a wall freely, except inside the margin that keeps
/// markers clear of the title header and the walls: a step out of the usable interior lands on
/// the wall it heads for, and any other step into the margin lands in the usable interior
/// (unless it is already on the wall). Every result is clamped to the map canvas.
#[must_use]
pub fn settle_nudge(rect: MapRect, from: MapPoint, to: MapPoint) -> MapPoint {
    let to = to.sanitize().unwrap_or(to);
    let usable = rect.clamp_point_inside(to);
    if !rect.contains(to) || usable == to {
        return to;
    }
    let leaving =
        classify(rect, from) == WallPlacement::Inside && rect.clamp_point_inside(from) == from;
    if leaving {
        wall_spot(rect, heading(from, to), to)
    } else if classify(rect, to) == WallPlacement::OnWall {
        to
    } else {
        usable
    }
}

/// New position of a member camera when its area is resized from `prev` to `next`: inside
/// cameras stay inside, a wall camera stays on the same wall, outside cameras do not move.
#[must_use]
pub fn follow_resize(prev: MapRect, next: MapRect, p: MapPoint) -> MapPoint {
    match classify(prev, p) {
        WallPlacement::Inside => next.clamp_point_inside(p),
        WallPlacement::OnWall => wall_spot(next, nearest_side(prev, p), p),
        WallPlacement::Outside => p,
    }
}

/// The area a camera belongs to after a move to `p`: the area under `p`, else an area whose
/// wall `p` is on (the current area first, then the nearest wall), else the camera's current
/// area (moving outside never unassigns it).
#[must_use]
pub fn drop_area<'a>(
    areas: &'a [ResolvedAreaRect],
    p: MapPoint,
    current: Option<&'a str>,
) -> Option<&'a str> {
    let on_wall = || {
        areas
            .iter()
            .filter(move |a| classify(a.rect, p) == WallPlacement::OnWall)
    };
    area_at_point(areas, p)
        .or_else(|| {
            on_wall()
                .find(|a| Some(a.id.as_str()) == current)
                .or_else(|| {
                    on_wall().min_by(|a, b| {
                        edge_distance(a.rect, p).total_cmp(&edge_distance(b.rect, p))
                    })
                })
                .map(|a| a.id.as_str())
        })
        .or(current)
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

/// The wall a move from `from` to `to` heads for, by its dominant direction.
fn heading(from: MapPoint, to: MapPoint) -> Side {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    match (dx.abs() >= dy.abs(), dx < 0.0, dy < 0.0) {
        (true, true, _) => Side::Left,
        (true, false, _) => Side::Right,
        (false, _, true) => Side::Top,
        (false, _, false) => Side::Bottom,
    }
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

/// Where a camera on `side` of `rect` is saved: on the wall, clamped to the canvas like every
/// saved point, so it reads the same after a reload.
fn wall_spot(rect: MapRect, side: Side, p: MapPoint) -> MapPoint {
    let wall = on_side(rect, side, p);
    wall.sanitize().unwrap_or(wall)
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
        assert_eq!(classify(HOUSE, pt(183.0, 200.0)), WallPlacement::Outside);
        // A corner counts by straight-line distance, not per axis.
        assert_eq!(classify(HOUSE, pt(185.0, 85.0)), WallPlacement::Outside);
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
            let probes = [
                pt(rect.x + 4.0, rect.y + 100.0),
                pt(rect.right() - 4.0, rect.y + 100.0),
                pt(rect.x + 150.0, rect.y + 4.0),
                pt(rect.x + 150.0, rect.bottom() - 4.0),
            ];
            for probe in probes {
                let dropped = settle_drop(rect, probe);
                // The saved point is what compute_map_layout shows after a reload.
                let reloaded = dropped.sanitize().expect("finite");
                assert_eq!(dropped, reloaded, "{probe:?} saves off-canvas");
                assert_eq!(classify(rect, reloaded), WallPlacement::OnWall, "{probe:?}");
                let smaller = MapRect {
                    w: rect.w - 20.0,
                    h: rect.h - 20.0,
                    ..rect
                };
                let resized = follow_resize(rect, smaller, reloaded);
                assert_eq!(resized.sanitize(), Some(resized), "{probe:?}");
                assert_eq!(
                    classify(smaller, resized),
                    WallPlacement::OnWall,
                    "{probe:?}"
                );
            }
        }
    }

    #[test]
    fn a_camera_on_the_wall_moves_with_the_area_onto_the_canvas_edge() {
        // MoveArea shifts saved markers with MapPoint::translated.
        let on_left = pt(200.0, 200.0);
        let on_bottom = pt(350.0, 300.0);
        let moved = MapRect {
            x: 0.0,
            y: MAP_WORLD_H - HOUSE.h,
            ..HOUSE
        };
        let (dx, dy) = (moved.x - HOUSE.x, moved.y - HOUSE.y);
        for cam in [on_left, on_bottom] {
            assert_eq!(classify(HOUSE, cam), WallPlacement::OnWall);
            let after = cam.translated(dx, dy);
            assert_eq!(classify(moved, after), WallPlacement::OnWall, "{cam:?}");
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

    #[test]
    fn growing_an_area_keeps_a_wall_camera_on_the_same_wall() {
        let wider = MapRect { w: 400.0, ..HOUSE };
        assert_eq!(
            follow_resize(HOUSE, wider, pt(500.0, 150.0)),
            pt(600.0, 150.0)
        );
        let taller = MapRect { h: 300.0, ..HOUSE };
        assert_eq!(
            follow_resize(HOUSE, taller, pt(300.0, 300.0)),
            pt(300.0, 400.0)
        );
        assert_eq!(
            follow_resize(HOUSE, taller, pt(200.0, 280.0)),
            pt(200.0, 280.0)
        );
    }

    #[test]
    fn a_key_step_skips_the_inside_margin_both_ways() {
        // A legacy camera at the top of the usable interior, just under the title header.
        let top_inner = HOUSE.clamp_point_inside(pt(350.0, 0.0));
        let up = pt(top_inner.x, top_inner.y - 25.0);
        assert_eq!(settle_nudge(HOUSE, top_inner, up), pt(350.0, HOUSE.y));
        // Further up crosses the wall freely and lands where asked.
        let out = pt(350.0, HOUSE.y - 25.0);
        assert_eq!(settle_nudge(HOUSE, pt(350.0, HOUSE.y), out), out);
        // Coming back in: from the wall, a step into the header lands below it.
        let into_header = pt(350.0, HOUSE.y + 25.0);
        assert_eq!(
            settle_nudge(HOUSE, pt(350.0, HOUSE.y), into_header),
            top_inner
        );
        // A step that stays in the usable interior or on the wall is untouched.
        let inner = pt(350.0, 200.0);
        assert_eq!(settle_nudge(HOUSE, pt(325.0, 200.0), inner), inner);
        let near_wall = pt(HOUSE.x + 5.0, 200.0);
        assert_eq!(
            settle_nudge(HOUSE, pt(HOUSE.x - 20.0, 200.0), near_wall),
            near_wall
        );
        // A sideways step out of the interior lands on the wall it heads for.
        let left_inner = HOUSE.clamp_point_inside(pt(0.0, 200.0));
        assert_eq!(
            settle_nudge(HOUSE, left_inner, pt(left_inner.x - 10.0, 200.0)),
            pt(HOUSE.x, 200.0)
        );
        // Never off the canvas.
        let edge = settle_nudge(HOUSE, pt(30.0, 30.0), pt(-20.0, -20.0));
        assert_eq!(edge.sanitize(), Some(edge));
    }

    #[test]
    fn a_wall_point_shared_by_two_areas_prefers_the_current_then_the_nearest() {
        let shed = MapRect {
            x: 510.0,
            y: 100.0,
            w: 200.0,
            h: 150.0,
        };
        let areas = [area("house", HOUSE), area("shed", shed)];
        // Between the two walls, nearer the house wall.
        let gap = pt(503.0, 200.0);
        assert_eq!(drop_area(&areas, gap, Some("shed")), Some("shed"));
        assert_eq!(drop_area(&areas, gap, Some("house")), Some("house"));
        assert_eq!(drop_area(&areas, gap, None), Some("house"));
        assert_eq!(drop_area(&areas, gap, Some("garage")), Some("house"));
    }
}
