//! Reducer tests: Alarms, the notification centre, start-up summaries and do-not-disturb.

use super::*;

#[test]
fn alarm_received_increments_unread_and_updates_history() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let mut st = state_with(&dev);
    let alarm1 = AlarmEvent {
        id: AlarmId::new("alm-1"),
        device_id: dev.clone(),
        kind: EventKind::Motion,
        at: std::time::SystemTime::now(),
        has_picture: true,
    };
    let fx = update(&mut st, Msg::AlarmReceived(alarm1));
    assert_eq!(st.notifications.alarms.len(), 1);
    assert_eq!(st.notifications.unread, 1);
    assert_eq!(st.notifications.alarms[0].id.as_str(), "alm-1");
    assert!(!st.notifications.alarms[0].read);
    // With has_picture=true, we fetch the picture first for the toast image
    assert!(matches!(fx.as_slice(), [Effect::FetchToastPicture { .. }]));

    let alarm2 = AlarmEvent {
        id: AlarmId::new("alm-2"),
        device_id: dev.clone(),
        kind: EventKind::Person,
        at: std::time::SystemTime::now(),
        has_picture: false,
    };
    let fx = update(&mut st, Msg::AlarmReceived(alarm2));
    assert_eq!(st.notifications.alarms.len(), 2);
    assert_eq!(st.notifications.unread, 2);
    // With has_picture=false, toast is shown immediately
    assert!(matches!(fx.as_slice(), [Effect::ShowToast { .. }]));

    // Mark one read
    update(&mut st, Msg::MarkAlarmRead(AlarmId::new("alm-2")));
    assert_eq!(st.notifications.unread, 1);
    assert!(st.notifications.alarms[0].read);
    assert!(!st.notifications.alarms[1].read);

    // Mark all read
    update(&mut st, Msg::MarkAllAlarmsRead);
    assert_eq!(st.notifications.unread, 0);
    assert!(st.notifications.alarms.iter().all(|a| a.read));
}

#[test]
fn past_alarms_fill_the_centre_without_toast_and_dedupe_by_id() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let mut st = state_with(&dev);
    let hour = std::time::Duration::from_secs(3600);
    let alarm = |id: &str, at: std::time::SystemTime| AlarmEvent {
        id: AlarmId::new(id),
        device_id: dev.clone(),
        kind: EventKind::Motion,
        at,
        has_picture: false,
    };
    let started = st.started_at;
    // History from before the app started: kept, no toast.
    let fx = update(&mut st, Msg::AlarmReceived(alarm("old-2", started - hour)));
    assert!(fx.is_empty());
    let fx = update(
        &mut st,
        Msg::AlarmReceived(alarm("old-1", started - hour * 3)),
    );
    assert!(fx.is_empty());
    // A new alarm toasts.
    let now = std::time::SystemTime::now();
    let fx = update(&mut st, Msg::AlarmReceived(alarm("new", now)));
    assert!(matches!(fx.as_slice(), [Effect::ShowToast { .. }]));
    // The same id again (the bridge resent it) changes nothing and never toasts.
    let fx = update(&mut st, Msg::AlarmReceived(alarm("new", now)));
    assert!(fx.is_empty());
    let ids: Vec<_> = st
        .notifications
        .alarms
        .iter()
        .map(|a| a.id.as_str())
        .collect();
    assert_eq!(ids, ["new", "old-2", "old-1"], "newest first by time");
    assert_eq!(st.notifications.unread, 3);
}

fn startup_alarm(dev: &DeviceId, id: &str, at: std::time::SystemTime) -> AlarmEvent {
    AlarmEvent {
        id: AlarmId::new(id),
        device_id: dev.clone(),
        kind: EventKind::Motion,
        at,
        has_picture: true,
    }
}

