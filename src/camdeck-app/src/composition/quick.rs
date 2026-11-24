//! Quick controls of a tile. A LAN tile has none of its own, so it borrows those of its
//! cloud twin (the same camera listed by a bridge, matched by serial); a bridge tile uses
//! its own device. The UI only sees the list of offered controls.

use std::sync::Arc;

use camdeck_core::caps::QuickControl;
use camdeck_core::ids::DeviceId;
use camdeck_core::traits::Device;

use super::ptz_routing::serials_match;
use super::runtime::{Notifier, Runtime};
use super::tiles::Tiles;
use crate::quick::QuickMsg;
use crate::state::Msg;
use crate::ui::TileSource;

/// The controls `dev` offers, in display order.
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

/// `own` if it offers a control, else the cloud device with the same `serial` that does.
fn pick(
    own: Option<Arc<dyn Device>>,
    serial: Option<&str>,
    cloud: &[(String, Arc<dyn Device>)],
) -> Option<Arc<dyn Device>> {
    if let Some(d) = own.filter(|d| !offered(d.as_ref()).is_empty()) {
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
                && !offered(d.as_ref()).is_empty()
        })
        .cloned()
}

impl Tiles {
    /// The device that carries tile `id`'s quick controls, if any.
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

#[cfg(test)]
mod tests {
    use camdeck_core::caps::{Capabilities, ControlCaps, DeviceInfo};
    use camdeck_core::error::Error;
    use camdeck_core::traits::{BoxFuture, QuickControls};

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
    }

    impl QuickControls for Fake {
        fn get(&self, _c: QuickControl) -> BoxFuture<'_, Result<bool, Error>> {
            Box::pin(async { Ok(false) })
        }
        fn set(&self, _c: QuickControl, on: bool) -> BoxFuture<'_, Result<bool, Error>> {
            Box::pin(async move { Ok(on) })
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
}
