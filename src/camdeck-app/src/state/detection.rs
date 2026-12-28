//! Detection: detection settings and the detection area of each preset.

use camdeck_config::model::{DetectionConfig, PresetArea};
use camdeck_core::area::DetectionArea;
use camdeck_core::caps::{EventKind, QuickControl};
use camdeck_core::ids::{AlarmId, DeviceId, PresetId};

use crate::detection_area::AreaMsg;

use super::alarms::AlarmView;
use super::controls::area_effects;
use super::effect::Effect;
use super::msg::Msg;
use super::presets::clear_preset_name;
use super::{AppState, unrouted};

/// What local detection needs to know about where a camera looks (see
/// [`AppState::detect_view`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DetectView {
    /// The preset's detection area; `None` analyses the whole picture.
    pub area: Option<std::sync::Arc<DetectionArea>>,
    /// Counts the camera's moves; a change starts a settle time without detection.
    pub moves: u64,
    /// Peeper sent the camera to a preset and has not seen it arrive: detection waits, so the
    /// new preset's area is never applied to a picture that is still swinging.
    pub travelling: bool,
    /// The observer saw the camera resting on its active preset since the last move: the
    /// picture is still, so `area` applies at once, with no settle time.
    pub arrived: bool,
}

impl AppState {
    /// The local detection area saved for preset `preset` of camera `id`.
    pub fn preset_area(&self, id: &DeviceId, preset: &PresetId) -> Option<DetectionArea> {
        self.settings
            .preset_areas
            .get(id.as_str())?
            .get(preset.as_str())?
            .to_area()
    }

    /// Where camera `id` looks, for local detection: the area of its active preset (none when
    /// the preset has no area, the view is unknown after a manual move, or the camera tracks
    /// on its own) and how many times it was moved.
    pub fn detect_view(&self, id: &DeviceId) -> DetectView {
        let tracking = self.quick.get(id, QuickControl::Tracking) == Some(true);
        let area = if tracking {
            None
        } else {
            self.active_preset
                .get(id)
                .and_then(|p| self.preset_area(id, p))
                .map(std::sync::Arc::new)
        };
        DetectView {
            area,
            moves: self.ptz_moves.get(id).copied().unwrap_or(0),
            // A scanned camera's picture is its own sweep, and after the scan the motion
            // reference starts afresh once the grace time is over (ADR-0046 section 7).
            travelling: self.travelling(id)
                || self.scan.holds_detection(id, std::time::Instant::now()),
            arrived: self.arrivals.arrived(id),
        }
    }
}

