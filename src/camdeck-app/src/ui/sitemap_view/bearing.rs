//! The maths behind a camera heading on the map: a heading to a screen point, to the whole degrees
//! the owner reads and to a way on the map (up, right). No drawing and no egui state, so it is all
//! unit tested.
//!
//! A heading is in degrees clockwise from map up (0 = up, 90 = right), the same convention as the
//! camera cones: the direction on the site plane is `(sin, cos)` with +y up.

use eframe::egui::Pos2;

use camdeck_sitemap::build::wrap_deg;

/// The screen point `len` pixels from `centre` (y grows downwards) in the direction `deg`.
pub fn tip(centre: Pos2, deg: f32, len: f32) -> Pos2 {
    let a = deg.to_radians();
    Pos2::new(centre.x + a.sin() * len, centre.y - a.cos() * len)
}

/// The heading from `centre` to the screen point `to`, degrees: the way back from [`tip`].
pub fn towards(centre: Pos2, to: Pos2) -> f32 {
    let d = to - centre;
    d.x.atan2(-d.y).to_degrees()
}

/// A heading as the whole degrees the owner reads and types, 0 to 359.
pub fn shown_deg(yaw: f32) -> u16 {
    let whole = wrap_deg(yaw).round() as i32;
    whole.rem_euclid(360) as u16
}

/// Which way on the map, for a heading said in words. The map does not know where north is, so
/// these are never compass points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Up,
    Right,
    Down,
    Left,
}

impl Way {
    /// The way nearest to the heading `deg`; each covers 90 degrees around its own heading, so 44
    /// degrees is still up and 45 is right.
    pub fn of(deg: f32) -> Self {
        const ALL: [Way; 4] = [Way::Up, Way::Right, Way::Down, Way::Left];
        let quarter = ((wrap_deg(deg) + 45.0) / 90.0).floor() as usize;
        ALL[quarter % ALL.len()]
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
    fn tip_points_up_for_zero() {
        let t = tip(at(10.0, 10.0), 0.0, 20.0);
        assert!(near(t.x, 10.0) && near(t.y, -10.0));
    }

    #[test]
    fn towards_undoes_tip() {
        for deg in [0.0, 45.0, 90.0, 179.0, -90.0] {
            let to = tip(at(10.0, 10.0), deg, 50.0);
            assert!(near(towards(at(10.0, 10.0), to), deg), "{deg}");
        }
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
    fn a_heading_is_the_way_it_is_nearest_to() {
        for (deg, way) in [
            (0.0, Way::Up),
            (90.0, Way::Right),
            (180.0, Way::Down),
            (270.0, Way::Left),
            (44.0, Way::Up),
            (45.0, Way::Right),
            (314.0, Way::Left),
            (315.0, Way::Up),
            (359.9, Way::Up),
            (-90.0, Way::Left),
        ] {
            assert_eq!(Way::of(deg), way, "{deg}");
        }
    }
}
