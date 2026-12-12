//! Reducer tests: events that arrive after the PC wakes from sleep become one summary toast.

use super::alarms::dnd_covering_now;
use super::*;
use crate::state::alarms::{CATCH_UP_START, Wake};
use camdeck_config::model::StartupNotify;

const MIN: Duration = Duration::from_secs(60);

fn alarm(dev: &DeviceId, id: &str, at: std::time::SystemTime) -> AlarmEvent {
    AlarmEvent {
        id: AlarmId::new(id),
        device_id: dev.clone(),
        kind: EventKind::Motion,
        at,
        has_picture: false,
    }
}

/// A state whose PC slept for 30 minutes and woke `woke_ago` before now. Returns the start
/// of the sleep.
fn woken(dev: &DeviceId, woke_ago: Duration) -> (AppState, std::time::SystemTime) {
    let mut st = state_with(dev);
    st.started_at -= MIN * 60;
    let woke_at = wake(&mut st, woke_ago);
    (st, woke_at - MIN * 30)
}

/// Sends a wake-up noticed `woke_ago` before now and returns its time.
fn wake(st: &mut AppState, woke_ago: Duration) -> std::time::SystemTime {
    let woke_at = std::time::SystemTime::now() - woke_ago;
    let fx = update(st, Msg::WokeFromSleep { woke_at });
    assert!(fx.is_empty(), "waking up alone shows nothing");
    woke_at
}

fn summary_label(st: &mut AppState) -> String {
    let fx = update(st, Msg::StartupSummaryDue);
    let [Effect::ShowToast { kind_label, .. }] = fx.as_slice() else {
        panic!("expected one summary toast, got {fx:?}");
    };
    kind_label.clone()
}

fn is_toast(fx: &[Effect]) -> bool {
    matches!(fx, [Effect::ShowToast { .. }])
}

#[test]
fn events_after_resume_give_one_summary() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let (mut st, asleep_since) = woken(&dev, Duration::ZERO);
    let fx = update(
        &mut st,
        Msg::AlarmReceived(alarm(&dev, "a", asleep_since + MIN)),
    );
    assert!(matches!(
        fx.as_slice(),
        [Effect::StartupSummaryAfter(d)] if *d == STARTUP_SUMMARY_DELAY
    ));
    for (i, id) in ["b", "c"].into_iter().enumerate() {
        let at = asleep_since + MIN * (2 + i as u32);
        let fx = update(&mut st, Msg::AlarmReceived(alarm(&dev, id, at)));
        assert!(fx.is_empty(), "late events never toast on their own");
    }
    // From before the sleep, but Peeper never received it (a bridge dropped it): it passed
    // the dedupe, so it counts too.
    let fx = update(
        &mut st,
        Msg::AlarmReceived(alarm(&dev, "d", asleep_since - MIN)),
    );
    assert!(fx.is_empty());
    assert_eq!(st.notifications.alarms.len(), 4, "the centre gets them all");

    assert_eq!(
        summary_label(&mut st),
        crate::i18n::notify::asleep_summary(4)
    );
    assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
}

#[test]
fn live_event_during_catch_up_toasts_normally() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let (mut st, _) = woken(&dev, Duration::ZERO);
    // An event that happens after waking is live, even while the catch-up runs.
    let now = std::time::SystemTime::now();
    let fx = update(&mut st, Msg::AlarmReceived(alarm(&dev, "now", now)));
    assert!(is_toast(&fx), "{fx:?}");
}

#[test]
fn an_event_stamped_at_the_wake_time_is_live() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let mut st = state_with(&dev);
    st.started_at -= MIN * 60;
    let woke_at = wake(&mut st, Duration::ZERO);
    let fx = update(&mut st, Msg::AlarmReceived(alarm(&dev, "a", woke_at)));
    assert!(is_toast(&fx), "{fx:?}");
}

#[test]
fn a_lagging_camera_clock_after_the_start_bound_still_toasts() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    // Woke 6 minutes ago; the camera clock runs 10 minutes behind, so a live event looks
    // stamped before the wake. Its first late event comes after the bound: no batch, a toast.
    let (mut st, _) = woken(&dev, CATCH_UP_START + MIN);
    let lagging = std::time::SystemTime::now() - MIN * 10;
    for id in ["a", "b"] {
        let fx = update(&mut st, Msg::AlarmReceived(alarm(&dev, id, lagging)));
        assert!(is_toast(&fx), "{fx:?}");
    }
    assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
}

