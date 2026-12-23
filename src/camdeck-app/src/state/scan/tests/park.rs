//! The park answer: a failed park is reported, so the user learns the camera may not be back
//! at home. A good answer is kept as an answer, never as proof. No camera is involved.

use super::super::{ScanEvent, ScanInput, ScanReport};
use super::reducer::{finished, scanning, wind_down};
use crate::state::{AppState, Msg, update};

fn stopped_with(park_reply: ScanInput) -> ScanReport {
    let (mut st, _) = scanning();
    update(&mut st, Msg::Scan(ScanEvent::Stop));
    let fx = wind_down(&mut st, park_reply);
    assert!(finished(&fx), "{fx:?}");
    last(&st)
}

fn last(st: &AppState) -> ScanReport {
    st.scan
        .last_report
        .clone()
        .unwrap_or_else(|| panic!("no report"))
}

#[test]
fn a_failed_park_is_reported_as_not_parked() {
    let report = stopped_with(ScanInput::ParkFailed);
    assert_eq!(report.parked, Some(false), "{report:?}");
    assert!(!report.home_answered, "{report:?}");
}

#[test]
fn an_answered_park_alone_does_not_say_the_camera_is_home() {
    let report = stopped_with(ScanInput::ParkDone);
    assert_eq!(report.parked, None, "{report:?}");
    assert!(report.home_answered, "{report:?}");
}

#[test]
fn closing_the_app_does_not_claim_the_camera_is_parked() {
    let (mut st, _) = scanning();
    let fx = update(&mut st, Msg::Scan(ScanEvent::Shutdown));
    assert!(finished(&fx), "{fx:?}");
    // The park was sent without waiting for its answer.
    assert_eq!(last(&st).parked, None);
}
