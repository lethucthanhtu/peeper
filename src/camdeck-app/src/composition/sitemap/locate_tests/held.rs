use std::future::{pending, ready};
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

/// The picture and the time the job took, on the paused clock.
async fn timed<G>(
    tile: &Arc<TileHandle>,
    grab: impl FnMut(Instant) -> G,
) -> (Option<RgbImage>, Duration)
where
    G: Future<Output = Option<RgbImage>>,
{
    let start = tokio::time::Instant::now();
    let got = held_picture(tile, grab).await;
    (got, start.elapsed())
}

/// Sets the flag when it is dropped.
struct Flag(Arc<AtomicBool>);

impl Drop for Flag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[tokio::test(start_paused = true)]
async fn the_tile_is_held_while_a_picture_is_awaited_and_let_go_after() {
    let (tile, _rig) = tile();
    let seen = Mutex::new(Vec::new());
    let mut n = 0;
    let got = held_picture(&tile, |_| {
        n += 1;
        seen.lock().unwrap().push(tile.holds());
        ready(Some(pic(n)))
    })
    .await;
    assert_eq!(got, Some(pic(2)));
    assert_eq!(*seen.lock().unwrap(), [1, 1], "held for both grabs");
    assert_eq!(tile.holds(), 0);
}

#[tokio::test(start_paused = true)]
async fn the_tile_is_let_go_when_no_picture_comes() {
    let (tile, _rig) = tile();
    let (got, took) = timed(&tile, |_| ready(None)).await;
    assert_eq!(got, None);
    assert_eq!(took, Duration::from_secs(5));
    assert_eq!(tile.holds(), 0);
}

#[tokio::test(start_paused = true)]
async fn the_tile_is_let_go_when_the_picture_never_changes() {
    let (tile, _rig) = tile();
    let (got, took) = timed(&tile, |_| ready(Some(pic(7)))).await;
    assert_eq!(got, None);
    assert_eq!(took, Duration::from_secs(5));
    assert_eq!(tile.holds(), 0);
}

#[tokio::test(start_paused = true)]
async fn the_tile_is_let_go_when_the_grab_never_answers() {
    let (tile, _rig) = tile();
    let (got, took) = timed(&tile, |_| pending()).await;
    assert_eq!(got, None);
    assert_eq!(took, Duration::from_secs(5));
    assert_eq!(tile.holds(), 0);
}

#[tokio::test(start_paused = true)]
async fn the_tile_is_let_go_when_the_job_is_dropped_half_way() {
    let (tile, _rig) = tile();
    let early = tokio::time::timeout(
        Duration::from_secs(1),
        held_picture(&tile, |_| {
            assert_eq!(tile.holds(), 1, "held while waiting");
            pending::<Option<RgbImage>>()
        }),
    )
    .await;
    assert!(early.is_err(), "the job was cut short");
    assert_eq!(tile.holds(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_picture_equal_to_an_earlier_grab_never_counts() {
    let (tile, _rig) = tile();
    let mut n = 0;
    let got = held_picture(&tile, |_| {
        n += 1;
        ready(Some(pic(if n < 5 { 1 } else { 2 })))
    })
    .await;
    assert_eq!(
        got,
        Some(pic(2)),
        "the stalled stream gave only the first picture"
    );
    assert_eq!(n, 5, "a try, a pause, then a later different picture");
}

#[tokio::test(start_paused = true)]
async fn a_later_different_picture_counts() {
    let mut n = 0;
    let got = fresh(Instant::now(), &mut |_| {
        n += 1;
        ready(Some(pic(if n < 3 { 1 } else { 9 })))
    })
    .await;
    assert_eq!(got, Some(pic(9)));
}

#[tokio::test(start_paused = true)]
async fn a_stop_set_before_the_job_drops_it_unstarted() {
    let stop = StopSignal::default();
    stop.set();
    let (ran, dropped) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    let (job_ran, guard) = (Arc::clone(&ran), Flag(Arc::clone(&dropped)));
    let job = async move {
        let _guard = guard;
        job_ran.store(true, Ordering::SeqCst);
        1
    };
    assert_eq!(unless_stopped(&stop, job).await, None);
    assert!(!ran.load(Ordering::SeqCst), "the job never ran");
    assert!(dropped.load(Ordering::SeqCst), "the job was dropped");
}

#[tokio::test(start_paused = true)]
async fn a_stop_during_the_job_drops_it_and_lets_go_of_the_tile() {
    let (tile, _rig) = tile();
    let stop = StopSignal::default();
    let job = held_picture(&tile, |_| pending::<Option<RgbImage>>());
    let stopper = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(tile.holds(), 1, "held until the stop");
        stop.set();
    };
    let (answer, ()) = tokio::join!(unless_stopped(&stop, job), stopper);
    assert_eq!(answer, None);
    assert_eq!(tile.holds(), 0);
}

#[tokio::test(start_paused = true)]
async fn an_answer_is_passed_on_while_nothing_stops_the_job() {
    let stop = StopSignal::default();
    assert_eq!(unless_stopped(&stop, async { 7 }).await, Some(7));
}
