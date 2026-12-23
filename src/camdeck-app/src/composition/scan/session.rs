//! What the runner keeps between the effects of one scan.
//!
//! Each effect runs on its own task, so the frame a capture took waits here for the save
//! that follows, next to the scan's folder, its mask model and the task that runs the stitch
//! helper. Everything is keyed by the scan number: a late task of an earlier scan finds a newer
//! number and leaves its result on the floor.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use image::RgbImage;
use tokio::task::{AbortHandle, JoinHandle};

use super::save::Work;
use crate::state::scan::AbortReason;

/// The scan's work, shared by the save and finish tasks; a save holds it while it runs.
pub(super) type SharedWork = Arc<Mutex<Work>>;

#[derive(Default)]
struct Session {
    seq: u64,
    frame: Option<RgbImage>,
    work: Option<SharedWork>,
    /// The task that waits for the helper: the stitch, then the check of the way home.
    helper_task: Option<AbortHandle>,
    /// The task of the last move sent, so the shutdown can recall a pulse still on its way.
    step: Option<JoinHandle<()>>,
    /// The camera is no longer the scan's to stop: the user took it over, or the shutdown park
    /// sends the stop.
    handed_over: bool,
}

impl Drop for Session {
    /// The helper task of a scan that is no longer current is stopped; its helper dies with it.
    fn drop(&mut self) {
        if let Some(h) = self.helper_task.take() {
            h.abort();
        }
    }
}

fn session() -> MutexGuard<'static, Session> {
    static SESSION: OnceLock<Mutex<Session>> = OnceLock::new();
    SESSION
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Scan `seq` starts with `work`; whatever an earlier scan left is dropped.
pub(super) fn begin(seq: u64, work: Work) {
    *session() = Session {
        seq,
        frame: None,
        work: Some(Arc::new(Mutex::new(work))),
        helper_task: None,
        step: None,
        handed_over: false,
    };
}

/// The work of scan `seq`, when it is still current.
pub(super) fn work(seq: u64) -> Option<SharedWork> {
    let s = session();
    if s.seq != seq {
        return None;
    }
    s.work.clone()
}

/// Whether a pulse of scan `seq` may still send its stop: yes after any end of the scan,
/// unless the camera was handed over or a newer scan has it.
pub(super) fn may_stop(seq: u64) -> bool {
    let s = session();
    s.seq == seq && !s.handed_over
}

/// Scan `seq` ended for `reason`. Only when the user's own command now moves the camera
/// ([`AbortReason::hands_over`]) does a running pulse leave its stop out; after any other end,
/// a preset save or delete among them, the pulse still stops the camera.
pub(super) fn hand_over_for(seq: u64, reason: Option<AbortReason>) {
    if reason.is_some_and(AbortReason::hands_over) {
        hand_over(seq);
    }
}

/// Scan `seq` gives up the camera: a running pulse leaves its stop out.
pub(super) fn hand_over(seq: u64) {
    let mut s = session();
    if s.seq == seq {
        s.handed_over = true;
    }
}

/// Keeps the frame scan `seq` just captured. `false` when that scan is no longer current.
pub(super) fn put_frame(seq: u64, frame: RgbImage) -> bool {
    let mut s = session();
    if s.seq != seq {
        return false;
    }
    s.frame = Some(frame);
    true
}

/// Takes the last frame of scan `seq`.
pub(super) fn take_frame(seq: u64) -> Option<RgbImage> {
    let mut s = session();
    if s.seq != seq {
        return None;
    }
    s.frame.take()
}

/// Scan `seq` ended; its frame is dropped and its work handed over for the last write.
pub(super) fn end(seq: u64) -> Option<SharedWork> {
    let mut s = session();
    if s.seq != seq {
        return None;
    }
    s.frame = None;
    s.work.take()
}

