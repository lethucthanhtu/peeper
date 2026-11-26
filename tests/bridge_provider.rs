//! Owner: T19. Integration tests: bridge_provider.
#![forbid(unsafe_code)]

mod support;

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use camdeck_bridge::host::job::JobSpawner;
use camdeck_bridge::host::manifest::{Manifest, load_manifest};
use camdeck_bridge::host::provider::{
    BridgeAccountStore, BridgeAccounts, BridgeProvider, InMemoryBridgeAccounts,
};
use camdeck_bridge::host::spawner::{Child, ChildStdin, Spawner};
use camdeck_bridge::host::supervisor::{
    AccountReplay, BridgeState, Supervisor, SupervisorHandle, SupervisorTuning,
};
use camdeck_bridge::proto::methods::{
    LoginStartParams, LoginStep, LoginSubmitParams, LoginValue, SecretValue,
};
use camdeck_core::caps::{CapabilityKind, StreamId};
use camdeck_core::error::Error;
use camdeck_core::ids::CredentialRef;
use camdeck_core::secret::{InMemorySecretStore, SecretStore};
use camdeck_core::source::SourceDescriptor;
use camdeck_core::traits::{Device, Provider, ProviderEvent, PtzVelocity, StreamEndReason};
use secrecy::ExposeSecret;
use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};
use tokio::io::AsyncWrite;

const WAIT: Duration = Duration::from_secs(20);

// ---- Rig --------------------------------------------------------------------------------

/// Copies the fake bridge binary into `<root>/fake` with a `bridge.toml` manifest and loads it.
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

/// Records every byte the host writes to the bridge's stdin.
struct Tap {
    inner: ChildStdin,
    log: Arc<Mutex<Vec<u8>>>,
}

impl AsyncWrite for Tap {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let r = Pin::new(&mut this.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(n)) = r {
            this.log.lock().unwrap().extend_from_slice(&buf[..n]);
        }
        r
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

/// The real Job Object spawner with the child's stdin teed into `log`.
struct TapSpawner {
    inner: JobSpawner,
    log: Arc<Mutex<Vec<u8>>>,
}

impl Spawner for TapSpawner {
    fn spawn(&self, m: &Manifest, data_dir: &Path, extra_args: &[String]) -> io::Result<Child> {
        let mut child = self.inner.spawn(m, data_dir, extra_args)?;
        child.stdin = Box::new(Tap {
            inner: child.stdin,
            log: self.log.clone(),
        });
        Ok(child)
    }
}

struct Rig {
    sup: SupervisorHandle,
    provider: BridgeProvider,
    store: Arc<InMemorySecretStore>,
    accounts: Arc<InMemoryBridgeAccounts>,
    replay: Arc<BridgeAccounts>,
    sent: Arc<Mutex<Vec<u8>>>,
    _home: TempDir,
    _logs: TempDir,
}

impl Rig {
    /// Starts the fake bridge in `--fake` mode and a provider that calls it `bridge_id`.
    async fn start(bridge_id: &str) -> Rig {
        Rig::start_with(bridge_id, &[]).await
    }

    /// Like [`Rig::start`] with extra fake-bridge flags (for example `--stream-pipe`).
    async fn start_with(bridge_id: &str, flags: &[&str]) -> Rig {
        let home = tempdir().unwrap();
        let logs = tempdir().unwrap();
        let store = Arc::new(InMemorySecretStore::new());
        let accounts = Arc::new(InMemoryBridgeAccounts::new());
        let replay = Arc::new(BridgeAccounts::new(
            bridge_id.to_owned(),
            store.clone(),
            accounts.clone(),
        ));
        let sent = Arc::new(Mutex::new(Vec::new()));
        let spawner = Arc::new(TapSpawner {
            inner: JobSpawner::default(),
            log: sent.clone(),
        });
        let tuning = SupervisorTuning {
            rand_unit: || 0.0,
            extra_args: std::iter::once("--fake")
                .chain(flags.iter().copied())
                .map(str::to_owned)
                .collect(),
            ..SupervisorTuning::default()
        };
        let sup = Supervisor::start(
            fake_manifest(home.path()),
            home.path().join("data"),
            spawner,
            replay.clone() as Arc<dyn AccountReplay>,
            logs.path().to_path_buf(),
            tuning,
        );
        let provider = BridgeProvider::new(
            sup.clone(),
            bridge_id.to_owned(),
            store.clone(),
            accounts.clone(),
            None,
        );
        let rig = Rig {
            sup,
            provider,
            store,
            accounts,
            replay,
            sent,
            _home: home,
            _logs: logs,
        };
        rig.wait_running().await;
        rig
    }

