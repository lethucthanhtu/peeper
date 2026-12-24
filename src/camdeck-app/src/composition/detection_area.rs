//! Reads and writes a tile's detection area (ADR-0027). A bridge tile uses its own device;
//! a LAN tile prefers its cloud twin (matched by serial) when the twin can write the area,
//! and falls back to its own read-only ONVIF cell motion area.

use std::sync::Arc;

use camdeck_core::caps::CapabilityKind;
use camdeck_core::error::Error;
use camdeck_core::ids::DeviceId;
use camdeck_core::traits::{DetectionAreas, Device};

use super::ptz_routing::serials_match;
use super::runtime::{Notifier, Runtime};
use super::tiles::Tiles;
use crate::detection_area::AreaMsg;
use crate::ports::tile_offers::AreaOffer;
use crate::ports::tile_source::TileSource;
use crate::state::Msg;

/// What `dev` offers for its detection area.
pub(super) fn offer(dev: &dyn Device) -> Option<AreaOffer> {
    let caps = dev.capabilities().controls;
    if dev.detection_area().is_none() || !caps.detection_area {
        return None;
    }
    Some(if caps.detection_area_read_only {
        AreaOffer::ReadOnly
    } else {
        AreaOffer::Editable
    })
}

/// The device whose area tile `id` shows: an editable one first (own, then the cloud twin
/// with the same `serial`), else a read-only one.
fn pick(
    own: Option<Arc<dyn Device>>,
    serial: Option<&str>,
    cloud: &[(String, Arc<dyn Device>)],
) -> Option<(Arc<dyn Device>, AreaOffer)> {
    let twin = serial.and_then(|serial| {
        cloud.iter().map(|(_, d)| d).find(|d| {
            d.info()
                .serial
                .as_deref()
                .is_some_and(|s| serials_match(s, serial))
                && offer(d.as_ref()).is_some()
        })
    });
    let candidates = own.iter().chain(twin);
    let mut read_only = None;
    for d in candidates {
        match offer(d.as_ref()) {
            Some(AreaOffer::Editable) => return Some((d.clone(), AreaOffer::Editable)),
            Some(AreaOffer::ReadOnly) if read_only.is_none() => {
                read_only = Some((d.clone(), AreaOffer::ReadOnly));
            }
            _ => {}
        }
    }
    read_only
}

impl Tiles {
    /// The device that carries tile `id`'s detection area, and what it allows.
    pub(super) fn area_device(&self, id: &DeviceId) -> Option<(Arc<dyn Device>, AreaOffer)> {
        let own = self.devices.get(id).and_then(|d| d.cached());
        pick(own, self.serial(id).as_deref(), &self.cloud.all())
    }
}

fn not_supported() -> Error {
    Error::NotSupported {
        capability: CapabilityKind::Other,
    }
}

/// Reads tile `id`'s area and reports it.
pub(super) fn read(rt: &Runtime, id: DeviceId, n: Notifier) {
    let Some((dev, _)) = rt.tiles.area_device(&id) else {
        n.send(Msg::Area(AreaMsg::Read(id, Err(not_supported()))));
        return;
    };
    rt.handle.spawn(async move {
        let result = match dev.detection_area() {
            Some(area) => area.get().await,
            None => Err(not_supported()),
        };
        if let Err(e) = &result {
            tracing::warn!(error = %e, "reading the detection area failed");
        }
        n.send(Msg::Area(AreaMsg::Read(id, result)));
    });
}

/// Writes tile `id`'s whole area and reports write `seq`'s outcome. A read-only device is
/// never written to.
pub(super) fn set(
    rt: &Runtime,
    id: DeviceId,
    area: camdeck_core::area::DetectionArea,
    seq: u64,
    n: Notifier,
) {
    let Some((dev, AreaOffer::Editable)) = rt.tiles.area_device(&id) else {
        n.send(Msg::Area(AreaMsg::Saved(id, seq, Err(not_supported()))));
        return;
    };
    rt.handle.spawn(async move {
        let result = match dev.detection_area() {
            Some(a) => a.set(area).await,
            None => Err(not_supported()),
        };
        if let Err(e) = &result {
            tracing::warn!(error = %e, "writing the detection area failed");
        }
        n.send(Msg::Area(AreaMsg::Saved(id, seq, result)));
    });
}

