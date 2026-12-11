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
        // A cancel or a takeover is what the owner or another controller asked for.
        Err(failure @ (Failure::Cancelled | Failure::TakenOver)) => tracing::info!(
            target: TARGET,
            seq,
            failure = kind(failure),
            "turning-range measurement stopped"
        ),
        Err(failure) => tracing::warn!(
            target: TARGET,
            seq,
            failure = kind(failure),
            "turning-range measurement gave no range"
        ),
    }
}

/// The name of a failure without its payload: a camera's error text can carry an address or a
/// serial, so only the variant is written here (`ptz_fallback::warn_failed` logs the scrubbed
/// detail).
fn kind(failure: &Failure) -> &'static str {
    match failure {
        Failure::Timeout => "timeout",
        Failure::Cancelled => "cancelled",
        Failure::Camera(_) => "camera",
        Failure::Blind => "blind",
        Failure::NoMovement => "no-movement",
        Failure::NoDegrees => "no-degrees",
        Failure::TakenOver => "taken-over",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_camera_failure_is_named_without_its_text() {
        let failure = Failure::Camera("no answer from 192.0.2.10 serial FAKE123".to_owned());
        assert_eq!(kind(&failure), "camera");
    }
}
