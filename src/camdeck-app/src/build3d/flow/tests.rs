//! Tests for the 3D build reducer (synthetic maps only).

use camdeck_pano::protocol::build3d::Resolution;

use super::*;
use crate::build3d::runner::fake::site as map;

const PROFILE: Profile = Profile {
    threads: 4,
    resolution: Resolution::Full,
};

/// A build checked and ready, with a 2D map in memory.
fn ready() -> (Build3d, Option<SiteFile>) {
    let mut b = Build3d::default();
    let mut site = Some(map(1.0));
    update(&mut b, &mut site, false, Build3dMsg::Check);
    update(
        &mut b,
        &mut site,
        false,
        Build3dMsg::Checked(Ok(Readiness::Ready(PROFILE))),
    );
    (b, site)
}

fn built(scale: f32) -> Build3dMsg {
    Build3dMsg::Built {
        site: Box::new(map(scale)),
        peak_memory_bytes: Some(7),
    }
}

#[test]
fn a_check_measures_the_pc_and_shows_the_gate_answer() {
    let mut b = Build3d::default();
    let mut site = Some(map(1.0));
    assert_eq!(b.blocker(true, false), Some(Blocker::Checking));
    let fx = update(&mut b, &mut site, false, Build3dMsg::Check);
    assert_eq!(fx, vec![Build3dEffect::Check]);
    assert_eq!(b.state, Build3dState::Checking);

    let refusal = Refusal::TooFewCpus { have: 2, need: 4 };
    update(
        &mut b,
        &mut site,
        false,
        Build3dMsg::Checked(Ok(Readiness::Refused(refusal))),
    );
    assert_eq!(b.blocker(true, false), Some(Blocker::Refused(refusal)));
    update(
        &mut b,
        &mut site,
        false,
        Build3dMsg::Checked(Err(ProbeError::Memory)),
    );
    assert_eq!(
        b.blocker(true, false),
        Some(Blocker::Unmeasured(ProbeError::Memory))
    );
    update(
        &mut b,
        &mut site,
        false,
        Build3dMsg::Checked(Ok(Readiness::Deferred(Deferral::OnBattery))),
    );
    assert_eq!(
        b.blocker(true, false),
        Some(Blocker::Deferred(Deferral::OnBattery))
    );
    assert_eq!(update(&mut b, &mut site, false, Build3dMsg::Start), vec![]);
}

#[test]
fn start_needs_a_writable_map() {
    let (mut b, _) = ready();
    assert_eq!(b.blocker(false, false), Some(Blocker::NoMap));
    assert_eq!(b.blocker(true, true), Some(Blocker::ReadOnly));
    assert_eq!(b.blocker(true, false), None);
    let mut none = None;
    assert_eq!(update(&mut b, &mut none, false, Build3dMsg::Start), vec![]);
    let mut site = Some(map(1.0));
    assert_eq!(update(&mut b, &mut site, true, Build3dMsg::Start), vec![]);
    assert_eq!(b.state, Build3dState::Ready(PROFILE));
}

#[test]
fn a_build_runs_installs_and_replaces_the_map_in_memory() {
    let (mut b, mut site) = ready();
    assert_eq!(
        update(&mut b, &mut site, false, Build3dMsg::Start),
        vec![Build3dEffect::Start(PROFILE)]
    );
    assert_eq!(b.blocker(true, false), Some(Blocker::Busy));
    // A second press while it runs starts nothing.
    assert_eq!(update(&mut b, &mut site, false, Build3dMsg::Start), vec![]);
    let progress = Progress {
        stage: "features".into(),
        fraction: 0.25,
        eta_s: Some(90),
    };
    update(
        &mut b,
        &mut site,
        false,
        Build3dMsg::Progress(progress.clone()),
    );
    assert_eq!(b.state, progress.into());

    let fx = update(&mut b, &mut site, false, built(3.0));
    assert_eq!(
        fx,
        vec![Build3dEffect::Install {
            site: Box::new(map(3.0)),
            peak_memory_bytes: Some(7)
        }]
    );
    assert_eq!(site, Some(map(3.0)));
    assert_eq!(b.state, Build3dState::Installing);
    update(
        &mut b,
        &mut site,
        false,
        Build3dMsg::Installed {
            peak_memory_bytes: Some(7),
        },
    );
    assert_eq!(
        b.state,
        Build3dState::Done {
            peak_memory_bytes: Some(7)
        }
    );
    // The gate's yes still holds: the owner may build again.
    assert_eq!(b.blocker(true, false), None);
}

