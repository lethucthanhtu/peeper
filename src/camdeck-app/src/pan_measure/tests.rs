//! The measurement against a fake PTZ camera: configurable ends, a full turn, no position, a
//! frozen picture, a timeout and a cancel. Time is tokio's paused clock.

use std::sync::Mutex;
use std::time::Duration;

use camdeck_core::caps::CapabilityKind;
use camdeck_core::error::Error;
use camdeck_core::ids::PresetId;
use camdeck_core::traits::{BoxFuture, Preset, Ptz, PtzPosition, PtzVelocity};
use camdeck_pano::geom::Thumb;
use camdeck_sitemap::model::{PanRange, RangeSource};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::*;

/// Degrees a second per unit of generic velocity (0.3 turns 20° a second).
const DEG_PER_SPEED: f32 = 200.0 / 3.0;
const HFOV: f32 = 90.0;
const W: usize = 160;
const H: usize = 90;
/// Texture pixels per degree: the thumbnail width over the field of view.
const PPD: f32 = W as f32 / HFOV;
/// The texture wraps after a full turn.
const TEX_W: usize = (360.0 * PPD) as usize;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cmd {
    Move(f32),
    Stop,
    Goto,
}

#[derive(Clone, Copy, PartialEq)]
enum Feed {
    Live,
    Frozen,
    Off,
}

struct State {
    deg: f32,
    vel: f32,
    until: Instant,
    at: Instant,
    log: Vec<Cmd>,
}

/// A fake PTZ camera with a live picture cut from a wide random texture.
struct Fake {
    /// The ends, degrees; `None` turns all the way round.
    limits: Option<(f32, f32)>,
    /// Degrees per generic pan unit the camera reports in; `None` reports no position.
    unit_deg: Option<f32>,
    pictures: Feed,
    refuse_moves: bool,
    texture: Vec<u8>,
    s: Mutex<State>,
}

impl Fake {
    fn new(limits: Option<(f32, f32)>, unit_deg: Option<f32>, pictures: Feed) -> Self {
        let mut seed = 0x9e37_79b9_u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 24) as u8
        };
        // Per-pixel noise: one clear best shift for the matcher.
        let texture = (0..TEX_W * H).map(|_| next()).collect();
        let now = Instant::now();
        Self {
            limits,
            unit_deg,
            pictures,
            refuse_moves: false,
            texture,
            s: Mutex::new(State {
                deg: 0.0,
                vel: 0.0,
                until: now,
                at: now,
                log: Vec::new(),
            }),
        }
    }

    fn closed() -> Self {
        Self::new(Some((-170.0, 170.0)), Some(170.0), Feed::Live)
    }

    fn deg(&self) -> f32 {
        self.advance().deg
    }

    fn log(&self) -> Vec<Cmd> {
        self.s.lock().unwrap().log.clone()
    }

    fn advance(&self) -> std::sync::MutexGuard<'_, State> {
        let mut s = self.s.lock().unwrap();
        let now = Instant::now();
        let end = now.min(s.until).max(s.at);
        let mut deg = s.deg + s.vel * (end - s.at).as_secs_f32();
        if let Some((lo, hi)) = self.limits {
            deg = deg.clamp(lo, hi);
        }
        s.deg = deg;
        s.at = now;
        s
    }
}

impl Ptz for Fake {
    fn continuous_move(
        &self,
        v: PtzVelocity,
        timeout: Duration,
    ) -> BoxFuture<'_, Result<(), Error>> {
        let refuse = self.refuse_moves;
        let mut s = self.advance();
        s.log.push(Cmd::Move(v.pan));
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
        s.deg = 30.0;
        s.log.push(Cmd::Goto);
        Box::pin(async { Ok(()) })
    }

    fn position(&self) -> BoxFuture<'_, Result<PtzPosition, Error>> {
        let deg = self.deg();
        let pan = self.unit_deg.map(|unit| {
            // A full-turn camera reports `-1..1` round the circle.
            let wrapped = (deg + 180.0).rem_euclid(360.0) - 180.0;
            wrapped / unit
        });
        Box::pin(async move {
            pan.map(|pan| PtzPosition {
                pan,
                tilt: 0.0,
                zoom: None,
            })
            .ok_or(Error::NotSupported {
                capability: CapabilityKind::Ptz,
            })
        })
    }
}

