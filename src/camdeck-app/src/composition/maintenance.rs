//! Device sheet commands: storage, restart and the restart reconnect timers. A LAN tile has
//! no maintenance of its own, so it uses its cloud twin's (matched by serial).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use camdeck_core::caps::DeviceInfo;
use camdeck_core::ids::DeviceId;
use camdeck_core::traits::Device;

use super::ptz_routing::serials_match;
use super::runtime::{Notifier, Runtime};
use super::tiles::Tiles;
use crate::maintenance::MaintMsg;
use crate::ports::tile_offers::DeviceSheetInfo;
use crate::ports::tile_source::TileSource;
use crate::state::Msg;

fn offers(dev: &dyn Device) -> bool {
    dev.maintenance().is_some()
        && dev
            .capabilities()
            .controls
            .device_settings
            .is_some_and(|d| d.reboot || d.storage)
}

/// `own` if it offers maintenance, else the cloud device with the same `serial`.
fn pick(
    own: Option<Arc<dyn Device>>,
    serial: Option<&str>,
    cloud: &[(String, Arc<dyn Device>)],
) -> Option<Arc<dyn Device>> {
    if let Some(d) = own.filter(|d| offers(d.as_ref())) {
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
                && offers(d.as_ref())
        })
        .cloned()
}

/// The tile's own info with gaps filled from the maintenance device.
fn merge(own: Option<DeviceInfo>, other: Option<DeviceInfo>) -> DeviceInfo {
    let mut info = own.or_else(|| other.clone()).unwrap_or_default();
    if let Some(o) = other {
        info.model = info.model.or(o.model);
        info.firmware = info.firmware.or(o.firmware);
        info.serial = info.serial.or(o.serial);
        info.wifi_signal = info.wifi_signal.or(o.wifi_signal);
    }
    info
}

impl Tiles {
    /// The device that restarts tile `id` and reports its storage, if any.
    pub(super) fn maintenance_device(&self, id: &DeviceId) -> Option<Arc<dyn Device>> {
        let own = self.devices.get(id).and_then(|d| d.cached());
        pick(own, self.serial(id).as_deref(), &self.cloud.all())
    }

    /// What the device sheet of tile `id` shows; `None` without a known device.
    pub(super) fn sheet_info(&self, id: &DeviceId) -> Option<DeviceSheetInfo> {
        let own = self.devices.get(id).and_then(|d| d.cached());
        let maint = self.maintenance_device(id);
        if own.is_none() && maint.is_none() {
            return None;
        }
        let flags = maint
            .as_ref()
            .and_then(|d| d.capabilities().controls.device_settings)
            .unwrap_or_default();
        let mut info = merge(own.map(|d| d.info()), maint.map(|d| d.info()));
        info.serial = info.serial.or_else(|| self.serial(id));
        Some(DeviceSheetInfo {
            model: info.model,
            firmware: info.firmware,
            serial: info.serial,
            wifi_signal: info.wifi_signal,
            reboot: flags.reboot,
            storage: flags.storage,
        })
    }
}

/// Reads the storage cards of tile `id` and reports them.
pub(super) fn read_storage(rt: &Runtime, id: DeviceId, n: Notifier) {
    let dev = rt.tiles.maintenance_device(&id).filter(|d| {
        d.capabilities()
            .controls
            .device_settings
            .is_some_and(|f| f.storage)
    });
    let Some(dev) = dev else {
        n.send(Msg::Maint(MaintMsg::Storage(id, None)));
        return;
    };
    rt.handle.spawn(async move {
        let cards = match dev.maintenance() {
            Some(m) => m
                .storage()
                .await
                .inspect_err(|e| tracing::warn!(error = %e, "reading storage failed"))
                .ok(),
            None => None,
        };
        n.send(Msg::Maint(MaintMsg::Storage(id, cards)));
    });
}

/// Shortest time between two card re-reads of one device when playback opens.
const CARD_REFRESH_EVERY: Duration = Duration::from_secs(30);

/// Rate limit of the read-only card refresh that playback does for a device cached as
/// having no card.
#[derive(Default)]
pub(super) struct CardRefreshes(HashMap<DeviceId, Instant>);

