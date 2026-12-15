//! Pulled changes reach the app through its own messages.

use std::path::Path;

use camdeck_config::model::{AccountMeta, BridgeConfig, LanguagePref, Layout, ThemePref};
use camdeck_config::paths::DataDir;
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};

use super::*;
use crate::record_sync::bridge_login_store::UnsyncedSignIn;
use crate::record_sync::status::Inventory;
use crate::sync_flow::{Account, KeyOutcome};

fn cam(id: &str, name: &str) -> CameraConfig {
    CameraConfig::new(
        DeviceId::new(id),
        name,
        ProviderId::lan(),
        PresetKey::new("generic"),
        "192.0.2.10",
    )
}

/// Signed in with ready keys, a round running, holding `cfg`.
fn syncing(cfg: &Config) -> AppState {
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let mut st = AppState::new(&dir, cfg, Layout::default());
    update(
        &mut st,
        Msg::SyncRestored {
            available: true,
            account: Some(Account {
                email: "a@b.c".into(),
            }),
        },
    );
    update(&mut st, Msg::SyncKeysReady(Ok(KeyOutcome::Ready)));
    st
}

/// The changes that turn any config into `remote` for the synced fields.
fn changes_to(remote: &Config) -> Pulled {
    Pulled(
        mapper::items(remote)
            .into_iter()
            .map(|i| Change::Upsert {
                kind: i.kind,
                local_id: i.local_id,
                payload: i.payload,
            })
            .collect(),
        Base::unguarded(),
    )
}

fn saves(fx: &[Effect]) -> usize {
    fx.iter()
        .filter(|e| matches!(e, Effect::SaveConfig))
        .count()
}

#[test]
fn a_pulled_camera_opens_like_an_added_one_and_the_round_goes_on() {
    let mut st = syncing(&Config::default());
    let mut remote = Config::default();
    remote.camera.push(cam("lan:aa", "Front door"));
    remote.ui.theme = ThemePref::Light;
    let fx = update(&mut st, Msg::SyncPulled(Ok(changes_to(&remote))));
    let got = st.camera(&DeviceId::new("lan:aa")).expect("added");
    assert_eq!(got.name, "Front door");
    assert!(got.needs_secret, "the password never travels");
    assert_eq!(st.settings.theme, ThemePref::Light);
    assert!(fx.iter().any(|e| matches!(e, Effect::StartTile(_))));
    assert_eq!(saves(&fx), 1, "one save for the whole round");
    assert!(matches!(fx.last(), Some(Effect::SyncPushRecords)));
}

#[test]
fn a_remote_delete_removes_the_camera() {
    let mut local = Config::default();
    local.camera.push(cam("lan:aa", "Front door"));
    let mut st = syncing(&local);
    let fx = update(
        &mut st,
        Msg::SyncPulled(Ok(Pulled(
            vec![Change::Delete {
                kind: camdeck_sync::RecordKind::Camera,
                local_id: "lan:aa".into(),
            }],
            Base::unguarded(),
        ))),
    );
    assert!(st.camera(&DeviceId::new("lan:aa")).is_none());
    assert!(fx.iter().any(|e| matches!(e, Effect::StopTile(_))));
}

#[test]
fn a_group_move_does_not_reopen_the_camera() {
    let mut local = Config::default();
    local.camera.push(cam("lan:aa", "Front door"));
    let mut st = syncing(&local);
    let mut remote = local.clone();
    remote.camera[0].group = "Outside".into();
    let fx = update(&mut st, Msg::SyncPulled(Ok(changes_to(&remote))));
    assert_eq!(st.group(&DeviceId::new("lan:aa")), Some("Outside"));
    assert!(!fx.iter().any(|e| matches!(e, Effect::StopTile(_))));
    assert_eq!(saves(&fx), 1);
}

