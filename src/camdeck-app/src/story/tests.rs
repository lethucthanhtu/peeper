//! W1: the detection tap and the story hub. Synthetic cameras and frames only.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use camdeck_config::model::{CameraConfig, CameraDetection, Config, DetectionConfig, Layout};
use camdeck_core::area::{DetectionArea, DetectionZone};
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
use camdeck_sitemap::{CameraKey, Class};

use super::Hub;
use super::hub::{key_of, view_of};
use super::tap::{self, Feed};
use crate::detect::{Bgra, Class as DetClass, Detection, NormRect};
use crate::state::AppState;

/// The appearance switch is one flag shared with the worker thread, so the tests that set or
/// read it take turns.
pub(crate) fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

mod confidence;
mod prediction_paths;
mod prediction_states;
#[path = "retention_contract.rs"]
mod retention_contract;

const FAST: Duration = Duration::from_millis(250);
const SLOW: Duration = Duration::from_secs(1);

pub(crate) fn state_with(ids: &[DeviceId], cam: CameraDetection) -> AppState {
    let dir = crate::test_home::data_dir();
    let mut cfg = Config::default();
    for id in ids {
        let provider = if id.is_bridge() {
            ProviderId::bridge("ezviz")
        } else {
            ProviderId::lan()
        };
        cfg.camera.push(CameraConfig::new(
            id.clone(),
            "Gate",
            provider,
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        cfg.detection.set_camera(id, cam);
    }
    cfg.detection.enabled = true;
    cfg.detection.story_tracking = true;
    AppState::new(&dir, &cfg, Layout::default())
}

pub(crate) fn add_story(
    hub: &mut Hub,
    state: &AppState,
    source: &DeviceId,
    at: Instant,
) -> camdeck_sitemap::StoryId {
    hub.engine_mut()
        .on_end(
            &camdeck_sitemap::ViewKey {
                camera: key_of(state, source),
                view: camdeck_sitemap::View::Home,
            },
            &camdeck_sitemap::TrackEvent::Ended {
                id: camdeck_sitemap::TrackId::fresh(),
                at: [0.5, 0.5],
                heading: 0.0,
                speed: 0.0,
                class: Class::Person,
            },
            None,
            at,
        )
        .expect("a camera exit opens a story")
}

pub(crate) fn add_appearance(hub: &mut Hub, at: Instant) {
    let pixels = vec![128u8; 16 * 16 * 4];
    let hist = camdeck_sitemap::Hist::from_bgra(&pixels, 16, 16, 64, [0.0, 0.0, 1.0, 1.0])
        .expect("fixture has a valid histogram");
    hub.engine_mut()
        .appearance_mut()
        .put(camdeck_sitemap::TrackId::fresh(), hist, at);
}

pub(super) fn trained_open_story() -> (AppState, [DeviceId; 2], Hub, Instant) {
    let (mut state, ids) = confidence::world();
    let mut hub = Hub::default();
    let mut now = Instant::now();
    for _ in 0..20 {
        now = confidence::transit(&mut hub, &state, &ids, now);
    }
    now = confidence::ticks(&mut hub, &state, &ids, Some(0), 8, now);
    now = confidence::ticks(&mut hub, &state, &ids, None, 20, now);
    hub.tick(&state, now);

    let from = key_of(&state, &ids[0]);
    let toward = key_of(&state, &ids[1]);
    prediction_paths::set_pose(
        &mut state,
        &from,
        camdeck_sitemap::View::Home,
        prediction_paths::pose([0.0, 0.0], 37.0),
    );
    prediction_paths::set_pose(
        &mut state,
        &toward,
        camdeck_sitemap::View::Home,
        prediction_paths::pose([20.0, 0.0], 37.0),
    );
    (state, ids, hub, now)
}

pub(super) fn story_with_learning_route() -> (AppState, [DeviceId; 3], Hub, Instant) {
    let (mut state, ids) = confidence::world_three();
    let mut hub = Hub::default();
    let mut now = Instant::now();
    for _ in 0..20 {
        now = confidence::transit_three(&mut hub, &state, &ids, 1, now);
    }
    now = confidence::transit_three(&mut hub, &state, &ids, 2, now);
    confidence::place_three(&mut state, &ids);
    now = confidence::ticks_three(&mut hub, &state, &ids, Some(0), 8, now);
    now = confidence::ticks_three(&mut hub, &state, &ids, None, 20, now);
    hub.tick(&state, now);
    (state, ids, hub, now)
}

/// Objects mode where only vehicles raise alarms.
pub(crate) fn vehicles_only() -> CameraDetection {
    CameraDetection {
        mode: camdeck_config::model::DetectMode::Objects,
        person: false,
        vehicle: true,
        ..CameraDetection::default()
    }
}

pub(crate) fn person_at(x: f32) -> Detection {
    Detection {
        rect: NormRect::new(x, 0.3, x + 0.1, 0.8),
        class: DetClass::Person,
        score: 0.9,
    }
}

const SIDE: usize = 64;

/// A grey 64x64 frame; the tap only reads pixels when appearance is on.
pub(crate) fn feed_of(dets: &[Detection]) -> Feed {
    let data = vec![128u8; SIDE * SIDE * 4];
    let frame = Bgra {
        width: SIDE,
        height: SIDE,
        stride: SIDE * 4,
        data: &data,
    };
    tap::feed(&frame, dets)
}

/// A person walks across `id` at 4 fps and leaves; returns the time after they are gone.
pub(crate) fn walk_through(hub: &mut Hub, state: &AppState, id: &DeviceId, t0: Instant) -> Instant {
    let mut t = t0;
    for i in 0..8u8 {
        hub.feed(state, id, feed_of(&[person_at(0.1 * f32::from(i))]), t);
        t += FAST;
    }
    for _ in 0..20 {
        hub.feed(state, id, feed_of(&[]), t);
        t += FAST;
    }
    t
}

#[test]
fn tap_sees_people_when_alert_class_is_vehicle() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let state = state_with(std::slice::from_ref(&id), vehicles_only());
    assert!(
        !person_at(0.1)
            .class
            .wanted(&state.settings.detection.camera(&id))
    );
    let mut hub = Hub::default();
    walk_through(&mut hub, &state, &id, Instant::now());
    let stories = hub.stories();
    assert_eq!(stories.len(), 1, "the person who left opens a story");
    assert_eq!(stories[0].class, Class::Person);
    assert_eq!(stories[0].from, key_of(&state, &id));
}

#[test]
fn tap_sees_people_outside_preset_detection_area() {
    let _turn = serial();
    // Only the top-left cell is active; the person stands bottom-right.
    let mut area = DetectionArea::new(DetectionZone::Human, 2, 2).unwrap();
    area.set(0, 0, true);
    let p = person_at(0.7);
    assert!(!p.rect.in_area(&area));
    let feed = feed_of(&[p]);
    assert_eq!(feed.seen.len(), 1);
    assert_eq!(feed.seen[0].det.class, Class::Person);
}

#[test]
fn tap_skips_motion_regions_and_takes_no_histogram_while_appearance_is_off() {
    let _turn = serial();
    let motion = Detection {
        class: DetClass::Motion,
        ..person_at(0.2)
    };
    tap::set_appearance(false);
    let feed = feed_of(&[motion, person_at(0.5)]);
    assert_eq!(feed.seen.len(), 1);
    assert_eq!(feed.image_px, Some([SIDE as f32, SIDE as f32]));
    assert!(feed.seen[0].hist.is_none());
    assert_eq!(format!("{feed:?}"), "Feed { seen: 1 }");
}

#[test]
fn twins_share_one_story_key() {
    let _turn = serial();
    use crate::names::VendorInfo;
    let lan = DeviceId::lan("gate");
    let cloud = DeviceId::bridge("ezviz", "CLOUD1");
    let mut state = state_with(&[lan.clone(), cloud.clone()], vehicles_only());
    for id in [&lan, &cloud] {
        state.names.insert(
            id.clone(),
            VendorInfo {
                serial: Some("SYNTH0001".to_owned()),
                ..VendorInfo::default()
            },
        );
    }
    assert_eq!(key_of(&state, &lan), key_of(&state, &cloud));
    // The twin's frames are ignored while the first source is live: one track, one story.
    let mut hub = Hub::default();
    let mut t = Instant::now();
    for i in 0..8u8 {
        let feed = feed_of(&[person_at(0.1 * f32::from(i))]);
        hub.feed(&state, &lan, feed.clone(), t);
        hub.feed(&state, &cloud, feed, t + Duration::from_millis(10));
        t += FAST;
    }
    for _ in 0..20 {
        hub.feed(&state, &lan, feed_of(&[]), t);
        t += FAST;
    }
    assert_eq!(hub.stories().len(), 1);
}

#[test]
fn under_2fps_marks_camera_degraded() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let state = state_with(std::slice::from_ref(&id), vehicles_only());
    let key = key_of(&state, &id);
    let mut hub = Hub::default();
    let mut t = Instant::now();
    for _ in 0..6 {
        hub.feed(&state, &id, feed_of(&[]), t);
        t += FAST;
    }
    assert!(!hub.degraded(&key), "4 fps is enough");
    for _ in 0..6 {
        hub.feed(&state, &id, feed_of(&[]), t);
        t += SLOW;
    }
    assert!(hub.degraded(&key), "1 fps is not");
    assert!(!hub.degraded(&CameraKey("other".into())));
}

