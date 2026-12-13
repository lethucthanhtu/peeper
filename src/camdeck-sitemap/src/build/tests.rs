use super::*;

mod outcome;

fn cam(n: &str) -> CameraKey {
    CameraKey(n.to_string())
}

fn start(b: &mut Build, cams: &[&str]) -> Vec<BuildEffect> {
    start_with_offline(b, cams, &[])
}

fn start_with_offline(b: &mut Build, cams: &[&str], offline: &[&str]) -> Vec<BuildEffect> {
    update(
        b,
        BuildMsg::Start {
            cams: cams.iter().map(|c| cam(c)).collect(),
            offline: offline.iter().map(|c| cam(c)).collect(),
        },
    )
}

fn grabbed(b: &mut Build, c: &str, frames: Frames) -> Vec<BuildEffect> {
    update(
        b,
        BuildMsg::Grabbed {
            cam: cam(c),
            frames,
        },
    )
}

fn analysed(b: &mut Build, c: &str, ok: bool) -> Vec<BuildEffect> {
    update(b, BuildMsg::Analysed { cam: cam(c), ok })
}

/// Drive a build with two day cameras up to the solver and return every effect it emitted.
fn run_to_solve(b: &mut Build) -> Vec<BuildEffect> {
    let mut all = start(b, &["a", "b"]);
    all.extend(grabbed(b, "a", Frames::Day));
    all.extend(grabbed(b, "b", Frames::Day));
    all.extend(analysed(b, "a", true));
    all.extend(analysed(b, "b", true));
    all
}

#[test]
fn build_flow_reaches_ready_without_helper() {
    let mut b = Build::default();
    assert_eq!(*b.state(), BuildState::Idle);

    let fx = start(&mut b, &["a", "b"]);
    assert_eq!(*b.state(), BuildState::Capturing);
    assert_eq!(
        fx,
        vec![
            BuildEffect::GrabStills {
                cam: cam("a"),
                n: 5,
                spacing_s: 20
            },
            BuildEffect::GrabStills {
                cam: cam("b"),
                n: 5,
                spacing_s: 20
            },
        ]
    );

    assert!(grabbed(&mut b, "a", Frames::Day).is_empty());
    let fx = grabbed(&mut b, "b", Frames::Day);
    assert_eq!(*b.state(), BuildState::Analysing { done: 0, of: 2 });
    assert_eq!(
        fx,
        vec![
            BuildEffect::Analyse(cam("a")),
            BuildEffect::Analyse(cam("b"))
        ]
    );

    assert!(analysed(&mut b, "a", true).is_empty());
    assert_eq!(*b.state(), BuildState::Analysing { done: 1, of: 2 });
    let fx = analysed(&mut b, "b", true);
    assert_eq!(*b.state(), BuildState::Draft);
    assert_eq!(fx, vec![BuildEffect::Solve, BuildEffect::DeleteStills]);

    let fx = update(&mut b, BuildMsg::Solved);
    assert_eq!(*b.state(), BuildState::Ready);
    assert_eq!(fx, vec![BuildEffect::Save]);
}

#[test]
fn no_ptz_effect_in_p0() {
    /// Exhaustive on purpose: a new `BuildEffect` variant must be classified here or this stops
    /// compiling, so no effect can start moving a camera by accident.
    fn moves_camera(e: &BuildEffect) -> bool {
        match e {
            BuildEffect::GrabStills { .. } => false,
            BuildEffect::Analyse(_) => false,
            BuildEffect::Solve => false,
            BuildEffect::Save => false,
            BuildEffect::DeleteStills => false,
        }
    }

    let mut b = Build::default();
    let mut all = run_to_solve(&mut b);
    all.extend(update(&mut b, BuildMsg::Solved));
    all.extend(update(&mut b, BuildMsg::Cancel));
    assert!(all.len() > 6);
    assert!(all.iter().all(|e| !moves_camera(e)));
}

#[test]
fn build_skips_night_frames() {
    let mut b = Build::default();
    start(&mut b, &["a", "b"]);
    grabbed(&mut b, "a", Frames::Night);
    let fx = grabbed(&mut b, "b", Frames::Day);

    assert_eq!(*b.state(), BuildState::Analysing { done: 0, of: 1 });
    assert_eq!(fx, vec![BuildEffect::Analyse(cam("b"))]);
}

#[test]
fn failed_analysis_is_skipped() {
    let mut b = Build::default();
    run_partial(&mut b);
    assert!(analysed(&mut b, "a", false).is_empty());
    let fx = analysed(&mut b, "b", true);
    assert_eq!(*b.state(), BuildState::Draft);
    assert!(fx.contains(&BuildEffect::Solve));
}

fn run_partial(b: &mut Build) {
    start(b, &["a", "b"]);
    grabbed(b, "a", Frames::Day);
    grabbed(b, "b", Frames::Day);
}

#[test]
fn a_solved_draft_is_ready_without_a_question() {
    // ADR-0078 §3: the build never asks. A draft whose values are still rough is saved and ready.
    let mut b = Build::default();
    run_to_solve(&mut b);
    let fx = update(&mut b, BuildMsg::Solved);
    assert_eq!(*b.state(), BuildState::Ready);
    assert_eq!(fx, vec![BuildEffect::Save]);
    assert!(!b.is_busy());
}

#[test]
fn solved_outside_a_draft_does_nothing() {
    let mut b = Build::default();
    assert!(update(&mut b, BuildMsg::Solved).is_empty());
    assert_eq!(*b.state(), BuildState::Idle);
}

#[test]
fn stills_deleted_after_build_and_on_cancel() {
    let count = |fx: &[BuildEffect]| {
        fx.iter()
            .filter(|e| **e == BuildEffect::DeleteStills)
            .count()
    };

    // After a normal build the stills are deleted exactly once.
    let mut b = Build::default();
    let mut all = run_to_solve(&mut b);
    all.extend(update(&mut b, BuildMsg::Solved));
    assert_eq!(count(&all), 1);

    // Cancel in every busy state deletes them and returns to idle.
    for stop_at in 0..4 {
        let mut b = Build::default();
        start(&mut b, &["a"]);
        if stop_at >= 1 {
            grabbed(&mut b, "a", Frames::Day);
        }
        if stop_at >= 2 {
            analysed(&mut b, "a", true);
        }
        if stop_at >= 3 {
            update(&mut b, BuildMsg::Solved);
        }
        let fx = update(&mut b, BuildMsg::Cancel);
        assert_eq!(fx, vec![BuildEffect::DeleteStills], "stop_at {stop_at}");
        assert!(
            matches!(b.state(), BuildState::Idle | BuildState::Ready),
            "stop_at {stop_at}"
        );
    }

    // So does a failure reported from outside.
    let mut b = Build::default();
    start(&mut b, &["a"]);
    let fx = update(&mut b, BuildMsg::Failed("disk full".to_string()));
    assert_eq!(fx, vec![BuildEffect::DeleteStills]);
    assert_eq!(*b.state(), BuildState::Failed("disk full".to_string()));
}

#[test]
fn start_is_ignored_while_a_build_runs() {
    let mut b = Build::default();
    start(&mut b, &["a"]);
    assert!(start(&mut b, &["b"]).is_empty());
    assert_eq!(*b.state(), BuildState::Capturing);
}
