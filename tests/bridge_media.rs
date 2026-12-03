//! Owner: T20b. Integration tests: bridge_media.
//!
//! The fake bridge hands out MediaMTX URLs; the app's opener and health mapping feed a real
//! tile runner, which must reach Live and keep playing while the bridge process restarts.
#![forbid(unsafe_code)]

mod support;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use camdeck_app::wiring::{TileDevice, health_watch, opener_for};
use camdeck_bridge::host::job::JobSpawner;
use camdeck_bridge::host::manifest::{Manifest, load_manifest};
use camdeck_bridge::host::provider::{BridgeAccounts, BridgeProvider, InMemoryBridgeAccounts};
use camdeck_bridge::host::supervisor::{
    AccountReplay, BridgeState, Supervisor, SupervisorHandle, SupervisorTuning,
};
use camdeck_core::caps::{DecodeMode, StreamId};
use camdeck_core::error::Error;
use camdeck_core::frame::{FrameSlot, RepaintFn, TileSize};
use camdeck_core::ids::{DeviceId, SessionId};
use camdeck_core::secret::{InMemorySecretStore, SecretStore, SecretString};
use camdeck_core::traits::{BoxFuture, Device, Provider, SourceOpener, StreamSession};
use camdeck_media::d3d::D3d11Factory;
use camdeck_media::device_manager::DeviceManager;
use camdeck_media::path::env_forces_cpu;
use camdeck_media::runner::{TileHandle, TileRunner};
use camdeck_media::session::StateKind;
use tempfile::{TempDir, tempdir};

use support::mediamtx::{Fixture, MediaMtx};

const WAIT: Duration = Duration::from_secs(20);
const TILE: TileSize = TileSize { w: 640, h: 360 };
const CAM: &str = "bridge:fake:CAM-0001";

/// Copies the fake bridge into `<root>/fake` with its manifest and loads it.
fn fake_manifest(root: &Path) -> Manifest {
    let dir = root.join("fake");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(
        support::bin_path("camdeck-bridge-fake"),
        dir.join("camdeck-bridge-fake.exe"),
    )
    .unwrap();
    std::fs::write(
        dir.join("bridge.toml"),
        "id = \"fake\"\nname = \"Fake\"\nversion = \"1.0.0\"\n\
         protocol = { min = \"1.0\", max = \"1.0\" }\n\
         exec = \"camdeck-bridge-fake.exe\"\nbrands = [\"Fake\"]\nmemory_limit_mb = 128\n",
    )
    .unwrap();
    load_manifest(&dir).unwrap()
}

/// A copy of `fake-account.json` whose stream URLs point at this test's MediaMTX.
fn write_fixture(root: &Path, mtx: &MediaMtx) -> std::path::PathBuf {
    let json = serde_json::json!({
        "accountId": "acc-1",
        "fields": {"username": "fake-user", "password": "FAKE-PASSWORD"},
        "streams": {
            "CAM-0001": {"main": mtx.url("fake1-main"), "sub": mtx.url("fake1-sub")}
        }
    });
    let path = root.join("fake-account.json");
    std::fs::write(&path, json.to_string()).unwrap();
    path
}

/// Replays one saved account whose token the fake bridge accepts.
struct SavedAccount;

impl AccountReplay for SavedAccount {
    fn accounts(&self) -> Vec<(String, BTreeMap<String, SecretString>)> {
        let creds = BTreeMap::from([(
            "token".to_owned(),
            SecretString::from("FAKE-TOKEN".to_owned()),
        )]);
        vec![("acc-1".to_owned(), creds)]
    }
}

/// Looks the device up from its provider on the first open, as a cloud tile restored at launch
/// does: the bridge lists no devices until its accounts have connected.
struct LookupOpener {
    dev: Arc<TileDevice>,
}

impl SourceOpener for LookupOpener {
    fn open(&self) -> BoxFuture<'_, Result<StreamSession, Error>> {
        Box::pin(async move {
            let dev = self.dev.get().await?;
            opener_for(dev, StreamId::Main).open().await
        })
    }

    fn close<'a>(&'a self, session: &'a SessionId) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Some(dev) = self.dev.cached() {
                opener_for(dev, StreamId::Main).close(session).await;
            }
        })
    }
}

struct Rig {
    sup: SupervisorHandle,
    provider: Arc<BridgeProvider>,
    tile: TileHandle,
    slot: Arc<FrameSlot>,
    _mtx: MediaMtx,
    _home: TempDir,
}

