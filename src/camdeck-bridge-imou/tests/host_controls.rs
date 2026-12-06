//! Quick controls and detection / night-vision settings end to end for the Imou bridge:
//! `QuickControls` and `CameraSettings` on a `BridgeProvider` device, through the host
//! supervisor and SDK, to `camdeck-bridge-imou` running in-process on `FakeApi`.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use camdeck_bridge::host::manifest::{Manifest, discover};
use camdeck_bridge::host::provider::{
    BridgeAccounts, BridgeProvider, InMemoryBridgeAccounts, LoginStep,
};
use camdeck_bridge::host::spawner::{Child, ChildControl, ChildHandle, Spawner};
use camdeck_bridge::host::supervisor::{BridgeState, Supervisor, SupervisorTuning};
use camdeck_bridge_imou::api::CloudApi;
use camdeck_bridge_imou::api::fake::FakeApi;
use camdeck_bridge_imou::rpc::{ServeOpts, serve};
use camdeck_core::area::{DetectionArea, DetectionZone};
use camdeck_core::caps::{CameraSettingKey, CameraSettingValue, NightVisionMode, QuickControl};
use camdeck_core::error::Error;
use camdeck_core::secret::{InMemorySecretStore, SecretString};
use camdeck_core::traits::{Device, Provider};

struct InProcess(Arc<FakeApi>);

struct Never;

impl ChildControl for Never {
    fn kill(&self) {}
    fn wait(&self) -> futures_like::BoxFuture<'static, Option<i32>> {
        Box::pin(std::future::pending())
    }
    fn pid(&self) -> u32 {
        1
    }
}

mod futures_like {
    pub type BoxFuture<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;
}

impl Spawner for InProcess {
    fn spawn(&self, _m: &Manifest, _d: &Path, _a: &[String]) -> std::io::Result<Child> {
        let (core_w, bridge_r) = tokio::io::duplex(1 << 16);
        let (bridge_w, core_r) = tokio::io::duplex(1 << 16);
        let api: Arc<dyn CloudApi> = self.0.clone();
        tokio::spawn(serve(bridge_r, bridge_w, api, ServeOpts::default()));
        Ok(Child {
            stdin: Box::new(core_w),
            stdout: Box::new(core_r),
            stderr: Box::new(tokio::io::empty()),
            handle: ChildHandle::new(Never),
        })
    }
}

fn manifest(root: &Path) -> Manifest {
    let dir = root.join("imou");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("bridge.toml"), include_str!("../bridge.toml")).unwrap();
    std::fs::write(dir.join("camdeck-bridge-imou.exe"), b"not run").unwrap();
    discover(root, &|_| true).remove(0)
}

