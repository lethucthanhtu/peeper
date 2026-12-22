//! Alarms and detection of the scanned camera (ADR-0046 section 7). No camera is involved.

use std::time::{Duration, Instant, SystemTime};

use camdeck_core::caps::{EventKind, StreamId};
use camdeck_core::ids::{AlarmId, DeviceId};
use camdeck_core::traits::AlarmEvent;

use super::super::{
    ALERT_QUIET, AbortReason, DETECT_GRACE, ScanEvent, ScanInput, ScanOrigin, on_alarm,
};
use super::reducer::{finished, wind_down};
use super::sim::{device, preset_plan};
use crate::state::tests::state_with;
use crate::state::{AppState, Effect, Msg, update};

/// An approved, running scan of [`device`].
fn scanning() -> AppState {
    let mut st = state_with(&device());
    crate::state::scan::make_scannable(&mut st, &device());
    st.chosen.insert(device(), StreamId::Sub);
    update(&mut st, Msg::Scan(ScanEvent::Approve));
    update(
        &mut st,
        Msg::Scan(ScanEvent::Start {
            device: device(),
            plan: preset_plan(&[2, 3]),
            origin: ScanOrigin::Dialog,
        }),
    );
    assert!(st.scan.is_scanning(&device()));
    st
}

/// The state just after a scan of [`device`] ended at `at`.
fn ended_at(at: Instant) -> AppState {
    let mut st = state_with(&device());
    st.scan.ended = Some((device(), at));
    st
}

fn alarm(id: &str, device: DeviceId, kind: EventKind) -> AlarmEvent {
    AlarmEvent {
        id: AlarmId::new(id),
        device_id: device,
        kind,
        at: SystemTime::now(),
        has_picture: false,
    }
}

fn toasts(fx: &[Effect]) -> bool {
    fx.iter().any(|e| {
        matches!(
            e,
            Effect::ShowToast { .. } | Effect::FetchToastPicture { .. }
        )
    })
}

fn abort_reason(st: &AppState) -> Option<AbortReason> {
    st.scan.last_report.as_ref().and_then(|r| r.abort_reason)
}

#[test]
fn an_alarm_of_the_scanned_camera_is_filed_tagged_and_silent() {
    let mut st = scanning();
    let fx = update(
        &mut st,
        Msg::AlarmReceived(alarm("a", device(), EventKind::Motion)),
    );
    assert!(!toasts(&fx), "{fx:?}");
    assert_eq!(st.notifications.alarms.len(), 1);
    assert!(st.notifications.during_scan.contains(&AlarmId::new("a")));
    assert!(
        st.scan.is_scanning(&device()),
        "motion may be the sweep itself"
    );
}

#[test]
fn another_cameras_alarm_still_toasts() {
    let mut st = scanning();
    let other = DeviceId::new("cam-b");
    let fx = update(
        &mut st,
        Msg::AlarmReceived(alarm("b", other, EventKind::Person)),
    );
    assert!(toasts(&fx), "{fx:?}");
    assert!(st.notifications.during_scan.is_empty());
    assert!(st.scan.is_scanning(&device()));
}

#[test]
fn a_person_seen_by_the_scanned_camera_aborts_the_scan() {
    let mut st = scanning();
    let now = Instant::now();
    let hold = on_alarm(&mut st, &device(), &EventKind::Person, true, now);
    assert!(hold.quiet);
    let fx = wind_down(&mut st, ScanInput::ParkDone);
    assert!(finished(&fx), "{fx:?}");
    assert_eq!(abort_reason(&st), Some(AbortReason::DetectorEvent));
    assert!(
        st.scan.holds_alerts(&device(), Instant::now()),
        "the quiet time follows the end"
    );
}

#[test]
fn sweep_like_alarms_do_not_abort() {
    for kind in [
        EventKind::Motion,
        EventKind::SceneChange,
        EventKind::Tamper,
        EventKind::Sound,
        EventKind::LineCrossing,
        EventKind::LowBattery,
    ] {
        let mut st = scanning();
        let hold = on_alarm(&mut st, &device(), &kind, true, Instant::now());
        assert!(hold.quiet, "{kind:?}");
        assert!(hold.effects.is_empty(), "{kind:?}");
        assert!(st.scan.is_scanning(&device()), "{kind:?}");
    }
}

#[test]
fn a_local_detection_is_tagged_but_never_aborts() {
    let mut st = scanning();
    let hold = on_alarm(
        &mut st,
        &device(),
        &EventKind::Person,
        false,
        Instant::now(),
    );
    assert!(hold.quiet);
    assert!(hold.effects.is_empty());
    assert!(st.scan.is_scanning(&device()));
}

#[test]
fn alarms_stay_quiet_for_thirty_seconds_after_the_scan() {
    let end = Instant::now();
    let mut st = ended_at(end);
    let just_in = end + ALERT_QUIET - Duration::from_millis(1);
    let hold = on_alarm(&mut st, &device(), &EventKind::Person, true, just_in);
    assert!(hold.quiet);
    assert!(hold.effects.is_empty(), "nothing left to abort");
    let after = end + ALERT_QUIET;
    assert!(!on_alarm(&mut st, &device(), &EventKind::Person, true, after).quiet);
    let other = DeviceId::new("cam-b");
    assert!(!on_alarm(&mut st, &other, &EventKind::Person, true, end).quiet);
}

#[test]
fn an_alarm_long_after_the_scan_toasts_again() {
    let mut st = ended_at(Instant::now() - ALERT_QUIET - Duration::from_secs(1));
    let fx = update(
        &mut st,
        Msg::AlarmReceived(alarm("c", device(), EventKind::Person)),
    );
    assert!(toasts(&fx), "{fx:?}");
    assert!(st.notifications.during_scan.is_empty());
}

#[test]
fn detection_waits_out_the_scan_and_a_grace_after() {
    let st = scanning();
    let now = Instant::now();
    assert!(st.scan.holds_detection(&device(), now));
    assert!(st.detect_view(&device()).travelling, "overlay drops frames");
    let other = DeviceId::new("cam-b");
    assert!(!st.scan.holds_detection(&other, now));

    let end = Instant::now();
    let st = ended_at(end);
    let just_in = end + DETECT_GRACE - Duration::from_millis(1);
    assert!(st.scan.holds_detection(&device(), just_in));
    assert!(!st.scan.holds_detection(&device(), end + DETECT_GRACE));
}
