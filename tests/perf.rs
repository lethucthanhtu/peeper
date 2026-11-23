//! Owner: T24. Integration tests: perf (ignored; run on owner-class hardware).
//!
//! Launches the release `camdeck` binary with `--perf-report <file>` against a local MediaMTX
//! that republishes the 1440p HEVC fixture, then checks the numbers it wrote (G1: first present
//! under 1 s, private working set under 125 MB). Run with
//! `cargo test --release -p camdeck-tests --test perf -- --ignored --nocapture`.
//! LAN tiles always resolve a secret, so the run stores the fake `FAKE-CODE-123` in Windows
//! Credential Manager under test-only refs (`lan/camdeck-perf-test-N`) and removes them again,
//! even on panic. The value is never printed.
#![forbid(unsafe_code)]

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use camdeck_config::keyring_store::KeyringSecretStore;
use camdeck_config::model::{CameraConfig, Config, Grid, Layout};
use camdeck_config::paths::DataDir;
use camdeck_config::store::ConfigStore;
use camdeck_core::ids::{CredentialRef, DeviceId, PresetKey, ProviderId};
use camdeck_core::secret::SecretStore;
use secrecy::SecretString;
use serde::Deserialize;

use support::mediamtx::{Fixture, MediaMtx};
use support::{bin_path, temp_home};

const FFMPEG_DLLS: [&str; 4] = [
    "avcodec-63.dll",
    "avutil-61.dll",
    "swscale-10.dll",
    "swresample-7.dll",
];
/// Prefix of the perf cameras' uuids; no real camera uses it.
const UUID_PREFIX: &str = "camdeck-perf-test-";
const USER: &str = "admin";
const FAKE_CODE: &str = "FAKE-CODE-123";
const APP_TIMEOUT: Duration = Duration::from_secs(120);
const POLL: Duration = Duration::from_millis(500);

/// The JSON the app writes for `--perf-report`.
#[derive(Debug, Deserialize)]
struct Report {
    first_present_ms: f64,
    private_ws_mb_60s: f64,
    decode_paths: Vec<String>,
    tiles: u64,
}

fn uuid(i: usize) -> String {
    format!("{UUID_PREFIX}{}", i + 1)
}

/// Holds the fake keyring entries for the perf cameras; deletes them on drop.
struct FakeCredentials {
    store: KeyringSecretStore,
    refs: Vec<CredentialRef>,
}

impl FakeCredentials {
    fn create(n: usize) -> Self {
        let store = KeyringSecretStore::new();
        let refs: Vec<CredentialRef> = (0..n).map(|i| CredentialRef::lan(&uuid(i))).collect();
        let creds = FakeCredentials { store, refs };
        creds.delete_all();
        for r in &creds.refs {
            creds
                .store
                .set(r, &SecretString::from(FAKE_CODE))
                .unwrap_or_else(|e| panic!("store fake credential {}: {e:?}", r.as_str()));
        }
        creds
    }

    fn delete_all(&self) {
        for r in &self.refs {
            // NotFound is the normal case.
            let _ = self.store.delete(r);
        }
    }
}

impl Drop for FakeCredentials {
    fn drop(&mut self) {
        self.delete_all();
    }
}

/// Saves a config with `n` LAN cameras (alternating `cam1`/`cam2`) and a layout that puts them
/// on page 0 of `grid`.
fn write_home(home: &std::path::Path, port: u16, n: usize, grid: Grid) {
    let store = ConfigStore::new(DataDir::resolve(Some(home.into()), home));
    let mut config = Config::default();
    let mut ids = Vec::with_capacity(n);
    for i in 0..n {
        let id = DeviceId::lan(&uuid(i));
        let path = if i % 2 == 0 { "/cam1" } else { "/cam2" };
        let mut c = CameraConfig::new(
            id.clone(),
            format!("Perf {}", i + 1),
            ProviderId::from("lan"),
            PresetKey::from("generic"),
            "127.0.0.1",
        );
        c.rtsp_port = port;
        c.main_path = Some(path.into());
        c.sub_path = Some(path.into());
        c.needs_secret = false;
        c.username = Some(USER.into());
        config.camera.push(c);
        ids.push(id);
    }
    let slots: Vec<Option<DeviceId>> = (0..grid.tiles()).map(|i| ids.get(i).cloned()).collect();
    store.save_config(&config).expect("save config.toml");
    let layout = Layout {
        grid,
        pages: vec![slots],
        ..Layout::default()
    };
    store.save_layout(&layout).expect("save layout.toml");
}

