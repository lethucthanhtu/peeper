//! Tests for the build state (synthetic data only).

use camdeck_pano::protocol::build3d::Resolution;

use super::*;

const GIB: u64 = 1 << 30;

#[test]
fn refusal_keeps_2d_map_available() {
    let refused =
        Build3dState::from_readiness(Readiness::Refused(Refusal::TooFewCpus { have: 2, need: 4 }));
    assert!(matches!(refused, Build3dState::Unavailable(_)));
    assert!(refused.keeps_2d_map());
    let waiting = Build3dState::from_readiness(Readiness::Deferred(Deferral::OnBattery));
    assert!(matches!(waiting, Build3dState::Waiting(_)));
    assert!(waiting.keeps_2d_map());
}

#[test]
fn every_state_keeps_the_2d_map() {
    let profile = Profile {
        threads: 2,
        resolution: Resolution::Half,
    };
    let states = [
        Build3dState::Ready(profile),
        Build3dState::from(Progress {
            stage: "site".into(),
            fraction: 0.4,
            eta_s: Some(90),
        }),
        Build3dState::from_result(Ok(Outcome {
            peak_memory_bytes: Some(GIB),
        })),
        Build3dState::from_result(Err(Build3dError::Stale)),
    ];
    assert!(states.iter().all(Build3dState::keeps_2d_map));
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
fn a_finished_run_becomes_done_or_failed() {
    assert_eq!(
        Build3dState::from_result(Ok(Outcome {
            peak_memory_bytes: Some(5)
        })),
        Build3dState::Done {
            peak_memory_bytes: Some(5)
        }
    );
    assert_eq!(
        Build3dState::from_result(Err(Build3dError::Timeout)),
        Build3dState::Failed(Build3dError::Timeout)
    );
}
