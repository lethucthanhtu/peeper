//! Tests of [`TileHandle::set_analyzer`]: the tile keeps its analyzer across sessions and only
//! the playing pipeline feeds it.
//!
//! The fake pipelines start no demux task, so the analyzer's reference count is exact: one for
//! the test, one for the runner that retains it and one for the pipeline it is attached to.

use super::*;
use crate::audio::AudioAnalyzer;
use std::sync::mpsc;

fn new_analyzer() -> Arc<AudioAnalyzer> {
    AudioAnalyzer::new(|_| {}).unwrap()
}

fn reporting_analyzer() -> (
    Arc<AudioAnalyzer>,
    mpsc::Receiver<crate::audio::AnalyzerSnapshot>,
) {
    let (tx, rx) = mpsc::channel();
    let analyzer = AudioAnalyzer::new(move |snapshot| {
        let _ = tx.send(snapshot);
    })
    .unwrap();
    (analyzer, rx)
}

/// Whether `session`'s pipeline holds `analyzer`: detaching drops a reference. Attaches it
/// again when it did.
fn feeds(session: &Session, analyzer: &Arc<AudioAnalyzer>) -> bool {
    let before = Arc::strong_count(analyzer);
    session.pipe.set_analyzer(None);
    let attached = Arc::strong_count(analyzer) < before;
    if attached {
        session.pipe.set_analyzer(Some(Arc::clone(analyzer)));
    }
    attached
}

/// An unspawned runner whose opener always succeeds, with its first session open.
async fn open_runner() -> (Runner, TileHandle, impl Sized) {
    let (mut runner, handle, rig) = build_with(QuickOpener::new(false));
    runner.execute(Action::Open).await;
    assert!(runner.cur.is_some());
    (runner, handle, rig)
}

#[tokio::test(start_paused = true)]
async fn an_analyzer_is_installed_replaced_and_removed_at_runtime() {
    let (mut runner, handle, _rig) = open_runner().await;
    let (first, second) = (new_analyzer(), new_analyzer());

    handle.set_analyzer(Some(Arc::clone(&first)));
    drain_ctrl(&mut runner);
    assert!(feeds(runner.cur.as_ref().unwrap(), &first));

    handle.set_analyzer(Some(Arc::clone(&second)));
    drain_ctrl(&mut runner);
    assert_eq!(Arc::strong_count(&first), 1, "the replaced one is released");
    assert!(feeds(runner.cur.as_ref().unwrap(), &second));

    handle.set_analyzer(None);
    drain_ctrl(&mut runner);
    assert_eq!(Arc::strong_count(&second), 1, "the removed one is released");
}

#[tokio::test(start_paused = true)]
async fn an_analyzer_set_before_the_first_open_is_attached_and_survives_a_reconnect() {
    let (mut runner, handle, _rig) = build_with(QuickOpener::new(false));
    let analyzer = new_analyzer();
    handle.set_analyzer(Some(Arc::clone(&analyzer)));
    drain_ctrl(&mut runner);
    assert_eq!(Arc::strong_count(&analyzer), 2, "retained, not attached");

    runner.execute(Action::Open).await;
    assert!(feeds(runner.cur.as_ref().unwrap(), &analyzer));

    runner.execute(Action::CloseSession).await;
    assert!(runner.cur.is_none());
    assert_eq!(Arc::strong_count(&analyzer), 2, "detached, still retained");

    runner.execute(Action::Open).await;
    assert!(feeds(runner.cur.as_ref().unwrap(), &analyzer));
}

#[tokio::test(start_paused = true)]
async fn closing_a_session_delivers_one_gap_before_a_reconnect_can_attach() {
    let (mut runner, handle, _rig) = open_runner().await;
    let (analyzer, snapshots) = reporting_analyzer();
    handle.set_analyzer(Some(analyzer));
    drain_ctrl(&mut runner);

    runner.execute(Action::CloseSession).await;
    let snapshot = snapshots
        .recv_timeout(Duration::from_secs(1))
        .expect("closing the session delivers the analyzer gap");
    assert_eq!(snapshot.status, crate::audio::AnalyzerStatus::Degraded);
}

#[tokio::test(start_paused = true)]
async fn an_analyzer_moves_to_the_new_pipeline_only_when_it_swaps_in() {
    let (mut runner, handle, _rig) = open_runner().await;
    let analyzer = new_analyzer();
    handle.set_analyzer(Some(Arc::clone(&analyzer)));
    drain_ctrl(&mut runner);

    runner.execute(Action::StartRefresh).await;
    assert!(
        !feeds(&runner.pending.as_ref().unwrap().s, &analyzer),
        "the warming pipeline does not feed it"
    );
    assert!(feeds(runner.cur.as_ref().unwrap(), &analyzer));

    runner.commit_pending();
    assert!(runner.pending.is_none());
    assert_eq!(Arc::strong_count(&analyzer), 3, "one pipeline holds it");
    assert!(feeds(runner.cur.as_ref().unwrap(), &analyzer));
}

#[tokio::test(start_paused = true)]
async fn an_aborted_switch_leaves_the_analyzer_on_the_playing_pipeline() {
    let (mut runner, handle, _rig) = open_runner().await;
    let analyzer = new_analyzer();
    handle.set_analyzer(Some(Arc::clone(&analyzer)));
    drain_ctrl(&mut runner);

    runner.execute(Action::StartRefresh).await;
    runner.execute(Action::AbortRefresh).await;
    assert!(runner.pending.is_none());
    assert!(feeds(runner.cur.as_ref().unwrap(), &analyzer));
}

#[tokio::test(start_paused = true)]
async fn an_analyzer_set_while_a_second_stream_opens_joins_the_playing_pipeline_at_once() {
    let (mut runner, handle, _rig) = open_runner().await;
    let analyzer = new_analyzer();
    handle.set_analyzer(Some(Arc::clone(&analyzer)));
    // Ends the hanging open; the messages before it were applied in place.
    handle.close();

    let hanging: Arc<dyn SourceOpener> = FakeOpener::hanging();
    let r = runner.open_session(&hanging, true).await;
    assert!(matches!(r, Err(None)), "the open was cancelled");
    assert!(feeds(runner.cur.as_ref().unwrap(), &analyzer));
}

#[tokio::test(start_paused = true)]
async fn closing_the_tile_releases_the_analyzer() {
    let rig = spawn_with(QuickOpener::new(false));
    let mut view = rig.handle.state();
    let analyzer = new_analyzer();
    rig.handle.set_analyzer(Some(Arc::clone(&analyzer)));
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert!(Arc::strong_count(&analyzer) >= 2, "the tile retains it");

    rig.handle.close();
    wait_closed(&mut view, Duration::from_secs(1)).await;
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(Arc::strong_count(&analyzer), 1);

    // A closed tile does not hold on to a late one.
    rig.handle.set_analyzer(Some(Arc::clone(&analyzer)));
    assert_eq!(Arc::strong_count(&analyzer), 1);
}