#[test]
fn slow_reconnect_after_resume_still_gives_one_summary() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    // Woke longer ago than the window, but the camera only reconnects now (an expired
    // session): its batch opens on arrival, inside the start bound.
    let (mut st, asleep_since) = woken(&dev, HISTORY_WINDOW + MIN);
    for id in ["a", "b", "c"] {
        let fx = update(
            &mut st,
            Msg::AlarmReceived(alarm(&dev, id, asleep_since + MIN)),
        );
        assert!(!is_toast(&fx), "{fx:?}");
    }
    assert_eq!(
        summary_label(&mut st),
        crate::i18n::notify::asleep_summary(3)
    );
}

#[test]
fn a_second_wake_starts_a_new_catch_up() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    // The first wake is past the start bound: a late event toasts on its own.
    let (mut st, asleep_since) = woken(&dev, CATCH_UP_START + MIN);
    let fx = update(
        &mut st,
        Msg::AlarmReceived(alarm(&dev, "a", asleep_since + MIN)),
    );
    assert!(is_toast(&fx), "{fx:?}");
    // A second sleep: its catch-up starts empty, so late events are summarised again.
    let woke_at = wake(&mut st, Duration::ZERO);
    assert_eq!(st.notifications.wake, Some(Wake::new(woke_at)));
    let fx = update(&mut st, Msg::AlarmReceived(alarm(&dev, "b", woke_at - MIN)));
    assert!(!is_toast(&fx), "{fx:?}");
    assert_eq!(
        summary_label(&mut st),
        crate::i18n::notify::asleep_summary(1)
    );
}

#[test]
fn start_up_and_sleep_events_in_one_wait_use_the_closed_wording() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let (mut st, asleep_since) = woken(&dev, Duration::ZERO);
    let started = st.started_at;
    st.notifications.seen_before = Some(started - MIN * 30);
    // Missed while Peeper was closed, then one from the sleep.
    let fx = update(
        &mut st,
        Msg::AlarmReceived(alarm(&dev, "closed", started - MIN)),
    );
    assert!(!is_toast(&fx), "{fx:?}");
    let fx = update(
        &mut st,
        Msg::AlarmReceived(alarm(&dev, "asleep", asleep_since + MIN)),
    );
    assert!(!is_toast(&fx), "{fx:?}");
    assert_eq!(
        summary_label(&mut st),
        crate::i18n::notify::closed_summary(2)
    );
}

#[test]
fn resume_with_dnd_shows_nothing() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let (mut st, asleep_since) = woken(&dev, Duration::ZERO);
    st.settings.notifications.dnd = Some(dnd_covering_now());
    let fx = update(
        &mut st,
        Msg::AlarmReceived(alarm(&dev, "a", asleep_since + MIN)),
    );
    assert!(!is_toast(&fx), "{fx:?}");
    assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
    assert_eq!(st.notifications.alarms.len(), 1);
}

#[test]
fn resume_respects_at_startup_mode() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let (mut st, asleep_since) = woken(&dev, Duration::ZERO);
    st.settings.notifications.at_startup = StartupNotify::Nothing;
    for id in ["a", "b"] {
        let fx = update(
            &mut st,
            Msg::AlarmReceived(alarm(&dev, id, asleep_since + MIN)),
        );
        assert!(fx.is_empty(), "Nothing: late events are filed silently");
    }
    assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
    assert_eq!(st.notifications.alarms.len(), 2);
    // Notifications off: nothing either, and the events are still listed.
    let (mut st, asleep_since) = woken(&dev, Duration::ZERO);
    st.settings.notifications.enabled = false;
    let fx = update(
        &mut st,
        Msg::AlarmReceived(alarm(&dev, "a", asleep_since + MIN)),
    );
    assert!(fx.is_empty());
    assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
    assert_eq!(st.notifications.alarms.len(), 1);
}

#[test]
fn no_resume_keeps_live_toasts() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let mut st = state_with(&dev);
    st.started_at -= MIN * 60;
    // Without a wake-up, a late event after start-up still toasts as it always did.
    let fx = update(
        &mut st,
        Msg::AlarmReceived(alarm(&dev, "late", std::time::SystemTime::now() - MIN * 5)),
    );
    assert!(is_toast(&fx), "{fx:?}");
}