impl Frames for Fake {
    fn grab(&self) -> BoxFuture<'_, Option<Thumb>> {
        let deg = match self.pictures {
            Feed::Live => Some(self.deg()),
            Feed::Frozen => Some(0.0),
            Feed::Off => None,
        };
        let thumb = deg.and_then(|deg| {
            let x0 = (deg * PPD).round() as i64;
            let pixels = (0..H)
                .flat_map(|y| (0..W).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let tx = (x0 + x as i64).rem_euclid(TEX_W as i64) as usize;
                    self.texture[y * TEX_W + tx]
                })
                .collect();
            Thumb::new(W, H, pixels)
        });
        Box::pin(async move { thumb })
    }
}

fn request() -> Request {
    Request {
        home: None,
        hfov_deg: Some(HFOV),
    }
}

async fn run(fake: &Fake, frames: &dyn Frames, req: &Request) -> Result<PanRange, Failure> {
    measure(fake, frames, req, &CancellationToken::new(), &|_| {}).await
}

fn ends_with_stop(fake: &Fake) -> bool {
    fake.log().last() == Some(&Cmd::Stop)
}

#[tokio::test(start_paused = true)]
async fn a_camera_with_a_position_is_measured_from_its_ends_and_its_pictures() {
    let fake = Fake::closed();
    let phases = Mutex::new(Vec::new());
    let range = measure(&fake, &fake, &request(), &CancellationToken::new(), &|p| {
        phases.lock().unwrap().push(p)
    })
    .await
    .unwrap();
    assert_eq!(range.source, RangeSource::Pictures);
    assert!((range.left_limit.unwrap() + 1.0).abs() < 1e-3, "{range:?}");
    assert!((range.right_limit.unwrap() - 1.0).abs() < 1e-3, "{range:?}");
    let span = range.span_deg.unwrap();
    assert!((span - 340.0).abs() < 3.0, "span {span}");
    assert!((range.left_deg.unwrap() - 170.0).abs() < 3.0, "{range:?}");
    assert!((range.deg_per_unit() - 170.0).abs() < 2.0);
    assert!(!range.full_turn);
    assert_eq!(
        *phases.lock().unwrap(),
        [Phase::Left, Phase::Right, Phase::Returning]
    );
    // Back where it started, and still.
    assert!(fake.deg().abs() < 3.0, "home at {}", fake.deg());
    assert!(ends_with_stop(&fake));
}

#[tokio::test(start_paused = true)]
async fn without_pictures_the_ends_are_known_and_the_degrees_are_not() {
    let fake = Fake::closed();
    let range = run(&fake, &(), &request()).await.unwrap();
    assert_eq!(range.source, RangeSource::Positions);
    assert_eq!(range.span_deg, None);
    assert!(range.left_limit.is_some() && range.right_limit.is_some());
    // Unknown degrees keep the default scale.
    assert_eq!(
        range.deg_per_unit(),
        camdeck_sitemap::model::DEFAULT_DEG_PER_UNIT
    );
    assert!(fake.deg().abs() < 3.0);
}

#[tokio::test(start_paused = true)]
async fn a_position_that_wraps_round_is_a_full_turn() {
    let fake = Fake::new(None, Some(180.0), Feed::Live);
    let range = run(&fake, &fake, &request()).await.unwrap();
    assert!(range.full_turn);
    assert_eq!(range.span_deg, Some(360.0));
    assert!(
        fake.deg()
            .rem_euclid(360.0)
            .min(360.0 - fake.deg().rem_euclid(360.0))
            < 3.0
    );
    assert!(ends_with_stop(&fake));
}

#[tokio::test(start_paused = true)]
async fn a_camera_without_a_position_is_measured_from_its_pictures() {
    let fake = Fake::new(Some((-150.0, 120.0)), None, Feed::Live);
    let range = run(&fake, &fake, &request()).await.unwrap();
    assert_eq!(range.source, RangeSource::Pictures);
    assert_eq!((range.left_limit, range.right_limit), (None, None));
    let span = range.span_deg.unwrap();
    assert!((span - 270.0).abs() < 3.0, "span {span}");
    assert!((range.left_deg.unwrap() - 150.0).abs() < 3.0);
    // The way back goes by time: close to the start, not exact.
    assert!(fake.deg().abs() < 15.0, "home at {}", fake.deg());
    assert!(ends_with_stop(&fake));
}

