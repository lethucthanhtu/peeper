//! The maths behind turning a camera heading on the map: a dragged point to degrees, the arrow
//! keys to a new heading, the heading to a compass point, and the draft heading the question card
//! and the arrow share. No drawing and no egui state, so it is all unit tested.
//!
//! A heading is in degrees clockwise from map up (0 = up, 90 = right), the same convention as the
//! camera cones: the direction on the site plane is `(sin, cos)` with +y up.

use eframe::egui::Pos2;

use camdeck_sitemap::CameraKey;
use camdeck_sitemap::build::wrap_deg;

/// One Left or Right key press turns the heading by this many degrees.
pub const STEP_DEG: f32 = 5.0;
/// With Shift held, one key press turns the heading by this many degrees.
pub const SHIFT_STEP_DEG: f32 = 15.0;
/// A drag closer than this to the camera has no clear direction, so the heading stays put.
const MIN_DRAG_PX: f32 = 6.0;

/// The heading, in degrees clockwise from map up, of the point `to` as seen from `centre`, both
/// on screen (y grows downwards). `None` when `to` is too close to `centre` to point anywhere.
pub fn bearing_deg(centre: Pos2, to: Pos2) -> Option<f32> {
    let dx = to.x - centre.x;
    let up = centre.y - to.y;
    if dx.hypot(up) < MIN_DRAG_PX {
        return None;
    }
    Some(wrap_deg(dx.atan2(up).to_degrees()))
}

/// The screen point `len` pixels from `centre` in the direction `deg` (the inverse of
/// [`bearing_deg`]).
pub fn tip(centre: Pos2, deg: f32, len: f32) -> Pos2 {
    let a = deg.to_radians();
    Pos2::new(centre.x + a.sin() * len, centre.y - a.cos() * len)
}

/// The heading after `steps` key presses (positive turns clockwise), 5 degrees a press or 15 with
/// Shift, wrapped to `[0, 360)`.
pub fn turned(deg: f32, steps: i32, shift: bool) -> f32 {
    let step = if shift { SHIFT_STEP_DEG } else { STEP_DEG };
    wrap_deg(deg + step * steps as f32)
}

/// A heading as the whole degrees the owner reads and types, 0 to 359.
pub fn shown_deg(yaw: f32) -> u16 {
    let whole = wrap_deg(yaw).round() as i32;
    whole.rem_euclid(360) as u16
}

/// The eight compass points, for a heading said in words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compass {
    /// Map up.
    North,
    /// Up and right.
    NorthEast,
    /// Right.
    East,
    /// Down and right.
    SouthEast,
    /// Down.
    South,
    /// Down and left.
    SouthWest,
    /// Left.
    West,
    /// Up and left.
    NorthWest,
}

impl Compass {
    /// The compass point nearest to the heading `deg`; each point covers 45 degrees around its
    /// own heading, so 22 degrees is still north and 23 is north-east.
    pub fn of(deg: f32) -> Self {
        const ALL: [Compass; 8] = [
            Compass::North,
            Compass::NorthEast,
            Compass::East,
            Compass::SouthEast,
            Compass::South,
            Compass::SouthWest,
            Compass::West,
            Compass::NorthWest,
        ];
        let sector = ((wrap_deg(deg) + 22.5) / 45.0).floor() as usize;
        ALL[sector % ALL.len()]
    }
}

/// The heading the owner is turning for one open question. It starts at the guess and is thrown
/// away when the question changes to another camera or another guess.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    /// The camera being asked about.
    cam: CameraKey,
    /// The guess the question carried when this draft started.
    guess: f32,
    /// The heading now, in `[0, 360)`.
    pub deg: f32,
}

