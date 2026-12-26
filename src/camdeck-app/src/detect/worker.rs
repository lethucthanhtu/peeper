//! The detection worker: one background thread fed through a one-slot queue that drops frames.
//!
//! The UI thread offers every decoded frame it uploads. [`Gate`] keeps only a few: at most
//! `max_cameras` cameras, at most `fps` frames per camera and at most `budget_fps` frames across
//! all cameras. A kept frame is moved (not copied) into the queue with `try_send`; when the
//! worker is still busy the frame is dropped and counted, so decoding and painting never wait.
//! The worker runs motion detection or the object model and leaves [`Outcome`]s for the UI to
//! collect with [`Detector::take`].

#![allow(unsafe_code)] // SetThreadPriority on the worker thread; see `lower_priority`.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{
    Receiver, RecvTimeoutError, SyncSender, TrySendError, channel, sync_channel,
};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use camdeck_config::model::{DetectDevice, DetectMode, DetectionConfig};
use camdeck_core::area::DetectionArea;
use camdeck_core::frame::DecodedFrame;
use camdeck_core::ids::DeviceId;
use camdeck_core::sync::lock;

use super::backend::{self, Backend};
use super::model::{self, INPUT, Infer, TractModel};
use super::motion::MotionDetector;
use super::sentinel;
use super::winml::WinMlModel;
use super::{Bgra, Detection, preprocess, yolox};
mod outcome;
mod pending;
mod story_gate;
pub use outcome::Outcome;

/// Seconds after which a camera that stopped sending frames frees its analysis slot.
pub const EVICT_AFTER: f64 = 3.0;
/// Seconds between motion samples after which the previous picture is too old to compare.
pub const MOTION_STALE: f64 = 2.0;

/// How much the worker may analyse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub max_cameras: usize,
    pub fps: f64,
    pub budget_fps: f64,
}

impl From<&DetectionConfig> for Limits {
    fn from(c: &DetectionConfig) -> Self {
        let (cams, fps, budget) = (
            DetectionConfig::MAX_CAMERAS,
            DetectionConfig::FPS,
            DetectionConfig::BUDGET_FPS,
        );
        Limits {
            max_cameras: usize::from(c.max_cameras.clamp(*cams.start(), *cams.end())),
            fps: f64::from(c.fps.clamp(*fps.start(), *fps.end())),
            budget_fps: f64::from(c.budget_fps.clamp(*budget.start(), *budget.end())),
        }
    }
}

impl Limits {
    /// Seconds between two analysed frames of one camera when `cameras_on` cameras share the
    /// budget: the slower of the per-camera rate and an equal share of the total. The boxes of
    /// [`super::track::Tracks`] are timed from this.
    pub fn sample_interval(&self, cameras_on: usize) -> f64 {
        let share = self.budget_fps / cameras_on.clamp(1, self.max_cameras.max(1)) as f64;
        1.0 / self.fps.min(share)
    }
}

/// Decides which offered frames are analysed. Pure; time is seconds on any monotonic clock.
#[derive(Debug, Default)]
pub struct Gate {
    /// Cameras holding an analysis slot, with the time they last offered a frame.
    admitted: Vec<(DeviceId, f64)>,
    /// Time of the last analysed frame per camera.
    last: HashMap<DeviceId, f64>,
    /// Cameras turned away because every slot was taken, with the time of the last refusal.
    limited: HashMap<DeviceId, f64>,
    tokens: f64,
    refilled: Option<f64>,
}

impl Gate {
    /// Whether to analyse a frame of `id` offered at `now`. A `true` answer spends the budget.
    pub fn admit(&mut self, id: &DeviceId, now: f64, lim: &Limits) -> bool {
        self.admitted.retain(|(_, seen)| now - seen < EVICT_AFTER);
        self.limited.retain(|_, seen| now - *seen < EVICT_AFTER);
        self.admitted.truncate(lim.max_cameras.max(1));
        if let Some(slot) = self.admitted.iter_mut().find(|(a, _)| a == id) {
            slot.1 = now;
        } else if self.admitted.len() < lim.max_cameras.max(1) {
            self.admitted.push((id.clone(), now));
        } else {
            self.limited.insert(id.clone(), now);
            return false;
        }
        self.limited.remove(id);
        if let Some(&l) = self.last.get(id)
            && now - l < 1.0 / lim.fps.max(0.01) - 1e-6
        {
            return false;
        }
        let budget = lim.budget_fps.max(0.01);
        self.tokens = match self.refilled {
            None => budget,
            Some(t) => (self.tokens + (now - t).max(0.0) * budget).min(budget),
        };
        self.refilled = Some(now);
        if self.tokens < 1.0 {
            return false;
        }
        self.tokens -= 1.0;
        self.last.insert(id.clone(), now);
        true
    }

    /// Gives back an admitted frame the worker could not take, so the camera tries again with
    /// its next frame instead of waiting a whole interval. Without this, cameras offered in a
    /// fixed order would keep losing the queue to the ones offered first. `prev` is
    /// [`Gate::last_sample`] from before the [`Gate::admit`] call.
    pub fn refund(&mut self, id: &DeviceId, prev: Option<f64>) {
        match prev {
            Some(t) => self.last.insert(id.clone(), t),
            None => self.last.remove(id),
        };
        self.tokens += 1.0;
    }

    /// Time of the last frame of `id` admitted for analysis.
    pub fn last_sample(&self, id: &DeviceId) -> Option<f64> {
        self.last.get(id).copied()
    }

    /// Cameras currently holding a slot.
    pub fn admitted(&self) -> impl Iterator<Item = &DeviceId> {
        self.admitted.iter().map(|(id, _)| id)
    }

    /// Whether `id` was recently turned away because `max_cameras` slots were all taken.
    pub fn is_limited(&self, id: &DeviceId, now: f64) -> bool {
        self.limited.get(id).is_some_and(|t| now - t < EVICT_AFTER)
    }
}

/// Why the object model is not running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// No model file next to the exe.
    Missing,
    /// The file exists but could not be loaded or crashed.
    Failed(String),
}

/// State of the object model, for the settings page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ModelState {
    /// Not needed yet; loads on the first camera in object mode.
    #[default]
    Idle,
    Ready,
    Unavailable(LoadError),
}

/// Builds the model on the worker thread.
pub type Loader = Box<dyn FnOnce() -> Result<Box<dyn Infer>, LoadError> + Send>;

