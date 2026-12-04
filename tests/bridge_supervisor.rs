//! Owner: T18. Integration tests: bridge_supervisor.
#![forbid(unsafe_code)]

mod support;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use camdeck_bridge::host::job::JobSpawner;
use camdeck_bridge::host::manifest::{Manifest, load_manifest};
use camdeck_bridge::host::stderr::DAILY_CAP;
use camdeck_bridge::host::supervisor::{
    AccountReplay, BridgeState, Supervisor, SupervisorHandle, SupervisorTuning,
};
use secrecy::SecretString;
use serde_json::{Value, json};
use tempfile::tempdir;

/// Manifest id used by the fake bridge tests.
const MANIFEST_ID: &str = "fake";

/// Deterministic rand_unit for tests that need exact backoff durations.
fn half() -> f64 {
    0.5
}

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

/// Minimal AccountReplay returning the given accounts.
struct TestAccounts {
    accounts: Vec<(String, BTreeMap<String, SecretString>)>,
}

impl AccountReplay for TestAccounts {
    fn accounts(&self) -> Vec<(String, BTreeMap<String, SecretString>)> {
        self.accounts.clone()
    }
}

/// Helper that waits on `transitions()` for a state matching `predicate`,
/// returning all states observed along the way (including the matched one).
///
/// Subscribe once after `Supervisor::start()` and reuse the receiver so no
/// transitions are lost between waits.
async fn wait_for_state(
    rx: &mut tokio::sync::broadcast::Receiver<BridgeState>,
    predicate: impl Fn(&BridgeState) -> bool,
    max_wait: Duration,
) -> Vec<BridgeState> {
    let deadline = tokio::time::Instant::now() + max_wait;
    let mut passed = Vec::new();
    loop {
        match tokio::time::timeout_at(deadline, rx.recv()).await {
            Ok(s) => {
                let s = s.expect("transitions channel closed");
                passed.push(s);
                if predicate(&s) {
                    return passed;
                }
            }
            Err(_) => panic!("timed out after {max_wait:?} waiting for a state; saw {passed:?}"),
        }
    }
}

/// Starts a supervisor on the fake bridge; fault flags go in `tuning.extra_args`.
async fn start_supervisor(
    tuning: SupervisorTuning,
) -> (
    SupervisorHandle,
    Arc<dyn AccountReplay>,
    tempfile::TempDir,
    tempfile::TempDir,
) {
    let home = tempdir().expect("temp home");
    let log_dir = tempdir().expect("log dir");
    let manifest = fake_manifest(home.path());
    let accounts: Arc<dyn AccountReplay> = Arc::new(TestAccounts {
        accounts: Vec::new(),
    });
    let spawner = Arc::new(JobSpawner::default());
    let sup = Supervisor::start(
        manifest,
        home.path().join("data"),
        spawner,
        accounts.clone(),
        log_dir.path().to_path_buf(),
        tuning,
    );
    (sup, accounts, home, log_dir)
}

