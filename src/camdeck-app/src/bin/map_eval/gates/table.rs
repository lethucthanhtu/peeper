//! The fixed-width table `map_eval --gates` prints: one row per gate.

use super::gate::{Row, Verdict};

/// The header line.
pub fn header() -> String {
    format!(
        "{:<5} {:<58} {:>5} {:>8} {:>8} {:>8} {:>8} {:>7}  {:<16} {}",
        "class", "gate", "n", "mean", "median", "p90", "bound", "abstain", "verdict", "baseline"
    )
}

/// One printed row.
pub fn line(row: &Row) -> String {
    let num = |v: Option<f64>| v.map_or_else(|| "-".to_owned(), |v| format!("{v:.3}"));
    let s = row.summary;
    let baseline = if row.gate.baseline.is_empty() {
        "none"
    } else {
        &row.gate.baseline
    };
    format!(
        "{:<5} {:<58} {:>5} {:>8} {:>8} {:>8} {:>8} {:>7}  {:<16} {}",
        format!("{:?}", row.gate.class),
        row.gate.name,
        s.map_or_else(|| "-".to_owned(), |s| s.n.to_string()),
        num(s.map(|s| s.mean)),
        num(s.map(|s| s.median)),
        num(s.map(|s| s.p90)),
        num(s.and_then(|s| s.bound)),
        s.and_then(|s| s.abstention)
            .map_or_else(|| "-".to_owned(), |a| format!("{:.1}%", a * 100.0)),
        verdict(row),
        baseline
    )
}

/// The verdict text: PASS, FAIL, BELOW (S6) or NOT BUILT (S3).
pub fn verdict(row: &Row) -> String {
    match row.verdict {
        Verdict::Pass => "PASS".to_owned(),
        Verdict::Fail => "FAIL".to_owned(),
        Verdict::Below(slice) => format!("BELOW ({slice})"),
        Verdict::NotBuilt => format!("NOT BUILT ({})", row.gate.slice),
    }
}