impl Rig {
    /// A rig whose tile opens once the bridge runs and lists the camera.
    /// `None` when MediaMTX or its fixtures are not installed.
    async fn start(extra: &[&str]) -> Option<Rig> {
        Rig::build(extra, false).await
    }

    /// A rig like the app at launch: the bridge replays a saved account and the tile is spawned
    /// at once, before the bridge is up or lists any camera.
    async fn launch(extra: &[&str]) -> Option<Rig> {
        Rig::build(extra, true).await
    }

    async fn build(extra: &[&str], at_launch: bool) -> Option<Rig> {
        let mtx = MediaMtx::start(
            &[
                ("fake1-main", Fixture::H264_720p),
                ("fake1-sub", Fixture::H264_720p),
            ],
            None,
        )?;
        let home = tempdir().unwrap();
        let fixture = write_fixture(home.path(), &mtx);
        let mut extra_args = vec![
            "--fake".to_owned(),
            "--fixture".to_owned(),
            fixture.display().to_string(),
        ];
        extra_args.extend(extra.iter().map(|s| (*s).to_owned()));

        let store = Arc::new(InMemorySecretStore::new());
        let accounts = Arc::new(InMemoryBridgeAccounts::new());
        let replay: Arc<dyn AccountReplay> = if at_launch {
            Arc::new(SavedAccount)
        } else {
            Arc::new(BridgeAccounts::new(
                "fake".to_owned(),
                store.clone(),
                accounts.clone(),
            ))
        };
        let sup = Supervisor::start(
            fake_manifest(home.path()),
            home.path().join("data"),
            Arc::new(JobSpawner::default()),
            replay,
            home.path().join("logs"),
            SupervisorTuning {
                rand_unit: || 0.0,
                extra_args,
                ..SupervisorTuning::default()
            },
        );
        let provider = Arc::new(BridgeProvider::new(
            sup.clone(),
            "fake".to_owned(),
            store.clone(),
            accounts,
            None,
        ));
        let opener: Arc<dyn SourceOpener> = if at_launch {
            Arc::new(LookupOpener {
                dev: TileDevice::lazy(
                    DeviceId::new(CAM.to_owned()),
                    provider.clone() as Arc<dyn Provider>,
                ),
            })
        } else {
            tokio::time::timeout(
                WAIT,
                sup.state().wait_for(|s| matches!(s, BridgeState::Running)),
            )
            .await
            .expect("bridge reaches Running")
            .expect("state channel open");
            let device: Arc<dyn Device> = provider
                .devices()
                .await
                .expect("devices")
                .into_iter()
                .find(|d| d.id().as_str() == CAM)
                .expect("fake camera listed");
            opener_for(device, StreamId::Main)
        };

        let env_cpu = env_forces_cpu();
        let gpu = (!env_cpu).then(|| DeviceManager::new(Arc::new(D3d11Factory::new())));
        let slot = Arc::new(FrameSlot::default());
        let repaint: RepaintFn = Arc::new(|| {});
        let secrets: Arc<dyn SecretStore> = store;
        let tile = TileRunner::spawn(
            opener,
            secrets,
            health_watch(&tokio::runtime::Handle::current(), sup.state(), sup.ready()),
            gpu,
            DecodeMode::Auto,
            env_cpu,
            provider.subscribe(),
            None,
            slot.clone(),
            repaint,
        );
        tile.set_visible(true);
        tile.set_target(TILE);
        Some(Rig {
            sup,
            provider,
            tile,
            slot,
            _mtx: mtx,
            _home: home,
        })
    }

    async fn wait_live(&self) {
        let mut state = self.tile.state();
        tokio::time::timeout(WAIT, state.wait_for(|v| v.state == StateKind::Live))
            .await
            .expect("tile reaches Live")
            .expect("tile state channel open");
    }

