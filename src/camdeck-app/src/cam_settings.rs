//! Detection and night vision camera settings state.
//!
//! Mirrors [`crate::quick::QuickState`]: optimistic updates with sequence-number guards and
//! automatic rollback + error banner on failure. Pure: `composition/quick.rs` runs the async
//! calls and reports outcomes back.

use std::collections::HashMap;

use camdeck_core::caps::{
    CameraSettingKey, CameraSettingValue, NightVisionMode, SENSITIVITY_MAX, SENSITIVITY_MIN,
};
use camdeck_core::ids::DeviceId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CamSettingsMsg {
    /// The tile's settings menu opened: read every offered detection & night-vision value.
    Open(DeviceId),
    /// The value read from the device; `None` if the read failed.
    Read(DeviceId, CameraSettingKey, Option<CameraSettingValue>),
    /// The user changed a setting.
    Set(DeviceId, CameraSettingKey, CameraSettingValue),
    /// Result of change `u64`: the value now in effect, or `None` if it failed.
    Done(DeviceId, CameraSettingKey, u64, Option<CameraSettingValue>),
}

/// Side effects requested by [`CamSettingsState::update`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CamSettingsOut {
    /// Read every offered detection & night-vision setting of a device.
    Read(DeviceId),
    /// Apply a setting change; `u64` tags the reply.
    Set(DeviceId, CameraSettingKey, CameraSettingValue, u64),
    /// A change failed and was rolled back: show an error banner.
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Slot {
    value: Option<CameraSettingValue>,
    /// In-flight change sequence number and the confirmed value to roll back to.
    pending: Option<(u64, Option<CameraSettingValue>)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CamSettingsState {
    slots: HashMap<(DeviceId, CameraSettingKey), Slot>,
    seq: u64,
}

impl CamSettingsState {
    /// Current believed value of `key` for `id`.
    #[must_use]
    pub fn get(&self, id: &DeviceId, key: CameraSettingKey) -> Option<CameraSettingValue> {
        self.slots.get(&(id.clone(), key)).and_then(|s| s.value)
    }

    /// True if a change for `key` is currently in flight.
    #[must_use]
    pub fn busy(&self, id: &DeviceId, key: CameraSettingKey) -> bool {
        self.slots
            .get(&(id.clone(), key))
            .is_some_and(|s| s.pending.is_some())
    }

    #[must_use]
    pub fn sensitivity(&self, id: &DeviceId) -> Option<u8> {
        match self.get(id, CameraSettingKey::DetectionSensitivity) {
            Some(CameraSettingValue::Sensitivity(v)) => Some(v),
            _ => None,
        }
    }

    #[must_use]
    pub fn human_detection(&self, id: &DeviceId) -> Option<bool> {
        match self.get(id, CameraSettingKey::HumanDetection) {
            Some(CameraSettingValue::Switch(on)) => Some(on),
            _ => None,
        }
    }

    #[must_use]
    pub fn vehicle_detection(&self, id: &DeviceId) -> Option<bool> {
        match self.get(id, CameraSettingKey::VehicleDetection) {
            Some(CameraSettingValue::Switch(on)) => Some(on),
            _ => None,
        }
    }

    #[must_use]
    pub fn night_vision(&self, id: &DeviceId) -> Option<NightVisionMode> {
        match self.get(id, CameraSettingKey::NightVision) {
            Some(CameraSettingValue::NightVision(mode)) => Some(mode),
            _ => None,
        }
    }

    #[must_use]
    pub fn defence_mode(&self, id: &DeviceId) -> Option<camdeck_core::caps::DefenceMode> {
        match self.get(id, CameraSettingKey::DefenceMode) {
            Some(CameraSettingValue::DefenceMode(mode)) => Some(mode),
            _ => None,
        }
    }

    /// Drops everything known about a removed or edited camera.
    pub fn forget(&mut self, id: &DeviceId) {
        self.slots.retain(|(d, _), _| d != id);
    }

    pub fn update(&mut self, msg: CamSettingsMsg) -> Vec<CamSettingsOut> {
        match msg {
            CamSettingsMsg::Open(id) => vec![CamSettingsOut::Read(id)],
            CamSettingsMsg::Read(id, key, value) => {
                let slot = self.slots.entry((id, key)).or_default();
                if slot.pending.is_none() && value.is_some() {
                    slot.value = value;
                }
                Vec::new()
            }
            CamSettingsMsg::Set(id, key, value) => {
                let value = match value {
                    CameraSettingValue::Sensitivity(v) => {
                        CameraSettingValue::Sensitivity(v.clamp(SENSITIVITY_MIN, SENSITIVITY_MAX))
                    }
                    other => other,
                };
                self.seq += 1;
                let seq = self.seq;
                let slot = self.slots.entry((id.clone(), key)).or_default();
                let prev = slot.pending.map_or(slot.value, |(_, p)| p);
                slot.pending = Some((seq, prev));
                slot.value = Some(value);
                vec![CamSettingsOut::Set(id, key, value, seq)]
            }
            CamSettingsMsg::Done(id, key, seq, result) => {
                let Some(slot) = self.slots.get_mut(&(id, key)) else {
                    return Vec::new();
                };
                let Some((_, prev)) = slot.pending.take_if(|(s, _)| *s == seq) else {
                    return Vec::new();
                };
                match result {
                    Some(val) => {
                        slot.value = Some(val);
                        Vec::new()
                    }
                    None => {
                        slot.value = prev;
                        vec![CamSettingsOut::Failed]
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use CameraSettingKey::{DetectionSensitivity, HumanDetection, NightVision};
    use CameraSettingValue::{NightVision as NvVal, Sensitivity, Switch};

    fn a() -> DeviceId {
        DeviceId::lan("a")
    }

    #[test]
    fn open_reads_and_fills_values() {
        let mut s = CamSettingsState::default();
        assert_eq!(
            s.update(CamSettingsMsg::Open(a())),
            [CamSettingsOut::Read(a())]
        );
        assert_eq!(s.sensitivity(&a()), None);
        s.update(CamSettingsMsg::Read(
            a(),
            DetectionSensitivity,
            Some(Sensitivity(4)),
        ));
        assert_eq!(s.sensitivity(&a()), Some(4));
        // Failed read preserves previous value.
        s.update(CamSettingsMsg::Read(a(), DetectionSensitivity, None));
        assert_eq!(s.sensitivity(&a()), Some(4));
    }

    #[test]
    fn change_is_optimistic_and_rolls_back_on_error() {
        let mut s = CamSettingsState::default();
        s.update(CamSettingsMsg::Read(
            a(),
            NightVision,
            Some(NvVal(NightVisionMode::Smart)),
        ));
        let out = s.update(CamSettingsMsg::Set(
            a(),
            NightVision,
            NvVal(NightVisionMode::Color),
        ));
        assert_eq!(
            out,
            [CamSettingsOut::Set(
                a(),
                NightVision,
                NvVal(NightVisionMode::Color),
                1
            )]
        );
        assert_eq!(s.night_vision(&a()), Some(NightVisionMode::Color));
        assert!(s.busy(&a(), NightVision));
        // Stale read during in-flight change is ignored.
        s.update(CamSettingsMsg::Read(
            a(),
            NightVision,
            Some(NvVal(NightVisionMode::Ir)),
        ));
        assert_eq!(s.night_vision(&a()), Some(NightVisionMode::Color));
        // Failure rolls back and triggers Failed banner.
        assert_eq!(
            s.update(CamSettingsMsg::Done(a(), NightVision, 1, None)),
            [CamSettingsOut::Failed]
        );
        assert_eq!(s.night_vision(&a()), Some(NightVisionMode::Smart));
        assert!(!s.busy(&a(), NightVision));
    }

    #[test]
    fn stale_results_are_ignored_and_sensitivity_clamps() {
        let mut s = CamSettingsState::default();
        s.update(CamSettingsMsg::Read(
            a(),
            DetectionSensitivity,
            Some(Sensitivity(2)),
        ));
        let out = s.update(CamSettingsMsg::Set(
            a(),
            DetectionSensitivity,
            Sensitivity(99),
        ));
        assert_eq!(
            out,
            [CamSettingsOut::Set(
                a(),
                DetectionSensitivity,
                Sensitivity(6),
                1
            )]
        );
        s.update(CamSettingsMsg::Set(
            a(),
            DetectionSensitivity,
            Sensitivity(5),
        ));
        assert!(
            s.update(CamSettingsMsg::Done(a(), DetectionSensitivity, 1, None))
                .is_empty()
        );
        assert_eq!(s.sensitivity(&a()), Some(5));
        assert_eq!(
            s.update(CamSettingsMsg::Done(a(), DetectionSensitivity, 2, None)),
            [CamSettingsOut::Failed]
        );
        assert_eq!(s.sensitivity(&a()), Some(2));
    }

    #[test]
    fn human_detection_and_forget() {
        let mut s = CamSettingsState::default();
        s.update(CamSettingsMsg::Set(a(), HumanDetection, Switch(true)));
        s.update(CamSettingsMsg::Done(
            a(),
            HumanDetection,
            1,
            Some(Switch(true)),
        ));
        assert_eq!(s.human_detection(&a()), Some(true));
        s.forget(&a());
        assert_eq!(s.human_detection(&a()), None);
    }
}
