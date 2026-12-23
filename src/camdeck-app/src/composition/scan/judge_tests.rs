//! The home judgement from fake poses, fake grabs and fake locates.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::ready;

use camdeck_media::frame_after::FRAME_AFTER_TIMEOUT;
use camdeck_pano::manifest::{FramePose, FrameRecord, StitchResult};

use super::super::check::Reason;
use super::super::locate::{Located, TIMEOUT};
use super::*;
use crate::detect::privacy::DEADLINE;

fn home(yaw: f64) -> HomePose {
    HomePose { yaw, pitch: 2.0 }
}

fn seen(yaw: f64, pitch: f64) -> Outcome {
    Outcome::Located(Located {
        yaw,
        pitch,
        inliers: 80,
    })
}

fn says(at: HomePose, yaw: f64) -> HomeCheck {
    judge(&at, seen(yaw, at.pitch))
}

#[test]
fn near_the_home_yaw_is_home_and_far_is_elsewhere() {
    assert_eq!(says(home(0.0), 0.0), HomeCheck::Home);
    assert_eq!(says(home(0.0), 3.0), HomeCheck::Elsewhere);
    assert_eq!(says(home(0.0), -3.0), HomeCheck::Elsewhere);
}

#[test]
fn the_tolerance_edge_is_home() {
    for off in [1.4, -1.4, HOME_TOLERANCE_DEG] {
        assert_eq!(says(home(10.0), 10.0 + off), HomeCheck::Home, "{off}");
    }
    for off in [1.6, -1.6] {
        assert_eq!(says(home(10.0), 10.0 + off), HomeCheck::Elsewhere, "{off}");
    }
}

#[test]
fn the_yaw_wraps_around_north() {
    assert_eq!(says(home(359.0), 0.5), HomeCheck::Home);
    assert_eq!(says(home(359.0), 1.0), HomeCheck::Elsewhere);
    assert_eq!(says(home(0.5), 359.0), HomeCheck::Home);
    assert_eq!(says(home(-179.5), 179.5), HomeCheck::Home);
}

#[test]
fn a_home_yaw_other_than_zero_is_compared_with_itself() {
    assert_eq!(says(home(90.0), 90.5), HomeCheck::Home);
    assert_eq!(says(home(90.0), 0.5), HomeCheck::Elsewhere);
}

#[test]
fn a_pitch_far_off_says_nothing() {
    let at = home(0.0);
    assert_eq!(judge(&at, seen(0.0, at.pitch + 5.5)), HomeCheck::Unknown);
    assert_eq!(judge(&at, seen(0.0, at.pitch - 5.5)), HomeCheck::Unknown);
    assert_eq!(judge(&at, seen(0.0, at.pitch + 4.5)), HomeCheck::Home);
}

#[test]
fn a_picture_that_was_not_placed_says_nothing() {
    for reason in [Reason::NoMatch, Reason::NoFrame, Reason::Helper] {
        assert_eq!(
            judge(&home(0.0), Outcome::NotLocated(reason)),
            HomeCheck::Unknown
        );
    }
}

fn pose(index: u32, yaw: f64) -> FramePose {
    FramePose {
        index,
        yaw,
        pitch: 2.0,
        roll: 0.0,
        confidence: 1.0,
    }
}

fn record(index: u32, preset: u32) -> FrameRecord {
    FrameRecord {
        index,
        file: format!("frames/{index:02}.jpg"),
        anchor: Anchor::Preset(preset),
        captured: "2026-12-10T01:09:11Z".into(),
        settle_ms: 1000,
        unstable: false,
        masks: Vec::new(),
        pulse: None,
        measured_shift: None,
    }
}

/// Frame 0 at preset 5 and frame 1 at preset 1 (home); the poses are listed in the order given.
fn manifest(poses: Vec<FramePose>, unregistered: Vec<u32>) -> ScanManifest {
    let json = r#"{"version":1,"id":"a","device_id":"b","created":"c","mode":"preset",
        "outcome":"done","hfov_prior_deg":90.0,"home_preset":1,"exclusions":{},"frames":[]}"#;
    let mut m = ScanManifest::from_json(json).expect("manifest");
    m.frames = vec![record(0, 5), record(1, 1)];
    m.stitch = Some(StitchResult {
        status: StitchStatus::Ok,
        focal_px: 800.0,
        hfov_deg: None,
        width: 4000,
        height: 1000,
        yaw_range_deg: [-90.0, 90.0],
        pitch_range_deg: [-20.0, 20.0],
        poses,
        unregistered,
    });
    m
}

#[test]
fn the_home_frame_is_found_by_its_index_and_not_its_place_in_the_list() {
    let m = manifest(vec![pose(1, 40.0), pose(0, -30.0)], Vec::new());
    assert_eq!(
        home_pose(&m),
        Some(HomePose {
            yaw: 40.0,
            pitch: 2.0
        })
    );
}

#[test]
fn a_home_frame_that_was_not_placed_gives_no_pose_and_no_stand_in() {
    assert_eq!(home_pose(&manifest(vec![pose(0, 0.0)], Vec::new())), None);
    assert_eq!(
        home_pose(&manifest(vec![pose(0, 0.0), pose(1, 9.0)], vec![1])),
        None
    );
}

