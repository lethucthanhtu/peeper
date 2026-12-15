use super::*;
use camdeck_config::model::BridgeConfig;
use camdeck_core::ids::{PresetKey, ProviderId};
use camdeck_sync::records::{Row, SyncState, open::wanted};

use crate::record_sync::mapper::{self, CameraPayload, KINDS};

const LABEL: &str = "Nguyễn Văn An – nhà riêng (tài khoản chính)";

fn account(id: &str, name: Option<&str>, refs: &[&str]) -> AccountMeta {
    AccountMeta {
        account_id: id.to_owned(),
        display_name: name.map(str::to_owned),
        credential_refs: refs.iter().map(|r| (*r).to_owned()).collect(),
    }
}

fn with_accounts(bridge: &str, accounts: Vec<AccountMeta>) -> Config {
    let mut cfg = Config::default();
    cfg.bridges.insert(
        bridge.to_owned(),
        BridgeConfig {
            accounts,
            ..BridgeConfig::default()
        },
    );
    cfg
}

fn cloud_cam(id: &str) -> CameraConfig {
    CameraConfig::new(
        DeviceId::new(id),
        "Gate",
        ProviderId::new("bridge:ezviz"),
        PresetKey::new("generic"),
        "",
    )
}

fn upsert(kind: RecordKind, local_id: &str, payload: Vec<u8>) -> Change {
    Change::Upsert {
        kind,
        local_id: local_id.to_owned(),
        payload,
    }
}

fn account_change(bridge: &str, id: &str, label: &str) -> Change {
    let p = BridgeAccountPayload::of(bridge, &account(id, Some(label), &[]));
    upsert(
        RecordKind::BridgeAccount,
        &p.local_id(),
        serde_json::to_vec(&p).unwrap(),
    )
}

#[test]
fn a_full_label_round_trips() {
    let cfg = with_accounts("ezviz", vec![account("acc-1", Some(LABEL), &["k/1"])]);
    let items = items(&cfg);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].local_id, "bridge-account:ezviz:acc-1");
    let p = decode(&items[0].payload).unwrap();
    assert_eq!(p.label, LABEL);
    assert!(
        !String::from_utf8(items[0].payload.clone())
            .unwrap()
            .contains("k/1")
    );
}

#[test]
fn an_older_build_skips_the_rows_unread() {
    let row = Row {
        record_id: "r-1".to_owned(),
        kind: "bridge_account".to_owned(),
        hlc: "1".to_owned(),
        deleted: false,
        envelope: None,
    };
    let old_kinds = [RecordKind::Camera, RecordKind::Prefs];
    assert!(
        wanted(
            &SyncState::new("w".to_owned()),
            std::slice::from_ref(&row),
            &old_kinds
        )
        .is_empty()
    );
    assert_eq!(
        wanted(&SyncState::new("w".to_owned()), &[row], KINDS),
        ["r-1"]
    );
}

#[test]
fn an_older_build_reads_a_linked_camera() {
    #[derive(serde::Deserialize)]
    struct OldCamera {
        device_id: String,
    }
    let cfg = with_accounts("ezviz", vec![account("acc-1", None, &[])]);
    let cam = cloud_cam("bridge:ezviz:dev-1");
    let payload = CameraPayload {
        account: account_of(&cfg, &cam),
        ..CameraPayload::of(&cam)
    };
    let bytes = serde_json::to_vec(&payload).unwrap();
    assert!(
        String::from_utf8(bytes.clone())
            .unwrap()
            .contains("\"account\"")
    );
    let old: OldCamera = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(old.device_id, "bridge:ezviz:dev-1");
}

#[test]
fn a_pulled_account_becomes_a_shell_without_credentials() {
    let mut cfg = Config::default();
    assert_eq!(
        apply(&mut cfg, &[account_change("ezviz", "acc-1", LABEL)]),
        1
    );
    let shell = &cfg.bridges["ezviz"].accounts[0];
    assert_eq!(shell.account_id, "acc-1");
    assert_eq!(shell.display_name.as_deref(), Some(LABEL));
    assert!(shell.credential_refs.is_empty());
    assert_eq!(
        apply(&mut cfg, &[account_change("ezviz", "acc-1", LABEL)]),
        0
    );
}

#[test]
fn a_known_account_keeps_its_credentials() {
    let mut cfg = with_accounts("ezviz", vec![account("acc-1", Some("old"), &["k/1"])]);
    apply(&mut cfg, &[account_change("ezviz", "acc-1", LABEL)]);
    let a = &cfg.bridges["ezviz"].accounts[0];
    assert_eq!(
        (a.display_name.as_deref(), a.credential_refs.as_slice()),
        (Some(LABEL), &["k/1".to_owned()][..])
    );
}

