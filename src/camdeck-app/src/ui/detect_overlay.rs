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
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, Rect, Stroke, StrokeKind};

use camdeck_config::model::{CameraDetection, DetectMode, DetectionConfig};
use camdeck_core::caps::EventKind;
use camdeck_core::frame::DecodedFrame;
use camdeck_core::ids::{AlarmId, DeviceId};
use camdeck_core::traits::AlarmEvent;

use super::theme::{self, Palette};
use super::zoom::TileZoom;
use crate::detect::track::Tracks;
use crate::detect::worker::{Detector, Limits, LoadError, ModelState, file_loader};
use crate::detect::{Class, NormRect};
use crate::i18n::{self, Key};
use crate::state::{AlarmView, AppState, Msg};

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

/// Seconds after detection is on without a single analysed frame before it counts as stuck.
pub const NO_FRAMES_AFTER: f64 = 10.0;

/// Whether local detection is producing results, and if not, why. Shown in Settings; a stuck
/// state is also logged once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// The master switch is off.
    #[default]
    Off,
    /// On, but every camera is set to Off, so nothing is analysed.
    NoCamera,
    /// The worker thread could not be started.
    WorkerFailed,
    /// Waiting for the first frame.
    Starting,
    Running,
    /// On for a while, yet no frame has been analysed.
    NoFrames,
    ModelMissing,
    ModelFailed(String),
}

/// The pure decision behind [`DetectUi::status`]. `waited` is how long detection has been on.
pub fn status(
    cfg: &DetectionConfig,
    spawn_failed: bool,
    model: &ModelState,
    analysed: u64,
    waited: f64,
) -> Status {
    if !cfg.enabled {
        Status::Off
    } else if !active(cfg) {
        Status::NoCamera
    } else if spawn_failed {
        Status::WorkerFailed
    } else if let ModelState::Unavailable(e) = model {
        match e {
            LoadError::Missing => Status::ModelMissing,
            LoadError::Failed(m) => Status::ModelFailed(m.clone()),
        }
    } else if analysed > 0 {
        Status::Running
    } else if waited > NO_FRAMES_AFTER {
        Status::NoFrames
    } else {
        Status::Starting
    }
}

impl Status {
    /// Whether the user should do something: worth a warning colour in Settings.
    pub fn is_problem(&self) -> bool {
        !matches!(self, Status::Off | Status::Starting | Status::Running)
    }

    pub fn text(&self) -> &'static str {
        i18n::t(match self {
            Status::Off => Key::DetectStatusOff,
            Status::NoCamera => Key::DetectStatusNoCamera,
            Status::WorkerFailed => Key::DetectStatusWorkerFailed,
            Status::Starting => Key::DetectStatusStarting,
            Status::Running => Key::DetectStatusRunning,
            Status::NoFrames => Key::DetectStatusNoFrames,
            Status::ModelMissing => Key::DetectModelMissing,
            Status::ModelFailed(_) => Key::DetectModelFailed,
        })
    }
}

