//! The ADR-0005 go/no-go table.
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Verdict {
    Go,
    GoWithKnobs,
    TryNextKnob,
    NoGoOwnerDecision,
    BuildGlInterop,
}

/// Applies the table in precedence order: RAM over 80 MB first, then copy CPU, then RAM over 65 MB.
pub fn verdict(private_ws_mb: f64, knob_level: u8, copy_cpu_pct: f64) -> Verdict {
    if private_ws_mb > 80.0 {
        if knob_level < crate::decode::Knobs::MAX_LEVEL {
            Verdict::TryNextKnob
        } else {
            Verdict::NoGoOwnerDecision
        }
    } else if copy_cpu_pct > 10.0 {
        Verdict::BuildGlInterop
    } else if private_ws_mb > 65.0 {
        Verdict::GoWithKnobs
    } else {
        Verdict::Go
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_boundaries() {
        assert_eq!(verdict(65.0, 0, 1.0), Verdict::Go);
        assert_eq!(verdict(65.01, 0, 1.0), Verdict::GoWithKnobs);
        assert_eq!(verdict(80.0, 0, 1.0), Verdict::GoWithKnobs);
        assert_eq!(verdict(80.01, 0, 1.0), Verdict::TryNextKnob);
        assert_eq!(verdict(80.01, 3, 1.0), Verdict::NoGoOwnerDecision);
        assert_eq!(verdict(60.0, 0, 10.0), Verdict::Go);
        assert_eq!(verdict(60.0, 0, 10.01), Verdict::BuildGlInterop);
        assert_eq!(verdict(90.0, 3, 20.0), Verdict::NoGoOwnerDecision);
    }
}
