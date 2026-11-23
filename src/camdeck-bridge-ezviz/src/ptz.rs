//! Cloud PTZ with a mandatory stop.
//!
//! The EZVIZ cloud only knows "start moving in direction D at speed S" and "stop". A
//! camera that keeps moving because the app crashed or the network dropped is a real
//! hazard, so this controller owns the safety rules:
//!
//! - every `ptz.move` arms a timer (`timeoutMs`, clamped to 100..=10000, default 1000);
//!   when it fires without a newer move the camera is stopped;
//! - the same direction and speed only re-arms the timer (no extra cloud call);
//! - a different direction stops the old movement before starting the new one;
//! - a start that fails with an unclear outcome (timeout, transport) still arms the timer;
//! - [`PtzController::stop_all`] (on `shutdown` and stdin EOF) stops every camera at once
//!   within a 2 s deadline, and no move starts afterwards.
//!
//! Cloud calls go through a [`PtzSink`] so the controller does not need to know about
//! accounts or sessions.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use serde_json::json;
use tokio::sync::{Mutex, mpsc};
use tokio::task::JoinSet;

use crate::api::{ApiError, BoxFut, PTZ_SPEED_MAX, PTZ_SPEED_MIN, PtzAction, PtzDirection};
use crate::log::log;

/// `timeoutMs` used when the caller sends none (the protocol default).
pub const DEFAULT_TIMEOUT_MS: u64 = 1000;
/// Shortest accepted `timeoutMs`.
pub const MIN_TIMEOUT_MS: u64 = 100;
/// Longest accepted `timeoutMs`.
pub const MAX_TIMEOUT_MS: u64 = 10_000;
/// How long [`PtzController::stop_all`] may take.
pub const STOP_ALL_DEADLINE: Duration = Duration::from_secs(2);

/// Where PTZ cloud calls go. Implemented by the account manager, which picks the right
/// session and refreshes it when needed.
pub trait PtzSink: Send + Sync + 'static {
    /// Sends one start or stop for the camera with this serial.
    fn send<'a>(
        &'a self,
        serial: &'a str,
        dir: PtzDirection,
        action: PtzAction,
        speed: u8,
    ) -> BoxFut<'a, Result<(), ApiError>>;
}

/// Picks the cloud direction and speed for a velocity pair, or `None` when both axes
/// are zero (which means stop). The dominant axis wins; zoom is not supported.
pub fn plan(pan: f64, tilt: f64) -> Option<(PtzDirection, u8)> {
    let pan = finite(pan);
    let tilt = finite(tilt);
    if pan == 0.0 && tilt == 0.0 {
        return None;
    }
    if pan.abs() >= tilt.abs() {
        let dir = if pan < 0.0 {
            PtzDirection::Left
        } else {
            PtzDirection::Right
        };
        Some((dir, speed_for(pan)))
    } else {
        let dir = if tilt > 0.0 {
            PtzDirection::Up
        } else {
            PtzDirection::Down
        };
        Some((dir, speed_for(tilt)))
    }
}