#[tokio::test(flavor = "multi_thread")]
async fn crash_after_n_restarts_with_backoff() {
    // --crash-after 3: the fake counts inbound messages (initialize + initialized + 1 more)
    // to trigger the crash. We expect: Running -> Crashed -> Backoff(2s) -> Starting -> Running.
    let tuning = SupervisorTuning {
        ping_every: Duration::from_millis(200),
        ping_timeout: Duration::from_millis(200),
        write_timeout: Duration::from_secs(5),
        shutdown_grace: Duration::from_millis(500),
        rand_unit: half,
        extra_args: vec!["--crash-after".into(), "3".into()],
        ..SupervisorTuning::default()
    };
    let (sup, _accounts, _home, log_dir) = start_supervisor(tuning).await;

    // Subscribe once, reuse for all waits.
    let mut rx = sup.transitions();

    // Wait for first Running.
    let states = wait_for_state(
        &mut rx,
        |s| *s == BridgeState::Running,
        Duration::from_secs(30),
    )
    .await;
    assert_eq!(
        states.last(),
        Some(&BridgeState::Running),
        "first Running not reached: {states:?}"
    );

    // Then Crashed.
    let states = wait_for_state(
        &mut rx,
        |s| *s == BridgeState::Crashed,
        Duration::from_secs(30),
    )
    .await;
    assert_eq!(
        states.last(),
        Some(&BridgeState::Crashed),
        "Crashed not reached: {states:?}"
    );

    // Then Backoff(2s), the first step of the retry schedule (ADR-0035).
    let states = wait_for_state(
        &mut rx,
        |s| matches!(s, BridgeState::Backoff(_)),
        Duration::from_secs(30),
    )
    .await;
    let backoff = match states.last() {
        Some(BridgeState::Backoff(d)) => *d,
        other => panic!("expected Backoff, got {other:?}"),
    };
    assert_eq!(
        backoff,
        Duration::from_secs(2),
        "backoff should be 2s with rand_unit=0.5"
    );

    // Then Starting -> Running again.
    let states = wait_for_state(
        &mut rx,
        |s| *s == BridgeState::Running,
        Duration::from_secs(30),
    )
    .await;
    assert_eq!(
        states.last(),
        Some(&BridgeState::Running),
        "second Running not reached: {states:?}"
    );

    // Verify generation advanced.
    assert_eq!(
        sup.generation(),
        2,
        "generation should be 2 after one restart"
    );

    // Clean shutdown.
    sup.shutdown().await;

    // Verify log file was created.
    let log_path = log_dir.path().join(format!("bridge-{MANIFEST_ID}.log"));
    assert!(
        log_path.is_file(),
        "log file missing at {}",
        log_path.display()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn hang_is_killed_by_ping() {
    // --hang: the fake stops reading stdin after initialize.
    // With ping_every=200ms and ping_timeout=200ms, 3 missed pings = ~1.2s -> Crashed.
    let tuning = SupervisorTuning {
        ping_every: Duration::from_millis(200),
        ping_timeout: Duration::from_millis(200),
        write_timeout: Duration::from_secs(5),
        shutdown_grace: Duration::from_millis(500),
        rand_unit: camdeck_core::backoff::rand_unit,
        extra_args: vec!["--hang".into()],
        ..SupervisorTuning::default()
    };
    let (sup, _accounts, _home, _log_dir) = start_supervisor(tuning).await;

    let mut rx = sup.transitions();

    // First Running.
    let states = wait_for_state(
        &mut rx,
        |s| *s == BridgeState::Running,
        Duration::from_secs(30),
    )
    .await;
    assert_eq!(states.last(), Some(&BridgeState::Running));

    // Then Crashed (ping timeout kills it).
    let states = wait_for_state(
        &mut rx,
        |s| *s == BridgeState::Crashed,
        Duration::from_secs(30),
    )
    .await;
    assert_eq!(states.last(), Some(&BridgeState::Crashed));

    sup.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn slow_ping_during_login_not_killed() {
    // The fake provides `--slow-ping` which delays `$/ping` replies by 25s, but `login.start`
    // is answered immediately. So `--slow-ping` alone cannot keep `login_outstanding()` true.
    //
    // To faithfully test "missed pings not counted while login is outstanding", we need a
    // scenario where the login call truly hangs on the bridge side. The fake provides `--hang`
    // (stops reading stdin after `initialize`) which keeps the login.start call outstanding
    // on RpcClient for the full timeout window.
    //
    // Faithful variant: --hang + fast ping (50ms) + short login timeout (300ms).
    // While the spawned login.start is outstanding, ping misses should be suppressed.
    // After the login times out (300ms), liveness resumes and the bridge is killed.
    let tuning = SupervisorTuning {
        ping_every: Duration::from_millis(50),
        ping_timeout: Duration::from_millis(50),
        write_timeout: Duration::from_secs(5),
        shutdown_grace: Duration::from_millis(100),
        rand_unit: camdeck_core::backoff::rand_unit,
        extra_args: vec!["--hang".into()],
        ..SupervisorTuning::default()
    };
    let (sup, _accounts, _home, _log_dir) = start_supervisor(tuning).await;

    let mut rx = sup.transitions();

    // First Running.
    let states = wait_for_state(
        &mut rx,
        |s| *s == BridgeState::Running,
        Duration::from_secs(30),
    )
    .await;
    assert_eq!(states.last(), Some(&BridgeState::Running));

    // Spawn a login.start call - this will hang because the bridge stopped reading stdin (--hang).
    // Since login is outstanding, ping misses should NOT be counted.
    let client = sup.client().expect("client available while Running");
    let login_handle = tokio::spawn(async move {
        client
            .call::<_, Value>(
                "login.start",
                json!({"method": "qr"}),
                Duration::from_millis(300), // short timeout so we can observe the transition
            )
            .await
    });

    // Wait less than the login timeout but more than a few ping cycles (50ms each).
    // If misses were counted, bridge would be Crashed by now.
    tokio::time::sleep(Duration::from_millis(250)).await;

    // Bridge should still be Running because login_outstanding() is true.
    let current = *sup.state().borrow();
    assert_eq!(
        current,
        BridgeState::Running,
        "bridge should stay Running while login is outstanding, got {current:?}"
    );

    // Wait for the login to time out; then the bridge should be killed by ping timeout.
    let states = wait_for_state(
        &mut rx,
        |s| *s == BridgeState::Crashed,
        Duration::from_secs(5),
    )
    .await;
    assert_eq!(states.last(), Some(&BridgeState::Crashed));

    // Clean up.
    login_handle.abort();
    sup.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stdout_garbage_is_crash_path_core_survives() {
    // --stdout-garbage: writes "garbage\r\n\r\n" before the first response.
    // This corrupts the framing -> FrameError -> connection closed -> Crashed (or Backoff).
    // The test process itself must survive.
    let tuning = SupervisorTuning {
        ping_every: Duration::from_millis(200),
        ping_timeout: Duration::from_millis(200),
        write_timeout: Duration::from_secs(5),
        shutdown_grace: Duration::from_millis(500),
        rand_unit: half,
        extra_args: vec!["--stdout-garbage".into()],
        ..SupervisorTuning::default()
    };
    let (sup, _accounts, _home, _log_dir) = start_supervisor(tuning).await;

    let mut rx = sup.transitions();

    // The fake writes garbage before initialize response -> framing error -> Crashed.
    let states = wait_for_state(
        &mut rx,
        |s| matches!(s, BridgeState::Crashed | BridgeState::Backoff(_)),
        Duration::from_secs(30),
    )
    .await;

    let last = states.last().expect("at least one state");
    assert!(
        matches!(last, BridgeState::Crashed | BridgeState::Backoff(_)),
        "expected Crashed or Backoff, got {last:?}"
    );

    // Test process is still alive (we're here!)
    sup.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stderr_flood_capped_and_marked() {
    // --stderr-flood: writes 10 MiB of x-lines to stderr at startup.
    // StderrSink has DAILY_CAP = 10,000,000 bytes and rate limit 64 KiB/sec.
    // After shutdown, log file size should be <= DAILY_CAP and contain drop marker.
    let tuning = SupervisorTuning {
        ping_every: Duration::from_millis(200),
        ping_timeout: Duration::from_millis(200),
        write_timeout: Duration::from_secs(5),
        shutdown_grace: Duration::from_millis(500),
        rand_unit: camdeck_core::backoff::rand_unit,
        extra_args: vec!["--stderr-flood".into()],
        ..SupervisorTuning::default()
    };
    let (sup, _accounts, _home, log_dir) = start_supervisor(tuning).await;

    let mut rx = sup.transitions();

    // Wait for Running.
    let states = wait_for_state(
        &mut rx,
        |s| *s == BridgeState::Running,
        Duration::from_secs(30),
    )
    .await;
    assert_eq!(states.last(), Some(&BridgeState::Running));

    // Wait >1s for stderr to be written.
    tokio::time::sleep(Duration::from_millis(1500)).await;

    sup.shutdown().await;

    let log_path = log_dir.path().join(format!("bridge-{MANIFEST_ID}.log"));
    assert!(
        log_path.is_file(),
        "log file missing at {}",
        log_path.display()
    );

    let metadata = std::fs::metadata(&log_path).expect("log metadata");
    let size = metadata.len();
    assert!(
        size <= DAILY_CAP + 100,
        "log size {} exceeds DAILY_CAP {}",
        size,
        DAILY_CAP
    );

    let content = std::fs::read_to_string(&log_path).expect("read log");
    assert!(
        content.contains("bytes dropped]"),
        "log should contain drop marker, got: {}",
        content
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn leak_secret_redacted_in_log() {
    // --leak-secret: the fake prints "LEAK token=<token>" to stderr when account.connect is called.
    // AccountReplay returns acc-1 with credential "token" = FAKE-TOKEN.
    // After shutdown, the log should NOT contain FAKE-TOKEN (redacted to [REDACTED]),
    // but should contain evidence the leak line was written (e.g., "LEAK token=[REDACTED]").
    let mut creds = BTreeMap::new();
    creds.insert(
        "token".to_owned(),
        SecretString::from("FAKE-TOKEN".to_owned()),
    );
    let accounts = vec![("acc-1".to_owned(), creds)];

    let home = tempdir().expect("temp home");
    let log_dir = tempdir().expect("log dir");
    let manifest = fake_manifest(home.path());

    let tuning = SupervisorTuning {
        ping_every: Duration::from_millis(200),
        ping_timeout: Duration::from_millis(200),
        write_timeout: Duration::from_secs(5),
        shutdown_grace: Duration::from_millis(500),
        rand_unit: camdeck_core::backoff::rand_unit,
        extra_args: vec!["--leak-secret".into()],
        ..SupervisorTuning::default()
    };

    let spawner = Arc::new(JobSpawner::default());
    let accounts_arc: Arc<dyn AccountReplay> = Arc::new(TestAccounts { accounts });
    let sup = Supervisor::start(
        manifest,
        home.path().join("data"),
        spawner,
        accounts_arc.clone(),
        log_dir.path().to_path_buf(),
        tuning,
    );

    let mut rx = sup.transitions();

    // Wait for Running (account.connect will be called during replay).
    let states = wait_for_state(
        &mut rx,
        |s| *s == BridgeState::Running,
        Duration::from_secs(30),
    )
    .await;
    assert_eq!(states.last(), Some(&BridgeState::Running));

    // Give it a moment to process the leak.
    tokio::time::sleep(Duration::from_millis(500)).await;

    sup.shutdown().await;

    let log_path = log_dir.path().join(format!("bridge-{MANIFEST_ID}.log"));
    assert!(
        log_path.is_file(),
        "log file missing at {}",
        log_path.display()
    );

    let content = std::fs::read_to_string(&log_path).expect("read log");
    // FAKE-TOKEN must not appear.
    assert!(
        !content.contains("FAKE-TOKEN"),
        "FAKE-TOKEN leaked in log: {}",
        content
    );
    // The leak line should appear with [REDACTED].
    assert!(
        content.contains("LEAK token=[REDACTED]"),
        "expected redacted leak line, got: {}",
        content
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn stdin_not_read_write_timeout_kills() {
    // --hang: the fake stops reading stdin after initialize.
    // write_timeout=1s: when we write ~1MiB params, the write blocks and times out after 1s.
    // ping_every long (so ping doesn't kill it first).
    // Fire several large calls -> write timeout kills -> Crashed.
    let tuning = SupervisorTuning {
        ping_every: Duration::from_secs(10), // long ping so write_timeout triggers first
        ping_timeout: Duration::from_secs(10),
        write_timeout: Duration::from_secs(1),
        shutdown_grace: Duration::from_millis(500),
        rand_unit: camdeck_core::backoff::rand_unit,
        extra_args: vec!["--hang".into()],
        ..SupervisorTuning::default()
    };
    let (sup, _accounts, _home, _log_dir) = start_supervisor(tuning).await;

    let mut rx = sup.transitions();

    // Wait for Running.
    let states = wait_for_state(
        &mut rx,
        |s| *s == BridgeState::Running,
        Duration::from_secs(30),
    )
    .await;
    assert_eq!(states.last(), Some(&BridgeState::Running));

    let client = sup.client().expect("client available while Running");

    // Fire several calls with ~1MiB string params.
    // The fake isn't reading stdin, so write blocks until write_timeout (1s).
    let big_param = "x".repeat(1024 * 1024); // 1 MiB
    let mut handles = Vec::new();
    for _ in 0..3 {
        let c = client.clone();
        let param = big_param.clone();
        handles.push(tokio::spawn(async move {
            // Use a method that will be answered (but the fake won't read it).
            let _ = c
                .call::<_, Value>(
                    "devices.list",
                    json!({"accountId": "acc-1", "huge": param}),
                    Duration::from_secs(5),
                )
                .await;
        }));
    }

    // Wait for Crashed (write timeout kills the process).
    let states = wait_for_state(
        &mut rx,
        |s| *s == BridgeState::Crashed,
        Duration::from_secs(10),
    )
    .await;
    assert_eq!(states.last(), Some(&BridgeState::Crashed));

    // Clean up handles.
    for h in handles {
        h.abort();
    }
    sup.shutdown().await;
}
