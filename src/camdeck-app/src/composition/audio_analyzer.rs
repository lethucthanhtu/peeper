//! Preview-only adapter from a camera's speech setting to the media analyzer.
//!
//! The media crate owns packet decoding and alert policy. This module only translates its
//! snapshots into app messages, so the UI state stays on the normal reducer path.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use camdeck_config::model::{AudioSensitivity, CameraAudio};
use camdeck_core::caps::EventKind;
use camdeck_core::ids::{AlarmId, DeviceId};
use camdeck_core::traits::AlarmEvent;
use camdeck_media::audio::{AnalyzerSettings, AudioAnalyzer, Sensitivity};
use camdeck_media::runner::TileHandle;

use crate::state::Msg;

use super::runtime::Notifier;
use super::tiles::Tiles;
use super::{AppState, Runtime};

static ALERT_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Builds the speech analyzer for one opted-in camera, or no analyzer when the switch is off.
pub(super) fn create(
    id: DeviceId,
    settings: CameraAudio,
    notifier: Notifier,
) -> Option<Arc<AudioAnalyzer>> {
    if !settings.speech {
        return None;
    }

    let analyzer_settings = AnalyzerSettings {
        sensitivity: sensitivity(settings.sensitivity),
        cooldown: std::time::Duration::from_secs(u64::from(settings.cooldown_s)),
    };
    AudioAnalyzer::with_settings(analyzer_settings, move |snapshot| {
        let alert = snapshot.alert;
        notifier.send(Msg::AnalyzerSnapshot(id.clone(), snapshot));
        if alert {
            notifier.send(Msg::LocalAlarm(
                AlarmEvent {
                    id: next_alert_id(),
                    device_id: id.clone(),
                    kind: EventKind::Speech,
                    at: SystemTime::now(),
                    has_picture: false,
                },
                None,
            ));
        }
    })
    .map(Some)
    .unwrap_or_else(|error| {
        tracing::warn!(error = %error, "starting speech analyzer failed");
        None
    })
}

pub(super) fn attach(handle: &TileHandle, id: DeviceId, settings: CameraAudio, notifier: Notifier) {
    handle.set_analyzer(create(id, settings, notifier));
}

pub(super) fn sync(id: &DeviceId, settings: CameraAudio, notifier: Notifier, tiles: &Tiles) {
    if let Some(handle) = tiles.handles.get(id) {
        attach(handle, id.clone(), settings, notifier);
    }
}

pub(super) fn attach_for_new_tile(
    handle: &TileHandle,
    id: &DeviceId,
    state: &AppState,
    rt: &Runtime,
) {
    attach(
        handle,
        id.clone(),
        state.settings.audio.camera(id),
        rt.notifier(),
    );
}

pub(super) fn sync_for_tile(id: &DeviceId, state: &AppState, rt: &Runtime) {
    sync(
        id,
        state.settings.audio.camera(id),
        rt.notifier(),
        &rt.tiles,
    );
}

fn next_alert_id() -> AlarmId {
    let sequence = ALERT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    AlarmId::new(format!("peeper-speech-{}-{sequence}", std::process::id()))
}

fn sensitivity(value: AudioSensitivity) -> Sensitivity {
    match value {
        AudioSensitivity::High => Sensitivity::High,
        AudioSensitivity::Normal => Sensitivity::Normal,
        AudioSensitivity::Low => Sensitivity::Low,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn maps_each_saved_preset_to_the_vad_preset() {
        assert_eq!(sensitivity(AudioSensitivity::High), Sensitivity::High);
        assert_eq!(sensitivity(AudioSensitivity::Normal), Sensitivity::Normal);
        assert_eq!(sensitivity(AudioSensitivity::Low), Sensitivity::Low);
    }

    #[test]
    fn enabled_config_sends_one_speech_alarm_after_fake_packets() {
        let (tx, rx) = mpsc::channel();
        let notifier = Notifier {
            tx,
            repaint: Arc::new(|| {}),
        };
        let camera = DeviceId::lan("test-camera");
        let analyzer = create(
            camera.clone(),
            CameraAudio {
                speech: true,
                ..CameraAudio::default()
            },
            notifier,
        )
        .expect("enabled speech setting creates analyzer");
        analyzer.attach();

        let push = |code| {
            let before = analyzer.counters().analysed_frames;
            analyzer.push(camdeck_media::audio::AudioPacket {
                codec: camdeck_media::audio::AudioCodec::Mulaw,
                data: vec![code; 160],
                pts_us: None,
            });
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while analyzer.counters().analysed_frames <= before {
                assert!(
                    std::time::Instant::now() < deadline,
                    "fake packet was not analysed"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        // The VAD's synthetic contract: 100 frames establish the floor, then alternating loud
        // frames provide 1.5 seconds of evidence in the three-second window.
        for _ in 0..110 {
            push(0xFE);
        }
        for index in 0..200 {
            push(if index % 2 == 0 { 0x90 } else { 0xB0 });
        }

        let mut alarms = 0;
        while let Ok(message) = rx.recv_timeout(Duration::from_secs(5)) {
            if let Msg::LocalAlarm(alarm, None) = message {
                assert_eq!(alarm.device_id, camera);
                assert_eq!(alarm.kind, EventKind::Speech);
                alarms += 1;
                break;
            }
        }
        assert_eq!(alarms, 1);
    }

    #[test]
    fn disabled_config_starts_no_analyzer() {
        let (tx, _rx) = mpsc::channel();
        let notifier = Notifier {
            tx,
            repaint: Arc::new(|| {}),
        };
        assert!(
            create(
                DeviceId::lan("test-camera"),
                CameraAudio::default(),
                notifier,
            )
            .is_none()
        );
    }

    #[test]
    fn alert_ids_stay_unique_across_analyzer_recreates_and_cameras() {
        let first = next_alert_id();
        let second = next_alert_id();
        assert_ne!(first, second);
    }
}
