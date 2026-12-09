use super::*;

/// Marks the cells `x0..x1` x `y0..y1` (cell indices) as ground seen by `cam`.
fn paint(grid: &mut OccupancyGrid, cam: u8, x: core::ops::Range<i32>, y: core::ops::Range<i32>) {
    for cx in x {
        for cy in y.clone() {
            grid.mark(cam, (cx, cy), Cell::Ground);
        }
    }
}

#[test]
fn blind_spot_between_two_cones() {
    // Two 20 m x 20 m covered areas with a 4 m gap between them.
    let mut grid = OccupancyGrid::covering([-10.0, -10.0], [60.0, 30.0]);
    paint(&mut grid, 0, 0..80, 0..80);
    paint(&mut grid, 1, 96..176, 0..80);

    let spots = grid.blind_spots();
    assert_eq!(spots.len(), 1, "{spots:?}");
    let spot = &spots[0];
    assert_eq!(spot.id, 1);
    let gap_m2 = 4.0 * 20.0;
    assert!(
        (spot.area_m2 - gap_m2).abs() <= gap_m2 * 0.1,
        "{}",
        spot.area_m2
    );
    assert_eq!(spot.cells.len(), 16 * 80);
    assert!(
        (spot.centroid_m[0] - 22.0).abs() < 0.2,
        "{:?}",
        spot.centroid_m
    );
    assert!(
        (spot.centroid_m[1] - 10.0).abs() < 0.2,
        "{:?}",
        spot.centroid_m
    );
}

#[test]
fn two_real_cones_leave_a_gap_between_them() {
    let mut grid = OccupancyGrid::covering([-20.0, -5.0], [60.0, 40.0]);
    let half_fov = 20f32.to_radians();
    // Both cameras look along +y; their cones are 20 m apart and only meet far away or never.
    grid.mark_cone(0, [0.0, 0.0], 0.0, half_fov, 30.0);
    grid.mark_cone(1, [30.0, 0.0], 0.0, half_fov, 30.0);
    // Bracketed on both sides at y = 20 m: the cones are 7.3 m half-wide there.
    assert_eq!(grid.seen_by(grid.cell_at([0.0, 20.0])), 0b01);
    assert_eq!(grid.seen_by(grid.cell_at([30.0, 20.0])), 0b10);
    assert_eq!(grid.seen_by(grid.cell_at([15.0, 20.0])), 0);
    let spots = grid.blind_spots();
    assert_eq!(spots.len(), 1, "{spots:?}");
    let [cx, cy] = spots[0].centroid_m;
    assert!(
        (cx - 15.0).abs() < 0.5 && cy > 5.0,
        "{:?}",
        spots[0].centroid_m
    );
}

#[test]
fn no_blind_spot_outside_extent() {
    let mut grid = OccupancyGrid::covering([-10.0, -10.0], [60.0, 40.0]);
    assert!(grid.blind_spots().is_empty(), "an empty grid has no extent");

    // One covered area surrounded by unknown cells: all of that is outside the extent.
    paint(&mut grid, 0, 0..80, 0..80);
    assert!(grid.blind_spots().is_empty());

    // A second area diagonally apart shares no row or column with the first.
    paint(&mut grid, 1, 100..140, 100..140);
    assert!(grid.blind_spots().is_empty());
}

#[test]
fn small_pinholes_are_not_blind_spots() {
    // `mark` never erases, so build the area around a 0.5 m x 0.5 m hole.
    let mut grid = OccupancyGrid::covering([0.0, 0.0], [20.0, 20.0]);
    for cx in 0..80 {
        for cy in 0..80 {
            if !(10..12).contains(&cx) || !(10..12).contains(&cy) {
                grid.mark(0, (cx, cy), Cell::Ground);
            }
        }
    }
    assert!(grid.blind_spots().is_empty(), "below the minimum size");
}

