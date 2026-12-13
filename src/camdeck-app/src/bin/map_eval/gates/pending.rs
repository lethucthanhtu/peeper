//! Gates of ADR-0078 section 5c whose estimator does not exist yet. Each prints NOT BUILT with
//! its owning slice until that slice adds a runner; NOT BUILT never passes.

use super::gate::{Class, Gate, Goal, Measure, Stat};

/// The unbuilt rows, G first, each with its target and owning slice.
pub fn gates() -> Vec<(Gate, Measure)> {
    [
        (
            Class::G,
            "FOV edge error, deg",
            Stat::Mean,
            Goal::AtMost(5.0),
            "S3",
        ),
        (
            Class::G,
            "blind spots IoU",
            Stat::Mean,
            Goal::AtLeast(0.70),
            "S6",
        ),
        (
            Class::G,
            "blind spots recall",
            Stat::Mean,
            Goal::AtLeast(0.80),
            "S6",
        ),
        (
            Class::G,
            "false-blind area share",
            Stat::Mean,
            Goal::AtMost(0.10),
            "S6",
        ),
        (
            Class::G,
            "next camera top-1",
            Stat::Mean,
            Goal::AtLeast(0.70),
            "S2",
        ),
        (
            Class::G,
            "2 s ahead ground error, m (median)",
            Stat::Median,
            Goal::AtMost(1.5),
            "S2",
        ),
        (
            Class::I,
            "live heading matched, deg",
            Stat::Mean,
            Goal::AtMost(5.0),
            "S4",
        ),
        (
            Class::I,
            "notification registration, yaw within 5 deg",
            Stat::Mean,
            Goal::AtLeast(0.98),
            "S5",
        ),
        (
            Class::I,
            "day/night cue, hard set (M2D-19)",
            Stat::Mean,
            Goal::AtLeast(0.90),
            "S5",
        ),
    ]
    .into_iter()
    .map(|(class, name, stat, goal, slice)| {
        (Gate::new(class, name, stat, goal, slice), Measure::NotBuilt)
    })
    .collect()
}
