//! Sending a camera home, with a camera that is slow to answer.

use std::time::Duration;

use camdeck_core::caps::{Capabilities, DeviceInfo};
use camdeck_core::ids::ProviderId;
use camdeck_core::traits::{BoxFuture, DeviceSpec, Provider, ProviderCapabilities, ProviderEvent};
use camdeck_pano::geom::Pose;
use camdeck_pano::synth::{FakeCommand, FakePtzCamera, FakePtzConfig, Panorama};
use tokio::sync::broadcast;

use super::*;

/// How long the provider needs to find the camera.
const SLOW: Duration = Duration::from_secs(10);

struct Camera {
    id: DeviceId,
    ptz: FakePtzCamera,
}

impl Camera {
    fn new() -> Arc<Self> {
        let mut config = FakePtzConfig::basic();
        config.caps.presets = true;
        config.presets = vec![("P1".into(), Pose::new(0.0, 0.0))];
        let ptz = FakePtzCamera::new(Arc::new(Panorama::generate(2, 400, 200)), config);
        let id = DeviceId::bridge("fake", "FAKE-0001");
        Arc::new(Self { id, ptz })
    }

    fn commands(&self) -> Vec<FakeCommand> {
        self.ptz.log().into_iter().map(|c| c.command).collect()
    }
}

impl Device for Camera {
    fn id(&self) -> &DeviceId {
        &self.id
    }
    fn info(&self) -> DeviceInfo {
        DeviceInfo::default()
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }
    fn probe(&self) -> BoxFuture<'_, Result<Capabilities, Error>> {
        Box::pin(async { Ok(Capabilities::default()) })
    }
    fn ptz(&self) -> Option<&dyn Ptz> {
        Some(&self.ptz)
    }
}

/// Lists one camera, after [`SLOW`].
struct SlowProvider {
    id: ProviderId,
    camera: Arc<Camera>,
}

fn unsupported() -> Error {
    Error::NotSupported {
        capability: CapabilityKind::Other,
    }
}

impl Provider for SlowProvider {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::default()
    }
    fn devices(&self) -> BoxFuture<'_, Result<Vec<Arc<dyn Device>>, Error>> {
        Box::pin(async {
            tokio::time::sleep(SLOW).await;
            Ok(vec![self.camera.clone() as Arc<dyn Device>])
        })
    }
    fn add_device(&self, _: DeviceSpec) -> BoxFuture<'_, Result<Arc<dyn Device>, Error>> {
        Box::pin(async { Err(unsupported()) })
    }
    fn update_device<'a>(
        &'a self,
        _: &'a DeviceId,
        _: DeviceSpec,
    ) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async { Err(unsupported()) })
    }
    fn remove_device<'a>(&'a self, _: &'a DeviceId) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async { Err(unsupported()) })
    }
    fn subscribe(&self) -> broadcast::Receiver<ProviderEvent> {
        broadcast::channel(1).1
    }
}

/// Sends a slow camera home and sets the flag after `cancel_after`; returns whether it was
/// confirmed and what the camera got.
async fn send(cancel_after: Option<Duration>) -> (bool, Vec<FakeCommand>) {
    let camera = Camera::new();
    let provider = SlowProvider {
        id: ProviderId::bridge("fake"),
        camera: camera.clone(),
    };
    let dev = TileDevice::lazy(camera.id.clone(), Arc::new(provider));
    let cancelled = CancelFlag::default();
    let flag = cancelled.clone();
    let home = PresetId::new("1");
    let park = async move { send_park(Some(dev), &home, &flag).await };
    let answer = tokio::spawn(confirmed(park));
    if let Some(after) = cancel_after {
        tokio::time::sleep(after).await;
        cancelled.set();
    }
    let confirmed = answer.await.expect("an answer");
    (confirmed, camera.commands())
}

#[tokio::test(start_paused = true)]
async fn a_slow_camera_is_sent_home() {
    let goto = FakeCommand::GotoPreset("P1".into());
    assert_eq!(send(None).await, (true, vec![goto]));
}

#[tokio::test(start_paused = true)]
async fn a_cancel_while_waiting_for_the_camera_sends_nothing_and_still_answers() {
    assert_eq!(send(Some(SLOW / 2)).await, (false, vec![]));
}