fn finite(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

/// Maps a velocity in `[-1, 1]` to a cloud speed in `PTZ_SPEED_MIN..=PTZ_SPEED_MAX`.
pub fn speed_for(v: f64) -> u8 {
    let span = f64::from(PTZ_SPEED_MAX - PTZ_SPEED_MIN);
    let steps = (finite(v).clamp(-1.0, 1.0).abs() * span).round();
    PTZ_SPEED_MIN + steps as u8
}

/// Clamps a caller-supplied `timeoutMs`.
pub fn clamp_timeout(ms: u64) -> Duration {
    Duration::from_millis(ms.clamp(MIN_TIMEOUT_MS, MAX_TIMEOUT_MS))
}

/// True when the cloud may have carried out a call that returned this error: the request
/// may have reached it even though no clear answer came back.
fn outcome_unknown(e: &ApiError) -> bool {
    matches!(
        e,
        ApiError::Offline(_) | ApiError::Timeout | ApiError::Protocol(_)
    )
}

fn shutting_down() -> ApiError {
    ApiError::Offline("bridge is shutting down".to_string())
}

#[derive(Clone, Copy)]
struct Active {
    dir: PtzDirection,
    speed: u8,
    generation: u64,
}

/// One camera's movement. Its lock orders that camera's start and stop calls, and it is
/// held across the cloud call for that reason. Other cameras never wait on it.
type Slot = Arc<Mutex<Option<Active>>>;

struct Inner {
    sink: Arc<dyn PtzSink>,
    slots: StdMutex<HashMap<String, Slot>>,
    next_generation: AtomicU64,
    /// Set by [`PtzController::stop_all`]; no move starts afterwards.
    closed: AtomicBool,
    /// `(serial, moving)` for every start/stop transition; only set in fake mode.
    observer: Option<mpsc::UnboundedSender<(String, bool)>>,
}

impl Inner {
    fn slot(&self, serial: &str) -> Slot {
        let mut slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        slots.entry(serial.to_string()).or_default().clone()
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn observe(&self, serial: &str, moving: bool) {
        if let Some(tx) = &self.observer {
            let _ = tx.send((serial.to_string(), moving));
        }
    }

    async fn send(
        &self,
        serial: &str,
        dir: PtzDirection,
        action: PtzAction,
        speed: u8,
    ) -> Result<(), ApiError> {
        let result = self.sink.send(serial, dir, action, speed).await;
        if result.is_ok() {
            self.observe(serial, action == PtzAction::Start);
        }
        result
    }

    /// Stops a movement, trying once more when the first answer is unclear. Failure is
    /// logged, not returned: there is nothing more to do.
    async fn stop_quietly(&self, serial: &str, a: Active) {
        let mut retried = false;
        loop {
            match self.send(serial, a.dir, PtzAction::Stop, a.speed).await {
                Ok(()) => return,
                Err(e) if !retried && outcome_unknown(&e) => retried = true,
                Err(e) => {
                    log("warn", "ptz stop failed", json!({"error": e.to_string()}));
                    return;
                }
            }
        }
    }
}

/// Starts, re-arms and stops cloud PTZ movements. Cheap to clone.
#[derive(Clone)]
pub struct PtzController {
    inner: Arc<Inner>,
}

impl PtzController {
    /// A controller sending through `sink`. `observer` receives `(serial, moving)` on
    /// every start/stop transition (used by fake mode for `$/fake.ptzState`).
    pub fn new(
        sink: Arc<dyn PtzSink>,
        observer: Option<mpsc::UnboundedSender<(String, bool)>>,
    ) -> Self {
        PtzController {
            inner: Arc::new(Inner {
                sink,
                slots: StdMutex::new(HashMap::new()),
                next_generation: AtomicU64::new(1),
                closed: AtomicBool::new(false),
                observer,
            }),
        }
    }

    /// Moves the camera, or keeps it moving. Stops on its own after `timeout` unless
    /// called again. When the start fails but may still have reached the cloud
    /// (timeout, transport or parse error), the timer is armed anyway so a stop follows.
    pub async fn move_camera(
        &self,
        serial: &str,
        dir: PtzDirection,
        speed: u8,
        timeout: Duration,
    ) -> Result<(), ApiError> {
        if self.inner.is_closed() {
            return Err(shutting_down());
        }
        let generation = self.inner.next_generation.fetch_add(1, Ordering::Relaxed);
        let active = Active {
            dir,
            speed,
            generation,
        };
        let slot = self.inner.slot(serial);
        let mut state = slot.lock().await;
        let mut result = Ok(());
        match *state {
            Some(a) if a.dir == dir && a.speed == speed => {}
            previous => {
                if let Some(old) = previous {
                    *state = None;
                    self.inner.stop_quietly(serial, old).await;
                }
                // `stop_all` may have run while this call waited for the slot.
                if self.inner.is_closed() {
                    return Err(shutting_down());
                }
                if let Err(e) = self.inner.send(serial, dir, PtzAction::Start, speed).await {
                    if !outcome_unknown(&e) {
                        return Err(e);
                    }
                    result = Err(e);
                }
            }
        }
        *state = Some(active);
        drop(state);
        self.arm(serial, slot, generation, timeout);
        result
    }

    /// Stops the camera after `timeout` unless a newer move replaced this one.
    fn arm(&self, serial: &str, slot: Slot, generation: u64, timeout: Duration) {
        let inner = self.inner.clone();
        let serial = serial.to_string();
        tokio::spawn(async move {
            tokio::time::sleep(timeout).await;
            let mut state = slot.lock().await;
            if let Some(a) = *state
                && a.generation == generation
            {
                *state = None;
                log("info", "ptz timeout stop", json!({}));
                inner.stop_quietly(&serial, a).await;
            }
        });
    }

    /// Stops one camera. Does nothing on the cloud when it is not moving, but still
    /// reports "not moving" to the observer.
    pub async fn stop(&self, serial: &str) {
        let slot = self.inner.slot(serial);
        let mut state = slot.lock().await;
        match state.take() {
            Some(a) => self.inner.stop_quietly(serial, a).await,
            None => self.inner.observe(serial, false),
        }
    }

    /// Stops every moving camera, all at once, waiting at most [`STOP_ALL_DEADLINE`].
    /// Used on `shutdown` and stdin EOF: afterwards the controller refuses new moves.
    /// A camera whose start is still in flight is stopped as soon as that start
    /// returns, because its slot lock is first-in, first-out.
    pub async fn stop_all(&self) {
        self.inner.closed.store(true, Ordering::SeqCst);
        let slots: Vec<(String, Slot)> = {
            let slots = self.inner.slots.lock().unwrap_or_else(|p| p.into_inner());
            slots
                .iter()
                .map(|(s, slot)| (s.clone(), slot.clone()))
                .collect()
        };
        let mut stops = JoinSet::new();
        for (serial, slot) in slots {
            let inner = self.inner.clone();
            stops.spawn(async move {
                let mut state = slot.lock().await;
                if let Some(a) = state.take() {
                    inner.stop_quietly(&serial, a).await;
                }
            });
        }
        let all = async { while stops.join_next().await.is_some() {} };
        if tokio::time::timeout(STOP_ALL_DEADLINE, all).await.is_err() {
            log("warn", "ptz stop_all hit its deadline", json!({}));
            // Keep the late stops going for as long as the process lives.
            stops.detach_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Recorder {
        calls: StdMutex<Vec<(String, PtzDirection, PtzAction, u8)>>,
    }

    impl Recorder {
        fn calls(&self) -> Vec<(PtzDirection, PtzAction, u8)> {
            self.calls
                .lock()
                .unwrap()
                .iter()
                .map(|(_, d, a, s)| (*d, *a, *s))
                .collect()
        }
    }

    impl PtzSink for Recorder {
        fn send<'a>(
            &'a self,
            serial: &'a str,
            dir: PtzDirection,
            action: PtzAction,
            speed: u8,
        ) -> BoxFut<'a, Result<(), ApiError>> {
            Box::pin(async move {
                self.calls
                    .lock()
                    .unwrap()
                    .push((serial.to_string(), dir, action, speed));
                Ok(())
            })
        }
    }

    fn controller() -> (PtzController, Arc<Recorder>) {
        let rec = Arc::new(Recorder::default());
        (PtzController::new(rec.clone(), None), rec)
    }

    #[test]
    fn dominant_axis_picks_the_direction() {
        assert_eq!(plan(1.0, 0.0), Some((PtzDirection::Right, 10)));
        assert_eq!(plan(-1.0, 0.0), Some((PtzDirection::Left, 10)));
        assert_eq!(plan(0.0, 1.0), Some((PtzDirection::Up, 10)));
        assert_eq!(plan(0.0, -1.0), Some((PtzDirection::Down, 10)));
        // A tie goes to pan.
        assert_eq!(plan(0.5, 0.5), Some((PtzDirection::Right, 6)));
        assert_eq!(plan(0.2, -0.9), Some((PtzDirection::Down, 9)));
    }

    #[test]
    fn zero_velocity_is_stop_and_zoom_is_ignored() {
        assert_eq!(plan(0.0, 0.0), None);
        assert_eq!(plan(f64::NAN, f64::INFINITY), None);
    }

    #[test]
    fn speed_mapping() {
        assert_eq!(speed_for(0.01), 1);
        assert_eq!(speed_for(0.5), 6);
        assert_eq!(speed_for(1.0), 10);
        assert_eq!(speed_for(-1.0), 10);
        assert_eq!(speed_for(5.0), 10);
        assert_eq!(speed_for(0.0), 1);
    }

    #[test]
    fn timeout_is_clamped() {
        assert_eq!(clamp_timeout(0), Duration::from_millis(100));
        assert_eq!(clamp_timeout(1000), Duration::from_millis(1000));
        assert_eq!(clamp_timeout(999_999), Duration::from_millis(10_000));
    }

    #[tokio::test(start_paused = true)]
    async fn timer_stops_the_camera() {
        let (c, rec) = controller();
        c.move_camera("S1", PtzDirection::Right, 4, Duration::from_millis(300))
            .await
            .unwrap();
        assert_eq!(
            rec.calls(),
            vec![(PtzDirection::Right, PtzAction::Start, 4)]
        );
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(
            rec.calls(),
            vec![
                (PtzDirection::Right, PtzAction::Start, 4),
                (PtzDirection::Right, PtzAction::Stop, 4)
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn same_move_only_rearms_the_timer() {
        let (c, rec) = controller();
        for _ in 0..3 {
            c.move_camera("S1", PtzDirection::Left, 2, Duration::from_millis(300))
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        // 600 ms in, three moves, still only one START and no STOP: each move re-armed.
        assert_eq!(rec.calls(), vec![(PtzDirection::Left, PtzAction::Start, 2)]);
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(rec.calls().len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn new_direction_stops_the_old_one_first() {
        let (c, rec) = controller();
        c.move_camera("S1", PtzDirection::Left, 4, Duration::from_secs(5))
            .await
            .unwrap();
        c.move_camera("S1", PtzDirection::Up, 4, Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(
            rec.calls(),
            vec![
                (PtzDirection::Left, PtzAction::Start, 4),
                (PtzDirection::Left, PtzAction::Stop, 4),
                (PtzDirection::Up, PtzAction::Start, 4)
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn stop_all_stops_every_camera_once() {
        let (c, rec) = controller();
        c.move_camera("S1", PtzDirection::Left, 4, Duration::from_secs(5))
            .await
            .unwrap();
        c.move_camera("S2", PtzDirection::Down, 1, Duration::from_secs(5))
            .await
            .unwrap();
        c.stop_all().await;
        let stops = rec
            .calls()
            .iter()
            .filter(|(_, a, _)| *a == PtzAction::Stop)
            .count();
        assert_eq!(stops, 2);
        // The timers that were still pending find nothing to stop.
        tokio::time::sleep(Duration::from_secs(6)).await;
        assert_eq!(rec.calls().len(), 4);
    }

    #[tokio::test(start_paused = true)]
    async fn stop_when_idle_makes_no_cloud_call_but_reports_not_moving() {
        let rec = Arc::new(Recorder::default());
        let (tx, mut rx) = mpsc::unbounded_channel();
        let c = PtzController::new(rec.clone(), Some(tx));
        c.stop("S1").await;
        assert!(rec.calls().is_empty());
        assert_eq!(rx.recv().await, Some(("S1".to_string(), false)));
    }

    #[tokio::test(start_paused = true)]
    async fn observer_sees_start_and_stop() {
        let rec = Arc::new(Recorder::default());
        let (tx, mut rx) = mpsc::unbounded_channel();
        let c = PtzController::new(rec, Some(tx));
        c.move_camera("S1", PtzDirection::Right, 3, Duration::from_millis(100))
            .await
            .unwrap();
        assert_eq!(rx.recv().await, Some(("S1".to_string(), true)));
        assert_eq!(rx.recv().await, Some(("S1".to_string(), false)));
    }

    /// A sink with scripted answers: `results` is consumed per call (missing = `Ok`),
    /// and a start for `hang` never returns.
    #[derive(Default)]
    struct Scripted {
        calls: StdMutex<Vec<(String, PtzAction)>>,
        results: StdMutex<std::collections::VecDeque<Result<(), ApiError>>>,
        hang: Option<String>,
    }

    impl Scripted {
        fn calls(&self) -> Vec<(String, PtzAction)> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl PtzSink for Scripted {
        fn send<'a>(
            &'a self,
            serial: &'a str,
            _dir: PtzDirection,
            action: PtzAction,
            _speed: u8,
        ) -> BoxFut<'a, Result<(), ApiError>> {
            Box::pin(async move {
                self.calls
                    .lock()
                    .unwrap()
                    .push((serial.to_string(), action));
                if action == PtzAction::Start && self.hang.as_deref() == Some(serial) {
                    std::future::pending::<()>().await;
                }
                self.results.lock().unwrap().pop_front().unwrap_or(Ok(()))
            })
        }
    }

    #[tokio::test(start_paused = true)]
    async fn stop_all_is_not_blocked_by_a_hung_camera() {
        let sink = Arc::new(Scripted {
            hang: Some("HUNG".to_string()),
            ..Scripted::default()
        });
        let c = PtzController::new(sink.clone(), None);
        c.move_camera("S1", PtzDirection::Left, 4, Duration::from_secs(5))
            .await
            .unwrap();
        let hung = c.clone();
        tokio::spawn(async move {
            let _ = hung
                .move_camera("HUNG", PtzDirection::Up, 4, Duration::from_secs(5))
                .await;
        });
        tokio::task::yield_now().await;
        let started = tokio::time::Instant::now();
        c.stop_all().await;
        assert!(started.elapsed() <= STOP_ALL_DEADLINE);
        assert!(sink.calls().contains(&("S1".to_string(), PtzAction::Stop)));
    }

    #[tokio::test(start_paused = true)]
    async fn unclear_start_failure_still_arms_the_timer() {
        let sink = Arc::new(Scripted::default());
        sink.results
            .lock()
            .unwrap()
            .push_back(Err(ApiError::Timeout));
        let c = PtzController::new(sink.clone(), None);
        let r = c
            .move_camera("S1", PtzDirection::Right, 4, Duration::from_millis(300))
            .await;
        assert!(matches!(r, Err(ApiError::Timeout)));
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(
            sink.calls(),
            vec![
                ("S1".to_string(), PtzAction::Start),
                ("S1".to_string(), PtzAction::Stop)
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn refused_start_arms_no_timer() {
        let sink = Arc::new(Scripted::default());
        sink.results
            .lock()
            .unwrap()
            .push_back(Err(ApiError::DeviceOffline));
        let c = PtzController::new(sink.clone(), None);
        let r = c
            .move_camera("S1", PtzDirection::Right, 4, Duration::from_millis(300))
            .await;
        assert!(matches!(r, Err(ApiError::DeviceOffline)));
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(sink.calls(), vec![("S1".to_string(), PtzAction::Start)]);
    }

    #[tokio::test(start_paused = true)]
    async fn unclear_stop_is_retried_once() {
        let sink = Arc::new(Scripted::default());
        {
            let mut r = sink.results.lock().unwrap();
            r.push_back(Ok(()));
            r.push_back(Err(ApiError::Timeout));
        }
        let c = PtzController::new(sink.clone(), None);
        c.move_camera("S1", PtzDirection::Right, 4, Duration::from_secs(5))
            .await
            .unwrap();
        c.stop("S1").await;
        let stops = sink
            .calls()
            .iter()
            .filter(|(_, a)| *a == PtzAction::Stop)
            .count();
        assert_eq!(stops, 2);
    }

    #[tokio::test(start_paused = true)]
    async fn no_move_starts_after_stop_all() {
        let (c, rec) = controller();
        c.stop_all().await;
        let r = c
            .move_camera("S1", PtzDirection::Right, 4, Duration::from_secs(5))
            .await;
        assert!(r.is_err());
        assert!(rec.calls().is_empty());
    }
}
