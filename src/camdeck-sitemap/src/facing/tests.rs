use std::time::Instant;

use camdeck_geo::{Estimate, Source};

use super::*;
use crate::pose::CameraPose;
use crate::pose_watch::{MoveCause, on_ptz, on_settled};

fn est(v: f32) -> Estimate<f32> {
    Estimate {
        value: v,
        cov: 0.25,
        source: Source::Default,
    }
}

fn pose(yaw: f32) -> CameraPose {
    CameraPose {
        xy: Estimate {
            value: [0.0, 0.0],
            cov: [[1.0, 0.0], [0.0, 1.0]],
            source: Source::Default,
        },
        height_m: est(3.0),
        yaw_deg: est(yaw),
        tilt_deg: est(30.0),
        hfov_deg: est(90.0),
        distortion: [0.0, 0.0],
        reach_set_m: None,
    }
}

fn home(yaw: f32) -> PoseState {
    PoseState::Known {
        view: View::Home,
        pose: pose(yaw),
    }
}

fn clues(state: Option<&PoseState>, turned_deg: Option<f32>) -> Clues<'_> {
    Clues {
        state,
        stored_yaw: 40.0,
        turned_deg,
        guessed: false,
    }
}

fn no_views(_: View) -> Option<f32> {
    None
}

fn stored(yaw: f32, source: FacingSource) -> Facing {
    Facing::Known(Heading {
        yaw_deg: yaw,
        source,
        guessed: false,
    })
}

fn yaw_of(f: Facing) -> f32 {
    f.heading().map_or(f32::NAN, |h| h.yaw_deg)
}

#[test]
fn a_known_pose_shows_its_stored_heading() {
    let s = home(40.0);
    assert_eq!(
        facing(&clues(Some(&s), None), no_views),
        stored(40.0, FacingSource::Stored)
    );
    // No tracker entry means the stored pose applies.
    assert_eq!(
        facing(&clues(None, None), no_views),
        stored(40.0, FacingSource::Stored)
    );
}

#[test]
fn a_guess_stays_marked_as_a_guess() {
    let s = home(40.0);
    let mut c = clues(Some(&s), Some(30.0));
    c.guessed = true;
    let h = facing(&c, no_views).heading();
    assert_eq!(h.map(|h| h.guessed), Some(true));
}

#[test]
fn a_manual_move_makes_the_direction_unknown() {
    let mut s = home(40.0);
    on_ptz(&mut s, MoveCause::Manual, Instant::now());
    assert_eq!(facing(&clues(Some(&s), None), no_views), Facing::Unknown);
    on_ptz(&mut s, MoveCause::TapToPoint, Instant::now());
    assert_eq!(facing(&clues(Some(&s), None), no_views), Facing::Unknown);
}

#[test]
fn a_preset_recall_shows_the_stored_heading_of_that_preset_view() {
    let mut s = home(40.0);
    on_ptz(&mut s, MoveCause::ScheduledPreset(3), Instant::now());
    let views = |v: View| (v == View::Preset(3)).then_some(200.0);
    assert_eq!(
        facing(&clues(Some(&s), None), views),
        stored(200.0, FacingSource::Preset(3))
    );
    // A preset the map has no view for says nothing.
    on_ptz(&mut s, MoveCause::ScheduledPreset(4), Instant::now());
    assert_eq!(facing(&clues(Some(&s), None), views), Facing::Unknown);
}

#[test]
fn a_reported_pan_turns_the_stored_heading() {
    let mut track = PanTrack::default();
    assert!(track.report(0.10, true)); // anchor: the stored home view applies
    let mut s = home(40.0);
    on_ptz(&mut s, MoveCause::Manual, Instant::now());
    track.moved();
    assert_eq!(track.turned_deg(PAN_DEG_PER_UNIT), None);
    assert_eq!(
        facing(
            &clues(Some(&s), track.turned_deg(PAN_DEG_PER_UNIT)),
            no_views
        ),
        Facing::Unknown
    );
    assert!(track.report(0.60, false)); // +0.5 unit = 90 degrees clockwise
    let f = facing(
        &clues(Some(&s), track.turned_deg(PAN_DEG_PER_UNIT)),
        no_views,
    );
    assert_eq!(f.heading().map(|h| h.source), Some(FacingSource::Reported));
    assert!((yaw_of(f) - 130.0).abs() < 0.01, "{f:?}");
}

