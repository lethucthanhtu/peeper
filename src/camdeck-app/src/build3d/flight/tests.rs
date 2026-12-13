//! Tests for the single-flight guard.

use std::time::Duration;

use super::*;

#[test]
fn a_second_build_in_the_same_folder_is_refused_until_the_first_ends() {
    let flights = Arc::new(Flights::default());
    let root = Path::new("data");
    let first = flights.enter(root).expect("first");
    assert!(matches!(flights.enter(root), Err(Build3dError::Busy)));
    assert!(!flights.idle(root));
    drop(first);
    assert!(flights.idle(root));
    assert!(flights.enter(root).is_ok());
}

#[test]
fn another_data_folder_is_not_blocked() {
    let flights = Arc::new(Flights::default());
    let _a = flights.enter(Path::new("a")).expect("a");
    assert!(flights.enter(Path::new("b")).is_ok());
}

#[tokio::test]
async fn cancel_reaches_the_running_build_even_before_it_listens() {
    let flights = Arc::new(Flights::default());
    let root = Path::new("data");
    let flight = flights.enter(root).expect("flight");
    flights.cancel(root);
    tokio::time::timeout(Duration::from_secs(5), flight.cancelled())
        .await
        .expect("the cancel was kept");
}

#[tokio::test]
async fn cancel_with_no_build_is_forgotten() {
    let flights = Arc::new(Flights::default());
    let root = Path::new("data");
    flights.cancel(root);
    let flight = flights.enter(root).expect("flight");
    let waited = tokio::time::timeout(Duration::from_millis(50), flight.cancelled()).await;
    assert!(
        waited.is_err(),
        "an old cancel must not stop the next build"
    );
}
