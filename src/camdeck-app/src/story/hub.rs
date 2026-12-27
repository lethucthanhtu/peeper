//! The story hub: per-camera trackers feeding one story engine, on the UI thread.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use camdeck_core::ids::DeviceId;
use camdeck_sitemap::{
    CameraKey, Det, Hist, RETENTION, Story, StoryEngine, TrackEvent, TrackId, Tracker, View,
};

use super::hists::TrackHists;
use super::tap::{self, Feed};
use crate::learned::Saver;
use crate::state::AppState;

#[cfg(test)]
mod retention_tests;

/// Below this analysis rate a camera's tracks are not trusted (spec section 8.6: 2 fps).
const MIN_INTERVAL: Duration = Duration::from_millis(500);
/// How long a twin keeps feeding a camera after its last frame before the other twin may.
const SOURCE_HOLD: Duration = Duration::from_secs(2);
/// Weight of the newest interval in the smoothed analysis rate.
const RATE_WEIGHT: f32 = 0.3;

/// What the hub knows about one canonical camera.
struct Cam {
    /// The device whose frames feed it; its twin is ignored while this one is live.
    source: DeviceId,
    view: Option<View>,
    image_px: Option<[f32; 2]>,
    tracker: Tracker,
    /// The last appearance of each live track, handed to the engine when the track ends.
    hists: TrackHists,
    last: Instant,
    /// Smoothed time between analysed frames.
    interval: Duration,
}

/// One live camera's inputs for the prediction view-model.
pub(super) struct PredictionCamera<'a> {
    pub key: &'a CameraKey,
    pub tracker: &'a Tracker,
    pub view: Option<View>,
    pub image_px: Option<[f32; 2]>,
    pub degraded: bool,
    pub fresh: bool,
}

impl Cam {
    fn new(source: DeviceId, t: Instant) -> Self {
        Cam {
            source,
            view: None,
            image_px: None,
            tracker: Tracker::new(),
            hists: TrackHists::default(),
            last: t,
            interval: Duration::ZERO,
        }
    }

    fn degraded(&self) -> bool {
        self.interval > MIN_INTERVAL
    }
}

/// Per-camera trackers and the story engine. Nothing in it is logged; tracks and stories stay
/// in RAM. Only the learned aggregates are saved (see [`crate::learned`]).
pub struct Hub {
    engine: StoryEngine,
    saver: Saver,
    cams: HashMap<CameraKey, Cam>,
    stories: Vec<Story>,
}

impl Default for Hub {
    fn default() -> Self {
        let mut engine = StoryEngine::new();
        engine.appearance_mut().enabled = false;
        Hub {
            engine,
            saver: Saver::default(),
            cams: HashMap::new(),
            stories: Vec::new(),
        }
    }
}

/// Writes what was learned since the last save, on exit.
impl Drop for Hub {
    fn drop(&mut self) {
        self.saver.flush(&self.engine);
    }
}

/// Counts only: stories and tracks are not for logs.
impl std::fmt::Debug for Hub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hub")
            .field("cameras", &self.cams.len())
            .field("stories", &self.stories.len())
            .finish()
    }
}

