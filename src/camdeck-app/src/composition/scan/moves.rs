//! Sends one scan move or the park to a camera's PTZ.

use std::time::Duration;

use camdeck_core::caps::CapabilityKind;
use camdeck_core::error::Error;
use camdeck_core::traits::Ptz;

use crate::state::scan::ScanStep;

/// Extra time the camera may keep moving on its own if the stop of a pulse is lost.
const PULSE_SAFETY: Duration = Duration::from_secs(1);

/// Sends `step`. A pulse is a continuous move, a wait and a stop; the stop goes out even
/// when the move fails, so the camera never keeps turning.
pub(super) async fn run_step(ptz: &dyn Ptz, step: &ScanStep) -> Result<(), Error> {
    match step {
        ScanStep::Preset(id) => ptz.goto_preset(id).await,
        ScanStep::Pulse { velocity, millis } => {
            let hold = Duration::from_millis(u64::from(*millis));
            let moved = ptz.continuous_move(*velocity, hold + PULSE_SAFETY).await;
            if moved.is_ok() {
                tokio::time::sleep(hold).await;
            }
            let stopped = ptz.stop().await;
            moved.and(stopped)
        }
        // No adapter moves to an absolute position yet; the planner never asks for it.
        ScanStep::Absolute(_) => Err(Error::NotSupported {
            capability: CapabilityKind::Ptz,
        }),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use camdeck_core::ids::PresetId;
    use camdeck_core::traits::{PtzPosition, PtzVelocity};
    use camdeck_pano::geom::Pose;
    use camdeck_pano::synth::{FakeCommand, FakePtzCamera, FakePtzConfig, Panorama};

    use super::*;

    fn camera() -> FakePtzCamera {
        let mut config = FakePtzConfig::basic();
        config.caps.presets = true;
        config.presets = vec![("P1".into(), Pose::new(0.0, 0.0))];
        FakePtzCamera::new(Arc::new(Panorama::generate(2, 400, 200)), config)
    }

    fn commands(cam: &FakePtzCamera) -> Vec<FakeCommand> {
        cam.log().into_iter().map(|c| c.command).collect()
    }

    #[tokio::test(start_paused = true)]
    async fn a_pulse_moves_then_stops() {
        let cam = camera();
        let v = PtzVelocity {
            pan: 0.5,
            tilt: 0.0,
            zoom: 0.0,
        };
        let step = ScanStep::Pulse {
            velocity: v,
            millis: 400,
        };
        run_step(&cam, &step).await.expect("pulse");
        let log = commands(&cam);
        assert_eq!(log.len(), 2);
        assert!(matches!(log[0], FakeCommand::Move(sent, _) if sent == v));
        assert_eq!(log[1], FakeCommand::Stop);
    }

    #[tokio::test]
    async fn a_preset_step_goes_to_the_preset() {
        let cam = camera();
        run_step(&cam, &ScanStep::Preset(PresetId::new("1")))
            .await
            .expect("goto");
        assert_eq!(commands(&cam), vec![FakeCommand::GotoPreset("P1".into())]);
    }

    #[tokio::test]
    async fn an_absolute_step_is_refused_without_moving() {
        let cam = camera();
        let pos = PtzPosition {
            pan: 0.0,
            tilt: 0.0,
            zoom: None,
        };
        let res = run_step(&cam, &ScanStep::Absolute(pos)).await;
        assert!(matches!(res, Err(Error::NotSupported { .. })));
        assert!(commands(&cam).is_empty());
    }
}
