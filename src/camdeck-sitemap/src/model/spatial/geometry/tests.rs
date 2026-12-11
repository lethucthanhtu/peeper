use super::*;

/// A 10 x 10 m square, anticlockwise.
const SQUARE: [[f32; 2]; 4] = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];

/// An L-shaped footprint: the square without its top-right quarter.
const ELL: [[f32; 2]; 6] = [
    [0.0, 0.0],
    [10.0, 0.0],
    [10.0, 5.0],
    [5.0, 5.0],
    [5.0, 10.0],
    [0.0, 10.0],
];

fn reversed(points: &[[f32; 2]]) -> Vec<[f32; 2]> {
    points.iter().rev().copied().collect()
}

#[test]
fn a_footprint_contains_points_inside_it_only() {
    assert!(contains(&SQUARE, [5.0, 5.0]));
    assert!(!contains(&SQUARE, [11.0, 5.0]));
    assert!(!contains(&SQUARE, [-0.5, 5.0]));
    // The notch of the L is outside even though it is inside the bounding box.
    assert!(contains(&ELL, [2.0, 8.0]));
    assert!(!contains(&ELL, [8.0, 8.0]));
    // Winding does not matter.
    assert!(contains(&reversed(&ELL), [2.0, 8.0]));
}

#[test]
fn fewer_than_three_points_contain_nothing() {
    assert!(!contains(&[], [0.0, 0.0]));
    assert!(!contains(&[[0.0, 0.0], [10.0, 0.0]], [5.0, 0.0]));
    assert_eq!(inside_side(&[[1.0, 0.0], [0.0, 1.0]]), None);
}

#[test]
fn the_inside_of_a_footprint_follows_its_winding() {
    assert_eq!(inside_side(&SQUARE), Some(Side::Left));
    assert_eq!(inside_side(&reversed(&SQUARE)), Some(Side::Right));
    assert_eq!(inside_side(&ELL), Some(Side::Left));
    assert_eq!(inside_side(&[[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]]), None);
}

#[test]
fn a_point_is_left_or_right_of_a_wall() {
    let wall = [[0.0, 0.0], [10.0, 0.0]];
    assert_eq!(side_of(&wall, false, [5.0, 2.0]), Some(Side::Left));
    assert_eq!(side_of(&wall, false, [5.0, -2.0]), Some(Side::Right));
    assert_eq!(side_of(&wall, false, [5.0, 0.0]), None);
    // Beyond the end the nearest segment still decides.
    assert_eq!(side_of(&wall, false, [12.0, -1.0]), Some(Side::Right));
    assert_eq!(side_of(&[[0.0, 0.0]], false, [1.0, 1.0]), None);
}

#[test]
fn the_nearest_segment_decides_the_side_of_a_bent_wall() {
    // Runs east then north: the inner corner is on the left.
    let wall = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]];
    assert_eq!(side_of(&wall, false, [8.0, 5.0]), Some(Side::Left));
    assert_eq!(side_of(&wall, false, [12.0, 5.0]), Some(Side::Right));
    // Past the outer corner both segments agree.
    assert_eq!(side_of(&wall, false, [11.0, -2.0]), Some(Side::Right));
}

#[test]
fn the_side_of_a_footprint_matches_inside_and_outside() {
    let inside = inside_side(&ELL);
    assert_eq!(side_of(&ELL, true, [2.0, 8.0]), inside);
    // In the notch, nearest to the inner walls of the L: outside.
    assert_ne!(side_of(&ELL, true, [7.0, 7.0]), inside);
    assert!(side_of(&ELL, true, [7.0, 7.0]).is_some());
    // Next to the closing segment (west wall).
    assert_eq!(side_of(&ELL, true, [0.5, 5.0]), inside);
    assert_ne!(side_of(&ELL, true, [-0.5, 5.0]), inside);
}

#[test]
fn distance_is_to_the_nearest_segment() {
    let wall = [[0.0, 0.0], [10.0, 0.0]];
    let close = |a: Option<f32>, b: f32| a.is_some_and(|a| (a - b).abs() < 1e-4);
    assert!(close(distance_to(&wall, false, [5.0, 3.0]), 3.0));
    assert!(close(distance_to(&wall, false, [13.0, 4.0]), 5.0));
    // The closing segment of a footprint counts; an open wall has none.
    assert!(close(distance_to(&SQUARE, true, [-2.0, 5.0]), 2.0));
    assert!(close(
        distance_to(&SQUARE, false, [-2.0, 5.0]),
        2.0_f32.hypot(5.0)
    ));
    assert_eq!(distance_to(&[[1.0, 1.0]], false, [0.0, 0.0]), None);
}

#[test]
fn the_centroid_is_the_mean_point() {
    assert_eq!(centroid(&SQUARE), Some([5.0, 5.0]));
    assert_eq!(centroid(&[]), None);
}
