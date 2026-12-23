//! Which side of the camera the correction popover opens on.

use eframe::egui::{Rect, RectAlign, Vec2};

/// Space between the camera and the popover, pixels, nearest first: it moves away from the camera
/// only when a name is in the way on every side.
const GAPS: [f32; 3] = [8.0, 24.0, 40.0];

/// The side of `anchor` a popover of `size` opens on, and the space between them: the first of
/// below, above, right and left that stays inside `canvas` and covers none of `avoid`. When none
/// is free, the first that stays inside; below when none does.
pub(super) fn pick_side(
    anchor: Rect,
    size: Vec2,
    avoid: &[Rect],
    canvas: Rect,
) -> (RectAlign, f32) {
    let sides = [
        RectAlign::BOTTOM_START,
        RectAlign::TOP_START,
        RectAlign::RIGHT_START,
        RectAlign::LEFT_START,
        // Near the canvas's right or lower edge only these fit.
        RectAlign::BOTTOM_END,
        RectAlign::TOP_END,
        RectAlign::RIGHT_END,
        RectAlign::LEFT_END,
    ];
    let places = || GAPS.iter().flat_map(|gap| sides.map(|side| (side, *gap)));
    let at = |place: &(RectAlign, f32)| place.0.align_rect(&anchor, size, place.1);
    let fits = |place: &(RectAlign, f32)| canvas.contains_rect(at(place));
    let free = |place: &(RectAlign, f32)| !avoid.iter().any(|r| r.intersects(at(place)));
    let best = places().find(|place| fits(place) && free(place));
    best.or_else(|| places().find(fits))
        .unwrap_or((RectAlign::BOTTOM_START, GAPS[0]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{pos2, vec2};

    const SIZE: Vec2 = vec2(280.0, 150.0);

    fn canvas() -> Rect {
        Rect::from_min_size(pos2(100.0, 100.0), vec2(1000.0, 700.0))
    }

    fn camera() -> Rect {
        Rect::from_min_size(pos2(500.0, 400.0), vec2(60.0, 50.0))
    }

    /// A name pill that starts at `x`, `y`.
    fn pill(x: f32, y: f32) -> Rect {
        Rect::from_min_size(pos2(x, y), vec2(70.0, 24.0))
    }

    #[test]
    fn a_free_canvas_opens_it_below() {
        let (side, gap) = pick_side(camera(), SIZE, &[], canvas());
        assert_eq!((side, gap), (RectAlign::BOTTOM_START, GAPS[0]));
    }

    #[test]
    fn a_name_below_sends_it_above() {
        let (side, gap) = pick_side(camera(), SIZE, &[pill(520.0, 500.0)], canvas());
        assert_eq!((side, gap), (RectAlign::TOP_START, GAPS[0]));
    }

    #[test]
    fn names_below_and_above_send_it_right() {
        let names = [pill(495.0, 500.0), pill(495.0, 300.0)];
        let (side, gap) = pick_side(camera(), SIZE, &names, canvas());
        assert_eq!((side, gap), (RectAlign::RIGHT_START, GAPS[0]));
    }

    #[test]
    fn with_the_right_taken_too_it_goes_left() {
        let names = [pill(495.0, 500.0), pill(495.0, 300.0), pill(600.0, 420.0)];
        let (side, gap) = pick_side(camera(), SIZE, &names, canvas());
        assert_eq!((side, gap), (RectAlign::LEFT_START, GAPS[0]));
    }

    #[test]
    fn with_a_name_close_on_every_side_it_opens_farther_away() {
        // The lower name ends 20 pixels under the camera, so the next gap clears it.
        let below = Rect::from_min_size(pos2(300.0, 452.0), vec2(500.0, 18.0));
        let names = [
            below,
            pill(495.0, 300.0),
            pill(600.0, 420.0),
            pill(400.0, 420.0),
        ];
        let place = pick_side(camera(), SIZE, &names, canvas());
        assert_eq!(place, (RectAlign::BOTTOM_START, GAPS[1]));
    }

    #[test]
    fn with_no_side_free_it_opens_below() {
        let (side, gap) = pick_side(camera(), SIZE, &[canvas()], canvas());
        assert_eq!((side, gap), (RectAlign::BOTTOM_START, GAPS[0]));
    }

    #[test]
    fn with_every_side_named_it_still_stays_inside_the_canvas() {
        let corner = Rect::from_min_size(pos2(830.0, 660.0), vec2(60.0, 50.0));
        let (side, gap) = pick_side(corner, SIZE, &[canvas()], canvas());
        assert_eq!((side, gap), (RectAlign::TOP_END, GAPS[0]));
    }

    #[test]
    fn it_stays_inside_the_canvas_wherever_the_camera_is() {
        for x in (0..=94).map(|n| 100.0 + n as f32 * 10.0) {
            for y in (0..=65).map(|n| 100.0 + n as f32 * 10.0) {
                let at = Rect::from_min_size(pos2(x, y), vec2(60.0, 50.0));
                let (side, gap) = pick_side(at, SIZE, &[], canvas());
                let shown = side.align_rect(&at, SIZE, gap);
                assert!(canvas().contains_rect(shown), "{at:?} {side:?}");
            }
        }
    }
}
