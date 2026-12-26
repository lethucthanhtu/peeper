//! UI: the detection layer over live video (ADR-0025) and its per-camera menu section.
//!
//! [`DetectUi`] owns the detection worker, which it starts only while local detection is on
//! and at least one camera has a mode other than Off. Decoded frames are offered to it after
//! they are uploaded; results become fading boxes per camera ([`Tracks`]). The boxes draw
//! above the picture and below the tile chrome (name bar, badges, hover bar), so the chrome
//! stays readable; popups are separate windows above everything.
//!
//! When local detection is off for a camera, a recent camera alarm (ADR-0019) draws a border
//! and a kind badge instead for a few seconds.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, Rect, Stroke, StrokeKind};

use camdeck_config::model::{
    CameraDetection, DetectDevice, DetectMode, DetectSpeed, DetectionConfig,
};
use camdeck_core::caps::EventKind;
use camdeck_core::frame::DecodedFrame;
use camdeck_core::ids::{AlarmId, DeviceId};
use camdeck_core::traits::AlarmEvent;

use super::theme::{self, Palette};
use super::zoom::TileZoom;
mod poll;
use crate::detect::backend::Backend;
use crate::detect::sentinel;
use crate::detect::track::Tracks;
use crate::detect::worker::{Detector, Limits, LoadError, ModelState, Scope, file_loader};
use crate::detect::{Class, NormRect};
use crate::i18n::{self, Key};
use crate::state::{AlarmView, AppState, DetectView, Msg};

/// Seconds between two notification entries for the same camera and class.
pub const NOTIFY_EVERY: f64 = 60.0;
/// Seconds a camera alarm stays fully drawn when local detection is off.
pub const ALARM_HOLD: f64 = 6.0;
/// Seconds it then takes to fade.
pub const ALARM_FADE: f64 = 2.0;

/// Whether the worker is needed at all.
pub fn active(cfg: &DetectionConfig) -> bool {
    cfg.enabled && cfg.cameras.values().any(|c| c.mode != DetectMode::Off)
}

/// Seconds without a newly analysed frame, once frames were offered, before detection counts as
/// stuck.
pub const NO_FRAMES_AFTER: f64 = 10.0;

/// A gap between two polls longer than this (the window was minimized, the app slept) restarts
/// the no-frames wait instead of counting as a stall.
const POLL_GAP: f64 = 2.0;
/// How soon to redraw while a box glides to a new place or fades: about every frame, so the motion
/// is smooth. Held still boxes and empty tiles ask for nothing.
const REPAINT_WHILE_MOVING: Duration = Duration::from_millis(16);
/// How long the app exit waits for the detection worker to end.
const EXIT_WAIT: Duration = Duration::from_millis(500);

/// Whether local detection is producing results, and if not, why. Shown in Settings; a stuck
/// state is also logged once. The cause of a model failure is only in the log: the error text is
/// English and carries a file path.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// The master switch is off.
    #[default]
    Off,
    /// On, but there is no camera yet, so there is nothing to set to Motion or Objects.
    NoCameraAdded,
    /// On, but every camera is set to Off, so nothing is analysed.
    NoCamera,
    /// The worker thread could not be started.
    WorkerFailed,
    /// Waiting for the first frame.
    Starting,
    Running,
    /// Frames were offered, yet none was analysed for a while.
    NoFrames,
    ModelMissing,
    ModelFailed,
}

/// The pure decision behind [`DetectUi::status`]. `cameras` is the number of cameras added.
/// `waited` is how long no new frame has been analysed since frames were first offered (or since
/// the last analysed one).
pub fn status(
    cfg: &DetectionConfig,
    cameras: usize,
    spawn_failed: bool,
    model: &ModelState,
    analysed: u64,
    waited: f64,
) -> Status {
    if !cfg.enabled {
        Status::Off
    } else if cameras == 0 {
        Status::NoCameraAdded
    } else if !active(cfg) {
        Status::NoCamera
    } else if spawn_failed {
        Status::WorkerFailed
    } else if let ModelState::Unavailable(e) = model {
        match e {
            LoadError::Missing => Status::ModelMissing,
            LoadError::Failed(_) => Status::ModelFailed,
        }
    } else if waited > NO_FRAMES_AFTER {
        Status::NoFrames
    } else if analysed > 0 {
        Status::Running
    } else {
        Status::Starting
    }
}

impl Status {
    /// Whether the user should do something: worth a warning colour in Settings.
    pub fn is_problem(&self) -> bool {
        !matches!(
            self,
            Status::Off | Status::NoCameraAdded | Status::Starting | Status::Running
        )
    }

    pub fn text(&self) -> &'static str {
        i18n::t(match self {
            Status::Off => Key::DetectStatusOff,
            Status::NoCameraAdded => Key::DetectStatusNoCameraAdded,
            Status::NoCamera => Key::DetectStatusNoCamera,
            Status::WorkerFailed => Key::DetectStatusWorkerFailed,
            Status::Starting => Key::DetectStatusStarting,
            Status::Running => Key::DetectStatusRunning,
            Status::NoFrames => Key::DetectStatusNoFrames,
            Status::ModelMissing => Key::DetectModelMissing,
            Status::ModelFailed => Key::DetectModelFailed,
        })
    }
}

/// Why a camera that is switched on shows no results, for its tile badge. Only what the tile can
/// act on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileProblem {
    /// The worker thread is dead.
    WorkerFailed,
    /// Objects without a usable model.
    Model,
    /// More cameras are on than `max_cameras` allows; this one is turned away. Carries the cap.
    Limit(usize),
}

impl TileProblem {
    pub fn text(self) -> String {
        match self {
            TileProblem::WorkerFailed => i18n::t(Key::DetectTileWorkerFailed).to_owned(),
            TileProblem::Model => i18n::t(Key::DetectTileModel).to_owned(),
            TileProblem::Limit(n) => i18n::detect_tile_limit(n),
        }
    }
}

/// How many cameras are set to Motion or Objects, when that is more than the worker takes at once
/// (`max_cameras`). `None` while the cap is not exceeded or detection is off.
pub fn over_limit(cfg: &DetectionConfig, cameras: &[DeviceId]) -> Option<(usize, usize)> {
    if !cfg.enabled {
        return None;
    }
    let on = cameras
        .iter()
        .filter(|id| cfg.camera(id).mode != DetectMode::Off)
        .count();
    let max = Limits::from(cfg).max_cameras;
    (on > max).then_some((on, max))
}

/// The mode a camera runs in now: Off while local detection is disabled.
pub fn mode_of(cfg: &DetectionConfig, id: &DeviceId) -> DetectMode {
    if cfg.enabled {
        cfg.camera(id).mode
    } else {
        DetectMode::Off
    }
}

/// Local detection is on for this camera, so it needs frames even with nobody watching.
pub fn detecting(cfg: &DetectionConfig, id: &DeviceId) -> bool {
    active(cfg) && mode_of(cfg, id) != DetectMode::Off
}

/// The theme colour of a class.
pub fn class_color(p: &Palette, c: Class) -> egui::Color32 {
    match c {
        Class::Person => p.detect_person,
        Class::Vehicle => p.detect_vehicle,
        Class::Animal => p.detect_animal,
        Class::Motion => p.detect_motion,
    }
}

pub fn class_label(c: Class) -> &'static str {
    i18n::t(match c {
        Class::Person => Key::DetectPerson,
        Class::Vehicle => Key::DetectVehicle,
        Class::Animal => Key::DetectAnimal,
        Class::Motion => Key::DetectMotion,
    })
}

/// The caption of a box: the class, plus the confidence for objects.
pub fn caption(c: Class, score: f32) -> String {
    if c == Class::Motion {
        class_label(c).to_owned()
    } else {
        format!(
            "{} {}%",
            class_label(c),
            (score.clamp(0.0, 1.0) * 100.0).round()
        )
    }
}

/// The alarm kind a local detection is filed under in the notification centre.
pub fn event_kind(c: Class) -> EventKind {
    match c {
        Class::Person => EventKind::Person,
        Class::Vehicle => EventKind::Vehicle,
        Class::Animal => EventKind::Pet,
        Class::Motion => EventKind::Motion,
    }
}

/// Maps a normalized frame rectangle through the digital zoom crop to the screen, clipped to
/// `video_rect`. `None` when it is outside the visible crop.
pub fn to_screen(r: NormRect, video_rect: Rect, zoom: TileZoom) -> Option<Rect> {
    let uv = zoom.uv_rect();
    if uv.width() <= 0.0 || uv.height() <= 0.0 || video_rect.area() <= 0.0 {
        return None;
    }
    let x = |v: f32| video_rect.min.x + (v - uv.min.x) / uv.width() * video_rect.width();
    let y = |v: f32| video_rect.min.y + (v - uv.min.y) / uv.height() * video_rect.height();
    let out = Rect::from_min_max(egui::pos2(x(r.x0), y(r.y0)), egui::pos2(x(r.x1), y(r.y1)))
        .intersect(video_rect);
    (out.width() > 0.5 && out.height() > 0.5).then_some(out)
}

/// Remembers when each camera and class was last put in the notification centre.
#[derive(Debug, Default)]
pub struct Throttle {
    last: HashMap<(DeviceId, Class), f64>,
}

impl Throttle {
    /// Whether an entry may be added at clock time `now`; records it when allowed.
    pub fn allow(&mut self, id: &DeviceId, class: Class, now: f64) -> bool {
        let key = (id.clone(), class);
        if self.last.get(&key).is_some_and(|&t| now - t < NOTIFY_EVERY) {
            return false;
        }
        self.last.insert(key, now);
        true
    }
}

/// The newest camera alarm for `id` that is still drawn at `now`, with its opacity. Alarms from
/// before the app started (history) are never drawn.
pub fn recent_alarm<'a>(
    alarms: &'a [AlarmView],
    id: &DeviceId,
    started: SystemTime,
    now: SystemTime,
) -> Option<(&'a EventKind, f32)> {
    alarms
        .iter()
        .filter(|a| &a.device_id == id && a.at >= started && a.detail.is_none())
        .max_by_key(|a| a.at)
        .and_then(|a| {
            // A clock a little ahead of ours counts as "just now".
            let age = now.duration_since(a.at).unwrap_or(Duration::ZERO);
            let age = age.as_secs_f64();
            let alpha = if age <= ALARM_HOLD {
                1.0
            } else {
                1.0 - (age - ALARM_HOLD) / ALARM_FADE
            };
            (alpha > 0.0).then_some((&a.kind, alpha as f32))
        })
}

/// The border colour for a camera alarm kind: the detection colour when there is one.
pub fn alarm_color(p: &Palette, kind: &EventKind) -> egui::Color32 {
    match kind {
        EventKind::Person | EventKind::Face => p.detect_person,
        EventKind::Vehicle => p.detect_vehicle,
        EventKind::Pet => p.detect_animal,
        EventKind::Motion | EventKind::Pir | EventKind::Intrusion | EventKind::LineCrossing => {
            p.detect_motion
        }
        _ => p.warning,
    }
}

/// Seconds without detection after a camera moved, while the picture still swings.
pub const SETTLE_SECS: f64 = 2.0;

/// The settle state of one camera (see [`DetectUi::offer_in`]).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Settle {
    moves: u64,
    until: f64,
    fresh: bool,
}

