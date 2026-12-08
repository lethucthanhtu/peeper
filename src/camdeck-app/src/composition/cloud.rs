//! The device lists of the running bridges, shared by the tiles, PTZ routing and the UI.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use camdeck_bridge::host::provider::BridgeProvider;
use camdeck_core::frame::RepaintFn;
use camdeck_core::ids::DeviceId;
use camdeck_core::sync::lock;
use camdeck_core::traits::{Device, Provider, ProviderEvent, ProviderHealth};
use tokio::sync::broadcast;

use super::preset_names::PresetNameCache;
use super::{CloudCandidate, PlaybackCandidate};
use crate::i18n;

/// Device lists keyed by bridge name.
type DevicesByBridge = BTreeMap<String, Vec<Arc<dyn Device>>>;

/// The devices of every running bridge, refreshed whenever a bridge reports a change.
/// Cloning shares the list.
#[derive(Clone, Default)]
pub struct CloudDevices {
    by_bridge: Arc<Mutex<DevicesByBridge>>,
    version: Arc<AtomicU64>,
    preset_names: PresetNameCache,
}

impl CloudDevices {
    pub(super) fn set(&self, bridge: &str, list: Vec<Arc<dyn Device>>) {
        lock(&self.by_bridge).insert(bridge.to_owned(), list);
        self.version.fetch_add(1, Ordering::AcqRel);
    }

    pub(super) fn remove(&self, bridge: &str) {
        lock(&self.by_bridge).remove(bridge);
        self.version.fetch_add(1, Ordering::AcqRel);
    }

    /// Changes with every refresh and removal.
    pub(super) fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    /// `(bridge id, device)` of every cloud device.
    pub(super) fn all(&self) -> Vec<(String, Arc<dyn Device>)> {
        lock(&self.by_bridge)
            .iter()
            .flat_map(|(b, list)| list.iter().map(|d| (b.clone(), d.clone())))
            .collect()
    }

    pub(super) fn find(&self, id: &DeviceId) -> Option<Arc<dyn Device>> {
        lock(&self.by_bridge)
            .values()
            .flatten()
            .find(|d| d.id() == id)
            .cloned()
    }

    /// The preset names read from the cloud, shared by every tile.
    pub(super) fn preset_names(&self) -> PresetNameCache {
        self.preset_names.clone()
    }

    pub(super) fn candidates(&self) -> Vec<CloudCandidate> {
        self.all()
            .into_iter()
            .map(|(_, d)| {
                let ptz = d.capabilities().ptz;
                CloudCandidate {
                    id: d.id().clone(),
                    serial: d.info().serial,
                    ptz: ptz.is_some(),
                    tap_to_point: ptz.is_some_and(|p| p.tap_to_point),
                    preset_names: ptz.is_some_and(|p| p.preset_names || p.presets),
                }
            })
            .collect()
    }

    pub(super) fn playback_candidates(&self) -> Vec<PlaybackCandidate> {
        self.all()
            .into_iter()
            .map(|(_, d)| PlaybackCandidate {
                id: d.id().clone(),
                serial: d.info().serial,
                playback: d.capabilities().playback.is_some_and(|p| p.sd || p.cloud),
            })
            .collect()
    }
}

/// Keeps `cloud` equal to the devices `provider` lists: once at start, then after every
/// event that can change the list. Ends with the provider.
pub(super) async fn watch_cloud(
    cloud: CloudDevices,
    bridge_id: String,
    provider: Arc<BridgeProvider>,
    repaint: RepaintFn,
) {
    use broadcast::error::RecvError;
    let mut events = provider.subscribe();
    loop {
        match provider.devices().await {
            Ok(list) => {
                cloud.set(&bridge_id, list);
                repaint();
            }
            Err(e) => {
                tracing::debug!(
                    bridge = %bridge_id,
                    error = i18n::error_kind(&e),
                    "listing bridge devices failed"
                );
                cloud.remove(&bridge_id);
                repaint();
            }
        }
        loop {
            match events.recv().await {
                Ok(
                    ProviderEvent::DevicesChanged
                    | ProviderEvent::DeviceUpdated(_)
                    | ProviderEvent::Health(ProviderHealth::Running),
                )
                | Err(RecvError::Lagged(_)) => break,
                Ok(_) => {}
                Err(RecvError::Closed) => return,
            }
        }
    }
}
