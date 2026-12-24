//! Quick controls and detection / night-vision settings of a tile. A LAN tile has none of
//! its own, so it borrows those of its cloud twin (matched by serial); a bridge tile uses
//! its own device. The UI only sees the offered controls and settings.

use std::sync::Arc;
use std::time::Duration;

use camdeck_core::caps::{CameraSettingKey, CameraSettingValue, QuickControl};
use camdeck_core::ids::DeviceId;
use camdeck_core::traits::Device;

use super::ptz_routing::serials_match;
use super::runtime::{Notifier, Runtime};
use super::tiles::Tiles;
use crate::cam_settings::CamSettingsMsg;
use crate::ports::tile_offers::OfferedSettings;
use crate::ports::tile_source::TileSource;
use crate::quick::QuickMsg;
use crate::state::Msg;

/// The quick controls `dev` offers, in display order.
pub(super) fn offered(dev: &dyn Device) -> Vec<QuickControl> {
    if dev.quick_controls().is_none() {
        return Vec::new();
    }
    let caps = dev.capabilities().controls;
    QuickControl::ALL
        .into_iter()
        .filter(|c| c.supported_by(&caps))
        .collect()
}

/// The detection & night-vision settings `dev` offers.
pub(super) fn offered_settings(dev: &dyn Device) -> OfferedSettings {
    if dev.camera_settings().is_none() {
        return OfferedSettings::default();
    }
    let caps = dev.capabilities().controls;
    OfferedSettings {
        sensitivity: caps.detection_sensitivity,
        human: caps.human_detection,
        vehicle: caps.vehicle_detection,
        night_vision: if caps.night_vision {
            caps.night_vision_modes
        } else {
            Vec::new()
        },
        defence_mode: caps.defence_mode,
    }
}

fn offers_any(dev: &dyn Device) -> bool {
    !offered(dev).is_empty() || !offered_settings(dev).is_empty()
}

/// `own` if it offers any control or setting, else the cloud device with the same `serial`.
fn pick(
    own: Option<Arc<dyn Device>>,
    serial: Option<&str>,
    cloud: &[(String, Arc<dyn Device>)],
) -> Option<Arc<dyn Device>> {
    if let Some(d) = own.filter(|d| offers_any(d.as_ref())) {
        return Some(d);
    }
    let serial = serial?;
    cloud
        .iter()
        .map(|(_, d)| d)
        .find(|d| {
            d.info()
                .serial
                .as_deref()
                .is_some_and(|s| serials_match(s, serial))
                && offers_any(d.as_ref())
        })
        .cloned()
}

impl Tiles {
    /// The device that carries tile `id`'s quick controls and camera settings, if any.
    pub(super) fn controls_device(&self, id: &DeviceId) -> Option<Arc<dyn Device>> {
        let own = self.devices.get(id).and_then(|d| d.cached());
        pick(own, self.serial(id).as_deref(), &self.cloud.all())
    }
}

/// Reads `only` (or every offered control) of tile `id` and reports each value.
pub(super) fn read(rt: &Runtime, id: DeviceId, only: Option<QuickControl>, n: Notifier) {
    let Some(dev) = rt.tiles.controls_device(&id) else {
        return;
    };
    let wanted: Vec<_> = offered(dev.as_ref())
        .into_iter()
        .filter(|c| only.is_none_or(|o| o == *c))
        .collect();
    if wanted.is_empty() {
        return;
    }
    rt.handle.spawn(async move {
        let Some(controls) = dev.quick_controls() else {
            return;
        };
        for c in wanted {
            let value = match controls.get(c).await {
                Ok(v) => Some(v),
                Err(e) => {
                    tracing::warn!(control = ?c, error = %e, "reading a quick control failed");
                    None
                }
            };
            n.send(Msg::Quick(QuickMsg::Read(id.clone(), c, value)));
        }
    });
}

