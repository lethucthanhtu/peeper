//! Where the PTZ, the presets and tap-to-point of a LAN tile go: the camera itself or its cloud
//! twin, matched by serial (see [`ptz_routing`](super::ptz_routing) for the pure matching).

use std::sync::Arc;

use camdeck_core::traits::Device;
use camdeck_lan::device::LanDevice;

use super::preset_names::NameSource;
use super::ptz_routing::{match_cloud_preset_names_by_serial, match_cloud_tap_to_point_by_serial};
use super::tiles::TileDevice;
use super::{CloudDevices, PtzRoute, ptz_route};

/// Where the PTZ of LAN tile `dev` goes now: the cloud device that stands in for a LAN
/// camera without working ONVIF PTZ (none found, the probe could not tell, or the camera
/// rejected a PTZ command this session), else the tile's own device.
pub(super) fn ptz_device_of(
    lan: &LanDevice,
    dev: &Arc<TileDevice>,
    cloud: &CloudDevices,
) -> Arc<TileDevice> {
    let route = ptz_route(
        &lan.capabilities(),
        lan.ptz_probe_failed() || lan.ptz_runtime_failed(),
        lan.info().serial.as_deref(),
        &cloud.candidates(),
    );
    match route {
        PtzRoute::Cloud(id) => cloud
            .find(&id)
            .map_or_else(|| dev.clone(), TileDevice::ready),
        PtzRoute::Lan => dev.clone(),
    }
}

/// Where the presets of LAN tile `dev` are read from and sent to: the PTZ device, unless
/// that is a cloud twin without presets (the real EZVIZ cloud API has none) while the camera
/// has its own, whose ids only the camera knows.
pub(super) fn preset_device_of(
    lan: &LanDevice,
    dev: &Arc<TileDevice>,
    cloud: &CloudDevices,
) -> Arc<TileDevice> {
    let ptz = ptz_device_of(lan, dev, cloud);
    let twin_has = ptz
        .cached()
        .and_then(|d| d.capabilities().ptz)
        .is_some_and(|p| p.presets);
    let own_has = lan.capabilities().ptz.is_some_and(|p| p.presets);
    if !Arc::ptr_eq(&ptz, dev) && !twin_has && own_has {
        dev.clone()
    } else {
        ptz
    }
}

/// Where LAN tile `dev` borrows blank preset names from: the serial-matched cloud twin that
/// lists preset names, but only while the presets come from the camera itself. Presets read
/// from the twin already carry its names.
pub(super) fn preset_names_of(
    lan: &LanDevice,
    dev: &Arc<TileDevice>,
    cloud: &CloudDevices,
) -> Option<NameSource> {
    if !Arc::ptr_eq(&preset_device_of(lan, dev, cloud), dev) {
        return None;
    }
    let serial = lan.info().serial?;
    let id = match_cloud_preset_names_by_serial(&serial, &cloud.candidates())?;
    Some(NameSource {
        twin: cloud.find(&id)?,
        cache: cloud.preset_names(),
    })
}

/// Where tap-to-point PTZ of a LAN tile goes: the tile's own device if it advertises
/// `tap_to_point`, else a serial-matched cloud twin that advertises `tap_to_point`.
pub(super) fn point_device_of(
    lan: &LanDevice,
    dev: &Arc<TileDevice>,
    cloud: &CloudDevices,
) -> Option<Arc<TileDevice>> {
    if lan.capabilities().ptz.is_some_and(|p| p.tap_to_point) {
        return Some(dev.clone());
    }
    let serial = lan.info().serial?;
    let id = match_cloud_tap_to_point_by_serial(&serial, &cloud.candidates())?;
    cloud.find(&id).map(TileDevice::ready)
}
