//! A camera nobody opened in a tile still gives stills, from its device snapshot.

use std::collections::HashMap;

use camdeck_core::error::Error;
use camdeck_core::traits::{Image, Snapshot};

use super::*;

/// A device snapshot API that answers with `jpeg`, or offline when there is none.
struct FakeDevice(Option<Vec<u8>>);

impl Snapshot for FakeDevice {
    fn snapshot(&self, _max_width: Option<u32>) -> BoxFuture<'_, Result<Image, Error>> {
        let shot = self.0.clone();
        Box::pin(async move {
            shot.map(|bytes| Image {
                mime: "image/jpeg",
                bytes,
            })
            .ok_or(Error::Offline { device: None })
        })
    }
}

fn closed_cameras(devices: Vec<(CameraKey, FakeDevice)>) -> Arc<dyn StillSource> {
    let devices: HashMap<CameraKey, Arc<dyn Snapshot>> = devices
        .into_iter()
        .map(|(c, d)| (c, Arc::new(d) as Arc<dyn Snapshot>))
        .collect();
    Arc::new(CameraStills::devices(devices))
}

#[tokio::test]
async fn a_camera_without_a_tile_gives_stills_from_its_device() {
    let c = cam(0);
    let (mut r, f) = runner(FakeSource::default(), FakeSite::default());
    r.source = closed_cameras(vec![(c.clone(), FakeDevice(Some(day())))]);

    let msg = r.execute(grab(&c, 3)).await;

    assert!(matches!(
        msg,
        Some(SitemapMsg::Grabbed {
            frames: Frames::Day,
            ..
        })
    ));
    assert_eq!(f.stills.get(&c).len(), 3);
}

#[tokio::test]
async fn an_offline_camera_without_a_tile_has_no_picture() {
    let (c, other) = (cam(0), cam(1));
    let (mut r, f) = runner(FakeSource::default(), FakeSite::default());
    r.source = closed_cameras(vec![
        (c.clone(), FakeDevice(None)),
        (other, FakeDevice(Some(day()))),
    ]);

    let msg = r.execute(grab(&c, 2)).await;

    assert!(matches!(
        msg,
        Some(SitemapMsg::Grabbed {
            frames: Frames::Unavailable,
            ..
        })
    ));
    assert!(f.stills.get(&c).is_empty());
}