/// Sets control `c` of tile `id` and reports change `seq`'s outcome.
pub(super) fn set(rt: &Runtime, id: DeviceId, c: QuickControl, on: bool, seq: u64, n: Notifier) {
    let Some(dev) = rt.tiles.controls_device(&id) else {
        n.send(Msg::Quick(QuickMsg::Done(id, c, seq, None)));
        return;
    };
    rt.handle.spawn(async move {
        let result = match dev.quick_controls() {
            Some(controls) => controls.set(c, on).await,
            None => Err(camdeck_core::error::Error::NotSupported {
                capability: camdeck_core::caps::CapabilityKind::Other,
            }),
        };
        let value = result
            .inspect_err(
                |e| tracing::warn!(control = ?c, error = %e, "setting a quick control failed"),
            )
            .ok();
        n.send(Msg::Quick(QuickMsg::Done(id, c, seq, value)));
    });
}

/// Waits `delay` and notifies the reducer so the siren indicator clears when the camera
/// auto-stops.
pub(super) fn watch_siren(rt: &Runtime, id: DeviceId, seq: u64, delay: Duration, n: Notifier) {
    rt.handle.spawn(async move {
        tokio::time::sleep(delay).await;
        n.send(Msg::Quick(QuickMsg::SirenElapsed(id, seq)));
    });
}

/// Reads every offered detection & night-vision setting of tile `id`.
pub(super) fn read_settings(rt: &Runtime, id: DeviceId, n: Notifier) {
    let Some(dev) = rt.tiles.controls_device(&id) else {
        return;
    };
    let caps = dev.capabilities().controls;
    let wanted: Vec<_> = CameraSettingKey::ALL
        .into_iter()
        .filter(|k| k.supported_by(&caps))
        .collect();
    if wanted.is_empty() {
        return;
    }
    rt.handle.spawn(async move {
        let Some(settings) = dev.camera_settings() else {
            return;
        };
        for key in wanted {
            let value = match settings.get(key).await {
                Ok(v) => Some(v),
                Err(e) => {
                    tracing::warn!(setting = ?key, error = %e, "reading camera setting failed");
                    None
                }
            };
            n.send(Msg::CamSettings(CamSettingsMsg::Read(
                id.clone(),
                key,
                value,
            )));
        }
    });
}

/// Sets a detection or night-vision setting of tile `id` and reports change `seq`'s outcome.
pub(super) fn set_setting(
    rt: &Runtime,
    id: DeviceId,
    key: CameraSettingKey,
    value: CameraSettingValue,
    seq: u64,
    n: Notifier,
) {
    let Some(dev) = rt.tiles.controls_device(&id) else {
        n.send(Msg::CamSettings(CamSettingsMsg::Done(id, key, seq, None)));
        return;
    };
    rt.handle.spawn(async move {
        let result = match dev.camera_settings() {
            Some(settings) => settings.set(key, value).await,
            None => Err(camdeck_core::error::Error::NotSupported {
                capability: camdeck_core::caps::CapabilityKind::Other,
            }),
        };
        let out = result
            .inspect_err(
                |e| tracing::warn!(setting = ?key, error = %e, "setting camera setting failed"),
            )
            .ok();
        n.send(Msg::CamSettings(CamSettingsMsg::Done(id, key, seq, out)));
    });
}

#[cfg(test)]
mod tests {
    use camdeck_core::caps::{Capabilities, ControlCaps, DeviceInfo, NightVisionMode};
    use camdeck_core::error::Error;
    use camdeck_core::traits::{BoxFuture, CameraSettings, QuickControls};

    use super::*;

    struct Fake {
        id: DeviceId,
        serial: Option<&'static str>,
        controls: ControlCaps,
    }

    fn fake(id: &str, serial: Option<&'static str>, privacy: bool) -> Arc<dyn Device> {
        Arc::new(Fake {
            id: DeviceId::new(id),
            serial,
            controls: ControlCaps {
                privacy,
                siren: privacy,
                ..ControlCaps::default()
            },
        })
    }

