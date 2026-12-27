//! Which side of the camera the correction popover opens on.

use eframe::egui::{Rect, RectAlign, Vec2};

/// Space between the camera and the popover, pixels, nearest first: it moves away from the camera
/// only when a name is in the way on every side.
const GAPS: [f32; 3] = [8.0, 24.0, 40.0];
/// The largest space, pixels: the popover still stands beside its camera.
const FAR_GAP: f32 = 56.0;

/// How much of the popover may lie over names when no place is free, as a part of its own area.
const SMALL_COVER: f32 = 0.1;

/// The side of `anchor` a popover of `size` opens on, and the space between them: the first of
/// below, above, right and left that stays inside `canvas` and covers none of `avoid`; then the
/// same with the popover centred on the camera, then a little farther away. When none is free,
/// the place that covers the least of the names, if that is little; else the first that stays
/// inside. On a map too small for all of them, the first that stays inside `window`: the popover
/// may run over the header, but never over its camera. Below when even the window is too small.
pub(super) fn pick_side(
    anchor: Rect,
    size: Vec2,
    avoid: &[Rect],
    canvas: Rect,
    window: Rect,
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
    let centred = [
        RectAlign::BOTTOM,
        RectAlign::TOP,
        RectAlign::RIGHT,
        RectAlign::LEFT,
    ];
    let near = || GAPS.iter().flat_map(|gap| sides.map(|side| (side, *gap)));
    let middle = || GAPS.iter().flat_map(|gap| centred.map(|side| (side, *gap)));
    let far = || sides.into_iter().chain(centred).map(|side| (side, FAR_GAP));
    let at = |place: &(RectAlign, f32)| place.0.align_rect(&anchor, size, place.1);
    let fits = |place: &(RectAlign, f32)| canvas.contains_rect(at(place));
    let free = |place: &(RectAlign, f32)| !avoid.iter().any(|r| r.intersects(at(place)));
    let cover = |place: &(RectAlign, f32)| covered(at(place), avoid);
    let places = || near().chain(middle()).chain(far()).filter(fits);
    places()
        .find(free)
        .or_else(|| {
            // `min_by` keeps the first of equals, the nearest to the camera.
            let least = places().min_by(|a, b| cover(a).total_cmp(&cover(b)));
            least.filter(|place| cover(place) <= SMALL_COVER * size.x * size.y)
        })
        .or_else(|| near().find(fits))
        .or_else(|| near().find(|place| window.contains_rect(at(place))))
        .unwrap_or((RectAlign::BOTTOM_START, GAPS[0]))
}