/// Sends [`Msg::AreaSyncDue`] for move count `moves` of tile `id` after `delay`.
pub(super) fn sync_after(
    rt: &Runtime,
    id: DeviceId,
    moves: u64,
    delay: std::time::Duration,
    n: Notifier,
) {
    rt.handle.spawn(async move {
        tokio::time::sleep(delay).await;
        n.send(Msg::AreaSyncDue {
            device: id,
            moves,
            at: std::time::Instant::now(),
        });
    });
}

/// Makes the camera's own area of tile `id` equal to `target` (a preset's area) and reports
/// push `seq`'s outcome. A read-only device is never written to.
pub(super) fn push(
    rt: &Runtime,
    id: DeviceId,
    target: camdeck_core::area::DetectionArea,
    seq: u64,
    n: Notifier,
) {
    let Some((dev, AreaOffer::Editable)) = rt.tiles.area_device(&id) else {
        n.send(Msg::AreaSynced(id, seq, Err(not_supported())));
        return;
    };
    rt.handle.spawn(async move {
        let result = match dev.detection_area() {
            Some(a) => sync_area(a, target).await,
            None => Err(not_supported()),
        };
        if let Err(e) = &result {
            tracing::warn!(error = %e, "pushing the preset area to the camera failed");
        }
        n.send(Msg::AreaSynced(id, seq, result));
    });
}

/// Reads the camera's area and writes `target` only when it differs. A grid of another size
/// or zone is an error: the area is never resampled.
async fn sync_area(
    areas: &dyn DetectionAreas,
    target: camdeck_core::area::DetectionArea,
) -> Result<camdeck_core::area::DetectionArea, Error> {
    let current = areas.get().await?;
    if (current.zone(), current.rows(), current.cols())
        != (target.zone(), target.rows(), target.cols())
    {
        return Err(Error::Protocol(format!(
            "preset area grid {}x{} does not match the camera's {}x{}",
            target.rows(),
            target.cols(),
            current.rows(),
            current.cols()
        )));
    }
    if current == target {
        return Ok(current);
    }
    areas.set(target).await
}

#[cfg(test)]
mod tests {
    use camdeck_core::area::{DetectionArea, DetectionZone};
    use camdeck_core::caps::{Capabilities, ControlCaps, DeviceInfo};
    use camdeck_core::traits::BoxFuture;

    use super::*;

    struct Fake {
        id: DeviceId,
        serial: Option<&'static str>,
        area: bool,
        read_only: bool,
    }

