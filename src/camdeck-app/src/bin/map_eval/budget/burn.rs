//! A synthetic, helper-like CPU load: busy threads for a while.
//!
//! Stands in for a long 3D build while the real estimator is not written yet (the helper on
//! main finishes in milliseconds). Numbers measured under it are labelled synthetic.

use std::hint::black_box;
use std::time::{Duration, Instant};

/// Keeps `threads` threads busy for `length`, then returns.
pub fn burn(length: Duration, threads: u32) {
    let end = Instant::now() + length;
    std::thread::scope(|scope| {
        for _ in 0..threads.max(1) {
            scope.spawn(move || spin_until(end));
        }
    });
}

fn spin_until(end: Instant) {
    let mut x = 0x9E37_79B9_7F4A_7C15_u64;
    while Instant::now() < end {
        for _ in 0..10_000 {
            x = black_box(x.rotate_left(5) ^ x.wrapping_mul(0x2545_F491_4F6C_DD1D));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn burns_for_about_the_given_time() {
        let start = Instant::now();
        burn(Duration::from_millis(50), 2);
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(50), "{took:?}");
        assert!(took < Duration::from_secs(5), "{took:?}");
    }
}