/// The detection worker, the fading boxes and the notification throttle.
pub struct DetectUi {
    detector: Option<Detector>,
    /// The device the running detector was started for; a change in Settings restarts it.
    device: DetectDevice,
    /// The worker thread could not start; not retried until detection is switched off and on.
    spawn_failed: bool,
    /// The GPU crash marker file (ADR-0030), learned from the settings at the first `poll`.
    marker: Option<PathBuf>,
    /// The device setting at the last `poll`, to notice the user changing it.
    seen_device: Option<DetectDevice>,
    tracks: HashMap<DeviceId, Tracks>,
    story: crate::story::Hub,
    /// Per camera: the move count last seen, until when the picture settles, and whether the
    /// next analysed frame must start a new motion reference.
    moves: HashMap<DeviceId, Settle>,
    throttle: Throttle,
    /// Eco mode as of the last `poll` (ADR-0034): analysis runs at the Saver speed and boxes
    /// are redrawn less often.
    eco: bool,
    /// Seconds on a monotonic clock; replaceable so the time rules can be tested.
    clock: Box<dyn Fn() -> f64 + Send + Sync>,
    /// Unix time of the run's start, for alarm ids.
    started_unix_ms: u128,
    seq: u64,
    /// The analysed count last seen and when it last changed (or when frames were first offered,
    /// or after a long gap between polls). `None` until a frame is offered.
    progress: Option<(u64, f64)>,
    /// When `poll` last ran, to tell a stall from a window that was not drawn.
    last_poll: f64,
    /// The last status written to the log, so each stuck state is logged once.
    logged: Status,
    /// How many warnings were logged; lets tests check "once".
    warnings: u32,
}

impl Default for DetectUi {
    fn default() -> Self {
        let start = Instant::now();
        DetectUi::with_clock(Box::new(move || start.elapsed().as_secs_f64()))
    }
}

impl std::fmt::Debug for DetectUi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DetectUi")
            .field("running", &self.detector.is_some())
            .field("cameras", &self.tracks.len())
            .finish_non_exhaustive()
    }
}

impl DetectUi {
    /// A `DetectUi` that reads time from `clock` (seconds, monotonic).
    pub fn with_clock(clock: Box<dyn Fn() -> f64 + Send + Sync>) -> Self {
        let started_unix_ms = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let now = clock();
        DetectUi {
            detector: None,
            device: DetectDevice::default(),
            spawn_failed: false,
            marker: None,
            seen_device: None,
            tracks: HashMap::new(),
            story: crate::story::Hub::default(),
            moves: HashMap::new(),
            throttle: Throttle::default(),
            eco: false,
            clock,
            started_unix_ms,
            seq: 0,
            progress: None,
            last_poll: now,
            logged: Status::Off,
            warnings: 0,
        }
    }

    fn now(&self) -> f64 {
        (self.clock)()
    }

    /// The speed limits in force: the saved ones, or the Saver pair while Eco is on.
    fn limits(&self, cfg: &DetectionConfig) -> Limits {
        Limits::from(&*cfg.effective(self.eco))
    }

    fn analysed(&self) -> u64 {
        self.detector.as_ref().map_or(0, |d| d.stats().analysed)
    }

    /// The tracking story hub, for the story window.
    pub fn story(&mut self) -> &mut crate::story::Hub {
        &mut self.story
    }

    pub(crate) fn expire_pending_story(&self, now: Instant) -> Option<Duration> {
        self.detector
            .as_ref()
            .and_then(|detector| detector.expire_pending_story(now))
    }

    /// Whether the worker thread runs.
    pub fn running(&self) -> bool {
        self.detector.is_some()
    }

    /// What the object model runs on; `None` until it is loaded.
    pub fn backend(&self) -> Option<Backend> {
        let d = self.detector.as_ref()?;
        (d.model_state() == ModelState::Ready).then(|| d.backend())
    }

    /// Stops the worker for good when the app exits and waits a moment for it. A worker still in a
    /// model load or a frame after [`EXIT_WAIT`] is left behind and dies with the process.
    pub fn shutdown(&mut self) {
        if let Some(d) = self.detector.take()
            && !d.shutdown(EXIT_WAIT)
        {
            tracing::debug!("detection worker still busy at exit; leaving it");
        }
    }

    /// Learns the marker file and, when the device setting differs from the one seen before,
    /// removes the marker: the user asked for a new try, so a GPU that crashed the last run is
    /// tried again. The first reading is only noted: a marker left by a crash must survive the
    /// start.
    fn note_settings(&mut self, state: &AppState) {
        let path = &state.settings.detect_gpu_marker;
        if self.marker.is_none() && !path.as_os_str().is_empty() {
            self.marker = Some(path.clone());
        }
        let device = state.settings.detection.device;
        if let (Some(before), Some(marker)) = (self.seen_device, &self.marker)
            && before != device
        {
            sentinel::clear(marker);
        }
        self.seen_device = Some(device);
    }

    /// Stops the worker when the user picked another device, so the next frame starts one for
    /// the new choice. The old worker is not waited for: it ends after the frame or model load
    /// in hand and publishes nothing.
    fn sync_device(&mut self, cfg: &DetectionConfig) {
        let device = cfg.device_for(self.eco);
        if self.detector.is_some() && self.device != device {
            tracing::info!(?device, "detection device changed; restarting the worker");
            self.detector = None;
            self.progress = None;
        }
    }

    pub fn model_state(&self) -> ModelState {
        self.detector
            .as_ref()
            .map(Detector::model_state)
            .unwrap_or_default()
    }

    /// Why detection is or is not producing results right now. `cameras` is how many cameras
    /// were added.
    pub fn status(&self, cfg: &DetectionConfig, cameras: usize) -> Status {
        let analysed = self.analysed();
        let waited = match self.progress {
            // New progress since the last poll counts as none waited.
            Some((seen, _)) if seen != analysed => 0.0,
            Some((_, at)) => self.now() - at,
            None => 0.0,
        };
        status(
            cfg,
            cameras,
            self.spawn_failed,
            &self.model_state(),
            analysed,
            waited,
        )
    }

    /// The reason camera `id` shows no results although it is switched on, for its tile badge.
    /// Only what the tile can act on: a dead worker, an Objects camera without the model, or a
    /// camera the `max_cameras` limit turned away.
    pub fn tile_problem(&self, cfg: &DetectionConfig, id: &DeviceId) -> Option<TileProblem> {
        let mode = mode_of(cfg, id);
        if mode == DetectMode::Off {
            return None;
        }
        if self.spawn_failed {
            return Some(TileProblem::WorkerFailed);
        }
        let model_down = matches!(self.model_state(), ModelState::Unavailable(_));
        if mode == DetectMode::Objects && model_down {
            return Some(TileProblem::Model);
        }
        let limited = self
            .detector
            .as_ref()
            .is_some_and(|d| d.is_limited(id, self.now()));
        limited.then(|| TileProblem::Limit(Limits::from(cfg).max_cameras))
    }

    /// Offers a decoded frame of camera `id`. Frames of cameras in Off mode, and frames the
    /// worker is too busy for, are dropped at once. `eco` is the current Eco setting: the hidden
    /// window offers frames before its first `poll`, and the worker must start on the right
    /// device then (an Auto worker would load the GPU model first).
    pub fn offer(&mut self, cfg: &DetectionConfig, eco: bool, id: &DeviceId, frame: DecodedFrame) {
        self.offer_in(cfg, eco, id, frame, DetectView::default());
    }

    /// [`DetectUi::offer`] for a camera that looks where `view` says: only its area is analysed,
    /// and for [`SETTLE_SECS`] after a move no frame is offered at all; the first frame after
    /// that starts a new motion reference. Returns whether the worker took the frame.
    pub fn offer_in(
        &mut self,
        cfg: &DetectionConfig,
        eco: bool,
        id: &DeviceId,
        frame: DecodedFrame,
        view: DetectView,
    ) -> bool {
        self.eco = eco;
        let mode = mode_of(cfg, id);
        if mode == DetectMode::Off || !active(cfg) {
            return false;
        }
        let now = self.now();
        let settle = self.moves.entry(id.clone()).or_insert(Settle {
            moves: view.moves,
            until: f64::NEG_INFINITY,
            fresh: false,
        });
        if settle.moves != view.moves {
            *settle = Settle {
                moves: view.moves,
                until: now + SETTLE_SECS,
                fresh: true,
            };
        }
        if view.travelling {
            // The camera is still turning to its preset: the first frame after it arrives
            // starts the new reference, with the new area.
            settle.fresh = true;
            return false;
        }
        if view.arrived {
            // Seen resting on the preset: the picture is still, so its area applies to this
            // frame. Waiting out the settle time here would only delay the new area.
            settle.until = settle.until.min(now);
        }
        if now < settle.until {
            return false;
        }
        let fresh = settle.fresh;
        self.sync_device(cfg);
        if self.detector.is_none() && !self.spawn_failed {
            let device = cfg.device_for(self.eco);
            match Detector::spawn(file_loader(device, self.marker.clone())) {
                Ok(d) => {
                    self.device = device;
                    self.detector = Some(d);
                }
                Err(e) => {
                    tracing::warn!("detection worker did not start: {e}");
                    self.spawn_failed = true;
                }
            }
        }
        let limits = self.limits(cfg);
        if self.progress.is_none() && self.detector.is_some() {
            // The wait for a first analysed frame starts when the first frame is offered, not
            // when detection was switched on: a stream that is slow to open is not a stall.
            self.progress = Some((self.analysed(), now));
        }
        let Some(d) = &mut self.detector else {
            return false;
        };
        let scope = Scope {
            area: view.area,
            fresh,
        };
        let taken = d.offer_in(id, frame, mode, cfg.motion_sensitivity, &limits, now, scope);
        if taken && let Some(s) = self.moves.get_mut(id) {
            s.fresh = false;
        }
        taken
    }

    /// The move count the camera's settle state last saw (tests only).
    #[cfg(test)]
    pub(crate) fn settle_moves(&self, id: &DeviceId) -> Option<u64> {
        self.moves.get(id).map(|s| s.moves)
    }

    /// Warns once when detection is on but cannot work. Model and worker start failures are
    /// already logged with their cause where they happen.
    fn log_status(&mut self, now: Status) {
        if now == self.logged {
            return;
        }
        match now {
            Status::NoCamera => {
                self.warnings += 1;
                tracing::warn!(
                    "local detection is on but no camera is set to Motion or Objects; nothing is analysed"
                );
            }
            Status::NoFrames => {
                self.warnings += 1;
                tracing::warn!(
                    seconds = NO_FRAMES_AFTER,
                    "local detection is on but no new frame was analysed; the cameras set to Motion or Objects may be off screen"
                );
            }
            _ => {}
        }
        self.logged = now;
    }

    fn alarm(
        &mut self,
        id: &DeviceId,
        class: Class,
        preview: Option<crate::notify_toast::Preview>,
    ) -> Msg {
        self.seq += 1;
        // The run's start time is a prefix so local alarm ids never repeat across restarts.
        let event = AlarmEvent {
            id: AlarmId::new(format!(
                "peeper-local-{}-{}",
                self.started_unix_ms, self.seq
            )),
            device_id: id.clone(),
            kind: event_kind(class),
            at: SystemTime::now(),
            has_picture: false,
        };
        Msg::LocalAlarm(event, preview)
    }

    /// Whether boxes are still fading somewhere, so the UI keeps repainting.
    pub fn animating(&self) -> bool {
        self.tracks.values().any(|t| !t.is_empty())
    }

