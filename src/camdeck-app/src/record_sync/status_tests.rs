use std::collections::BTreeSet;

use camdeck_config::model::{AccountMeta, BridgeConfig, CameraConfig, Config};
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};

use super::*;

fn account(id: &str, refs: &[&str]) -> AccountMeta {
    AccountMeta {
        account_id: id.into(),
        display_name: Some(format!("{id} label")),
        credential_refs: refs.iter().map(|r| (*r).to_owned()).collect(),
    }
}

fn camera(id: &str, provider: &str) -> CameraConfig {
    CameraConfig::new(
        DeviceId::new(id),
        "Cam",
        ProviderId::new(provider),
        PresetKey::from("generic"),
        "",
    )
}

/// `ezviz` (on) with a signed-in account `a1` and a pulled shell `a2`, `imou` (off) with `b1`,
/// `fake` (on, no synced sign-ins) with `c1`.
fn config() -> Config {
    let mut cfg = Config::default();
    let bridge = |enabled, accounts| BridgeConfig { enabled, accounts };
    let ezviz = vec![account("a1", &["ref"]), account("a2", &[])];
    cfg.bridges.insert("ezviz".into(), bridge(true, ezviz));
    cfg.bridges
        .insert("imou".into(), bridge(false, vec![account("b1", &["ref"])]));
    cfg.bridges
        .insert("fake".into(), bridge(true, vec![account("c1", &["ref"])]));
    cfg
}

fn needs(id: &str, why: SignInWhy) -> ItemStatus {
    ItemStatus::NeedsSignIn {
        bridge: "ezviz".into(),
        account_id: id.into(),
        label: format!("{id} label"),
        why,
    }
}

#[test]
fn each_item_gets_one_status_with_its_reason() {
    let cfg = config();
    let unsynced = [UnsyncedSignIn {
        bridge: "ezviz".into(),
        account_id: "a1".into(),
        label: "a1 label".into(),
    }];
    let none = BTreeSet::new();
    let code: BTreeSet<(String, String)> = [("ezviz".to_owned(), "a2".to_owned())].into();
    let facts = |sync_passwords, unsynced, asking_code| Facts {
        cfg: &cfg,
        sync_passwords,
        unsynced,
        asking_code,
    };
    let on = facts(true, &[], &none);
    let off = facts(false, &[], &none);
    let a1 = account("a1", &["ref"]);
    let a2 = account("a2", &[]);
    let mut waiting = camera("lan:aa", "lan");
    waiting.needs_secret = true;
    let lan = camera("lan:bb", "lan");
    let cloud_a2 = camera("bridge:ezviz:C2", "bridge:ezviz");
    let mut cloud_a1 = camera("bridge:ezviz:C1", "bridge:ezviz");
    cloud_a1.username = Some("a1".into());

    let cases: Vec<(&str, ItemStatus, ItemStatus)> = vec![
        (
            "synced account",
            account_status(&on, "ezviz", &a1),
            ItemStatus::Synced,
        ),
        (
            "shell",
            account_status(&on, "ezviz", &a2),
            needs("a2", SignInWhy::NotHere),
        ),
        (
            "sign-in kept but not synced",
            account_status(&facts(true, &unsynced, &none), "ezviz", &a1),
            needs("a1", SignInWhy::NotSynced),
        ),
        (
            "code asked",
            account_status(&facts(true, &[], &code), "ezviz", &a2),
            ItemStatus::NeedsCode("ezviz".into()),
        ),
        (
            "code asked for another account",
            account_status(&facts(true, &[], &code), "ezviz", &a1),
            ItemStatus::Synced,
        ),
        (
            "switch off",
            account_status(&off, "ezviz", &a1),
            ItemStatus::NotShared,
        ),
        (
            "bridge off",
            account_status(&on, "imou", &account("b1", &["ref"])),
            ItemStatus::Unsupported(Unsupported::BridgeOff("imou".into())),
        ),
        (
            "bridge without synced sign-ins",
            account_status(&on, "fake", &account("c1", &["ref"])),
            ItemStatus::Unsupported(Unsupported::NoSyncedSignIn("fake".into())),
        ),
        (
            "LAN waiting",
            camera_status(&on, &waiting),
            ItemStatus::NeedsPassword,
        ),
        ("LAN", camera_status(&on, &lan), ItemStatus::Synced),
        (
            "LAN, switch off",
            camera_status(&off, &lan),
            ItemStatus::NotShared,
        ),
        (
            "cloud with no known account",
            camera_status(&on, &cloud_a2),
            ItemStatus::Unsupported(Unsupported::AccountUnknown),
        ),
        (
            "cloud of a1",
            camera_status(&on, &cloud_a1),
            ItemStatus::Synced,
        ),
        (
            "cloud on a bridge that is off",
            camera_status(&on, &camera("bridge:imou:X", "bridge:imou")),
            ItemStatus::Unsupported(Unsupported::BridgeOff("imou".into())),
        ),
        (
            "unknown provider",
            camera_status(&on, &camera("x:1", "onvif")),
            ItemStatus::Unsupported(Unsupported::UnknownProvider),
        ),
    ];
    for (name, got, want) in cases {
        assert_eq!(got, want, "{name}");
    }
}

#[test]
fn a_cloud_camera_takes_the_status_of_its_linked_account() {
    let mut cfg = config();
    let cam = camera("bridge:ezviz:C2", "bridge:ezviz");
    let link = CameraAccount {
        bridge: "ezviz".into(),
        account_id: "a2".into(),
    };
    cfg.camera_accounts.insert(cam.id.as_str().to_owned(), link);
    let none = BTreeSet::new();
    let f = Facts {
        cfg: &cfg,
        sync_passwords: true,
        unsynced: &[],
        asking_code: &none,
    };
    assert_eq!(camera_status(&f, &cam), needs("a2", SignInWhy::NotHere));
}

#[test]
fn the_file_accounts_replace_the_state_accounts() {
    let state = config();
    let mut inv = Inventory::default();
    let file = vec![account("a9", &[])];
    inv.bridges.insert(
        "ezviz".into(),
        BridgeConfig {
            enabled: true,
            accounts: file,
        },
    );
    let cfg = merged(state, &inv);
    assert_eq!(cfg.bridges["ezviz"].accounts[0].account_id, "a9");
    assert!(cfg.bridges["imou"].accounts.is_empty(), "the file has none");
}