impl Draft {
    /// The draft for the question about `cam` with guess `guess`: the one already in `slot` when
    /// it belongs to this question, else a new one starting at the guess.
    pub fn sync<'a>(slot: &'a mut Option<Draft>, cam: &CameraKey, guess: f32) -> &'a mut Draft {
        let same = slot
            .as_ref()
            .is_some_and(|d| d.cam == *cam && d.guess.to_bits() == guess.to_bits());
        if !same {
            *slot = None;
        }
        slot.get_or_insert_with(|| Draft {
            cam: cam.clone(),
            guess,
            deg: wrap_deg(guess),
        })
    }

    /// The camera this draft is about.
    pub fn cam(&self) -> &CameraKey {
        &self.cam
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32) -> Pos2 {
        Pos2::new(x, y)
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn bearing_follows_the_four_directions() {
        let c = at(100.0, 100.0);
        assert!(near(bearing_deg(c, at(100.0, 40.0)).unwrap_or(-1.0), 0.0));
        assert!(near(bearing_deg(c, at(160.0, 100.0)).unwrap_or(-1.0), 90.0));
        assert!(near(
            bearing_deg(c, at(100.0, 160.0)).unwrap_or(-1.0),
            180.0
        ));
        assert!(near(bearing_deg(c, at(40.0, 100.0)).unwrap_or(-1.0), 270.0));
    }

    #[test]
    fn bearing_between_the_axes() {
        let c = at(0.0, 0.0);
        assert!(near(bearing_deg(c, at(50.0, -50.0)).unwrap_or(-1.0), 45.0));
        assert!(near(
            bearing_deg(c, at(-50.0, -50.0)).unwrap_or(-1.0),
            315.0
        ));
    }

    #[test]
    fn bearing_is_none_on_top_of_the_camera() {
        let c = at(10.0, 10.0);
        assert_eq!(bearing_deg(c, c), None);
        assert_eq!(bearing_deg(c, at(12.0, 12.0)), None);
    }

    #[test]
    fn tip_and_bearing_are_inverse() {
        let c = at(30.0, 80.0);
        for deg in [0.0, 17.0, 90.0, 133.0, 180.0, 271.0, 359.0] {
            let back = bearing_deg(c, tip(c, deg, 40.0)).unwrap_or(-1.0);
            assert!(near(back, deg), "{deg} came back as {back}");
        }
    }

    #[test]
    fn tip_points_up_for_zero() {
        let t = tip(at(10.0, 10.0), 0.0, 20.0);
        assert!(near(t.x, 10.0) && near(t.y, -10.0));
    }

    #[test]
    fn keys_turn_by_five_or_fifteen_with_shift() {
        assert!(near(turned(100.0, 1, false), 105.0));
        assert!(near(turned(100.0, -1, false), 95.0));
        assert!(near(turned(100.0, 1, true), 115.0));
        assert!(near(turned(100.0, -1, true), 85.0));
        assert!(near(turned(100.0, 0, true), 100.0));
    }

    #[test]
    fn keys_wrap_around_north() {
        assert!(near(turned(358.0, 1, false), 3.0));
        assert!(near(turned(2.0, -1, false), 357.0));
        assert!(near(turned(350.0, 1, true), 5.0));
    }

    #[test]
    fn shown_degrees_are_whole_and_never_negative() {
        assert_eq!(shown_deg(0.0), 0);
        assert_eq!(shown_deg(-90.0), 270);
        assert_eq!(shown_deg(-180.0), 180);
        assert_eq!(shown_deg(179.6), 180);
        assert_eq!(shown_deg(359.7), 0);
        assert_eq!(shown_deg(-0.2), 0);
        assert_eq!(shown_deg(725.0), 5);
    }

    #[test]
    fn compass_points_sit_on_their_headings() {
        assert_eq!(Compass::of(0.0), Compass::North);
        assert_eq!(Compass::of(45.0), Compass::NorthEast);
        assert_eq!(Compass::of(90.0), Compass::East);
        assert_eq!(Compass::of(135.0), Compass::SouthEast);
        assert_eq!(Compass::of(180.0), Compass::South);
        assert_eq!(Compass::of(225.0), Compass::SouthWest);
        assert_eq!(Compass::of(270.0), Compass::West);
        assert_eq!(Compass::of(315.0), Compass::NorthWest);
    }

    #[test]
    fn compass_edges_and_wrap() {
        assert_eq!(Compass::of(22.0), Compass::North);
        assert_eq!(Compass::of(23.0), Compass::NorthEast);
        assert_eq!(Compass::of(337.0), Compass::NorthWest);
        assert_eq!(Compass::of(338.0), Compass::North);
        assert_eq!(Compass::of(359.9), Compass::North);
        assert_eq!(Compass::of(-90.0), Compass::West);
    }

    fn cam(name: &str) -> CameraKey {
        CameraKey(name.to_owned())
    }

    #[test]
    fn a_draft_starts_at_the_guess() {
        let mut slot = None;
        let d = Draft::sync(&mut slot, &cam("a"), 120.0);
        assert!(near(d.deg, 120.0));
    }

    #[test]
    fn a_draft_is_wrapped() {
        let mut slot = None;
        assert!(near(Draft::sync(&mut slot, &cam("a"), -90.0).deg, 270.0));
    }

    #[test]
    fn a_draft_keeps_its_turns_while_the_question_stays() {
        let mut slot = None;
        Draft::sync(&mut slot, &cam("a"), 120.0).deg = 200.0;
        assert!(near(Draft::sync(&mut slot, &cam("a"), 120.0).deg, 200.0));
    }

    #[test]
    fn a_draft_resets_for_another_camera_or_guess() {
        let mut slot = None;
        Draft::sync(&mut slot, &cam("a"), 120.0).deg = 200.0;
        assert!(near(Draft::sync(&mut slot, &cam("b"), 120.0).deg, 120.0));
        Draft::sync(&mut slot, &cam("b"), 120.0).deg = 10.0;
        assert!(near(Draft::sync(&mut slot, &cam("b"), 45.0).deg, 45.0));
    }

    #[test]
    fn a_draft_knows_its_camera() {
        let mut slot = None;
        let d = Draft::sync(&mut slot, &cam("a"), 0.0);
        assert_eq!(d.cam(), &cam("a"));
    }
}