#[test]
fn a_degraded_camera_opens_no_story() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let state = state_with(std::slice::from_ref(&id), vehicles_only());
    let mut hub = Hub::default();
    let mut t = Instant::now();
    for i in 0..8u8 {
        hub.feed(&state, &id, feed_of(&[person_at(0.1 * f32::from(i))]), t);
        t += SLOW;
    }
    for _ in 0..8 {
        hub.feed(&state, &id, feed_of(&[]), t);
        t += SLOW;
    }
    assert!(hub.stories().is_empty());
}

#[test]
fn a_camera_moved_off_its_preset_has_no_view() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
    assert_eq!(view_of(&state, &id), Some(camdeck_sitemap::View::Home));
    state.ptz_moves.insert(id.clone(), 1);
    assert_eq!(view_of(&state, &id), None);
    state
        .active_preset
        .insert(id.clone(), camdeck_core::ids::PresetId::new("3"));
    assert_eq!(view_of(&state, &id), Some(camdeck_sitemap::View::Preset(3)));
    let mut hub = Hub::default();
    state.active_preset.clear();
    hub.feed(&state, &id, feed_of(&[]), Instant::now());
    assert!(hub.moved(&key_of(&state, &id)));
}

#[test]
fn a_changed_view_does_not_reuse_the_previous_frame_size_or_tracks() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
    let mut hub = Hub::default();
    let now = Instant::now();
    hub.feed(&state, &id, feed_of(&[person_at(0.4)]), now);
    assert_eq!(
        hub.prediction_cameras(&state, now)
            .next()
            .and_then(|camera| camera.image_px),
        Some([SIDE as f32, SIDE as f32])
    );

    state.ptz_moves.insert(id.clone(), 1);
    assert_eq!(
        hub.prediction_cameras(&state, now)
            .next()
            .map(|camera| camera.view),
        Some(None),
        "a camera moving after its last frame has no usable view"
    );
    state.ptz_moves.clear();
    state
        .active_preset
        .insert(id.clone(), camdeck_core::ids::PresetId::new("3"));
    hub.feed(&state, &id, Feed::default(), now + FAST);
    let camera = hub.prediction_cameras(&state, now + FAST).next().unwrap();
    assert_eq!(camera.view, Some(camdeck_sitemap::View::Preset(3)));
    assert_eq!(camera.image_px, None);
    assert_eq!(camera.tracker.ids().count(), 0);
}