impl Hub {
    /// One analysed frame of camera `id` at `t`. Ignored while `story_tracking` is off.
    pub fn feed(&mut self, state: &AppState, id: &DeviceId, feed: Feed, t: Instant) {
        if !self.follow_settings(state) {
            return;
        }
        let key = key_of(state, id);
        if self.cams.get(&key).is_some_and(|cam| t < cam.last) {
            return;
        }
        self.tick(state, t);
        let appearance = state.settings.detection.story_appearance;
        let cam = self
            .cams
            .entry(key.clone())
            .or_insert_with(|| Cam::new(id.clone(), t));
        if cam.source != *id {
            if t.saturating_duration_since(cam.last) < SOURCE_HOLD {
                return;
            }
            *cam = Cam::new(id.clone(), t);
        }
        let dt = t.saturating_duration_since(cam.last);
        cam.interval = if cam.interval.is_zero() {
            dt
        } else {
            cam.interval.mul_f32(1.0 - RATE_WEIGHT) + dt.mul_f32(RATE_WEIGHT)
        };
        cam.last = t;
        let view = view_of(state, id);
        if view != cam.view {
            cam.view = view;
            cam.image_px = None;
            cam.tracker = Tracker::new();
            cam.hists.clear();
        }
        if feed.image_px.is_some() {
            cam.image_px = feed.image_px;
        }
        let Some(view) = view.filter(|_| !cam.degraded()) else {
            cam.hists.clear();
            self.engine.pause_camera(&key);
            self.refresh_stories(t);
            return;
        };
        self.engine.resume_camera(&key);
        let (dets, mut hists): (Vec<Det>, Vec<Option<Hist>>) =
            feed.seen.into_iter().map(|s| (s.det, s.hist)).unzip();
        if !appearance {
            // Taken before the worker saw the setting change: not kept.
            hists.clear();
        }
        let events = cam.tracker.update(&dets, t);
        cam.hists.expire(t);
        for &(i, track) in cam.tracker.assignments() {
            if let Some(h) = hists.get_mut(i).and_then(Option::take) {
                cam.hists.insert(track, h, t);
            }
        }
        let vk = camdeck_sitemap::ViewKey { camera: key, view };
        for ev in &events {
            match ev {
                TrackEvent::Started {
                    id,
                    retention_continuation: false,
                    ..
                } => {
                    let h = cam.hists.get(id).cloned();
                    self.engine.on_start_at(&vk, ev, h, t);
                }
                TrackEvent::Started { .. } => {}
                TrackEvent::Ended { id, .. } => {
                    let h = cam.hists.remove(id);
                    self.engine.on_end_at(&vk, ev, h, t);
                }
            }
        }
        // Tracks that died before they were confirmed end without an event.
        let live: HashSet<TrackId> = cam.tracker.ids().collect();
        cam.hists.retain_live(|id| live.contains(id));
        self.refresh_stories(t);
    }

    /// Advance the stories to `t` without a new frame (overdue and expiry need time to pass).
    pub fn tick(&mut self, state: &AppState, t: Instant) {
        self.cams.retain(|_, cam| {
            state.camera(&cam.source).is_some() && t.saturating_duration_since(cam.last) < RETENTION
        });
        for cam in self.cams.values_mut() {
            cam.tracker.expire(t);
            cam.hists.expire(t);
        }
        self.refresh_stories(t);
    }

    /// Delay until the next retained item expires, if anything is still held.
    pub fn next_expiry(&self, now: Instant) -> Option<Duration> {
        self.cams
            .values()
            .flat_map(|cam| {
                [
                    expiry_in(now, cam.last),
                    cam.tracker.next_expiry(now),
                    cam.hists.next_expiry(now),
                ]
            })
            .flatten()
            .chain(self.engine.next_expiry(now))
            .min()
    }

    /// The stories as of the last feed or tick.
    pub fn stories(&self) -> &[Story] {
        &self.stories
    }

    fn refresh_stories(&mut self, now: Instant) {
        self.stories = self
            .engine
            .tick(now)
            .into_iter()
            .filter(|story| story.state != camdeck_sitemap::StoryState::Ended)
            .collect();
    }

    /// Whether camera `key` is analysed too slowly (under 2 fps) to be tracked.
    pub fn degraded(&self, key: &CameraKey) -> bool {
        self.cams.get(key).is_some_and(Cam::degraded)
    }

    /// Whether camera `key` is fed but its view is unknown (it was moved off a preset).
    pub fn moved(&self, key: &CameraKey) -> bool {
        self.cams.get(key).is_some_and(|c| c.view.is_none())
    }

