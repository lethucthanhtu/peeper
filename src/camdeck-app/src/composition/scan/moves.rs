//! Sends one scan move or the park to a camera's PTZ.

use std::time::Duration;

use camdeck_core::caps::CapabilityKind;
use camdeck_core::error::Error;
use camdeck_core::ids::PresetId;
use camdeck_core::traits::Ptz;
use tokio::task::JoinHandle;

use super::super::ptz_fallback::warn_failed;
use crate::state::scan::{ScanBudget, ScanStep};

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
/// the app is closing and [`on_exit`] sends the stop. The move's own time limit then ends it.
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

/// Sends the camera to its `home` preset through `ptz`.
pub(super) async fn park(ptz: &dyn Ptz, home: &PresetId) -> Result<(), Error> {
    bounded(ptz.goto_preset(home)).await
}

/// Cancels the move `task` and waits until it is gone, so nothing of it reaches the camera after
/// this returns. A request already on the wire cannot be called back: its device-side timeout
/// (`hold` plus [`PULSE_SAFETY`]) ends that move, and the stop sent after this cuts it short.
pub(super) async fn recall(task: Option<JoinHandle<()>>) {
    if let Some(task) = task {
        task.abort();
        // The task ends as cancelled, or as done when it finished first; both are fine here.
        let _ = task.await;
    }
}

/// What the scan sends while the app closes, all within `budget`. First `recall` cancels a
/// move still on its way, so it cannot land after the stop. The `stop` has priority: it goes
/// next, with its own short limit ([`ScanBudget::SHUTDOWN_STOP`]), since a pulse that is still
/// running leaves its own stop out at exit. The `park` is best effort: it gets whatever time is
/// left and fails with [`Error::Timeout`] when that runs out.
pub(super) async fn on_exit(
    recall: impl Future<Output = ()>,
    stop: impl Future<Output = Result<(), Error>>,
    park: impl Future<Output = Result<(), Error>>,
    budget: Duration,
) -> Result<(), Error> {
    let deadline = tokio::time::Instant::now() + budget;
    let _ = tokio::time::timeout_at(deadline, recall).await;
    let stop_by = deadline.min(tokio::time::Instant::now() + ScanBudget::SHUTDOWN_STOP);
    let stopped = tokio::time::timeout_at(stop_by, stop)
        .await
        .unwrap_or(Err(Error::Timeout));
    if let Err(e) = stopped {
        warn_failed("scan stop failed", &e, "scan");
    }
    tokio::time::timeout_at(deadline, park)
        .await
        .unwrap_or(Err(Error::Timeout))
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
    async fn the_way_out_stops_the_camera_then_parks() {
        let cam = camera();
        let home = PresetId::new("1");
        on_exit(
            recall(None),
            cam.stop(),
            park(&cam, &home),
            ScanBudget::SHUTDOWN_PARK,
        )
        .await
        .expect("park");
        assert_eq!(
            commands(&cam),
            vec![FakeCommand::Stop, FakeCommand::GotoPreset("P1".into())]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_stop_and_a_hung_park_still_end_within_the_shutdown_budget() {
        let sent = std::sync::Mutex::new(Vec::new());
        let note = |what: &'static str| {
            sent.lock().unwrap_or_else(|e| e.into_inner()).push(what);
        };
        let stop = async {
            note("stop");
            tokio::time::sleep(ScanBudget::SHUTDOWN_PARK * 5).await;
            Ok(())
        };
        let park = async {
            note("park");
            std::future::pending().await
        };
        let start = tokio::time::Instant::now();
        let res = on_exit(async {}, stop, park, ScanBudget::SHUTDOWN_PARK).await;
        assert!(matches!(res, Err(Error::Timeout)), "{res:?}");
        assert!(start.elapsed() <= ScanBudget::SHUTDOWN_PARK);
        let sent = sent.lock().unwrap_or_else(|e| e.into_inner()).clone();
        assert_eq!(sent, vec!["stop", "park"], "the stop goes first");
    }

    /// A camera whose continuous move is still on its way for half a second; `settled` turns on
    /// once that move is done with, sent or cancelled.
    struct SlowMove {
        cam: FakePtzCamera,
        settled: Arc<std::sync::atomic::AtomicBool>,
    }

    /// Turns `settled` on when dropped.
    struct Settles(Arc<std::sync::atomic::AtomicBool>);

    impl Drop for Settles {
        fn drop(&mut self) {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    impl Ptz for SlowMove {
        fn continuous_move(
            &self,
            v: PtzVelocity,
            timeout: Duration,
        ) -> camdeck_core::traits::BoxFuture<'_, Result<(), Error>> {
            let settles = Settles(self.settled.clone());
            Box::pin(async move {
                let _settles = settles;
                tokio::time::sleep(Duration::from_millis(500)).await;
                self.cam.continuous_move(v, timeout).await
            })
        }
        fn stop(&self) -> camdeck_core::traits::BoxFuture<'_, Result<(), Error>> {
            self.cam.stop()
        }
        fn presets(
            &self,
        ) -> camdeck_core::traits::BoxFuture<'_, Result<Vec<camdeck_core::traits::Preset>, Error>>
        {
            self.cam.presets()
        }
        fn goto_preset<'a>(
            &'a self,
            id: &'a PresetId,
        ) -> camdeck_core::traits::BoxFuture<'a, Result<(), Error>> {
            self.cam.goto_preset(id)
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_way_out_recalls_a_move_still_on_its_way_before_the_stop() {
        let settled = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cam = Arc::new(SlowMove {
            cam: camera(),
            settled: settled.clone(),
        });
        let step = ScanStep::Pulse {
            velocity: PtzVelocity::clamped(0.5, 0.0, 0.0),
            millis: 400,
        };
        let pulse_cam = cam.clone();
        // The shutdown hands the camera over, so the pulse itself leaves its stop out.
        let task = tokio::spawn(async move {
            let _ = run_step(pulse_cam.as_ref(), &step, &|| false).await;
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let start = tokio::time::Instant::now();
        let settled_at_stop = std::sync::atomic::AtomicBool::new(false);
        let stop = async {
            let now = settled.load(std::sync::atomic::Ordering::SeqCst);
            settled_at_stop.store(now, std::sync::atomic::Ordering::SeqCst);
            cam.stop().await
        };
        let home = PresetId::new("1");
        on_exit(
            recall(Some(task)),
            stop,
            park(cam.as_ref(), &home),
            ScanBudget::SHUTDOWN_PARK,
        )
        .await
        .expect("park");
        assert!(start.elapsed() <= ScanBudget::SHUTDOWN_PARK);
        assert!(
            settled_at_stop.load(std::sync::atomic::Ordering::SeqCst),
            "the move was gone before the stop went out"
        );
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert_eq!(
            commands(&cam.cam),
            vec![FakeCommand::Stop, FakeCommand::GotoPreset("P1".into())],
            "no move after the stop"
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
