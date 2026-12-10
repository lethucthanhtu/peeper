//! Preset schedules: timed moves to a preset.

use std::collections::BTreeMap;
use std::time::Instant;

use camdeck_config::model::CameraPresetSchedule;
use camdeck_core::caps::EventKind;
use camdeck_core::ids::{AlarmId, DeviceId, PresetId};

use super::alarms::AlarmView;
use super::detection::area_sync_schedule;
use super::effect::Effect;
use super::msg::Msg;
use super::presets::PRESET_THUMB_GOTO_SETTLE;
use super::shell::{Dialog, open};
use super::{AppState, unrouted};

impl AppState {
    /// The schedule of one physical camera group. The canonical device's saved schedule comes
    /// first, and rows saved on linked twins that it does not already hold are appended, so two
    /// twins with different schedules lose nothing: the dialog shows every row and the next save
    /// stores them all on the canonical device. When the twins' master switches agree it is kept
    /// as is; when they differ the merged master is on and rows from a switched-off schedule are
    /// switched off one by one, so nothing that would run is lost and nothing that was off starts.
    pub fn group_preset_schedule(
        &self,
        canonical: &DeviceId,
        members: &[DeviceId],
    ) -> CameraPresetSchedule {
        let saved: Vec<&CameraPresetSchedule> = std::iter::once(canonical)
            .chain(members.iter().filter(|m| *m != canonical))
            .filter_map(|m| self.settings.preset_schedules.get(m.as_str()))
            .collect();
        let Some(first) = saved.first() else {
            return CameraPresetSchedule::default();
        };
        if saved.iter().all(|s| s.enabled == first.enabled) {
            let mut out = (*first).clone();
            for s in &saved[1..] {
                for e in &s.entries {
                    if !out.entries.contains(e) {
                        out.entries.push(e.clone());
                    }
                }
            }
            return out;
        }
        let mut out = CameraPresetSchedule {
            enabled: true,
            entries: Vec::new(),
        };
        for s in &saved {
            for e in &s.entries {
                let mut e = e.clone();
                e.enabled &= s.enabled;
                if !out.entries.contains(&e) {
                    out.entries.push(e);
                }
            }
        }
        out
    }

    /// The preset schedule of the physical camera `id` belongs to (merged across linked twins),
    /// or an empty enabled schedule when none is saved.
    pub fn preset_schedule_for(&self, id: &DeviceId) -> CameraPresetSchedule {
        let (canonical, members) = self.schedule_group(id);
        self.group_preset_schedule(&canonical, &members)
    }

    /// Effective preset schedules deduplicated to at most one entry per physical camera group,
    /// keyed by the group's [`Self::schedule_canonical`] device, so the background ticker never
    /// fires two schedules for the same physical device. A schedule saved on a linked twin (e.g.
    /// a cloud twin saved before the LAN camera appeared) runs on the canonical device.
    pub fn effective_preset_schedules(&self) -> BTreeMap<String, CameraPresetSchedule> {
        let mut out = BTreeMap::new();
        for group in self.physical_camera_groups() {
            if !group
                .iter()
                .any(|m| self.settings.preset_schedules.contains_key(m.as_str()))
            {
                continue;
            }
            let Some(canonical) = self.schedule_canonical(&group) else {
                continue;
            };
            let sched = self.group_preset_schedule(&canonical, &group);
            out.insert(canonical.as_str().to_owned(), sched);
        }
        out
    }

    /// Whether any camera has a schedule that can move it (master switch on and a row on).
    /// The background ticker stays idle while this is false.
    pub fn has_enabled_preset_schedule(&self) -> bool {
        self.settings
            .preset_schedules
            .values()
            .any(|s| s.enabled && s.entries.iter().any(|e| e.enabled))
    }
}