    /// Draws the badge saying why camera `id` shows no results, if there is a reason. `top` is
    /// the y of the badge's top edge, under the tile's other badges.
    pub fn paint_problem(
        &self,
        painter: &egui::Painter,
        cfg: &DetectionConfig,
        id: &DeviceId,
        tile: Rect,
        top: f32,
    ) {
        if let Some(problem) = self.tile_problem(cfg, id) {
            let p = theme::dark();
            paint_badge(painter, tile, top, &problem.text(), p.warning, 1.0);
        }
    }

    /// Draws the boxes of camera `id` over its picture, plus the optional tile border.
    pub fn paint(
        &self,
        painter: &egui::Painter,
        cfg: &DetectionConfig,
        id: &DeviceId,
        tile: Rect,
        video_rect: Rect,
        zoom: TileZoom,
    ) {
        let p = theme::dark();
        let Some(tracks) = self.tracks.get(id) else {
            return;
        };
        let now = self.now();
        let font = theme::font(theme::text::CAPTION);
        let mut strongest: Option<(Class, f32)> = None;
        // A glide or a fade is drawn every frame; held still boxes and an empty tile cost no
        // repaint of their own (the grid keeps its slower tick while boxes exist).
        if tracks.moving(now) {
            let step = if self.eco {
                crate::eco::REPAINT_INTERVAL
            } else {
                REPAINT_WHILE_MOVING
            };
            painter.ctx().request_repaint_after(step);
        }
        for (d, alpha) in tracks.visible(now) {
            if strongest.is_none_or(|(_, a)| alpha > a) {
                strongest = Some((d.class, alpha));
            }
            let Some(r) = to_screen(d.rect, video_rect, zoom) else {
                continue;
            };
            let color = class_color(p, d.class).gamma_multiply(alpha);
            painter.rect_stroke(r, 2.0, Stroke::new(2.0, color), StrokeKind::Inside);
            let galley = painter.layout_no_wrap(caption(d.class, d.score), font.clone(), p.white);
            let pad = egui::vec2(4.0, 1.0);
            let size = galley.size() + pad * 2.0;
            // Above the box when there is room, inside its top edge otherwise.
            let top = if r.top() - size.y >= video_rect.top() {
                r.top() - size.y
            } else {
                r.top()
            };
            let bg = Rect::from_min_size(egui::pos2(r.left(), top), size).intersect(video_rect);
            painter.rect_filled(bg, 2.0, p.scrim.gamma_multiply(alpha));
            painter.galley(bg.min + pad, galley, p.white.gamma_multiply(alpha));
        }
        if cfg.highlight_border
            && let Some((class, alpha)) = strongest
        {
            let color = class_color(p, class).gamma_multiply(alpha);
            painter.rect_stroke(
                tile,
                theme::radius::TILE,
                Stroke::new(3.0, color),
                StrokeKind::Inside,
            );
        }
    }
}

/// Draws a recent camera alarm for a tile whose local detection is off: a border in the
/// kind's colour and a badge naming the kind, with its top edge at `top`. Returns whether
/// something was drawn.
pub fn paint_alarm(
    painter: &egui::Painter,
    state: &AppState,
    id: &DeviceId,
    tile: Rect,
    top: f32,
) -> bool {
    if mode_of(&state.settings.detection, id) != DetectMode::Off {
        return false;
    }
    let Some((kind, alpha)) = recent_alarm(
        &state.notifications.alarms,
        id,
        state.started_at,
        SystemTime::now(),
    ) else {
        return false;
    };
    let p = theme::dark();
    let color = alarm_color(p, kind).gamma_multiply(alpha);
    painter.rect_stroke(
        tile,
        theme::radius::TILE,
        Stroke::new(3.0, color),
        StrokeKind::Inside,
    );
    paint_badge(
        painter,
        tile,
        top,
        i18n::event_kind_label(kind),
        color,
        alpha,
    );
    true
}

/// A small label at the tile's left edge with its top at `top`, outlined in `color`.
fn paint_badge(
    painter: &egui::Painter,
    tile: Rect,
    top: f32,
    text: &str,
    color: egui::Color32,
    alpha: f32,
) {
    let p = theme::dark();
    let font = theme::font(theme::text::CAPTION);
    let galley = painter.layout_no_wrap(text.to_owned(), font, p.white);
    let pad = egui::vec2(6.0, 2.0);
    let at = egui::pos2(tile.left() + theme::space::SM, top);
    let bg = Rect::from_min_size(at, galley.size() + pad * 2.0);
    painter.rect_filled(bg, theme::radius::MD, p.scrim.gamma_multiply(alpha));
    painter.rect_stroke(
        bg,
        theme::radius::MD,
        Stroke::new(1.0, color),
        StrokeKind::Inside,
    );
    painter.galley(bg.min + pad, galley, p.white.gamma_multiply(alpha));
}

/// The Detection section of a tile's More menu: mode, then the classes for Objects.
pub fn menu_section(ui: &mut egui::Ui, state: &AppState, id: &DeviceId) -> Vec<Msg> {
    let cfg = &state.settings.detection;
    let mut cam = cfg.camera(id);
    let before = cam;
    super::menu::heading(ui, i18n::t(Key::DetectTitle));
    let items = [
        (DetectMode::Off, i18n::t(Key::DetectModeOff)),
        (DetectMode::Motion, i18n::t(Key::DetectModeMotion)),
        (DetectMode::Objects, i18n::t(Key::DetectModeObjects)),
    ];
    if let Some(m) = super::menu::segmented(ui, &items, Some(cam.mode), true) {
        cam.mode = m;
    }
    if cam.mode == DetectMode::Objects {
        theme::toggle_row(ui, i18n::t(Key::DetectPerson), None, &mut cam.person);
        theme::toggle_row(ui, i18n::t(Key::DetectVehicle), None, &mut cam.vehicle);
        theme::toggle_row(ui, i18n::t(Key::DetectAnimal), None, &mut cam.animal);
    }
    changed(id, before, cam).into_iter().collect()
}

/// The "Local detection" section of Settings: the global switch, limits, motion sensitivity,
/// border and notifications. `status` says whether detection works, and why not. The Settings
/// pane already shows the section title, so this draws no heading of its own.
pub fn settings_section(
    ui: &mut egui::Ui,
    state: &AppState,
    status: &Status,
    backend: Option<Backend>,
) -> Vec<Msg> {
    let p = theme::palette();
    let saved = &state.settings.detection;
    let mut cfg = saved.clone();
    let caption = |ui: &mut egui::Ui, s: &str| {
        ui.label(
            egui::RichText::new(s)
                .font(theme::font(theme::text::CAPTION))
                .color(p.text_muted),
        )
    };
    theme::settings_group(ui, |ui| {
        theme::toggle_row(ui, i18n::t(Key::DetectEnable), None, &mut cfg.enabled);
    });
    ui.add_space(theme::space::MD);
    ui.add_enabled_ui(cfg.enabled, |ui| {
        theme::settings_group(ui, |ui| {
            let device_w = theme::segmented_width(
                ui,
                &[
                    (None, i18n::t(Key::DetectDeviceAuto)),
                    (None, i18n::t(Key::DetectDeviceGpu)),
                    (None, i18n::t(Key::DetectDeviceCpu)),
                ],
            );
            theme::settings_row_fit(
                ui,
                i18n::t(Key::DetectDevice),
                Some(i18n::t(Key::DetectDeviceNote)),
                device_w,
                |ui, _reversed| device_controls(ui, &mut cfg.device),
            );
            theme::settings_divider(ui);
            let speed_w = theme::segmented_width(
                ui,
                &[
                    (None, i18n::t(Key::DetectSpeedSaver)),
                    (None, i18n::t(Key::DetectSpeedBalanced)),
                    (None, i18n::t(Key::DetectSpeedRealtime)),
                ],
            );
            theme::settings_row_fit(
                ui,
                i18n::t(Key::DetectSpeed),
                Some(i18n::t(Key::DetectSpeedNote)),
                speed_w,
                |ui, _reversed| speed_controls(ui, &mut cfg),
            );
            theme::settings_divider(ui);
            theme::settings_row(ui, i18n::t(Key::DetectMaxCameras), None, |ui| {
                let r = ui.add(egui::Slider::new(
                    &mut cfg.max_cameras,
                    DetectionConfig::MAX_CAMERAS,
                ));
                theme::paint_focus_ring(ui, &r, theme::radius::MD);
            });
            theme::settings_divider(ui);
            theme::settings_row(ui, i18n::t(Key::DetectSensitivity), None, |ui| {
                let r = ui.add(
                    egui::Slider::new(&mut cfg.motion_sensitivity, 0.0..=1.0).fixed_decimals(2),
                );
                theme::paint_focus_ring(ui, &r, theme::radius::MD);
            });
            theme::settings_divider(ui);
            theme::toggle_row(
                ui,
                i18n::t(Key::DetectBorder),
                None,
                &mut cfg.highlight_border,
            );
            theme::settings_divider(ui);
            theme::toggle_row(ui, i18n::t(Key::DetectNotify), None, &mut cfg.notify);
        });
    });
    ui.add_space(theme::space::SM);
    let mut msgs = Vec::new();
    if *status != Status::Off {
        let color = if status.is_problem() {
            p.warning
        } else {
            p.text_muted
        };
        ui.label(
            egui::RichText::new(status_line(
                status,
                saved.device,
                backend,
                state.settings.eco,
            ))
            .font(theme::font(theme::text::CAPTION))
            .color(color),
        );
    }
    caption(ui, i18n::t(Key::DetectPerCameraHint));
    let ids: Vec<DeviceId> = state.cameras.iter().map(|c| c.id.clone()).collect();
    if let Some((on, max)) = over_limit(saved, &ids) {
        caption(ui, &i18n::detect_limit_note(on, max));
    }
    // Only with a camera to act on; without one the status already says to add one.
    if *status == Status::NoCamera {
        ui.add_space(theme::space::SM);
        let label = i18n::t(Key::DetectAllCameras);
        if ui
            .add(theme::button(theme::ButtonKind::Secondary, label))
            .clicked()
        {
            msgs.extend(all_cameras(state));
        }
    }
    if cfg != *saved {
        msgs.push(Msg::SetDetectionConfig(cfg));
    }
    msgs
}

/// The Detection device segmented control: `Auto | GPU | CPU`.
fn device_controls(ui: &mut egui::Ui, device: &mut DetectDevice) {
    let opts = [
        (DetectDevice::Auto, None, i18n::t(Key::DetectDeviceAuto)),
        (DetectDevice::Gpu, None, i18n::t(Key::DetectDeviceGpu)),
        (DetectDevice::Cpu, None, i18n::t(Key::DetectDeviceCpu)),
    ];
    let name = i18n::t(Key::DetectDevice);
    if let Some(d) = theme::segmented_control_named(
        ui,
        "camdeck.settings.detect_device",
        name,
        Some(*device),
        &opts,
    ) {
        *device = d;
    }
}

/// The Detection speed segmented control: `Saver | Balanced | Real-time`. Active only when the
/// saved fps and budget match a preset exactly, so a hand-edited value shows none until picked.
fn speed_controls(ui: &mut egui::Ui, cfg: &mut DetectionConfig) {
    let opts = [
        (DetectSpeed::Saver, None, i18n::t(Key::DetectSpeedSaver)),
        (
            DetectSpeed::Balanced,
            None,
            i18n::t(Key::DetectSpeedBalanced),
        ),
        (
            DetectSpeed::Realtime,
            None,
            i18n::t(Key::DetectSpeedRealtime),
        ),
    ];
    let name = i18n::t(Key::DetectSpeed);
    if let Some(s) = theme::segmented_control_named(
        ui,
        "camdeck.settings.detect_speed",
        name,
        cfg.speed(),
        &opts,
    ) {
        cfg.set_speed(s);
    }
}