#[tokio::test(start_paused = true)]
async fn a_frozen_picture_is_no_movement_and_the_camera_is_still_stopped() {
    let fake = Fake::new(Some((-150.0, 120.0)), None, Feed::Frozen);
    assert_eq!(
        run(&fake, &fake, &request()).await,
        Err(Failure::NoMovement)
    );
    assert!(ends_with_stop(&fake));
}

#[tokio::test(start_paused = true)]
async fn no_position_and_no_picture_moves_nothing() {
    let fake = Fake::new(Some((-150.0, 120.0)), None, Feed::Off);
    assert_eq!(run(&fake, &fake, &request()).await, Err(Failure::Blind));
    assert!(fake.log().is_empty());
}

/// The live picture of a tile that is still waking up: nothing for the first `misses` grabs.
struct Late<'a> {
    inner: &'a Fake,
    misses: std::sync::atomic::AtomicU32,
}

impl<'a> Late<'a> {
    fn new(inner: &'a Fake, misses: u32) -> Self {
        Self {
            inner,
            misses: std::sync::atomic::AtomicU32::new(misses),
        }
    }
}

impl Frames for Late<'_> {
    fn grab(&self) -> BoxFuture<'_, Option<Thumb>> {
        use std::sync::atomic::Ordering::SeqCst;
        let waiting = self
            .misses
            .try_update(SeqCst, SeqCst, |n| n.checked_sub(1))
            .is_ok();
        if waiting {
            Box::pin(async { None })
        } else {
            self.inner.grab()
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_picture_that_is_late_is_waited_for_not_called_blind() {
    // A tile that was asleep needs a moment to bring its picture back; the camera gives no
    // position, so the measurement waits for the picture instead of giving up at once.
    let fake = Fake::new(Some((-150.0, 120.0)), None, Feed::Live);
    let late = Late::new(&fake, 6);
    let range = run(&fake, &late, &request()).await.unwrap();
    assert_eq!(range.source, RangeSource::Pictures);
    assert!(ends_with_stop(&fake));
}

#[tokio::test(start_paused = true)]
async fn a_picture_that_never_comes_gives_up_after_the_wait_and_moves_nothing() {
    let fake = Fake::new(Some((-150.0, 120.0)), None, Feed::Off);
    let began = Instant::now();
    assert_eq!(run(&fake, &fake, &request()).await, Err(Failure::Blind));
    assert!(began.elapsed() >= PICTURE_WAIT);
    assert!(began.elapsed() < PICTURE_WAIT + TICK * 2);
    assert!(fake.log().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_cancel_while_waiting_for_the_picture_sends_nothing() {
    let fake = Fake::new(Some((-150.0, 120.0)), None, Feed::Off);
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(2)).await;
        stop.cancel();
    });
    let began = Instant::now();
    let result = measure(&fake, &fake, &request(), &cancel, &|_| {}).await;
    assert_eq!(result, Err(Failure::Cancelled));
    assert!(began.elapsed() < Duration::from_secs(4));
    assert!(fake.log().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_camera_that_never_stops_times_out_and_is_stopped_and_sent_home() {
    // Turns all the way round, no position to see the wrap: the picture never stops moving.
    let fake = Fake::new(None, None, Feed::Live);
    let began = Instant::now();
    assert_eq!(run(&fake, &fake, &request()).await, Err(Failure::Timeout));
    assert!(began.elapsed() >= DIRECTION_TIMEOUT);
    assert!(ends_with_stop(&fake));
    // It turned back the other way for as long as it went.
    assert!(
        fake.log()
            .iter()
            .any(|c| matches!(c, Cmd::Move(v) if *v > 0.0))
    );
}

#[tokio::test(start_paused = true)]
async fn a_cancel_stops_the_camera_and_brings_it_back() {
    let fake = Fake::closed();
    let cancel = CancellationToken::new();
    let req = request();
    let (result, ()) = tokio::join!(measure(&fake, &fake, &req, &cancel, &|_| {}), async {
        tokio::time::sleep(Duration::from_secs(3)).await;
        cancel.cancel();
    });
    assert_eq!(result, Err(Failure::Cancelled));
    assert!(fake.log().contains(&Cmd::Stop));
    assert!(fake.deg().abs() < 3.0, "home at {}", fake.deg());
    assert!(ends_with_stop(&fake));
}

#[tokio::test(start_paused = true)]
async fn a_home_preset_is_where_the_camera_goes_back_to() {
    let fake = Fake::closed();
    let req = Request {
        home: Some(PresetId::new("home")),
        ..request()
    };
    run(&fake, &fake, &req).await.unwrap();
    let log = fake.log();
    assert_eq!(log[log.len() - 2..], [Cmd::Stop, Cmd::Goto]);
    assert_eq!(fake.deg(), 30.0);
}

#[tokio::test(start_paused = true)]
async fn a_camera_that_refuses_to_move_is_still_sent_a_stop() {
    let mut fake = Fake::closed();
    fake.refuse_moves = true;
    assert!(matches!(
        run(&fake, &fake, &request()).await,
        Err(Failure::Camera(_))
    ));
    assert!(fake.log().contains(&Cmd::Stop));
}

#[tokio::test(start_paused = true)]
async fn a_cancel_before_the_first_move_sends_nothing() {
    let fake = Fake::closed();
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert_eq!(
        measure(&fake, &fake, &request(), &cancel, &|_| {}).await,
        Err(Failure::Cancelled)
    );
    assert!(fake.log().is_empty(), "{:?}", fake.log());
}

/// The live picture of a tile whose frame never comes (a tile that just restarted).
struct Hung;

impl Frames for Hung {
    fn grab(&self) -> BoxFuture<'_, Option<Thumb>> {
        Box::pin(std::future::pending())
    }
}

#[tokio::test(start_paused = true)]
async fn a_cancel_during_a_grab_that_never_resolves_stops_the_camera_at_once() {
    // The move goes out after the first grab gives up (1 s); the next grab starts at 1.5 s and
    // would hold the sweep until 2.5 s. The cancel at 2 s must not wait for it.
    let fake = Fake::closed();
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(2)).await;
        stop.cancel();
    });
    let began = Instant::now();
    // The way back starts the moment the sweep gives up; the trip home itself takes a while.
    let returning = Mutex::new(None);
    let result = measure(&fake, &Hung, &request(), &cancel, &|p| {
        if p == Phase::Returning {
            *returning.lock().unwrap() = Some(began.elapsed());
        }
    })
    .await;
    assert_eq!(result, Err(Failure::Cancelled));
    assert!(fake.log().iter().any(|c| matches!(c, Cmd::Move(_))));
    assert!(ends_with_stop(&fake), "{:?}", fake.log());
    let left_sweep = returning.lock().unwrap().expect("the camera was sent home");
    assert!(
        left_sweep < Duration::from_millis(2100),
        "the sweep took {left_sweep:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_cancel_during_the_first_grab_of_a_sweep_sends_nothing() {
    // The camera has a position, so the sweep starts at once and its first grab hangs.
    let fake = Fake::closed();
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        stop.cancel();
    });
    let began = Instant::now();
    let result = measure(&fake, &Hung, &request(), &cancel, &|_| {}).await;
    assert_eq!(result, Err(Failure::Cancelled));
    assert!(began.elapsed() < Duration::from_millis(400));
    assert!(fake.log().is_empty(), "{:?}", fake.log());
}

#[tokio::test(start_paused = true)]
async fn a_grab_that_never_resolves_is_a_missing_picture() {
    // Positions alone still measure the ends, exactly as with no pictures at all.
    let fake = Fake::closed();
    let range = run(&fake, &Hung, &request()).await.unwrap();
    assert_eq!(range.source, RangeSource::Positions);
    assert!(range.left_limit.is_some() && range.right_limit.is_some());
    assert!(ends_with_stop(&fake));
}
