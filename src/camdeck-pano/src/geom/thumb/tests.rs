use super::*;

/// Integer hash with good avalanche, so unrelated places are uncorrelated.
fn mix(a: i32, b: i32, salt: u32) -> i32 {
    let mut h = (a as u32).wrapping_mul(0x9E37_79B1) ^ (b as u32).wrapping_mul(0x85EB_CA77) ^ salt;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h >> 1) as i32
}

/// A deterministic textured picture whose columns shift with `offset`.
fn scene(offset: i32, row_offset: i32) -> Thumb {
    let (w, h) = (160usize, 90usize);
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let (u, v) = (x + offset, y + row_offset);
            let hash = mix(u, v, 1);
            let blob = mix(u.div_euclid(4), v.div_euclid(4), 2) >> 9 & 0x7f;
            pixels.push(((hash >> 8) as u8 / 4).saturating_add(blob as u8));
        }
    }
    Thumb::new(w, h, pixels).expect("size")
}

#[test]
fn finds_a_horizontal_and_vertical_shift() {
    let a = scene(0, 0);
    let b = scene(37, 0);
    let s = thumb_shift(&a, &b, 0.6, 0.2).expect("shift");
    assert_eq!((s.dx, s.dy), (37, 0));
    assert!(s.ncc > 0.9);
    let c = scene(-20, 6);
    let s = thumb_shift(&a, &c, 0.6, 0.2).expect("shift");
    assert_eq!((s.dx, s.dy), (-20, 6));
}

#[test]
fn flat_pictures_and_size_mismatch_give_none() {
    let flat = Thumb::new(160, 90, vec![128; 160 * 90]).expect("size");
    assert!(thumb_shift(&flat, &flat, 0.6, 0.2).is_none());
    let small = Thumb::new(8, 8, vec![0; 64]).expect("size");
    assert!(thumb_shift(&scene(0, 0), &small, 0.6, 0.2).is_none());
    assert!(Thumb::new(0, 5, vec![]).is_none());
    assert!(Thumb::new(2, 2, vec![0; 3]).is_none());
}

#[test]
fn unrelated_pictures_score_low() {
    let s = thumb_shift(&scene(0, 0), &scene(5000, 3000), 0.6, 0.2).expect("some shift");
    assert!(
        s.ncc < 0.7,
        "unrelated scenes must not look like a match, got {}",
        s.ncc
    );
}