#[test]
fn obstacle_shadow_is_unknown() {
    let mut grid = OccupancyGrid::covering([-10.0, -2.0], [30.0, 30.0]);
    // A 1 m x 1 m obstacle 10 m straight ahead of a camera at x = 10 m.
    for cx in 38..42 {
        for cy in 40..44 {
            grid.mark(0, (cx, cy), Cell::Obstacle);
        }
    }
    grid.mark_cone(0, [10.0, 0.0], 0.0, 30f32.to_radians(), 25.0);

    let before = grid.cell_at([10.0, 5.0]);
    let beside = grid.cell_at([14.0, 15.0]);
    let behind = grid.cell_at([10.1, 15.0]);
    let obstacle = grid.cell_at([10.1, 10.1]);
    assert_eq!(grid.kind(before), Cell::Ground);
    assert_eq!(grid.kind(beside), Cell::Ground);
    assert_eq!(grid.kind(obstacle), Cell::Obstacle);
    assert_eq!(
        grid.seen_by(obstacle),
        1,
        "the camera sees the obstacle face"
    );
    assert_eq!(grid.kind(behind), Cell::Unknown);
    assert_eq!(grid.seen_by(behind), 0);

    let spots = grid.blind_spots();
    assert_eq!(spots.len(), 1, "{spots:?}");
    assert!(
        (spots[0].centroid_m[0] - 10.5).abs() < 1.0,
        "{:?}",
        spots[0].centroid_m
    );
}

#[test]
fn cone_stays_inside_its_angle_and_range() {
    let mut grid = OccupancyGrid::covering([-30.0, -5.0], [30.0, 40.0]);
    grid.mark_cone(3, [0.0, 0.0], 0.0, 20f32.to_radians(), 20.0);
    assert_eq!(grid.seen_by(grid.cell_at([0.0, 10.0])), 1 << 3);
    assert_eq!(grid.seen_by(grid.cell_at([0.0, 19.5])), 1 << 3);
    assert_eq!(
        grid.seen_by(grid.cell_at([0.0, 21.0])),
        0,
        "beyond the range"
    );
    assert_eq!(
        grid.seen_by(grid.cell_at([10.0, 10.0])),
        0,
        "outside the angle"
    );
    assert_eq!(
        grid.seen_by(grid.cell_at([0.0, -2.0])),
        0,
        "behind the camera"
    );
}

#[test]
fn cameras_accumulate_in_the_bitmask_and_obstacle_beats_ground() {
    let mut grid = OccupancyGrid::new((0, 0), 4, 4);
    grid.mark(0, (1, 1), Cell::Ground);
    grid.mark(31, (1, 1), Cell::Ground);
    grid.mark(2, (1, 1), Cell::Obstacle);
    grid.mark(3, (1, 1), Cell::Ground);
    assert_eq!(grid.kind((1, 1)), Cell::Obstacle);
    assert_eq!(grid.seen_by((1, 1)), 1 | 1 << 31 | 1 << 2 | 1 << 3);
    // Ignored: outside the grid, camera index out of range, nothing seen.
    grid.mark(0, (9, 9), Cell::Ground);
    grid.mark(32, (0, 0), Cell::Ground);
    grid.mark(0, (2, 2), Cell::Unknown);
    assert_eq!(grid.kind((9, 9)), Cell::Unknown);
    assert_eq!(grid.seen_by((0, 0)), 0);
    assert_eq!(grid.seen_by((2, 2)), 0);
}

fn sample_grid() -> OccupancyGrid {
    let mut grid = OccupancyGrid::new((-8, -4), 20, 12);
    paint(&mut grid, 0, -8..0, -4..4);
    paint(&mut grid, 5, 2..9, -2..6);
    grid.mark(1, (-1, -1), Cell::Obstacle);
    grid
}

#[test]
fn packed_grid_roundtrip() {
    let grid = sample_grid();
    let packed = PackedGrid::from(&grid);
    assert_eq!((packed.w, packed.h, packed.origin), (20, 12, [-8, -4]));
    assert_eq!(packed.kinds.len(), 240);
    assert_eq!(packed.cams.len(), 240);
    let back = OccupancyGrid::try_from(&packed).expect("valid");
    assert_eq!(back, grid);
    assert_eq!(PackedGrid::from(&back), packed);
}

