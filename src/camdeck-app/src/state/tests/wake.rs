//! Reducer tests: events that arrive after the PC wakes from sleep become one summary toast.

use super::alarms::dnd_covering_now;
use super::*;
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

/// A state whose PC slept for 30 minutes and woke `woke_ago` before now.
fn woken(dev: &DeviceId, woke_ago: Duration) -> (AppState, std::time::SystemTime) {
    let mut st = state_with(dev);
    st.started_at -= MIN * 60;
    let woke_at = std::time::SystemTime::now() - woke_ago;
    let asleep_since = woke_at - MIN * 30;
    let fx = update(
        &mut st,
        Msg::WokeFromSleep {
            asleep_since,
            woke_at,
        },
    );
    assert!(fx.is_empty(), "waking up alone shows nothing");
    (st, asleep_since)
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
    // Before the PC went to sleep: Peeper was awake then, so not missed.
    let fx = update(
        &mut st,
        Msg::AlarmReceived(alarm(&dev, "d", asleep_since - MIN)),
    );
    assert!(fx.is_empty());
    assert_eq!(st.notifications.alarms.len(), 4, "the centre gets them all");

    let fx = update(&mut st, Msg::StartupSummaryDue);
    let [Effect::ShowToast { kind_label, .. }] = fx.as_slice() else {
        panic!("expected one summary toast, got {fx:?}");
    };
    assert_eq!(*kind_label, crate::i18n::notify::asleep_summary(3));
    assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
}

#[test]
fn live_event_after_catch_up_window_toasts_normally() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let (mut st, asleep_since) = woken(&dev, Duration::ZERO);
    // An event that happens after waking is live, even while the catch-up runs.
    let now = std::time::SystemTime::now();
    let fx = update(&mut st, Msg::AlarmReceived(alarm(&dev, "now", now)));
    assert!(is_toast(&fx), "{fx:?}");
    // The first late event opens the camera's batch; once that batch has closed, a late
    // event toasts on its own, as after start-up.
    let wake = st.notifications.wake.as_mut().expect("woken");
    assert!(wake.catch_up(&dev, asleep_since + MIN, now - HISTORY_WINDOW - MIN));
    let fx = update(
        &mut st,
        Msg::AlarmReceived(alarm(&dev, "late", asleep_since + MIN)),
    );
    assert!(is_toast(&fx), "{fx:?}");
}

#[test]
fn slow_reconnect_after_resume_still_gives_one_summary() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    // Woke well over the window ago, but the camera only reconnects now (a captcha).
    let (mut st, asleep_since) = woken(&dev, HISTORY_WINDOW + MIN * 3);
    for id in ["a", "b", "c"] {
        let fx = update(
            &mut st,
            Msg::AlarmReceived(alarm(&dev, id, asleep_since + MIN)),
        );
        assert!(!is_toast(&fx), "{fx:?}");
    }
    let fx = update(&mut st, Msg::StartupSummaryDue);
    let [Effect::ShowToast { kind_label, .. }] = fx.as_slice() else {
        panic!("expected one summary toast, got {fx:?}");
    };
    assert_eq!(*kind_label, crate::i18n::notify::asleep_summary(3));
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
