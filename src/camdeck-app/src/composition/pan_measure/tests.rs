//! How each ending treats the camera, against a fake PTZ camera on tokio's paused clock: which
//! commands go out after the cut, in what order, and where the camera ends up.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camdeck_core::caps::{Capabilities, CapabilityKind, DeviceInfo};
use camdeck_core::error::Error;
use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::traits::{BoxFuture, Device, Preset, Ptz, PtzPosition, PtzVelocity};
use camdeck_sitemap::model::PanRange;
use tokio::runtime::Handle;
use tokio::time::{Instant, sleep};

use super::runner::{Connecting, Job, Runner, longest_wait};
use super::{wait, wait_at_most};
use crate::pan_measure::{Failure, Request};
use crate::state::pan_measure::Ending;

/// Degrees a second per unit of generic velocity.
const DEG_PER_SPEED: f32 = 200.0 / 3.0;
/// Degrees per generic pan unit; the ends are one unit either way.
const UNIT_DEG: f32 = 170.0;
/// Where the fake home preset points, degrees.
const HOME_DEG: f32 = 30.0;
/// The other owner's move, told apart from the measurement's own by its speed.
const OWNER: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cmd {
    Move(f32),
    Stop,
    Goto,
}

struct State {
    deg: f32,
    vel: f32,
    until: Instant,
    at: Instant,
    moves: usize,
    log: Vec<Cmd>,
}

/// A PTZ camera with ends at ±170°, a home preset at 30° and an optional failing move.
struct Cam {
    id: DeviceId,
    /// The move, counted from one, that the camera refuses (once).
    fail_move: Option<usize>,
    s: Mutex<State>,
}

impl Cam {
    fn new(fail_move: Option<usize>) -> Arc<Self> {
        let now = Instant::now();
        Arc::new(Self {
            id: DeviceId::new("fake:ptz"),
            fail_move,
            s: Mutex::new(State {
                deg: 0.0,
                vel: 0.0,
                until: now,
                at: now,
                moves: 0,
                log: Vec::new(),
            }),
        })
    }

    fn advance(&self) -> std::sync::MutexGuard<'_, State> {
        let mut s = self.s.lock().unwrap();
        let now = Instant::now();
        let end = now.min(s.until).max(s.at);
        let deg = s.deg + s.vel * (end - s.at).as_secs_f32();
        s.deg = deg.clamp(-UNIT_DEG, UNIT_DEG);
        s.at = now;
        s
    }

    fn deg(&self) -> f32 {
        self.advance().deg
    }

    fn log(&self) -> Vec<Cmd> {
        self.s.lock().unwrap().log.clone()
    }
}

impl Device for Cam {
    fn id(&self) -> &DeviceId {
        &self.id
    }
    fn info(&self) -> DeviceInfo {
        DeviceInfo::default()
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }
    fn probe(&self) -> BoxFuture<'_, Result<Capabilities, Error>> {
        Box::pin(async { Ok(Capabilities::default()) })
    }
    fn ptz(&self) -> Option<&dyn Ptz> {
        Some(self)
    }
}

impl Ptz for Cam {
    fn continuous_move(
        &self,
        v: PtzVelocity,
        timeout: Duration,
    ) -> BoxFuture<'_, Result<(), Error>> {
        let mut s = self.advance();
        s.moves += 1;
        s.log.push(Cmd::Move(v.pan));
        let refuse = self.fail_move == Some(s.moves);
        if !refuse {
            s.vel = v.pan * DEG_PER_SPEED;
            s.until = Instant::now() + timeout;
        }
        drop(s);
        Box::pin(async move {
            if refuse {
                Err(Error::NotSupported {
                    capability: CapabilityKind::Ptz,
                })
            } else {
                Ok(())
            }
        })
    }

    fn stop(&self) -> BoxFuture<'_, Result<(), Error>> {
        let mut s = self.advance();
        s.vel = 0.0;
        s.log.push(Cmd::Stop);
        Box::pin(async { Ok(()) })
    }

    fn presets(&self) -> BoxFuture<'_, Result<Vec<Preset>, Error>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn goto_preset<'a>(&'a self, _id: &'a PresetId) -> BoxFuture<'a, Result<(), Error>> {
        let mut s = self.advance();
        s.vel = 0.0;
        s.deg = HOME_DEG;
        s.log.push(Cmd::Goto);
        Box::pin(async { Ok(()) })
    }

    fn position(&self) -> BoxFuture<'_, Result<PtzPosition, Error>> {
        let pan = self.deg() / UNIT_DEG;
        Box::pin(async move {
            Ok(PtzPosition {
                pan,
                tilt: 0.0,
                zoom: None,
            })
        })
    }
}

