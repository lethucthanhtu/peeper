//! A round on a second PC driven through the app's own messages, the way the UI runs it.

use std::path::Path;

use camdeck_config::model::Layout;
use camdeck_config::paths::DataDir;

use super::*;
use crate::record_sync::apply::Pulled;
use crate::state::{AppState, Effect, Msg, update};

fn has_run(fx: &[Effect]) -> bool {
    fx.iter().any(|e| matches!(e, Effect::SyncRun(_)))
}

/// Runs the round that `fx` asked for: phase one, the pulled changes into the app, phase two.
/// The app's session check before phase one is left out: the session here is known to be live.
fn run(st: &mut AppState, records: &Records, fx: &[Effect]) -> SyncReport {
    assert!(has_run(fx), "a round was asked for");
    let (changes, base) = records.pull(&st.to_config()).expect("pull");
    let fx = update(st, Msg::SyncPulled(Ok(Pulled(changes, base))));
    assert!(matches!(fx.last(), Some(Effect::SyncPushRecords)));
    let report = records.push(&st.to_config()).expect("push");
    update(st, Msg::SyncFinished(Ok(report.clone())));
    report
}

/// The number the account page shows: cameras on this PC that wait for their password.
fn need_password(st: &AppState) -> usize {
    st.cameras.iter().filter(|c| c.needs_secret).count()
}

#[test]
fn the_password_notice_counts_the_cameras_a_round_pulled() {
    let mock = Arc::new(MockSupabase::new());
    let (_a, _) = first_pc(&mock, EscrowMode::Easy);
    let b = pc(&mock);
    assert_eq!(b.keys.prepare(&account()), Ok(KeyOutcome::Ready));

    // B already has a camera of its own, with its password saved.
    let mut local = Config::default();
    let mut own = cam("lan:zz");
    own.host = "192.0.2.20".into();
    local.camera.push(own);
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let mut st = AppState::new(&dir, &local, Layout::default());
    update(
        &mut st,
        Msg::SyncRestored {
            available: true,
            account: Some(account()),
        },
    );
    let fx = update(&mut st, Msg::SyncKeysReady(Ok(KeyOutcome::Ready)));
    run(&mut st, &b.records, &fx);
    assert_eq!(st.cameras.len(), 3);
    assert_eq!(need_password(&st), 2, "the two pulled cameras, not B's own");

    // Read from the cameras, not from the round: a round that pulls nothing leaves it as it was.
    let fx = update(&mut st, Msg::SyncNow);
    let report = run(&mut st, &b.records, &fx);
    assert_eq!(report.pulled, 0);
    assert_eq!(need_password(&st), 2);
}
