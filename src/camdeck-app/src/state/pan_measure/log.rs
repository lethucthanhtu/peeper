//! What the measurement writes to the log (ADR-0074): a line when it starts, one per phase and
//! one when it ends, a warning when it is refused or fails. Without these a button that "does
//! nothing" leaves no trace.
//!
//! Device ids are never logged (bridge ids carry camera serials): a line carries the run number
//! `seq` and, where it helps, the kind of provider behind the camera.

use camdeck_core::ids::DeviceId;
use camdeck_sitemap::model::PanRange;

use super::{Ending, Refusal};
use crate::pan_measure::{Failure, Phase, Request};

const TARGET: &str = "pan-measure";

/// The owner confirmed and the run was handed to the runner.
pub(super) fn started(seq: u64, id: &DeviceId, request: &Request) {
    tracing::info!(
        target: TARGET,
        seq,
        provider = ?id.kind(),
        home_preset = request.home.is_some(),
        hfov_deg = ?request.hfov_deg,
        "measuring the turning range"
    );
}

/// The start was refused before anything moved.
pub(super) fn refused(id: &DeviceId, why: Refusal) {
    tracing::warn!(
        target: TARGET,
        provider = ?id.kind(),
        reason = ?why,
        "turning-range measurement refused"
    );
}

/// The runner reached `phase`.
pub(super) fn phase(seq: u64, phase: Phase) {
    tracing::info!(target: TARGET, seq, phase = ?phase, "turning-range phase");
}

/// A cut-short run ended the way `ending` says.
pub(super) fn cut_short(seq: u64, ending: Ending) {
    tracing::info!(target: TARGET, seq, ending = ?ending, "turning-range measurement cut short");
}

/// The run ended with a range, or with the reason it gave none.
pub(super) fn done(seq: u64, result: &Result<PanRange, Failure>) {
    match result {
        Ok(range) => tracing::info!(
            target: TARGET,
            seq,
            source = ?range.source,
            span_deg = ?range.span_deg,
            full_turn = range.full_turn,
            "turning-range measurement done"
        ),
        Err(failure) => tracing::warn!(
            target: TARGET,
            seq,
            failure = ?failure,
            "turning-range measurement gave no range"
        ),
    }
}