#[test]
fn a_pulled_camera_keeps_its_account_link() {
    let source = with_accounts("ezviz", vec![account("acc-1", None, &[])]);
    let mut sending = source.clone();
    sending.camera.push(cloud_cam("bridge:ezviz:dev-1"));
    let item = mapper::items(&sending)
        .into_iter()
        .find(|i| i.kind == RecordKind::Camera)
        .unwrap();
    let mut cfg = Config::default();
    mapper::apply(
        &mut cfg,
        &[upsert(RecordKind::Camera, &item.local_id, item.payload)],
    );
    let link = &cfg.camera_accounts["bridge:ezviz:dev-1"];
    assert_eq!(
        (link.bridge.as_str(), link.account_id.as_str()),
        ("ezviz", "acc-1")
    );
    assert_eq!(account_of(&cfg, &cfg.camera[0]), Some(link.clone()));
}

#[test]
fn a_link_to_another_bridge_is_dropped() {
    let mut cam = CameraPayload::of(&cloud_cam("bridge:ezviz:dev-1"));
    cam.account = Some(CameraAccount {
        bridge: "imou".to_owned(),
        account_id: "acc-1".to_owned(),
    });
    let change = upsert(
        RecordKind::Camera,
        "bridge:ezviz:dev-1",
        serde_json::to_vec(&cam).unwrap(),
    );
    let mut cfg = Config::default();
    mapper::apply(&mut cfg, &[change]);
    assert_eq!(cfg.camera.len(), 1);
    assert!(cfg.camera_accounts.is_empty());
}

#[test]
fn a_push_holds_one_record_per_account() {
    let mut cfg = with_accounts(
        "ezviz",
        vec![
            account("acc-1", None, &["k/1"]),
            account("acc-2", Some(LABEL), &[]),
        ],
    );
    cfg.bridges.insert(
        "imou".to_owned(),
        BridgeConfig {
            accounts: vec![account("acc-3", None, &["k/3"])],
            ..BridgeConfig::default()
        },
    );
    let mut ids: Vec<_> = mapper::items(&cfg)
        .into_iter()
        .filter(|i| i.kind == RecordKind::BridgeAccount)
        .map(|i| i.local_id)
        .collect();
    ids.sort();
    assert_eq!(
        ids,
        [
            "bridge-account:ezviz:acc-1",
            "bridge-account:ezviz:acc-2",
            "bridge-account:imou:acc-3"
        ]
    );
}

#[test]
fn a_pulled_delete_drops_shells_only() {
    let mut cfg = with_accounts(
        "ezviz",
        vec![
            account("shell", None, &[]),
            account("signed", None, &["k/1"]),
        ],
    );
    let delete = |id: &str| Change::Delete {
        kind: RecordKind::BridgeAccount,
        local_id: local_id("ezviz", id),
    };
    assert_eq!(apply(&mut cfg, &[delete("shell"), delete("signed")]), 1);
    let left: Vec<_> = cfg.bridges["ezviz"]
        .accounts
        .iter()
        .map(|a| a.account_id.as_str())
        .collect();
    assert_eq!(left, ["signed"]);
}

#[test]
fn a_kept_link_survives_a_second_account() {
    let mut cfg = with_accounts("ezviz", vec![account("acc-1", None, &[])]);
    cfg.camera.push(cloud_cam("bridge:ezviz:dev-1"));
    assert_eq!(keep_links(&mut cfg), 1);
    apply(&mut cfg, &[account_change("ezviz", "acc-2", LABEL)]);
    let link = account_of(&cfg, &cfg.camera[0]).unwrap();
    assert_eq!(link.account_id, "acc-1");
    assert_eq!(keep_links(&mut cfg), 0);
}

#[test]
fn the_edit_guard_ignores_links_kept_in_the_file() {
    let mut state = with_accounts("ezviz", vec![account("acc-1", None, &[])]);
    state.camera.push(cloud_cam("bridge:ezviz:dev-1"));
    let mut file = state.clone();
    keep_links(&mut file);
    assert_ne!(
        mapper::items(&state)[0].payload,
        mapper::items(&Config {
            bridges: Default::default(),
            ..state.clone()
        })[0]
            .payload
    );
    let payloads = |c: &Config| -> Vec<_> {
        mapper::edit_items(c)
            .into_iter()
            .map(|i| i.payload)
            .collect()
    };
    assert_eq!(payloads(&state), payloads(&file));
    assert!(
        mapper::edit_items(&file)
            .iter()
            .all(|i| i.kind != RecordKind::BridgeAccount)
    );
}

#[test]
fn an_empty_label_is_refused() {
    let p = BridgeAccountPayload {
        label: String::new(),
        ..BridgeAccountPayload::of("ezviz", &account("acc-1", None, &[]))
    };
    assert_eq!(decode(&serde_json::to_vec(&p).unwrap()), None);
}
