//! Reducer tests, one file per feature. Shared builders live here.

use super::playback::unix_now;
use super::*;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use camdeck_config::areas::{Area, MapPoint, MapRect};
use camdeck_config::model::{
    AccentPref, BridgeConfig, CameraConfig, CameraDetection, CameraPresetSchedule, Config,
    DetectionConfig, Layout, ListMode, PopupRect, PresetViewMode, SharperZoom,
};
use camdeck_config::paths::DataDir;
use camdeck_core::area::DetectionArea;
use camdeck_core::caps::{DecodeMode, EventKind, LiveQuality, QuickControl, StreamId};
use camdeck_core::ids::{AlarmId, DeviceId, PresetId, PresetKey, ProviderId};
use camdeck_core::secret::SecretString;
use camdeck_core::traits::{AlarmEvent, Preset, PtzVelocity};
use camdeck_media::path::{GpuAdapter, TileView};
use camdeck_media::recorder::RecordError;
use camdeck_media::session::StateKind;

use crate::cam_settings::CamSettingsMsg;
use crate::clip::ClipMsg;
use crate::detection_area::AreaMsg;

use crate::quick::QuickMsg;
use crate::sync_flow::{Account, KeyAction, KeyDone, KeyOutcome, Preview, SyncError, SyncReport};
use crate::update::{CheckOutcome, Release, UpdateError};
use camdeck_config::model::DndSchedule;
use std::path::Path;

mod alarm_thumbs;
mod alarms;
mod app_update;
mod area_sync;
mod areas;
mod audio;
mod cameras;
mod controls;
mod day_events;
mod detect;
mod live;
mod map;
mod playback;
mod prefs;
mod presets;
mod preview;
mod reload;
mod schedule;
mod sync;
mod sync_mode;
mod wake;

pub(super) fn state_with(id: &DeviceId) -> AppState {
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let mut cfg = Config::default();
    cfg.camera.push(CameraConfig::new(
        id.clone(),
        "Front",
        ProviderId::lan(),
        PresetKey::new("generic"),
        "192.0.2.10",
    ));
    AppState::new(&dir, &cfg, Layout::default())
}

pub(super) fn plain_state() -> AppState {
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    AppState::new(&dir, &Config::default(), Layout::default())
}

pub(super) fn schedule_at_07(id: &DeviceId, st: &mut AppState) {
    use camdeck_config::model::{CameraPresetSchedule, PresetScheduleEntry, ScheduleTime, Weekday};
    st.settings.preset_schedules.insert(
        id.as_str().to_owned(),
        CameraPresetSchedule {
            enabled: true,
            entries: vec![PresetScheduleEntry {
                time: ScheduleTime::new(7, 0).unwrap(),
                days: Weekday::ALL.to_vec(),
                preset: 1,
                enabled: true,
            }],
        },
    );
}

pub(super) fn scheduled_gotos(fx: &[Effect]) -> usize {
    fx.iter()
        .filter(|e| matches!(e, Effect::ScheduledGotoPreset { .. }))
        .count()
}

pub(super) fn failed(id: &DeviceId, preset: u16, hour: u8, at: u64) -> Msg {
    Msg::PresetScheduleFailed {
        device: id.clone(),
        preset,
        scheduled: camdeck_config::model::ScheduleTime::new(hour, 0).unwrap(),
        error: camdeck_core::error::Error::Offline { device: None },
        at: std::time::UNIX_EPOCH + std::time::Duration::from_secs(at),
    }
}

pub(super) fn loaded(request_id: u64, segs: Vec<(i64, i64)>) -> Msg {
    Msg::PlaybackSegmentsLoaded {
        request_id,
        result: Ok(segs),
    }
}

pub(super) fn live(id: &DeviceId, st: &mut AppState, state: StateKind) {
    let view = TileView {
        state,
        path: None,
        decoder: None,
        hint: None,
        stream: StreamId::Main,
        retry: None,
    };
    update(st, Msg::TileUpdate(id.clone(), view));
}

pub(super) fn thumb_px() -> ThumbPixels {
    ThumbPixels {
        size: [1, 1],
        rgba: std::sync::Arc::from(vec![1u8, 2, 3, 255]),
    }
}

pub(super) fn area_cam(id: &DeviceId, name: &str) -> CameraConfig {
    let provider = if id.is_bridge() {
        ProviderId::new("ezviz")
    } else {
        ProviderId::lan()
    };
    CameraConfig::new(
        id.clone(),
        name,
        provider,
        PresetKey::new("generic"),
        "192.0.2.10",
    )
}

pub(super) fn left_half() -> DetectionArea {
    use camdeck_core::area::DetectionZone;
    DetectionArea::from_cells(DetectionZone::Motion, 1, 2, "10").unwrap()
}

pub(super) fn set_area(st: &mut AppState, id: &DeviceId, preset: &PresetId) -> Vec<Effect> {
    update(
        st,
        Msg::SetPresetArea {
            device: id.clone(),
            preset: preset.clone(),
            area: Some(left_half()),
        },
    )
}

/// Gives preset `p` stored coordinates, so the observer can confirm an arrival there.
pub(super) fn give_position(st: &mut AppState, id: &DeviceId, p: &PresetId) {
    st.presets.insert(
        id.clone(),
        vec![Preset {
            id: p.clone(),
            name: p.as_str().to_owned(),
            position: Some(camdeck_core::traits::PtzPosition {
                pan: 0.1,
                tilt: 0.0,
                zoom: None,
            }),
        }],
    );
}

/// A camera with preset 1's area saved and preset-area sync on.
pub(super) fn syncing(id: &DeviceId) -> (AppState, PresetId) {
    let mut st = state_with(id);
    let p1 = PresetId::new("1");
    set_area(&mut st, id, &p1);
    let fx = update(&mut st, Msg::SetPresetAreaSync(id.clone(), true));
    assert!(
        matches!(fx.as_slice(), [Effect::SaveConfig]),
        "no active preset yet: only the flag is saved"
    );
    (st, p1)
}

/// Drops the preset-thumbnail effects so the area-sync tests assert only on their own effects.
pub(super) fn no_thumbs(fx: Vec<Effect>) -> Vec<Effect> {
    fx.into_iter()
        .filter(|e| {
            !matches!(
                e,
                Effect::CapturePresetThumb { .. }
                    | Effect::CapturePresetThumbAfter { .. }
                    | Effect::DeletePresetThumb { .. }
            )
        })
        .collect()
}