/// What the loaded model runs on, for the status line. A CPU engine under Auto or GPU means the
/// GPU did not work, except in Eco mode, which runs Auto on the CPU on purpose.
pub fn backend_text(device: DetectDevice, backend: Backend, eco: bool) -> &'static str {
    i18n::t(match (backend, device) {
        (Backend::Gpu, _) => Key::DetectBackendGpu,
        (Backend::Cpu, DetectDevice::Cpu) => Key::DetectBackendCpu,
        (Backend::Cpu, DetectDevice::Auto) if eco => Key::DetectBackendCpuEco,
        (Backend::Cpu, DetectDevice::Auto | DetectDevice::Gpu) => Key::DetectBackendCpuFallback,
    })
}

/// The status sentence, with the device appended while detection works and the model is loaded.
pub fn status_line(
    status: &Status,
    device: DetectDevice,
    backend: Option<Backend>,
    eco: bool,
) -> String {
    match backend {
        Some(b) if !status.is_problem() && *status != Status::Off => format!(
            "{} {} {}",
            status.text(),
            i18n::t(Key::DetectStatusDevice),
            backend_text(device, b, eco)
        ),
        _ => status.text().to_owned(),
    }
}

/// Sets every camera to Objects: the one-click way out of "on, but no camera uses it". Each
/// camera keeps its person, vehicle and animal choices. One message, so one save.
fn all_cameras(state: &AppState) -> Vec<Msg> {
    let cfg = &state.settings.detection;
    let list: Vec<_> = state
        .cameras
        .iter()
        .map(|c| {
            let on = CameraDetection {
                mode: DetectMode::Objects,
                ..cfg.camera(&c.id)
            };
            (c.id.clone(), on)
        })
        .collect();
    if list.is_empty() {
        Vec::new()
    } else {
        vec![Msg::SetCamerasDetection(list)]
    }
}

fn changed(id: &DeviceId, before: CameraDetection, after: CameraDetection) -> Option<Msg> {
    (before != after).then(|| Msg::SetCameraDetection(id.clone(), after))
}

#[cfg(test)]
mod tests {
    mod learned;

    use camdeck_config::model::{CameraConfig, Config, Layout};
    use camdeck_core::ids::{PresetKey, ProviderId};