    /// The story engine, for the site view.
    pub(super) fn engine(&self) -> &StoryEngine {
        &self.engine
    }

    #[cfg(test)]
    pub(crate) fn engine_mut(&mut self) -> &mut StoryEngine {
        &mut self.engine
    }

    /// Every camera fed so far.
    pub(crate) fn camera_keys(&self) -> impl Iterator<Item = &CameraKey> {
        self.cams.keys()
    }

    /// The live track inputs needed by the prediction view-model.
    pub(super) fn prediction_cameras(
        &self,
        state: &AppState,
        now: Instant,
    ) -> impl Iterator<Item = PredictionCamera<'_>> {
        self.cams.iter().filter_map(move |(key, cam)| {
            state.camera(&cam.source)?;
            let current_view = view_of(state, &cam.source);
            let view = (current_view == cam.view).then_some(current_view).flatten();
            Some(PredictionCamera {
                key,
                tracker: &cam.tracker,
                view,
                image_px: cam.image_px,
                degraded: cam.degraded(),
                fresh: now.saturating_duration_since(cam.last) <= camdeck_sitemap::tracker::MAX_AGE,
            })
        })
    }

    /// Follow the story settings. `story_tracking` off wipes everything the hub holds; the
    /// `story_appearance` setting decides whether histograms are taken and kept. Returns whether
    /// tracking is on.
    pub fn follow_settings(&mut self, state: &AppState) -> bool {
        let tracking = state.settings.detection.story_tracking;
        let on = tracking && state.settings.detection.story_appearance;
        tap::set_appearance(on);
        self.saver.sync(&mut self.engine, state, Instant::now());
        if !tracking {
            self.engine.appearance_mut().clear();
            if !self.cams.is_empty() || !self.stories.is_empty() {
                let saver = std::mem::take(&mut self.saver);
                *self = Hub::default();
                self.saver = saver;
            }
            return false;
        }
        let store = self.engine.appearance_mut();
        if store.enabled && !on {
            store.clear();
            for cam in self.cams.values_mut() {
                cam.hists.clear();
            }
        }
        store.enabled = on;
        true
    }

    /// Histograms held across all cameras.
    #[cfg(test)]
    pub(super) fn held_hists(&self) -> usize {
        self.cams.values().map(|c| c.hists.len()).sum()
    }

    #[cfg(test)]
    pub(crate) fn learned_zone_count(&self) -> usize {
        self.engine.zones().export().values().map(Vec::len).sum()
    }

    #[cfg(test)]
    pub(crate) fn tracked_track_count(&self) -> usize {
        self.cams.values().map(|cam| cam.tracker.len()).sum()
    }
}

fn expiry_in(now: Instant, at: Instant) -> Option<Duration> {
    let elapsed = now.saturating_duration_since(at);
    (elapsed < RETENTION).then(|| RETENTION - elapsed)
}

/// The story key of camera `id`: its canonical device, shared with a linked twin (ADR-0060).
pub(super) fn key_of(state: &AppState, id: &DeviceId) -> CameraKey {
    CameraKey(state.area_group(id).0.as_str().to_owned())
}

/// The view camera `id` shows: its active preset, home when it never moved, `None` when it is
/// moving or was moved somewhere unknown.
pub(super) fn view_of(state: &AppState, id: &DeviceId) -> Option<View> {
    let dv = state.detect_view(id);
    if dv.travelling {
        return None;
    }
    match state.active_preset.get(id) {
        Some(p) => Some(View::Preset(preset_slot(p.as_str()))),
        None => (dv.moves == 0).then_some(View::Home),
    }
}

/// A preset's slot number: the number itself when the id is one, else a stable hash of it.
pub(crate) fn preset_slot(id: &str) -> u8 {
    id.parse::<u8>().unwrap_or_else(|_| {
        id.bytes()
            .fold(0x811c_9dc5u32, |h, b| {
                (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
            })
            .to_le_bytes()[0]
    })
}