/// The mode a camera runs in now: Off while local detection is disabled.
pub fn mode_of(cfg: &DetectionConfig, id: &DeviceId) -> DetectMode {
    if cfg.enabled {
        cfg.camera(id).mode
    } else {
        DetectMode::Off
    }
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
        .filter(|a| &a.device_id == id && a.at >= started)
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

/// The detection worker, the fading boxes and the notification throttle.
pub struct DetectUi {
    detector: Option<Detector>,
    /// The worker thread could not start; not retried until detection is switched off and on.
    spawn_failed: bool,
    tracks: HashMap<DeviceId, Tracks>,
    throttle: Throttle,
    start: Instant,
    seq: u64,
    /// When detection last became active, in `now()` seconds.
    active_since: Option<f64>,
    /// The last status written to the log, so each stuck state is logged once.
    logged: Status,
}

impl Default for DetectUi {
    fn default() -> Self {
        DetectUi {
            detector: None,
            spawn_failed: false,
            tracks: HashMap::new(),
            throttle: Throttle::default(),
            start: Instant::now(),
            seq: 0,
            active_since: None,
            logged: Status::Off,
        }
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
    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    /// Whether the worker thread runs.
    pub fn running(&self) -> bool {
        self.detector.is_some()
    }

    pub fn model_state(&self) -> ModelState {
        self.detector
            .as_ref()
            .map(Detector::model_state)
            .unwrap_or_default()
    }

    /// Why detection is or is not producing results right now.
    pub fn status(&self, cfg: &DetectionConfig) -> Status {
        let waited = self.active_since.map_or(0.0, |t| self.now() - t);
        let analysed = self.detector.as_ref().map_or(0, |d| d.stats().analysed);
        status(
            cfg,
            self.spawn_failed,
            &self.model_state(),
            analysed,
            waited,
        )
    }

    /// The reason camera `id` shows no results although it is switched on, for its tile badge.
    /// Only what the tile can act on: a dead worker, or an Objects camera without the model.
    pub fn tile_problem(&self, cfg: &DetectionConfig, id: &DeviceId) -> Option<Key> {
        let mode = mode_of(cfg, id);
        if mode == DetectMode::Off {
            return None;
        }
        if self.spawn_failed {
            return Some(Key::DetectTileWorkerFailed);
        }
        let model_down = matches!(self.model_state(), ModelState::Unavailable(_));
        (mode == DetectMode::Objects && model_down).then_some(Key::DetectTileModel)
    }

    /// Offers a decoded frame of camera `id`. Frames of cameras in Off mode, and frames the
    /// worker is too busy for, are dropped at once.
    pub fn offer(&mut self, cfg: &DetectionConfig, id: &DeviceId, frame: DecodedFrame) {
        let mode = mode_of(cfg, id);
        if mode == DetectMode::Off || !active(cfg) {
            return;
        }
        if self.detector.is_none() && !self.spawn_failed {
            match Detector::spawn(file_loader()) {
                Ok(d) => self.detector = Some(d),
                Err(e) => {
                    tracing::warn!("detection worker did not start: {e}");
                    self.spawn_failed = true;
                }
            }
        }
        let now = self.now();
        if let Some(d) = &mut self.detector {
            d.offer(
                id,
                frame,
                mode,
                cfg.motion_sensitivity,
                &Limits::from(cfg),
                now,
            );
        }
    }

    /// Collects finished results once per frame. Stops the worker when nothing needs it.
    /// Returns notification-centre entries when they are on.
    pub fn poll(&mut self, state: &AppState) -> Vec<Msg> {
        let cfg = &state.settings.detection;
        if !active(cfg) {
            // Dropping the detector joins the thread and frees the model.
            self.detector = None;
            self.spawn_failed = false;
            self.tracks.clear();
            self.active_since = None;
            self.log_status(&self.status(cfg));
            return Vec::new();
        }
        if self.active_since.is_none() {
            self.active_since = Some(self.now());
        }
        self.log_status(&self.status(cfg));
        let outcomes = self
            .detector
            .as_ref()
            .map(Detector::take)
            .unwrap_or_default();
        let now = self.now();
        let mut msgs = Vec::new();
        for o in outcomes {
            let cam = cfg.camera(&o.id);
            // A result for a mode the camera has since left is stale.
            if o.mode != cam.mode {
                continue;
            }
            let dets: Vec<_> = o
                .detections
                .into_iter()
                .filter(|d| d.class.wanted(&cam))
                .collect();
            let started = self
                .tracks
                .entry(o.id.clone())
                .or_default()
                .update(&dets, now);
            if cfg.notify {
                for class in started {
                    if self.throttle.allow(&o.id, class, now) {
                        msgs.push(self.alarm(&o.id, class));
                    }
                }
            }
        }
        self.tracks.retain(|id, t| {
            t.prune(now);
            mode_of(cfg, id) != DetectMode::Off && !t.is_empty()
        });
        msgs
    }

    /// Warns once when detection is on but cannot work. Model and worker start failures are
    /// already logged with their cause where they happen.
    fn log_status(&mut self, now: &Status) {
        if *now == self.logged {
            return;
        }
        match now {
            Status::NoCamera => tracing::warn!(
                "local detection is on but no camera is set to Motion or Objects; nothing is analysed"
            ),
            Status::NoFrames => tracing::warn!(
                seconds = NO_FRAMES_AFTER,
                "local detection is on but no frame was analysed; the cameras set to Motion or Objects may be off screen or minimized"
            ),
            _ => {}
        }
        self.logged = now.clone();
    }

    fn alarm(&mut self, id: &DeviceId, class: Class) -> Msg {
        self.seq += 1;
        Msg::AlarmReceived(AlarmEvent {
            id: AlarmId::new(format!(
                "peeper-local-{}-{}",
                self.start_unix_ms(),
                self.seq
            )),
            device_id: id.clone(),
            kind: event_kind(class),
            at: SystemTime::now(),
            has_picture: false,
        })
    }

    /// A per-run prefix so local alarm ids never repeat across restarts.
    fn start_unix_ms(&self) -> u128 {
        (SystemTime::now() - self.start.elapsed())
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis())
    }

    /// Whether boxes are still fading somewhere, so the UI keeps repainting.
    pub fn animating(&self) -> bool {
        self.tracks.values().any(|t| !t.is_empty())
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
        let p = theme::palette();
        if let Some(key) = self.tile_problem(cfg, id) {
            paint_badge(painter, tile, i18n::t(key), p.warning, 1.0);
        }
        let Some(tracks) = self.tracks.get(id) else {
            return;
        };
        let now = self.now();
        let font = theme::font(theme::text::CAPTION);
        let mut strongest: Option<(Class, f32)> = None;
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
            painter.rect_stroke(tile, 4.0, Stroke::new(3.0, color), StrokeKind::Inside);
        }
    }
}