async fn signed_in(
    api: &Arc<FakeApi>,
    root: &Path,
) -> (BridgeProvider, Arc<dyn Device>, Arc<dyn Device>) {
    let manifest = manifest(root);
    let store = Arc::new(InMemorySecretStore::default());
    let accounts = Arc::new(InMemoryBridgeAccounts::new());
    let replay = Arc::new(BridgeAccounts::new(
        "imou".into(),
        store.clone(),
        accounts.clone(),
    ));
    let serial = manifest.serial.clone();
    let sup = Supervisor::start(
        manifest,
        root.join("data"),
        Arc::new(InProcess(api.clone())),
        replay,
        root.join("logs"),
        SupervisorTuning::default(),
    );
    let mut state = sup.state();
    tokio::time::timeout(Duration::from_secs(5), async {
        while *state.borrow_and_update() != BridgeState::Running {
            state.changed().await.unwrap();
        }
    })
    .await
    .expect("the bridge starts");
    let provider = BridgeProvider::new(sup, "imou".into(), store, accounts, serial);

    let LoginStep::UserInput { login_id, .. } = provider.start_login().await.unwrap() else {
        panic!("expected a user_input step");
    };
    let values = BTreeMap::from([
        ("appId".to_string(), SecretString::from("fake-app-id")),
        (
            "appSecret".to_string(),
            SecretString::from("fake-app-secret"),
        ),
    ]);
    let secret = HashSet::from(["appSecret".to_string()]);
    let step = provider
        .submit_login(&login_id, values, &secret)
        .await
        .unwrap();
    assert!(matches!(step, LoginStep::Complete { .. }), "{step:?}");

    let devices = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(d) = provider.devices().await
                && d.len() == 2
            {
                return d;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the cameras are listed");
    let (cruiser, cue): (Vec<_>, Vec<_>) = devices
        .into_iter()
        .partition(|d| d.capabilities().controls.night_vision);
    (provider, cruiser[0].clone(), cue[0].clone())
}

#[tokio::test]
async fn quick_controls_and_camera_settings_round_trip_through_host_and_sdk() {
    let api = Arc::new(FakeApi::standard());
    let root = tempfile::tempdir().unwrap();
    let (_provider, cruiser, cue) = signed_in(&api, root.path()).await;

    // Quick controls on Cruiser.
    let qc = cruiser
        .quick_controls()
        .expect("Cruiser offers quick controls");
    assert!(!qc.get(QuickControl::Privacy).await.unwrap());
    assert!(qc.set(QuickControl::Privacy, true).await.unwrap());
    assert!(qc.get(QuickControl::Privacy).await.unwrap());
    assert!(qc.set(QuickControl::Siren, true).await.unwrap());
    assert!(qc.get(QuickControl::Siren).await.unwrap());

    // Detection & night-vision settings on Cruiser; sensitivity stays false.
    let caps = cruiser.capabilities().controls;
    assert!(!caps.detection_sensitivity);
    assert!(caps.human_detection);
    assert!(caps.vehicle_detection);
    assert!(caps.night_vision);

    let settings = cruiser
        .camera_settings()
        .expect("Cruiser offers detection & night-vision settings");
    assert!(matches!(
        settings.get(CameraSettingKey::DetectionSensitivity).await,
        Err(Error::NotSupported { .. })
    ));
    assert_eq!(
        settings
            .get(CameraSettingKey::HumanDetection)
            .await
            .unwrap(),
        CameraSettingValue::Switch(true)
    );
    assert_eq!(
        settings
            .set(
                CameraSettingKey::HumanDetection,
                CameraSettingValue::Switch(false)
            )
            .await
            .unwrap(),
        CameraSettingValue::Switch(false)
    );
    assert_eq!(
        settings
            .set(
                CameraSettingKey::VehicleDetection,
                CameraSettingValue::Switch(true)
            )
            .await
            .unwrap(),
        CameraSettingValue::Switch(true)
    );
    assert_eq!(
        settings.get(CameraSettingKey::NightVision).await.unwrap(),
        CameraSettingValue::NightVision(NightVisionMode::Smart)
    );
    assert_eq!(
        settings
            .set(
                CameraSettingKey::NightVision,
                CameraSettingValue::NightVision(NightVisionMode::Color)
            )
            .await
            .unwrap(),
        CameraSettingValue::NightVision(NightVisionMode::Color)
    );

    // Cue fixed camera offers no detection/night-vision settings and refuses alarm light.
    assert!(cue.camera_settings().is_none());
    let cue_qc = cue.quick_controls().expect("Cue still offers privacy");
    assert!(matches!(
        cue_qc.set(QuickControl::AlarmLight, true).await,
        Err(Error::NotSupported { .. })
    ));
}

#[tokio::test]
async fn maintenance_and_status_led_round_trip_through_host_and_sdk() {
    use camdeck_core::caps::StorageState;

    let api = Arc::new(FakeApi::standard());
    let root = tempfile::tempdir().unwrap();
    let (_provider, cruiser, cue) = signed_in(&api, root.path()).await;

    let ds = cruiser
        .capabilities()
        .controls
        .device_settings
        .expect("Imou cameras offer device settings");
    assert!(ds.reboot && ds.storage && ds.status_led);

    let maint = cruiser.maintenance().expect("Cruiser offers maintenance");
    let cards = maint.storage().await.unwrap();
    assert_eq!(cards[0].state, StorageState::Normal);
    assert_eq!(cards[0].total_bytes, Some(31_254_904_832));
    let cue_cards = cue.maintenance().unwrap().storage().await.unwrap();
    assert_eq!(cue_cards[0].state, StorageState::Absent);
    maint.reboot().await.unwrap();
    assert_eq!(api.reboots(), vec!["9H03FA9PAZ5E821".to_string()]);

    let qc = cruiser.quick_controls().unwrap();
    assert!(qc.get(QuickControl::StatusLed).await.unwrap());
    assert!(!qc.set(QuickControl::StatusLed, false).await.unwrap());
    assert!(!qc.get(QuickControl::StatusLed).await.unwrap());
}

#[tokio::test]
async fn tap_to_point_is_unflagged_and_refused_through_host_and_sdk() {
    let api = Arc::new(FakeApi::standard());
    let root = tempfile::tempdir().unwrap();
    let (_provider, cruiser, _cue) = signed_in(&api, root.path()).await;

    let ptz_caps = cruiser
        .capabilities()
        .ptz
        .expect("Cruiser still offers continuous PTZ and presets");
    assert!(ptz_caps.continuous && ptz_caps.presets && !ptz_caps.tap_to_point);

    let ptz = cruiser.ptz().expect("Cruiser exposes Ptz trait");
    assert!(matches!(
        ptz.point(0.5, 0.5).await,
        Err(Error::NotSupported { .. })
    ));
}

#[tokio::test]
async fn detection_area_round_trips_and_writes_fail_safe() {
    let api = Arc::new(FakeApi::standard());
    let root = tempfile::tempdir().unwrap();
    let (_provider, cruiser, cue) = signed_in(&api, root.path()).await;

    // Only the camera with motion detection advertises an area.
    assert!(cue.detection_area().is_none());
    let areas = cruiser.detection_area().expect("Cruiser has an area");

    let now = areas.get().await.unwrap();
    assert_eq!((now.rows(), now.cols()), (18, 22));
    assert_eq!(now.active_count(), 18 * 22);

    // Clear the left half of the top row; the camera keeps exactly that.
    let mut want = now.clone();
    for col in 0..11 {
        want.set(0, col, false);
    }
    assert_eq!(areas.set(want.clone()).await.unwrap(), want);
    let first_row = api.area_writes()[0].split(',').next().unwrap().to_string();
    assert_eq!(
        first_row,
        ((1u32 << 11) - 1).to_string(),
        "left column is the high bit"
    );
    assert_eq!(areas.get().await.unwrap(), want);

    // A grid of the wrong size or kind is refused and nothing is written.
    let before = api.area_writes().len();
    let small = DetectionArea::new(DetectionZone::Motion, 12, 16).unwrap();
    assert!(matches!(areas.set(small).await, Err(Error::Protocol(_))));
    let human = DetectionArea::new(DetectionZone::Human, 18, 22).unwrap();
    assert!(matches!(areas.set(human).await, Err(Error::Protocol(_))));
    assert_eq!(api.area_writes().len(), before);

    // The camera ignores the write: the original is written back and an error returned.
    api.ignore_area_writes();
    let mut other = want.clone();
    other.fill(false);
    assert!(areas.set(other).await.is_err());
    let writes = api.area_writes();
    assert_eq!(writes.len(), before + 2);
    assert_eq!(
        writes.last(),
        writes.get(before - 1),
        "the last write restores the original area"
    );

    // The camera ignores the write and the restore fails too: the error says so.
    let before = api.area_writes().len();
    api.fail_area_writes_after(1);
    let mut other = want.clone();
    other.fill(false);
    let err = areas.set(other).await.unwrap_err();
    assert!(
        err.to_string().contains("restoring the old one failed"),
        "{err}"
    );
    assert_eq!(
        api.area_writes().len(),
        before + 1,
        "only the new area got through"
    );
    assert_eq!(areas.get().await.unwrap(), want);

    // A failing read means no write at all.
    let before = api.area_writes().len();
    api.fail_area_reads();
    assert!(areas.set(want).await.is_err());
    assert_eq!(api.area_writes().len(), before);
}

#[tokio::test]
async fn image_flip_round_trip_and_unsupported_refusal_through_host() {
    let api = Arc::new(FakeApi::standard());
    let root = tempfile::tempdir().unwrap();
    let (_provider, cruiser, cue) = signed_in(&api, root.path()).await;

    assert!(cruiser.capabilities().controls.image_flip);
    assert!(!cue.capabilities().controls.image_flip);

    let qc = cruiser
        .quick_controls()
        .expect("Cruiser offers quick controls");
    assert!(!qc.get(QuickControl::ImageFlip).await.unwrap());
    assert!(qc.set(QuickControl::ImageFlip, true).await.unwrap());
    assert!(qc.get(QuickControl::ImageFlip).await.unwrap());
    assert!(!qc.set(QuickControl::ImageFlip, false).await.unwrap());
    assert!(!qc.get(QuickControl::ImageFlip).await.unwrap());

    let cue_qc = cue.quick_controls().expect("Cue still offers privacy");
    assert!(matches!(
        cue_qc.get(QuickControl::ImageFlip).await,
        Err(Error::NotSupported { .. })
    ));
    assert!(matches!(
        cue_qc.set(QuickControl::ImageFlip, true).await,
        Err(Error::NotSupported { .. })
    ));
}
