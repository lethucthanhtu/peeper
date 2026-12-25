//! `map_eval --gates`: the executable accuracy gates of ADR-0078 sections 5a-5d (slice S0).
//!
//! Every gate of 5c is one row: G rows run on geometry-only synthetic yards, I rows on the
//! seeded image fixture, both on the held-out seeds of [`seeds`]. A row is judged by the 5a
//! rule (pooled minimum, one-sided 95% bootstrap bound, abstention cap). An enforced miss is
//! FAIL and the run exits non-zero; an unenforced miss is BELOW with its owning slice; a gate
//! with no estimator yet is NOT BUILT, which never passes. R-class (real clips) never runs here.

mod bootstrap;
mod gate;
mod image;
mod inside_out;
mod pending;
mod placement;
mod predict;
mod product;
mod seeds;
mod stats;
mod table;
#[cfg(test)]
mod tests;

use std::process::ExitCode;
use std::time::Instant;

use gate::{Gate, Measure, Row, Verdict, judge};

/// Runs every gate, prints the table and exits non-zero on any FAIL.
pub fn run() -> ExitCode {
    println!(
        "map_eval --gates: {} held-out seeds {}..{}",
        seeds::HELD_OUT.end - seeds::HELD_OUT.start,
        seeds::HELD_OUT.start,
        seeds::HELD_OUT.end
    );
    let mut measured = Vec::new();
    let start = Instant::now();
    let cases = inside_out::Cases::held_out();
    measured.extend(inside_out::gates(&cases));
    eprintln!("inside/outside G: {:.1} s", start.elapsed().as_secs_f64());
    let start = Instant::now();
    match image::gates(&cases) {
        Ok(rows) => measured.extend(rows),
        Err(e) => {
            eprintln!("map_eval --gates: the I runner failed: {e}");
            return ExitCode::FAILURE;
        }
    }
    eprintln!("window-sky I: {:.1} s", start.elapsed().as_secs_f64());
    let start = Instant::now();
    measured.extend(placement::gates(&placement::Pooled::held_out()));
    eprintln!("placement G: {:.1} s", start.elapsed().as_secs_f64());
    let start = Instant::now();
    measured.extend(predict::gates(&predict::Pooled::held_out()));
    eprintln!("prediction G: {:.1} s", start.elapsed().as_secs_f64());
    measured.extend(pending::gates());
    let rows = judge_all(measured);
    println!("{}", table::header());
    for row in &rows {
        println!("{}", table::line(row));
    }
    let fails = rows.iter().filter(|r| r.verdict == Verdict::Fail).count();
    println!("{fails} enforced gate(s) failed");
    exit(&rows)
}

/// Judges every measured gate in order.
fn judge_all(measured: Vec<(Gate, Measure)>) -> Vec<Row> {
    measured.into_iter().map(|(g, m)| judge(g, &m)).collect()
}

/// Whether any row failed the run.
fn failed(rows: &[Row]) -> bool {
    rows.iter().any(|r| r.verdict == Verdict::Fail)
}

/// The exit code of a judged run.
fn exit(rows: &[Row]) -> ExitCode {
    if failed(rows) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
