//! Every camera of a build ends with an outcome, and skipped cameras never fail the build.

use super::*;

#[test]
fn mixed_outcomes_are_counted_and_still_reach_the_solver() {
    let mut b = Build::default();
    start(&mut b, &["a", "b", "c", "d", "e", "f"]);
    grabbed(&mut b, "a", Frames::Day);
    grabbed(&mut b, "b", Frames::Night);
    grabbed(&mut b, "c", Frames::Night);
    grabbed(&mut b, "d", Frames::Unavailable);
    grabbed(&mut b, "e", Frames::Day);
    let fx = grabbed(&mut b, "f", Frames::Night);
    assert_eq!(*b.state(), BuildState::Analysing { done: 0, of: 2 });
    assert_eq!(
        fx,
        vec![
            BuildEffect::Analyse(cam("a")),
            BuildEffect::Analyse(cam("e"))
        ]
    );

    analysed(&mut b, "a", true);
    let fx = analysed(&mut b, "e", false);
    assert_eq!(*b.state(), BuildState::Draft);
    assert!(fx.contains(&BuildEffect::Solve(None)));

    assert_eq!(
        b.summary(),
        Summary {
            placed: 1,
            night: 3,
            no_picture: 1,
            no_ground: 1,
            offline: 0,
        }
    );
    assert_eq!(b.summary().total(), 6);
    assert_eq!(b.outcome(&cam("b")), Some(Outcome::Night));
    assert_eq!(b.outcome(&cam("d")), Some(Outcome::NoPicture));
    assert_eq!(b.outcome(&cam("e")), Some(Outcome::NoGround));
    assert_eq!(b.outcome(&cam("a")), Some(Outcome::Placed));
    // Every camera of the build reaches the site file, not only the placed one.
    assert_eq!(b.cameras().len(), 6);
}

#[test]
fn only_night_pictures_still_build_a_map_of_every_camera() {
    let mut b = Build::default();
    start(&mut b, &["a", "b"]);
    grabbed(&mut b, "a", Frames::Night);
    let fx = grabbed(&mut b, "b", Frames::Unavailable);

    assert_eq!(*b.state(), BuildState::Draft);
    assert_eq!(
        fx,
        vec![BuildEffect::Solve(None), BuildEffect::DeleteStills]
    );
    assert_eq!(b.summary().night, 1);
    assert_eq!(b.summary().no_picture, 1);
    assert_eq!(b.summary().placed, 0);
}

#[test]
fn no_ground_anywhere_still_builds_a_map() {
    let mut b = Build::default();
    run_partial(&mut b);
    analysed(&mut b, "a", false);
    let fx = analysed(&mut b, "b", false);

    assert_eq!(*b.state(), BuildState::Draft);
    assert!(fx.contains(&BuildEffect::Solve(None)));
    assert_eq!(b.summary().no_ground, 2);
}

#[test]
fn outcomes_wait_for_the_camera_and_reset_on_the_next_build() {
    let mut b = Build::default();
    start(&mut b, &["a", "b"]);
    assert_eq!(b.outcome(&cam("a")), None);
    assert_eq!(b.summary(), Summary::default());
    grabbed(&mut b, "a", Frames::Night);
    grabbed(&mut b, "b", Frames::Night);
    update(&mut b, BuildMsg::Solved(good_inputs()));
    assert_eq!(*b.state(), BuildState::Ready);
    assert_eq!(b.summary().night, 2);

    start(&mut b, &["c"]);
    assert_eq!(b.summary(), Summary::default());
    assert_eq!(b.cameras(), [cam("c")]);
}

#[test]
fn a_cancelled_or_failed_build_reports_no_outcomes() {
    let mut b = Build::default();
    start(&mut b, &["a", "b"]);
    grabbed(&mut b, "a", Frames::Night);
    update(&mut b, BuildMsg::Cancel);
    assert_eq!(b.summary(), Summary::default());

    start(&mut b, &["a", "b"]);
    grabbed(&mut b, "a", Frames::Night);
    update(&mut b, BuildMsg::Failed("disk".into()));
    assert_eq!(b.summary(), Summary::default());
}

#[test]
fn an_offline_camera_is_skipped_without_asking_it_for_a_picture() {
    let mut b = Build::default();
    let fx = start_with_offline(&mut b, &["a", "b", "c"], &["b"]);

    assert_eq!(
        fx,
        ["a", "c"]
            .iter()
            .map(|c| BuildEffect::GrabStills {
                cam: cam(c),
                n: STILLS_PER_CAMERA,
                spacing_s: STILL_SPACING_S,
            })
            .collect::<Vec<_>>()
    );
    assert_eq!(b.outcome(&cam("b")), Some(Outcome::Offline));
    // The offline camera is still one of the build's cameras, so its old place is kept.
    assert_eq!(b.cameras().len(), 3);
}

#[test]
fn an_offline_camera_never_holds_the_build_up() {
    let mut b = Build::default();
    start_with_offline(&mut b, &["a", "b", "c"], &["b"]);
    grabbed(&mut b, "a", Frames::Day);
    let fx = grabbed(&mut b, "c", Frames::Unavailable);

    assert_eq!(*b.state(), BuildState::Analysing { done: 0, of: 1 });
    assert_eq!(fx, vec![BuildEffect::Analyse(cam("a"))]);
    analysed(&mut b, "a", true);
    assert_eq!(
        b.summary(),
        Summary {
            placed: 1,
            no_picture: 1,
            offline: 1,
            ..Summary::default()
        }
    );
    assert_eq!(b.summary().total(), 3);
}

#[test]
fn a_camera_online_at_the_start_that_gives_no_picture_is_not_called_offline() {
    let mut b = Build::default();
    start_with_offline(&mut b, &["a", "b"], &["b"]);
    grabbed(&mut b, "a", Frames::Unavailable);

    assert_eq!(b.outcome(&cam("a")), Some(Outcome::NoPicture));
    assert_eq!(b.summary().offline, 1);
    assert_eq!(b.summary().no_picture, 1);
}

#[test]
fn a_build_of_only_offline_cameras_fails_and_asks_for_nothing() {
    let mut b = Build::default();
    let fx = start_with_offline(&mut b, &["a", "b"], &["a", "b"]);

    assert!(fx.is_empty());
    assert!(matches!(b.state(), BuildState::Failed(_)));
    assert_eq!(b.summary(), Summary::default());
}

#[test]
fn offline_cameras_do_not_survive_a_cancel_in_the_report() {
    let mut b = Build::default();
    start_with_offline(&mut b, &["a", "b"], &["b"]);
    update(&mut b, BuildMsg::Cancel);
    assert_eq!(b.summary(), Summary::default());
}
