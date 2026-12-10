//! Tests of the site map sub-reducer: build flow, PTZ forwarding, edits and the guarantee that no
//! effect can move a camera.

use std::path::Path;
use std::time::{Duration, Instant};

use camdeck_config::model::{CameraConfig, Config, Layout, ScheduleTime};
use camdeck_config::paths::DataDir;
use camdeck_core::ids::{DeviceId, PresetId, PresetKey, ProviderId};
use camdeck_core::traits::PtzVelocity;
use camdeck_sitemap::build::{Answer, BuildState, Frames};
use camdeck_sitemap::model::{Opened, OwnerEdit, SiteFile};
use camdeck_sitemap::pose::PoseState;
use camdeck_sitemap::{CameraKey, View, ViewKey};

use super::*;
use crate::state::{AppState, Effect, Msg, PtzCmd};

mod daylight;
mod offline;

fn dev(n: u8) -> DeviceId {
    DeviceId::new(format!("synthetic-cam-{n}"))
}

fn state_with(n: u8) -> AppState {
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let mut cfg = Config::default();
    for i in 0..n {
        cfg.camera.push(CameraConfig::new(
            dev(i),
            format!("Camera {i}"),
            ProviderId::lan(),
            PresetKey::new("generic"),
            format!("192.0.2.{}", 10 + i),
        ));
    }
    AppState::new(&dir, &cfg, Layout::default())
}

fn key(n: u8) -> CameraKey {
    CameraKey(dev(n).as_str().to_owned())
}

fn run(state: &mut AppState, m: SitemapMsg) -> Vec<SitemapEffect> {
    unwrap_all(update(state, m))
}

/// Every effect the sub-reducer returns must be a site map effect.
fn unwrap_all(effects: Vec<Effect>) -> Vec<SitemapEffect> {
    effects
        .into_iter()
        .map(|e| match e {
            Effect::Sitemap(e) => e,
            other => panic!("the site map returned a foreign effect: {other:?}"),
        })
        .collect()
}

fn analysis(n: u8) -> Box<CameraAnalysis> {
    Box::new(CameraAnalysis::unmeasured(key(n)))
}

/// Drives a build of `n` daytime cameras up to the solver and returns the solved site.
fn solved_site(state: &mut AppState, n: u8) -> SiteFile {
    run(state, SitemapMsg::StartBuild);
    for i in 0..n {
        run(
            state,
            SitemapMsg::Grabbed {
                cam: key(i),
                frames: Frames::Day,
            },
        );
    }
    let mut last = Vec::new();
    for i in 0..n {
        last = run(
            state,
            SitemapMsg::Analysed {
                cam: key(i),
                analysis: Some(analysis(i)),
            },
        );
    }
    site_from(&last)
}

/// The site the runner would build for the Solve effect in `fx`.
fn site_from(fx: &[SitemapEffect]) -> SiteFile {
    let Some(SitemapEffect::Solve {
        cams,
        analyses,
        confirmed,
        previous,
    }) = fx.first().cloned()
    else {
        panic!("expected a Solve effect, got {fx:?}");
    };
    build_all(
        &cams,
        &analyses,
        confirmed.as_ref(),
        previous.as_deref(),
        1,
        false,
    )
    .expect("a site")
}

fn known_view(state: &AppState, n: u8) -> ViewKey {
    state
        .sitemap
        .site
        .as_ref()
        .and_then(|s| s.cameras.keys().find(|k| k.camera == key(n)).cloned())
        .expect("camera on the map")
}

#[test]
fn load_asks_the_runner_to_read_the_file() {
    let mut st = state_with(1);
    assert_eq!(run(&mut st, SitemapMsg::Load), vec![SitemapEffect::Load]);
}

#[test]
fn loaded_site_is_shown_and_its_cameras_are_known() {
    let mut st = state_with(2);
    let site = solved_site(&mut st, 2);
    let mut fresh = state_with(2);
    run(
        &mut fresh,
        SitemapMsg::Loaded(Some(Box::new(Opened {
            file: site.clone(),
            read_only: false,
        }))),
    );
    assert_eq!(fresh.sitemap.site.as_ref(), Some(&site));
    assert_eq!(fresh.sitemap.poses.len(), site.cameras.len());
    assert!(fresh.sitemap.poses.values().all(PoseState::is_known));
}