/// Keeps the handle of scan `seq`'s stitch or home check so a stop can cancel it. `false` when
/// that scan is no longer current; the caller must then stop the task itself.
pub(super) fn set_helper_task(seq: u64, h: AbortHandle) -> bool {
    let mut s = session();
    if s.seq != seq {
        return false;
    }
    if let Some(old) = s.helper_task.replace(h) {
        old.abort();
    }
    true
}

/// Stops scan `seq`'s stitch or home check, which kills its helper.
pub(super) fn cancel_helper_task(seq: u64) {
    let mut s = session();
    if s.seq == seq
        && let Some(h) = s.helper_task.take()
    {
        h.abort();
    }
}

/// Keeps the task of scan `seq`'s latest move; the scan sends a move only after the last one
/// answered.
/// A task of a scan that is no longer current is left to finish on its own.
pub(super) fn set_step(seq: u64, task: JoinHandle<()>) {
    let mut s = session();
    if s.seq == seq {
        s.step = Some(task);
    }
}

/// Takes the task of scan `seq`'s latest move, so the shutdown can cancel it.
pub(super) fn take_step(seq: u64) -> Option<JoinHandle<()>> {
    let mut s = session();
    if s.seq != seq {
        return None;
    }
    s.step.take()
}

/// Locks `work`, also after a panic in an earlier holder.
pub(super) fn lock(work: &SharedWork) -> MutexGuard<'_, Work> {
    work.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use camdeck_core::traits::PtzVelocity;
    use camdeck_pano::synth::{FakeCommand, FakePtzCamera, FakePtzConfig, Panorama};

    use super::super::moves::run_step;
    use super::*;
    use crate::state::scan::ScanStep;

    fn user(moves_camera: bool) -> Option<AbortReason> {
        Some(AbortReason::UserMove {
            same_camera: true,
            moves_camera,
        })
    }

    /// Runs a pulse of scan `seq` and ends that scan for `reason` while the pulse holds.
    async fn pulse_ended_by(seq: u64, reason: Option<AbortReason>) -> Vec<FakeCommand> {
        begin(seq, Work::default());
        let cam = FakePtzCamera::new(
            Arc::new(Panorama::generate(2, 400, 200)),
            FakePtzConfig::basic(),
        );
        let step = ScanStep::Pulse {
            velocity: PtzVelocity::clamped(0.5, 0.0, 0.0),
            millis: 400,
        };
        let may_stop = move || may_stop(seq);
        let ended = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            hand_over_for(seq, reason);
            let _ = end(seq);
        };
        let (moved, ()) = tokio::join!(run_step(&cam, &step, &may_stop), ended);
        moved.expect("pulse");
        cam.log().into_iter().map(|c| c.command).collect()
    }

    fn stopped(log: &[FakeCommand]) -> bool {
        log.contains(&FakeCommand::Stop)
    }

    // The session is one per process; one test walks every case so tests cannot race on it.
    #[tokio::test(start_paused = true)]
    async fn a_pulse_stops_unless_the_camera_was_handed_over() {
        begin(901, Work::default());
        assert!(may_stop(901));
        let _ = end(901);
        assert!(
            may_stop(901),
            "a scan that was stopped still stops its pulse"
        );
        hand_over(900);
        assert!(may_stop(901), "an older scan cannot hand this one over");
        hand_over(901);
        assert!(!may_stop(901));
        begin(902, Work::default());
        assert!(!may_stop(901), "a newer scan has the camera");
        assert!(may_stop(902));

        let saved = pulse_ended_by(903, user(false)).await;
        assert!(
            stopped(&saved),
            "a preset save still stops the pulse: {saved:?}"
        );
        let moved = pulse_ended_by(904, user(true)).await;
        assert!(
            !stopped(&moved),
            "no scan stop over the user's move: {moved:?}"
        );
        let other = pulse_ended_by(905, Some(AbortReason::Stopped)).await;
        assert!(stopped(&other), "{other:?}");
    }
}