    use super::*;
    use crate::detect::Detection;
    use crate::ui::theme::ThemeMode;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1))
    }

    fn state_with(cam: CameraDetection, enabled: bool) -> (AppState, DeviceId) {
        let id = DeviceId::lan("cam-1");
        let dir = crate::test_home::data_dir();
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            id.clone(),
            "Front",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        cfg.detection.enabled = enabled;
        cfg.detection.set_camera(&id, cam);
        (AppState::new(&dir, &cfg, Layout::default()), id)
    }

    fn objects() -> CameraDetection {
        CameraDetection {
            mode: DetectMode::Objects,
            ..CameraDetection::default()
        }
    }

    #[test]
    fn the_worker_is_needed_only_when_enabled_and_a_camera_is_on() {
        let id = DeviceId::lan("a");
        let mut cfg = DetectionConfig::default();
        assert!(!active(&cfg));
        cfg.set_camera(&id, objects());
        assert!(!active(&cfg), "global switch off");
        assert_eq!(mode_of(&cfg, &id), DetectMode::Off);
        cfg.enabled = true;
        assert!(active(&cfg));
        assert_eq!(mode_of(&cfg, &id), DetectMode::Objects);
        cfg.set_camera(&id, CameraDetection::default());
        assert!(!active(&cfg));
    }

    #[test]
    fn boxes_map_through_the_letterbox_and_the_zoom_crop() {
        let video = rect(100.0, 50.0, 500.0, 350.0);
        let r = NormRect::new(0.25, 0.5, 0.5, 1.0);
        assert_eq!(
            to_screen(r, video, TileZoom::default()),
            Some(rect(200.0, 200.0, 300.0, 350.0))
        );
        // 2× zoom on the centre shows 0.25..0.75 on both axes.
        let zoom = TileZoom {
            scale: 2.0,
            center: egui::vec2(0.5, 0.5),
        };
        assert_eq!(
            to_screen(NormRect::new(0.25, 0.25, 0.5, 0.5), video, zoom),
            Some(rect(100.0, 50.0, 300.0, 200.0))
        );
        // Partly outside the crop: clipped to the picture.
        assert_eq!(
            to_screen(NormRect::new(0.0, 0.0, 0.5, 0.5), video, zoom),
            Some(rect(100.0, 50.0, 300.0, 200.0))
        );
        // Entirely outside the crop.
        assert_eq!(
            to_screen(NormRect::new(0.0, 0.0, 0.2, 0.2), video, zoom),
            None
        );
    }

    #[test]
    fn notifications_are_throttled_per_camera_and_class() {
        let (a, b) = (DeviceId::lan("a"), DeviceId::lan("b"));
        let mut t = Throttle::default();
        assert!(t.allow(&a, Class::Person, 0.0));
        assert!(!t.allow(&a, Class::Person, 30.0));
        assert!(t.allow(&a, Class::Vehicle, 30.0));
        assert!(t.allow(&b, Class::Person, 30.0));
        assert!(t.allow(&a, Class::Person, NOTIFY_EVERY));
    }

    #[test]
    fn captions_show_the_confidence_except_for_motion() {
        let person = class_label(Class::Person);
        assert_eq!(caption(Class::Person, 0.874), format!("{person} 87%"));
        assert_eq!(caption(Class::Motion, 0.5), class_label(Class::Motion));
        assert_eq!(event_kind(Class::Animal), EventKind::Pet);
    }

    fn view(id: &DeviceId, kind: EventKind, at: SystemTime) -> AlarmView {
        AlarmView {
            id: AlarmId::new(format!("{at:?}")),
            device_id: id.clone(),
            camera_name: String::new(),
            kind,
            at,
            has_picture: false,
            read: false,
            detail: None,
        }
    }

    #[test]
    fn a_recent_camera_alarm_shows_then_fades() {
        let id = DeviceId::lan("a");
        let other = DeviceId::lan("b");
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let s = |n: f64| Duration::from_secs_f64(n);
        let alarms = vec![
            view(&id, EventKind::Person, t0),
            view(&id, EventKind::Motion, t0 - s(1.0)),
            view(&other, EventKind::Vehicle, t0),
        ];
        let started = t0 - s(60.0);
        let (kind, a) = recent_alarm(&alarms, &id, started, t0 + s(2.0)).unwrap();
        assert_eq!((kind, a), (&EventKind::Person, 1.0));
        let (_, a) = recent_alarm(&alarms, &id, started, t0 + s(ALARM_HOLD + 1.0)).unwrap();
        assert!((a - 0.5).abs() < 1e-6);
        assert!(recent_alarm(&alarms, &id, started, t0 + s(ALARM_HOLD + ALARM_FADE)).is_none());
        // A clock slightly ahead still shows.
        assert!(recent_alarm(&alarms, &id, started, t0 - s(1.0)).is_some());
        // History from before the start never shows.
        assert!(recent_alarm(&alarms, &id, t0 + s(1.0), t0 + s(2.0)).is_none());
    }

    #[test]
    fn camera_alarm_colours_follow_the_detection_colours() {
        let p = theme::palette();
        assert_eq!(alarm_color(p, &EventKind::Person), p.detect_person);
        assert_eq!(alarm_color(p, &EventKind::Pet), p.detect_animal);
        assert_eq!(alarm_color(p, &EventKind::Pir), p.detect_motion);
        assert_eq!(alarm_color(p, &EventKind::Smoke), p.warning);
    }

    #[test]
    fn poll_stops_the_worker_and_clears_boxes_when_nothing_needs_it() {
        let (st, id) = state_with(objects(), false);
        let mut d = DetectUi::default();
        let now = d.now();
        d.tracks.entry(id.clone()).or_default().update(
            &[Detection {
                rect: NormRect::new(0.1, 0.1, 0.2, 0.2),
                class: Class::Person,
                score: 0.9,
            }],
            now,
            0.5,
        );
        assert!(d.animating());
        assert!(d.poll(&st, &eframe::egui::Context::default()).is_empty());
        assert!(!d.animating());
        assert!(!d.running());
        assert_eq!(d.model_state(), ModelState::Idle);
    }

    #[test]
    fn the_menu_section_and_layers_render_in_both_themes() {
        let (st, id) = state_with(objects(), true);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut d = DetectUi::default();
        let now = d.now();
        d.tracks.entry(id.clone()).or_default().update(
            &[Detection {
                rect: NormRect::new(0.1, 0.1, 0.4, 0.5),
                class: Class::Vehicle,
                score: 0.6,
            }],
            now,
            0.5,
        );
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            theme::set_mode(mode);
            theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
                assert!(menu_section(ui, &st, &id).is_empty());
                assert!(settings_section(ui, &st, &Status::Running, None).is_empty());
                let tile = rect(0.0, 0.0, 320.0, 200.0);
                d.paint(
                    ui.painter(),
                    &st.settings.detection,
                    &id,
                    tile,
                    tile,
                    TileZoom::default(),
                );
                d.paint_problem(ui.painter(), &st.settings.detection, &id, tile, 40.0);
                assert!(
                    !paint_alarm(ui.painter(), &st, &id, tile, 40.0),
                    "detection is on"
                );
            });
        }
        theme::set_mode(ThemeMode::Dark);
    }

    fn cfg_with(enabled: bool, mode: DetectMode) -> DetectionConfig {
        let mut c = DetectionConfig {
            enabled,
            ..DetectionConfig::default()
        };
        c.set_camera(
            &DeviceId::lan("a"),
            CameraDetection {
                mode,
                ..CameraDetection::default()
            },
        );
        c
    }

    /// The owner's report: the global switch is on, no camera has a mode, and nothing happens
    /// and nothing says why.
    #[test]
    fn switched_on_without_a_camera_is_reported_as_such() {
        let idle = ModelState::Idle;
        let no_camera = cfg_with(true, DetectMode::Off);
        let s = status(&no_camera, 1, false, &idle, 0, 0.0);
        assert_eq!(s, Status::NoCamera);
        assert!(s.is_problem());
        assert_eq!(
            status(
                &cfg_with(false, DetectMode::Objects),
                1,
                false,
                &idle,
                0,
                0.0
            ),
            Status::Off
        );
    }

    /// No camera added at all is its own state: there is nothing to set to Objects, so the
    /// one-click button must not be offered and the text must say "add a camera".
    #[test]
    fn switched_on_with_no_camera_added_says_to_add_one() {
        let c = cfg_with(true, DetectMode::Off);
        let s = status(&c, 0, false, &ModelState::Idle, 0, 0.0);
        assert_eq!(s, Status::NoCameraAdded);
        assert!(!s.is_problem(), "nothing is broken yet");
        assert_ne!(s.text(), Status::NoCamera.text());
        // The master switch still wins.
        assert_eq!(
            status(
                &cfg_with(false, DetectMode::Off),
                0,
                false,
                &ModelState::Idle,
                0,
                0.0
            ),
            Status::Off
        );
    }

    #[test]
    fn status_follows_the_worker_and_the_model() {
        let c = cfg_with(true, DetectMode::Objects);
        let st = |m: &ModelState, n, w| status(&c, 1, false, m, n, w);
        assert_eq!(st(&ModelState::Idle, 0, 1.0), Status::Starting);
        assert_eq!(
            st(&ModelState::Idle, 0, NO_FRAMES_AFTER + 1.0),
            Status::NoFrames
        );
        assert_eq!(st(&ModelState::Ready, 3, 0.0), Status::Running);
        assert_eq!(
            st(&ModelState::Ready, 3, NO_FRAMES_AFTER + 1.0),
            Status::NoFrames,
            "running is not sticky: it stalls again when frames stop"
        );
        let missing = ModelState::Unavailable(LoadError::Missing);
        assert_eq!(st(&missing, 0, 0.0), Status::ModelMissing);
        let failed = ModelState::Unavailable(LoadError::Failed("bad".into()));
        assert_eq!(st(&failed, 5, 0.0), Status::ModelFailed);
        assert_eq!(
            status(&c, 1, true, &ModelState::Idle, 0, 0.0),
            Status::WorkerFailed
        );
        assert!(!Status::Running.is_problem() && !Status::Starting.is_problem());
        assert!(Status::NoFrames.is_problem() && Status::ModelMissing.is_problem());
    }

    #[test]
    fn each_status_has_its_own_text() {
        let all = [
            Status::Off,
            Status::NoCameraAdded,
            Status::NoCamera,
            Status::WorkerFailed,
            Status::Starting,
            Status::Running,
            Status::NoFrames,
            Status::ModelMissing,
            Status::ModelFailed,
        ];
        for (i, a) in all.iter().enumerate() {
            assert!(!a.text().is_empty());
            assert!(all[i + 1..].iter().all(|b| b.text() != a.text()), "{a:?}");
        }
    }

    /// The model messages must say that Motion still works, and must not carry the raw error
    /// (English, with a file path) into the UI.
    #[test]
    fn model_messages_say_motion_still_works_in_both_languages() {
        for lang in [i18n::Lang::En, i18n::Lang::Vi] {
            for key in [Key::DetectModelMissing, Key::DetectModelFailed] {
                let text = i18n::tr(lang, key);
                assert!(
                    text.contains(i18n::tr(lang, Key::DetectModeMotion)),
                    "{lang:?} {key:?}: {text}"
                );
                assert!(!text.contains('\\') && !text.contains(".onnx"), "{text}");
            }
        }
    }

    /// A manual clock for the time rules.
    #[derive(Clone, Default)]
    struct Clock(std::sync::Arc<std::sync::atomic::AtomicU64>);

    impl Clock {
        fn set(&self, secs: f64) {
            self.0
                .store(secs.to_bits(), std::sync::atomic::Ordering::Relaxed);
        }

        fn ui(&self) -> DetectUi {
            let c = self.clone();
            DetectUi::with_clock(Box::new(move || {
                f64::from_bits(c.0.load(std::sync::atomic::Ordering::Relaxed))
            }))
        }
    }

    fn motion() -> CameraDetection {
        CameraDetection {
            mode: DetectMode::Motion,
            ..CameraDetection::default()
        }
    }

    fn test_frame() -> DecodedFrame {
        let pool = camdeck_core::frame::BufPool::new(2);
        let (v, stride) = crate::detect::testutil::solid(64, 32, [9, 9, 9]);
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

    /// Waits for the worker to finish `n` frames; panics when it does not.
    fn wait_analysed(d: &DetectUi, n: u64) {
        camdeck_core::test_support::wait_until(
            &format!("the worker did not analyse {n} frame(s)"),
            Duration::from_secs(5),
            Duration::from_millis(5),
            || d.analysed() >= n,
        );
    }

    /// A detection UI with a worker that needs no model file, and one Motion camera.
    fn motion_ui(clock: &Clock) -> (DetectUi, AppState, DeviceId) {
        let (st, id) = state_with(motion(), true);
        let mut d = clock.ui();
        d.detector = Some(Detector::spawn(Box::new(|| Err(LoadError::Missing))).unwrap());
        (d, st, id)
    }

    #[test]
    fn a_moved_camera_is_not_analysed_until_the_picture_settles() {
        let clock = Clock::default();
        let (mut d, st, id) = motion_ui(&clock);
        let cfg = &st.settings.detection;
        let view = |moves| DetectView {
            moves,
            ..DetectView::default()
        };
        // The first frame ever is analysed at once, whatever the count.
        assert!(d.offer_in(cfg, false, &id, test_frame(), view(3)));
        wait_analysed(&d, 1);
        clock.set(1.0);
        assert!(d.offer_in(cfg, false, &id, test_frame(), view(3)));
        wait_analysed(&d, 2);
        // The camera moved: no frame for SETTLE_SECS.
        clock.set(2.0);
        assert!(!d.offer_in(cfg, false, &id, test_frame(), view(4)));
        clock.set(2.0 + SETTLE_SECS - 0.1);
        assert!(!d.offer_in(cfg, false, &id, test_frame(), view(4)));
        assert!(d.moves[&id].fresh, "still waiting for a new reference");
        clock.set(2.0 + SETTLE_SECS);
        assert!(d.offer_in(cfg, false, &id, test_frame(), view(4)));
        assert!(
            !d.moves[&id].fresh,
            "the new reference frame was handed over"
        );
        wait_analysed(&d, 3);
    }

    #[test]
    fn a_travelling_camera_gets_no_frames_and_the_first_after_arrival_is_a_new_reference() {
        let clock = Clock::default();
        let (mut d, st, id) = motion_ui(&clock);
        let cfg = &st.settings.detection;
        let on_view = |travelling| DetectView {
            moves: 1,
            travelling,
            ..DetectView::default()
        };
        assert!(d.offer_in(cfg, false, &id, test_frame(), on_view(false)));
        wait_analysed(&d, 1);
        // Sent to another preset: nothing is analysed for as long as it travels, however long.
        for t in 1..8 {
            clock.set(f64::from(t));
            assert!(!d.offer_in(cfg, false, &id, test_frame(), on_view(true)));
        }
        assert!(d.moves[&id].fresh);
        // Seen on the preset: the very next frame is analysed, as the new reference.
        clock.set(8.0);
        assert!(d.offer_in(cfg, false, &id, test_frame(), on_view(false)));
        assert!(!d.moves[&id].fresh);
        wait_analysed(&d, 2);
    }

    /// Owner bug (2026-12-09): a move the observer saw arrive at a preset must use the new area
    /// on the next frame, not after another [`SETTLE_SECS`].
    #[test]
    fn an_observed_arrival_uses_the_new_area_on_the_next_frame() {
        let clock = Clock::default();
        let (mut d, st, id) = motion_ui(&clock);
        let cfg = &st.settings.detection;
        assert!(d.offer_in(cfg, false, &id, test_frame(), DetectView::default()));
        wait_analysed(&d, 1);
        // A vendor-app move, seen resting on preset B: the count changes and it has arrived.
        clock.set(5.0);
        let arrived = DetectView {
            moves: 1,
            arrived: true,
            ..DetectView::default()
        };
        assert!(d.offer_in(cfg, false, &id, test_frame(), arrived.clone()));
        assert!(!d.moves[&id].fresh, "the first frame is the new reference");
        wait_analysed(&d, 2);
        // Peeper's own goto: the count changed when it was sent, the arrival comes 1.2 s later,
        // inside the settle time; the arrival ends the wait at once.
        clock.set(10.0);
        let travelling = DetectView {
            moves: 2,
            travelling: true,
            ..DetectView::default()
        };
        assert!(!d.offer_in(cfg, false, &id, test_frame(), travelling));
        clock.set(11.2);
        let here = DetectView {
            moves: 2,
            arrived: true,
            ..DetectView::default()
        };
        assert!(d.offer_in(cfg, false, &id, test_frame(), here));
        wait_analysed(&d, 3);
    }

    #[test]
    fn nothing_offered_is_never_a_stall() {
        let clock = Clock::default();
        let (mut d, st, _) = motion_ui(&clock);
        for t in 0..60 {
            clock.set(f64::from(t));
            d.poll(&st, &eframe::egui::Context::default());
        }
        assert_eq!(d.status(&st.settings.detection, 1), Status::Starting);
        assert_eq!(d.warnings, 0);
    }

    /// The 10 s rule: frames were offered, one was analysed, then none for longer than
    /// `NO_FRAMES_AFTER` seconds. Warns once; a new frame clears it.
    #[test]
    fn no_new_frame_for_ten_seconds_is_a_stall_and_warns_once() {
        let clock = Clock::default();
        let (mut d, st, id) = motion_ui(&clock);
        let cfg = &st.settings.detection;
        d.offer(cfg, false, &id, test_frame());
        wait_analysed(&d, 1);
        d.poll(&st, &eframe::egui::Context::default());
        assert_eq!(d.status(cfg, 1), Status::Running);
        // One poll a second, as the UI does while detection runs.
        for t in 1..=10 {
            clock.set(f64::from(t));
            d.poll(&st, &eframe::egui::Context::default());
        }
        assert_eq!(
            d.status(cfg, 1),
            Status::Running,
            "10 s is not yet more than 10 s"
        );
        assert_eq!(d.warnings, 0);
        clock.set(11.0);
        d.poll(&st, &eframe::egui::Context::default());
        assert_eq!(d.status(cfg, 1), Status::NoFrames);
        assert_eq!(d.warnings, 1);
        // Further polls stay silent.
        for t in 12..=20 {
            clock.set(f64::from(t));
            d.poll(&st, &eframe::egui::Context::default());
        }
        assert_eq!(d.warnings, 1, "warned once, not once per frame");
        // A new frame is progress again.
        d.offer(cfg, false, &id, test_frame());
        wait_analysed(&d, 2);
        clock.set(21.0);
        d.poll(&st, &eframe::egui::Context::default());
        assert_eq!(d.status(cfg, 1), Status::Running);
        assert_eq!(d.warnings, 1);
    }

    /// A window that was not drawn for a while (minimized) is not a stall.
    #[test]
    fn a_long_gap_between_polls_is_not_a_stall() {
        let clock = Clock::default();
        let (mut d, st, id) = motion_ui(&clock);
        let cfg = &st.settings.detection;
        d.offer(cfg, false, &id, test_frame());
        wait_analysed(&d, 1);
        d.poll(&st, &eframe::egui::Context::default());
        clock.set(300.0);
        d.poll(&st, &eframe::egui::Context::default());
        assert_eq!(d.status(cfg, 1), Status::Running);
        assert_eq!(d.warnings, 0);
    }

    /// Restores the default test language even when an assertion panics.
    struct RestoreVi;

    impl Drop for RestoreVi {
        fn drop(&mut self) {
            i18n::set_lang(i18n::Lang::Vi);
        }
    }

    /// Picking another device in Settings restarts the worker, so the model is loaded again for
    /// the new choice; the same device keeps the worker.
    #[test]
    fn a_new_detection_device_restarts_the_worker_and_the_same_one_keeps_it() {
        let clock = Clock::default();
        let (mut d, mut st, id) = motion_ui(&clock);
        d.poll(&st, &eframe::egui::Context::default());
        assert!(d.running(), "the unchanged device keeps the worker");
        st.settings.detection.device = DetectDevice::Cpu;
        d.poll(&st, &eframe::egui::Context::default());
        assert!(!d.running(), "the worker was stopped for the new device");
        assert_eq!(d.progress, None);
        d.offer(&st.settings.detection, st.settings.eco, &id, test_frame());
        assert!(d.running(), "the next frame starts a worker");
        assert_eq!(d.device, DetectDevice::Cpu);
        d.poll(&st, &eframe::egui::Context::default());
        assert!(d.running());
    }

    /// ADR-0034: Eco loads the model on the CPU when the device is Auto, so the Windows ML engine
    /// is never built; turning Eco off or on restarts the worker once for the new device.
    #[test]
    fn eco_runs_an_auto_device_on_the_cpu_and_toggling_it_restarts_the_worker() {
        let clock = Clock::default();
        let (mut d, mut st, id) = motion_ui(&clock);
        assert_eq!(st.settings.detection.device, DetectDevice::Auto);
        d.poll(&st, &eframe::egui::Context::default());
        d.offer(&st.settings.detection, st.settings.eco, &id, test_frame());
        assert!(d.running());
        assert_eq!(d.device, DetectDevice::Auto, "Eco off: Auto");
        st.settings.eco = true;
        d.poll(&st, &eframe::egui::Context::default());
        assert!(
            !d.running(),
            "Eco on stops the worker that may hold the GPU"
        );
        d.offer(&st.settings.detection, st.settings.eco, &id, test_frame());
        assert!(d.running());
        assert_eq!(d.device, DetectDevice::Cpu, "Eco on: the CPU");
        d.poll(&st, &eframe::egui::Context::default());
        assert!(d.running(), "the same Eco state keeps the worker");
        assert_eq!(
            st.settings.detection.device,
            DetectDevice::Auto,
            "the saved choice is kept"
        );
        st.settings.eco = false;
        d.poll(&st, &eframe::egui::Context::default());
        assert!(!d.running(), "Eco off restarts for the saved device");
        d.offer(&st.settings.detection, st.settings.eco, &id, test_frame());
        assert_eq!(d.device, DetectDevice::Auto);
    }

    /// The hidden Eco window offers frames before its first `poll` (`grid::background`), so a
    /// fresh `DetectUi` must not start an Auto worker, which loads the GPU model and sets the
    /// crash marker.
    #[test]
    fn an_offer_before_the_first_poll_starts_the_eco_device() {
        let clock = Clock::default();
        let (st, id) = state_with(motion(), true);
        assert_eq!(st.settings.detection.device, DetectDevice::Auto);
        let mut d = clock.ui();
        d.offer(&st.settings.detection, true, &id, test_frame());
        assert!(d.running());
        assert_eq!(d.device, DetectDevice::Cpu);
        let mut plain = clock.ui();
        plain.offer(&st.settings.detection, false, &id, test_frame());
        assert_eq!(plain.device, DetectDevice::Auto, "Eco off keeps Auto");
    }

    /// ADR-0030: a marker left by a crash survives the start and the same setting, and goes when
    /// the user picks another device.
    #[test]
    fn the_crash_marker_survives_a_start_and_goes_when_the_device_setting_changes() {
        let clock = Clock::default();
        let (mut d, mut st, _id) = motion_ui(&clock);
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("detect-gpu-loading.marker");
        std::fs::write(&marker, b"x").unwrap();
        st.settings.detect_gpu_marker = marker.clone();
        d.poll(&st, &eframe::egui::Context::default());
        d.poll(&st, &eframe::egui::Context::default());
        assert!(marker.exists(), "the same setting keeps the marker");
        st.settings.detection.device = DetectDevice::Gpu;
        d.poll(&st, &eframe::egui::Context::default());
        assert!(!marker.exists(), "picking a device asks for a new try");
    }

    /// A UI whose worker is inside a slow model load (`load_ms`), with that load already begun.
    fn ui_in_a_slow_load(clock: &Clock, load_ms: u64) -> (DetectUi, AppState) {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        let (st, id) = state_with(motion(), true);
        let started = Arc::new(AtomicBool::new(false));
        let s = Arc::clone(&started);
        let mut det = Detector::spawn(Box::new(move || {
            s.store(true, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(load_ms));
            Err(LoadError::Missing)
        }))
        .unwrap();
        let lim = Limits::from(&st.settings.detection);
        assert!(det.offer(&id, test_frame(), DetectMode::Objects, 0.5, &lim, 0.0));
        camdeck_core::test_support::wait_until(
            "the load never started",
            Duration::from_secs(2),
            Duration::from_millis(2),
            || started.load(Ordering::SeqCst),
        );
        let mut d = clock.ui();
        d.detector = Some(det);
        (d, st)
    }

    /// ADR-0030: the UI thread never sits through a model load or a frame when the device
    /// changes or detection is switched off.
    #[test]
    fn changing_the_device_or_switching_off_does_not_wait_for_the_worker() {
        let clock = Clock::default();
        let (mut d, mut st) = ui_in_a_slow_load(&clock, 600);
        let t = Instant::now();
        st.settings.detection.device = DetectDevice::Cpu;
        d.poll(&st, &eframe::egui::Context::default());
        assert!(!d.running());
        assert!(
            t.elapsed() < Duration::from_millis(150),
            "{:?}",
            t.elapsed()
        );

        let (mut d, mut st) = ui_in_a_slow_load(&clock, 600);
        let t = Instant::now();
        st.settings.detection.enabled = false;
        d.poll(&st, &eframe::egui::Context::default());
        assert!(!d.running());
        assert!(
            t.elapsed() < Duration::from_millis(150),
            "{:?}",
            t.elapsed()
        );
    }

    /// At exit the wait is bounded: a worker deep in a load is left behind.
    #[test]
    fn the_exit_wait_is_bounded_and_stops_the_worker() {
        let clock = Clock::default();
        let (mut d, _st) = ui_in_a_slow_load(&clock, 3000);
        let t = Instant::now();
        d.shutdown();
        assert!(!d.running());
        assert!(
            t.elapsed() < Duration::from_millis(1500),
            "{:?}",
            t.elapsed()
        );
        // Nothing to stop: a second call, or one before any worker, is harmless.
        d.shutdown();
        DetectUi::default().shutdown();
    }

    #[test]
    fn the_backend_is_known_only_once_the_model_is_loaded() {
        let clock = Clock::default();
        let (mut d, st, id) = motion_ui(&clock);
        assert_eq!(d.backend(), None, "no model yet");
        assert_eq!(DetectUi::default().backend(), None, "no worker");
        // A Motion camera never loads the model.
        d.offer(&st.settings.detection, st.settings.eco, &id, test_frame());
        wait_analysed(&d, 1);
        assert_eq!(d.backend(), None);
    }

    #[test]
    fn the_backend_text_says_why_a_gpu_choice_runs_on_the_cpu() {
        let _restore = RestoreVi;
        i18n::set_lang(i18n::Lang::En);
        use DetectDevice::{Auto, Cpu, Gpu};
        assert_eq!(backend_text(Auto, Backend::Gpu, false), "GPU (DirectML)");
        assert_eq!(backend_text(Gpu, Backend::Gpu, false), "GPU (DirectML)");
        assert_eq!(backend_text(Cpu, Backend::Cpu, false), "CPU");
        assert_eq!(
            backend_text(Auto, Backend::Cpu, false),
            "CPU (GPU unavailable)"
        );
        assert_eq!(
            backend_text(Gpu, Backend::Cpu, false),
            "CPU (GPU unavailable)"
        );
        i18n::set_lang(i18n::Lang::Vi);
        assert_eq!(
            backend_text(Auto, Backend::Cpu, false),
            "CPU (không dùng được GPU)"
        );
    }

    /// Eco runs Auto on the CPU on purpose, so the status must not say the GPU is unavailable.
    #[test]
    fn eco_says_the_cpu_is_chosen_not_that_the_gpu_failed() {
        let _restore = RestoreVi;
        use DetectDevice::{Auto, Cpu, Gpu};
        i18n::set_lang(i18n::Lang::En);
        assert_eq!(backend_text(Auto, Backend::Cpu, true), "CPU (Eco)");
        let line = status_line(&Status::Running, Auto, Some(Backend::Cpu), true);
        assert_eq!(
            line,
            format!("{} Device: CPU (Eco)", Status::Running.text())
        );
        // An explicit choice keeps its own wording, and a GPU engine is always called a GPU.
        assert_eq!(backend_text(Cpu, Backend::Cpu, true), "CPU");
        assert_eq!(
            backend_text(Gpu, Backend::Cpu, true),
            "CPU (GPU unavailable)"
        );
        assert_eq!(backend_text(Auto, Backend::Gpu, true), "GPU (DirectML)");
        i18n::set_lang(i18n::Lang::Vi);
        assert_eq!(
            backend_text(Auto, Backend::Cpu, true),
            "CPU (chế độ tiết kiệm)"
        );
    }

    #[test]
    fn the_status_line_names_the_device_only_while_detection_works() {
        let _restore = RestoreVi;
        i18n::set_lang(i18n::Lang::En);
        let line = status_line(
            &Status::Running,
            DetectDevice::Auto,
            Some(Backend::Gpu),
            false,
        );
        assert_eq!(
            line,
            format!("{} Device: GPU (DirectML)", Status::Running.text())
        );
        // Without a loaded model, or when something is wrong, it is the plain sentence.
        assert_eq!(
            status_line(&Status::Running, DetectDevice::Auto, None, false),
            Status::Running.text()
        );
        assert_eq!(
            status_line(
                &Status::ModelFailed,
                DetectDevice::Auto,
                Some(Backend::Cpu),
                false
            ),
            Status::ModelFailed.text()
        );
        assert_eq!(
            status_line(&Status::Off, DetectDevice::Auto, Some(Backend::Cpu), false),
            Status::Off.text()
        );
    }

    /// Slow-opening streams: the wait counts from the first offered frame, not from switching
    /// detection on.
    #[test]
    fn the_wait_starts_at_the_first_offered_frame() {
        let clock = Clock::default();
        let (mut d, st, id) = motion_ui(&clock);
        let cfg = &st.settings.detection;
        for t in 0..30 {
            clock.set(f64::from(t));
            d.poll(&st, &eframe::egui::Context::default());
        }
        assert_eq!(d.status(cfg, 1), Status::Starting, "no stream yet");
        d.offer(cfg, false, &id, test_frame());
        wait_analysed(&d, 1);
        assert_eq!(d.status(cfg, 1), Status::Running);
        assert_eq!(d.warnings, 0);
    }

    #[test]
    fn polling_an_idle_switch_logs_the_status_once() {
        let (mut st, id) = state_with(CameraDetection::default(), true);
        let mut d = DetectUi::default();
        assert_eq!(d.logged, Status::Off);
        d.poll(&st, &eframe::egui::Context::default());
        assert_eq!(d.status(&st.settings.detection, 1), Status::NoCamera);
        assert_eq!(d.logged, Status::NoCamera);
        assert_eq!(d.warnings, 1);
        // A second poll with nothing changed stays silent.
        d.poll(&st, &eframe::egui::Context::default());
        d.poll(&st, &eframe::egui::Context::default());
        assert_eq!(d.warnings, 1, "once, not once per frame");
        // Switching a camera on clears the problem.
        st.settings.detection.set_camera(&id, objects());
        d.poll(&st, &eframe::egui::Context::default());
        assert_eq!(d.logged, Status::Starting);
        assert_eq!(d.status(&st.settings.detection, 1), Status::Starting);
        // Switching it off and on again logs afresh.
        st.settings
            .detection
            .set_camera(&id, CameraDetection::default());
        d.poll(&st, &eframe::egui::Context::default());
        assert_eq!(d.warnings, 2);
        st.settings.detection.enabled = false;
        d.poll(&st, &eframe::egui::Context::default());
        assert_eq!(d.logged, Status::Off);
        st.settings.detection.enabled = true;
        d.poll(&st, &eframe::egui::Context::default());
        assert_eq!(d.warnings, 3, "off then on logs again");
    }

    /// With no camera added the status is not a warning and is not logged as one.
    #[test]
    fn no_camera_added_is_not_logged_as_a_warning() {
        let (mut st, _) = state_with(CameraDetection::default(), true);
        st.cameras.clear();
        let mut d = DetectUi::default();
        d.poll(&st, &eframe::egui::Context::default());
        assert_eq!(d.status(&st.settings.detection, 0), Status::NoCameraAdded);
        assert_eq!(d.warnings, 0);
    }

    #[test]
    fn poll_feeds_pending_story_at_worker_time_and_schedules_its_expiry() {
        let _turn = crate::story::tests::serial();
        let (mut state, id) = state_with(objects(), true);
        state.settings.detection.story_tracking = true;
        let mut detect = DetectUi::default();
        let device = state.settings.detection.device_for(false);
        detect.detector =
            Some(Detector::spawn(file_loader(device, None)).expect("detector worker starts"));
        detect.device = device;
        let ctx = egui::Context::default();

        let made_at = Instant::now() - camdeck_sitemap::RETENTION + Duration::from_secs(3);
        detect
            .detector
            .as_ref()
            .expect("poll starts the active detector")
            .push_outcome_for_test(crate::detect::worker::Outcome {
                id,
                at: made_at,
                mode: DetectMode::Objects,
                detections: Vec::new(),
                preview: None,
                scene_jump: false,
                story: Some(crate::story::Feed::default()),
            });

        let delays = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded = std::sync::Arc::clone(&delays);
        ctx.set_request_repaint_callback(move |info| recorded.lock().unwrap().push(info.delay));
        crate::ui::story_tick::advance_story(&state, &mut detect, &ctx, Instant::now());
        let pending_delay = delays
            .lock()
            .unwrap()
            .first()
            .copied()
            .expect("advance_story schedules the pending outcome before poll drains it");
        assert!(
            pending_delay > Duration::from_millis(1) && pending_delay <= Duration::from_secs(3),
            "pending outcome expiry is an independent wake-up: {pending_delay:?}"
        );

        detect.poll(&state, &ctx);

        let delay = *delays
            .lock()
            .unwrap()
            .last()
            .expect("poll scheduled the fed item");
        assert!(
            delay > Duration::from_millis(1) && delay <= Duration::from_secs(3),
            "worker timestamp determines the fed item's wake-up, not poll time: {delay:?}"
        );
        detect.shutdown();
    }

    #[test]
    fn poll_does_not_rewind_hub_for_a_delayed_worker_outcome() {
        let _turn = crate::story::tests::serial();
        let (mut state, id) = state_with(objects(), true);
        state.settings.detection.story_tracking = true;
        let mut detect = DetectUi::default();
        let device = state.settings.detection.device_for(false);
        detect.detector =
            Some(Detector::spawn(file_loader(device, None)).expect("detector worker starts"));
        detect.device = device;
        let newest = Instant::now();
        detect
            .story()
            .feed(&state, &id, crate::story::Feed::default(), newest);
        detect
            .detector
            .as_ref()
            .expect("detector worker is installed")
            .push_outcome_for_test(crate::detect::worker::Outcome {
                id,
                at: newest - camdeck_sitemap::RETENTION + Duration::from_secs(3),
                mode: DetectMode::Objects,
                detections: Vec::new(),
                preview: None,
                scene_jump: false,
                story: Some(crate::story::Feed::default()),
            });

        detect.poll(&state, &egui::Context::default());

        let now = Instant::now();
        let delay = detect
            .story()
            .next_expiry(now)
            .expect("the newer camera record remains retained");
        assert!(
            delay > camdeck_sitemap::RETENTION - Duration::from_secs(1)
                && delay <= camdeck_sitemap::RETENTION,
            "an older result cannot rewind or extend the newer camera lifetime: {delay:?}"
        );
        detect.shutdown();
    }

    #[test]
    fn a_missing_model_shows_on_objects_tiles_only() {
        let a = DeviceId::lan("a");
        let b = DeviceId::lan("b");
        let c = DeviceId::lan("c");
        let mut cfg = DetectionConfig {
            enabled: true,
            ..DetectionConfig::default()
        };
        cfg.set_camera(&a, objects());
        cfg.set_camera(
            &b,
            CameraDetection {
                mode: DetectMode::Motion,
                ..CameraDetection::default()
            },
        );
        let mut d = DetectUi::default();
        assert_eq!(d.tile_problem(&cfg, &a), None, "nothing known yet");
        let mut det = Detector::spawn(Box::new(|| Err(LoadError::Missing))).unwrap();
        let lim = Limits::from(&cfg);
        assert!(det.offer(&a, test_frame(), DetectMode::Objects, 0.5, &lim, 0.0));
        camdeck_core::test_support::wait_until(
            "the worker did not finish the frame",
            Duration::from_secs(5),
            Duration::from_millis(5),
            || !det.take().is_empty(),
        );
        d.detector = Some(det);
        assert_eq!(d.tile_problem(&cfg, &a), Some(TileProblem::Model));
        assert_eq!(d.tile_problem(&cfg, &b), None, "motion needs no model");
        assert_eq!(d.tile_problem(&cfg, &c), None, "camera is off");
        cfg.enabled = false;
        assert_eq!(d.tile_problem(&cfg, &a), None, "switch is off");
        d.spawn_failed = true;
        cfg.enabled = true;
        assert_eq!(d.tile_problem(&cfg, &b), Some(TileProblem::WorkerFailed));
    }

    /// `max_cameras` turns the extra cameras away without a word; each one now says so on its
    /// own tile, and the cap is part of the text.
    #[test]
    fn a_camera_the_limit_turned_away_says_so_on_its_tile() {
        let (a, b) = (DeviceId::lan("a"), DeviceId::lan("b"));
        let mut cfg = DetectionConfig {
            enabled: true,
            max_cameras: 1,
            ..DetectionConfig::default()
        };
        cfg.set_camera(&a, motion());
        cfg.set_camera(&b, motion());
        let clock = Clock::default();
        let mut d = clock.ui();
        d.detector = Some(Detector::spawn(Box::new(|| Err(LoadError::Missing))).unwrap());
        d.offer(&cfg, false, &a, test_frame());
        d.offer(&cfg, false, &b, test_frame());
        assert_eq!(d.tile_problem(&cfg, &a), None, "a has the slot");
        assert_eq!(d.tile_problem(&cfg, &b), Some(TileProblem::Limit(1)));
        assert!(TileProblem::Limit(1).text().contains('1'));
        // Switching the camera off, or detection off, clears it.
        cfg.set_camera(&b, CameraDetection::default());
        assert_eq!(d.tile_problem(&cfg, &b), None);
        cfg.set_camera(&b, motion());
        cfg.enabled = false;
        assert_eq!(d.tile_problem(&cfg, &b), None);
    }

    #[test]
    fn the_limit_note_counts_only_cameras_that_are_on() {
        let ids: Vec<DeviceId> = ["a", "b", "c"].into_iter().map(DeviceId::lan).collect();
        let mut cfg = DetectionConfig {
            enabled: true,
            max_cameras: 2,
            ..DetectionConfig::default()
        };
        assert_eq!(over_limit(&cfg, &ids), None, "all off");
        cfg.set_camera(&ids[0], motion());
        cfg.set_camera(&ids[1], objects());
        assert_eq!(over_limit(&cfg, &ids), None, "at the cap, not over");
        cfg.set_camera(&ids[2], motion());
        assert_eq!(over_limit(&cfg, &ids), Some((3, 2)));
        cfg.enabled = false;
        assert_eq!(over_limit(&cfg, &ids), None, "switch is off");
    }

    /// `n` cameras named `cam-0..`, with detection on.
    fn state_with_cameras(n: usize) -> (AppState, Vec<DeviceId>) {
        let dir = crate::test_home::data_dir();
        let mut cfg = Config::default();
        let ids: Vec<DeviceId> = (0..n).map(|i| DeviceId::lan(&format!("cam-{i}"))).collect();
        for id in &ids {
            cfg.camera.push(CameraConfig::new(
                id.clone(),
                "Cam",
                ProviderId::lan(),
                PresetKey::new("generic"),
                "192.0.2.10",
            ));
        }
        cfg.detection.enabled = true;
        (AppState::new(&dir, &cfg, Layout::default()), ids)
    }

    /// The button's messages go through the real reducer: one click is one save, every camera
    /// ends up on Objects, the person/vehicle/animal choices stay, and it survives a reload.
    #[test]
    fn the_one_click_fix_saves_once_keeps_class_choices_and_survives_a_reload() {
        use crate::state::{Effect, update};
        let (mut st, ids) = state_with_cameras(3);
        let kept = CameraDetection {
            vehicle: false,
            ..CameraDetection::default()
        };
        st.settings.detection.set_camera(&ids[0], kept);
        let msgs = all_cameras(&st);
        assert_eq!(msgs.len(), 1, "one message, not one per camera");
        let mut effects = Vec::new();
        for m in msgs {
            effects.extend(update(&mut st, m));
        }
        assert!(
            matches!(effects.as_slice(), [Effect::SaveConfig]),
            "one save (which also syncs the LAN), got {} effects",
            effects.len()
        );
        for id in &ids {
            assert_eq!(st.settings.detection.camera(id).mode, DetectMode::Objects);
        }
        assert!(!st.settings.detection.camera(&ids[0]).vehicle, "class kept");
        assert!(st.settings.detection.camera(&ids[1]).vehicle);
        let dir = crate::test_home::data_dir();
        let back = AppState::new(&dir, &st.to_config(), Layout::default());
        assert_eq!(back.settings.detection, st.settings.detection);
        // Pressing it again changes nothing, so nothing is saved.
        let again = all_cameras(&st);
        let fx: Vec<_> = again.into_iter().flat_map(|m| update(&mut st, m)).collect();
        assert!(fx.is_empty());
    }

    #[test]
    fn the_one_click_fix_does_nothing_without_a_camera() {
        let (st, _) = state_with_cameras(0);
        assert!(all_cameras(&st).is_empty());
    }

    #[test]
    fn the_settings_page_shows_every_status_without_changing_anything() {
        let (st, _) = state_with_cameras(1);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        for s in [
            Status::Off,
            Status::NoCameraAdded,
            Status::NoCamera,
            Status::WorkerFailed,
            Status::Starting,
            Status::Running,
            Status::NoFrames,
            Status::ModelMissing,
            Status::ModelFailed,
        ] {
            theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
                assert!(settings_section(ui, &st, &s, None).is_empty(), "{s:?}");
            });
        }
    }

    /// With more cameras on than `max_cameras`, the page renders (with its note) and still
    /// changes nothing by itself.
    #[test]
    fn the_settings_page_renders_the_limit_note() {
        let (mut st, ids) = state_with_cameras(3);
        st.settings.detection.max_cameras = 1;
        for id in &ids {
            st.settings.detection.set_camera(id, motion());
        }
        assert_eq!(
            over_limit(&st.settings.detection, &ids),
            Some((3, 1)),
            "the note is due"
        );
        let ctx = egui::Context::default();
        theme::install(&ctx);
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            assert!(settings_section(ui, &st, &Status::Running, None).is_empty());
        });
    }

    #[test]
    fn a_menu_change_becomes_one_camera_message() {
        let id = DeviceId::lan("a");
        let before = CameraDetection::default();
        assert!(changed(&id, before, before).is_none());
        let after = objects();
        assert!(matches!(
            changed(&id, before, after),
            Some(Msg::SetCameraDetection(m, c)) if m == id && c == after
        ));
    }

    /// How long the frame that paints camera `id` asks to wait before the next one.
    fn repaint_delay(ctx: &egui::Context, d: &DetectUi, st: &AppState, id: &DeviceId) -> Duration {
        let tile = rect(0.0, 0.0, 320.0, 200.0);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            d.paint(
                ui.painter(),
                &st.settings.detection,
                id,
                tile,
                tile,
                TileZoom::default(),
            );
        });
        out.textures_delta.clear();
        out.viewport_output[&egui::ViewportId::ROOT].repaint_delay
    }

    fn person_at(x: f32) -> Detection {
        Detection {
            rect: NormRect::new(x, 0.1, x + 0.2, 0.5),
            class: Class::Person,
            score: 0.9,
        }
    }

    /// A gliding or fading box asks for a redraw within a frame; a box held still, or no box at
    /// all, asks for nothing of its own.
    #[test]
    fn the_tile_repaints_only_while_a_box_glides_or_fades() {
        let (st, id) = state_with(objects(), true);
        let clock = Clock::default();
        let mut d = clock.ui();
        let idle = Duration::MAX;
        // The first frames ask for an immediate repaint of their own; let them settle.
        let ctx = egui::Context::default();
        theme::install(&ctx);
        clock.set(0.0);
        for _ in 0..6 {
            repaint_delay(&ctx, &d, &st, &id);
        }
        assert_eq!(repaint_delay(&ctx, &d, &st, &id), idle, "no boxes");
        d.tracks
            .entry(id.clone())
            .or_default()
            .update(&[person_at(0.1)], 0.0, 0.2);
        clock.set(0.3);
        assert_eq!(
            repaint_delay(&ctx, &d, &st, &id),
            idle,
            "a held box sits still"
        );
        // The object moves: the box glides for one interval.
        d.tracks
            .entry(id.clone())
            .or_default()
            .update(&[person_at(0.22)], 0.3, 0.2);
        clock.set(0.4);
        assert!(
            repaint_delay(&ctx, &d, &st, &id) <= REPAINT_WHILE_MOVING,
            "gliding"
        );
        clock.set(0.55);
        assert_eq!(repaint_delay(&ctx, &d, &st, &id), idle, "arrived");
        // Past the hold (0.6 s at this speed) it fades.
        clock.set(0.3 + 0.6 + 0.1);
        assert!(
            repaint_delay(&ctx, &d, &st, &id) <= REPAINT_WHILE_MOVING,
            "fading"
        );
        // Gone: nothing left to draw, and the grid stops its own tick too.
        clock.set(5.0);
        assert_eq!(repaint_delay(&ctx, &d, &st, &id), idle, "faded away");
        if let Some(t) = d.tracks.get_mut(&id) {
            t.prune(5.0);
        }
        d.tracks.retain(|_, t| !t.is_empty());
        assert!(!d.animating());
    }

    #[test]
    fn eco_drops_the_analysis_to_saver_and_the_box_redraw_to_the_eco_interval() {
        let (mut st, id) = state_with(objects(), true);
        st.settings.detection.set_speed(DetectSpeed::Realtime);
        let clock = Clock::default();
        let mut d = clock.ui();
        let cfg = &st.settings.detection;
        // Eco off: the saved Real-time pair.
        assert_eq!(d.limits(cfg), Limits::from(cfg));
        assert_eq!(d.limits(cfg).fps, 10.0);
        // Eco on (learned from the state at the next `poll`): the Saver pair.
        st.settings.eco = true;
        d.poll(&st, &eframe::egui::Context::default());
        let l = d.limits(&st.settings.detection);
        assert_eq!((l.fps, l.budget_fps), (2.0, 8.0));
        assert_eq!(st.settings.detection.fps, 10.0, "the saved speed is kept");
        // A gliding box asks for the next frame after the Eco interval, not 16 ms.
        let ctx = egui::Context::default();
        theme::install(&ctx);
        clock.set(0.0);
        for _ in 0..6 {
            repaint_delay(&ctx, &d, &st, &id);
        }
        d.tracks
            .entry(id.clone())
            .or_default()
            .update(&[person_at(0.1)], 0.0, 0.5);
        d.tracks
            .entry(id.clone())
            .or_default()
            .update(&[person_at(0.22)], 0.3, 0.5);
        clock.set(0.4);
        let wait = repaint_delay(&ctx, &d, &st, &id);
        assert!(
            wait > REPAINT_WHILE_MOVING && wait <= crate::eco::REPAINT_INTERVAL,
            "{wait:?}"
        );
        // Eco off again: back to a redraw every frame.
        st.settings.eco = false;
        d.poll(&st, &eframe::egui::Context::default());
        assert!(repaint_delay(&ctx, &d, &st, &id) <= REPAINT_WHILE_MOVING);
    }

    /// The rectangle outlines painted by `draw` in `mode`: corner radius and stroke colour.
    fn painted_outlines(
        mode: ThemeMode,
        draw: impl FnOnce(&egui::Painter),
    ) -> Vec<(egui::CornerRadius, egui::Color32)> {
        fn walk(shape: &egui::Shape, v: &mut Vec<(egui::CornerRadius, egui::Color32)>) {
            match shape {
                egui::Shape::Rect(r) if r.stroke.width > 0.0 => {
                    v.push((r.corner_radius, r.stroke.color));
                }
                egui::Shape::Vec(list) => list.iter().for_each(|s| walk(s, v)),
                _ => {}
            }
        }
        let ctx = egui::Context::default();
        theme::install(&ctx);
        theme::set_mode(mode);
        let mut draw = Some(draw);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            if let Some(draw) = draw.take() {
                draw(ui.painter());
            }
        });
        theme::set_mode(ThemeMode::Dark);
        out.textures_delta.clear();
        let mut v = Vec::new();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut v));
        v
    }

    #[test]
    fn the_highlight_border_follows_the_tile_corner_radius() {
        let (st, id) = state_with(objects(), true);
        let mut d = DetectUi::default();
        let now = d.now();
        d.tracks
            .entry(id.clone())
            .or_default()
            .update(&[person_at(0.1)], now, 0.5);
        let tile = rect(0.0, 0.0, 320.0, 200.0);
        let outlines = painted_outlines(ThemeMode::Light, |painter| {
            d.paint(
                painter,
                &st.settings.detection,
                &id,
                tile,
                tile,
                TileZoom::default(),
            );
        });
        let tile_radius = egui::CornerRadius::same(theme::radius::TILE);
        assert!(
            outlines.iter().any(|(r, _)| *r == tile_radius),
            "no TILE-radius border in {outlines:?}"
        );
        assert!(
            outlines.iter().all(|(r, _)| r.nw != 4),
            "the old 4 px radius is still painted: {outlines:?}"
        );
    }

    #[test]
    fn the_problem_badge_over_video_uses_the_dark_palette_in_light_mode() {
        let (st, id) = state_with(objects(), true);
        let d = DetectUi {
            spawn_failed: true,
            ..DetectUi::default()
        };
        let tile = rect(0.0, 0.0, 320.0, 200.0);
        let outlines = painted_outlines(ThemeMode::Light, |painter| {
            d.paint_problem(painter, &st.settings.detection, &id, tile, 40.0);
        });
        assert_eq!(
            outlines.first().map(|o| o.1),
            Some(theme::dark().warning),
            "{outlines:?}"
        );
    }

    #[test]
    fn the_alarm_border_over_video_uses_the_dark_palette_in_light_mode() {
        let (mut st, id) = state_with(CameraDetection::default(), true);
        let now = SystemTime::now();
        st.started_at = now - Duration::from_secs(60);
        st.notifications
            .alarms
            .push(view(&id, EventKind::Smoke, now));
        let tile = rect(0.0, 0.0, 320.0, 200.0);
        let outlines = painted_outlines(ThemeMode::Light, |painter| {
            assert!(paint_alarm(painter, &st, &id, tile, 40.0));
        });
        assert!(
            outlines.iter().all(|(_, c)| *c == theme::dark().warning),
            "{outlines:?}"
        );
        assert!(!outlines.is_empty());
    }

    /// Every text galley painted this frame, with its on-screen rectangle.
    fn painted_texts(out: &egui::FullOutput) -> Vec<(String, Rect)> {
        fn walk(shape: &egui::Shape, v: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(t) => v.push((
                    t.galley.text().to_owned(),
                    t.galley.rect.translate(t.pos.to_vec2()),
                )),
                egui::Shape::Vec(list) => list.iter().for_each(|s| walk(s, v)),
                _ => {}
            }
        }
        let mut v = Vec::new();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut v));
        v
    }

    /// Clicks the radio with this label in the real Settings section, after a few frames so the
    /// layout has settled, and returns the messages the click produced.
    fn click_speed(st: &AppState, label: &str) -> Vec<Msg> {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let frame = |input: egui::RawInput| {
            let mut msgs = Vec::new();
            let mut out = ctx.run_ui(input, |ui| {
                msgs = settings_section(ui, st, &Status::Running, None);
            });
            out.textures_delta.clear();
            (msgs, painted_texts(&out))
        };
        let mut texts = Vec::new();
        for _ in 0..6 {
            texts = frame(egui::RawInput::default()).1;
        }
        let at = texts
            .iter()
            .find(|(t, _)| t == label)
            .unwrap_or_else(|| panic!("{label:?} not painted"))
            .1
            .center();
        let press = |pressed| egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        frame(press(true));
        frame(press(false)).0
    }

    #[test]
    fn picking_real_time_in_settings_saves_ten_fps_and_a_budget_of_thirty() {
        let _restore = RestoreVi;
        i18n::set_lang(i18n::Lang::En);
        let (st, _) = state_with_cameras(1);
        assert_eq!(st.settings.detection.speed(), Some(DetectSpeed::Balanced));
        let msgs = click_speed(&st, i18n::t(Key::DetectSpeedRealtime));
        let sent: Vec<_> = msgs
            .iter()
            .filter_map(|m| match m {
                Msg::SetDetectionConfig(c) => Some((c.fps, c.budget_fps)),
                _ => None,
            })
            .collect();
        assert_eq!(sent, vec![(10.0, 30.0)], "{msgs:?}");
    }

    #[test]
    fn a_custom_speed_selects_no_preset_and_clicking_the_current_preset_changes_nothing() {
        let _restore = RestoreVi;
        i18n::set_lang(i18n::Lang::En);
        let (mut st, _) = state_with_cameras(1);
        // A hand-edited 3 fps / 9 budget matches no preset.
        st.settings.detection.fps = 3.0;
        st.settings.detection.budget_fps = 9.0;
        assert_eq!(st.settings.detection.speed(), None);
        // Picking Saver from there is a change to the preset values.
        let msgs = click_speed(&st, i18n::t(Key::DetectSpeedSaver));
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::SetDetectionConfig(c) if c.fps == 2.0 && c.budget_fps == 8.0
            )),
            "{msgs:?}"
        );
        // Clicking the preset that is already stored changes nothing.
        st.settings.detection.set_speed(DetectSpeed::Saver);
        let msgs = click_speed(&st, i18n::t(Key::DetectSpeedSaver));
        assert!(msgs.is_empty(), "{msgs:?}");
    }
}
