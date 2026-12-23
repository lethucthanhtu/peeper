use std::path::Path;
use std::sync::mpsc;

use camdeck_config::model::{Config, Layout};
use camdeck_config::paths::DataDir;
use camdeck_config::store::ConfigStore;
use camdeck_lan::provider::LanProvider;

use super::super::super::run;
use super::*;
use crate::sitemap::SitemapEffect;
use crate::state::AppState;

/// Taken by each test whose job waits for [`TURN`], which all tests of this process share.
static ALONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn runtime(home: &Path) -> (Runtime, AppState) {
    let dir = DataDir::resolve(Some(home.join("data").into()), Path::new("E:\\unused"));
    let state = AppState::new(&dir, &Config::default(), Layout::default());
    let store = Arc::new(InMemorySecretStore::new());
    let rt = Runtime::new(
        tokio::runtime::Handle::current(),
        Arc::new(ConfigStore::new(dir)),
        store.clone(),
        Arc::new(LanProvider::new(store, None)),
        home.join("bridges"),
    );
    (rt, state)
}

/// A notifier and the end it answers to. The channel closes when the job is done with its
/// notifier, so a job that sends nothing is told apart from one that has not answered yet.
fn notifier() -> (Notifier, mpsc::Receiver<Msg>) {
    let (tx, rx) = mpsc::channel();
    let repaint: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    (Notifier { tx, repaint }, rx)
}

async fn answer(rx: &mpsc::Receiver<Msg>) -> Option<Msg> {
    loop {
        match rx.try_recv() {
            Ok(msg) => return Some(msg),
            Err(mpsc::TryRecvError::Disconnected) => return None,
            Err(mpsc::TryRecvError::Empty) => {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_camera_without_a_scan_answers_never_and_its_tile_stays_asleep() {
    let _alone = ALONE.lock().await;
    let home = tempfile::tempdir().expect("tmp");
    let (mut rt, state) = runtime(home.path());
    let (handle, _rig) = tile();
    rt.tiles
        .insert_handle(camera(), Arc::into_inner(handle).expect("sole owner"));
    let tile = Arc::clone(&rt.tiles.handles[&camera()]);
    let (n, rx) = notifier();
    let effect = SitemapEffect::LocateLive {
        device: camera(),
        ticket: 41,
        stop: StopSignal::default(),
    };
    run(&rt, &state, effect, n);
    let msg = answer(&rx).await;
    assert!(
        matches!(
            msg,
            Some(Msg::Sitemap(SitemapMsg::LiveLocated {
                ticket: 41,
                found: Found::Never
            }))
        ),
        "{msg:?}"
    );
    assert_eq!(tile.holds(), 0, "the tile was never held");
}

#[tokio::test(start_paused = true)]
async fn a_job_that_never_gets_its_turn_still_answers() {
    let _alone = ALONE.lock().await;
    let _hung = TURN.lock().await;
    let home = tempfile::tempdir().expect("tmp");
    let (rt, state) = runtime(home.path());
    let (n, rx) = notifier();
    let effect = SitemapEffect::LocateLive {
        device: camera(),
        ticket: 42,
        stop: StopSignal::default(),
    };
    run(&rt, &state, effect, n);
    let msg = answer(&rx).await;
    assert!(
        matches!(
            msg,
            Some(Msg::Sitemap(SitemapMsg::LiveLocated {
                ticket: 42,
                found: Found::NotNow
            }))
        ),
        "{msg:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_stopped_job_sends_no_answer() {
    let home = tempfile::tempdir().expect("tmp");
    let (rt, state) = runtime(home.path());
    let stop = StopSignal::default();
    stop.set();
    let (n, rx) = notifier();
    let effect = SitemapEffect::LocateLive {
        device: camera(),
        ticket: 5,
        stop,
    };
    run(&rt, &state, effect, n);
    assert!(answer(&rx).await.is_none());
}

#[tokio::test(start_paused = true)]
async fn the_wake_answers_with_its_ticket_after_its_wait() {
    let home = tempfile::tempdir().expect("tmp");
    let (rt, state) = runtime(home.path());
    let (n, rx) = notifier();
    let after = Duration::from_secs(30);
    let start = tokio::time::Instant::now();
    run(&rt, &state, SitemapEffect::WakeLive { ticket: 9, after }, n);
    let msg = answer(&rx).await;
    assert!(
        matches!(msg, Some(Msg::Sitemap(SitemapMsg::LiveWake(9)))),
        "{msg:?}"
    );
    assert!(start.elapsed() >= after);
}
