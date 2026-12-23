//! A job always ends: one that hangs or panics counts as "not now" and lets go of everything.

use std::future::pending;

use super::*;

#[tokio::test(start_paused = true)]
async fn a_job_that_hangs_is_given_up_after_a_minute_and_lets_the_tile_go() {
    let (tile, _rig) = tile();
    let start = tokio::time::Instant::now();
    let found = always_ends(async {
        let _live = tile.hold_live();
        pending().await
    })
    .await;
    assert_eq!(found, Found::NotNow);
    assert_eq!(start.elapsed(), Duration::from_secs(60));
    assert_eq!(tile.holds(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_job_that_panics_is_not_now_and_lets_the_tile_go() {
    let (tile, _rig) = tile();
    let found = always_ends(async {
        let _live = tile.hold_live();
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(tile.holds(), 1);
        panic!("on purpose")
    })
    .await;
    assert_eq!(found, Found::NotNow);
    assert_eq!(tile.holds(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_job_that_ends_in_time_keeps_its_answer() {
    let found = always_ends(async {
        tokio::time::sleep(Duration::from_secs(59)).await;
        Found::Never
    })
    .await;
    assert_eq!(found, Found::Never);
}

#[tokio::test]
async fn a_search_that_panics_says_nothing_about_the_scans() {
    let search = blocking(|| -> Option<Scan> { panic!("on purpose") }).await;
    assert_eq!(usable(search).err(), Some(Found::NotNow));
    assert_eq!(usable(Some(None)).err(), Some(Found::Never));
}