/// The area of `names` that lies under `popover`, square pixels.
fn covered(popover: Rect, names: &[Rect]) -> f32 {
    names
        .iter()
        .filter(|name| name.intersects(popover))
        .map(|name| name.intersect(popover).area())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{pos2, vec2};

    const SIZE: Vec2 = vec2(280.0, 150.0);

    fn canvas() -> Rect {
        Rect::from_min_size(pos2(100.0, 100.0), vec2(1000.0, 700.0))
    }

    /// The app's window: the canvas and the panes around it.
    fn window() -> Rect {
        Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 900.0))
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
        let (side, gap) = pick_side(camera(), SIZE, &[], canvas(), window());
        assert_eq!((side, gap), (RectAlign::BOTTOM_START, GAPS[0]));
    }

    #[test]
    fn a_name_below_sends_it_above() {
        let (side, gap) = pick_side(camera(), SIZE, &[pill(520.0, 500.0)], canvas(), window());
        assert_eq!((side, gap), (RectAlign::TOP_START, GAPS[0]));
    }

    #[test]
    fn names_below_and_above_send_it_right() {
        let names = [pill(495.0, 500.0), pill(495.0, 300.0)];
        let (side, gap) = pick_side(camera(), SIZE, &names, canvas(), window());
        assert_eq!((side, gap), (RectAlign::RIGHT_START, GAPS[0]));
    }

    #[test]
    fn with_the_right_taken_too_it_goes_left() {
        let names = [pill(495.0, 500.0), pill(495.0, 300.0), pill(600.0, 420.0)];
        let (side, gap) = pick_side(camera(), SIZE, &names, canvas(), window());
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
        let place = pick_side(camera(), SIZE, &names, canvas(), window());
        assert_eq!(place, (RectAlign::BOTTOM_START, GAPS[1]));
    }

    #[test]
    fn with_no_side_free_it_opens_below() {
        let (side, gap) = pick_side(camera(), SIZE, &[canvas()], canvas(), window());
        assert_eq!((side, gap), (RectAlign::BOTTOM_START, GAPS[0]));
    }

    #[test]
    fn with_every_side_named_it_still_stays_inside_the_canvas() {
        let corner = Rect::from_min_size(pos2(830.0, 660.0), vec2(60.0, 50.0));
        let (side, gap) = pick_side(corner, SIZE, &[canvas()], canvas(), window());
        assert_eq!((side, gap), (RectAlign::TOP_END, GAPS[0]));
    }

    /// The names round the camera that leave none of the first places free, only the middle ones.
    fn corners() -> [Rect; 4] {
        [
            (300.0, 510.0),
            (700.0, 510.0),
            (300.0, 310.0),
            (700.0, 310.0),
        ]
        .map(|(x, y)| pill(x, y))
    }

    #[test]
    fn with_a_name_at_every_corner_it_opens_in_the_middle() {
        let place = pick_side(camera(), SIZE, &corners(), canvas(), window());
        assert_eq!(place, (RectAlign::BOTTOM, GAPS[0]));
    }

    #[test]
    fn with_the_middle_taken_too_it_opens_a_little_farther_away() {
        // One long name ends 50 pixels under the camera; above, right and left are taken.
        let taken = [
            Rect::from_min_size(pos2(110.0, 452.0), vec2(980.0, 48.0)),
            Rect::from_min_size(pos2(110.0, 210.0), vec2(980.0, 150.0)),
        ];
        let place = pick_side(camera(), SIZE, &taken, canvas(), window());
        assert_eq!(place, (RectAlign::BOTTOM_START, FAR_GAP));
    }

    #[test]
    fn with_no_place_free_it_covers_as_little_as_it_can() {
        // Everything is taken, and only the names left of the camera are short.
        let taken = [
            Rect::from_min_max(pos2(480.0, 100.0), pos2(1100.0, 800.0)),
            Rect::from_min_max(pos2(100.0, 100.0), pos2(480.0, 380.0)),
            Rect::from_min_max(pos2(100.0, 540.0), pos2(480.0, 800.0)),
        ];
        let (side, gap) = pick_side(camera(), SIZE, &taken, canvas(), window());
        let cover = |side: RectAlign, gap| covered(side.align_rect(&camera(), SIZE, gap), &taken);
        assert!(cover(side, gap) < 0.25 * cover(RectAlign::BOTTOM_START, GAPS[0]));
    }

    /// Sixteen names at places that differ for each `seed`.
    fn scattered(seed: u32) -> Vec<Rect> {
        let mut n = seed.wrapping_mul(2_654_435_761) | 1;
        let mut next = |most: u32| {
            n ^= n << 13;
            n ^= n >> 17;
            n ^= n << 5;
            100.0 + (n % most) as f32
        };
        (0..16).map(|_| pill(next(930), next(676))).collect()
    }

    #[test]
    fn a_free_first_place_is_never_given_up_for_a_later_one() {
        let first = [
            RectAlign::BOTTOM_START,
            RectAlign::TOP_START,
            RectAlign::RIGHT_START,
            RectAlign::LEFT_START,
            RectAlign::BOTTOM_END,
            RectAlign::TOP_END,
            RectAlign::RIGHT_END,
            RectAlign::LEFT_END,
        ];
        let (mut kept, mut later) = (0, 0);
        for seed in 1..4000 {
            let names = scattered(seed);
            let at = scattered(seed + 9000)[0];
            let place = pick_side(at, SIZE, &names, canvas(), window());
            let shown = place.0.align_rect(&at, SIZE, place.1);
            assert!(canvas().contains_rect(shown), "{seed}: {shown:?}");
            assert!(!shown.intersects(at), "{seed}: covers its own camera");
            let free = [8.0, 24.0, 40.0]
                .iter()
                .flat_map(|gap| first.map(|side| (side, *gap)))
                .find(|(side, gap)| {
                    let shown = side.align_rect(&at, SIZE, *gap);
                    canvas().contains_rect(shown) && !names.iter().any(|r| r.intersects(shown))
                });
            match free {
                Some(free) => {
                    assert_eq!(place, free, "{seed}");
                    kept += 1;
                }
                None => later += 1,
            }
        }
        assert!(kept > 500 && later > 100, "{kept} kept, {later} later");
    }

    #[test]
    fn it_stays_inside_the_canvas_wherever_the_camera_is() {
        for x in (0..=94).map(|n| 100.0 + n as f32 * 10.0) {
            for y in (0..=65).map(|n| 100.0 + n as f32 * 10.0) {
                let at = Rect::from_min_size(pos2(x, y), vec2(60.0, 50.0));
                let (side, gap) = pick_side(at, SIZE, &[], canvas(), window());
                let shown = side.align_rect(&at, SIZE, gap);
                assert!(canvas().contains_rect(shown), "{at:?} {side:?}");
            }
        }
    }

    #[test]
    fn on_a_map_lower_than_the_popover_it_opens_on_the_side_the_window_has_room_on() {
        let low = Rect::from_min_size(pos2(0.0, 220.0), vec2(640.0, 180.0));
        let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 400.0));
        let at = Rect::from_min_size(pos2(150.0, 260.0), vec2(30.0, 30.0));
        let (side, gap) = pick_side(at, SIZE, &[], low, window);
        assert_eq!((side, gap), (RectAlign::TOP_START, GAPS[0]));
    }
}