/// Loads the shipped YOLOX model on the device the user chose (ADR-0030). The CPU model is always
/// loaded: it is the answer for `Cpu` and the fallback for a GPU that fails later.
///
/// `marker` is the crash marker file (see [`sentinel`]): it exists while the GPU model loads, and
/// one left over from the last run keeps the GPU off until the user changes the setting.
pub fn file_loader(device: DetectDevice, marker: Option<PathBuf>) -> Loader {
    Box::new(move || {
        let path = model::find().ok_or(LoadError::Missing)?;
        let t = Instant::now();
        let cpu = TractModel::load(&path).map_err(|e| LoadError::Failed(format!("{e:#}")))?;
        let used = device_after_crash_marker(device, marker.as_deref());
        // Armed for the Windows ML load and the self-check; dropped, and the file removed, when
        // `choose` returns whatever the outcome.
        let _armed = (used != DetectDevice::Cpu)
            .then(|| marker.as_deref().map(sentinel::Guard::arm))
            .flatten();
        let engine = backend::choose(used, Box::new(cpu), || {
            let model = WinMlModel::load(&path, used == DetectDevice::Auto)?;
            Ok(Box::new(model) as Box<dyn Infer>)
        });
        tracing::info!(
            ms = t.elapsed().as_millis() as u64,
            backend = ?engine.backend(),
            "detection model loaded"
        );
        Ok(Box::new(engine) as Box<dyn Infer>)
    })
}

/// The device to load for: `device`, unless the last run died while loading the GPU model, in
/// which case the CPU. Only a change of the setting clears the marker, never a start.
fn device_after_crash_marker(device: DetectDevice, marker: Option<&Path>) -> DetectDevice {
    if device != DetectDevice::Cpu && marker.is_some_and(sentinel::tripped) {
        tracing::warn!("the last run ended while loading the GPU model; using the CPU");
        return DetectDevice::Cpu;
    }
    device
}

/// Counters for the status line and the CPU measurement.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub analysed: u64,
    pub dropped: u64,
    /// Mean analysis time per frame in milliseconds.
    pub mean_ms: f64,
}

struct Job {
    id: DeviceId,
    frame: DecodedFrame,
    mode: DetectMode,
    sensitivity: f32,
    at: f64,
    scope: Scope,
    story_generation: u64,
    story_enabled: bool,
}

/// Where in the picture a frame is analysed, and whether its camera just moved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scope {
    /// Only these cells count (the active preset's area); `None` is the whole picture.
    pub area: Option<Arc<DetectionArea>>,
    /// The camera moved since the last analysed frame: motion starts from a new reference.
    pub fresh: bool,
}

#[derive(Default)]
struct Shared {
    out: Mutex<Vec<Outcome>>,
    story: story_gate::StoryGate,
    model: Mutex<ModelState>,
    backend: Mutex<Backend>,
    analysed: AtomicU64,
    busy_us: AtomicU64,
    /// Set when the detector is dropped: the worker discards queued frames, drops a model that
    /// finished loading and publishes nothing more.
    stop: AtomicBool,
}

/// Owns the worker thread. Dropping it stops the thread without waiting for it (ADR-0030): the
/// UI thread must never sit through a frame in flight or a model load. [`Detector::shutdown`] is
/// the bounded wait used when the app exits.
pub struct Detector {
    tx: Option<SyncSender<Job>>,
    thread: Option<JoinHandle<()>>,
    /// Disconnects when the worker thread ends, so `shutdown` can wait with a timeout.
    ended: Receiver<()>,
    shared: Arc<Shared>,
    gate: Gate,
    dropped: u64,
}

impl Detector {
    /// Starts the worker. `loader` runs on the worker the first time a camera needs objects.
    pub fn spawn(loader: Loader) -> std::io::Result<Self> {
        // One queued frame; a second offer while it waits is dropped.
        let (tx, rx) = sync_channel::<Job>(1);
        let shared = Arc::new(Shared::default());
        let s = Arc::clone(&shared);
        let (ended_tx, ended) = channel::<()>();
        let thread = std::thread::Builder::new()
            .name("peeper-detect".into())
            .spawn(move || {
                run(&rx, loader, &s);
                drop(ended_tx);
            })?;
        Ok(Detector {
            tx: Some(tx),
            thread: Some(thread),
            ended,
            shared,
            gate: Gate::default(),
            dropped: 0,
        })
    }

    /// Offers a decoded frame. Returns whether it was queued; otherwise it is dropped at once
    /// and its buffer goes back to the decoder's pool.
    pub fn offer(
        &mut self,
        id: &DeviceId,
        frame: DecodedFrame,
        mode: DetectMode,
        sensitivity: f32,
        lim: &Limits,
        now: f64,
    ) -> bool {
        self.offer_in(id, frame, mode, sensitivity, lim, now, Scope::default())
    }

    /// [`Self::offer`] limited to `scope`.
    #[allow(clippy::too_many_arguments)]
    pub fn offer_in(
        &mut self,
        id: &DeviceId,
        frame: DecodedFrame,
        mode: DetectMode,
        sensitivity: f32,
        lim: &Limits,
        now: f64,
        scope: Scope,
    ) -> bool {
        let prev = self.gate.last_sample(id);
        if mode == DetectMode::Off || !self.gate.admit(id, now, lim) {
            return false;
        }
        let Some(tx) = &self.tx else { return false };
        let (story_generation, story_enabled) = self.shared.story.stamp();
        let job = Job {
            id: id.clone(),
            frame,
            mode,
            sensitivity,
            at: now,
            scope,
            story_generation,
            story_enabled,
        };
        match tx.try_send(job) {
            Ok(()) => true,
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {
                self.gate.refund(id, prev);
                self.dropped += 1;
                false
            }
        }
    }

    /// Whether camera `id` was recently refused an analysis slot by the `max_cameras` limit.
    pub fn is_limited(&self, id: &DeviceId, now: f64) -> bool {
        self.gate.is_limited(id, now)
    }

    /// Results finished since the last call, oldest first.
    pub fn take(&self) -> Vec<Outcome> {
        std::mem::take(&mut *lock(&self.shared.out))
    }

    /// Installs a UI-independent wake-up and closes the race with a result already queued.
    pub fn model_state(&self) -> ModelState {
        lock(&self.shared.model).clone()
    }

    /// What the loaded model runs on. It can change from GPU to CPU while detecting.
    pub fn backend(&self) -> Backend {
        *lock(&self.shared.backend)
    }

    pub fn stats(&self) -> Stats {
        let analysed = self.shared.analysed.load(Ordering::Relaxed);
        let busy = self.shared.busy_us.load(Ordering::Relaxed) as f64 / 1000.0;
        Stats {
            analysed,
            dropped: self.dropped,
            mean_ms: if analysed == 0 {
                0.0
            } else {
                busy / analysed as f64
            },
        }
    }
}

