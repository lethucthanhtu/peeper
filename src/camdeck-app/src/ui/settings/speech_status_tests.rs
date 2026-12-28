//! AccessKit tests of the speech status line in Settings > Notifications (ADR-0079).

use camdeck_config::model::CameraConfig;
use camdeck_core::caps::StreamId;
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
use camdeck_media::path::TileView;
use camdeck_media::session::StateKind;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::kittest_tests::{Hs, open};
use super::*;
use crate::state::SpeechStatus;

/// Settings with one live or stopped camera whose last analyzer report is "listening".
fn settings(session: StateKind, speech: bool, preview: bool) -> Harness<'static, Hs> {
    open(SettingsSection::Notifications, |st| {
        let id = DeviceId::lan("cam-1");
        let cam = CameraConfig::new(
            id.clone(),
            "Front",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        );
        st.cameras.push(cam.into());
        st.preview = preview;
        let mut audio = st.settings.audio.camera(&id);
        audio.speech = speech;
        st.settings.audio.set_camera(&id, audio);
        st.analyzer_status
            .insert(id.clone(), SpeechStatus::Listening);
        let view = TileView {
            state: session,
            path: None,
            decoder: None,
            hint: None,
            stream: StreamId::Main,
            retry: None,
        };
        st.tiles.insert(id, view);
    })
}

const LISTENING: &str =
    "Front, Speech alerts: Listening. The camera's sound is analysed for speech.";

#[test]
fn a_live_camera_says_it_is_listening() {
    let h = settings(StateKind::Live, true, true);
    h.get_by_role_and_label(Role::Label, LISTENING);
}

#[test]
fn a_camera_that_does_not_stream_says_why_it_is_not_analysed() {
    let h = settings(StateKind::Paused, true, true);
    h.get_by_role_and_label(
        Role::Label,
        "Front, Speech alerts: Not analysed. The camera is not streaming.",
    );
    assert!(h.query_by_label(LISTENING).is_none());
}

#[test]
fn no_status_shows_while_the_switch_or_preview_is_off() {
    for (speech, preview) in [(false, true), (true, false)] {
        let h = settings(StateKind::Live, speech, preview);
        assert!(h.query_by_label_contains("Front, Speech alerts:").is_none());
    }
}