type Outcome = Arc<Mutex<Option<Result<PanRange, Failure>>>>;

/// The camera once it answers, after `delay`.
fn reach(cam: &Arc<Cam>, delay: Duration) -> Connecting {
    let cam = cam.clone();
    Box::pin(async move {
        sleep(delay).await;
        Ok(cam as Arc<dyn Device>)
    })
}

/// Starts measurement 1 of `cam` and gives back where its result lands.
fn start(runner: &Runner, cam: &Arc<Cam>, home: Option<&str>, delay: Duration) -> Outcome {
    let out: Outcome = Arc::default();
    let sink = out.clone();
    let job = Job {
        seq: 1,
        device: cam.id.clone(),
        request: Request {
            home: home.map(PresetId::new),
            hfov_deg: None,
        },
        connect: reach(cam, delay),
    };
    runner.start(
        &Handle::current(),
        job,
        (),
        |_| {},
        move |r| {
            *sink.lock().unwrap() = Some(r);
        },
    );
    out
}

/// Cuts measurement 1 short and sends whatever stop the ending asks for.
async fn cut(runner: &Runner, cam: &Arc<Cam>, ending: Ending) {
    let connect = |_: &DeviceId| reach(cam, Duration::ZERO);
    if let Some(stop) = runner.cancel(1, ending, &connect) {
        stop.await;
    }
}

/// Waits (on the paused clock) until the measurement answers.
async fn result(out: &Outcome) -> Result<PanRange, Failure> {
    for _ in 0..1000 {
        if let Some(r) = out.lock().unwrap().take() {
            return r;
        }
        sleep(Duration::from_millis(100)).await;
    }
    panic!("the measurement never answered");
}

#[tokio::test(start_paused = true)]
async fn a_takeover_stops_the_camera_before_the_new_owner_moves_it() {
    let runner = Runner::default();
    let cam = Cam::new(None);
    let out = start(&runner, &cam, Some("home"), Duration::ZERO);
    sleep(Duration::from_secs(3)).await;
    let before = cam.log().len();
    assert!(before > 0, "the sweep had started");

    cut(&runner, &cam, Ending::TakeOver).await;
    // The new owner's command, sent only once the stop above is done.
    cam.continuous_move(
        PtzVelocity::clamped(OWNER, 0.0, 0.0),
        Duration::from_secs(1),
    )
    .await
    .unwrap();
    sleep(Duration::from_secs(30)).await;

    assert_eq!(cam.log()[before..], [Cmd::Stop, Cmd::Move(OWNER)]);
    assert!(out.lock().unwrap().is_none(), "a takeover answers nothing");
}

#[tokio::test(start_paused = true)]
async fn a_takeover_whose_stop_runs_over_sends_a_bare_stop_before_the_new_owner_moves() {
    let runner = Runner::default();
    let cam = Cam::new(None);
    let out = start(&runner, &cam, Some("home"), Duration::ZERO);
    sleep(Duration::from_secs(3)).await;
    let before = cam.log().len();

    // The takeover's own stop hangs on a camera that never answers; the bare stop after it
    // reaches the camera at once.
    let calls = AtomicUsize::new(0);
    let connect = |_: &DeviceId| {
        let hangs = calls.fetch_add(1, Ordering::SeqCst) == 0;
        reach(
            &cam,
            if hangs {
                Duration::from_secs(60)
            } else {
                Duration::ZERO
            },
        )
    };
    let began = Instant::now();
    let stop = runner.cancel(1, Ending::TakeOver, &connect).unwrap();
    stop.await;
    assert!(began.elapsed() <= longest_wait(Ending::TakeOver));
    // The new owner's command, sent only once the stop above is done.
    cam.continuous_move(
        PtzVelocity::clamped(OWNER, 0.0, 0.0),
        Duration::from_secs(1),
    )
    .await
    .unwrap();
    sleep(Duration::from_secs(90)).await;

    // No late stop from the hung one after the new owner's move.
    assert_eq!(cam.log()[before..], [Cmd::Stop, Cmd::Move(OWNER)]);
    assert!(out.lock().unwrap().is_none(), "a takeover answers nothing");
}

