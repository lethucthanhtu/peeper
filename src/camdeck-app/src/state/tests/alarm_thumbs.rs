//! Reducer tests: Alarm thumbnails in the notification centre.

use super::*;

#[test]
fn requesting_a_thumbnail_marks_it_loading_and_fetches_once() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let mut st = state_with(&dev);
    let req = || Msg::RequestAlarmThumb(dev.clone(), AlarmId::new("a1"));
    let fx = update(&mut st, req());
    assert!(matches!(&fx[..], [Effect::FetchAlarmThumb(d, a)] if *d == dev && a.as_str() == "a1"));
    assert_eq!(
        st.notifications
            .thumbs
            .get(&(dev.clone(), AlarmId::new("a1"))),
        Some(&ThumbState::Loading)
    );
    assert!(
        update(&mut st, req()).is_empty(),
        "a second request must not refetch"
    );
}

#[test]
fn thumbnail_fetches_in_flight_are_bounded() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let mut st = state_with(&dev);
    for i in 0..NotificationCenter::MAX_THUMBS_IN_FLIGHT {
        let fx = update(
            &mut st,
            Msg::RequestAlarmThumb(dev.clone(), AlarmId::new(format!("a{i}"))),
        );
        assert_eq!(fx.len(), 1);
    }
    assert!(!st.notifications.can_request_thumb());
    let extra = AlarmId::new("extra");
    assert!(update(&mut st, Msg::RequestAlarmThumb(dev.clone(), extra.clone())).is_empty());
    assert!(
        !st.notifications
            .thumbs
            .contains_key(&(dev.clone(), extra.clone()))
    );
    // A finished fetch frees a slot.
    update(
        &mut st,
        Msg::AlarmThumbLoaded(dev.clone(), AlarmId::new("a0"), Ok(thumb_px())),
    );
    assert!(st.notifications.can_request_thumb());
    assert_eq!(update(&mut st, Msg::RequestAlarmThumb(dev, extra)).len(), 1);
}

#[test]
fn a_loaded_thumbnail_is_ready_until_the_ui_takes_it() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let id = AlarmId::new("a1");
    let key = (dev.clone(), id.clone());
    let mut st = state_with(&dev);
    update(&mut st, Msg::RequestAlarmThumb(dev.clone(), id.clone()));
    update(
        &mut st,
        Msg::AlarmThumbLoaded(dev.clone(), id.clone(), Ok(thumb_px())),
    );
    assert!(matches!(
        st.notifications.thumbs.get(&key),
        Some(ThumbState::Ready(_))
    ));
    update(&mut st, Msg::AlarmThumbTaken(dev, id));
    assert!(
        !st.notifications.thumbs.contains_key(&key),
        "pixels are dropped once uploaded"
    );
}

#[test]
fn a_missing_or_wrong_code_locks_the_thumbnail_and_other_errors_fail_it() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let mut st = state_with(&dev);
    for (id, why) in [("a1", ThumbFailure::Locked), ("a2", ThumbFailure::Failed)] {
        let id = AlarmId::new(id);
        update(&mut st, Msg::RequestAlarmThumb(dev.clone(), id.clone()));
        update(&mut st, Msg::AlarmThumbLoaded(dev.clone(), id, Err(why)));
    }
    let get = |st: &AppState, id: &str| {
        st.notifications
            .thumbs
            .get(&(dev.clone(), AlarmId::new(id)))
            .cloned()
    };
    assert_eq!(get(&st, "a1"), Some(ThumbState::Locked));
    assert_eq!(get(&st, "a2"), Some(ThumbState::Failed));
    // Neither is retried on its own ...
    assert!(
        update(
            &mut st,
            Msg::RequestAlarmThumb(dev.clone(), AlarmId::new("a1"))
        )
        .is_empty()
    );
    // ... but reopening the panel gives them another try (the code may have been entered).
    update(&mut st, Msg::ToggleNotificationCenter);
    assert!(get(&st, "a1").is_none() && get(&st, "a2").is_none());
}

#[test]
fn opening_the_notification_centre_never_closes_it() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let mut st = state_with(&dev);
    assert!(update(&mut st, Msg::OpenNotificationCenter).is_empty());
    assert!(st.notifications.open);
    // A second click on the summary toast leaves it open; the bell still toggles.
    update(&mut st, Msg::OpenNotificationCenter);
    assert!(st.notifications.open);
    update(&mut st, Msg::ToggleNotificationCenter);
    assert!(!st.notifications.open);
}

#[test]
fn a_late_thumbnail_for_a_forgotten_request_is_ignored() {
    let dev = DeviceId::bridge("ezviz", "cam1");
    let mut st = state_with(&dev);
    update(
        &mut st,
        Msg::AlarmThumbLoaded(dev.clone(), AlarmId::new("zz"), Ok(thumb_px())),
    );
    assert!(st.notifications.thumbs.is_empty());
}