#[test]
fn a_rename_does_not_reopen_the_camera() {
    let mut local = Config::default();
    local.camera.push(cam("lan:aa", "Front door"));
    let mut st = syncing(&local);
    let mut remote = local.clone();
    remote.camera[0].name = "Gate".into();
    let fx = update(&mut st, Msg::SyncPulled(Ok(changes_to(&remote))));
    assert_eq!(
        st.camera(&DeviceId::new("lan:aa")).expect("kept").name,
        "Gate"
    );
    assert!(
        !fx.iter()
            .any(|e| matches!(e, Effect::StopTile(_) | Effect::StartTile(_))),
        "{fx:?}"
    );
    assert_eq!(saves(&fx), 1);

    // A rename together with a group move is still no reason to reopen it.
    remote.camera[0].name = "Gate 2".into();
    remote.camera[0].group = "Outside".into();
    let fx = update(&mut st, Msg::SyncPulled(Ok(changes_to(&remote))));
    assert_eq!(
        st.camera(&DeviceId::new("lan:aa")).expect("kept").name,
        "Gate 2"
    );
    assert!(!fx.iter().any(|e| matches!(e, Effect::StopTile(_))));
    assert_eq!(saves(&fx), 1);
}

#[test]
fn a_remote_language_switches_the_ui() {
    let mut st = syncing(&Config::default());
    let mut remote = Config::default();
    remote.ui.language = LanguagePref::Vi;
    update(&mut st, Msg::SyncPulled(Ok(changes_to(&remote))));
    assert_eq!(st.settings.language, LanguagePref::Vi);
    update(&mut st, Msg::SetLanguage(LanguagePref::En));
}

#[test]
fn nothing_new_goes_straight_to_the_push() {
    let mut st = syncing(&Config::default());
    let fx = update(
        &mut st,
        Msg::SyncPulled(Ok(Pulled(Vec::new(), Base::unguarded()))),
    );
    assert!(matches!(fx.as_slice(), [Effect::SyncPushRecords]));
}

#[test]
fn an_edit_made_while_the_pull_ran_is_not_overwritten() {
    let mut local = Config::default();
    local.camera.push(cam("lan:aa", "Front door"));
    local.camera.push(cam("lan:bb", "Garden"));
    let mut st = syncing(&local);
    let base = Base::of(&mapper::items(&local));
    let mut remote = local.clone();
    remote.camera[0].name = "Porch".into();
    remote.camera[1].name = "Yard".into();
    let Pulled(changes, _) = changes_to(&remote);

    // The user renames one camera before the pulled changes arrive.
    update(
        &mut st,
        Msg::EditCamera(CameraConfig {
            name: "Mine".into(),
            ..local.camera[0].clone()
        }),
    );
    update(&mut st, Msg::SyncPulled(Ok(Pulled(changes, base))));
    let name = |id: &str| st.camera(&DeviceId::new(id)).map(|c| c.name.clone());
    assert_eq!(name("lan:aa").as_deref(), Some("Mine"), "the edit stays");
    assert_eq!(name("lan:bb").as_deref(), Some("Yard"), "the rest applies");
}

#[test]
fn a_result_after_sign_out_is_dropped() {
    let mut st = syncing(&Config::default());
    update(&mut st, Msg::SyncSignOut { forget_data: false });
    let mut remote = Config::default();
    remote.camera.push(cam("lan:aa", "Front door"));
    assert!(update(&mut st, Msg::SyncPulled(Ok(changes_to(&remote)))).is_empty());
    assert!(st.cameras.is_empty());
    update(&mut st, Msg::SyncFinished(Ok(SyncReport::default())));
    assert!(!st.sync_auto.planned());
}

#[test]
fn a_pull_error_ends_the_round() {
    let mut st = syncing(&Config::default());
    update(&mut st, Msg::SyncPulled(Err(SyncError::Network)));
    assert_eq!(st.sync.status, SyncStatus::Failed(SyncError::Network));
    assert!(st.sync_auto.planned(), "offline retries by itself");
}