impl Detector {
    /// Tells the worker to stop and closes the queue, without waiting.
    fn signal_stop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        self.tx = None;
    }

    /// Stops the worker and waits up to `wait` for it to end; returns whether it did. A worker
    /// that is still inside a model load or a frame is left to finish on its own, and the process
    /// may exit under it. Meant for the app exit, never for a UI frame.
    pub fn shutdown(mut self, wait: Duration) -> bool {
        self.signal_stop();
        let ended = matches!(
            self.ended.recv_timeout(wait),
            Err(RecvTimeoutError::Disconnected)
        );
        if ended
            && let Some(t) = self.thread.take()
            && t.join().is_err()
        {
            tracing::warn!("detection worker panicked");
        }
        ended
    }
}

impl Drop for Detector {
    /// Never joins: the worker ends on its own after the frame or model load in hand, and its
    /// results go nowhere because every detector owns its own [`Shared`] state.
    fn drop(&mut self) {
        self.signal_stop();
    }
}

/// Outcomes kept when the UI does not collect them (e.g. minimized), per camera.
const MAX_PENDING: usize = 64;

fn run(rx: &Receiver<Job>, loader: Loader, shared: &Shared) {
    lower_priority();
    let mut loader = Some(loader);
    let mut model: Option<Box<dyn Infer>> = None;
    let mut motion: HashMap<DeviceId, (MotionDetector, f64)> = HashMap::new();
    let mut input = Vec::new();
    while let Ok(job) = rx.recv() {
        // Dropped detector: leave the queued frame (and any behind it) unanalysed.
        if shared.stop.load(Ordering::Acquire) {
            break;
        }
        let start = Instant::now();
        let frame = Bgra {
            width: job.frame.width as usize,
            height: job.frame.height as usize,
            stride: job.frame.stride as usize,
            data: &job.frame.data,
        };
        let mut story = crate::story::Feed::default();
        let (detections, scene_jump) = match job.mode {
            DetectMode::Off => (Vec::new(), false),
            DetectMode::Motion => {
                let (m, last) = motion.entry(job.id.clone()).or_default();
                if job.scope.fresh || job.at - *last > MOTION_STALE {
                    m.reset();
                }
                *last = job.at;
                m.detect_in_with_scene_jump(&frame, job.sensitivity, job.scope.area.as_deref())
            }
            DetectMode::Objects => {
                if model.is_none()
                    && let Some(load) = loader.take()
                {
                    let (m, state) = match load() {
                        Ok(m) => (Some(m), ModelState::Ready),
                        Err(e) => {
                            tracing::warn!(error = ?e, "detection model unavailable");
                            (None, ModelState::Unavailable(e))
                        }
                    };
                    if shared.stop.load(Ordering::Acquire) {
                        // Stopped during the load: discard the model instead of publishing it.
                        break;
                    }
                    if let Some(m) = &m {
                        *lock(&shared.backend) = m.backend();
                    }
                    model = m;
                    *lock(&shared.model) = state;
                }
                match model.as_mut() {
                    Some(m) => match objects(m.as_mut(), &frame, &mut input) {
                        Ok(mut d) => {
                            // The model may have dropped from the GPU to the CPU on this frame.
                            *lock(&shared.backend) = m.backend();
                            if job.story_enabled {
                                story = crate::story::tap::feed(&frame, &d);
                            }
                            if let Some(area) = &job.scope.area {
                                d.retain(|det| det.rect.in_area(area));
                            }
                            (d, false)
                        }
                        Err(e) => {
                            tracing::warn!(error = %e, "detection failed; model disabled");
                            *lock(&shared.model) = ModelState::Unavailable(LoadError::Failed(e));
                            model = None;
                            (Vec::new(), false)
                        }
                    },
                    None => (Vec::new(), false),
                }
            }
        };
        if shared.stop.load(Ordering::Acquire) {
            break;
        }
        let preview = (!detections.is_empty())
            .then(|| {
                crate::notify_toast::bgra_preview(
                    &job.frame.data,
                    job.frame.width,
                    job.frame.height,
                    job.frame.stride as usize,
                )
            })
            .flatten()
            .map(|p| crate::notify_toast::Preview(Arc::new(p)));
        let Job {
            id,
            mode,
            story_generation,
            ..
        } = job;
        let mut out = lock(&shared.out);
        let story_enabled = shared.story.accepts(story_generation);
        let story_ready = story_enabled && (story.image_px.is_some() || !story.seen.is_empty());
        if out.len() >= MAX_PENDING {
            out.remove(0);
        }
        out.push(Outcome {
            id,
            at: Instant::now(),
            mode,
            detections,
            preview,
            scene_jump,
            story: story_enabled.then_some(story),
        });
        drop(out);
        if story_ready {
            shared.story.notify();
        }
        shared.analysed.fetch_add(1, Ordering::Relaxed);
        shared
            .busy_us
            .fetch_add(start.elapsed().as_micros() as u64, Ordering::Relaxed);
    }
}

/// Letterbox, run, decode. A panic inside the model is turned into an error.
fn objects(
    m: &mut dyn Infer,
    frame: &Bgra<'_>,
    input: &mut Vec<f32>,
) -> Result<Vec<Detection>, String> {
    let Some(lb) = preprocess::letterbox(frame, INPUT, input) else {
        return Ok(Vec::new());
    };
    let out = catch_unwind(AssertUnwindSafe(|| m.run(input)))
        .map_err(|_| "the model panicked".to_owned())?
        .map_err(|e| format!("{e:#}"))?;
    Ok(yolox::postprocess(&out, INPUT, &lb))
}

