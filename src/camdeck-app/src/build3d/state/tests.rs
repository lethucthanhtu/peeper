//! Tests for the build state (synthetic data only).

use camdeck_pano::protocol::build3d::Resolution;

use super::*;

const GIB: u64 = 1 << 30;

#[test]
fn a_gate_verdict_becomes_its_state() {
    let profile = Profile {
        threads: 2,
        resolution: Resolution::Half,
    };
    assert_eq!(
        Build3dState::from_readiness(Readiness::Ready(profile)),
        Build3dState::Ready(profile)
    );
    let refusal = Refusal::TooFewCpus { have: 2, need: 4 };
    assert_eq!(
        Build3dState::from_readiness(Readiness::Refused(refusal)),
        Build3dState::Unavailable(refusal)
    );
    assert_eq!(
        Build3dState::from_readiness(Readiness::Deferred(Deferral::OnBattery)),
        Build3dState::Waiting(Deferral::OnBattery)
    );
}

#[test]
fn progress_becomes_the_running_state() {
    let state = Build3dState::from(Progress {
        stage: "site".into(),
        fraction: 0.4,
        eta_s: None,
    });
    assert_eq!(
        state,
        Build3dState::Running {
            stage: "site".into(),
            fraction: 0.4,
            eta_s: None
        }
    );
}

#[test]
fn a_finished_run_becomes_done_or_failed_with_its_peak_memory() {
    assert_eq!(
        Build3dState::from_outcome(Outcome {
            peak_memory_bytes: Some(GIB),
            result: Ok(()),
        }),
        Build3dState::Done {
            peak_memory_bytes: Some(GIB)
        }
    );
    assert_eq!(
        Build3dState::from_outcome(Outcome {
            peak_memory_bytes: Some(2 * GIB),
            result: Err(Build3dError::Timeout),
        }),
        Build3dState::Failed {
            error: Build3dError::Timeout,
            peak_memory_bytes: Some(2 * GIB)
        }
    );
}

#[test]
fn a_new_state_is_unchecked_and_only_a_run_is_busy() {
    assert_eq!(Build3dState::default(), Build3dState::Unchecked);
    assert!(!Build3dState::Unchecked.is_busy());
    assert!(!Build3dState::Checking.is_busy());
    assert!(Build3dState::Starting.is_busy());
    assert!(Build3dState::Installing.is_busy());
    assert!(
        Build3dState::Running {
            stage: "features".into(),
            fraction: 0.5,
            eta_s: None
        }
        .is_busy()
    );
    assert!(
        !Build3dState::Done {
            peak_memory_bytes: None
        }
        .is_busy()
    );
}
