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
    use std::path::Path;
    use std::sync::mpsc;
    use std::time::Duration;

    use crate::composition::{Effect, Runtime, spawn_tile};
    use crate::state::AppState;
    use camdeck_config::model::{CameraConfig, Config};
    use camdeck_config::paths::DataDir;
    use camdeck_config::store::ConfigStore;
    use camdeck_core::caps::DecodeMode;
    use camdeck_core::secret::{InMemorySecretStore, SecretStore};
    use camdeck_lan::provider::LanProvider;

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

        let alarm = loop {
            let message = rx
                .recv_timeout(Duration::from_secs(5))
                .expect("one speech alarm arrives");
            if let Msg::LocalAlarm(alarm, None) = message {
                break alarm;
            }
        };
        assert_eq!(alarm.device_id, camera);
        assert_eq!(alarm.kind, EventKind::Speech);
        // Every packet is already analysed, so a second alarm would arrive right away.
        while let Ok(message) = rx.recv_timeout(Duration::from_secs(1)) {
            assert!(
                !matches!(message, Msg::LocalAlarm(..)),
                "no second alarm arrives inside the cooldown"
            );
        }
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

    #[test]
    fn spawn_tile_attaches_and_sync_effect_replaces_and_removes_analyzer() {
        let home = tempfile::tempdir().unwrap();
        let data_dir = DataDir::resolve(
            Some(home.path().join("data").into()),
            Path::new("E:/unused"),
        );
        let id = DeviceId::lan("audio-wiring");
        // Closed loopback ports: the tile starts, but nothing leaves this PC.
        let mut camera = CameraConfig::new(
            id.clone(),
            "Audio wiring",
            camdeck_core::ids::ProviderId::lan(),
            camdeck_core::ids::PresetKey::new("generic"),
            "127.0.0.1",
        );
        camera.rtsp_port = 1;
        camera.onvif_port = 1;
        let mut config = Config {
            camera: vec![camera],
            ..Config::default()
        };
        config.audio.set_camera(
            &id,
            CameraAudio {
                speech: true,
                sensitivity: AudioSensitivity::Normal,
                cooldown_s: 60,
            },
        );
        let mut state = AppState::new(&data_dir, &config, Default::default());
        state.settings.decode = DecodeMode::Cpu;

        let tokio = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
        let lan = Arc::new(LanProvider::new(store.clone(), None));
        let mut rt = Runtime::new(
            tokio.handle().clone(),
            Arc::new(ConfigStore::new(data_dir)),
            store,
            lan,
            home.path().join("bridges"),
        );
        rt.env_cpu = true;
        rt.sync_lan(&state);

        assert!(spawn_tile(&state, &mut rt, id.clone()), "tile starts");
        let handle = rt
            .tiles
            .handles
            .get(&id)
            .cloned()
            .expect("tile handle exists");
        let first = wait_for_analyzer(&handle);
        assert!(
            first.is_some(),
            "spawn_tile attached the configured analyzer"
        );

        state.settings.audio.set_camera(
            &id,
            CameraAudio {
                speech: true,
                sensitivity: AudioSensitivity::Low,
                cooldown_s: 120,
            },
        );
        super::super::apply(Effect::SyncAudioAnalyzer(id.clone()), &state, &mut rt);
        camdeck_core::test_support::wait_until(
            "analyzer replaced",
            Duration::from_secs(5),
            Duration::from_millis(5),
            || {
                handle
                    .analyzer()
                    .is_some_and(|candidate| !Arc::ptr_eq(first.as_ref().unwrap(), &candidate))
            },
        );
        let second = handle.analyzer();
        assert!(
            !Arc::ptr_eq(first.as_ref().unwrap(), second.as_ref().unwrap()),
            "settings changes replace the analyzer"
        );

        state.settings.audio.set_camera(&id, CameraAudio::default());
        super::super::apply(Effect::SyncAudioAnalyzer(id.clone()), &state, &mut rt);
        camdeck_core::test_support::wait_until(
            "analyzer removed",
            Duration::from_secs(5),
            Duration::from_millis(5),
            || handle.analyzer().is_none(),
        );
        assert!(handle.analyzer().is_none(), "speech off removes analyzer");

        rt.tiles.stop(&id);
        rt.shutdown();
    }

    fn wait_for_analyzer(handle: &TileHandle) -> Option<Arc<AudioAnalyzer>> {
        camdeck_core::test_support::wait_until(
            "analyzer installed",
            Duration::from_secs(5),
            Duration::from_millis(5),
            || handle.analyzer().is_some(),
        );
        handle.analyzer()
    }
}