#[test]
fn events_missed_while_closed_become_one_summary_toast() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let mut st = state_with(&dev);
    let min = std::time::Duration::from_secs(60);
    let started = st.started_at;
    st.notifications.seen_before = Some(started - min * 30);
    // Two events after the marker: missed. The first schedules the summary once.
    let fx = update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&dev, "a", started - min * 10)),
    );
    assert!(matches!(
        fx.as_slice(),
        [Effect::StartupSummaryAfter(d)] if *d == STARTUP_SUMMARY_DELAY
    ));
    let fx = update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&dev, "b", started - min * 5)),
    );
    assert!(fx.is_empty(), "old events never toast on their own");
    // Before the marker: Peeper was running then, so not missed.
    let fx = update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&dev, "c", started - min * 60)),
    );
    assert!(fx.is_empty());
    assert_eq!(
        st.notifications.alarms.len(),
        3,
        "the centre still gets them all"
    );
    let fx = update(&mut st, Msg::StartupSummaryDue);
    let [
        Effect::ShowToast {
            kind_label,
            picture_path: None,
            ..
        },
    ] = fx.as_slice()
    else {
        panic!("expected one summary toast, got {fx:?}");
    };
    assert!(kind_label.starts_with("2 "), "{kind_label}");
    let [Effect::ShowToast { device_id, .. }] = fx.as_slice() else {
        unreachable!()
    };
    assert_eq!(
        device_id.as_str(),
        crate::actions::toast_launch(crate::actions::ActionId::Notifications),
        "a click on the summary opens the notification centre"
    );
    // The count is consumed: a second due shows nothing.
    assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
}

#[test]
fn no_missed_events_or_no_marker_means_no_summary() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let mut st = state_with(&dev);
    let started = st.started_at;
    let min = std::time::Duration::from_secs(60);
    // No marker (first run): nothing counts as missed.
    assert_eq!(st.notifications.seen_before, None);
    let fx = update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&dev, "a", started - min)),
    );
    assert!(fx.is_empty());
    assert!(
        update(&mut st, Msg::StartupSummaryDue).is_empty(),
        "N = 0 shows nothing"
    );
    // A muted kind is not missed either.
    st.notifications.seen_before = Some(started - min * 30);
    st.settings
        .notifications
        .set_kind_enabled(EventKind::Motion.filter_key(), false);
    let fx = update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&dev, "b", started - min)),
    );
    assert!(fx.is_empty());
    assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
}

fn summary_count(fx: &[Effect]) -> Option<String> {
    match fx {
        [Effect::ShowToast { kind_label, .. }] => Some(kind_label.clone()),
        _ => None,
    }
}

/// A Do Not Disturb range that covers the current local minute.
pub(super) fn dnd_covering_now() -> camdeck_config::model::DndSchedule {
    let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    let mins = now.hour() as u16 * 60 + now.minute() as u16;
    let at = |m: u16| (((m % 1440) / 60) as u8, ((m % 1440) % 60) as u8);
    camdeck_config::model::DndSchedule {
        start: at(mins + 1440 - 1),
        end: at(mins + 2),
    }
}

#[test]
fn history_after_a_slow_login_still_gets_a_summary_but_a_reconnect_does_not() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let mut st = state_with(&dev);
    let min = std::time::Duration::from_secs(60);
    // The login took 10 minutes (MFA, captcha): history arrives long after start-up.
    st.started_at -= min * 10;
    let started = st.started_at;
    st.notifications.seen_before = Some(started - min * 30);
    let first = update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&dev, "a", started - min * 10)),
    );
    assert!(matches!(first.as_slice(), [Effect::StartupSummaryAfter(_)]));
    let fx = update(&mut st, Msg::StartupSummaryDue);
    assert!(
        summary_count(&fx).is_some_and(|l| l.starts_with("1 ")),
        "{fx:?}"
    );
    // A later page of the same batch, after the first summary: its own summary.
    let late = update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&dev, "b", started - min * 5)),
    );
    assert!(matches!(late.as_slice(), [Effect::StartupSummaryAfter(_)]));
    assert_eq!(update(&mut st, Msg::StartupSummaryDue).len(), 1);
    // Once the batch has closed, a reconnect replaying history raises nothing.
    let since = st.notifications.history_since[&dev];
    st.notifications
        .history_since
        .insert(dev.clone(), since - HISTORY_WINDOW - min);
    let replay = update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&dev, "c", started - min * 4)),
    );
    assert!(replay.is_empty());
    assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
}

