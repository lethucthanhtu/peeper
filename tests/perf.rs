//! Integration tests: perf (ignored; run on owner-class hardware).
//!
//! Launches the release `camdeck` binary with `--perf-report <file>` against a local MediaMTX
//! that republishes the 1440p HEVC fixture, then checks the numbers it wrote (G1: first present
//! under 1 s, private working set under 125 MB). Run with
//! `cargo test --release -p camdeck-tests --test perf -- --ignored --nocapture`.
//! The run stores the fake `FAKE-CODE-123` in Windows
//! Credential Manager under test-only refs (`lan/camdeck-perf-test-N`) and removes them again,
//! even on panic. The value is never printed.
#![forbid(unsafe_code)]

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use camdeck_config::keyring_store::KeyringSecretStore;
use camdeck_config::model::{
    CameraConfig, CameraDetection, Config, DetectDevice, DetectMode, Grid, Layout,
};
use camdeck_config::paths::DataDir;
use camdeck_config::store::ConfigStore;
use camdeck_core::caps::DecodeMode;
use camdeck_core::ids::{CredentialRef, DeviceId, PresetKey, ProviderId};
use camdeck_core::secret::SecretStore;
use secrecy::SecretString;
use serde::Deserialize;

use support::mediamtx::{Fixture, MediaMtx};
use support::{bin_path, temp_home};