/// Runs the app with `n` cameras on `grid` and returns its report; `None` when MediaMTX or
/// FFmpeg is not installed (the helper prints SKIPPED).
fn run_perf(n: usize, grid: Grid) -> Option<Report> {
    let mtx = MediaMtx::start(
        &[("cam1", Fixture::Hevc1440p), ("cam2", Fixture::Hevc1440p)],
        Some((USER, FAKE_CODE)),
    )?;
    let port = url::Url::parse(&mtx.url("cam1"))
        .expect("mediamtx url")
        .port()
        .expect("mediamtx url has a port");

    let _creds = FakeCredentials::create(n);
    let home = temp_home();
    write_home(home.path(), port, n, grid);

    let report_path = home.path().join("perf.json");
    let app_dir = temp_home();
    let exe = stage_app(app_dir.path());
    let mut child = Command::new(exe)
        .arg("--perf-report")
        .arg(&report_path)
        .env("CAMDECK_HOME", home.path())
        // `scripts/env.ps1` forces CPU decode for the test suite; measure the shipped
        // default (auto: D3D11VA when the GPU supports the stream).
        .env_remove("CAMDECK_DECODE")
        .env_remove("CAMDECK_LOG")
        .spawn()
        .expect("spawn camdeck");

    let deadline = Instant::now() + APP_TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll camdeck") {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("camdeck did not exit within {APP_TIMEOUT:?}");
        }
        std::thread::sleep(POLL);
    };

    let text = std::fs::read_to_string(&report_path)
        .unwrap_or_else(|e| panic!("no perf report ({status}): {e}"));
    let report: Report = serde_json::from_str(&text).expect("parse perf report");
    if !report.decode_paths.iter().any(|p| p == "hw") {
        print_problems(&home.path().join("logs"));
    }
    drop(mtx);
    Some(report)
}

/// Copies `camdeck.exe` and the FFmpeg DLLs from `%FFMPEG_DIR%\bin` into `dir`, the layout
/// packaging ships: the app only decodes when the DLLs sit next to it.
fn stage_app(dir: &Path) -> PathBuf {
    let exe = dir.join("camdeck.exe");
    std::fs::copy(bin_path("camdeck"), &exe).expect("copy camdeck.exe");
    let ffmpeg = PathBuf::from(std::env::var_os("FFMPEG_DIR").expect("FFMPEG_DIR")).join("bin");
    for dll in FFMPEG_DLLS {
        std::fs::copy(ffmpeg.join(dll), dir.join(dll))
            .unwrap_or_else(|e| panic!("copy {dll} from {}: {e}", ffmpeg.display()));
    }
    exe
}

/// Prints the WARN, ERROR and decode-path lines of the app's logs, to explain a run that
/// did not use the hardware path.
fn print_problems(logs: &Path) {
    for e in std::fs::read_dir(logs).into_iter().flatten().flatten() {
        let text = std::fs::read_to_string(e.path()).unwrap_or_default();
        for line in text
            .lines()
            .filter(|l| l.contains("WARN") || l.contains("ERROR") || l.contains("decode path"))
        {
            println!("LOG {line}");
        }
    }
}

fn print_report(label: &str, r: &Report) {
    println!(
        "{label} first_present_ms={} private_ws_mb_60s={} tiles={} decode_paths={:?}",
        r.first_present_ms, r.private_ws_mb_60s, r.tiles, r.decode_paths
    );
}

#[test]
#[ignore = "perf: needs the release app and owner-class hardware"]
fn perf_report_two_2k_streams() {
    let Some(r) = run_perf(2, Grid::G4) else {
        return;
    };
    print_report("PERF", &r);
    if r.private_ws_mb_60s > 80.0 {
        println!("WARN: private working set above 80 MB");
    }
    assert!(
        r.first_present_ms < 1000.0,
        "first present took {} ms (limit 1000)",
        r.first_present_ms
    );
    // G1 limit, raised from 80 MB by the S1 spike, then to 125 MB (ADR-0005 addenda).
    assert!(
        r.private_ws_mb_60s < 125.0,
        "private working set {} MB after 60 s (limit 125)",
        r.private_ws_mb_60s
    );
    assert_eq!(r.tiles, 2, "tiles in the report");
    assert!(!r.decode_paths.is_empty(), "no decode path reported");
}

#[test]
#[ignore = "perf: informational, needs the release app and owner-class hardware"]
fn perf_report_sixteen_tiles_informational() {
    let Some(r) = run_perf(16, Grid::G16) else {
        return;
    };
    print_report("PERF-INFO 16 tiles:", &r);
}