#[test]
fn a_missing_size_keeps_the_matching_view_size_but_age_only_stales_paths() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let state = state_with(std::slice::from_ref(&id), vehicles_only());
    let mut hub = Hub::default();
    let now = Instant::now();
    hub.feed(&state, &id, feed_of(&[]), now);
    hub.feed(&state, &id, Feed::default(), now + FAST);

    let camera = hub
        .prediction_cameras(&state, now + Duration::from_secs(2))
        .next()
        .unwrap();
    assert!(camera.fresh);
    assert_eq!(camera.image_px, Some([SIDE as f32, SIDE as f32]));
    let camera = hub
        .prediction_cameras(&state, now + Duration::from_secs(4))
        .next()
        .unwrap();
    assert!(!camera.fresh);
    assert_eq!(camera.image_px, Some([SIDE as f32, SIDE as f32]));
}

#[test]
fn removed_cameras_are_dropped_from_the_hub() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
    let mut hub = Hub::default();
    let now = Instant::now();
    hub.feed(&state, &id, feed_of(&[]), now);
    assert_eq!(hub.camera_keys().count(), 1);
    state.cameras.clear();
    hub.tick(&state, now + FAST);
    assert_eq!(hub.camera_keys().count(), 0);
    assert!(hub.prediction_cameras(&state, now + FAST).next().is_none());
}

#[test]
fn story_never_written_to_alarm_history() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let state = state_with(std::slice::from_ref(&id), vehicles_only());
    let before = state.notifications.alarms.len();
    let mut hub = Hub::default();
    let t = walk_through(&mut hub, &state, &id, Instant::now());
    hub.tick(&state, t + Duration::from_secs(30));
    assert!(!hub.stories().is_empty());
    // The hub only ever borrows the state: it has no way to add an alarm.
    assert_eq!(state.notifications.alarms.len(), before);
    assert!(!format!("{hub:?}").contains("Person"));
}

#[test]
fn story_alerts_off_by_default() {
    let d = DetectionConfig::default();
    assert!(!d.story_tracking);
    assert!(!d.story_alerts);
    assert!(!d.story_appearance);
    let text = serde_json::to_string(&d).unwrap();
    assert!(!text.contains("story"), "defaults are not written: {text}");
}