/// A build that has handed its finished map to the install, with the 3D map now in memory.
fn installing() -> (Build3d, Option<SiteFile>) {
    let (mut b, mut site) = ready();
    update(&mut b, &mut site, false, Build3dMsg::Start);
    update(&mut b, &mut site, false, built(3.0));
    assert_eq!(site, Some(map(3.0)));
    (b, site)
}

fn install_failed() -> Build3dMsg {
    Build3dMsg::Ended(Outcome {
        peak_memory_bytes: Some(7),
        result: Err(Build3dError::Install),
    })
}

#[test]
fn a_failed_install_puts_the_2d_map_back_in_memory() {
    let (mut b, mut site) = installing();
    assert!(update(&mut b, &mut site, false, install_failed()).is_empty());
    assert_eq!(site, Some(map(1.0)));
    assert_eq!(
        b.state,
        Build3dState::Failed {
            error: Build3dError::Install,
            peak_memory_bytes: Some(7)
        }
    );
    // The owner may try again, and that build starts from the restored map.
    assert_eq!(update(&mut b, &mut site, false, Build3dMsg::Start).len(), 1);
}

#[test]
fn a_failed_install_after_an_edit_keeps_the_edit_and_says_so() {
    let (mut b, _) = installing();
    let mut site = Some(map(3.5));
    update(&mut b, &mut site, false, install_failed());
    assert_eq!(site, Some(map(3.5)));
    assert_eq!(
        b.state,
        Build3dState::Failed {
            error: Build3dError::Unsaved,
            peak_memory_bytes: Some(7)
        }
    );
}

#[test]
fn a_saved_install_forgets_the_map_to_go_back_to() {
    let (mut b, mut site) = installing();
    update(
        &mut b,
        &mut site,
        false,
        Build3dMsg::Installed {
            peak_memory_bytes: Some(7),
        },
    );
    // A later end (of nothing in particular) never rolls the installed map back.
    update(&mut b, &mut site, false, install_failed());
    assert_eq!(site, Some(map(3.0)));
}

#[test]
fn an_edit_during_the_build_drops_the_result_and_keeps_the_edit() {
    let (mut b, mut site) = ready();
    update(&mut b, &mut site, false, Build3dMsg::Start);
    site = Some(map(1.5));
    let fx = update(&mut b, &mut site, false, built(3.0));
    assert!(fx.is_empty());
    assert_eq!(site, Some(map(1.5)));
    assert_eq!(
        b.state,
        Build3dState::Failed {
            error: Build3dError::Stale,
            peak_memory_bytes: Some(7)
        }
    );
}

#[test]
fn a_map_that_turned_read_only_is_not_replaced() {
    let (mut b, mut site) = ready();
    update(&mut b, &mut site, false, Build3dMsg::Start);
    let fx = update(&mut b, &mut site, true, built(3.0));
    assert!(fx.is_empty());
    assert_eq!(site, Some(map(1.0)));
}

#[test]
fn cancel_reaches_only_a_running_build_and_its_end_is_shown() {
    let (mut b, mut site) = ready();
    assert_eq!(update(&mut b, &mut site, false, Build3dMsg::Cancel), vec![]);
    update(&mut b, &mut site, false, Build3dMsg::Start);
    assert_eq!(
        update(&mut b, &mut site, false, Build3dMsg::Cancel),
        vec![Build3dEffect::Cancel]
    );
    let outcome = Outcome {
        peak_memory_bytes: None,
        result: Err(Build3dError::Cancelled),
    };
    update(&mut b, &mut site, false, Build3dMsg::Ended(outcome));
    assert_eq!(
        b.state,
        Build3dState::Failed {
            error: Build3dError::Cancelled,
            peak_memory_bytes: None
        }
    );
    assert_eq!(site, Some(map(1.0)));
}

#[test]
fn a_late_check_or_progress_does_not_hide_the_run_state() {
    let (mut b, mut site) = ready();
    update(&mut b, &mut site, false, Build3dMsg::Start);
    assert_eq!(update(&mut b, &mut site, false, Build3dMsg::Check), vec![]);
    update(
        &mut b,
        &mut site,
        false,
        Build3dMsg::Checked(Err(ProbeError::Memory)),
    );
    assert_eq!(b.state, Build3dState::Starting);
    let outcome = Outcome {
        peak_memory_bytes: None,
        result: Err(Build3dError::Ended),
    };
    update(&mut b, &mut site, false, Build3dMsg::Ended(outcome));
    let progress = Progress {
        stage: "late".into(),
        fraction: 0.9,
        eta_s: None,
    };
    update(&mut b, &mut site, false, Build3dMsg::Progress(progress));
    assert!(matches!(b.state, Build3dState::Failed { .. }));
}
