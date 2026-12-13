//! The maths behind a camera heading on the map: a heading to a screen point, to the whole degrees
//! the owner reads and to a compass point. No drawing and no egui state, so it is all unit tested.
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
}