    impl Device for Fake {
        fn id(&self) -> &DeviceId {
            &self.id
        }
        fn info(&self) -> DeviceInfo {
            DeviceInfo {
                serial: self.serial.map(Into::into),
                online: true,
                ..DeviceInfo::default()
            }
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities {
                controls: self.controls.clone(),
                ..Capabilities::default()
            }
        }
        fn probe(&self) -> BoxFuture<'_, Result<Capabilities, Error>> {
            Box::pin(async move { Ok(self.capabilities()) })
        }
        fn quick_controls(&self) -> Option<&dyn QuickControls> {
            Some(self)
        }
        fn camera_settings(&self) -> Option<&dyn CameraSettings> {
            Some(self)
        }
    }

    impl QuickControls for Fake {
        fn get(&self, _c: QuickControl) -> BoxFuture<'_, Result<bool, Error>> {
            Box::pin(async { Ok(false) })
        }
        fn set(&self, _c: QuickControl, on: bool) -> BoxFuture<'_, Result<bool, Error>> {
            Box::pin(async move { Ok(on) })
        }
    }

    impl CameraSettings for Fake {
        fn get(&self, _key: CameraSettingKey) -> BoxFuture<'_, Result<CameraSettingValue, Error>> {
            Box::pin(async { Ok(CameraSettingValue::Sensitivity(3)) })
        }
        fn set(
            &self,
            _key: CameraSettingKey,
            value: CameraSettingValue,
        ) -> BoxFuture<'_, Result<CameraSettingValue, Error>> {
            Box::pin(async move { Ok(value) })
        }
    }

    #[test]
    fn only_flagged_controls_are_offered_in_display_order() {
        assert_eq!(
            offered(fake("bridge:x:a", None, true).as_ref()),
            [QuickControl::Privacy, QuickControl::Siren]
        );
        assert!(offered(fake("bridge:x:a", None, false).as_ref()).is_empty());
    }

    #[test]
    fn a_lan_tile_borrows_the_controls_of_its_cloud_twin() {
        let lan = fake("lan:a", Some("FAKE0001"), false);
        let cloud = vec![
            (
                "x".to_string(),
                fake("bridge:x:other", Some("FAKE0009"), true),
            ),
            (
                "x".to_string(),
                fake("bridge:x:bare", Some("FAKE0001"), false),
            ),
            (
                "x".to_string(),
                fake("bridge:x:twin", Some("fake0001"), true),
            ),
        ];
        let got = pick(Some(lan.clone()), Some("FAKE0001"), &cloud).unwrap();
        assert_eq!(got.id().as_str(), "bridge:x:twin");
        assert!(pick(Some(lan.clone()), None, &cloud).is_none());
        assert!(pick(Some(lan), Some("FAKE0005"), &cloud).is_none());
    }

    #[test]
    fn a_device_with_its_own_controls_keeps_them() {
        let own = fake("bridge:x:own", Some("FAKE0001"), true);
        let cloud = vec![(
            "x".to_string(),
            fake("bridge:x:twin", Some("FAKE0001"), true),
        )];
        let got = pick(Some(own), Some("FAKE0001"), &cloud).unwrap();
        assert_eq!(got.id().as_str(), "bridge:x:own");
    }

    #[test]
    fn offered_settings_respects_capability_flags_and_lan_borrows_settings_twin() {
        let twin: Arc<dyn Device> = Arc::new(Fake {
            id: DeviceId::new("bridge:x:det"),
            serial: Some("FAKE0002"),
            controls: ControlCaps {
                detection_sensitivity: true,
                human_detection: true,
                vehicle_detection: false,
                night_vision: true,
                night_vision_modes: vec![NightVisionMode::Smart, NightVisionMode::Ir],
                ..ControlCaps::default()
            },
        });
        let s = offered_settings(twin.as_ref());
        assert!(s.sensitivity);
        assert!(s.human);
        assert!(!s.vehicle);
        assert_eq!(
            s.night_vision,
            vec![NightVisionMode::Smart, NightVisionMode::Ir]
        );

        let lan = fake("lan:b", Some("FAKE0002"), false);
        let cloud = vec![("x".to_string(), twin)];
        let got = pick(Some(lan), Some("FAKE0002"), &cloud).unwrap();
        assert_eq!(got.id().as_str(), "bridge:x:det");
    }
}