#[test]
fn the_timer_starts_the_next_round_after_a_good_one() {
    let mut st = syncing(&Config::default());
    update(&mut st, Msg::SyncFinished(Ok(SyncReport::default())));
    assert!(matches!(st.sync.status, SyncStatus::UpToDate(_)));
    update(&mut st, Msg::SyncSoon);
    let mut fired = Vec::new();
    for _ in 0..100 {
        fired.extend(update(&mut st, Msg::SyncTick));
        if !fired.is_empty() {
            break;
        }
    }
    assert!(matches!(fired.as_slice(), [Effect::SyncRun(_)]));
    assert_eq!(st.sync.status, SyncStatus::Syncing);
    assert!(
        update(&mut st, Msg::SyncTick).is_empty(),
        "one round at a time"
    );
}

#[test]
fn pulled_debug_hides_payloads() {
    let mut remote = Config::default();
    remote.camera.push(cam("lan:aa", "Front door"));
    let text = format!("{:?}", changes_to(&remote));
    assert!(!text.contains("Front door") && !text.contains("192.0.2.10"));
}

#[test]
fn a_cancelled_result_from_before_a_sign_out_leaves_the_new_round_alone() {
    let mut st = syncing(&Config::default());
    assert!(update(&mut st, Msg::SyncPulled(Err(SyncError::Cancelled))).is_empty());
    update(&mut st, Msg::SyncFinished(Err(SyncError::Cancelled)));
    assert_eq!(st.sync.status, SyncStatus::Syncing, "the new round goes on");
}

#[test]
fn a_pulled_new_host_forgets_the_password_before_the_camera_reopens() {
    let mut local = Config::default();
    local.camera.push(cam("lan:aa", "Front door"));
    let mut st = syncing(&local);
    let mut remote = local.clone();
    remote.camera[0].host = "198.51.100.7".into();
    let fx = update(&mut st, Msg::SyncPulled(Ok(changes_to(&remote))));
    let id = DeviceId::new("lan:aa");
    let at = |want: fn(&Effect) -> bool| fx.iter().position(want);
    let forget = at(|e| matches!(e, Effect::ForgetLanSecret(d) if d.as_str() == "lan:aa"));
    let save = at(|e| matches!(e, Effect::SaveConfig));
    let start = at(|e| matches!(e, Effect::StartTile(_)));
    assert!(
        forget.is_some() && forget < save && forget < start,
        "{fx:?}"
    );
    assert!(st.camera(&id).expect("kept").needs_secret);

    let mut renamed = remote.clone();
    renamed.camera[0].name = "Gate".into();
    let fx = update(&mut st, Msg::SyncPulled(Ok(changes_to(&renamed))));
    assert!(
        !fx.iter().any(|e| matches!(e, Effect::ForgetLanSecret(_))),
        "a rename keeps the password"
    );
}

/// Pulls `remote` into a state holding `local` and says whether the old password is dropped.
fn forgets(local: &Config, remote: &Config) -> bool {
    let mut st = syncing(local);
    let fx = update(&mut st, Msg::SyncPulled(Ok(changes_to(remote))));
    fx.iter()
        .any(|e| matches!(e, Effect::ForgetLanSecret(d) if d.as_str() == "lan:aa"))
}

#[test]
fn a_new_preset_forgets_the_password_too() {
    let mut local = Config::default();
    local.camera.push(cam("lan:aa", "Front door"));
    let mut remote = local.clone();
    remote.camera[0].preset = PresetKey::new("hikvision");
    assert!(forgets(&local, &remote));
}