const FFMPEG_DLLS: [&str; 5] = [
    "avcodec-63.dll",
    "avformat-63.dll",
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
/// How long `map_eval --burn` loads the CPU during the frame-drop run: longer than one app run.
const BURN_SECS: u64 = 150;
/// Frame drops may rise by at most this many percentage points under a build (ADR-0073).
const MAX_DROP_RISE_PP: f64 = 1.0;

/// The JSON the app writes for `--perf-report`.
#[derive(Debug, Deserialize)]
struct Report {
    first_present_ms: f64,
    private_ws_mb_60s: f64,
    working_set_mb_60s: f64,
    private_bytes_mb_60s: f64,
    working_set_mb_30s: f64,
    private_bytes_mb_30s: f64,
    peak_working_set_mb: f64,
    peak_private_bytes_mb: f64,
    decode_paths: Vec<String>,
    tiles: u64,
    frames_presented: u64,
    frames_skipped: u64,
    frame_drop_pct: f64,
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

/// Settings that change what the app holds in memory.
#[derive(Clone, Copy, Debug, Default)]
struct Scenario {
    /// `[performance] eco`.
    eco: bool,
    /// Object detection on every camera, on this device; `None` leaves detection off.
    detect: Option<DetectDevice>,
    /// `[media] decode`; `None` keeps the default.
    decode: Option<DecodeMode>,
}

/// Saves a config with `n` LAN cameras (alternating `cam1`/`cam2`) and a layout that puts them
/// on page 0 of `grid`.
fn write_home(home: &std::path::Path, port: u16, n: usize, grid: Grid, scenario: Scenario) {
    let store = ConfigStore::new(DataDir::resolve(Some(home.into()), home));
    let mut config = Config::default();
    config.performance.eco = scenario.eco;
    if let Some(decode) = scenario.decode {
        config.media.decode = decode;
    }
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
        if let Some(device) = scenario.detect {
            config.detection.enabled = true;
            config.detection.device = device;
            let cam = CameraDetection {
                mode: DetectMode::Objects,
                ..CameraDetection::default()
            };
            config.detection.set_camera(&id, cam);
        }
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
    run_scenario(n, grid, Scenario::default())
}

/// [`run_perf`] with `scenario` applied to the saved config.
fn run_scenario(n: usize, grid: Grid, scenario: Scenario) -> Option<Report> {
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
    write_home(home.path(), port, n, grid, scenario);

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

    // `CAMDECK_PERF_SAMPLE_SECS` (inherited by the app) makes the run longer on purpose.
    let timeout = APP_TIMEOUT
        + std::env::var("CAMDECK_PERF_SAMPLE_SECS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map_or(Duration::ZERO, Duration::from_secs);
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll camdeck") {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("camdeck did not exit within {timeout:?}");
        }
        std::thread::sleep(POLL);
    };

    let text = std::fs::read_to_string(&report_path)
        .unwrap_or_else(|e| panic!("no perf report ({status}): {e}"));
    let report: Report = serde_json::from_str(&text).expect("parse perf report");
    if !report.decode_paths.iter().any(|p| p == "hw") {
        print_problems(&home.path().join("logs"));
    }
    print_log_lines(&home.path().join("logs"), &["perf memory"]);
    if scenario.detect.is_some() {
        print_log_lines(
            &home.path().join("logs"),
            &["detection model loaded", "GPU against CPU speed"],
        );
    }
    drop(mtx);
    Some(report)
}

/// [`run_perf`] while `map_eval --burn` loads the CPU like a map build (synthetic load: the
/// helper's thread count, not the helper itself).
fn run_perf_under_build(n: usize, grid: Grid) -> Option<Report> {
    let mut burn = Command::new(bin_path("map_eval"))
        .args(["--burn", &BURN_SECS.to_string()])
        .spawn()
        .expect("spawn map_eval --burn");
    let report = run_perf(n, grid);
    let _ = burn.kill();
    let _ = burn.wait();
    report
}

/// Copies `camdeck.exe` and the FFmpeg DLLs from `%FFMPEG_DIR%\bin` into `dir`, the layout
/// packaging ships: the app only decodes when the DLLs sit next to it.
fn stage_app(dir: &Path) -> PathBuf {
    let exe = dir.join("peeper.exe");
    std::fs::copy(bin_path("peeper"), &exe).expect("copy peeper.exe");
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

/// Prints the lines of the app's logs that contain one of `needles` (for example the engine the
/// detection model ended up on).
fn print_log_lines(logs: &Path, needles: &[&str]) {
    for e in std::fs::read_dir(logs).into_iter().flatten().flatten() {
        let text = std::fs::read_to_string(e.path()).unwrap_or_default();
        for line in text
            .lines()
            .filter(|l| needles.iter().any(|n| l.contains(n)))
        {
            println!("LOG {line}");
        }
    }
}

fn print_report(label: &str, r: &Report) {
    println!(
        "{label} first_present_ms={} ws30={:.0} ws60={:.0} peak_ws={:.0} private_ws60={:.0} \
         pb30={:.0} pb60={:.0} peak_pb={:.0} tiles={} decode_paths={:?} presented={} \
         skipped={} drop_pct={:.2}",
        r.first_present_ms,
        r.working_set_mb_30s,
        r.working_set_mb_60s,
        r.peak_working_set_mb,
        r.private_ws_mb_60s,
        r.private_bytes_mb_30s,
        r.private_bytes_mb_60s,
        r.peak_private_bytes_mb,
        r.tiles,
        r.decode_paths,
        r.frames_presented,
        r.frames_skipped,
        r.frame_drop_pct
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
    assert!(r.frames_presented > 0, "no frame presented");

    // Frame drops while a synthetic map build loads the CPU (ADR-0073). Drops are decoded
    // frames the UI never showed (seq gaps), not frames lost before decode.
    let Some(b) = run_perf_under_build(2, Grid::G4) else {
        return;
    };
    print_report("PERF under synthetic build:", &b);
    assert!(
        b.frame_drop_pct <= r.frame_drop_pct + MAX_DROP_RISE_PP,
        "frame drops {:.2} % under a build, baseline {:.2} % (limit +{MAX_DROP_RISE_PP} pp)",
        b.frame_drop_pct,
        r.frame_drop_pct
    );
    assert!(
        b.first_present_ms < 1000.0,
        "first present under a build took {} ms (limit 1000)",
        b.first_present_ms
    );
}

#[test]
#[ignore = "perf: informational, needs the release app and owner-class hardware"]
fn perf_report_sixteen_tiles_informational() {
    let Some(r) = run_perf(16, Grid::G16) else {
        return;
    };
    print_report("PERF-INFO 16 tiles:", &r);
}

/// Memory of two 2K streams with Eco and object detection off or on (ADR-0034), and with each
/// decode mode (`decode-auto`, `decode-gpu`, `decode-cpu`). Informational:
/// it prints one line per scenario and asserts nothing, so the numbers can be compared across
/// builds. `PEEPER_MEM_MATRIX` picks a subset, for example `off,eco+objects` (default: all).
#[test]
#[ignore = "perf: informational, needs the release app and owner-class hardware"]
fn perf_memory_matrix_two_streams_informational() {
    let eco = Scenario {
        eco: true,
        ..Scenario::default()
    };
    let objects = |eco: bool, device| Scenario {
        eco,
        detect: Some(device),
        ..Scenario::default()
    };
    let decode = |mode| Scenario {
        decode: Some(mode),
        ..Scenario::default()
    };
    let all = [
        ("off", Scenario::default()),
        ("eco", eco),
        ("objects", objects(false, DetectDevice::Auto)),
        ("eco+objects", objects(true, DetectDevice::Auto)),
        ("eco+objects-cpu", objects(true, DetectDevice::Cpu)),
        ("decode-auto", decode(DecodeMode::Auto)),
        ("decode-gpu", decode(DecodeMode::Gpu)),
        ("decode-cpu", decode(DecodeMode::Cpu)),
    ];
    let pick = std::env::var("PEEPER_MEM_MATRIX").ok();
    for (label, scenario) in all {
        if pick
            .as_deref()
            .is_some_and(|p| !p.split(',').any(|x| x == label))
        {
            continue;
        }
        let Some(r) = run_scenario(2, Grid::G4, scenario) else {
            return;
        };
        print_report(&format!("MEM {label}:"), &r);
    }
}
