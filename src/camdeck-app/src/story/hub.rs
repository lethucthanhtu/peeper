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
        if self
            .cams
            .get(&key)
            .is_some_and(|cam| cam.source == *id && t < cam.last)
        {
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
                    self.engine.on_start(&vk, ev, h, t);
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
        self.engine
            .zones()
            .export()
            .values()
            .map(Vec::len)
            .sum()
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

#[cfg(test)]
mod retention_tests {
    use std::time::{Duration, Instant};

    use camdeck_sitemap::{Hist, RETENTION, TrackId};

    use super::*;
    use crate::story::tests::{add_story, feed_of, person_at, serial, state_with, vehicles_only};

    fn hist(gray: u8) -> Hist {
        let data = vec![gray; 16 * 16 * 4];
        Hist::from_bgra(&data, 16, 16, 64, [0.0, 0.0, 1.0, 1.0])
            .expect("synthetic pixels have a histogram")
    }

    #[test]
    fn tick_expires_histograms_even_while_the_camera_stays_live() {
        let _turn = serial();
        let id = DeviceId::lan("gate");
        let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
        state.settings.detection.story_appearance = true;
        let mut hub = Hub::default();
        let at = Instant::now();
        hub.feed(&state, &id, Feed::default(), at);
        let key = key_of(&state, &id);
        let expiry = at + RETENTION;
        let track = TrackId::fresh();
        let cam = hub.cams.get_mut(&key).expect("feed created the camera");
        cam.last = expiry - Duration::from_secs(1);
        cam.hists.insert(track, hist(128), at);

        assert_eq!(
            hub.next_expiry(at + Duration::from_secs(2)),
            Some(RETENTION - Duration::from_secs(2)),
            "the histogram is the earliest retained item"
        );
        hub.tick(&state, expiry);

        assert!(hub.camera_keys().any(|camera| camera == &key));
        assert_eq!(hub.held_hists(), 0);
    }

    #[test]
    fn an_ended_tracks_appearance_expires_from_its_capture_time() {
        let _turn = serial();
        let id = DeviceId::lan("gate");
        let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
        state.settings.detection.story_appearance = true;
        let mut hub = Hub::default();
        let captured = Instant::now();
        let mut first = feed_of(&[person_at(0.2)]);
        first.seen[0].hist = Some(hist(0));
        hub.feed(&state, &id, first, captured);
        let mut second = feed_of(&[person_at(0.2)]);
        second.seen[0].hist = Some(hist(255));
        hub.feed(&state, &id, second, captured + Duration::from_millis(250));
        let track = hub
            .cams
            .get(&key_of(&state, &id))
            .and_then(|cam| cam.tracker.ids().next())
            .expect("the second frame confirms a track");

        let mut end_observation = captured + Duration::from_millis(750);
        let end_after = captured + Duration::from_millis(3750);
        while end_observation <= end_after {
            hub.feed(&state, &id, feed_of(&[]), end_observation);
            end_observation += Duration::from_millis(500);
        }
        assert!(
            hub.engine.appearance_mut().get(track).is_some(),
            "ending a track transfers its last captured histogram"
        );

        let before_expiry = captured + Duration::from_millis(250) + RETENTION - Duration::from_secs(1);
        let wake = hub
            .engine
            .next_expiry(before_expiry)
            .expect("the retained appearance has a deadline");
        assert!(wake > Duration::from_millis(1) && wake <= Duration::from_secs(1));
        assert_eq!(wake, Duration::from_secs(1));

        hub.tick(&state, captured + Duration::from_millis(250) + RETENTION);
        assert!(
            hub.engine.appearance_mut().get(track).is_none(),
            "the histogram expires 600 seconds after capture, not after track end"
        );
    }

    #[test]
    fn camera_last_frame_wakeup_has_lower_and_upper_bounds() {
        let _turn = serial();
        let id = DeviceId::lan("gate");
        let state = state_with(std::slice::from_ref(&id), vehicles_only());
        let mut hub = Hub::default();
        let at = Instant::now();
        hub.feed(&state, &id, Feed::default(), at);

        let delay = hub
            .next_expiry(at + RETENTION - Duration::from_secs(1))
            .expect("camera has a retention deadline");
        assert!(delay > Duration::from_millis(1) && delay <= Duration::from_secs(1));
        assert_eq!(delay, Duration::from_secs(1));
        assert_eq!(hub.next_expiry(at + RETENTION), None);
    }

    #[test]
    fn birth_expiry_ends_one_track_and_keeps_new_track_appearance_separate() {
        let _turn = serial();
        let id = DeviceId::lan("gate");
        let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
        state.settings.detection.story_appearance = true;
        let mut hub = Hub::default();
        let start = Instant::now();
        hub.follow_settings(&state);
        let mut feed = feed_of(&[person_at(0.2)]);
        feed.seen[0].hist = Some(hist(0));
        let mut old_id = None;
        for frame in 0..=2401u64 {
            let now = start + Duration::from_millis(frame * 250);
            let mut current_feed = feed.clone();
            if now >= start + RETENTION {
                current_feed.seen[0].hist = Some(hist(255));
            }
            hub.feed(&state, &id, current_feed, now);
            let current = hub
                .prediction_cameras(&state, now)
                .flat_map(|camera| camera.tracker.ids())
                .next()
                .expect("person remains visible");
            if old_id.is_none() {
                old_id = Some(current);
            }
            if now >= start + RETENTION {
                assert_ne!(current, old_id.expect("original identity was captured"));
            }
        }
        let old_id = old_id.expect("the first observation created a track");
        let new_id = hub
            .prediction_cameras(&state, start + RETENTION + Duration::from_millis(250))
            .flat_map(|camera| camera.tracker.ids())
            .next()
            .expect("visible person has a fresh identity after retention");

        assert_ne!(old_id, new_id);
        assert!(
            hub.stories().is_empty(),
            "retention expiry is not a camera exit and opens no story"
        );
        let appearances = hub.engine.appearance_mut();
        assert!(
            appearances.get(old_id).is_none(),
            "the expired identity's appearance is not carried forward"
        );
        assert!(
            appearances.get(new_id).is_none(),
            "a retention successor does not become a new appearance identity"
        );

        let newest = start + RETENTION + Duration::from_millis(250);
        hub.feed(
            &state,
            &id,
            feed,
            start + RETENTION - Duration::from_secs(1),
        );
        assert_eq!(
            hub.cams.get(&key_of(&state, &id)).unwrap().last,
            newest,
            "an older pending frame cannot rewind the camera clock"
        );
    }

    #[test]
    fn retention_rebirth_is_not_a_cross_camera_arrival_but_a_real_arrival_is() {
        let _turn = serial();
        let ids = [DeviceId::lan("source"), DeviceId::lan("target")];
        let state = state_with(&ids, vehicles_only());
        let mut hub = Hub::default();
        let start = Instant::now() - RETENTION - Duration::from_secs(1);
        let target = &ids[1];
        for frame in 0..=2399u64 {
            hub.feed(
                &state,
                target,
                feed_of(&[person_at(0.2)]),
                start + Duration::from_millis(250 * frame),
            );
        }
        let story_at = start + RETENTION - Duration::from_millis(500);
        let candidate_story = add_story(&mut hub, &state, &ids[0], story_at);
        let key = key_of(&state, target);
        let zones_before = hub
            .engine
            .zones()
            .zones(&camdeck_sitemap::ViewKey {
                camera: key.clone(),
                view: View::Home,
            })
            .len();
        let transit_before = hub.engine.transit().stats();
        hub.feed(
            &state,
            target,
            feed_of(&[person_at(0.2)]),
            start + RETENTION,
        );
        hub.feed(
            &state,
            target,
            feed_of(&[person_at(0.2)]),
            start + RETENTION + Duration::from_millis(250),
        );
        assert_eq!(hub.stories().iter().filter(|story| story.linked).count(), 0);
        assert!(
            hub.stories()
                .iter()
                .any(|story| story.id == candidate_story && !story.linked),
            "the second camera's candidate story remains open"
        );
        assert_eq!(
            hub.engine
                .zones()
                .zones(&camdeck_sitemap::ViewKey {
                    camera: key.clone(),
                    view: View::Home,
                })
                .len(),
            zones_before,
            "a retention cut does not create another entry zone"
        );
        assert_eq!(
            hub.engine.transit().stats(),
            transit_before,
            "a retention successor does not teach a transit"
        );

        hub.feed(
            &state,
            target,
            feed_of(&[person_at(0.8)]),
            start + RETENTION + Duration::from_millis(500),
        );
        hub.feed(
            &state,
            target,
            feed_of(&[person_at(0.8)]),
            start + RETENTION + Duration::from_millis(750),
        );

        assert!(
            hub.engine
                .zones()
                .zones(&camdeck_sitemap::ViewKey {
                    camera: key.clone(),
                    view: View::Home,
                })
                .len()
                > zones_before,
            "a new person creates an entry zone"
        );
        assert!(
            hub.stories()
                .iter()
                .any(|story| story.id == candidate_story && story.linked),
            "a real arrival links to the open candidate story"
        );
        assert!(
            hub.engine.transit().stats().len() > transit_before.len(),
            "a real arrival teaches a transit"
        );
    }

    #[test]
    fn turning_tracking_off_clears_orphaned_appearance_data() {
        let _turn = serial();
        let id = DeviceId::lan("gate");
        let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
        state.settings.detection.story_appearance = true;
        let mut hub = Hub::default();
        let at = Instant::now();
        let mut first = feed_of(&[person_at(0.2)]);
        first.seen[0].hist = Some(hist(0));
        hub.feed(&state, &id, first, at);
        let mut second = feed_of(&[person_at(0.2)]);
        second.seen[0].hist = Some(hist(255));
        hub.feed(&state, &id, second, at + Duration::from_millis(250));
        assert_eq!(hub.engine.appearance_mut().len(), 1);

        hub.cams.clear();
        hub.stories.clear();
        state.settings.detection.story_tracking = false;
        assert!(!hub.follow_settings(&state));
        assert!(hub.engine.appearance_mut().is_empty());
    }
}