#[test]
fn appearance_follows_the_setting_and_is_dropped_when_switched_off() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
    state.settings.detection.story_appearance = true;
    let mut hub = Hub::default();
    hub.feed(&state, &id, feed_of(&[]), Instant::now());
    assert!(feed_of(&[person_at(0.2)]).seen[0].hist.is_some());
    state.settings.detection.story_appearance = false;
    hub.feed(&state, &id, feed_of(&[]), Instant::now());
    assert!(feed_of(&[person_at(0.2)]).seen[0].hist.is_none());
}

#[test]
fn no_mcp_tool_reads_story() {
    let sources = [
        include_str!("../../../camdeck-mcp-proto/src/lib.rs"),
        include_str!("../../../peeper-mcp/src/lib.rs"),
        include_str!("../mcp.rs"),
        include_str!("../mcp_http.rs"),
    ];
    for src in sources {
        for needle in ["camdeck_sitemap", "crate::story", "Story", "story_"] {
            assert!(!src.contains(needle), "an MCP source mentions {needle}");
        }
    }
}

#[test]
fn site_names_fed_cameras_and_marks_slow_ones() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let state = state_with(std::slice::from_ref(&id), vehicles_only());
    let mut hub = Hub::default();
    let mut t = Instant::now();
    for _ in 0..6 {
        hub.feed(&state, &id, feed_of(&[]), t);
        t += SLOW;
    }
    let site = hub.site(|key| super::site::camera_name(&state, key));
    assert_eq!(site.cameras.len(), 1);
    assert_eq!(site.cameras[0].name, state.display_name(&id));
    assert_eq!(site.cameras[0].hold, Some(super::site::Hold::Slow));
    assert!(site.links.is_empty() && site.stories.is_empty());
    let gone = CameraKey("gone".into());
    assert_eq!(super::site::camera_name(&state, &gone), "gone");
}

#[test]
fn nothing_is_learned_while_story_tracking_is_off() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
    state.settings.detection.story_tracking = false;
    state.settings.detection.story_appearance = true;
    let mut hub = Hub::default();
    walk_through(&mut hub, &state, &id, Instant::now());
    assert!(hub.stories().is_empty());
    assert_eq!(hub.camera_keys().count(), 0);
    assert!(
        feed_of(&[person_at(0.2)]).seen[0].hist.is_none(),
        "the tap takes no histogram either"
    );
}

#[test]
fn switching_story_tracking_off_wipes_everything() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
    state.settings.detection.story_appearance = true;
    let mut hub = Hub::default();
    let t = walk_through(&mut hub, &state, &id, Instant::now());
    assert!(!hub.stories().is_empty());
    assert!(hub.camera_keys().count() > 0);
    state.settings.detection.story_tracking = false;
    // The UI poll follows the setting even when no frame arrives.
    assert!(!hub.follow_settings(&state));
    assert!(hub.stories().is_empty());
    assert_eq!(hub.camera_keys().count(), 0);
    assert_eq!(hub.held_hists(), 0);
    hub.tick(&state, t + Duration::from_secs(1));
    assert!(hub.stories().is_empty());
}

#[test]
fn appearance_switch_reaches_the_tap_without_a_frame() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
    state.settings.detection.story_appearance = true;
    let mut hub = Hub::default();
    hub.follow_settings(&state);
    assert!(feed_of(&[person_at(0.2)]).seen[0].hist.is_some());
    state.settings.detection.story_appearance = false;
    hub.follow_settings(&state);
    assert!(feed_of(&[person_at(0.2)]).seen[0].hist.is_none());
}

#[test]
fn tracks_that_die_unconfirmed_leave_no_histogram() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
    state.settings.detection.story_appearance = true;
    let mut hub = Hub::default();
    let mut t = Instant::now();
    // One-frame blips never confirm a track, so they never end with an event.
    for i in 0..40u8 {
        let x = 0.02 * f32::from(i % 40);
        hub.feed(&state, &id, feed_of(&[person_at(x)]), t);
        t += FAST;
        hub.feed(&state, &id, feed_of(&[]), t);
        t += FAST;
    }
    for _ in 0..20 {
        hub.feed(&state, &id, feed_of(&[]), t);
        t += FAST;
    }
    assert_eq!(hub.held_hists(), 0);
}

#[test]
fn a_paused_camera_keeps_no_histogram() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
    state.settings.detection.story_appearance = true;
    let mut hub = Hub::default();
    let mut t = Instant::now();
    for i in 0..4u8 {
        hub.feed(&state, &id, feed_of(&[person_at(0.1 * f32::from(i))]), t);
        t += FAST;
    }
    assert!(hub.held_hists() > 0);
    state.ptz_moves.insert(id.clone(), 1);
    hub.feed(&state, &id, feed_of(&[person_at(0.5)]), t);
    assert_eq!(hub.held_hists(), 0);
}