#[test]
fn packed_grid_rejects_bad_data() {
    let good = PackedGrid::from(&sample_grid());

    let mut short = good.clone();
    short.kinds.pop();
    assert!(matches!(
        OccupancyGrid::try_from(&short),
        Err(PackedGridError::SizeMismatch { .. })
    ));

    let mut bad_cams = good.clone();
    bad_cams.cams.push(0);
    assert!(OccupancyGrid::try_from(&bad_cams).is_err());

    let mut bad_kind = good.clone();
    bad_kind.kinds[7] = 9;
    assert_eq!(
        OccupancyGrid::try_from(&bad_kind),
        Err(PackedGridError::BadKind { index: 7, value: 9 })
    );

    let huge = PackedGrid {
        origin: [0, 0],
        w: u32::MAX,
        h: u32::MAX,
        kinds: vec![],
        cams: vec![],
    };
    assert!(OccupancyGrid::try_from(&huge).is_err());
}

#[test]
fn a_new_grid_is_cut_to_the_maximum_size() {
    let grid = OccupancyGrid::new((0, 0), u32::MAX, u32::MAX);
    assert_eq!(
        (grid.width(), grid.height()),
        (MAX_SIDE_CELLS, MAX_SIDE_CELLS)
    );
    let thin = OccupancyGrid::new((0, 0), 10, 3);
    assert_eq!(
        (thin.width(), thin.height()),
        (10, 3),
        "small grids are kept"
    );
}

#[test]
fn covering_a_huge_rectangle_is_cut_to_the_maximum_size() {
    let grid = OccupancyGrid::covering([-1.0e9, -1.0e9], [1.0e9, 1.0e9]);
    assert_eq!(
        (grid.width(), grid.height()),
        (MAX_SIDE_CELLS, MAX_SIDE_CELLS)
    );
    let max_m = MAX_SIDE_CELLS as f32 * CELL_M;
    let exact = OccupancyGrid::covering([0.0, 0.0], [max_m, 4.0]);
    assert_eq!((exact.width(), exact.height()), (MAX_SIDE_CELLS, 16));
}

#[test]
fn a_grid_far_from_the_origin_can_be_scanned_for_blind_spots() {
    let mut grid = OccupancyGrid::new((i32::MAX, i32::MIN), 16, 8);
    let (ox, oy) = grid.origin();
    paint(&mut grid, 0, ox..ox + 4, oy..oy + 8);
    paint(&mut grid, 1, ox + 12..ox + 16, oy..oy + 8);
    let spots = grid.blind_spots();
    assert_eq!(spots.len(), 1, "{spots:?}");
    assert_eq!(spots[0].cells.len(), 8 * 8);
    assert!(
        spots[0]
            .cells
            .iter()
            .all(|&(x, _)| (ox + 4..ox + 12).contains(&x))
    );
}

#[test]
fn packed_grid_rejects_a_size_over_the_maximum() {
    let wide = PackedGrid {
        origin: [0, 0],
        w: MAX_SIDE_CELLS + 1,
        h: 1,
        kinds: vec![0; MAX_SIDE_CELLS as usize + 1],
        cams: vec![0; MAX_SIDE_CELLS as usize + 1],
    };
    assert_eq!(
        OccupancyGrid::try_from(&wide),
        Err(PackedGridError::TooLarge {
            w: MAX_SIDE_CELLS + 1,
            h: 1
        })
    );
    let widest = PackedGrid {
        w: MAX_SIDE_CELLS,
        kinds: vec![0; MAX_SIDE_CELLS as usize],
        cams: vec![0; MAX_SIDE_CELLS as usize],
        h: 1,
        ..wide
    };
    assert!(OccupancyGrid::try_from(&widest).is_ok());
}

#[test]
fn packed_grid_rejects_an_origin_that_would_overflow() {
    let packed = PackedGrid {
        origin: [i32::MAX, 0],
        w: 2,
        h: 1,
        kinds: vec![0; 2],
        cams: vec![0; 2],
    };
    assert_eq!(
        OccupancyGrid::try_from(&packed),
        Err(PackedGridError::OriginOutOfRange {
            origin: [i32::MAX, 0]
        })
    );
}
