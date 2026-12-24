//! What opening an alarm does, from its card, its picture or its toast.

use std::time::UNIX_EPOCH;

use crate::state::{AlarmView, AppState, Msg};

/// What a click on an alarm card does: mark it read, then open its recording at the alarm time
/// (which starts playing on its own), or the picture when the camera has no playback.
pub(crate) fn open_alarm_msgs(state: &AppState, alarm: &AlarmView, has_playback: bool) -> Vec<Msg> {
    if alarm.detail.is_some() {
        return vec![Msg::MarkAlarmRead(alarm.id.clone())];
    }
    if has_playback {
        let at = alarm
            .at
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        vec![
            Msg::MarkAlarmRead(alarm.id.clone()),
            Msg::OpenPlaybackAt(alarm.device_id.clone(), alarm.id.clone(), at),
        ]
    } else if alarm.has_picture {
        open_picture_msgs(state, alarm)
    } else {
        vec![Msg::MarkAlarmRead(alarm.id.clone())]
    }
}

/// What a toast click does for an alarm: what a card click opens, and the camera itself when
/// there is nothing to open (no playback, no picture, or a status entry), so the click always
/// brings something up.
pub(crate) fn toast_open_msgs(state: &AppState, alarm: &AlarmView, has_playback: bool) -> Vec<Msg> {
    let mut msgs = open_alarm_msgs(state, alarm, has_playback);
    if msgs.iter().all(|m| matches!(m, Msg::MarkAlarmRead(_))) {
        msgs.push(Msg::ToastActivated(alarm.device_id.clone()));
    }
    msgs
}

/// What a click on the preview inside an alarm card does: mark it read and open the lightbox,
/// even when the camera also has playback (a click elsewhere on the card opens playback).
pub(crate) fn open_picture_msgs(state: &AppState, alarm: &AlarmView) -> Vec<Msg> {
    let index = state
        .notifications
        .alarms
        .iter()
        .filter(|a| a.device_id == alarm.device_id && a.has_picture)
        .position(|a| a.id == alarm.id);
    vec![
        Msg::MarkAlarmRead(alarm.id.clone()),
        Msg::FetchAlarmPicture(alarm.device_id.clone(), alarm.id.clone(), index),
    ]
}
