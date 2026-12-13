//! The yard seeds of the gates (ADR-0078 section 5a): tuning seeds for whoever tunes a method,
//! held-out seeds for the gates. The two ranges never overlap, so no gate is judged on a seed a
//! method was tuned on. To reach a pooled minimum, add held-out seeds; never loosen a tolerance.

use std::ops::Range;

/// Seeds a slice may tune on (the `--synthetic` default seed 1 is one of them).
pub const TUNING: Range<u64> = 0..10_000;

/// Seeds the gates are judged on, disjoint from [`TUNING`].
pub const HELD_OUT: Range<u64> = 10_000..10_120;

/// Fewest held-out seeds the 5a rule accepts.
pub const MIN_HELD_OUT: usize = 20;

// The 5a rule holds at build time: enough held-out seeds, none of them a tuning seed.
const _: () = assert!(HELD_OUT.end - HELD_OUT.start >= MIN_HELD_OUT as u64);
const _: () = assert!(HELD_OUT.start >= TUNING.end);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_out_is_disjoint_from_tuning_and_large_enough() {
        assert!(HELD_OUT.clone().all(|s| !TUNING.contains(&s)));
        assert!(HELD_OUT.clone().count() >= MIN_HELD_OUT);
    }
}
