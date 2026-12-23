//! What a scan keeps between its effects, and what stops its pulse and its helper task.

use std::future::pending;
use std::path::Path;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use camdeck_config::model::{Config, Layout};
use camdeck_config::paths::DataDir;
use camdeck_config::store::ConfigStore;
use camdeck_core::secret::InMemorySecretStore;
use camdeck_core::traits::PtzVelocity;
use camdeck_lan::provider::LanProvider;
use camdeck_pano::synth::{FakeCommand, FakePtzCamera, FakePtzConfig, Panorama};

use super::super::super::runtime::{Notifier, Runtime};
use super::super::moves::run_step;
use super::super::run;
use super::*;
use crate::state::AppState;
use crate::state::scan::{ScanEffect, ScanStep};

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

/// The session is one per process: every test that begins one holds this first, so tests cannot
/// race on it.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test(start_paused = true)]
async fn a_pulse_stops_unless_the_camera_was_handed_over() {
    let _turn = TURN.lock().await;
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

/// A task that never ends by itself, like a helper that does not answer.
fn helper() -> (JoinHandle<()>, AbortHandle) {
    let task = tokio::spawn(pending());
    let abort = task.abort_handle();
    (task, abort)
}

/// Whether `task` was stopped. The clock is paused, so one that still runs costs no time.
async fn aborted(task: &mut JoinHandle<()>) -> bool {
    match tokio::time::timeout(Duration::from_secs(1), task).await {
        Ok(end) => end.is_err_and(|e| e.is_cancelled()),
        Err(_) => false,
    }
}

#[tokio::test(start_paused = true)]
async fn a_newer_helper_task_replaces_and_stops_the_older_one() {
    let _turn = TURN.lock().await;
    begin(911, Work::default());
    let (mut stitch, abort) = helper();
    assert!(set_helper_task(911, abort));
    let (mut check, abort) = helper();
    assert!(set_helper_task(911, abort));
    assert!(aborted(&mut stitch).await, "the replaced task is stopped");
    assert!(!aborted(&mut check).await, "the new one runs on");

    begin(912, Work::default());
    assert!(aborted(&mut check).await, "a new scan stops what is left");
}

#[tokio::test(start_paused = true)]
async fn a_helper_task_of_an_older_scan_is_refused() {
    let _turn = TURN.lock().await;
    begin(922, Work::default());
    let (mut current, abort) = helper();
    assert!(set_helper_task(922, abort));
    let (_late, abort) = helper();
    assert!(!set_helper_task(921, abort), "its caller has to stop it");
    assert!(!aborted(&mut current).await);
    cancel_helper_task(922);
    assert!(aborted(&mut current).await, "the current task was kept");
}

#[tokio::test(start_paused = true)]
async fn the_cancel_effect_stops_the_helper_task_of_its_own_scan_only() {
    let _turn = TURN.lock().await;
    let home = tempfile::tempdir().expect("tmp");
    let data = home.path().join("data");
    let dir = DataDir::resolve(Some(data.into()), Path::new("E:\\unused"));
    let state = AppState::new(&dir, &Config::default(), Layout::default());
    let store = Arc::new(InMemorySecretStore::new());
    let rt = Runtime::new(
        tokio::runtime::Handle::current(),
        Arc::new(ConfigStore::new(dir)),
        store.clone(),
        Arc::new(LanProvider::new(store, None)),
        home.path().join("bridges"),
    );
    let cancel = |seq| {
        let (tx, _) = mpsc::channel();
        let n = Notifier {
            tx,
            repaint: Arc::new(|| {}),
        };
        run(&rt, &state, ScanEffect::CancelHelper { seq }, n);
    };
    begin(932, Work::default());
    let (mut task, abort) = helper();
    assert!(set_helper_task(932, abort));
    cancel(931);
    assert!(!aborted(&mut task).await, "an older scan's cancel is late");
    cancel(932);
    assert!(aborted(&mut task).await);
}
