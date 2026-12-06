//! Quick controls end to end: the core's `QuickControls` seam on a `BridgeProvider` device,
//! through the host supervisor and the SDK, to this bridge running in-process on the fake
//! cloud. Fake credentials only; nothing here contacts an EZVIZ host or a real camera.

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
use camdeck_bridge_ezviz::api::CloudApi;
use camdeck_bridge_ezviz::api::fake::{FakeApi, FakeCall, FakeFixture};
use camdeck_bridge_ezviz::rpc::{ServeOpts, serve};
use camdeck_core::area::{DetectionArea, DetectionZone};
use camdeck_core::caps::{CameraSettingKey, CameraSettingValue, NightVisionMode, QuickControl};
use camdeck_core::error::Error;
use camdeck_core::secret::{InMemorySecretStore, SecretString};
use camdeck_core::traits::{Device, Provider};

/// Runs the bridge in-process over duplex pipes instead of spawning the exe.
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

/// `ChildControl::wait`'s boxed future, without a `futures` dependency.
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
    let dir = root.join("ezviz");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("bridge.toml"), include_str!("../bridge.toml")).unwrap();
    std::fs::write(dir.join("camdeck-bridge-ezviz.exe"), b"not run").unwrap();
    discover(root, &|_| true).remove(0)
}

/// A provider signed in to the fake cloud, and its two cameras (PTZ first).
async fn signed_in(
    api: &Arc<FakeApi>,
    root: &Path,
) -> (BridgeProvider, Arc<dyn Device>, Arc<dyn Device>) {
    let manifest = manifest(root);
    let store = Arc::new(InMemorySecretStore::default());
    let accounts = Arc::new(InMemoryBridgeAccounts::new());
    let replay = Arc::new(BridgeAccounts::new(
        "ezviz".into(),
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
    let provider = BridgeProvider::new(sup, "ezviz".into(), store, accounts, serial);

    let LoginStep::UserInput { login_id, .. } = provider.start_login().await.unwrap() else {
        panic!("expected a user_input step");
    };
    let values = BTreeMap::from([
        ("account".to_string(), SecretString::from("fake-user")),
        ("password".to_string(), SecretString::from("FAKE-PASSWORD")),
        ("region".to_string(), SecretString::from("")),
    ]);
    let secret = HashSet::from(["password".to_string()]);
    let step = provider
        .submit_login(&login_id, values, &secret)
        .await
        .unwrap();
    assert!(matches!(step, LoginStep::Complete { .. }), "{step:?}");

    // The account connects in the background; the cameras appear once it has.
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
    let (ptz, fixed): (Vec<_>, Vec<_>) = devices
        .into_iter()
        .partition(|d| d.capabilities().controls.siren);
    (provider, ptz[0].clone(), fixed[0].clone())
}

#[tokio::test]
async fn quick_controls_round_trip_through_host_and_sdk() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let root = tempfile::tempdir().unwrap();
    let (_provider, ptz, _fixed) = signed_in(&api, root.path()).await;

    let controls = ptz
        .quick_controls()
        .expect("the PTZ camera has quick controls");
    let offered: Vec<_> = QuickControl::ALL
        .into_iter()
        .filter(|c| c.supported_by(&ptz.capabilities().controls))
        .collect();
    assert_eq!(offered, QuickControl::ALL);

    assert!(!controls.get(QuickControl::Privacy).await.unwrap());
    assert!(controls.set(QuickControl::Privacy, true).await.unwrap());
    assert!(controls.get(QuickControl::Privacy).await.unwrap());
    assert_eq!(api.switch_state("FAKE0000001", 7), Some(true));

    assert!(controls.get(QuickControl::Tracking).await.unwrap());
    assert!(!controls.set(QuickControl::Tracking, false).await.unwrap());
    assert_eq!(api.switch_state("FAKE0000001", 650), Some(false));

    assert!(controls.set(QuickControl::Siren, true).await.unwrap());
    assert!(controls.get(QuickControl::Siren).await.unwrap());
    assert!(!controls.set(QuickControl::Siren, false).await.unwrap());
    assert!(api.calls().contains(&FakeCall::Siren {
        serial: "FAKE0000001".into(),
        on: false
    }));

    assert!(controls.set(QuickControl::ImageFlip, true).await.unwrap());
    assert!(controls.set(QuickControl::AlarmLight, true).await.unwrap());
    assert_eq!(api.switch_state("FAKE0000001", 303), Some(true));
}

#[tokio::test]
async fn the_host_refuses_unflagged_controls_and_reports_vendor_errors() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let root = tempfile::tempdir().unwrap();
    let (_provider, ptz, fixed) = signed_in(&api, root.path()).await;

    // The fixed camera offers privacy (its sleep switch) and nothing else.
    let controls = fixed.quick_controls().expect("privacy is flagged");
    assert!(matches!(
        controls.set(QuickControl::Siren, true).await,
        Err(Error::NotSupported { .. })
    ));
    assert!(
        !api.calls()
            .iter()
            .any(|c| matches!(c, FakeCall::Siren { .. }))
    );
    assert!(controls.set(QuickControl::Privacy, true).await.unwrap());
    assert_eq!(api.switch_state("FAKE0000002", 21), Some(true));

    // A vendor failure comes back as an error; the switch keeps its old state.
    api.fail_controls("2003");
    let ptz = ptz.quick_controls().unwrap();
    assert!(ptz.set(QuickControl::Privacy, true).await.is_err());
    assert_eq!(api.switch_state("FAKE0000001", 7), Some(false));
}