#[test]
fn start_build_grabs_stills_for_every_camera() {
    let mut st = state_with(2);
    let fx = run(&mut st, SitemapMsg::StartBuild);
    let cams: Vec<_> = fx
        .iter()
        .filter_map(|e| match e {
            SitemapEffect::GrabStills { cam, n, .. } => Some((cam.clone(), *n)),
            _ => None,
        })
        .collect();
    assert_eq!(cams, vec![(key(0), 5), (key(1), 5)]);
    assert_eq!(*st.sitemap.build.state(), BuildState::Capturing);
}

#[test]
fn start_build_without_cameras_fails_softly() {
    let mut st = state_with(0);
    assert!(run(&mut st, SitemapMsg::StartBuild).is_empty());
    assert!(matches!(st.sitemap.build.state(), BuildState::Failed(_)));
}

#[test]
fn night_cameras_keep_their_place_in_the_map() {
    let mut st = state_with(1);
    run(&mut st, SitemapMsg::StartBuild);
    let fx = run(
        &mut st,
        SitemapMsg::Grabbed {
            cam: key(0),
            frames: Frames::Night,
        },
    );
    assert_eq!(
        fx,
        vec![
            SitemapEffect::Solve {
                cams: vec![key(0)],
                analyses: Vec::new(),
                confirmed: None,
                previous: None,
            },
            SitemapEffect::DeleteStills,
        ]
    );
    assert_eq!(*st.sitemap.build.state(), BuildState::Draft);
    assert_eq!(st.sitemap.build.summary().night, 1);
}

#[test]
fn analysis_results_reach_the_solver() {
    let mut st = state_with(2);
    let site = solved_site(&mut st, 2);
    assert_eq!(site.cameras.len(), 2);
}

#[test]
fn solved_draft_is_saved_and_asks_one_question() {
    let mut st = state_with(2);
    let site = solved_site(&mut st, 2);
    let fx = run(&mut st, SitemapMsg::Solved(Box::new(site.clone())));
    assert!(
        fx.iter()
            .any(|e| matches!(e, SitemapEffect::Save(s) if **s == site))
    );
    assert!(matches!(st.sitemap.build.state(), BuildState::Asking(_)));
    assert_eq!(st.sitemap.site.as_ref(), Some(&site));
}

#[test]
fn answering_yes_solves_again_with_the_confirmed_value() {
    let mut st = state_with(2);
    let site = solved_site(&mut st, 2);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    let fx = run(&mut st, SitemapMsg::Answer(Answer::Yes));
    let Some(SitemapEffect::Solve {
        confirmed,
        previous,
        analyses,
        ..
    }) = fx.first()
    else {
        panic!("expected Solve, got {fx:?}");
    };
    assert!(confirmed.is_some());
    assert!(previous.is_some());
    assert_eq!(
        analyses.len(),
        2,
        "the analyses are kept until the draft is final"
    );
}

#[test]
fn looks_are_wiped_once_the_draft_waits_for_the_owner() {
    let mut st = state_with(2);
    let site = solved_site(&mut st, 2);
    let px: Vec<u8> = (0..16 * 16).flat_map(|_| [40, 80, 200, 255]).collect();
    let hist = camdeck_sitemap::appearance::Hist::from_bgra(&px, 16, 16, 64, [0.0, 0.0, 1.0, 1.0])
        .expect("a 16x16 frame");
    for a in st.sitemap.analyses.values_mut() {
        a.seen.push(Sighting {
            still: 0,
            foot: [8.0, 16.0],
            look: Some(Look::new(hist.clone())),
        });
    }
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    assert!(matches!(st.sitemap.build.state(), BuildState::Asking(_)));
    // The owner may answer much later; no look waits for them.
    let looks = st.sitemap.analyses.values().flat_map(|a| &a.seen);
    assert!(
        looks.clone().count() > 0,
        "the people stay for the re-solve"
    );
    assert!(looks.into_iter().all(|s| s.look.is_none()));
}

#[test]
fn skipping_the_question_finishes_the_build() {
    let mut st = state_with(2);
    let site = solved_site(&mut st, 2);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    run(&mut st, SitemapMsg::Answer(Answer::Skip));
    assert_eq!(*st.sitemap.build.state(), BuildState::Ready);
    assert!(st.sitemap.analyses.is_empty());
}

