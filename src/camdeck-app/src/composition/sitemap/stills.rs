//! Where the stills of Build map come from.
//!
//! A camera open in a tile gives the tile's snapshot (the device snapshot API, else the decoded
//! frame). A camera nobody opened gives the device snapshot API of its LAN camera or bridge, so
//! it is on the map too. Neither path moves the camera or switches its stream.

use std::collections::HashMap;
use std::sync::Arc;

use camdeck_core::ids::{DeviceId, ProviderKind};
use camdeck_core::traits::{BoxFuture, Device, Snapshot};
use camdeck_media::runner::TileHandle;
use camdeck_sitemap::CameraKey;

use super::StillSource;
use crate::composition::runtime::Runtime;
use crate::composition::tiles::{DeviceSnapshot, TileDevice};
use crate::sitemap;
use crate::state::AppState;

/// Stills of every camera of the site: from its tile when one runs, else from its device.
#[derive(Default)]
pub struct CameraStills {
    tiles: HashMap<CameraKey, Arc<TileHandle>>,
    devices: HashMap<CameraKey, Arc<dyn Snapshot>>,
}

impl CameraStills {
    /// The cameras of `state`. A twin group shares one key, so any member's tile serves it.
    pub(in crate::composition) fn of(rt: &Runtime, state: &AppState) -> Self {
        let mut out = Self::default();
        for id in state.canonical_cameras() {
            let key = sitemap::key_of(state, &id);
            let (_, members) = state.area_group(&id);
            let tile = members.iter().find_map(|m| rt.tiles.handles.get(m));
            if let Some(handle) = tile {
                out.tiles.insert(key, handle.clone());
            } else if let Some(dev) = members.iter().find_map(|m| device_of(rt, state, m)) {
                out.devices.insert(key, Arc::new(DeviceSnapshot(dev)));
            }
        }
        out
    }

    /// Stills from device snapshots only, for tests.
    #[cfg(test)]
    pub(super) fn devices(devices: HashMap<CameraKey, Arc<dyn Snapshot>>) -> Self {
        Self {
            tiles: HashMap::new(),
            devices,
        }
    }
}

/// The device of camera `id` without a running tile: the LAN camera, or the bridge's device
/// (looked up from the bridge on first use). `None` while its bridge is not running.
fn device_of(rt: &Runtime, state: &AppState, id: &DeviceId) -> Option<Arc<TileDevice>> {
    let kind = state.camera(id)?.provider.kind()?;
    if kind == ProviderKind::Lan {
        let dev: Arc<dyn Device> = rt.lan.device(id)?;
        return Some(TileDevice::ready(dev));
    }
    let bridge = rt.bridges.get(kind.bridge_id()?.as_str())?;
    Some(TileDevice::lazy(id.clone(), bridge.provider.clone()))
}

impl StillSource for CameraStills {
    fn grab(&self, cam: &CameraKey) -> BoxFuture<'_, Option<Vec<u8>>> {
        let tile = self.tiles.get(cam).cloned();
        let device = self.devices.get(cam).cloned();
        Box::pin(async move {
            // No error text in the log: it can name the camera.
            if let Some(tile) = tile {
                let jpeg = tile.snapshot_jpeg().await;
                if jpeg.is_err() {
                    tracing::warn!("site map: no still from an open camera");
                }
                return jpeg.ok();
            }
            match device?.snapshot(None).await {
                Ok(img) if img.mime == "image/jpeg" && !img.bytes.is_empty() => Some(img.bytes),
                Ok(_) => {
                    tracing::warn!("site map: a device snapshot is not a JPEG");
                    None
                }
                Err(_) => {
                    tracing::warn!("site map: no still from a closed camera");
                    None
                }
            }
        })
    }
}
