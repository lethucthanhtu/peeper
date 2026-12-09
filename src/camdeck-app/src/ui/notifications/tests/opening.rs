//! What a click on a toast or an alarm opens.

use super::*;

#[test]
fn a_toast_click_with_nothing_to_open_still_focuses_the_camera() {
    let (mut state, _tiles, _home) = linked_state();
    let mut a = state.notifications.alarms[0].clone();
    a.has_picture = false;
    a.detail = None;
    state.notifications.alarms[0] = a.clone();
    let msgs = toast_open_msgs(&state, &a, false);
    assert!(matches!(
        msgs.as_slice(),
        [Msg::MarkAlarmRead(_), Msg::ToastActivated(d)] if d == &a.device_id
    ));
    // With playback the event opens and no extra focus is added.
    let msgs = toast_open_msgs(&state, &a, true);
    assert!(matches!(msgs.last(), Some(Msg::OpenPlaybackAt(..))));
}

#[test]
fn clicking_an_alarm_opens_its_playback_at_the_alarm_time() {
    let (mut state, _tiles, _home) = linked_state();
    let mut a = state.notifications.alarms[0].clone();
    a.at = UNIX_EPOCH + std::time::Duration::from_secs(1_700_001_200);
    a.has_picture = true;
    state.notifications.alarms[0] = a.clone();
    let msgs = open_alarm_msgs(&state, &a, true);
    assert!(matches!(
        msgs.as_slice(),
        [Msg::MarkAlarmRead(_), Msg::OpenPlaybackAt(d, id, 1_700_001_200)]
            if d == &a.device_id && id == &a.id
    ));
    let msgs = open_alarm_msgs(&state, &a, false);
    assert!(matches!(
        msgs.as_slice(),
        [Msg::MarkAlarmRead(_), Msg::FetchAlarmPicture(_, _, Some(0))]
    ));
}

#[test]
fn clicking_the_preview_opens_the_picture_even_when_the_camera_has_playback() {
    let (mut state, _tiles, _home) = linked_state();
    let mut a = state.notifications.alarms[0].clone();
    a.has_picture = true;
    state.notifications.alarms[0] = a.clone();
    let msgs = open_picture_msgs(&state, &a);
    assert!(matches!(
        msgs.as_slice(),
        [Msg::MarkAlarmRead(m), Msg::FetchAlarmPicture(d, p, Some(0))]
            if m == &a.id && d == &a.device_id && p == &a.id
    ));
}