#[test]
fn a_report_wins_over_a_preset_guess() {
    let mut s = home(40.0);
    on_ptz(&mut s, MoveCause::ScheduledPreset(3), Instant::now());
    let views = |_: View| Some(200.0);
    let f = facing(&clues(Some(&s), Some(-90.0)), views);
    assert_eq!(f.heading().map(|h| h.source), Some(FacingSource::Reported));
    assert!((yaw_of(f) - 310.0).abs() < 0.01, "{f:?}");
}

#[test]
fn a_turn_made_outside_peeper_is_shown_even_while_the_pose_is_known() {
    let s = home(40.0);
    let f = facing(&clues(Some(&s), Some(45.0)), no_views);
    assert_eq!(f.heading().map(|h| h.source), Some(FacingSource::Reported));
    assert!((yaw_of(f) - 85.0).abs() < 0.01);
    // Reading noise does not replace the stored heading.
    assert_eq!(
        facing(&clues(Some(&s), Some(0.4)), no_views),
        stored(40.0, FacingSource::Stored)
    );
}

#[test]
fn a_rematch_makes_the_direction_known_again() {
    let mut s = home(40.0);
    on_ptz(&mut s, MoveCause::Manual, Instant::now());
    on_settled(&mut s, View::Home, Some(&pose(40.0)), false);
    assert_eq!(facing(&clues(Some(&s), None), no_views), Facing::Unknown);
    let mut s = home(40.0);
    on_ptz(&mut s, MoveCause::ScheduledPreset(2), Instant::now());
    on_settled(&mut s, View::Preset(2), Some(&pose(250.0)), true);
    assert_eq!(
        facing(&clues(Some(&s), None), no_views),
        stored(250.0, FacingSource::Stored)
    );
}

#[test]
fn the_anchor_is_only_taken_while_the_home_view_applies() {
    let mut track = PanTrack::default();
    assert!(track.report(0.3, false));
    assert_eq!(track.turned_deg(PAN_DEG_PER_UNIT), None);
    assert!(track.report(0.3, true));
    assert_eq!(track.turned_deg(PAN_DEG_PER_UNIT), Some(0.0));
    // A repeat within the noise changes nothing; a non-number is ignored.
    assert!(!track.report(0.302, true));
    assert!(!track.report(f32::NAN, true));
    assert!(track.report(0.4, true));
    assert!((track.turned_deg(PAN_DEG_PER_UNIT).unwrap_or(f32::NAN) - 18.0).abs() < 0.01);
}

#[test]
fn a_turn_wraps_to_the_short_way_round() {
    let mut track = PanTrack::default();
    track.report(0.9, true);
    track.report(-0.9, false); // across the ±1 seam: 36 degrees clockwise
    assert!((track.turned_deg(PAN_DEG_PER_UNIT).unwrap_or(f32::NAN) - 36.0).abs() < 0.01);
    let s = home(350.0);
    let mut c = clues(Some(&s), Some(36.0));
    c.stored_yaw = 350.0;
    assert!((yaw_of(facing(&c, no_views)) - 26.0).abs() < 0.01);
}

#[test]
fn a_measured_range_scales_the_turn() {
    let mut track = PanTrack::default();
    track.report(0.0, true);
    track.report(0.25, false);
    // A camera that turns 340 degrees over -1..1 has 170 degrees per unit.
    assert!((track.turned_deg(170.0).unwrap_or(f32::NAN) - 42.5).abs() < 0.01);
}