#[tokio::test]
async fn camera_settings_round_trip_and_gating_through_host_and_sdk() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let root = tempfile::tempdir().unwrap();
    let (_provider, ptz, fixed) = signed_in(&api, root.path()).await;

    let caps = ptz.capabilities().controls;
    assert!(caps.detection_sensitivity);
    assert!(caps.human_detection);
    assert!(!caps.vehicle_detection);
    assert!(caps.night_vision);
    assert_eq!(
        caps.night_vision_modes,
        vec![
            NightVisionMode::Smart,
            NightVisionMode::Color,
            NightVisionMode::Ir,
            NightVisionMode::Off,
        ]
    );

    let settings = ptz
        .camera_settings()
        .expect("PTZ camera exposes detection & night-vision settings");
    assert_eq!(
        settings
            .get(CameraSettingKey::DetectionSensitivity)
            .await
            .unwrap(),
        CameraSettingValue::Sensitivity(3)
    );
    assert_eq!(
        settings
            .set(
                CameraSettingKey::DetectionSensitivity,
                CameraSettingValue::Sensitivity(5)
            )
            .await
            .unwrap(),
        CameraSettingValue::Sensitivity(5)
    );
    assert!(matches!(
        settings
            .set(
                CameraSettingKey::DetectionSensitivity,
                CameraSettingValue::Sensitivity(7)
            )
            .await,
        Err(Error::Protocol(_))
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

    // Vehicle detection is unflagged on H8c -> host refuses with NotSupported.
    assert!(matches!(
        settings.get(CameraSettingKey::VehicleDetection).await,
        Err(Error::NotSupported { .. })
    ));

    // Night vision mode round trip.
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

    // Fixed camera offers no detection or night-vision settings.
    assert!(fixed.camera_settings().is_none());
}

#[tokio::test]
async fn maintenance_and_status_led_round_trip_through_host_and_sdk() {
    use camdeck_core::caps::StorageState;
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let root = tempfile::tempdir().unwrap();
    let (_provider, ptz, fixed) = signed_in(&api, root.path()).await;

    let flags = ptz.capabilities().controls.device_settings.expect("flags");
    assert!(flags.reboot && flags.storage && flags.status_led);
    let maint = ptz.maintenance().expect("the PTZ camera can restart");
    let cards = maint.storage().await.unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].state, StorageState::Normal);
    assert_eq!(cards[0].free_bytes, Some(3_532 * 1024 * 1024));
    maint.reboot().await.unwrap();
    assert!(api.calls().contains(&FakeCall::Reboot {
        serial: "FAKE0000001".into()
    }));

    let fixed_maint = fixed.maintenance().expect("reboot and storage are flagged");
    assert!(fixed_maint.storage().await.unwrap().is_empty());
    let fixed_flags = fixed.capabilities().controls.device_settings.unwrap();
    assert!(!fixed_flags.status_led);

    let controls = ptz.quick_controls().unwrap();
    assert!(controls.get(QuickControl::StatusLed).await.unwrap());
    assert!(!controls.set(QuickControl::StatusLed, false).await.unwrap());
    assert_eq!(api.switch_state("FAKE0000001", 3), Some(false));
    let fixed_controls = fixed.quick_controls().unwrap();
    assert!(matches!(
        fixed_controls.set(QuickControl::StatusLed, true).await,
        Err(Error::NotSupported { .. })
    ));

    api.fail_controls("2009");
    assert!(maint.reboot().await.is_err());
}