#[test]
fn cancel_deletes_the_stills_and_a_late_solve_is_ignored() {
    let mut st = state_with(1);
    run(&mut st, SitemapMsg::StartBuild);
    let fx = run(&mut st, SitemapMsg::CancelBuild);
    assert_eq!(fx, vec![SitemapEffect::DeleteStills]);
    assert_eq!(*st.sitemap.build.state(), BuildState::Idle);
    let mut other = state_with(1);
    let site = solved_site(&mut other, 1);
    assert!(run(&mut st, SitemapMsg::Solved(Box::new(site))).is_empty());
    assert!(st.sitemap.site.is_none());
}

#[test]
fn a_newer_file_is_never_rebuilt_or_edited() {
    let mut st = state_with(1);
    let site = solved_site(&mut st, 1);
    let view = site.cameras.keys().next().cloned().expect("a view");
    run(
        &mut st,
        SitemapMsg::Loaded(Some(Box::new(Opened {
            file: site,
            read_only: true,
        }))),
    );
    assert!(run(&mut st, SitemapMsg::StartBuild).is_empty());
    let fx = run(
        &mut st,
        SitemapMsg::Edit(view, OwnerEdit::CameraHeight(4.0)),
    );
    assert!(fx.is_empty());
}

#[test]
fn an_unreadable_file_locks_the_map_so_a_build_cannot_overwrite_it() {
    let mut st = state_with(1);
    assert!(run(&mut st, SitemapMsg::Unreadable).is_empty());
    assert!(st.sitemap.read_only);
    assert!(st.sitemap.site.is_none());
    assert!(run(&mut st, SitemapMsg::StartBuild).is_empty());
    assert!(matches!(st.sitemap.build.state(), BuildState::Idle));
}

#[test]
fn editing_a_camera_updates_the_map_and_saves() {
    let mut st = state_with(1);
    let site = solved_site(&mut st, 1);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    run(&mut st, SitemapMsg::Answer(Answer::Skip));
    let view = known_view(&st, 0);
    let fx = run(
        &mut st,
        SitemapMsg::Edit(view.clone(), OwnerEdit::CameraHeight(4.5)),
    );
    let site = st.sitemap.site.as_ref().expect("site");
    assert_eq!(site.cameras[&view].height_m.value, 4.5);
    assert!(matches!(fx.as_slice(), [SitemapEffect::Save(s)] if **s == *site));
}

#[test]
fn an_edit_that_is_not_a_number_changes_nothing() {
    let mut st = state_with(1);
    let site = solved_site(&mut st, 1);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    let view = known_view(&st, 0);
    let fx = run(
        &mut st,
        SitemapMsg::Edit(view, OwnerEdit::CameraYaw(f32::NAN)),
    );
    assert!(fx.is_empty());
}

#[test]
fn renaming_a_blind_spot_saves_and_blank_clears() {
    let mut st = state_with(2);
    let mut site = solved_site(&mut st, 2);
    if site.blind_spots.is_empty() {
        return; // the synthetic layout may leave no gap; the rename path needs one
    }
    let key = site.blind_spots[0].key;
    site.blind_spots[0].name = None;
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    let fx = run(
        &mut st,
        SitemapMsg::RenameBlindSpot {
            key,
            name: Some("  Side gate ".to_owned()),
        },
    );
    assert_eq!(fx.len(), 1);
    let named = st.sitemap.site.as_ref().expect("site").blind_spots[0]
        .name
        .clone();
    assert_eq!(named.as_deref(), Some("Side gate"));
    run(
        &mut st,
        SitemapMsg::RenameBlindSpot {
            key,
            name: Some("   ".into()),
        },
    );
    assert_eq!(
        st.sitemap.site.as_ref().expect("site").blind_spots[0].name,
        None
    );
}

#[test]
fn a_known_distance_moves_the_second_camera() {
    let mut st = state_with(2);
    let site = solved_site(&mut st, 2);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    let fx = run(
        &mut st,
        SitemapMsg::SetKnownDistance {
            a: key(0),
            b: key(1),
            metres: 12.0,
        },
    );
    assert_eq!(fx.len(), 1);
    let site = st.sitemap.site.as_ref().expect("site");
    let a = site.cameras[&known_view(&st, 0)].xy.value;
    let b = site.cameras[&known_view(&st, 1)].xy.value;
    let d = (a[0] - b[0]).hypot(a[1] - b[1]);
    assert!((d - 12.0).abs() < 0.01, "distance {d}");
}