#[test]
fn a_camera_clock_running_ahead_does_not_toast_its_history_one_by_one() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let other = DeviceId::bridge("ezviz", "cam2");
    let mut st = state_with(&dev);
    let min = std::time::Duration::from_secs(60);
    let started = st.started_at;
    st.notifications.seen_before = Some(started - min * 30);
    update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&dev, "a", started - min * 10)),
    );
    // Same history batch, stamped in the future by a clock 2 minutes ahead.
    let ahead = update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&dev, "b", started + min * 2)),
    );
    assert!(ahead.is_empty(), "skewed history must not toast: {ahead:?}");
    let fx = update(&mut st, Msg::StartupSummaryDue);
    assert!(
        summary_count(&fx).is_some_and(|l| l.starts_with("2 ")),
        "{fx:?}"
    );
    // An event stamped by now, inside the batch, is a real live alarm: it toasts.
    let now_live = update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&dev, "e", std::time::SystemTime::now())),
    );
    assert!(
        !now_live.is_empty(),
        "a live alarm after history still toasts"
    );
    // A camera without a history batch is live: the same timestamp toasts.
    let live = update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&other, "c", started + min * 2)),
    );
    assert!(
        matches!(
            live.as_slice(),
            [Effect::ShowToast { .. } | Effect::FetchToastPicture { .. }]
        ),
        "{live:?}"
    );
    // Far beyond the tolerance it is live even inside the batch.
    let far = update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(
            &dev,
            "d",
            std::time::SystemTime::now() + CLOCK_SKEW_TOLERANCE + min,
        )),
    );
    assert!(!far.is_empty());
}

fn near(a: std::time::SystemTime, b: std::time::SystemTime) -> bool {
    let d = a.duration_since(b).unwrap_or_else(|e| e.duration());
    d < std::time::Duration::from_secs(5)
}

#[test]
fn bridge_history_at_start_up_never_toasts_when_at_startup_is_nothing() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let mut st = state_with(&dev);
    st.settings.notifications.at_startup = camdeck_config::model::StartupNotify::Nothing;
    let min = std::time::Duration::from_secs(60);
    let started = st.started_at;
    st.notifications.seen_before = Some(started - min * 30);
    // The bridge sends its history ~2 s after start, newest first.
    for (id, age) in [("a", 2), ("b", 10), ("c", 20), ("d", 40)] {
        let fx = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&dev, id, started - min * age)),
        );
        assert!(fx.is_empty(), "history {id} must not toast: {fx:?}");
    }
    assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
    // The centre keeps them, at their real time.
    assert_eq!(st.notifications.alarms.len(), 4);
    let a = &st.notifications.alarms[0];
    assert_eq!(a.id.as_str(), "a");
    assert!(near(a.at, started - min * 2), "{:?} vs {:?}", a.at, started);
}

#[test]
fn bridge_history_at_start_up_becomes_one_summary_when_at_startup_is_summary() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let mut st = state_with(&dev);
    let min = std::time::Duration::from_secs(60);
    let started = st.started_at;
    st.notifications.seen_before = Some(started - min * 30);
    let mut fxs = Vec::new();
    for (id, age) in [("a", 2), ("b", 10), ("c", 20), ("d", 40)] {
        fxs.push(update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&dev, id, started - min * age)),
        ));
    }
    assert!(
        matches!(fxs[0].as_slice(), [Effect::StartupSummaryAfter(_)]),
        "{fxs:?}"
    );
    assert!(fxs[1..].iter().all(Vec::is_empty), "{fxs:?}");
    // Three are newer than the last-seen marker; the 40-minute-old one was seen.
    let fx = update(&mut st, Msg::StartupSummaryDue);
    assert!(
        summary_count(&fx).is_some_and(|l| l.starts_with("3 ")),
        "{fx:?}"
    );
}

#[test]
fn a_live_bridge_alarm_still_toasts_and_is_filed_at_its_real_time() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let mut st = state_with(&dev);
    let min = std::time::Duration::from_secs(60);
    let started = st.started_at;
    st.notifications.seen_before = Some(started - min * 30);
    update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&dev, "old", started - min * 5)),
    );
    let now = std::time::SystemTime::now();
    let fx = update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&dev, "live", now)),
    );
    assert!(
        matches!(fx.as_slice(), [Effect::FetchToastPicture { .. }]),
        "{fx:?}"
    );
    let live = st
        .notifications
        .alarms
        .iter()
        .find(|a| a.id.as_str() == "live")
        .unwrap();
    assert!(near(live.at, now));
}