#[test]
fn a_camera_still_asking_for_its_password_forgets_the_old_one_on_every_move() {
    // The first move left `needs_secret` set (and its delete may have failed); a second move
    // must not trust that the stored password is already gone.
    let mut local = Config::default();
    local.camera.push(cam("lan:aa", "Front door"));
    local.camera[0].needs_secret = true;
    let mut remote = local.clone();
    remote.camera[0].host = "198.51.100.7".into();
    assert!(forgets(&local, &remote));
    let mut remote = local.clone();
    remote.camera[0].preset = PresetKey::new("hikvision");
    assert!(forgets(&local, &remote));
    let mut renamed = local.clone();
    renamed.camera[0].name = "Gate".into();
    assert!(!forgets(&local, &renamed), "a rename moves nothing");
}

#[test]
fn the_marker_expects_what_the_app_really_keeps_of_a_messy_group() {
    // The app tidies a group name as it takes it; the marker must expect the tidy one, or a
    // stop after applying reads every pulled camera as edited here.
    let local = Config::default();
    let mut st = syncing(&local);
    let mut remote = Config::default();
    remote.camera.push(cam("lan:aa", "Front door"));
    remote.camera[0].group = "  Outside   yard ".into();
    let Pulled(changes, base) = changes_to(&remote);
    let expect = super::super::applying::expected(&local, &changes);
    update(&mut st, Msg::SyncPulled(Ok(Pulled(changes, base))));
    let kept = mapper::items(&st.to_config());
    assert_eq!(st.group(&DeviceId::new("lan:aa")), Some("Outside yard"));
    for e in &expect {
        let now = kept
            .iter()
            .find(|i| i.kind == e.kind && i.local_id == e.local_id)
            .map(|i| camdeck_sync::records::state::digest(&i.payload));
        assert_eq!(now, e.digest, "{:?} {}", e.kind, e.local_id);
    }
}

#[test]
fn a_cloud_camera_stuck_waiting_for_a_password_stops_waiting_after_a_round() {
    let mut cloud = cam("bridge:ezviz:C1", "Yard");
    cloud.provider = ProviderId::new("bridge:ezviz");
    cloud.needs_secret = true;
    let mut lan = cam("lan:aa", "Door");
    lan.needs_secret = true;
    let cfg = Config {
        camera: vec![cloud.clone(), lan.clone()],
        ..Config::default()
    };
    let mut st = syncing(&cfg);
    update(&mut st, Msg::SyncFinished(Ok(SyncReport::default())));
    assert!(
        !st.camera(&cloud.id).expect("kept").needs_secret,
        "ADR-0084 (b) 6"
    );
    assert!(
        st.camera(&lan.id).expect("kept").needs_secret,
        "a LAN camera still asks"
    );
}

#[test]
fn rounds_that_push_nothing_while_an_account_is_unsynced_flag_an_anomaly() {
    let mut st = syncing(&Config::default());
    st.unsynced_sign_ins = vec![UnsyncedSignIn {
        bridge: "ezviz".into(),
        account_id: "a1".into(),
        label: "Home".into(),
    }];
    // Its row says so only once the file is known, so only then do empty rounds count.
    let shell = AccountMeta {
        account_id: "a1".into(),
        display_name: Some("Home".into()),
        credential_refs: Vec::new(),
    };
    let bridge = BridgeConfig {
        enabled: true,
        accounts: vec![shell],
    };
    let inventory = Inventory {
        bridges: [("ezviz".to_owned(), bridge)].into(),
        ..Inventory::default()
    };
    let round = |st: &mut AppState, pushed| {
        st.sync.status = SyncStatus::Syncing;
        let report = SyncReport {
            pushed,
            ..SyncReport::default()
        };
        update(st, Msg::SyncFinished(Ok(report)));
    };
    for _ in 0..3 {
        round(&mut st, 0);
    }
    assert!(!st.sync_anomaly.flagged(), "no row says unsynced yet");
    st.sync_inventory = Some(inventory);
    for _ in 0..3 {
        round(&mut st, 0);
    }
    assert!(st.sync_anomaly.flagged(), "three empty rounds");
    round(&mut st, 1);
    assert!(!st.sync_anomaly.flagged(), "a push resets");
}