/// Real time, on a runtime busy for a while before it polls the stop: the UI's wait must not give
/// up before the runner's own deadline, which starts only at that first poll.
#[test]
fn the_ui_wait_lets_a_late_bare_stop_out_before_the_new_owner_moves() {
    /// How long the runtime is busy before it polls the stop.
    const BUSY: Duration = Duration::from_millis(400);
    /// How long the bare stop takes to reach the camera, just inside its own limit.
    const LATE: Duration = Duration::from_millis(700);

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let handle = rt.handle().clone();
    let (quit, quitting) = tokio::sync::oneshot::channel::<()>();
    let driver = std::thread::spawn(move || {
        rt.block_on(async {
            let _ = quitting.await;
        });
    });
    let runner = Runner::default();
    let cam = Cam::new(None);
    {
        let _in = handle.enter();
        start(&runner, &cam, Some("home"), Duration::ZERO);
    }
    std::thread::sleep(Duration::from_millis(500));

    // The takeover's own stop hangs; the bare stop after it is slow but in time.
    let calls = AtomicUsize::new(0);
    let connect = |_: &DeviceId| {
        let hangs = calls.fetch_add(1, Ordering::SeqCst) == 0;
        reach(&cam, if hangs { Duration::from_secs(60) } else { LATE })
    };
    let stop = runner.cancel(1, Ending::TakeOver, &connect).unwrap();
    let (busy, busy_now) = std::sync::mpsc::channel();
    handle.spawn(async move {
        let _ = busy.send(());
        std::thread::sleep(BUSY);
    });
    busy_now.recv().unwrap();
    let before = cam.log().len();

    wait(&handle, stop, Ending::TakeOver);
    // The new owner's command, sent once the UI's wait is over.
    let owner = cam.continuous_move(
        PtzVelocity::clamped(OWNER, 0.0, 0.0),
        Duration::from_secs(1),
    );
    drop(owner);
    std::thread::sleep(Duration::from_secs(1));
    let _ = quit.send(());
    driver.join().unwrap();

    assert_eq!(cam.log()[before..], [Cmd::Stop, Cmd::Move(OWNER)]);
}

/// Real time, on a runtime stalled past the UI's wait: the UI gives up and the stop it gave up
/// on never goes out, so it cannot halt the new owner's move once the runtime runs again.
#[test]
fn a_stop_the_ui_gave_up_on_never_reaches_the_camera_after_the_new_owner() {
    /// How long the runtime is stalled before it could poll the stop.
    const STALL: Duration = Duration::from_millis(400);

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let handle = rt.handle().clone();
    let (quit, quitting) = tokio::sync::oneshot::channel::<()>();
    let driver = std::thread::spawn(move || {
        rt.block_on(async {
            let _ = quitting.await;
        });
    });
    let cam = Cam::new(None);
    let (stalled, stalled_now) = std::sync::mpsc::channel();
    handle.spawn(async move {
        let _ = stalled.send(());
        std::thread::sleep(STALL);
    });
    stalled_now.recv().unwrap();

    let stopping = Arc::clone(&cam);
    let stop: BoxFuture<'static, ()> = Box::pin(async move {
        let _ = stopping.stop().await;
    });
    wait_at_most(&handle, stop, Duration::from_millis(50));
    // The new owner's command, sent once the UI's wait is over.
    drop(cam.continuous_move(
        PtzVelocity::clamped(OWNER, 0.0, 0.0),
        Duration::from_secs(1),
    ));
    std::thread::sleep(STALL * 2);
    let _ = quit.send(());
    driver.join().unwrap();

    assert_eq!(cam.log(), [Cmd::Move(OWNER)]);
}

/// Real time: a stop already handed to the camera cannot be called back when the UI gives up. It
/// reached the camera before the give-up, so the new owner's move still comes after it and stands.
/// What happens on the wire past that point is out of the app's hands (ADR-0074).
#[test]
fn a_stop_already_sent_when_the_ui_gives_up_lands_before_the_new_owner() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let handle = rt.handle().clone();
    let (quit, quitting) = tokio::sync::oneshot::channel::<()>();
    let driver = std::thread::spawn(move || {
        rt.block_on(async {
            let _ = quitting.await;
        });
    });
    let cam = Cam::new(None);
    // The stop is handed to the camera before the UI starts waiting, and its reply is held up
    // (the runtime stalled on it) until the test lets it go, so the UI is sure to give up.
    // The stop borrows the camera; one leaked handle to this test's fake lets it outlive the scope.
    let stopping: &'static Arc<Cam> = Box::leak(Box::new(Arc::clone(&cam)));
    let sent = stopping.stop();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let stop: BoxFuture<'static, ()> = Box::pin(async move {
        let _ = released.recv();
        let _ = sent.await;
    });
    wait_at_most(&handle, stop, Duration::from_millis(50));
    drop(cam.continuous_move(
        PtzVelocity::clamped(OWNER, 0.0, 0.0),
        Duration::from_secs(1),
    ));
    let _ = release.send(());
    let _ = quit.send(());
    driver.join().unwrap();

    assert_eq!(cam.log(), [Cmd::Stop, Cmd::Move(OWNER)]);
    assert!(cam.advance().vel > 0.0, "the new owner's move stands");
}

