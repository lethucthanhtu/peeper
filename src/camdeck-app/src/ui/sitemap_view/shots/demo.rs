//! The demo site of the shots, as the approved mockup draws it: seven invented cameras, five
//! outside and two inside the house, and four areas outside. No walls and no blind-spot numbers:
//! those belong to a slice that is not built (S6).

/// One demo camera.
pub(super) struct Cam {
    pub vi: &'static str,
    pub en: &'static str,
    /// Metres from the Gate camera, north up.
    pub at: [f32; 2],
    /// Where it faces, degrees clockwise from north.
    pub yaw: f32,
    /// How wide it sees, degrees.
    pub hfov: f32,
    /// How far its cone goes, metres.
    pub reach: f32,
    pub indoor: bool,
    /// The owner put it on the map, so its place is Good; the others are placed by the build.
    pub by_owner: bool,
}

pub(super) const GATE: usize = 0;
pub(super) const SIDE: usize = 3;
pub(super) const GARDEN: usize = 4;
pub(super) const KITCHEN: usize = 6;

/// The cameras that turn, and how many degrees a scan saw of each, half on each side of home.
pub(super) const TURNS: [(usize, f32); 2] = [(GATE, 180.0), (GARDEN, 140.0)];

const OUTDOOR: Cam = Cam {
    vi: "",
    en: "",
    at: [0.0, 0.0],
    yaw: 0.0,
    hfov: 90.0,
    reach: 7.9,
    indoor: false,
    by_owner: false,
};
const INDOOR: Cam = Cam {
    indoor: true,
    ..OUTDOOR
};

/// The mockup's cameras in its order, its 24 px to the metre read back into metres.
pub(super) const CAMS: [Cam; 7] = [
    Cam {
        vi: "Cam Cổng",
        en: "Gate cam",
        yaw: 90.0,
        hfov: 76.0,
        by_owner: true,
        ..OUTDOOR
    },
    Cam {
        vi: "Cam Sân",
        en: "Yard cam",
        at: [15.2, -4.3],
        hfov: 120.0,
        reach: 13.3,
        ..OUTDOOR
    },
    Cam {
        vi: "Cam Hiên",
        en: "Porch cam",
        at: [13.7, -14.8],
        yaw: 180.0,
        hfov: 130.0,
        by_owner: true,
        ..OUTDOOR
    },
    Cam {
        vi: "Cam Hông",
        en: "Side cam",
        at: [20.6, -7.8],
        yaw: 90.0,
        hfov: 100.0,
        ..OUTDOOR
    },
    Cam {
        vi: "Cam Vườn",
        en: "Garden cam",
        at: [26.4, -17.9],
        yaw: 270.0,
        hfov: 80.0,
        reach: 10.8,
        ..OUTDOOR
    },
    Cam {
        vi: "Cam Phòng khách",
        en: "Living room cam",
        at: [9.4, -6.4],
        yaw: 130.0,
        reach: 5.4,
        by_owner: true,
        ..INDOOR
    },
    Cam {
        vi: "Cam Bếp",
        en: "Kitchen cam",
        at: [18.9, -9.2],
        yaw: 225.0,
        reach: 4.2,
        ..INDOOR
    },
];

/// The areas: Vietnamese name, English name, cameras. The indoor cameras are in none.
pub(super) const AREAS: [(&str, &str, &[usize]); 4] = [
    ("Lối vào", "Entrance", &[GATE]),
    ("Sân trước", "Front yard", &[1, SIDE]),
    ("Hiên", "Porch", &[2]),
    ("Vườn", "Garden", &[GARDEN]),
];

/// Where people walk to from the Gate camera, and how often: the Yard often enough to be learned
/// (20 walks), the Side camera not yet.
pub(super) const ROUTES: [(usize, u32); 2] = [(1, 26), (SIDE, 9)];

/// A blind spot the owner named: its names, first cell, width and depth in cells.
pub(super) struct Spot {
    pub vi: &'static str,
    pub en: &'static str,
    pub cell: (i32, i32),
    pub w: i32,
    pub h: i32,
}

/// The mockup's three blind spots: 224 m², 19 m² and 4 m².
pub(super) const SPOTS: [Spot; 3] = [
    Spot {
        vi: "Trong nhà",
        en: "Inside the house",
        cell: (52, -60),
        w: 64,
        h: 56,
    },
    Spot {
        vi: "Lối bên trái",
        en: "Left passage",
        cell: (0, -72),
        w: 16,
        h: 19,
    },
    Spot {
        vi: "Góc vườn",
        en: "Garden corner",
        cell: (90, -100),
        w: 8,
        h: 8,
    },
];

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
