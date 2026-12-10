//! Sends one scan move or the park to a camera's PTZ.

use std::time::Duration;

use camdeck_core::caps::CapabilityKind;
use camdeck_core::error::Error;
use camdeck_core::ids::PresetId;
use camdeck_core::traits::Ptz;

use super::super::ptz_fallback::warn_failed;
use crate::state::scan::ScanStep;

/// Extra time the camera may keep moving on its own if the stop of a pulse is lost.
const PULSE_SAFETY: Duration = Duration::from_secs(1);
/// Longest a move or the park may take before it counts as failed, so the scan always hears
/// back from the camera.
const STEP_TIMEOUT: Duration = Duration::from_secs(20);

/// Runs `work`, failing with [`Error::Timeout`] once [`STEP_TIMEOUT`] has passed.
pub(super) async fn bounded<T>(work: impl Future<Output = Result<T, Error>>) -> Result<T, Error> {
    tokio::time::timeout(STEP_TIMEOUT, work)
        .await
        .unwrap_or(Err(Error::Timeout))
}

/// Sends `step`. Every camera call gets its own time limit, so a move that hangs cannot use up
/// the time of the stop after it.
///
/// A pulse is a continuous move, a wait and a stop. The stop goes out even when the move fails
/// or the scan was stopped meanwhile, so the camera never keeps turning. Only when `may_stop`
/// says no is it left out: the user's own command has taken the camera over (the user wins), or
/// the app is closing and its park sends the stop. The move's own time limit then ends it.
pub(super) async fn run_step(
    ptz: &dyn Ptz,
    step: &ScanStep,
    may_stop: &(dyn Fn() -> bool + Send + Sync),
) -> Result<(), Error> {
    match step {
        ScanStep::Preset(id) => bounded(ptz.goto_preset(id)).await,
        ScanStep::Pulse { velocity, millis } => {
            let hold = Duration::from_millis(u64::from(*millis));
            let moved = bounded(async {
                ptz.continuous_move(*velocity, hold + PULSE_SAFETY).await?;
                tokio::time::sleep(hold).await;
                Ok(())
            })
            .await;
            if !may_stop() {
                return moved;
            }
            let stopped = bounded(ptz.stop()).await;
            moved.and(stopped)
        }
        // No adapter moves to an absolute position yet; the planner never asks for it.
        ScanStep::Absolute(_) => Err(Error::NotSupported {
            capability: CapabilityKind::Ptz,
        }),
    }
}

/// Sends the camera to its `home` preset through `ptz`. When `stop` is given it is told to
/// stop first, best effort: on the way out a pulse of the scan may still be turning the camera,
/// and that pulse leaves its own stop out so it cannot cut into the park.
pub(super) async fn park(
    stop: Option<&dyn Ptz>,
    ptz: &dyn Ptz,
    home: &PresetId,
) -> Result<(), Error> {
    if let Some(stop) = stop
        && let Err(e) = bounded(stop.stop()).await
    {
        warn_failed("scan stop failed", &e, "scan");
    }
    bounded(ptz.goto_preset(home)).await
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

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
        run_step(&cam, &step, &|| true).await.expect("pulse");
        let log = commands(&cam);
        assert_eq!(log.len(), 2);
        assert!(matches!(log[0], FakeCommand::Move(sent, _) if sent == v));
        assert_eq!(log[1], FakeCommand::Stop);
    }

    #[tokio::test(start_paused = true)]
    async fn a_pulse_after_a_takeover_leaves_the_stop_out() {
        let cam = camera();
        let step = ScanStep::Pulse {
            velocity: PtzVelocity {
                pan: 0.5,
                tilt: 0.0,
                zoom: 0.0,
            },
            millis: 400,
        };
        run_step(&cam, &step, &|| false).await.expect("pulse");
        let log = commands(&cam);
        assert_eq!(log.len(), 1);
        assert!(matches!(log[0], FakeCommand::Move(..)));
    }

    /// A camera whose continuous move never answers; its stop works.
    struct HangingMove(FakePtzCamera);

    impl Ptz for HangingMove {
        fn continuous_move(
            &self,
            _v: PtzVelocity,
            _timeout: Duration,
        ) -> camdeck_core::traits::BoxFuture<'_, Result<(), Error>> {
            Box::pin(std::future::pending())
        }
        fn stop(&self) -> camdeck_core::traits::BoxFuture<'_, Result<(), Error>> {
            self.0.stop()
        }
        fn presets(
            &self,
        ) -> camdeck_core::traits::BoxFuture<'_, Result<Vec<camdeck_core::traits::Preset>, Error>>
        {
            self.0.presets()
        }
        fn goto_preset<'a>(
            &'a self,
            id: &'a PresetId,
        ) -> camdeck_core::traits::BoxFuture<'a, Result<(), Error>> {
            self.0.goto_preset(id)
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_pulse_whose_move_hangs_still_stops() {
        let cam = HangingMove(camera());
        let step = ScanStep::Pulse {
            velocity: PtzVelocity {
                pan: 0.5,
                tilt: 0.0,
                zoom: 0.0,
            },
            millis: 400,
        };
        let res = tokio::time::timeout(STEP_TIMEOUT * 3, run_step(&cam, &step, &|| true))
            .await
            .expect("the pulse gives up on its own");
        assert!(matches!(res, Err(Error::Timeout)), "{res:?}");
        assert_eq!(commands(&cam.0), vec![FakeCommand::Stop]);
    }

    #[tokio::test(start_paused = true)]
    async fn the_park_on_the_way_out_stops_the_camera_first() {
        let cam = camera();
        park(Some(&cam), &cam, &PresetId::new("1"))
            .await
            .expect("park");
        assert_eq!(
            commands(&cam),
            vec![FakeCommand::Stop, FakeCommand::GotoPreset("P1".into())]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_camera_that_never_answers_times_out() {
        let res: Result<(), Error> = bounded(std::future::pending()).await;
        assert!(matches!(res, Err(Error::Timeout)));
    }

    #[tokio::test]
    async fn a_preset_step_goes_to_the_preset() {
        let cam = camera();
        run_step(&cam, &ScanStep::Preset(PresetId::new("1")), &|| true)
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
        let res = run_step(&cam, &ScanStep::Absolute(pos), &|| true).await;
        assert!(matches!(res, Err(Error::NotSupported { .. })));
        assert!(commands(&cam).is_empty());
    }
}