#[tokio::test]
async fn tap_to_point_round_trip_gating_and_errors_through_host_and_sdk() {
    use camdeck_bridge_ezviz::api::fake::{FakeDevice, default_devices};

    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let root = tempfile::tempdir().unwrap();
    let (_provider, ptz, fixed) = signed_in(&api, root.path()).await;

    assert!(ptz.capabilities().ptz.is_some_and(|p| p.tap_to_point));
    assert!(fixed.capabilities().ptz.is_none());

    let p = ptz.ptz().expect("PTZ camera exposes Ptz trait");
    p.point(0.25, 0.75).await.unwrap();
    assert_eq!(api.ptz_points().len(), 1);
    let (serial, x, y) = &api.ptz_points()[0];
    assert_eq!(serial, "FAKE0000001");
    assert!((x - 0.25).abs() < 1e-6 && (y - 0.75).abs() < 1e-6);

    // Out-of-range / NaN coordinates are rejected by the host without calling the bridge.
    for (bx, by) in [(-0.1, 0.5), (1.1, 0.5), (0.5, f32::NAN)] {
        assert!(matches!(p.point(bx, by).await, Err(Error::Protocol(_))));
    }
    assert_eq!(api.ptz_points().len(), 1);

    // Vendor error propagates.
    api.fail_controls("2003");
    assert!(p.point(0.5, 0.5).await.is_err());

    // A PTZ camera with tap_to_point = false is refused by the host with NotSupported.
    let mut devs = default_devices();
    devs[0].tap_to_point = Some(false);
    let gated_fixture = FakeFixture {
        devices: Some(devs),
        ..FakeFixture::standard()
    };
    let gated_api = Arc::new(FakeApi::from_fixture(gated_fixture));
    let root2 = tempfile::tempdir().unwrap();
    let (_p2, gated_ptz, _fixed2) = signed_in(&gated_api, root2.path()).await;
    assert!(!gated_ptz.capabilities().ptz.unwrap().tap_to_point);
    assert!(matches!(
        gated_ptz.ptz().unwrap().point(0.5, 0.5).await,
        Err(Error::NotSupported { .. })
    ));
    assert!(gated_api.ptz_points().is_empty());
    let _ = FakeDevice::default();
}

