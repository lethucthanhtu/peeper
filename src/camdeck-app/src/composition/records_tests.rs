//! A record round reads the cloud accounts from the config file, where bridges save them.

use std::path::Path;
use std::sync::mpsc;

use camdeck_config::model::{AccountMeta, BridgeConfig, Config, Layout};
use camdeck_config::paths::DataDir;
use camdeck_config::store::ConfigStore;
use camdeck_core::secret::InMemorySecretStore;
use camdeck_sync::records::merge::Change;

use super::*;
use crate::record_sync::guard::Base;
use crate::record_sync::runner::RecordSync;
use crate::sync_flow::{SyncError, SyncReport};

/// Hands the config of every push to the test.
struct Spy(mpsc::Sender<Config>);

impl RecordSync for Spy {
    fn pull(&self, _: &Config) -> Result<(Vec<Change>, Base), SyncError> {
        Err(SyncError::Unavailable)
    }
    fn push(&self, cfg: &Config) -> Result<SyncReport, SyncError> {
        let _ = self.0.send(cfg.clone());
        Err(SyncError::Unavailable)
    }
    fn dirty(&self, _: &Config) -> bool {
        false
    }
    fn cancel(&self) {}
    fn forget(&self) {}
}

#[test]
fn an_account_saved_to_the_file_after_start_is_in_the_next_push() {
    let home = tempfile::tempdir().expect("home");
    let dir = DataDir::resolve(
        Some(home.path().join("data").into()),
        Path::new("E:\\unused"),
    );
    let tokio = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("tokio");
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let state = AppState::new(&dir, &Config::default(), Layout::default());
    let mut rt = Runtime::new(
        tokio.handle().clone(),
        Arc::new(ConfigStore::new(dir)),
        store.clone(),
        Arc::new(LanProvider::new(store, None)),
        home.path().join("bridges"),
    );
    let (tx, pushed) = mpsc::channel();
    rt.records = Arc::new(Spy(tx));
    let account = AccountMeta {
        account_id: "acc-1".into(),
        display_name: None,
        credential_refs: Vec::new(),
    };
    let bridge = BridgeConfig {
        enabled: true,
        accounts: vec![account],
    };
    // A sign-in saves the account straight to the file; the state does not list it.
    let saved = rt.config.modify_config(|c| {
        c.bridges.insert("ezviz".into(), bridge);
    });
    saved.expect("save");
    push(&state, &rt);
    let cfg = pushed.recv_timeout(Duration::from_secs(10)).expect("push");
    let accounts = cfg.bridges.get("ezviz").map(|b| b.accounts.len());
    assert_eq!(accounts, Some(1), "the account on disk is pushed");
}

#[test]
fn a_round_takes_the_camera_links_of_the_file_for_cameras_it_has() {
    use camdeck_config::model::CameraAccount;
    let link = |id: &str| CameraAccount {
        bridge: "ezviz".to_owned(),
        account_id: id.to_owned(),
    };
    let mut disk = Config::default();
    disk.camera_accounts
        .insert("bridge:ezviz:kept".to_owned(), link("acc-1"));
    disk.camera_accounts
        .insert("bridge:ezviz:gone".to_owned(), link("acc-2"));
    let mut cfg = Config::default();
    cfg.camera.push(camdeck_config::model::CameraConfig::new(
        DeviceId::new("bridge:ezviz:kept"),
        "Gate",
        camdeck_core::ids::ProviderId::new("bridge:ezviz"),
        camdeck_core::ids::PresetKey::new("generic"),
        "",
    ));
    let synced = with_disk_accounts(cfg, &disk);
    assert_eq!(
        synced.camera_accounts.keys().collect::<Vec<_>>(),
        ["bridge:ezviz:kept"]
    );
}

#[test]
fn deleting_synced_data_removes_pulled_camera_codes() {
    use camdeck_bridge::host::provider::device_key_ref;
    use camdeck_config::model::CameraConfig;
    use camdeck_core::ids::{PresetKey, ProviderId};

    use crate::record_sync::device_key::{self, DeviceKeyPayload};
    use crate::record_sync::secret::SecretValue;

    let home = tempfile::tempdir().expect("home");
    let dir = DataDir::resolve(Some(home.path().into()), Path::new("E:\\unused"));
    let tokio = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("tokio");
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let rt = Runtime::new(
        tokio.handle().clone(),
        Arc::new(ConfigStore::new(dir)),
        store.clone(),
        Arc::new(LanProvider::new(store.clone(), None)),
        home.path().join("bridges"),
    );
    let cam = DeviceId::new("bridge:ezviz:FAKESER1");
    let mut cfg = Config::default();
    let (provider, preset) = (ProviderId::new("bridge:ezviz"), PresetKey::new("generic"));
    cfg.camera
        .push(CameraConfig::new(cam.clone(), "Gate", provider, preset, ""));
    let account = AccountMeta {
        account_id: "ezv-0123456789ab".into(),
        display_name: None,
        credential_refs: Vec::new(),
    };
    let accounts = vec![account];
    cfg.bridges.insert(
        "ezviz".into(),
        BridgeConfig {
            enabled: true,
            accounts,
        },
    );
    let value = SecretValue::new("FAKE-CODE-1").expect("value");
    let p = DeviceKeyPayload::of(&cam, "00ff", value);
    assert!(device_key::apply(&*store, &cfg, &p.local_id(), &p.encode()));
    assert!(store.get(&device_key_ref(&cam)).is_ok());
    forget(&rt);
    assert!(
        store.get(&device_key_ref(&cam)).is_err(),
        "the pulled code is gone"
    );
}