#[test]
fn set_mode_switches_tabs_without_effects() {
    let mut st = state_with(1);
    assert!(run(&mut st, SitemapMsg::SetMode(Mode::SiteMap)).is_empty());
    assert_eq!(st.sitemap.mode, Mode::SiteMap);
}

// --- PTZ forwarding ---------------------------------------------------------------------

/// A state whose camera 0 has a known pose on the home view and on preset 3.
fn state_with_known_poses() -> AppState {
    let mut st = state_with(2);
    let site = solved_site(&mut st, 2);
    let pose = site.cameras.values().next().cloned().expect("a pose");
    for cam in [0, 1] {
        for view in [View::Home, View::Preset(3)] {
            st.sitemap.poses.insert(
                ViewKey {
                    camera: key(cam),
                    view,
                },
                PoseState::Known {
                    view,
                    pose: pose.clone(),
                },
            );
        }
    }
    st
}

fn settling(st: &AppState, cam: u8) -> bool {
    st.sitemap
        .poses
        .iter()
        .filter(|(k, _)| k.camera == key(cam))
        .all(|(_, p)| matches!(p, PoseState::Settling { .. }))
}

fn untouched(st: &AppState, cam: u8) -> bool {
    st.sitemap
        .poses
        .iter()
        .filter(|(k, _)| k.camera == key(cam))
        .all(|(_, p)| p.is_known())
}

fn ptz(n: u8, cmd: PtzCmd) -> Effect {
    Effect::Ptz(dev(n), cmd)
}

#[test]
fn velocity_move_makes_the_camera_settle() {
    let mut st = state_with_known_poses();
    let v = PtzVelocity {
        pan: 0.5,
        tilt: 0.0,
        zoom: 0.0,
    };
    observe_at(&mut st, &ptz(0, PtzCmd::Move(v)), Instant::now());
    assert!(settling(&st, 0));
    assert!(untouched(&st, 1), "other cameras keep their pose");
}

#[test]
fn a_rebuild_makes_a_moved_camera_known_again() {
    let mut st = state_with(1);
    let site = solved_site(&mut st, 1);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    run(&mut st, SitemapMsg::Answer(Answer::Skip));
    let v = PtzVelocity {
        pan: 0.5,
        tilt: 0.0,
        zoom: 0.0,
    };
    observe_at(&mut st, &ptz(0, PtzCmd::Move(v)), Instant::now());
    assert!(settling(&st, 0));
    let site = solved_site(&mut st, 1);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    assert!(untouched(&st, 0), "the new map is where the camera is now");
}

#[test]
fn a_moved_camera_without_a_new_picture_stays_unknown_after_a_rebuild() {
    let mut st = state_with(2);
    let site = solved_site(&mut st, 2);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    run(&mut st, SitemapMsg::Answer(Answer::Skip));
    let v = PtzVelocity {
        pan: 0.5,
        tilt: 0.0,
        zoom: 0.0,
    };
    observe_at(&mut st, &ptz(1, PtzCmd::Move(v)), Instant::now());

    // Night for camera 1: the rebuild keeps its old place, which may no longer be true.
    run(&mut st, SitemapMsg::StartBuild);
    for (cam, frames) in [(0, Frames::Day), (1, Frames::Night)] {
        let cam = key(cam);
        run(&mut st, SitemapMsg::Grabbed { cam, frames });
    }
    let fx = run(
        &mut st,
        SitemapMsg::Analysed {
            cam: key(0),
            analysis: Some(analysis(0)),
        },
    );
    run(&mut st, SitemapMsg::Solved(Box::new(site_from(&fx))));

    assert!(untouched(&st, 0));
    assert!(
        settling(&st, 1),
        "a kept place is not proof the camera is back"
    );
}