/// Runs the worker below normal priority so decoding and painting win any CPU contention.
///
/// Unit tests keep normal priority: when the test runner fills every core, Windows only boosts
/// a starved below-normal thread after about four seconds, which made the worker tests time out.
fn lower_priority() {
    if cfg!(test) {
        return;
    }
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };
    // SAFETY: GetCurrentThread returns a pseudo-handle that is always valid for the calling
    // thread; SetThreadPriority only changes that thread's scheduling priority.
    if let Err(e) = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) } {
        tracing::debug!(error = %e, "could not lower the detection thread priority");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use camdeck_config::model::DetectSpeed;
    use camdeck_core::frame::BufPool;

    use super::*;
    use crate::detect::{Class, testutil};

    fn lim(max_cameras: usize, fps: f64, budget_fps: f64) -> Limits {
        Limits {
            max_cameras,
            fps,
            budget_fps,
        }
    }

    #[test]
    fn limits_come_from_the_config_clamped() {
        let mut c = DetectionConfig::default();
        assert_eq!(Limits::from(&c), lim(4, 5.0, 15.0));
        c.max_cameras = 0;
        c.fps = 60.0;
        c.budget_fps = 0.0;
        assert_eq!(Limits::from(&c), lim(1, 15.0, 1.0));
    }

    #[test]
    fn limits_allow_the_realtime_preset_and_clamp_above_it() {
        let mut c = DetectionConfig::default();
        c.set_speed(DetectSpeed::Realtime);
        assert_eq!(Limits::from(&c), lim(4, 10.0, 30.0));
        c.fps = 15.0;
        c.budget_fps = 40.0;
        assert_eq!(Limits::from(&c), lim(4, 15.0, 40.0));
        c.fps = 16.0;
        c.budget_fps = 41.0;
        assert_eq!(Limits::from(&c), lim(4, 15.0, 40.0));
        c.fps = 0.5;
        c.budget_fps = 0.5;
        assert_eq!(Limits::from(&c), lim(4, 1.0, 1.0));
    }

    #[test]
    fn the_sample_interval_follows_the_slower_of_fps_and_the_budget_share() {
        let l = lim(8, 10.0, 30.0);
        // One to three cameras get their full 10 fps; four share 30 fps.
        assert!((l.sample_interval(1) - 0.1).abs() < 1e-9);
        assert!((l.sample_interval(3) - 0.1).abs() < 1e-9);
        assert!((l.sample_interval(6) - 0.2).abs() < 1e-9);
        // No camera on counts as one; more than max_cameras are not analysed.
        assert!((l.sample_interval(0) - 0.1).abs() < 1e-9);
        assert!((lim(2, 10.0, 8.0).sample_interval(9) - 0.25).abs() < 1e-9);
    }

    #[test]
    fn gate_samples_each_camera_at_its_fps() {
        let mut g = Gate::default();
        let a = DeviceId::new("a");
        let l = lim(4, 2.0, 100.0);
        // Frames every 0.1 s at 2 fps: one in five passes.
        let passed = (0..20)
            .filter(|i| g.admit(&a, f64::from(*i) * 0.1, &l))
            .count();
        assert_eq!(passed, 4);
    }

    #[test]
    fn gate_admits_at_most_max_cameras_and_frees_idle_slots() {
        let mut g = Gate::default();
        let l = lim(2, 5.0, 100.0);
        let (a, b, c) = (DeviceId::new("a"), DeviceId::new("b"), DeviceId::new("c"));
        assert!(g.admit(&a, 0.0, &l));
        assert!(g.admit(&b, 0.0, &l));
        assert!(!g.admit(&c, 0.0, &l));
        assert!(!g.admit(&c, 1.0, &l));
        // a keeps offering, b stops; after EVICT_AFTER c takes b's slot.
        assert!(g.admit(&a, 2.0, &l));
        assert!(g.admit(&c, 3.5, &l));
        assert_eq!(g.admitted().cloned().collect::<Vec<_>>(), vec![a, c]);
    }

    /// Nine cameras on a limit of four: five of them get nothing, and the tile can say so.
    #[test]
    fn a_camera_turned_away_by_the_limit_is_reported_until_it_gets_a_slot() {
        let mut g = Gate::default();
        let l = lim(2, 5.0, 100.0);
        let (a, b, c) = (DeviceId::new("a"), DeviceId::new("b"), DeviceId::new("c"));
        assert!(g.admit(&a, 0.0, &l));
        assert!(g.admit(&b, 0.0, &l));
        assert!(!g.is_limited(&c, 0.0), "not offered yet");
        assert!(!g.admit(&c, 0.1, &l));
        assert!(g.is_limited(&c, 0.1));
        assert!(!g.is_limited(&a, 0.1), "a holds a slot");
        // Slow cameras and the budget are not the limit.
        assert!(!g.admit(&a, 0.11, &l));
        assert!(!g.is_limited(&a, 0.11));
        // The note ages out once the camera stops offering frames (hidden, removed).
        assert!(!g.is_limited(&c, 0.1 + EVICT_AFTER + 0.1));
        // A raised limit admits it and clears the note.
        assert!(g.admit(&c, 1.0, &lim(3, 5.0, 100.0)));
        assert!(!g.is_limited(&c, 1.0));
    }

    #[test]
    fn gate_shares_a_global_frame_budget() {
        let mut g = Gate::default();
        // Four cameras at 5 fps but only 4 frames per second overall.
        let l = lim(4, 5.0, 4.0);
        let ids: Vec<DeviceId> = (0..4).map(|i| DeviceId::new(format!("c{i}"))).collect();
        let mut passed = 0;
        for step in 0..100 {
            let now = f64::from(step) * 0.05;
            for id in &ids {
                if g.admit(id, now, &l) {
                    passed += 1;
                }
            }
        }
        // Five seconds at 4 fps plus the initial burst of 4.
        assert!((20..=25).contains(&passed), "{passed}");
    }

    #[test]
    fn a_refunded_frame_lets_the_camera_try_again_at_once() {
        let mut g = Gate::default();
        let a = DeviceId::new("a");
        let l = lim(4, 2.0, 2.0);
        assert!(g.admit(&a, 0.0, &l));
        assert!(g.admit(&a, 0.5, &l));
        // The worker was busy: undo the second admission.
        g.refund(&a, Some(0.0));
        assert_eq!(g.last_sample(&a), Some(0.0));
        // The next frame 40 ms later passes; budget and interval were both given back.
        assert!(g.admit(&a, 0.54, &l));
        // A refund of a camera's first frame forgets it entirely.
        let b = DeviceId::new("b");
        assert!(g.admit(&b, 10.0, &l));
        g.refund(&b, None);
        assert_eq!(g.last_sample(&b), None);
    }

    struct Fake {
        out: Vec<f32>,
        delay: Duration,
        started: Option<SyncSender<()>>,
    }

    impl Infer for Fake {
        fn run(&mut self, input: &[f32]) -> anyhow::Result<Vec<f32>> {
            assert_eq!(input.len(), 3 * INPUT * INPUT);
            if let Some(started) = self.started.take() {
                let _ = started.send(());
            }
            std::thread::sleep(self.delay);
            Ok(self.out.clone())
        }
    }

    /// One person box in the first stride-8 cell.
    fn person_output() -> Vec<f32> {
        let mut out = vec![0.0; yolox::cells(INPUT) * yolox::CELL];
        out[..6].copy_from_slice(&[0.5, 0.5, 1.0, 1.0, 0.9, 0.9]);
        out
    }

    fn frame(pool: &BufPool, bgr: [u8; 3]) -> DecodedFrame {
        let (v, stride) = testutil::solid(64, 32, bgr);
        let mut data = pool.get(v.len());
        data.copy_from_slice(&v);
        DecodedFrame {
            seq: 0,
            width: 64,
            height: 32,
            stride: stride as u32,
            crop: camdeck_core::frame::CropRect::FULL,
            data,
        }
    }

    fn wait_for(d: &Detector, n: usize) -> Vec<Outcome> {
        let mut got = Vec::new();
        camdeck_core::test_support::poll_until(
            Duration::from_secs(5),
            Duration::from_millis(5),
            || {
                got.extend(d.take());
                got.len() >= n
            },
        );
        got
    }

    fn fake(delay_ms: u64) -> Loader {
        Box::new(move || {
            Ok(Box::new(Fake {
                out: person_output(),
                delay: Duration::from_millis(delay_ms),
                started: None,
            }) as Box<dyn Infer>)
        })
    }

    #[test]
    fn object_frames_run_the_model_on_the_worker() {
        let pool = BufPool::new(4);
        let mut d = Detector::spawn(fake(0)).unwrap();
        assert_eq!(d.model_state(), ModelState::Idle);
        let id = DeviceId::new("cam");
        assert!(d.offer(
            &id,
            frame(&pool, [9, 9, 9]),
            DetectMode::Objects,
            0.5,
            &lim(4, 5.0, 10.0),
            0.0
        ));
        let got = wait_for(&d, 1);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, id);
        assert_eq!(got[0].detections.len(), 1);
        assert_eq!(got[0].detections[0].class, Class::Person);
        assert_eq!(d.model_state(), ModelState::Ready);
        assert_eq!(d.stats().analysed, 1);
        // A model that is not an `Engine` reports the CPU.
        assert_eq!(d.backend(), Backend::Cpu);
    }

    #[test]
    fn worker_wakes_when_it_queues_a_story_result() {
        let pool = BufPool::new(4);
        let mut d = Detector::spawn(fake(0)).unwrap();
        d.set_story_tracking(true);
        let wakes = Arc::new(AtomicU64::new(0));
        let recorded = Arc::clone(&wakes);
        d.set_wakeup(Arc::new(move || {
            recorded.fetch_add(1, Ordering::Relaxed);
        }));
        let id = DeviceId::new("cam");

        assert!(d.offer(
            &id,
            frame(&pool, [9, 9, 9]),
            DetectMode::Objects,
            0.5,
            &lim(4, 5.0, 10.0),
            0.0
        ));
        let outcomes = wait_for(&d, 1);

        assert!(outcomes[0].story.as_ref().is_some_and(|feed| !feed.seen.is_empty()));
        assert!(wakes.load(Ordering::Relaxed) > 0, "queued story wakes the UI");
    }

    #[test]
    fn tracking_off_then_on_discards_a_story_frame_already_in_flight() {
        let pool = BufPool::new(4);
        let (started, in_flight) = sync_channel(1);
        let mut d = Detector::spawn(Box::new(move || {
            Ok(Box::new(Fake {
                out: person_output(),
                delay: Duration::from_millis(200),
                started: Some(started),
            }) as Box<dyn Infer>)
        }))
        .unwrap();
        d.set_story_tracking(true);
        let id = DeviceId::new("cam");
        assert!(d.offer(
            &id,
            frame(&pool, [9, 9, 9]),
            DetectMode::Objects,
            0.5,
            &lim(4, 5.0, 10.0),
            0.0
        ));
        in_flight
            .recv_timeout(Duration::from_secs(5))
            .expect("worker is inside model inference");

        d.set_story_tracking(false);
        d.set_story_tracking(true);
        let outcomes = wait_for(&d, 1);

        assert!(outcomes[0].story.is_none());
    }

    #[test]
    fn a_busy_worker_drops_frames_instead_of_blocking() {
        let pool = BufPool::new(8);
        let mut d = Detector::spawn(fake(200)).unwrap();
        let unlimited = lim(16, 5.0, 20.0);
        let ids: Vec<DeviceId> = (0..6).map(|i| DeviceId::new(format!("c{i}"))).collect();
        let t = Instant::now();
        let queued = ids
            .iter()
            .filter(|id| {
                d.offer(
                    id,
                    frame(&pool, [1, 1, 1]),
                    DetectMode::Objects,
                    0.5,
                    &unlimited,
                    0.0,
                )
            })
            .count();
        // Offering never waits for the 200 ms model.
        assert!(
            t.elapsed() < Duration::from_millis(150),
            "{:?}",
            t.elapsed()
        );
        assert!(queued <= 2, "{queued}");
        assert_eq!(d.stats().dropped as usize, ids.len() - queued);
    }

    #[test]
    fn motion_frames_need_no_model_and_off_frames_are_ignored() {
        let pool = BufPool::new(4);
        let mut d = Detector::spawn(Box::new(|| Err(LoadError::Missing))).unwrap();
        let id = DeviceId::new("cam");
        let l = lim(4, 5.0, 20.0);
        assert!(!d.offer(&id, frame(&pool, [0, 0, 0]), DetectMode::Off, 0.5, &l, 0.0));
        assert!(d.offer(
            &id,
            frame(&pool, [20, 20, 20]),
            DetectMode::Motion,
            0.5,
            &l,
            0.0
        ));
        wait_for(&d, 1);
        let mut moved = {
            let (mut v, stride) = testutil::solid(64, 32, [20, 20, 20]);
            testutil::fill(&mut v, stride, (8, 8, 24, 24), [250, 250, 250]);
            let mut data = pool.get(v.len());
            data.copy_from_slice(&v);
            Some(DecodedFrame {
                seq: 1,
                width: 64,
                height: 32,
                stride: stride as u32,
                crop: camdeck_core::frame::CropRect::FULL,
                data,
            })
        };
        assert!(d.offer(&id, moved.take().unwrap(), DetectMode::Motion, 0.5, &l, 0.5));
        let got = wait_for(&d, 1);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].detections.len(), 1);
        assert_eq!(got[0].detections[0].class, Class::Motion);
        // The model was never needed.
        assert_eq!(d.model_state(), ModelState::Idle);
    }

    fn area(cells: &str) -> Option<Arc<DetectionArea>> {
        use camdeck_core::area::DetectionZone;
        Some(Arc::new(
            DetectionArea::from_cells(DetectionZone::Motion, 2, 2, cells).unwrap(),
        ))
    }

    #[test]
    fn object_boxes_outside_the_preset_area_are_dropped() {
        let pool = BufPool::new(4);
        let mut d = Detector::spawn(fake(0)).unwrap();
        let id = DeviceId::new("cam");
        let l = lim(4, 5.0, 10.0);
        // The fake's person sits in the top-left corner of the picture.
        let mut run = |cells: &str, now: f64| {
            let scope = Scope {
                area: area(cells),
                fresh: false,
            };
            let f = frame(&pool, [9, 9, 9]);
            assert!(d.offer_in(&id, f, DetectMode::Objects, 0.5, &l, now, scope));
            let got = wait_for(&d, 1);
            got[0].detections.len()
        };
        assert_eq!(run("1000", 0.0), 1, "top-left cell active");
        assert_eq!(run("0111", 1.0), 0, "top-left cell inactive");
    }

    fn motion_frame(pool: &BufPool, block: bool) -> DecodedFrame {
        let (mut v, stride) = testutil::solid(64, 32, [20, 20, 20]);
        if block {
            // Top-left quarter of the picture.
            testutil::fill(&mut v, stride, (8, 4, 24, 12), [250, 250, 250]);
        }
        let mut data = pool.get(v.len());
        data.copy_from_slice(&v);
        DecodedFrame {
            seq: 0,
            width: 64,
            height: 32,
            stride: stride as u32,
            crop: camdeck_core::frame::CropRect::FULL,
            data,
        }
    }

    #[test]
    fn motion_follows_the_area_and_a_fresh_frame_starts_a_new_reference() {
        let pool = BufPool::new(4);
        let mut d = Detector::spawn(Box::new(|| Err(LoadError::Missing))).unwrap();
        let id = DeviceId::new("cam");
        let l = lim(4, 5.0, 20.0);
        let mut run = |block: bool, cells: &str, fresh: bool, now: f64| {
            let scope = Scope {
                area: area(cells),
                fresh,
            };
            let f = motion_frame(&pool, block);
            assert!(d.offer_in(&id, f, DetectMode::Motion, 0.5, &l, now, scope));
            wait_for(&d, 1)[0].detections.len()
        };
        assert_eq!(run(false, "1111", false, 0.0), 0);
        // The block appears in the top-left: seen when that cell is watched...
        assert_eq!(run(true, "1000", false, 0.5), 1);
        // ...and not when it is not.
        assert_eq!(run(false, "0111", false, 1.0), 0);
        // After a camera move the first frame is only a new reference, even inside the area.
        assert_eq!(run(true, "1111", true, 1.5), 0);
        assert_eq!(run(true, "1111", false, 2.0), 0, "nothing changed since");
    }

    #[test]
    fn the_detector_reports_which_cameras_the_limit_turned_away() {
        let pool = BufPool::new(4);
        let mut d = Detector::spawn(fake(0)).unwrap();
        let (a, b) = (DeviceId::new("a"), DeviceId::new("b"));
        let l = lim(1, 5.0, 20.0);
        assert!(d.offer(
            &a,
            frame(&pool, [5, 5, 5]),
            DetectMode::Motion,
            0.5,
            &l,
            0.0
        ));
        assert!(!d.offer(
            &b,
            frame(&pool, [5, 5, 5]),
            DetectMode::Motion,
            0.5,
            &l,
            0.0
        ));
        assert!(d.is_limited(&b, 0.0));
        assert!(!d.is_limited(&a, 0.0));
    }

    #[test]
    fn a_missing_model_is_reported_and_objects_yield_nothing() {
        let pool = BufPool::new(4);
        let mut d = Detector::spawn(Box::new(|| Err(LoadError::Missing))).unwrap();
        let id = DeviceId::new("cam");
        assert!(d.offer(
            &id,
            frame(&pool, [5, 5, 5]),
            DetectMode::Objects,
            0.5,
            &lim(4, 5.0, 20.0),
            0.0
        ));
        let got = wait_for(&d, 1);
        assert!(got[0].detections.is_empty());
        assert_eq!(d.model_state(), ModelState::Unavailable(LoadError::Missing));
    }

    /// The path the app takes: `file_loader` finds the shipped file, the worker loads it and
    /// analyses a frame. Prints `SKIPPED` when no model file is installed, so a bare checkout
    /// still passes; `CAMDECK_REQUIRE_MODEL=1` turns that into a failure.
    #[test]
    fn the_shipped_model_loads_and_analyses_on_the_worker_when_present() {
        shipped_model_analyses_a_frame(DetectDevice::Auto);
    }

    #[test]
    fn the_shipped_model_runs_on_the_cpu_when_the_user_says_so() {
        shipped_model_analyses_a_frame(DetectDevice::Cpu);
    }

    fn shipped_model_analyses_a_frame(device: DetectDevice) {
        if model::find_or_skip().is_none() {
            return;
        }
        let pool = BufPool::new(2);
        let mut d = Detector::spawn(file_loader(device, None)).unwrap();
        let id = DeviceId::new("cam");
        assert!(d.offer(
            &id,
            frame(&pool, [90, 120, 140]),
            DetectMode::Objects,
            0.5,
            &lim(4, 5.0, 20.0),
            0.0
        ));
        // Loading the network takes seconds in a debug build.
        let mut got = Vec::new();
        camdeck_core::test_support::poll_until(
            Duration::from_secs(30),
            Duration::from_millis(10),
            || {
                got.extend(d.take());
                !got.is_empty()
            },
        );
        assert_eq!(got.len(), 1, "the frame was analysed");
        assert!(got[0].detections.is_empty(), "a flat picture holds nothing");
        assert_eq!(d.model_state(), ModelState::Ready);
        assert_eq!(d.stats().analysed, 1);
        if device == DetectDevice::Cpu {
            assert_eq!(d.backend(), Backend::Cpu);
        }
        // Auto is the GPU where there is one and the CPU everywhere else; both are right.
        println!("backend for {device:?}: {:?}", d.backend());
    }

    #[test]
    fn a_crash_marker_keeps_auto_and_gpu_on_the_cpu_but_not_cpu() {
        let dir = tempfile::tempdir().unwrap();
        let m = dir.path().join("detect-gpu-loading.marker");
        for d in [DetectDevice::Auto, DetectDevice::Gpu, DetectDevice::Cpu] {
            assert_eq!(device_after_crash_marker(d, Some(&m)), d, "no marker");
            assert_eq!(
                device_after_crash_marker(d, None),
                d,
                "no marker file given"
            );
        }
        std::fs::write(&m, b"x").unwrap();
        assert_eq!(
            device_after_crash_marker(DetectDevice::Auto, Some(&m)),
            DetectDevice::Cpu
        );
        assert_eq!(
            device_after_crash_marker(DetectDevice::Gpu, Some(&m)),
            DetectDevice::Cpu
        );
        assert_eq!(
            device_after_crash_marker(DetectDevice::Cpu, Some(&m)),
            DetectDevice::Cpu
        );
        assert!(m.exists(), "starting does not clear the marker");
    }

    #[test]
    fn the_shipped_model_stays_on_the_cpu_after_a_crash_and_leaves_no_marker_otherwise() {
        if model::find_or_skip().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let m = dir.path().join("detect-gpu-loading.marker");
        let load = |m: &Path| {
            let engine = file_loader(DetectDevice::Auto, Some(m.to_path_buf()))().unwrap();
            // `Infer` has no backend accessor; the load itself must not leave the file behind.
            drop(engine);
        };
        load(&m);
        assert!(!m.exists(), "the marker is removed once the load is over");
        std::fs::write(&m, b"x").unwrap();
        let pool = BufPool::new(2);
        let mut d = Detector::spawn(file_loader(DetectDevice::Auto, Some(m.clone()))).unwrap();
        let id = DeviceId::new("cam");
        assert!(d.offer(
            &id,
            frame(&pool, [90, 120, 140]),
            DetectMode::Objects,
            0.5,
            &lim(4, 5.0, 20.0),
            0.0
        ));
        let mut got = Vec::new();
        camdeck_core::test_support::poll_until(
            Duration::from_secs(30),
            Duration::from_millis(10),
            || {
                got.extend(d.take());
                !got.is_empty()
            },
        );
        assert_eq!(got.len(), 1);
        assert_eq!(d.backend(), Backend::Cpu);
        assert!(
            m.exists(),
            "a crash marker stays until the user changes the setting"
        );
    }

    #[test]
    fn a_failing_model_is_disabled() {
        struct Broken;
        impl Infer for Broken {
            fn run(&mut self, _: &[f32]) -> anyhow::Result<Vec<f32>> {
                anyhow::bail!("bad shape")
            }
        }
        let pool = BufPool::new(4);
        let mut d = Detector::spawn(Box::new(|| Ok(Box::new(Broken) as Box<dyn Infer>))).unwrap();
        let id = DeviceId::new("cam");
        assert!(d.offer(
            &id,
            frame(&pool, [5, 5, 5]),
            DetectMode::Objects,
            0.5,
            &lim(4, 5.0, 20.0),
            0.0
        ));
        wait_for(&d, 1);
        assert!(matches!(
            d.model_state(),
            ModelState::Unavailable(LoadError::Failed(_))
        ));
    }

    /// User + kernel CPU time of this process in milliseconds.
    fn process_cpu_ms() -> f64 {
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let (mut created, mut exited, mut kernel, mut user) = Default::default();
        // SAFETY: the pseudo-handle is always valid for this process; all four pointers
        // reference live, writable FILETIME locals.
        unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        }
        .unwrap();
        let t = |f: windows::Win32::Foundation::FILETIME| {
            (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime)
        };
        (t(kernel) + t(user)) as f64 / 10_000.0
    }

    /// The 4-tile measurement from ADR-0025: four synthetic 1280×720 cameras offered at 25 fps
    /// for 20 s with the default limits (2 fps each, 8 fps budget) and the real model. Run with
    /// `cargo test -p camdeck-app --release -- --ignored four_tile --nocapture`; set
    /// `CAMDECK_BENCH_DEVICE=gpu` to measure Windows ML instead of the CPU. The private working
    /// set counts system memory only, not the GPU's own (dedicated) memory.
    #[test]
    #[ignore = "needs the model file and takes 20 s"]
    fn four_tile_cpu_and_memory() {
        if model::find().is_none() {
            eprintln!("skipped: {} not found", model::MODEL_FILE);
            return;
        }
        let ws_before = crate::perf::win::private_working_set().unwrap_or(0);
        let pool = BufPool::new(16);
        // `CAMDECK_BENCH_DEVICE=gpu` (or `auto`) measures the GPU path; the default is the CPU.
        let device = match std::env::var("CAMDECK_BENCH_DEVICE").as_deref() {
            Ok("gpu") => DetectDevice::Gpu,
            Ok("auto") => DetectDevice::Auto,
            _ => DetectDevice::Cpu,
        };
        let mut d = Detector::spawn(file_loader(device, None)).unwrap();
        let limits = Limits::from(&DetectionConfig::default());
        let ids: Vec<DeviceId> = (0..4).map(|i| DeviceId::new(format!("tile{i}"))).collect();
        let (w, h) = (1280, 720);
        // Warm up: load the model before measuring.
        let mk = |shade: u8| {
            let (mut v, stride) = testutil::solid(w, h, [shade, shade, shade]);
            let x = usize::from(shade) * 3 % (w - 200);
            testutil::fill(&mut v, stride, (x, 200, x + 160, 520), [200, 180, 160]);
            let mut data = pool.get(v.len());
            data.copy_from_slice(&v);
            DecodedFrame {
                seq: 0,
                width: w as u32,
                height: h as u32,
                stride: stride as u32,
                crop: camdeck_core::frame::CropRect::FULL,
                data,
            }
        };
        d.offer(&ids[0], mk(1), DetectMode::Objects, 0.5, &limits, 0.0);
        while d.model_state() == ModelState::Idle || d.stats().analysed == 0 {
            std::thread::sleep(Duration::from_millis(20));
        }
        let warm = d.stats();
        let cpu0 = process_cpu_ms();
        let t0 = Instant::now();
        let mut offered = 0u32;
        let mut tick = 0u32;
        let mut per_tile: HashMap<DeviceId, u32> = HashMap::new();
        while t0.elapsed() < Duration::from_secs(20) {
            let now = 10.0 + t0.elapsed().as_secs_f64();
            for id in &ids {
                // Building the frame stands in for the decoder; it is cheap next to the model.
                if d.offer(
                    id,
                    mk((tick % 250) as u8),
                    DetectMode::Objects,
                    0.5,
                    &limits,
                    now,
                ) {
                    offered += 1;
                }
            }
            tick += 1;
            for o in d.take() {
                *per_tile.entry(o.id).or_default() += 1;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        let wall = t0.elapsed().as_secs_f64() * 1000.0;
        let cpu = process_cpu_ms() - cpu0;
        let s = d.stats();
        let ws = crate::perf::win::private_working_set().unwrap_or(0);
        eprintln!(
            "device {device:?} -> {:?}; 4 tiles, 20 s: queued {offered}, analysed {}, dropped {}, mean {:.1} ms/frame, \
             process CPU {:.2} cores (incl. synthetic frames), private WS {:.1} MiB (+{:.1} MiB)",
            d.backend(),
            s.analysed - warm.analysed,
            s.dropped,
            s.mean_ms,
            cpu / wall,
            ws as f64 / 1_048_576.0,
            (ws.saturating_sub(ws_before)) as f64 / 1_048_576.0,
        );
        let mut counts: Vec<u32> = ids
            .iter()
            .map(|id| per_tile.get(id).copied().unwrap_or(0))
            .collect();
        eprintln!("per tile: {counts:?}");
        assert_eq!(d.model_state(), ModelState::Ready);
        // Every tile gets its turn, not only the ones offered first.
        counts.sort_unstable();
        assert!(counts[0] > 0, "{counts:?}");
        // Default limits: at most 8 frames a second overall.
        assert!(f64::from(offered) <= 8.0 * 20.0 + 8.0, "{offered}");
    }

    /// Waits until the worker thread has ended: only the caller's handle to the state is left.
    fn wait_for_exit(shared: &Arc<Shared>) {
        camdeck_core::test_support::wait_until(
            "the worker thread did not end",
            Duration::from_secs(5),
            Duration::from_millis(5),
            || Arc::strong_count(shared) == 1,
        );
    }

    /// A fake model that counts its runs, so a test can tell how many frames were analysed.
    fn counting(delay_ms: u64, runs: &Arc<AtomicUsize>) -> Loader {
        let runs = Arc::clone(runs);
        Box::new(move || {
            Ok(Box::new(Counting {
                delay: Duration::from_millis(delay_ms),
                runs,
            }) as Box<dyn Infer>)
        })
    }

    struct Counting {
        delay: Duration,
        runs: Arc<AtomicUsize>,
    }

    impl Infer for Counting {
        fn run(&mut self, _: &[f32]) -> anyhow::Result<Vec<f32>> {
            self.runs.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(self.delay);
            Ok(person_output())
        }
    }

    fn offer_object(d: &mut Detector, pool: &BufPool, id: &str, now: f64) -> bool {
        d.offer(
            &DeviceId::new(id),
            frame(pool, [7, 7, 7]),
            DetectMode::Objects,
            0.5,
            &lim(16, 5.0, 20.0),
            now,
        )
    }

    #[test]
    fn dropping_the_detector_does_not_wait_for_a_busy_worker() {
        let pool = BufPool::new(4);
        let runs = Arc::new(AtomicUsize::new(0));
        let mut d = Detector::spawn(counting(600, &runs)).unwrap();
        let shared = Arc::clone(&d.shared);
        // One frame in the model, a second one queued behind it.
        assert!(offer_object(&mut d, &pool, "a", 0.0));
        camdeck_core::test_support::wait_until(
            "worker started frame",
            Duration::from_secs(5),
            Duration::from_millis(2),
            || runs.load(Ordering::SeqCst) > 0,
        );
        assert!(offer_object(&mut d, &pool, "b", 0.0));
        let t = Instant::now();
        drop(d);
        assert!(
            t.elapsed() < Duration::from_millis(100),
            "drop waited {:?}",
            t.elapsed()
        );
        // The worker finishes the frame in hand, skips the queued one and ends.
        wait_for_exit(&shared);
        assert_eq!(runs.load(Ordering::SeqCst), 1, "the queued frame was run");
        assert!(lock(&shared.out).is_empty(), "a dropped detector published");
    }

    #[test]
    fn dropping_the_detector_during_a_slow_load_does_not_wait_and_publishes_nothing() {
        let pool = BufPool::new(4);
        let loaded = Arc::new(AtomicUsize::new(0));
        let l = Arc::clone(&loaded);
        let mut d = Detector::spawn(Box::new(move || {
            l.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(400));
            Ok(Box::new(Fake {
                out: person_output(),
                delay: Duration::ZERO,
                started: None,
            }) as Box<dyn Infer>)
        }))
        .unwrap();
        let shared = Arc::clone(&d.shared);
        assert!(offer_object(&mut d, &pool, "a", 0.0));
        camdeck_core::test_support::wait_until(
            "worker started model load",
            Duration::from_secs(5),
            Duration::from_millis(2),
            || loaded.load(Ordering::SeqCst) > 0,
        );
        let t = Instant::now();
        drop(d);
        assert!(
            t.elapsed() < Duration::from_millis(100),
            "drop waited {:?}",
            t.elapsed()
        );
        wait_for_exit(&shared);
        // The finished model was thrown away, not published into the state.
        assert_eq!(*lock(&shared.model), ModelState::Idle);
        assert_eq!(*lock(&shared.backend), Backend::default());
        assert!(lock(&shared.out).is_empty());
        assert_eq!(shared.analysed.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_stopped_worker_skips_the_model_load_it_has_not_started() {
        let pool = BufPool::new(4);
        let loaded = Arc::new(AtomicUsize::new(0));
        let l = Arc::clone(&loaded);
        let mut d = Detector::spawn(Box::new(move || {
            l.fetch_add(1, Ordering::SeqCst);
            Err(LoadError::Missing)
        }))
        .unwrap();
        let shared = Arc::clone(&d.shared);
        // Stop first, then queue a frame: the worker wakes up to a stopped state.
        shared.stop.store(true, Ordering::Release);
        d.offer(
            &DeviceId::new("a"),
            frame(&pool, [7, 7, 7]),
            DetectMode::Objects,
            0.5,
            &lim(4, 5.0, 20.0),
            0.0,
        );
        // The queue is still open, so the worker ends because of the flag alone.
        assert_eq!(
            d.ended.recv_timeout(Duration::from_secs(5)),
            Err(RecvTimeoutError::Disconnected)
        );
        assert_eq!(loaded.load(Ordering::SeqCst), 0, "the loader ran");
        assert_eq!(*lock(&shared.model), ModelState::Idle);
    }

    #[test]
    fn a_replaced_detector_never_touches_the_new_ones_state() {
        let pool = BufPool::new(4);
        let runs = Arc::new(AtomicUsize::new(0));
        let mut old = Detector::spawn(counting(300, &runs)).unwrap();
        assert!(offer_object(&mut old, &pool, "a", 0.0));
        camdeck_core::test_support::wait_until(
            "old worker started frame",
            Duration::from_secs(5),
            Duration::from_millis(2),
            || runs.load(Ordering::SeqCst) > 0,
        );
        let old_shared = Arc::clone(&old.shared);
        // Replace it while its frame is still in the model, as a device change does.
        let mut new = Detector::spawn(fake(0)).unwrap();
        drop(old);
        assert!(offer_object(&mut new, &pool, "b", 1.0));
        let got = wait_for(&new, 1);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, DeviceId::new("b"));
        wait_for_exit(&old_shared);
        // Nothing of the old worker arrived in either place.
        assert!(lock(&old_shared.out).is_empty());
        assert!(new.take().is_empty());
        assert_eq!(new.stats().analysed, 1);
    }

    #[test]
    fn shutdown_waits_for_an_idle_worker_and_gives_up_on_a_busy_one() {
        let pool = BufPool::new(4);
        let idle = Detector::spawn(fake(0)).unwrap();
        let t = Instant::now();
        assert!(idle.shutdown(Duration::from_secs(2)));
        assert!(
            t.elapsed() < Duration::from_millis(500),
            "{:?}",
            t.elapsed()
        );

        let runs = Arc::new(AtomicUsize::new(0));
        let mut busy = Detector::spawn(counting(700, &runs)).unwrap();
        let shared = Arc::clone(&busy.shared);
        assert!(offer_object(&mut busy, &pool, "a", 0.0));
        camdeck_core::test_support::wait_until(
            "busy worker started frame",
            Duration::from_secs(5),
            Duration::from_millis(2),
            || runs.load(Ordering::SeqCst) > 0,
        );
        let t = Instant::now();
        assert!(!busy.shutdown(Duration::from_millis(50)));
        assert!(
            t.elapsed() < Duration::from_millis(400),
            "{:?}",
            t.elapsed()
        );
        wait_for_exit(&shared);
    }
}
