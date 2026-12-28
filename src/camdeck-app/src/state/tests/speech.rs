//! The speech status of a camera: the preview gate, the switch and the stream all come first.

use super::*;
use crate::state::speech::{SpeechStatus, store};

/// A preview-build state with one camera whose speech alerts are on.
fn opted_in(id: &DeviceId) -> AppState {
    let mut st = state_with(id);
    st.preview = true;
    set_speech(&mut st, id, true);
    st
}

fn set_speech(st: &mut AppState, id: &DeviceId, speech: bool) {
    let mut value = st.settings.audio.camera(id);
    value.speech = speech;
    update(st, Msg::SetCameraAudio(id.clone(), value));
}

fn status(st: &AppState, id: &DeviceId) -> SpeechStatus {
    st.speech_status(id, st.tiles.get(id))
}

#[test]
fn a_live_camera_shows_the_last_report() {
    let id = DeviceId::lan("cam-1");
    let mut st = opted_in(&id);
    live(&id, &mut st, StateKind::Live);
    assert_eq!(status(&st, &id), SpeechStatus::Starting, "no report yet");
    store(&mut st, id.clone(), SpeechStatus::Listening);
    assert_eq!(status(&st, &id), SpeechStatus::Listening);
}

#[test]
fn a_camera_that_does_not_stream_never_looks_armed() {
    let id = DeviceId::lan("cam-1");
    for (session, want) in [
        (StateKind::Opening, SpeechStatus::Starting),
        (StateKind::Reconnecting, SpeechStatus::Reconnecting),
        (StateKind::DeviceLost, SpeechStatus::Reconnecting),
        (StateKind::Paused, SpeechStatus::NotStreaming),
        (StateKind::Closed, SpeechStatus::NotStreaming),
        (StateKind::DeviceOffline, SpeechStatus::NotStreaming),
        (StateKind::AuthFailed, SpeechStatus::NotStreaming),
    ] {
        let mut st = opted_in(&id);
        live(&id, &mut st, session);
        // A late report must not win over the session.
        store(&mut st, id.clone(), SpeechStatus::Listening);
        assert_eq!(status(&st, &id), want, "{session:?}");
    }
    let mut st = opted_in(&id);
    store(&mut st, id.clone(), SpeechStatus::Listening);
    assert_eq!(st.speech_status(&id, None), SpeechStatus::NotStreaming);
}

#[test]
fn a_new_stream_does_not_start_with_the_old_report() {
    let id = DeviceId::lan("cam-1");
    let mut st = opted_in(&id);
    live(&id, &mut st, StateKind::Live);
    store(&mut st, id.clone(), SpeechStatus::Speech);
    live(&id, &mut st, StateKind::Reconnecting);
    live(&id, &mut st, StateKind::Live);
    assert_eq!(status(&st, &id), SpeechStatus::Starting);
}

#[test]
fn reports_are_dropped_without_preview_opt_in_or_camera() {
    let id = DeviceId::lan("cam-1");
    let mut st = opted_in(&id);
    st.preview = false;
    store(&mut st, id.clone(), SpeechStatus::Listening);
    assert!(st.analyzer_status.is_empty(), "preview is off");

    st.preview = true;
    store(&mut st, DeviceId::lan("gone"), SpeechStatus::Listening);
    assert!(st.analyzer_status.is_empty(), "unknown camera");

    set_speech(&mut st, &id, false);
    store(&mut st, id.clone(), SpeechStatus::Listening);
    assert!(st.analyzer_status.is_empty(), "speech alerts are off");
}

#[test]
fn switching_off_or_removing_the_camera_forgets_its_report() {
    let id = DeviceId::lan("cam-1");
    let mut st = opted_in(&id);
    live(&id, &mut st, StateKind::Live);
    store(&mut st, id.clone(), SpeechStatus::Listening);
    set_speech(&mut st, &id, false);
    assert_eq!(status(&st, &id), SpeechStatus::Off);
    assert!(st.analyzer_status.is_empty());

    set_speech(&mut st, &id, true);
    store(&mut st, id.clone(), SpeechStatus::Listening);
    update(&mut st, Msg::RemoveCamera(id));
    assert!(st.analyzer_status.is_empty());
    assert!(
        !st.settings.audio.camera(&DeviceId::lan("cam-1")).speech,
        "removing a camera also removes its opt-in"
    );
}

#[test]
fn a_normalised_cooldown_does_not_restart_the_analyzer() {
    let id = DeviceId::lan("cam-1");
    let mut st = opted_in(&id);
    let mut value = st.settings.audio.camera(&id);
    value.cooldown_s = 65;

    assert!(
        update(&mut st, Msg::SetCameraAudio(id, value)).is_empty(),
        "65 seconds normalises to the saved 60 seconds"
    );
}

#[cfg(feature = "preview")]
#[test]
fn the_snapshot_message_updates_one_camera_and_needs_preview() {
    use camdeck_media::audio::AnalyzerSnapshot;

    let id = DeviceId::lan("cam-1");
    let mut st = opted_in(&id);
    live(&id, &mut st, StateKind::Live);
    let msg = || Msg::AnalyzerSnapshot(id.clone(), AnalyzerSnapshot::default());

    st.preview = false;
    assert!(update(&mut st, msg()).is_empty());
    assert!(st.analyzer_status.is_empty());

    st.preview = true;
    assert!(update(&mut st, msg()).is_empty());
    assert_eq!(status(&st, &id), SpeechStatus::Listening);
}