impl CardRefreshes {
    /// Whether `id` may be re-read at `now`: only a cached no-card state is
    /// re-read, and not twice within [`CARD_REFRESH_EVERY`]. Records the read when it may.
    fn take(&mut self, id: &DeviceId, cached: Option<bool>, now: Instant) -> bool {
        if cached != Some(false) {
            return false;
        }
        let due = self
            .0
            .get(id)
            .is_none_or(|last| now.saturating_duration_since(*last) >= CARD_REFRESH_EVERY);
        if due {
            self.0.insert(id.clone(), now);
        }
        due
    }
}

/// Re-reads the storage cards of `id` when playback opens on a device cached as having no
/// card, so a card inserted after the first read is noticed. The read is the same
/// read-only status query as the device sheet's; the bridge records the answer in its
/// capabilities. At most once per [`CARD_REFRESH_EVERY`].
pub(super) fn refresh_absent_card(rt: &mut Runtime, id: &DeviceId, n: Notifier) {
    let cached = rt
        .tiles
        .capabilities(id)
        .and_then(|caps| caps.playback)
        .and_then(|playback| playback.sd_card);
    if !rt.tiles.card_refreshes.take(id, cached, Instant::now()) {
        return;
    }
    read_storage(rt, id.clone(), n);
}

/// Restarts tile `id`'s device and reports whether it accepted.
pub(super) fn reboot(rt: &Runtime, id: DeviceId, n: Notifier) {
    let dev = rt.tiles.maintenance_device(&id).filter(|d| {
        d.capabilities()
            .controls
            .device_settings
            .is_some_and(|f| f.reboot)
    });
    let Some(dev) = dev else {
        n.send(Msg::Maint(MaintMsg::RebootDone(id, false)));
        return;
    };
    rt.handle.spawn(async move {
        let ok = match dev.maintenance() {
            Some(m) => m
                .reboot()
                .await
                .inspect_err(|e| tracing::warn!(error = %e, "restart failed"))
                .is_ok(),
            None => false,
        };
        if ok {
            // No device id: bridge ids can carry the vendor serial.
            tracing::info!("restart requested");
        }
        n.send(Msg::Maint(MaintMsg::RebootDone(id, ok)));
    });
}

/// Sends reconnect tick `seq` of tile `id` after `delay`.
pub(super) fn schedule(rt: &Runtime, id: DeviceId, seq: u64, delay: Duration, n: Notifier) {
    rt.handle.spawn(async move {
        tokio::time::sleep(delay).await;
        n.send(Msg::Maint(MaintMsg::Tick(id, seq)));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(model: Option<&str>, serial: Option<&str>, wifi: Option<u8>) -> DeviceInfo {
        DeviceInfo {
            name: "x".into(),
            model: model.map(Into::into),
            serial: serial.map(Into::into),
            wifi_signal: wifi,
            ..DeviceInfo::default()
        }
    }

    #[test]
    fn own_info_wins_and_gaps_come_from_the_twin() {
        let m = merge(
            Some(info(Some("C6"), None, None)),
            Some(info(Some("CS-C6"), Some("BD1234"), Some(70))),
        );
        assert_eq!(m.model.as_deref(), Some("C6"));
        assert_eq!(m.serial.as_deref(), Some("BD1234"));
        assert_eq!(m.wifi_signal, Some(70));
        assert_eq!(merge(None, None), DeviceInfo::default());
    }

    #[test]
    fn a_card_refresh_is_rate_limited_per_device() {
        let (first, second) = (DeviceId::lan("a"), DeviceId::lan("b"));
        let absent = Some(false);
        let start = Instant::now();
        let mut refreshes = CardRefreshes::default();
        assert!(refreshes.take(&first, absent, start));
        assert!(!refreshes.take(&first, absent, start + Duration::from_secs(5)));
        assert!(refreshes.take(&second, absent, start + Duration::from_secs(5)));
        assert!(refreshes.take(&first, absent, start + CARD_REFRESH_EVERY));
    }

    #[test]
    fn only_a_cached_no_card_state_is_refreshed() {
        let id = DeviceId::lan("a");
        let start = Instant::now();
        let mut refreshes = CardRefreshes::default();
        assert!(!refreshes.take(&id, Some(true), start));
        assert!(!refreshes.take(&id, None, start));
        assert!(
            refreshes.take(&id, Some(false), start),
            "unknown and present cost nothing"
        );
    }

    #[test]
    fn no_maintenance_means_no_pick() {
        assert!(pick(None, Some("BD1234"), &[]).is_none());
        assert!(pick(None, None, &[]).is_none());
    }
}