/// Saves preset schedules and runs them.
pub(super) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::OpenPresetSchedule(id) => {
            if state.camera(&id).is_some() {
                open(state, Dialog::PresetSchedule(id))
            } else {
                Vec::new()
            }
        }
        Msg::SavePresetSchedule {
            device,
            mut schedule,
        } => {
            if state.camera(&device).is_none() {
                state.dialogs.open = None;
                return Vec::new();
            }
            // Invalid data (preset 0 or above 255, an entry with no day) never reaches the config
            // and the dialog stays open so the user can fix it.
            if !crate::preset_schedule::normalize_schedule(&mut schedule) {
                return Vec::new();
            }
            state.dialogs.open = None;
            let was_active = state.has_enabled_preset_schedule();
            // The schedule always belongs to the group's canonical device, whichever twin the
            // dialog submitted (a dirty editor keeps its former id while canonical selection
            // moves). Every other twin's copy is removed so one physical camera never ends up
            // with two competing schedules.
            let (owner, members) = state.schedule_group(&device);
            for twin in members.iter().filter(|m| **m != owner) {
                state.settings.preset_schedules.remove(twin.as_str());
                state.preset_scheduler.forget(twin);
            }
            // An empty list in the default state (enabled) carries nothing: drop it. A switched-off
            // master flag is a choice the user made and is kept even with no rows.
            if schedule.entries.is_empty() && schedule.enabled {
                state.settings.preset_schedules.remove(owner.as_str());
            } else {
                state
                    .settings
                    .preset_schedules
                    .insert(owner.as_str().to_owned(), schedule);
            }
            // The ticker is idle while no schedule is enabled; it resumes at the next tick, which
            // only anchors (no move for time that passed before the schedule existed).
            if !was_active && state.has_enabled_preset_schedule() {
                state.preset_scheduler.reanchor();
            }
            vec![Effect::SaveConfig]
        }
        Msg::PresetScheduleTick(now) => {
            let effective = state.effective_preset_schedules();
            let out = state.preset_scheduler.tick(now, &effective);
            for skip in &out.skipped {
                // Never log device ids: bridge device ids carry camera serials.
                tracing::info!(
                    preset = skip.preset,
                    scheduled = %skip.time,
                    late_secs = skip.late_secs,
                    reason = ?skip.reason,
                    "scheduled PTZ preset skipped"
                );
            }
            let mut fx = Vec::new();
            for due in out.due {
                if state.camera(&due.device).is_none() || state.scan.is_scanning(&due.device) {
                    continue;
                }
                let moves = state.ptz_moves.get(&due.device).copied().unwrap_or(0);
                state.pending_scheduled.insert(due.device.clone(), moves);
                // The scheduled travel is Peeper's own move: it must not read as a vendor-app one.
                // The scheduler's manual hold is `note_manual`, so this does not pause it.
                state
                    .ptz_activity
                    .insert(due.device.clone(), Instant::now());
                state.depart(&due.device, &PresetId::new(due.preset.to_string()));
                fx.push(Effect::ScheduledGotoPreset {
                    device: due.device,
                    preset_number: due.preset,
                    scheduled: due.time,
                });
            }
            fx
        }
        Msg::ScheduledPresetReached(device, preset) => {
            // A manual move after the goto was sent wins: the camera may no longer be there.
            let sent_at = state.pending_scheduled.remove(&device);
            let moves = state.ptz_moves.get(&device).copied().unwrap_or(0);
            if sent_at == Some(moves) {
                state.note_move(&device, Some(preset.clone()));
                // The camera accepted the goto and starts to turn: wait to see it arrive.
                state.depart(&device, &preset);
                let new_moves = state.ptz_moves.get(&device).copied().unwrap_or(0);
                let mut fx = area_sync_schedule(state, &device);
                fx.push(Effect::CapturePresetThumbAfter {
                    device,
                    preset,
                    moves: new_moves,
                    delay: PRESET_THUMB_GOTO_SETTLE,
                });
                return fx;
            }
            Vec::new()
        }
        Msg::PresetScheduleFailed {
            device,
            preset,
            scheduled,
            error,
            at,
        } => {
            state.pending_scheduled.remove(&device);
            state.arrivals.forget(&device);
            // One notification per (camera, schedule entry): a failing entry would otherwise add
            // a new row every day. A repeat replaces the older row, refreshed and unread.
            let id = AlarmId::new(format!(
                "preset-schedule-fail-{}-{scheduled}-{preset}",
                device.as_str()
            ));
            state.notifications.alarms.retain(|a| a.id != id);
            let cam_name = state.display_name(&device);
            let detail = crate::i18n::preset_schedule_failed(preset, scheduled, &error);
            state.notifications.push(AlarmView {
                id,
                device_id: device,
                camera_name: cam_name,
                kind: EventKind::Other(crate::preset_schedule::EVENT_KIND.into()),
                at,
                has_picture: false,
                read: false,
                detail: Some(detail),
            });
            Vec::new()
        }
        other => unrouted(other),
    }
}