/// Draws a recent camera alarm for a tile whose local detection is off: a border in the
/// kind's colour and a badge naming the kind. Returns whether something was drawn.
pub fn paint_alarm(painter: &egui::Painter, state: &AppState, id: &DeviceId, tile: Rect) -> bool {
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
    let p = theme::palette();
    let color = alarm_color(p, kind).gamma_multiply(alpha);
    painter.rect_stroke(tile, 4.0, Stroke::new(3.0, color), StrokeKind::Inside);
    paint_badge(painter, tile, i18n::event_kind_label(kind), color, alpha);
    true
}

/// A small label under the tile's name bar, outlined in `color`.
fn paint_badge(painter: &egui::Painter, tile: Rect, text: &str, color: egui::Color32, alpha: f32) {
    let p = theme::palette();
    let font = theme::font(theme::text::CAPTION);
    let galley = painter.layout_no_wrap(text.to_owned(), font, p.white);
    let pad = egui::vec2(6.0, 2.0);
    let at = egui::pos2(
        tile.left() + theme::space::SM,
        tile.top() + theme::size::TILE_BAR_H + theme::space::XS,
    );
    let bg = Rect::from_min_size(at, galley.size() + pad * 2.0);
    painter.rect_filled(bg, theme::radius::SM, p.scrim.gamma_multiply(alpha));
    painter.rect_stroke(
        bg,
        theme::radius::SM,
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
pub fn settings_section(ui: &mut egui::Ui, state: &AppState, status: &Status) -> Vec<Msg> {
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
            // No GPU runtime ships yet (ADR-0025), so the switch is shown but cannot be turned on.
            ui.add_enabled_ui(false, |ui| {
                theme::toggle_row(
                    ui,
                    i18n::t(Key::DetectGpu),
                    Some(i18n::t(Key::DetectGpuNote)),
                    &mut cfg.gpu,
                );
            });
            theme::settings_divider(ui);
            theme::settings_row(ui, i18n::t(Key::DetectMaxCameras), None, |ui| {
                let r = ui.add(egui::Slider::new(&mut cfg.max_cameras, 1..=16));
                theme::paint_focus_ring(ui, &r, theme::radius::SM);
            });
            theme::settings_divider(ui);
            theme::settings_row(ui, i18n::t(Key::DetectSensitivity), None, |ui| {
                let r = ui.add(
                    egui::Slider::new(&mut cfg.motion_sensitivity, 0.0..=1.0).fixed_decimals(2),
                );
                theme::paint_focus_ring(ui, &r, theme::radius::SM);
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
            egui::RichText::new(status.text())
                .font(theme::font(theme::text::CAPTION))
                .color(color),
        );
        if let Status::ModelFailed(why) = status {
            caption(ui, why);
        }
    }
    caption(ui, i18n::t(Key::DetectPerCameraHint));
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

/// Sets every camera to Objects: the one-click way out of "on, but no camera uses it".
fn all_cameras(state: &AppState) -> Vec<Msg> {
    let on = CameraDetection {
        mode: DetectMode::Objects,
        ..CameraDetection::default()
    };
    state
        .cameras
        .iter()
        .map(|c| Msg::SetCameraDetection(c.id.clone(), on))
        .collect()
}

fn changed(id: &DeviceId, before: CameraDetection, after: CameraDetection) -> Option<Msg> {
    (before != after).then(|| Msg::SetCameraDetection(id.clone(), after))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use camdeck_config::model::{CameraConfig, Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::ids::{PresetKey, ProviderId};

    use super::*;
    use crate::detect::Detection;
    use crate::ui::theme::ThemeMode;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1))
    }

    fn state_with(cam: CameraDetection, enabled: bool) -> (AppState, DeviceId) {
        let id = DeviceId::lan("cam-1");
        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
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
        );
        assert!(d.animating());
        assert!(d.poll(&st).is_empty());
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
        );
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            theme::set_mode(mode);
            theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
                assert!(menu_section(ui, &st, &id).is_empty());
                assert!(settings_section(ui, &st, &Status::Running).is_empty());
                let tile = rect(0.0, 0.0, 320.0, 200.0);
                d.paint(
                    ui.painter(),
                    &st.settings.detection,
                    &id,
                    tile,
                    tile,
                    TileZoom::default(),
                );
                assert!(
                    !paint_alarm(ui.painter(), &st, &id, tile),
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
        let s = status(&no_camera, false, &idle, 0, 0.0);
        assert_eq!(s, Status::NoCamera);
        assert!(s.is_problem());
        assert_eq!(
            status(&cfg_with(false, DetectMode::Objects), false, &idle, 0, 0.0),
            Status::Off
        );
    }

    #[test]
    fn status_follows_the_worker_and_the_model() {
        let c = cfg_with(true, DetectMode::Objects);
        let st = |m: &ModelState, n, w| status(&c, false, m, n, w);
        assert_eq!(st(&ModelState::Idle, 0, 1.0), Status::Starting);
        assert_eq!(
            st(&ModelState::Idle, 0, NO_FRAMES_AFTER + 1.0),
            Status::NoFrames
        );
        assert_eq!(st(&ModelState::Ready, 3, 99.0), Status::Running);
        let missing = ModelState::Unavailable(LoadError::Missing);
        assert_eq!(st(&missing, 0, 0.0), Status::ModelMissing);
        let failed = ModelState::Unavailable(LoadError::Failed("bad".into()));
        assert_eq!(st(&failed, 5, 0.0), Status::ModelFailed("bad".into()));
        assert_eq!(
            status(&c, true, &ModelState::Idle, 0, 0.0),
            Status::WorkerFailed
        );
        assert!(!Status::Running.is_problem() && !Status::Starting.is_problem());
        assert!(Status::NoFrames.is_problem() && Status::ModelMissing.is_problem());
    }

    #[test]
    fn each_status_has_its_own_text() {
        let all = [
            Status::Off,
            Status::NoCamera,
            Status::WorkerFailed,
            Status::Starting,
            Status::Running,
            Status::NoFrames,
            Status::ModelMissing,
            Status::ModelFailed(String::new()),
        ];
        for (i, a) in all.iter().enumerate() {
            assert!(!a.text().is_empty());
            assert!(all[i + 1..].iter().all(|b| b.text() != a.text()), "{a:?}");
        }
    }

    #[test]
    fn polling_an_idle_switch_logs_the_status_once() {
        let (mut st, id) = state_with(CameraDetection::default(), true);
        let mut d = DetectUi::default();
        assert_eq!(d.logged, Status::Off);
        d.poll(&st);
        assert_eq!(d.status(&st.settings.detection), Status::NoCamera);
        assert_eq!(d.logged, Status::NoCamera);
        // Switching a camera on clears the problem; switching it off again logs afresh.
        st.settings.detection.set_camera(&id, objects());
        d.poll(&st);
        assert_eq!(d.logged, Status::Starting);
        assert_eq!(d.status(&st.settings.detection), Status::Starting);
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
        let pool = camdeck_core::frame::BufPool::new(2);
        let (v, stride) = crate::detect::testutil::solid(64, 32, [9, 9, 9]);
        let mut data = pool.get(v.len());
        data.copy_from_slice(&v);
        let frame = DecodedFrame {
            seq: 0,
            width: 64,
            height: 32,
            stride: stride as u32,
            data,
        };
        let lim = Limits::from(&cfg);
        assert!(det.offer(&a, frame, DetectMode::Objects, 0.5, &lim, 0.0));
        for _ in 0..500 {
            if !det.take().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        d.detector = Some(det);
        assert_eq!(d.tile_problem(&cfg, &a), Some(Key::DetectTileModel));
        assert_eq!(d.tile_problem(&cfg, &b), None, "motion needs no model");
        assert_eq!(d.tile_problem(&cfg, &c), None, "camera is off");
        cfg.enabled = false;
        assert_eq!(d.tile_problem(&cfg, &a), None, "switch is off");
        d.spawn_failed = true;
        cfg.enabled = true;
        assert_eq!(d.tile_problem(&cfg, &b), Some(Key::DetectTileWorkerFailed));
    }

    #[test]
    fn the_one_click_fix_sets_every_camera_to_objects() {
        let (st, id) = state_with(CameraDetection::default(), true);
        let msgs = all_cameras(&st);
        assert_eq!(msgs.len(), st.cameras.len());
        assert!(matches!(
            &msgs[0],
            Msg::SetCameraDetection(m, c) if *m == id && c.mode == DetectMode::Objects
        ));
    }

    #[test]
    fn the_settings_page_shows_every_status_without_changing_anything() {
        let (st, _) = state_with(CameraDetection::default(), true);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        for s in [
            Status::Off,
            Status::NoCamera,
            Status::Starting,
            Status::NoFrames,
            Status::ModelFailed("bad".into()),
        ] {
            theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
                assert!(settings_section(ui, &st, &s).is_empty(), "{s:?}");
            });
        }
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
}