#[tokio::test(start_paused = true)]
async fn a_removed_camera_is_stopped_and_brought_back_after_it_left_the_device_list() {
    let runner = Runner::default();
    let cam = Cam::new(None);
    let out = start(&runner, &cam, None, Duration::ZERO);
    sleep(Duration::from_secs(3)).await;
    assert!(cam.deg() < -30.0, "turned left, at {}", cam.deg());
    let before = cam.log().len();

    // The camera has left the tiles and devices: nothing can reach it by its id any more.
    let gone =
        |_: &DeviceId| -> Connecting { Box::pin(async { Err(Error::Offline { device: None }) }) };
    assert!(runner.cancel(1, Ending::Removed, &gone).is_none());
    // A second cut does not abort the way back.
    assert!(runner.cancel(1, Ending::Return, &gone).is_none());

    assert_eq!(result(&out).await, Err(Failure::Cancelled));
    let after = &cam.log()[before..];
    assert_eq!(after.first(), Some(&Cmd::Stop), "{after:?}");
    assert_eq!(after.last(), Some(&Cmd::Stop), "{after:?}");
    assert!(cam.deg().abs() < 3.0, "back at {}", cam.deg());
}

#[tokio::test(start_paused = true)]
async fn quitting_stops_the_camera_then_recalls_its_home_preset() {
    let runner = Runner::default();
    let cam = Cam::new(None);
    let out = start(&runner, &cam, Some("home"), Duration::ZERO);
    sleep(Duration::from_secs(3)).await;
    let before = cam.log().len();

    cut(&runner, &cam, Ending::Quit).await;
    sleep(Duration::from_secs(30)).await;

    assert_eq!(cam.log()[before..], [Cmd::Stop, Cmd::Goto]);
    assert!((cam.deg() - HOME_DEG).abs() < f32::EPSILON);
    assert!(out.lock().unwrap().is_none());
}

#[tokio::test(start_paused = true)]
async fn quitting_without_a_home_preset_only_stops_the_camera() {
    let runner = Runner::default();
    let cam = Cam::new(None);
    let out = start(&runner, &cam, None, Duration::ZERO);
    sleep(Duration::from_secs(3)).await;
    let before = cam.log().len();

    cut(&runner, &cam, Ending::Quit).await;
    let stopped_at = cam.deg();
    sleep(Duration::from_secs(30)).await;

    assert_eq!(cam.log()[before..], [Cmd::Stop]);
    assert!(
        (cam.deg() - stopped_at).abs() < f32::EPSILON,
        "it stays put"
    );
    assert!(out.lock().unwrap().is_none());
}

#[tokio::test(start_paused = true)]
async fn a_camera_error_mid_sweep_still_stops_and_returns_the_camera() {
    let runner = Runner::default();
    let cam = Cam::new(Some(4));
    let out = start(&runner, &cam, None, Duration::ZERO);

    assert!(matches!(result(&out).await, Err(Failure::Camera(_))));
    let log = cam.log();
    let failed = log
        .iter()
        .enumerate()
        .filter(|(_, c)| matches!(c, Cmd::Move(_)))
        .nth(3)
        .map(|(i, _)| i)
        .unwrap();
    let after = &log[failed + 1..];
    assert_eq!(after.first(), Some(&Cmd::Stop), "{after:?}");
    assert_eq!(after.last(), Some(&Cmd::Stop), "{after:?}");
    assert!(cam.deg().abs() < 3.0, "back at {}", cam.deg());
}

#[tokio::test(start_paused = true)]
async fn a_cancel_while_connecting_sends_no_command() {
    let runner = Runner::default();
    let cam = Cam::new(None);
    let out = start(&runner, &cam, None, Duration::from_secs(5));
    sleep(Duration::from_secs(1)).await;

    cut(&runner, &cam, Ending::Return).await;

    assert_eq!(result(&out).await, Err(Failure::Cancelled));
    sleep(Duration::from_secs(30)).await;
    assert!(cam.log().is_empty(), "{:?}", cam.log());
}