#[test]
fn a_scan_without_a_home_preset_or_a_good_stitch_gives_no_pose() {
    let mut m = manifest(vec![pose(1, 40.0)], Vec::new());
    m.home_preset = None;
    assert_eq!(home_pose(&m), None);
    let mut m = manifest(vec![pose(1, 40.0)], Vec::new());
    m.home_preset = Some(7);
    assert_eq!(home_pose(&m), None);
    let mut m = manifest(vec![pose(1, 40.0)], Vec::new());
    m.stitch.as_mut().expect("stitch").status = StitchStatus::Failed;
    assert_eq!(home_pose(&m), None);
    m.stitch = None;
    assert_eq!(home_pose(&m), None);
}

/// The grab times asked for, the pictures handed out, the pictures the locate got, and the
/// answers to give in turn.
struct Script {
    grabs: RefCell<Vec<Instant>>,
    pictures: RefCell<VecDeque<Option<RgbImage>>>,
    asked: RefCell<Vec<Option<RgbImage>>>,
    answers: RefCell<VecDeque<Outcome>>,
}

impl Script {
    fn new(pictures: Vec<Option<RgbImage>>, answers: Vec<Outcome>) -> Self {
        Self {
            grabs: RefCell::default(),
            pictures: RefCell::new(pictures.into()),
            asked: RefCell::default(),
            answers: RefCell::new(answers.into()),
        }
    }

    async fn run(&self, first: Instant) -> HomeCheck {
        check_home(
            &home(0.0),
            first,
            |at| {
                self.grabs.borrow_mut().push(at);
                ready(self.pictures.borrow_mut().pop_front().flatten())
            },
            |frame: Option<RgbImage>| {
                let none = frame.is_none();
                self.asked.borrow_mut().push(frame);
                if none {
                    return ready(Outcome::NotLocated(Reason::NoFrame));
                }
                let answer = self.answers.borrow_mut().pop_front();
                ready(answer.expect("one answer left"))
            },
        )
        .await
    }
}

/// A picture filled with `shade`, so that two shades are two different pictures.
fn picture(shade: u8) -> Option<RgbImage> {
    Some(RgbImage::from_pixel(4, 4, image::Rgb([shade; 3])))
}

#[tokio::test]
async fn a_camera_at_home_is_asked_once_from_the_given_time_on() {
    let s = Script::new(vec![picture(0), picture(1)], vec![seen(0.5, 2.0)]);
    let first = Instant::now();
    assert_eq!(s.run(first).await, HomeCheck::Home);
    assert_eq!(s.grabs.borrow()[0], first);
    assert_eq!(*s.asked.borrow(), vec![picture(1)]);
}

#[tokio::test]
async fn a_stalled_stream_gives_no_verdict_and_asks_no_helper() {
    let s = Script::new(vec![picture(0); 9], Vec::new());
    assert_eq!(s.run(Instant::now()).await, HomeCheck::Unknown);
    assert_eq!(s.grabs.borrow().len(), 1 + FRESH_TRIES as usize);
    assert_eq!(*s.asked.borrow(), vec![None]);
}

#[tokio::test]
async fn a_stream_that_comes_back_is_judged_by_its_new_picture() {
    let old_then_new = vec![picture(0), picture(0), picture(1)];
    let s = Script::new(old_then_new, vec![seen(0.0, 2.0)]);
    assert_eq!(s.run(Instant::now()).await, HomeCheck::Home);
    assert_eq!(*s.asked.borrow(), vec![picture(1)]);
}

#[tokio::test]
async fn a_camera_still_turning_gets_a_second_look_four_seconds_later() {
    let s = Script::new(
        vec![picture(0), picture(1), picture(2), picture(3)],
        vec![seen(30.0, 2.0), seen(0.0, 2.0)],
    );
    let before = Instant::now();
    assert_eq!(s.run(before).await, HomeCheck::Home);
    assert_eq!(*s.asked.borrow(), vec![picture(1), picture(3)]);
    let grabs = s.grabs.borrow();
    assert_eq!(grabs[0], before);
    assert!(grabs[2] >= before + ScanBudget::HOME_SETTLE);
}

#[tokio::test]
async fn a_camera_elsewhere_both_times_is_elsewhere_after_two_looks_only() {
    let s = Script::new(
        (0..6).map(picture).collect(),
        vec![seen(30.0, 2.0), seen(31.0, 2.0), seen(0.0, 2.0)],
    );
    assert_eq!(s.run(Instant::now()).await, HomeCheck::Elsewhere);
    assert_eq!(s.asked.borrow().len(), 2);
}

#[tokio::test]
async fn the_second_answer_stands_even_when_it_says_nothing() {
    let s = Script::new(vec![picture(0), picture(1), None], vec![seen(30.0, 2.0)]);
    assert_eq!(s.run(Instant::now()).await, HomeCheck::Unknown);
    assert_eq!(s.asked.borrow().len(), 2);
}

#[tokio::test]
async fn no_picture_or_no_place_is_unknown_with_no_second_look() {
    let s = Script::new(vec![None], Vec::new());
    assert_eq!(s.run(Instant::now()).await, HomeCheck::Unknown);
    assert_eq!(s.asked.borrow().len(), 1);
    let lost = Outcome::NotLocated(Reason::NoMatch);
    let s = Script::new(vec![picture(0), picture(1)], vec![lost]);
    assert_eq!(s.run(Instant::now()).await, HomeCheck::Unknown);
    assert_eq!(s.asked.borrow().len(), 1);
}

#[test]
fn two_looks_that_take_their_longest_fit_the_time_of_the_check() {
    let grabs = FRAME_AFTER_TIMEOUT * (1 + FRESH_TRIES) + FRESH_GAP * FRESH_TRIES;
    let look = ScanBudget::HOME_SETTLE + grabs + DEADLINE + TIMEOUT;
    assert!(look * 2 <= ScanBudget::HOME_CHECK);
}
