//! A cloud account and its cameras reach a second PC through the complete record round.

use camdeck_config::model::{AccountMeta, BridgeConfig};
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};

use super::*;
use crate::record_sync::bridge_login::{login_ref, pending_replays};

const ACCOUNT: &str = "fake-ezviz-account";

fn cloud_camera() -> CameraConfig {
    CameraConfig::new(
        DeviceId::new("bridge:ezviz:C1"),
        "Fake cloud camera",
        ProviderId::new("bridge:ezviz"),
        PresetKey::new("ezviz"),
        "cloud",
    )
}

fn cloud_account(pc: &mut Pc, refs: Vec<String>) {
    pc.cfg.sync.sync_passwords = true;
    pc.cfg.bridges.insert(
        "ezviz".into(),
        BridgeConfig {
            enabled: true,
            accounts: vec![AccountMeta {
                account_id: ACCOUNT.into(),
                display_name: Some("fake-user".into()),
                credential_refs: refs,
            }],
        },
    );
}

fn keep_sign_in(pc: &Pc) {
    for (field, value) in [
        ("account", "fake-user"),
        ("password", "FAKE-PASSWORD"),
        ("region", ""),
    ] {
        pc.passwords
            .set(
                &login_ref("ezviz", ACCOUNT, field),
                &SecretString::from(value),
            )
            .expect("set fake sign-in");
    }
}

fn sync(pc: &mut Pc) -> SyncReport {
    let report = pc.round().expect("record round");
    for camera in &mut pc.cfg.camera {
        camera.needs_secret &= !report.passwords.iter().any(|id| id == camera.id.as_str());
    }
    report
}

fn second_pc(mock: &Arc<MockSupabase>) -> Pc {
    let second = pc(mock);
    assert_eq!(second.keys.prepare(&account()), Ok(KeyOutcome::Ready));
    second
}

#[test]
fn a_second_pc_replays_a_pulled_cloud_account_and_its_camera_does_not_wait_for_a_secret() {
    let mock = Arc::new(MockSupabase::new());
    let (mut first, _) = first_pc(&mock, EscrowMode::Easy);
    cloud_account(&mut first, vec!["fake-vendor-token".into()]);
    first.cfg.camera.push(cloud_camera());
    keep_sign_in(&first);
    sync(&mut first);

    let mut second = second_pc(&mock);
    let report = sync(&mut second);
    let camera = second
        .cfg
        .camera
        .iter()
        .find(|camera| camera.id.as_str() == "bridge:ezviz:C1")
        .expect("pulled cloud camera");
    assert!(
        !camera.needs_secret,
        "a cloud camera never asks for a LAN password"
    );
    assert!(report.passwords.is_empty());

    let replay = second.records.pending_replays(&second.cfg);
    assert_eq!(
        replay.len(),
        1,
        "the bridge must automatically sign in once"
    );
    assert_eq!(replay[0].bridge, "ezviz");
    assert_eq!(replay[0].account, ACCOUNT);
}

#[test]
fn an_older_listed_only_cloud_account_is_still_replayed_after_upgrade() {
    let mut cfg = Config::default();
    cfg.sync.sync_passwords = true;
    cfg.bridges.insert(
        "ezviz".into(),
        BridgeConfig {
            enabled: true,
            accounts: vec![AccountMeta {
                account_id: ACCOUNT.into(),
                display_name: Some("fake-user".into()),
                credential_refs: Vec::new(),
            }],
        },
    );
    let pulled = vec![crate::record_sync::bridge_login::PulledLogin {
        bridge: "ezviz".into(),
        account: ACCOUNT.into(),
        label: "fake-user".into(),
    }];

    assert_eq!(pending_replays(&cfg, &pulled), pulled);
}

#[test]
fn a_lan_camera_on_the_second_pc_still_waits_for_its_own_password() {
    let mock = Arc::new(MockSupabase::new());
    let (_first, _) = first_pc(&mock, EscrowMode::Easy);
    let mut second = second_pc(&mock);

    sync(&mut second);

    assert_eq!(
        second.need_password(),
        2,
        "the pulled LAN cameras still need their passwords"
    );
}
