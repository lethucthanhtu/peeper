use std::time::{Duration, Instant};

use camdeck_geo::{Estimate, Source};

use super::*;
use crate::key::{CameraKey, Class, ViewKey};
use crate::pose::CameraPose;
use crate::story::StoryEngine;
use crate::tracker::{TrackEvent, TrackId};

fn est(v: f32) -> Estimate<f32> {
    Estimate {
        value: v,
        cov: 0.25,
        source: Source::Default,
    }
}

fn pose() -> CameraPose {
    CameraPose {
        xy: Estimate {
            value: [1.0, 2.0],
            cov: [[1.0, 0.0], [0.0, 1.0]],
            source: Source::Default,
        },
        height_m: est(3.0),
        yaw_deg: est(90.0),
        tilt_deg: est(30.0),
        hfov_deg: est(100.0),
        distortion: [0.0, 0.0],
        reach_set_m: None,
    }
}

fn known(view: View) -> PoseState {
    PoseState::Known { view, pose: pose() }
}

fn cam() -> CameraKey {
    CameraKey("cam-a".to_string())
}

fn vk(view: View) -> ViewKey {
    ViewKey {
        camera: cam(),
        view,
    }
}

fn ended() -> TrackEvent {
    TrackEvent::Ended {
        id: TrackId::fresh(),
        at: [0.5, 0.5],
        heading: 0.0,
        speed: 0.0,
        class: Class::Person,
    }
}

#[test]
fn ptz_move_sets_pose_unknown_and_pauses_story() {
    let t0 = Instant::now();
    let mut story = StoryEngine::new();
    let mut s = known(View::Home);
    sync_story(&s, &cam(), &mut story);
    assert!(story.on_end(&vk(View::Home), &ended(), None, t0).is_some());

    on_ptz(&mut s, MoveCause::Manual, t0);
    sync_story(&s, &cam(), &mut story);

    assert!(!s.is_known());
    assert!(s.pose().is_none(), "no pose may be drawn from a stale view");
    assert!(story.on_end(&vk(View::Home), &ended(), None, t0).is_none());
}

#[test]
fn preset_recall_revalidates_on_reference_match() {
    let t0 = Instant::now();
    let mut s = known(View::Home);
    on_ptz(&mut s, MoveCause::ScheduledPreset(2), t0);
    assert_eq!(
        s,
        PoseState::Settling {
            since: t0,
            expect: Some(View::Preset(2))
        }
    );

    let stored = pose();
    on_settled(&mut s, View::Preset(2), Some(&stored), true);

    assert_eq!(
        s,
        PoseState::Known {
            view: View::Preset(2),
            pose: stored
        }
    );
}

#[test]
fn no_match_stays_unknown_until_build() {
    let t0 = Instant::now();
    let mut s = known(View::Home);
    on_ptz(&mut s, MoveCause::TapToPoint, t0);

    let stored = pose();
    on_settled(&mut s, View::Home, Some(&stored), false);
    assert_eq!(s, PoseState::Unknown { since: t0 });

    // A later settle report does not resurrect the pose; only a build does.
    on_settled(&mut s, View::Home, Some(&stored), true);
    assert_eq!(s, PoseState::Unknown { since: t0 });
}

#[test]
fn match_without_stored_reference_stays_unknown() {
    let t0 = Instant::now();
    let mut s = known(View::Home);
    on_ptz(&mut s, MoveCause::Manual, t0);
    on_settled(&mut s, View::Preset(5), None, true);
    assert_eq!(s, PoseState::Unknown { since: t0 });
}

#[test]
fn settle_waits_for_scene_jump_or_10s() {
    let t0 = Instant::now();
    let mut s = known(View::Home);
    on_ptz(&mut s, MoveCause::Manual, t0);

    assert!(!ready_to_match(&s, false, t0 + Duration::from_secs(9)));
    assert!(ready_to_match(&s, false, t0 + Duration::from_secs(10)));
    assert!(ready_to_match(&s, true, t0 + Duration::from_secs(1)));

    // A second move restarts the wait.
    let t1 = t0 + Duration::from_secs(8);
    on_ptz(&mut s, MoveCause::Manual, t1);
    assert!(!ready_to_match(&s, false, t0 + Duration::from_secs(12)));
    assert!(ready_to_match(&s, false, t1 + SETTLE_TIMEOUT));

    // Nothing to match for a camera that is not settling.
    assert!(!ready_to_match(&known(View::Home), true, t1));
}

#[test]
fn zone_learning_paused_while_unknown() {
    let t0 = Instant::now();
    let mut story = StoryEngine::new();
    let mut s = known(View::Home);
    on_ptz(&mut s, MoveCause::Manual, t0);
    sync_story(&s, &cam(), &mut story);

    story.on_end(&vk(View::Home), &ended(), None, t0);
    assert!(story.zones().zones(&vk(View::Home)).is_empty());

    on_settled(&mut s, View::Home, Some(&pose()), true);
    sync_story(&s, &cam(), &mut story);
    story.on_end(&vk(View::Home), &ended(), None, t0);
    assert_eq!(story.zones().zones(&vk(View::Home)).len(), 1);
}
