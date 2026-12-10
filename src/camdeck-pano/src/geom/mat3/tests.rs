use super::*;

#[test]
fn rodrigues_is_a_rotation_and_inverts_with_transpose() {
    let r = rodrigues([0.3, -0.5, 0.2]);
    assert!((det(&r) - 1.0).abs() < 1e-12);
    let id = mul(&r, &transpose(&r));
    for i in 0..3 {
        for j in 0..3 {
            assert!((id[i][j] - IDENTITY[i][j]).abs() < 1e-12);
        }
    }
}

#[test]
fn nearest_rotation_recovers_a_scaled_noisy_rotation() {
    let r = rodrigues([0.2, 0.4, -0.1]);
    let mut noisy: Mat3 = r.map(|row| row.map(|v| v * 1.7));
    noisy[0][1] += 0.002;
    noisy[2][0] -= 0.003;
    let fixed = nearest_rotation(&noisy).expect("rotation");
    for i in 0..3 {
        for j in 0..3 {
            assert!((fixed[i][j] - r[i][j]).abs() < 5e-3);
        }
    }
    assert!(nearest_rotation(&[[0.0; 3]; 3]).is_none());
}

#[test]
fn solve_linear_solves_and_rejects_singular() {
    let x = solve_linear(vec![vec![2.0, 1.0], vec![1.0, 3.0]], vec![5.0, 10.0]).expect("solution");
    assert!((x[0] - 1.0).abs() < 1e-12 && (x[1] - 3.0).abs() < 1e-12);
    assert!(solve_linear(vec![vec![1.0, 2.0], vec![2.0, 4.0]], vec![1.0, 2.0]).is_none());
}