#[test]
fn a_moved_camera_stays_unknown_when_an_old_map_is_loaded_after_the_move() {
    let mut st = state_with(1);
    let site = solved_site(&mut st, 1);
    let view = site.cameras.keys().next().cloned().expect("a view");
    st.sitemap.poses.insert(
        view.clone(),
        PoseState::Settling {
            since: Instant::now(),
            expect: None,
        },
    );
    run(
        &mut st,
        SitemapMsg::Loaded(Some(Box::new(Opened {
            file: site,
            read_only: false,
        }))),
    );
    assert!(!st.sitemap.poses[&view].is_known());
}

#[test]
fn point_and_goto_make_the_camera_settle() {
    for cmd in [
        PtzCmd::Point { x: 0.3, y: 0.6 },
        PtzCmd::Goto(PresetId::new("3")),
    ] {
        let mut st = state_with_known_poses();
        observe_at(&mut st, &ptz(1, cmd), Instant::now());
        assert!(settling(&st, 1));
        assert!(untouched(&st, 0));
    }
}

#[test]
fn goto_remembers_which_view_it_aims_at() {
    let mut st = state_with_known_poses();
    observe_at(
        &mut st,
        &ptz(0, PtzCmd::Goto(PresetId::new("3"))),
        Instant::now(),
    );
    let view = ViewKey {
        camera: key(0),
        view: View::Home,
    };
    assert!(matches!(
        st.sitemap.poses[&view],
        PoseState::Settling {
            expect: Some(View::Preset(3)),
            ..
        }
    ));
}

#[test]
fn scheduled_preset_makes_the_camera_settle() {
    let mut st = state_with_known_poses();
    let fx = Effect::ScheduledGotoPreset {
        device: dev(0),
        preset_number: 3,
        scheduled: ScheduleTime::default(),
    };
    observe_at(&mut st, &fx, Instant::now());
    assert!(settling(&st, 0));
}

#[test]
fn stop_save_delete_rename_and_a_zero_move_leave_poses_alone() {
    let cmds = [
        PtzCmd::Stop,
        PtzCmd::SavePreset(Some("Gate".into())),
        PtzCmd::DeletePreset(PresetId::new("3")),
        PtzCmd::RenamePreset {
            preset: PresetId::new("3"),
            name: "Gate".into(),
        },
        PtzCmd::Move(PtzVelocity::default()),
    ];
    for cmd in cmds {
        let mut st = state_with_known_poses();
        observe_at(&mut st, &ptz(0, cmd), Instant::now());
        assert!(untouched(&st, 0));
        assert!(untouched(&st, 1));
    }
}

#[test]
fn unrelated_effects_are_ignored() {
    let mut st = state_with_known_poses();
    observe_at(
        &mut st,
        &Effect::Sitemap(SitemapEffect::Load),
        Instant::now(),
    );
    assert!(untouched(&st, 0));
}

#[test]
fn a_second_move_restarts_the_wait() {
    let mut st = state_with_known_poses();
    let t0 = Instant::now();
    let v = PtzVelocity {
        pan: 1.0,
        tilt: 0.0,
        zoom: 0.0,
    };
    observe_at(&mut st, &ptz(0, PtzCmd::Move(v)), t0);
    let t1 = t0 + Duration::from_secs(5);
    observe_at(&mut st, &ptz(0, PtzCmd::Move(v)), t1);
    assert!(
        st.sitemap
            .poses
            .values()
            .filter(|p| matches!(p, PoseState::Settling { since, .. } if *since == t1))
            .count()
            >= 2
    );
}

// --- Nothing moves a camera -------------------------------------------------------------

/// An exhaustive match with no wildcard: adding an effect forces a decision here.
fn moves_a_camera(e: &SitemapEffect) -> bool {
    match e {
        SitemapEffect::Load
        | SitemapEffect::GrabStills { .. }
        | SitemapEffect::Analyse(_)
        | SitemapEffect::Solve { .. }
        | SitemapEffect::Save(_)
        | SitemapEffect::DeleteStills
        | SitemapEffect::WakeInDaylight { .. } => false,
    }
}

