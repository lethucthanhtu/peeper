//! The demo site of the shots, as the approved mockup draws it: seven invented cameras, five
//! outside and two inside the house, and four areas outside. No walls, no blind-spot or
//! prediction numbers: those belong to slices that are not built (S2, S6).

/// One demo camera: its names, where it stands (metres from the Gate camera, north up), where it
/// faces (degrees clockwise from north) and whether it is inside the house.
pub(super) struct Cam {
    pub vi: &'static str,
    pub en: &'static str,
    pub at: [f32; 2],
    pub yaw: f32,
    pub indoor: bool,
}

pub(super) const GATE: usize = 0;
pub(super) const SIDE: usize = 3;
pub(super) const GARDEN: usize = 4;
pub(super) const KITCHEN: usize = 6;

/// The mockup's cameras in its order, its 24 px to the metre read back into metres.
pub(super) const CAMS: [Cam; 7] = [
    cam("Cam Cổng", "Gate cam", [0.0, 0.0], 90.0, false),
    cam("Cam Sân", "Yard cam", [15.2, -4.3], 0.0, false),
    cam("Cam Hiên", "Porch cam", [13.7, -14.8], 180.0, false),
    cam("Cam Hông", "Side cam", [20.6, -7.8], 90.0, false),
    cam("Cam Vườn", "Garden cam", [26.4, -17.9], 270.0, false),
    cam(
        "Cam Phòng khách",
        "Living room cam",
        [9.4, -6.4],
        130.0,
        true,
    ),
    cam("Cam Bếp", "Kitchen cam", [18.9, -9.2], 225.0, true),
];

const fn cam(vi: &'static str, en: &'static str, at: [f32; 2], yaw: f32, indoor: bool) -> Cam {
    Cam {
        vi,
        en,
        at,
        yaw,
        indoor,
    }
}

/// The areas: Vietnamese name, English name, cameras. The indoor cameras are in none.
pub(super) const AREAS: [(&str, &str, &[usize]); 4] = [
    ("Lối vào", "Entrance", &[GATE]),
    ("Sân trước", "Front yard", &[1, SIDE]),
    ("Hiên", "Porch", &[2]),
    ("Vườn", "Garden", &[GARDEN]),
];

/// The blind spots the owner drew, unnamed so the app names them: first cell, width and depth
/// in cells. 224 m², 19 m² and 4 m².
pub(super) const SPOTS: [((i32, i32), i32, i32); 3] =
    [((52, -60), 64, 56), ((0, -72), 16, 19), ((90, -100), 8, 8)];

#[cfg(test)]
mod tests {
    use super::{AREAS, CAMS};

    #[test]
    fn the_demo_site_has_seven_cameras_two_of_them_indoors() {
        assert_eq!(CAMS.len(), 7);
        let indoor: Vec<_> = CAMS.iter().filter(|c| c.indoor).map(|c| c.en).collect();
        assert_eq!(indoor, ["Living room cam", "Kitchen cam"]);
    }

    #[test]
    fn every_outdoor_camera_is_in_one_area_and_no_indoor_one_is() {
        let mut seen: Vec<usize> = AREAS.iter().flat_map(|a| a.2.iter().copied()).collect();
        seen.sort_unstable();
        let outdoor: Vec<usize> = (0..CAMS.len()).filter(|&n| !CAMS[n].indoor).collect();
        assert_eq!(seen, outdoor);
    }
}
