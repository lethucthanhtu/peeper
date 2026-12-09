//! Integration tests: end-to-end secret sentinel.
//!
//! Drives the real app wiring (reducer + effects + logging) through every path that handles
//! a secret, using the fake sentinel as the secret, then greps every file under the data
//! directory for it. Any hit is a leak.
#![forbid(unsafe_code)]

mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use camdeck_app::state::{AccountOp, AppState, Msg, update};
use camdeck_app::wiring::{Runtime, apply};
use camdeck_bridge::host::supervisor::BridgeState;
use camdeck_config::import::{find_studio_profile, import_profile};
use camdeck_config::import_done::ImportDone;
use camdeck_config::model::{CameraConfig, Config, Layout};
use camdeck_config::paths::DataDir;
use camdeck_config::store::ConfigStore;
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
use camdeck_core::secret::{InMemorySecretStore, SecretStore};
use camdeck_core::traits::{DeviceSpec, Provider};
use camdeck_lan::provider::LanProvider;
use camdeck_media::session::StateKind;
use secrecy::SecretString;
use support::mediamtx::{Fixture, MediaMtx};

const SENTINEL: &str = "SENTINEL-7f3a9c-DO-NOT-LEAK";
const WAIT: Duration = Duration::from_secs(30);

fn secret() -> SecretString {
    SecretString::from(SENTINEL.to_owned())
}

/// The app's reducer and effect executor, driven by hand instead of by egui.
struct App {
    state: AppState,
    rt: Runtime,
    seen: Vec<Msg>,
}

impl App {
    fn send(&mut self, msg: Msg) {
        for fx in update(&mut self.state, msg) {
            apply(fx, &self.state, &mut self.rt);
        }
    }

    /// Feeds background results back through the reducer, as `CamDeckApp::ui` does.
    fn pump(&mut self) {
        for msg in self.rt.drain_msgs() {
            let close = matches!(msg, Msg::CloseDialog);
            self.send(msg);
            if close {
                self.seen.push(Msg::CloseDialog);
            }
        }
    }

    fn tile_state(&self, id: &DeviceId) -> Option<StateKind> {
        self.rt
            .tiles
            .handles
            .get(id)
            .map(|h| h.state().borrow().state)
    }