#[test]
fn a_slow_second_account_with_history_gets_its_own_summary() {
    let fast = DeviceId::bridge("ezviz", "cam1");
    let slow = DeviceId::bridge("imou", "cam2");
    let mut st = state_with(&fast);
    let min = std::time::Duration::from_secs(60);
    // The second account's login took 10 minutes (captcha): start-up was 10 min ago.
    st.started_at -= min * 10;
    let started = st.started_at;
    st.notifications.seen_before = Some(started - min * 30);
    // The fast account's batch was summarised earlier; it has since closed.
    st.notifications.history_since.insert(
        fast.clone(),
        std::time::SystemTime::now() - HISTORY_WINDOW - min,
    );
    // Now the slow account's history arrives.
    let first = update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&slow, "s1", started - min * 3)),
    );
    assert!(
        matches!(first.as_slice(), [Effect::StartupSummaryAfter(_)]),
        "{first:?}"
    );
    let second = update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&slow, "s2", started - min * 8)),
    );
    assert!(second.is_empty(), "{second:?}");
    // A replay from the fast account (closed batch) adds nothing and never toasts.
    let replay = update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&fast, "f1", started - min * 4)),
    );
    assert!(replay.is_empty(), "{replay:?}");
    let fx = update(&mut st, Msg::StartupSummaryDue);
    assert!(
        summary_count(&fx).is_some_and(|l| l.starts_with("2 ")),
        "{fx:?}"
    );
}

#[test]
fn local_detection_alarms_toast_live_during_the_start_up_batch_in_both_modes() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let lan = DeviceId::lan("cam-lan");
    for mode in [
        camdeck_config::model::StartupNotify::Summary,
        camdeck_config::model::StartupNotify::Nothing,
    ] {
        let mut st = state_with(&dev);
        st.settings.notifications.at_startup = mode;
        let min = std::time::Duration::from_secs(60);
        let started = st.started_at;
        st.notifications.seen_before = Some(started - min * 30);
        update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&dev, "h", started - min * 5)),
        );
        // Local detection on a LAN camera, stamped by the PC clock.
        let now = std::time::SystemTime::now();
        let mut local = startup_alarm(&lan, "lan-1", now);
        local.has_picture = false;
        let fx = update(&mut st, Msg::LocalAlarm(local, None));
        assert!(
            matches!(fx.as_slice(), [Effect::ShowToast { .. }]),
            "{mode:?}: {fx:?}"
        );
        let filed = st
            .notifications
            .alarms
            .iter()
            .find(|a| a.id.as_str() == "lan-1")
            .unwrap();
        assert_eq!(filed.at, now);
        let expect = usize::from(mode == camdeck_config::model::StartupNotify::Summary);
        assert_eq!(
            update(&mut st, Msg::StartupSummaryDue).len(),
            expect,
            "{mode:?}"
        );
    }
}

#[test]
fn the_summary_is_dropped_when_dnd_or_notifications_turn_on_or_off_before_it_is_due() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let min = std::time::Duration::from_secs(60);
    let setup = || {
        let mut st = state_with(&dev);
        let started = st.started_at;
        st.notifications.seen_before = Some(started - min * 30);
        let fx = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&dev, "a", started - min)),
        );
        assert_eq!(fx.len(), 1, "the summary is scheduled");
        st
    };
    // Control: unchanged settings show the summary.
    assert_eq!(update(&mut setup(), Msg::StartupSummaryDue).len(), 1);
    // Do Not Disturb starts covering now after the events arrived.
    let mut st = setup();
    st.settings.notifications.dnd = Some(dnd_covering_now());
    assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
    // Notifications are switched off after the events arrived.
    let mut st = setup();
    st.settings.notifications.enabled = false;
    assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
}

#[test]
fn a_camera_turned_off_is_not_counted_in_the_summary() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let other = DeviceId::bridge("ezviz", "cam2");
    let mut st = state_with(&dev);
    let min = std::time::Duration::from_secs(60);
    let started = st.started_at;
    st.notifications.seen_before = Some(started - min * 30);
    st.settings
        .notifications
        .cameras
        .insert(dev.as_str().to_owned(), false);
    let off = update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&dev, "a", started - min)),
    );
    assert!(off.is_empty());
    assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
    update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&other, "b", started - min)),
    );
    let fx = update(&mut st, Msg::StartupSummaryDue);
    assert!(
        summary_count(&fx).is_some_and(|l| l.starts_with("1 ")),
        "{fx:?}"
    );
}

#[test]
fn at_startup_nothing_shows_no_summary() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let mut st = state_with(&dev);
    let started = st.started_at;
    let min = std::time::Duration::from_secs(60);
    st.notifications.seen_before = Some(started - min * 30);
    st.settings.notifications.at_startup = camdeck_config::model::StartupNotify::Nothing;
    let fx = update(
        &mut st,
        Msg::AlarmReceived(startup_alarm(&dev, "a", started - min)),
    );
    assert!(fx.is_empty());
    assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
    assert_eq!(st.notifications.alarms.len(), 1);
}