    /// Waits until a decoded frame arrives in the slot.
    async fn wait_frame(&self, within: Duration) {
        let deadline = Instant::now() + within;
        loop {
            if self.slot.take().is_some() {
                return;
            }
            assert!(Instant::now() < deadline, "no frame within {within:?}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    async fn shutdown(self) {
        self.tile.close();
        drop(self.provider);
        self.sup.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn bridge_stream_plays() {
    let Some(rig) = Rig::start(&[]).await else {
        eprintln!("skipped: MediaMTX is not available");
        return;
    };
    rig.wait_live().await;
    rig.wait_frame(Duration::from_secs(5)).await;
    let view = rig.tile.state().borrow().clone();
    assert_eq!(view.stream, StreamId::Main);
    rig.shutdown().await;
}

/// At launch a cloud tile is restored before its bridge has connected the saved account. It
/// must wait in "Connecting" and open once, never showing a failed attempt (ADR-0023).
#[tokio::test(flavor = "multi_thread")]
async fn tile_restored_at_launch_connects_on_the_first_attempt() {
    let Some(rig) = Rig::launch(&["--connect-delay-ms", "1500"]).await else {
        eprintln!("skipped: MediaMTX is not available");
        return;
    };
    let mut state = rig.tile.state();
    let seen = tokio::time::timeout(WAIT, async {
        let mut seen = Vec::new();
        loop {
            let view = state.borrow_and_update().clone();
            let live = view.state == StateKind::Live;
            seen.push(view);
            if live {
                return seen;
            }
            state.changed().await.expect("tile state channel open");
        }
    })
    .await
    .expect("tile reaches Live");
    assert!(
        seen.iter()
            .all(|v| matches!(v.state, StateKind::Opening | StateKind::Live) && v.hint.is_none()),
        "tile showed a failed attempt: {seen:?}"
    );
    rig.wait_frame(Duration::from_secs(5)).await;
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn live_tile_survives_bridge_restart() {
    let Some(rig) = Rig::start(&["--crash-after", "8"]).await else {
        eprintln!("skipped: MediaMTX is not available");
        return;
    };
    rig.wait_live().await;
    rig.wait_frame(Duration::from_secs(5)).await;

    // Keep the bridge busy until it crashes, then wait for the supervisor to bring it back.
    let mut transitions = rig.sup.state();
    let crashed = tokio::time::timeout(WAIT, async {
        loop {
            if !matches!(*transitions.borrow_and_update(), BridgeState::Running) {
                return;
            }
            let _ = rig.provider.devices().await;
            tokio::select! {
                _ = transitions.changed() => {}
                _ = tokio::time::sleep(Duration::from_millis(50)) => {}
            }
        }
    })
    .await;
    assert!(crashed.is_ok(), "bridge never left Running");
    tokio::time::timeout(
        WAIT,
        rig.sup
            .state()
            .wait_for(|s| matches!(s, BridgeState::Running)),
    )
    .await
    .expect("bridge restarts")
    .expect("state channel open");

    // The RTSP session goes straight to MediaMTX, so the tile never stopped playing.
    assert_eq!(rig.tile.state().borrow().state, StateKind::Live);
    rig.wait_frame(Duration::from_secs(2)).await;
    rig.wait_frame(Duration::from_secs(2)).await;
    assert_eq!(rig.tile.state().borrow().state, StateKind::Live);
    rig.shutdown().await;
}

/// The bridges dialog shows the fields of a `user_input` step: starting a login through the
/// app's effects must leave that step in the runtime's shared `login_steps` map.
#[test]
fn login_step_reaches_the_bridges_dialog() {
    use camdeck_app::state::{AppState, Effect};
    use camdeck_app::wiring::{Runtime, apply};
    use camdeck_bridge::proto::methods::LoginStep;
    use camdeck_config::model::{BridgeConfig, Config};
    use camdeck_config::paths::DataDir;
    use camdeck_config::store::ConfigStore;
    use camdeck_lan::provider::LanProvider;

    let tokio = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let home = tempdir().unwrap();
    let bridges_root = home.path().join("bridges");
    fake_manifest(&bridges_root);
    let dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let lan = Arc::new(LanProvider::new(store.clone(), None));
    let mut rt = Runtime::new(
        tokio.handle().clone(),
        Arc::new(ConfigStore::new(dir.clone())),
        store,
        lan,
        bridges_root,
    );
    rt.bridge_args = vec!["--fake".into()];
    let mut config = Config::default();
    config.bridges.insert(
        "fake".into(),
        BridgeConfig {
            enabled: true,
            accounts: Vec::new(),
        },
    );
    let state = AppState::new(&dir, &config, Default::default());
    rt.start_bridges(&state);

    let running = rt.bridge_states();
    let deadline = Instant::now() + WAIT;
    while running("fake") != Some(BridgeState::Running) {
        assert!(Instant::now() < deadline, "fake bridge never ran");
        std::thread::sleep(Duration::from_millis(50));
    }
    apply(Effect::BridgeLoginStart("fake".into()), &state, &mut rt);
    let step = loop {
        if let Some(step) = rt.login_steps.lock().unwrap().get("fake").cloned() {
            break step;
        }
        assert!(Instant::now() < deadline, "no user_input step");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(matches!(step, LoginStep::UserInput { fields, .. } if !fields.is_empty()));
    rt.shutdown();
}