/// Changes detection settings and syncs preset detection areas to the camera.
pub(super) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::SetDetectionConfig(cfg) => {
            let cameras = state.settings.detection.cameras.clone();
            let next = DetectionConfig { cameras, ..cfg };
            if state.settings.detection == next {
                return vec![];
            }
            state.settings.detection = next;
            vec![Effect::SaveConfig]
        }
        Msg::SetCameraDetection(id, cam) => {
            if state.settings.detection.camera(&id) == cam {
                return vec![];
            }
            state.settings.detection.set_camera(&id, cam);
            vec![Effect::SaveConfig]
        }
        Msg::SetCameraAudio(id, cam) => {
            if !state.preview {
                return vec![];
            }
            let before = state.settings.audio.camera(&id);
            state.settings.audio.set_camera(&id, cam);
            let after = state.settings.audio.camera(&id);
            if before == after {
                return vec![];
            }
            if !after.speech {
                state.analyzer_status.remove(&id);
            }
            #[cfg(feature = "preview")]
            {
                vec![Effect::SaveConfig, Effect::SyncAudioAnalyzer(id)]
            }
            #[cfg(not(feature = "preview"))]
            {
                vec![Effect::SaveConfig]
            }
        }
        Msg::SetCamerasDetection(list) => {
            let mut changed = false;
            for (id, cam) in list {
                if state.settings.detection.camera(&id) != cam {
                    state.settings.detection.set_camera(&id, cam);
                    changed = true;
                }
            }
            if changed {
                vec![Effect::SaveConfig]
            } else {
                vec![]
            }
        }
        Msg::SetPresetArea {
            device,
            preset,
            area,
        } => set_preset_area(state, &device, &preset, area),
        Msg::SetPresetAreaSync(device, on) => {
            if state.camera(&device).is_none() {
                return Vec::new();
            }
            let key = device.as_str().to_owned();
            let changed = if on {
                state.settings.preset_area_sync.insert(key)
            } else {
                state.settings.preset_area_sync.remove(&key)
            };
            if !changed {
                return Vec::new();
            }
            let mut fx = vec![Effect::SaveConfig];
            fx.extend(area_sync_schedule(state, &device));
            fx
        }
        Msg::AreaSyncDue { device, moves, at } => {
            if state.ptz_moves.get(&device).copied().unwrap_or(0) != moves {
                return Vec::new();
            }
            let Some(area) = area_sync_target(state, &device) else {
                return Vec::new();
            };
            match state.area_sync.due(&device, &area, at) {
                crate::area_sync::Due::Wait(d) => vec![Effect::AreaSyncAfter(device, moves, d)],
                crate::area_sync::Due::Push(seq) => vec![Effect::AreaSyncPush(device, area, seq)],
                crate::area_sync::Due::Skip => Vec::new(),
            }
        }
        Msg::AreaSynced(device, seq, result) => {
            let ours = state.area_sync.done(&device, seq, result.is_ok());
            if !ours || state.camera(&device).is_none() {
                return Vec::new();
            }
            match result {
                Ok(a) => {
                    let out = state.area.update(AreaMsg::Read(device, Ok(a)));
                    area_effects(state, out)
                }
                Err(camdeck_core::error::Error::NotSupported { .. }) => Vec::new(),
                Err(e) => {
                    let moves = state.ptz_moves.get(&device).copied().unwrap_or(0);
                    let retry = state.area_sync.retry(&device, moves);
                    let fx = retry.map(|d| Effect::AreaSyncAfter(device.clone(), moves, d));
                    let id = AlarmId::new(format!("preset-area-sync-fail-{}", device.as_str()));
                    state.notifications.alarms.retain(|a| a.id != id);
                    let cam_name = state.display_name(&device);
                    state.notifications.push(AlarmView {
                        id,
                        device_id: device,
                        camera_name: cam_name,
                        kind: EventKind::Other(crate::area_sync::EVENT_KIND.into()),
                        at: std::time::SystemTime::now(),
                        has_picture: false,
                        read: false,
                        detail: Some(crate::i18n::preset_area_sync_failed(&e)),
                    });
                    fx.into_iter().collect()
                }
            }
        }
        other => unrouted(other),
    }
}

/// Keeps (or with `None` drops) the local detection area of one preset. A grid with every
/// cell on masks nothing, so it is dropped too. Saves the config when something changed.
pub(super) fn set_preset_area(
    state: &mut AppState,
    device: &DeviceId,
    preset: &PresetId,
    area: Option<DetectionArea>,
) -> Vec<Effect> {
    let area = area.filter(|a| a.active_count() < usize::from(a.rows()) * usize::from(a.cols()));
    let changed = match area {
        Some(a) => {
            let entry = PresetArea::from_area(&a);
            let per_dev = state
                .settings
                .preset_areas
                .entry(device.as_str().to_owned())
                .or_default();
            per_dev.insert(preset.as_str().to_owned(), entry.clone()) != Some(entry)
        }
        None => clear_preset_name(&mut state.settings.preset_areas, device, preset),
    };
    if !changed {
        return Vec::new();
    }
    let mut fx = vec![Effect::SaveConfig];
    if state.active_preset.get(device) == Some(preset) {
        fx.extend(area_sync_schedule(state, device));
    }
    fx
}

/// The area to push to camera `id`: its active preset's saved area, when the camera follows
/// preset areas and does not track on its own.
fn area_sync_target(state: &AppState, id: &DeviceId) -> Option<DetectionArea> {
    if !state.settings.preset_area_sync.contains(id.as_str())
        || state.camera(id).is_none()
        || state.quick.get(id, QuickControl::Tracking) == Some(true)
    {
        return None;
    }
    state
        .active_preset
        .get(id)
        .and_then(|p| state.preset_area(id, p))
}

/// Schedules a preset-area push to camera `id` once it has settled on its preset.
pub(super) fn area_sync_schedule(state: &AppState, id: &DeviceId) -> Vec<Effect> {
    if area_sync_target(state, id).is_none() {
        return Vec::new();
    }
    let moves = state.ptz_moves.get(id).copied().unwrap_or(0);
    let delay = crate::area_sync::delay(state.arrivals.arrived(id), state.travelling(id));
    vec![Effect::AreaSyncAfter(id.clone(), moves, delay)]
}