    async fn wait_running(&self) {
        let mut state = self.sup.state();
        tokio::time::timeout(WAIT, state.wait_for(|s| matches!(s, BridgeState::Running)))
            .await
            .expect("bridge reaches Running")
            .expect("state channel open");
    }

    /// Every message the host has sent so far, parsed from the Content-Length frames.
    fn sent(&self) -> Vec<Value> {
        let buf = self.sent.lock().unwrap().clone();
        let mut out = Vec::new();
        let mut rest = &buf[..];
        while let Some(end) = rest.windows(4).position(|w| w == b"\r\n\r\n") {
            let header = std::str::from_utf8(&rest[..end]).unwrap();
            let len: usize = header
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.trim()
                        .eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse().unwrap())
                })
                .expect("Content-Length header");
            let start = end + 4;
            if rest.len() < start + len {
                break;
            }
            out.push(serde_json::from_slice(&rest[start..start + len]).unwrap());
            rest = &rest[start + len..];
        }
        out
    }

    /// Params of every sent message with `method`.
    fn sent_params(&self, method: &str) -> Vec<Value> {
        self.sent()
            .into_iter()
            .filter(|m| m["method"] == method)
            .map(|m| m["params"].clone())
            .collect()
    }

    fn notify(&self, method: &str, params: Value) {
        self.sup
            .client()
            .expect("bridge running")
            .notify(method, params)
            .unwrap();
    }

    async fn device(&self, id: &str) -> Arc<dyn Device> {
        self.provider
            .devices()
            .await
            .unwrap()
            .into_iter()
            .find(|d| d.id().as_str() == id)
            .unwrap_or_else(|| panic!("device {id} listed"))
    }

    async fn login(&self) {
        let step = self
            .provider
            .login_start(LoginStartParams {
                flow: "password".into(),
            })
            .await
            .unwrap();
        let LoginStep::UserInput { login_id, .. } = step else {
            panic!("expected user_input");
        };
        let values = BTreeMap::from([
            ("username".to_owned(), LoginValue::Text("fake-user".into())),
            (
                "password".to_owned(),
                LoginValue::Secret(SecretValue {
                    secret: "FAKE-PASSWORD".into(),
                }),
            ),
        ]);
        let step = self
            .provider
            .login_submit(LoginSubmitParams { login_id, values })
            .await
            .unwrap();
        assert!(
            matches!(&step, LoginStep::Complete { account_id, .. } if account_id == "acc-1"),
            "login completes for acc-1"
        );
    }

    fn token(&self) -> Option<String> {
        self.store
            .get(&CredentialRef::bridge("fake", "acc-1", "token"))
            .ok()
            .map(|s| s.expose_secret().to_owned())
    }

    async fn shutdown(self) {
        self.sup.shutdown().await;
    }
}

/// Polls `f` until it is true or `WAIT` passes.
async fn eventually(mut f: impl FnMut() -> bool) -> bool {
    let deadline = tokio::time::Instant::now() + WAIT;
    while tokio::time::Instant::now() < deadline {
        if f() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    f()
}

// ---- Tests ------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn login_flow_stores_credentials_in_store() {
    let rig = Rig::start("fake").await;
    rig.login().await;

    assert_eq!(rig.token().as_deref(), Some("FAKE-TOKEN"));
    let saved = rig.accounts.accounts("fake");
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].account_id, "acc-1");
    assert_eq!(saved[0].display_name, "fake-user");
    assert_eq!(saved[0].credential_refs, vec!["bridge/fake/acc-1/token"]);

    // Replay reads the same credentials back.
    let replay = rig.replay.accounts();
    assert_eq!(replay.len(), 1);
    assert_eq!(replay[0].0, "acc-1");
    assert_eq!(replay[0].1["token"].expose_secret(), "FAKE-TOKEN");

    // The stored credentials connect the account.
    rig.provider.account_connect("acc-1").await.unwrap();
    let connect = rig.sent_params("account.connect");
    assert_eq!(
        connect.last().unwrap()["credentials"]["token"]["secret"],
        "FAKE-TOKEN"
    );
    rig.shutdown().await;
}