    fn fake(
        id: &str,
        serial: Option<&'static str>,
        area: bool,
        read_only: bool,
    ) -> Arc<dyn Device> {
        Arc::new(Fake {
            id: DeviceId::new(id),
            serial,
            area,
            read_only,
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
                controls: ControlCaps {
                    detection_area: self.area,
                    detection_area_read_only: self.read_only,
                    ..ControlCaps::default()
                },
                ..Capabilities::default()
            }
        }
        fn probe(&self) -> BoxFuture<'_, Result<Capabilities, Error>> {
            Box::pin(async move { Ok(self.capabilities()) })
        }
        fn detection_area(&self) -> Option<&dyn DetectionAreas> {
            self.area.then_some(self as &dyn DetectionAreas)
        }
    }

    impl DetectionAreas for Fake {
        fn get(&self) -> BoxFuture<'_, Result<DetectionArea, Error>> {
            Box::pin(async {
                DetectionArea::new(DetectionZone::Motion, 2, 2).map_err(|_| not_supported())
            })
        }
        fn set(&self, area: DetectionArea) -> BoxFuture<'_, Result<DetectionArea, Error>> {
            Box::pin(async move { Ok(area) })
        }
    }

    fn twin(id: &str, serial: &'static str, area: bool) -> (String, Arc<dyn Device>) {
        ("x".to_string(), fake(id, Some(serial), area, false))
    }

    #[test]
    fn offer_needs_both_the_flag_and_the_trait() {
        assert_eq!(offer(fake("a", None, false, false).as_ref()), None);
        assert_eq!(
            offer(fake("a", None, true, false).as_ref()),
            Some(AreaOffer::Editable)
        );
        assert_eq!(
            offer(fake("a", None, true, true).as_ref()),
            Some(AreaOffer::ReadOnly)
        );
    }

    #[test]
    fn a_lan_tile_prefers_the_editable_cloud_twin() {
        let lan = fake("lan:a", Some("FAKE0001"), true, true);
        let cloud = vec![
            twin("bridge:x:other", "FAKE0009", true),
            twin("bridge:x:bare", "FAKE0001", false),
            twin("bridge:x:twin", "fake0001", true),
        ];
        let (d, o) = pick(Some(lan.clone()), Some("FAKE0001"), &cloud).unwrap();
        assert_eq!((d.id().as_str(), o), ("bridge:x:twin", AreaOffer::Editable));
        // No twin: the LAN camera's own read-only area.
        let (d, o) = pick(Some(lan.clone()), Some("FAKE0005"), &cloud).unwrap();
        assert_eq!((d.id().as_str(), o), ("lan:a", AreaOffer::ReadOnly));
        // Neither: nothing offered.
        let bare = fake("lan:b", Some("FAKE0005"), false, false);
        assert!(pick(Some(bare), Some("FAKE0005"), &cloud).is_none());
    }

    #[test]
    fn a_bridge_tile_keeps_its_own_editable_area() {
        let own = fake("bridge:x:own", Some("FAKE0001"), true, false);
        let cloud = vec![twin("bridge:x:twin", "FAKE0001", true)];
        let (d, o) = pick(Some(own), Some("FAKE0001"), &cloud).unwrap();
        assert_eq!((d.id().as_str(), o), ("bridge:x:own", AreaOffer::Editable));
    }

    struct Camera {
        area: std::sync::Mutex<DetectionArea>,
        writes: std::sync::atomic::AtomicUsize,
    }

    impl Camera {
        fn new(area: DetectionArea) -> Camera {
            Camera {
                area: std::sync::Mutex::new(area),
                writes: Default::default(),
            }
        }
        fn writes(&self) -> usize {
            self.writes.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl DetectionAreas for Camera {
        fn get(&self) -> BoxFuture<'_, Result<DetectionArea, Error>> {
            let a = self.area.lock().unwrap().clone();
            Box::pin(async move { Ok(a) })
        }
        fn set(&self, area: DetectionArea) -> BoxFuture<'_, Result<DetectionArea, Error>> {
            self.writes
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            *self.area.lock().unwrap() = area.clone();
            Box::pin(async move { Ok(area) })
        }
    }

    fn grid(rows: u8, cols: u8, cells: &str) -> DetectionArea {
        DetectionArea::from_cells(DetectionZone::Motion, rows, cols, cells).unwrap()
    }

    #[tokio::test]
    async fn sync_writes_a_different_area_once() {
        let cam = Camera::new(grid(2, 2, "1111"));
        let target = grid(2, 2, "1100");
        assert_eq!(sync_area(&cam, target.clone()).await.unwrap(), target);
        assert_eq!(cam.writes(), 1);
        // Already there: nothing is written.
        assert_eq!(sync_area(&cam, target.clone()).await.unwrap(), target);
        assert_eq!(cam.writes(), 1);
    }

    #[tokio::test]
    async fn sync_refuses_another_grid_size() {
        let cam = Camera::new(grid(2, 2, "1111"));
        let err = sync_area(&cam, grid(1, 4, "1100")).await.unwrap_err();
        assert!(matches!(err, Error::Protocol(_)));
        assert_eq!(cam.writes(), 0);
    }
}