    /// Pumps until `f` holds or `WAIT` passes.
    fn wait(&mut self, mut f: impl FnMut(&App) -> bool) -> bool {
        let deadline = Instant::now() + WAIT;
        while Instant::now() < deadline {
            self.pump();
            if f(self) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        f(self)
    }
}

/// `stored` says whether the provider holds its password; otherwise the camera asks for one.
fn lan_camera(
    id: DeviceId,
    name: &str,
    port: u16,
    user: Option<&str>,
    stored: bool,
) -> CameraConfig {
    let mut c = CameraConfig::new(
        id,
        name,
        ProviderId::from("lan"),
        PresetKey::from("generic"),
        "127.0.0.1",
    );
    c.rtsp_port = port;
    c.username = user.map(str::to_owned);
    c.main_path = Some("/cam".into());
    c.sub_path = Some("/cam".into());
    c.needs_secret = !stored;
    c
}

/// Copies the fake bridge into `<root>/fake` with its manifest.
fn install_fake_bridge(root: &Path) {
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
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        if e.file_type().unwrap().is_file() {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

/// Every file under `root`, recursively.
fn files(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(root) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else {
            out.push(p);
        }
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn sentinel_never_reaches_disk() {
    let home = support::temp_home();
    let outside = support::temp_home();
    let exe_dir = support::bin_path("peeper").parent().unwrap().to_path_buf();
    let dir = DataDir::resolve(Some(home.path().as_os_str().to_owned()), &exe_dir);
    let guard = camdeck_app::logging::init(&dir, Some("trace"));

    let tokio = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let lan = Arc::new(LanProvider::new(store.clone(), None));
    let bridges_root = outside.path().join("bridges");
    let mut rt = Runtime::new(
        tokio.handle().clone(),
        Arc::new(ConfigStore::new(dir.clone())),
        store.clone(),
        lan.clone(),
        bridges_root.clone(),
    );
    let fixture = outside.path().join("fake-account.json");
    std::fs::write(
        &fixture,
        serde_json::json!({
            "accountId": "acc-1",
            "fields": {"username": "fake-user", "password": SENTINEL},
            "token": SENTINEL,
        })
        .to_string(),
    )
    .unwrap();
    rt.bridge_args = vec![
        "--fake".into(),
        "--leak-secret".into(),
        "--fixture".into(),
        fixture.display().to_string(),
    ];
    let state = AppState::new(&dir, &Config::default(), Layout::default());
    let mut app = App {
        state,
        rt,
        seen: Vec::new(),
    };

    // RTSP paths need MediaMTX; the rest runs regardless.
    let mtx = MediaMtx::start(&[("cam", Fixture::H264_720p)], Some(("admin", SENTINEL)));
    if let Some(mtx) = &mtx {
        let port = url::Url::parse(&mtx.url("cam")).unwrap().port().unwrap();

        // 1+2. Add a LAN camera through the provider (stores the secret), then RTSP auth.
        let spec = DeviceSpec {
            name: "Sentinel".into(),
            host: "127.0.0.1".into(),
            rtsp_port: port,
            onvif_port: 1,
            username: Some("admin".into()),
            preset: PresetKey::from("generic"),
            main_path: Some("/cam".into()),
            sub_path: Some("/cam".into()),
            secret: Some(secret()),
        };
        let dev = tokio.block_on(lan.add_device(spec)).unwrap();
        let good = dev.id().clone();
        app.send(Msg::AddCamera(lan_camera(
            good.clone(),
            "Sentinel",
            port,
            Some("admin"),
            true,
        )));
        assert!(
            app.wait(|a| a.tile_state(&good) == Some(StateKind::Live)),
            "authenticated tile goes live, got {:?}",
            app.tile_state(&good)
        );

        // 3. Wrong user, same secret: the failure path logs too.
        let spec = DeviceSpec {
            name: "Wrong".into(),
            host: "127.0.0.1".into(),
            rtsp_port: port,
            onvif_port: 1,
            username: Some("wrong-user".into()),
            preset: PresetKey::from("generic"),
            main_path: Some("/cam".into()),
            sub_path: Some("/cam".into()),
            secret: Some(secret()),
        };
        let dev = tokio.block_on(lan.add_device(spec)).unwrap();
        let wrong = dev.id().clone();
        app.send(Msg::AddCamera(lan_camera(
            wrong.clone(),
            "Wrong",
            port,
            Some("wrong-user"),
            true,
        )));
        app.wait(|a| a.tile_state(&wrong) == Some(StateKind::AuthFailed));

        // 5. A camera without a stored secret, unlocked with an ephemeral one.
        let eph = DeviceId::lan("sentinel-ephemeral");
        app.send(Msg::AddCamera(lan_camera(
            eph.clone(),
            "Ephemeral",
            port,
            Some("admin"),
            false,
        )));
        app.wait(|a| a.tile_state(&eph).is_some_and(|s| s != StateKind::Opening));
        app.send(Msg::EphemeralSecret(eph.clone(), secret()));
        assert!(
            app.wait(|a| a.tile_state(&eph) == Some(StateKind::Live)),
            "ephemeral secret unlocks the tile, got {:?}",
            app.tile_state(&eph)
        );
    }

    // 4+6. Bridge login with the sentinel as password and token, then a connect that makes
    // the fake bridge print the token to stderr (`--leak-secret`).
    install_fake_bridge(&bridges_root);
    app.send(Msg::BridgeEnable("fake".into(), true));
    let mut states = app.rt.bridges["fake"].sup.state();
    tokio
        .block_on(async {
            tokio::time::timeout(WAIT, states.wait_for(|s| matches!(s, BridgeState::Running))).await
        })
        .expect("fake bridge starts")
        .unwrap();
    let mut logged_in = false;
    for _ in 0..5 {
        app.send(Msg::BridgeLoginStart("fake".into()));
        std::thread::sleep(Duration::from_millis(500));
        let fields = BTreeMap::from([
            ("username".to_owned(), SecretString::from("fake-user")),
            ("password".to_owned(), secret()),
        ]);
        app.send(Msg::BridgeLoginSubmit("fake".into(), fields));
        if app.wait(|a| a.seen.iter().any(|m| matches!(m, Msg::CloseDialog))) {
            logged_in = true;
            break;
        }
    }
    assert!(logged_in, "bridge login completes");
    app.send(Msg::BridgeAccount(
        "fake".into(),
        "acc-1".into(),
        AccountOp::Connect,
    ));
    std::thread::sleep(Duration::from_secs(2));
    app.pump();

    // 7. Studio import from a fixture whose UserConfig.xml carries the sentinel as a key.
    let studio = outside.path().join("studio");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/studio"),
        &studio,
    );
    let profile = find_studio_profile(&studio).expect("fixture profile");
    let result = import_profile(&profile).unwrap();
    assert!(!result.cameras.is_empty());
    let cams: Vec<CameraConfig> = result
        .cameras
        .iter()
        .map(|c| {
            let mut cfg = CameraConfig::new(
                DeviceId::lan(&c.serial),
                c.name.clone(),
                ProviderId::from("lan"),
                PresetKey::from("ezviz-h8c"),
                "",
            );
            cfg.needs_secret = true;
            cfg
        })
        .collect();
    let done = ImportDone {
        version: 1,
        imported_at: "2026-11-23T00:00:00Z".into(),
        source_root: studio.clone(),
        serials: result.cameras.iter().map(|c| c.serial.clone()).collect(),
        skipped: false,
    };
    app.send(Msg::ImportCameras(cams, done));
    app.pump();

    // Stop everything and flush the logs before reading them.
    app.rt.shutdown();
    drop(app);
    drop(mtx);
    drop(tokio);
    drop(guard);

    let mut all = Vec::new();
    files(home.path(), &mut all);
    assert!(
        all.iter().any(|p| p.starts_with(dir.logs())),
        "logs were written under the data dir"
    );
    let leaks: Vec<_> = all
        .iter()
        .filter(|p| {
            std::fs::read(p)
                .map(|b| contains(&b, SENTINEL.as_bytes()))
                .unwrap_or(false)
        })
        .collect();
    assert!(
        leaks.is_empty(),
        "the sentinel reached disk in {} file(s): {leaks:?}",
        leaks.len()
    );
}