#[test]
fn a_local_alarm_with_a_frame_shows_the_preview_toast_and_without_one_the_text_toast() {
    let dev = DeviceId::lan("a");
    let mut st = state_with(&dev);
    let now = std::time::SystemTime::now();
    let mut ev = startup_alarm(&dev, "peeper-local-1", now);
    ev.has_picture = false;
    let preview = crate::notify_toast::Preview(std::sync::Arc::new(image::RgbImage::new(4, 2)));
    let fx = update(&mut st, Msg::LocalAlarm(ev.clone(), Some(preview.clone())));
    assert!(
        matches!(fx.as_slice(), [Effect::ShowPreviewToast { preview: p, .. }] if *p == preview),
        "{fx:?}"
    );
    ev.id = AlarmId::new("peeper-local-2");
    let fx = update(&mut st, Msg::LocalAlarm(ev, None));
    assert!(
        matches!(
            fx.as_slice(),
            [Effect::ShowToast {
                picture_path: None,
                ..
            }]
        ),
        "{fx:?}"
    );
}

#[test]
fn alarm_settings_gate_toast_but_not_history() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let mut st = state_with(&dev);

    // 1. Globally disabled
    st.settings.notifications.enabled = false;
    let alarm = AlarmEvent {
        id: AlarmId::new("alm-1"),
        device_id: dev.clone(),
        kind: EventKind::Motion,
        at: std::time::SystemTime::now(),
        has_picture: false,
    };
    let fx = update(&mut st, Msg::AlarmReceived(alarm));
    assert!(fx.is_empty(), "suppressed when globally disabled");
    assert_eq!(st.notifications.alarms.len(), 1);
    assert_eq!(st.notifications.unread, 1);

    // 2. Camera disabled
    st.settings.notifications.enabled = true;
    st.settings
        .notifications
        .cameras
        .insert(dev.as_str().to_string(), false);
    let alarm2 = AlarmEvent {
        id: AlarmId::new("alm-2"),
        device_id: dev.clone(),
        kind: EventKind::Motion,
        at: std::time::SystemTime::now(),
        has_picture: false,
    };
    let fx = update(&mut st, Msg::AlarmReceived(alarm2));
    assert!(fx.is_empty(), "suppressed when camera disabled");
    assert_eq!(st.notifications.alarms.len(), 2);

    // 3. Kind disabled
    st.settings
        .notifications
        .cameras
        .insert(dev.as_str().to_string(), true);
    st.settings.notifications.kinds = vec!["person".into()]; // motion is not enabled
    let alarm3 = AlarmEvent {
        id: AlarmId::new("alm-3"),
        device_id: dev.clone(),
        kind: EventKind::Motion,
        at: std::time::SystemTime::now(),
        has_picture: false,
    };
    let fx = update(&mut st, Msg::AlarmReceived(alarm3));
    assert!(fx.is_empty(), "suppressed when kind disabled");
    assert_eq!(st.notifications.alarms.len(), 3);

    // When kind is enabled:
    let alarm4 = AlarmEvent {
        id: AlarmId::new("alm-4"),
        device_id: dev.clone(),
        kind: EventKind::Person,
        at: std::time::SystemTime::now(),
        has_picture: false,
    };
    let fx = update(&mut st, Msg::AlarmReceived(alarm4));
    assert!(matches!(fx.as_slice(), [Effect::ShowToast { .. }]));
    assert_eq!(st.notifications.alarms.len(), 4);
}

#[test]
fn dnd_schedule_active_check() {
    let dnd_normal = DndSchedule {
        start: (13, 0),
        end: (14, 30),
    };
    assert!(!dnd_normal.is_active_at(12, 59));
    assert!(dnd_normal.is_active_at(13, 0));
    assert!(dnd_normal.is_active_at(14, 29));
    assert!(!dnd_normal.is_active_at(14, 30));

    let dnd_overnight = DndSchedule {
        start: (22, 0),
        end: (7, 0),
    };
    assert!(dnd_overnight.is_active_at(22, 0));
    assert!(dnd_overnight.is_active_at(23, 59));
    assert!(dnd_overnight.is_active_at(0, 0));
    assert!(dnd_overnight.is_active_at(6, 59));
    assert!(!dnd_overnight.is_active_at(7, 0));
    assert!(!dnd_overnight.is_active_at(12, 0));
}