/// A finished sign-in connects the account right away, so its cameras show without a
/// restart (owner bug 2026-11-24: "Đã đăng nhập" but no cloud cameras).
#[tokio::test(flavor = "multi_thread")]
async fn login_complete_connects_the_account() {
    let rig = Rig::start("fake").await;
    rig.login().await;

    let connect = rig.sent_params("account.connect");
    assert_eq!(
        connect.len(),
        1,
        "login completion sends one account.connect"
    );
    assert_eq!(connect[0]["accountId"], "acc-1");
    assert_eq!(connect[0]["credentials"]["token"]["secret"], "FAKE-TOKEN");
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn devices_have_bridge_prefix_and_capabilities() {
    let rig = Rig::start("fake").await;
    let devices = rig.provider.devices().await.unwrap();
    let ids: Vec<&str> = devices.iter().map(|d| d.id().as_str()).collect();
    assert_eq!(ids, vec!["bridge:fake:CAM-0001", "bridge:fake:CAM-0002"]);
    assert_eq!(rig.provider.id().as_str(), "bridge:fake");

    let cam1 = &devices[0];
    assert!(cam1.ptz().is_some());
    assert!(cam1.live().is_some());
    let caps = cam1.capabilities();
    let streams: Vec<&StreamId> = caps
        .live
        .as_ref()
        .unwrap()
        .streams
        .iter()
        .map(|s| &s.id)
        .collect();
    assert_eq!(streams, vec![&StreamId::Main, &StreamId::Sub]);
    assert!(caps.ptz.unwrap().continuous);

    let cam2 = &devices[1];
    assert!(cam2.ptz().is_none());
    assert!(cam2.capabilities().ptz.is_none());
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn foreign_device_prefix_is_protocol_error() {
    // The fake reports "fake:…" ids; a provider that thinks the bridge is "other" must reject them.
    let rig = Rig::start("other").await;
    let err = rig.provider.devices().await.err().expect("devices fails");
    assert!(matches!(err, Error::Protocol(_)), "{err:?}");
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn continuous_move_sends_one_move_with_timeout() {
    let rig = Rig::start("fake").await;
    let cam = rig.device("bridge:fake:CAM-0001").await;
    let ptz = cam.ptz().unwrap();

    ptz.continuous_move(
        PtzVelocity::clamped(0.5, -0.25, 0.0),
        Duration::from_secs(1),
    )
    .await
    .unwrap();
    let moves = rig.sent_params("ptz.move");
    assert_eq!(moves.len(), 1);
    assert_eq!(moves[0]["deviceId"], "fake:CAM-0001");
    assert_eq!(moves[0]["timeoutMs"], 1000);
    assert_eq!(moves[0]["pan"], 0.5);
    assert_eq!(moves[0]["tilt"], -0.25);

    ptz.stop().await.unwrap();
    assert_eq!(rig.sent_params("ptz.stop").len(), 1);
    assert_eq!(
        rig.sent_params("ptz.move").len(),
        1,
        "no hold task repeats the move"
    );
    rig.shutdown().await;
}

/// The core owns the pipe: it offers `rtsp` first and `pipe` second with a fresh unguessable
/// name, and a bridge that answers `kind:"pipe"` yields a `Pipe` descriptor carrying that
/// name (not the bridge's `url`).
#[tokio::test(flavor = "multi_thread")]
async fn pipe_reply_yields_core_named_pipe_source() {
    let rig = Rig::start_with("fake", &["--stream-pipe"]).await;
    let cam = rig.device("bridge:fake:CAM-0001").await;
    let first = cam.live().unwrap().open(StreamId::Main).await.unwrap();
    let second = cam.live().unwrap().open(StreamId::Main).await.unwrap();

    let sent = rig.sent_params("stream.open");
    assert_eq!(sent.len(), 2);
    for p in &sent {
        assert_eq!(p["prefer"], json!(["rtsp", "pipe"]));
    }
    let names: Vec<&str> = sent
        .iter()
        .map(|p| p["pipeName"].as_str().unwrap())
        .collect();
    assert_ne!(names[0], names[1], "a new pipe name per open");

    for (session, name) in [(&first, names[0]), (&second, names[1])] {
        let SourceDescriptor::Pipe { name: got } = &session.source else {
            panic!("pipe source, got {:?}", session.source);
        };
        assert_eq!(
            got, name,
            "the descriptor carries the name the core offered"
        );
        let hex = got
            .strip_prefix(r"\\.\pipe\camdeck-fake-")
            .unwrap_or_else(|| panic!("unexpected pipe name {got}"));
        assert_eq!(hex.len(), 32);
        assert!(hex.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(!got.contains("decoy"), "the bridge's own url is ignored");
    }
    rig.shutdown().await;
}

/// Without `--stream-pipe` the fake answers `rtsp`, and the extra `pipe` offer changes nothing.
#[tokio::test(flavor = "multi_thread")]
async fn rtsp_reply_still_yields_rtsp_source_with_pipe_offered() {
    let rig = Rig::start("fake").await;
    let cam = rig.device("bridge:fake:CAM-0001").await;
    let session = cam.live().unwrap().open(StreamId::Main).await.unwrap();
    assert!(matches!(session.source, SourceDescriptor::Rtsp { .. }));
    let sent = rig.sent_params("stream.open");
    assert_eq!(sent[0]["prefer"], json!(["rtsp", "pipe"]));
    assert!(sent[0]["pipeName"].is_string());
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stale_session_not_closed_after_restart() {
    let rig = Rig::start("fake").await;
    let cam = rig.device("bridge:fake:CAM-0001").await;
    let session = cam.live().unwrap().open(StreamId::Main).await.unwrap();
    let SourceDescriptor::Rtsp {
        url,
        auth,
        expires_at,
        ..
    } = &session.source
    else {
        panic!("rtsp source");
    };
    assert_eq!(url.as_url().as_str(), "rtsp://127.0.0.1:8554/fake1-main");
    assert!(auth.is_none());
    assert!(expires_at.is_some_and(|t| t > std::time::SystemTime::now()));

    // Crash the bridge and wait for the next process.
    let first = rig.sup.generation();
    let mut transitions = rig.sup.transitions();
    rig.sup.restart();
    tokio::time::timeout(WAIT, async {
        loop {
            if matches!(transitions.recv().await.unwrap(), BridgeState::Running) {
                break;
            }
        }
    })
    .await
    .expect("bridge restarts");
    assert!(rig.sup.generation() > first);

    cam.live().unwrap().close(&session.id).await.unwrap();
    assert!(
        rig.sent_params("stream.close").is_empty(),
        "stale session must not be closed on the new process"
    );

    // A session from the current process is closed normally.
    let fresh = cam.live().unwrap().open(StreamId::Main).await.unwrap();
    assert_ne!(
        fresh.id, session.id,
        "sessions of different processes never collide"
    );
    cam.live().unwrap().close(&fresh.id).await.unwrap();
    assert_eq!(rig.sent_params("stream.close").len(), 1);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stream_ended_maps_to_provider_event() {
    let rig = Rig::start("fake").await;
    let mut events = rig.provider.subscribe();
    let cam = rig.device("bridge:fake:CAM-0001").await;
    let session = cam.live().unwrap().open(StreamId::Main).await.unwrap();

    // The fake numbers sessions s-1, s-2, … per process.
    rig.notify(
        "$/fake.endStream",
        json!({"sessionId": "s-1", "reason": "offline"}),
    );
    let got = tokio::time::timeout(WAIT, async {
        loop {
            if let ProviderEvent::StreamEnded(id, why) = events.recv().await.unwrap() {
                break (id, why);
            }
        }
    })
    .await
    .expect("StreamEnded arrives");
    assert_eq!(got, (session.id, StreamEndReason::Offline));
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn display_and_wait_is_cancelled() {
    let rig = Rig::start("fake").await;
    let res = rig
        .provider
        .login_start(LoginStartParams { flow: "qr".into() })
        .await;
    match res {
        Err(Error::NotSupported {
            capability: CapabilityKind::Other,
        }) => {}
        Err(e) => panic!("unexpected error {e:?}"),
        Ok(_) => panic!("display_and_wait must not be returned"),
    }
    let cancels = rig.sent_params("login.cancel");
    assert_eq!(cancels.len(), 1);
    assert_eq!(cancels[0]["loginId"], "l1");
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn credentials_updated_are_stored() {
    let rig = Rig::start("fake").await;
    rig.login().await;
    assert_eq!(rig.token().as_deref(), Some("FAKE-TOKEN"));

    rig.notify("$/fake.refreshCredentials", json!({"accountId": "acc-1"}));
    assert!(
        eventually(|| rig.token().as_deref() == Some("FAKE-TOKEN-2")).await,
        "refreshed token stored"
    );
    assert_eq!(
        rig.accounts.accounts("fake")[0].credential_refs,
        vec!["bridge/fake/acc-1/token"]
    );
    rig.shutdown().await;
}
