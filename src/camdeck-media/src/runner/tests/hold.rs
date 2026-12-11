//! Tests of [`LiveHold`](super::super::LiveHold): a hold keeps a tile awake while the UI hides it.

use super::*;

#[tokio::test(start_paused = true)]
async fn a_held_tile_stays_awake_while_the_ui_hides_it() {
    let (mut runner, handle, _rig, _id) = live_runner().await;
    let handle = Arc::new(handle);
    let hold = handle.hold_live();
    handle.set_visible(false);
    runner.apply_ui();
    assert!(runner.visible, "the hold keeps the tile visible");
    assert!(runner.queue.is_empty(), "no Hidden event is queued");
    tokio::time::advance(runner.tuning.hidden_pause).await;
    runner.on_wake(Wake::Timer).await;
    runner.settle().await;
    assert_eq!(runner.state.kind(), StateKind::Live);
    assert!(runner.cur.is_some(), "the session stays open");

    drop(hold);
    runner.apply_ui();
    assert!(
        !runner.visible,
        "the UI's hide applies once the hold is gone"
    );
    assert_eq!(runner.queue, VecDeque::from([Event::Hidden]));
}

#[tokio::test(start_paused = true)]
async fn a_hold_wakes_a_tile_the_ui_already_paused() {
    let (mut runner, handle, _rig, _id) = live_runner().await;
    let handle = Arc::new(handle);
    handle.set_visible(false);
    runner.apply_ui();
    runner.settle().await;
    tokio::time::advance(runner.tuning.hidden_pause).await;
    runner.on_wake(Wake::Timer).await;
    runner.settle().await;
    assert_eq!(runner.state, State::Paused);

    let _hold = handle.hold_live();
    runner.apply_ui();
    runner.settle().await;
    assert_ne!(
        runner.state.kind(),
        StateKind::Paused,
        "the held tile is opening a session again"
    );
}

#[tokio::test(start_paused = true)]
async fn holds_counts_the_holds_alive() {
    let (_runner, handle, _rig, _id) = live_runner().await;
    let handle = Arc::new(handle);
    assert_eq!(handle.holds(), 0);
    let (a, b) = (handle.hold_live(), handle.hold_live());
    assert_eq!(handle.holds(), 2);
    drop(a);
    assert_eq!(handle.holds(), 1);
    drop(b);
    assert_eq!(handle.holds(), 0);
}

#[tokio::test(start_paused = true)]
async fn the_tile_hides_only_after_the_last_hold_goes() {
    let (mut runner, handle, _rig, _id) = live_runner().await;
    let handle = Arc::new(handle);
    handle.set_visible(false);
    let (a, b) = (handle.hold_live(), handle.hold_live());
    runner.apply_ui();
    assert!(runner.visible);
    drop(a);
    runner.apply_ui();
    assert!(runner.visible, "one hold is still left");
    drop(b);
    runner.apply_ui();
    assert!(!runner.visible);
}