#[tokio::test]
async fn detection_area_round_trips_and_writes_fail_safe() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let root = tempfile::tempdir().unwrap();
    let (_provider, ptz, fixed) = signed_in(&api, root.path()).await;

    // Only the camera that has an area advertises it.
    assert!(fixed.detection_area().is_none());
    assert!(!fixed.capabilities().controls.detection_area);
    let areas = ptz.detection_area().expect("the PTZ camera has an area");

    let now = areas.get().await.unwrap();
    assert_eq!((now.rows(), now.cols()), (18, 22));
    assert_eq!(now.active_count(), 18 * 22);

    // Clear the left half of the top row; the camera keeps exactly that.
    let mut want = now.clone();
    for col in 0..11 {
        want.set(0, col, false);
    }
    let got = areas.set(want.clone()).await.unwrap();
    assert_eq!(got, want);
    let stored = api.motion_area_state("FAKE0000001").unwrap();
    assert_eq!(stored.rows[0], (1 << 11) - 1, "left column is the high bit");
    assert_eq!(areas.get().await.unwrap(), want);

    // A grid of the wrong size or kind is refused and nothing is written.
    let writes = |api: &FakeApi| {
        api.calls()
            .iter()
            .filter(|c| matches!(c, FakeCall::SetMotionArea { .. }))
            .count()
    };
    let before = writes(&api);
    let small = DetectionArea::new(DetectionZone::Motion, 12, 16).unwrap();
    assert!(matches!(areas.set(small).await, Err(Error::Protocol(_))));
    let human = DetectionArea::new(DetectionZone::Human, 18, 22).unwrap();
    assert!(matches!(areas.set(human).await, Err(Error::Protocol(_))));
    assert_eq!(writes(&api), before);

    // The camera ignores the write: the original is written back and an error returned.
    api.ignore_area_writes();
    let mut other = want.clone();
    other.fill(false);
    assert!(areas.set(other).await.is_err());
    let calls = api.calls();
    let restores: Vec<_> = calls
        .iter()
        .filter_map(|c| match c {
            FakeCall::SetMotionArea { area, .. } => Some(area.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(restores.len(), before + 2);
    let canonical = stored
        .rows
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    assert_eq!(
        restores.last().unwrap(),
        &canonical,
        "the last write restores the original area"
    );

    // The camera ignores the write and the restore fails too: the error says so.
    let before = writes(&api);
    api.fail_area_writes_after(1);
    let mut other = want.clone();
    other.fill(false);
    let err = areas.set(other).await.unwrap_err();
    assert!(
        err.to_string().contains("restoring the old one failed"),
        "{err}"
    );
    assert_eq!(writes(&api), before + 2, "the restore was attempted");
    assert_eq!(
        api.motion_area_state("FAKE0000001").unwrap().rows,
        stored.rows
    );

    // A failing read means no write at all.
    let before = writes(&api);
    api.fail_controls("2003");
    assert!(areas.set(want).await.is_err());
    assert_eq!(writes(&api), before);

    // An unreadable area reaches the app with its reason as the vendor code (§8.1).
    api.fail_controls("area:maskTooWide");
    assert!(matches!(
        areas.get().await,
        Err(Error::Vendor { code, .. }) if code == "area:maskTooWide"
    ));
}

#[tokio::test]
async fn a_failed_re_read_after_an_area_write_restores_the_old_area() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let root = tempfile::tempdir().unwrap();
    let (_provider, ptz, _fixed) = signed_in(&api, root.path()).await;
    let areas = ptz.detection_area().expect("the PTZ camera has an area");
    let stored = api.motion_area_state("FAKE0000001").unwrap();
    let canonical = stored
        .rows
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let mut want = areas.get().await.unwrap();
    want.fill(false);

    // An unreadable re-read and a failing one both end with the old area written back.
    for code in ["area:maskCount", "2009"] {
        api.fail_area_reads_after(1, code);
        let err = areas.set(want.clone()).await.unwrap_err();
        assert!(err.to_string().contains("could not be read back"), "{err}");
        let last_write = api
            .calls()
            .iter()
            .rev()
            .find_map(|c| match c {
                FakeCall::SetMotionArea { area, .. } => Some(area.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            last_write, canonical,
            "{code}: the old area was written back"
        );
        assert_eq!(
            api.motion_area_state("FAKE0000001").unwrap().rows,
            stored.rows,
            "{code}"
        );
    }
}

/// A camera that keeps its area as base64 words is read, written and restored in that form:
/// one 4-byte big-endian word per row, the left column in bit 0.
#[tokio::test]
async fn a_base64_detection_area_round_trips_and_is_restored_in_its_own_form() {
    use base64::Engine as _;
    use camdeck_bridge_ezviz::api::AreaEncoding;

    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    api.pack_motion_area("FAKE0000001");
    let root = tempfile::tempdir().unwrap();
    let (_provider, ptz, _fixed) = signed_in(&api, root.path()).await;
    let areas = ptz.detection_area().expect("the PTZ camera has an area");
    // The vendor word of a row mask (left column in bit 21 of 22): cell j is bit j.
    let wire = |rows: &[u32]| {
        base64::engine::general_purpose::STANDARD.encode(
            rows.iter()
                .flat_map(|r| {
                    let mut word = 0u32;
                    for col in 0..22 {
                        if r >> (21 - col) & 1 == 1 {
                            word |= 1 << col;
                        }
                    }
                    word.to_be_bytes()
                })
                .collect::<Vec<u8>>(),
        )
    };

    let now = areas.get().await.unwrap();
    assert_eq!((now.rows(), now.cols(), now.active_count()), (18, 22, 396));

    // Clear the left half of the top row; the camera keeps exactly that.
    let mut want = now.clone();
    for col in 0..11 {
        want.set(0, col, false);
    }
    assert_eq!(areas.set(want.clone()).await.unwrap(), want);
    let stored = api.motion_area_state("FAKE0000001").unwrap();
    assert_eq!(stored.rows[0], (1 << 11) - 1);
    assert_eq!(stored.encoding, AreaEncoding::Packed);
    let written = |api: &FakeApi| {
        api.calls()
            .iter()
            .filter_map(|c| match c {
                FakeCall::SetMotionArea { area, .. } => Some(area.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(written(&api).last().unwrap(), &wire(&stored.rows));

    // The camera ignores a write: the old area goes back in the same form.
    api.ignore_area_writes();
    let mut other = want.clone();
    other.fill(false);
    assert!(areas.set(other).await.is_err());
    let writes = written(&api);
    assert_eq!(writes.len(), 3);
    assert_eq!(writes.last().unwrap(), &wire(&stored.rows));
    assert_ne!(writes[1], writes[2]);
}

#[tokio::test]
async fn unsupported_device_hides_and_refuses_image_flip() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let root = tempfile::tempdir().unwrap();
    let (_provider, _ptz, fixed) = signed_in(&api, root.path()).await;

    assert!(!fixed.capabilities().controls.image_flip);
    let before = api.calls().len();
    let controls = fixed.quick_controls().expect("privacy is flagged");
    assert!(matches!(
        controls.get(QuickControl::ImageFlip).await,
        Err(Error::NotSupported { .. })
    ));
    assert!(matches!(
        controls.set(QuickControl::ImageFlip, true).await,
        Err(Error::NotSupported { .. })
    ));
    assert_eq!(
        api.calls().len(),
        before,
        "host must reject unsupported ImageFlip before touching the cloud"
    );
}

#[tokio::test]
async fn iot_image_flip_does_not_fall_back_on_pagelist_error() {
    use camdeck_bridge_ezviz::api::IotFeatureTarget;
    use camdeck_bridge_ezviz::api::fake::default_devices;

    let mut devs = default_devices();
    let target = IotFeatureTarget {
        resource_id: "Video_1".into(),
        local_index: "1".into(),
    };
    devs[0].image_flip = true;
    devs[0].image_flip_iot = Some(false);
    devs[0].image_flip_iot_target = Some(target.clone());
    let fixture = FakeFixture {
        devices: Some(devs),
        ..FakeFixture::standard()
    };
    let api = Arc::new(FakeApi::from_fixture(fixture));
    let root = tempfile::tempdir().unwrap();
    let (_provider, ptz, _fixed) = signed_in(&api, root.path()).await;

    let controls = ptz.quick_controls().expect("quick controls");
    api.fail_optionals_once("2003");
    assert!(controls.set(QuickControl::ImageFlip, true).await.is_err());
    assert!(
        !api.calls()
            .iter()
            .any(|c| matches!(c, FakeCall::Flip { .. })),
        "transient pagelist error must not fall back to legacy Flip"
    );

    assert!(controls.set(QuickControl::ImageFlip, true).await.unwrap());
    assert!(api.calls().contains(&FakeCall::SetImageFlipIot {
        serial: "FAKE0000001".into(),
        enabled: true,
        target,
    }));
}

#[tokio::test]
async fn legacy_flip_reports_unverified_and_sends_request() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let root = tempfile::tempdir().unwrap();
    let (_provider, ptz, _fixed) = signed_in(&api, root.path()).await;

    let controls = ptz.quick_controls().expect("quick controls");
    // Fresh bridge: calling set(ImageFlip, false) must still send CENTER/mirror, not drop behind
    // an uninitialized flipped=false latch.
    assert!(!controls.set(QuickControl::ImageFlip, false).await.unwrap());
    let flips = api
        .calls()
        .iter()
        .filter(|c| matches!(c, FakeCall::Flip { .. }))
        .count();
    assert_eq!(flips, 1);
}