#[test]
fn no_sitemap_effect_moves_a_camera() {
    let mut st = state_with(2);
    let site = solved_site(&mut st, 2);
    let view = site.cameras.keys().next().cloned().expect("a view");
    let msgs = vec![
        SitemapMsg::Load,
        SitemapMsg::StartBuild,
        SitemapMsg::Grabbed {
            cam: key(0),
            frames: Frames::Day,
        },
        SitemapMsg::Grabbed {
            cam: key(1),
            frames: Frames::Day,
        },
        SitemapMsg::Analysed {
            cam: key(0),
            analysis: Some(analysis(0)),
        },
        SitemapMsg::Analysed {
            cam: key(1),
            analysis: Some(analysis(1)),
        },
        SitemapMsg::Solved(Box::new(site.clone())),
        SitemapMsg::Answer(Answer::Value(4.0)),
        SitemapMsg::Solved(Box::new(site.clone())),
        SitemapMsg::Edit(view, OwnerEdit::CameraYaw(10.0)),
        SitemapMsg::RenameBlindSpot {
            key: 0,
            name: Some("x".into()),
        },
        SitemapMsg::SetKnownDistance {
            a: key(0),
            b: key(1),
            metres: 5.0,
        },
        SitemapMsg::CancelBuild,
        SitemapMsg::RetryInDaylight,
        SitemapMsg::DaylightDue(1),
        SitemapMsg::CancelRetry,
        SitemapMsg::RetryLost(1),
        SitemapMsg::Failed("disk".into()),
        SitemapMsg::SetMode(Mode::SiteMap),
    ];
    let mut st = state_with(2);
    for m in msgs {
        for fx in update(&mut st, m) {
            let Effect::Sitemap(e) = fx else {
                panic!("the site map returned a foreign effect: {fx:?}");
            };
            assert!(!moves_a_camera(&e), "{e:?}");
        }
    }
}

#[test]
fn msg_wrapper_reaches_the_sub_reducer() {
    let mut st = state_with(1);
    let fx = crate::state::update(&mut st, Msg::Sitemap(SitemapMsg::Load));
    assert!(matches!(
        fx.as_slice(),
        [Effect::Sitemap(SitemapEffect::Load)]
    ));
}

// --- Layout and edits -------------------------------------------------------------------

#[test]
fn build_site_places_every_camera_and_draws_a_grid() {
    let a = [
        CameraAnalysis::unmeasured(key(1)),
        CameraAnalysis::unmeasured(key(0)),
    ];
    let site = build_site(&a, None, None, 7, false).expect("site");
    assert_eq!(site.cameras.len(), 2);
    assert_eq!(site.built_at, 7);
    assert!(site.cameras.keys().any(|k| k.camera == key(0)));
}

#[test]
fn build_site_of_nothing_is_none() {
    assert!(build_site(&[], None, None, 0, false).is_none());
}

#[test]
fn a_rebuild_keeps_the_owner_edits() {
    let a = [
        CameraAnalysis::unmeasured(key(0)),
        CameraAnalysis::unmeasured(key(1)),
    ];
    let mut first = build_site(&a, None, None, 1, false).expect("site");
    let view = first.cameras.keys().next().cloned().expect("view");
    first.set_edit(view.clone(), OwnerEdit::CameraHeight(5.0));
    regrid(&mut first);
    let second = build_site(&a, None, Some(&first), 2, false).expect("site");
    assert_eq!(second.cameras[&view].height_m.value, 5.0);
}

#[test]
fn clean_edit_rejects_garbage_and_clamps() {
    assert!(clean_edit(OwnerEdit::CameraHeight(f32::INFINITY)).is_none());
    assert_eq!(
        clean_edit(OwnerEdit::CameraHeight(500.0)),
        Some(OwnerEdit::CameraHeight(30.0))
    );
    assert_eq!(
        clean_edit(OwnerEdit::CameraYaw(190.0)),
        Some(OwnerEdit::CameraYaw(-170.0))
    );
    assert_eq!(
        clean_edit(OwnerEdit::CameraPosition([1000.0, -1000.0])),
        Some(OwnerEdit::CameraPosition([100.0, -100.0]))
    );
}

#[test]
fn reach_grows_with_height() {
    let a = [CameraAnalysis::unmeasured(key(0))];
    let site = build_site(&a, None, None, 1, false).expect("site");
    let mut pose = site.cameras.values().next().cloned().expect("pose");
    let low = reach_m(&pose);
    pose.height_m.value *= 2.0;
    assert!(reach_m(&pose) >= low);
    assert!((3.0..=30.0).contains(&low));
}
