//! Tests for the 3D build runner, with a fake helper over in-memory pipes.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use camdeck_bridge::host::spawner::{ChildControl, ChildHandle};
use camdeck_geo::grid::PackedGrid;
use camdeck_geo::{Estimate, Source};
use camdeck_pano::protocol::build3d::{FailReason, Resolution, VERSION};
use camdeck_sitemap::key::CameraKey;
use camdeck_sitemap::model::Origin;
use futures::future::BoxFuture;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use super::*;
use crate::build3d::install::FsSiteInstall;

const OK: &str = r#"{"v":1,"event":"result","status":"ok"}"#;
const FAILED: &str = r#"{"v":1,"event":"result","status":"failed","reason":"io"}"#;
const PROGRESS: &str = r#"{"v":1,"event":"progress","stage":"site","fraction":0.5,"eta_s":10}"#;

/// A site file with synthetic content; `scale` tells two sites apart.
fn site(scale: f32) -> SiteFile {
    SiteFile::new(
        Origin {
            camera: CameraKey("a".into()),
        },
        BTreeMap::new(),
        PackedGrid {
            origin: [-1, -2],
            w: 2,
            h: 2,
            kinds: vec![0, 1, 1, 2],
            cams: vec![0, 1, 3, 2],
        },
        vec![],
        Estimate {
            value: scale,
            cov: 0.25,
            source: Source::Default,
        },
        1_800_000_000,
    )
}

fn site_bytes(scale: f32) -> Vec<u8> {
    site(scale).to_bytes().expect("bytes")
}

/// What the fake helper does after it has read the request.
#[derive(Clone)]
enum Script {
    /// Send these lines, then exit.
    Lines(Vec<String>),
    /// Send these lines, then run until killed.
    Hang(Vec<String>),
}

struct Control {
    killed: Arc<AtomicBool>,
    peak: Option<u64>,
}

impl ChildControl for Control {
    fn kill(&self) {
        self.killed.store(true, Ordering::SeqCst);
    }

    fn wait(&self) -> BoxFuture<'static, Option<i32>> {
        Box::pin(std::future::ready(None))
    }

    fn pid(&self) -> u32 {
        1
    }

    fn peak_memory_bytes(&self) -> Option<u64> {
        self.peak
    }
}

struct FakeLauncher {
    script: Script,
    peak: Option<u64>,
    fail: Option<io::ErrorKind>,
    /// Runs when the helper starts: a stand-in for the owner editing during the build.
    on_launch: Option<Box<dyn Fn() + Send + Sync>>,
    calls: Mutex<Vec<(Vec<String>, u32)>>,
    killed: Arc<AtomicBool>,
}

impl FakeLauncher {
    fn new(script: Script) -> Self {
        Self {
            script,
            peak: None,
            fail: None,
            on_launch: None,
            calls: Mutex::new(Vec::new()),
            killed: Arc::new(AtomicBool::new(false)),
        }
    }

    fn lines(lines: &[&str]) -> Self {
        Self::new(Script::Lines(
            lines.iter().map(|l| (*l).to_owned()).collect(),
        ))
    }

    fn calls(&self) -> Vec<(Vec<String>, u32)> {
        self.calls.lock().expect("calls").clone()
    }
}

impl Launcher for FakeLauncher {
    fn launch(&self, args: &[String], memory_mb: u32) -> io::Result<Child> {
        self.calls
            .lock()
            .expect("calls")
            .push((args.to_vec(), memory_mb));
        if let Some(kind) = self.fail {
            return Err(io::Error::from(kind));
        }
        if let Some(hook) = &self.on_launch {
            hook();
        }
        let (app_in, helper_in) = tokio::io::duplex(1 << 16);
        let (helper_out, app_out) = tokio::io::duplex(1 << 16);
        let script = self.script.clone();
        tokio::spawn(async move {
            let mut helper_out = helper_out;
            let mut request = String::new();
            let mut reader = BufReader::new(helper_in);
            let _ = reader.read_line(&mut request).await;
            let (Script::Lines(lines) | Script::Hang(lines)) = &script;
            for line in lines {
                let _ = helper_out.write_all(format!("{line}\n").as_bytes()).await;
            }
            if matches!(script, Script::Hang(_)) {
                std::future::pending::<()>().await;
            }
        });
        Ok(Child {
            stdin: Box::new(app_in),
            stdout: Box::new(app_out),
            stderr: Box::new(tokio::io::empty()),
            handle: ChildHandle::new(Control {
                killed: Arc::clone(&self.killed),
                peak: self.peak,
            }),
        })
    }
}

/// A data folder holding a 2D site file, and the job that points at it.
struct Fixture {
    dir: tempfile::TempDir,
    installer: FsSiteInstall,
    job: Job,
    original: Vec<u8>,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let installer = FsSiteInstall::new(dir.path());
        let original = site_bytes(1.0);
        installer.install(&original).expect("seed");
        let profile = Profile {
            threads: 4,
            resolution: Resolution::Full,
        };
        let job = build_job(dir.path(), &profile);
        std::fs::create_dir_all(&job.work).expect("work");
        Self {
            dir,
            installer,
            job,
            original,
        }
    }

    fn write_result(&self, bytes: &[u8]) {
        std::fs::write(Path::new(&self.job.work).join(RESULT_FILE), bytes).expect("result");
    }

    fn site_on_disk(&self) -> Vec<u8> {
        std::fs::read(site_path(self.dir.path())).expect("site")
    }

    async fn run(&self, launcher: &FakeLauncher) -> Outcome {
        run_with_timeout(
            launcher,
            &self.job,
            &self.installer,
            Duration::from_secs(30),
            |_| {},
        )
        .await
    }
}

#[tokio::test]
async fn memory_cap_applied_to_3d_command() {
    let fx = Fixture::new();
    fx.write_result(&site_bytes(2.0));
    let launcher = FakeLauncher::lines(&[OK]);
    assert_eq!(fx.run(&launcher).await.result, Ok(()));
    // Literal values, not the constants: the test fails if the cap or the command changes.
    assert_eq!(launcher.calls(), vec![(vec!["build3d".to_owned()], 2048)]);
}

#[tokio::test]
async fn an_ok_build_installs_its_result_and_reports_progress() {
    let fx = Fixture::new();
    let built = site_bytes(2.0);
    fx.write_result(&built);
    let launcher = FakeLauncher::lines(&[PROGRESS, OK]);
    let mut seen = Vec::new();
    let outcome = run_with_timeout(
        &launcher,
        &fx.job,
        &fx.installer,
        Duration::from_secs(30),
        |p| seen.push(p),
    )
    .await;
    assert_eq!(outcome.result, Ok(()));
    assert_eq!(fx.site_on_disk(), built);
    assert_ne!(fx.site_on_disk(), fx.original);
    assert_eq!(outcome.peak_memory_bytes, None);
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].stage, "site");
    assert!(launcher.killed.load(Ordering::SeqCst));
}

#[tokio::test]
async fn peak_memory_is_reported_in_the_outcome() {
    let fx = Fixture::new();
    fx.write_result(&site_bytes(2.0));
    let mut launcher = FakeLauncher::lines(&[OK]);
    launcher.peak = Some(1_500_000_000);
    let outcome = fx.run(&launcher).await;
    assert_eq!(outcome.result, Ok(()));
    assert_eq!(outcome.peak_memory_bytes, Some(1_500_000_000));
}

#[tokio::test]
async fn peak_memory_is_reported_when_the_build_fails_too() {
    // An out-of-memory helper ends without a result: the peak is what explains it.
    let fx = Fixture::new();
    let mut launcher = FakeLauncher::lines(&[PROGRESS]);
    launcher.peak = Some(2_147_000_000);
    let outcome = fx.run(&launcher).await;
    assert_eq!(outcome.result, Err(Build3dError::Ended));
    assert_eq!(outcome.peak_memory_bytes, Some(2_147_000_000));
}

#[tokio::test(start_paused = true)]
async fn a_timeout_kills_the_helper_and_leaves_the_site_file() {
    let fx = Fixture::new();
    // A result file from an earlier run is there; a timed-out build must not install it.
    fx.write_result(&site_bytes(2.0));
    let mut launcher = FakeLauncher::new(Script::Hang(vec![PROGRESS.into()]));
    launcher.peak = Some(900_000_000);
    let outcome = run_with_timeout(
        &launcher,
        &fx.job,
        &fx.installer,
        Duration::from_secs(60),
        |_| {},
    )
    .await;
    assert_eq!(outcome.result, Err(Build3dError::Timeout));
    assert!(launcher.killed.load(Ordering::SeqCst));
    assert_eq!(fx.site_on_disk(), fx.original);
    assert_eq!(outcome.peak_memory_bytes, Some(900_000_000));
}

#[tokio::test(start_paused = true)]
async fn helper_failure_leaves_2d_map_untouched() {
    // A failed result, a crash (the pipe closes), a timeout, an invalid result file and a
    // missing result file: in every case the 2D site file is byte for byte as it was.
    let cases: Vec<(&str, Script, Option<&[u8]>, Build3dError)> = vec![
        (
            "failed result",
            Script::Lines(vec![FAILED.into()]),
            Some(b"unused".as_slice()),
            Build3dError::Failed(Some(FailReason::Io)),
        ),
        (
            "crash",
            Script::Lines(vec![PROGRESS.into()]),
            None,
            Build3dError::Ended,
        ),
        (
            "timeout",
            Script::Hang(vec![PROGRESS.into()]),
            None,
            Build3dError::Timeout,
        ),
        (
            "invalid result json",
            Script::Lines(vec![OK.into()]),
            Some(b"{ not a site file".as_slice()),
            Build3dError::BadResult,
        ),
        (
            "missing result file",
            Script::Lines(vec![OK.into()]),
            None,
            Build3dError::BadResult,
        ),
    ];
    for (name, script, result, expected) in cases {
        let fx = Fixture::new();
        if let Some(bytes) = result {
            fx.write_result(bytes);
        }
        let launcher = FakeLauncher::new(script);
        let got = run_with_timeout(
            &launcher,
            &fx.job,
            &fx.installer,
            Duration::from_secs(5),
            |_| {},
        )
        .await;
        assert_eq!(got.result, Err(expected), "{name}");
        assert_eq!(fx.site_on_disk(), fx.original, "{name}");
        assert!(launcher.killed.load(Ordering::SeqCst), "{name}: killed");
    }
}

#[tokio::test]
async fn a_newer_result_file_is_not_installed() {
    let fx = Fixture::new();
    let mut value: serde_json::Value = serde_json::from_slice(&site_bytes(2.0)).expect("json");
    value["version"] = serde_json::json!(999);
    fx.write_result(&serde_json::to_vec(&value).expect("bytes"));
    let got = fx.run(&FakeLauncher::lines(&[OK])).await.result;
    assert_eq!(got, Err(Build3dError::BadResult));
    assert_eq!(fx.site_on_disk(), fx.original);
}

#[tokio::test]
async fn protocol_version_mismatch_rejected() {
    for line in [
        r#"{"v":2,"event":"warp","x":1}"#,
        r#"{"v":0,"event":"progress","stage":"site","fraction":0.1}"#,
    ] {
        let fx = Fixture::new();
        fx.write_result(&site_bytes(2.0));
        let got = fx.run(&FakeLauncher::lines(&[line, OK])).await.result;
        let found = if line.contains("\"v\":2") { 2 } else { 0 };
        assert_eq!(got, Err(Build3dError::VersionMismatch { found }), "{line}");
        assert_ne!(found, VERSION);
        assert_eq!(fx.site_on_disk(), fx.original, "{line}");
    }
}

#[tokio::test]
async fn an_edit_during_the_build_blocks_the_install() {
    let fx = Fixture::new();
    fx.write_result(&site_bytes(2.0));
    let edited = site_bytes(3.0);
    let path = site_path(fx.dir.path());
    let edit = edited.clone();
    let mut launcher = FakeLauncher::lines(&[OK]);
    launcher.on_launch = Some(Box::new(move || {
        std::fs::write(&path, &edit).expect("edit");
    }));
    let got = fx.run(&launcher).await.result;
    assert_eq!(got, Err(Build3dError::Stale));
    assert_eq!(fx.site_on_disk(), edited);
}

#[tokio::test]
async fn a_helper_that_is_not_there_or_will_not_start_is_reported() {
    let fx = Fixture::new();
    let mut launcher = FakeLauncher::lines(&[OK]);
    launcher.fail = Some(io::ErrorKind::NotFound);
    assert_eq!(fx.run(&launcher).await.result, Err(Build3dError::Missing));
    launcher.fail = Some(io::ErrorKind::PermissionDenied);
    assert_eq!(fx.run(&launcher).await.result, Err(Build3dError::Start));
    assert_eq!(fx.site_on_disk(), fx.original);
}

#[tokio::test]
async fn an_unreadable_site_file_stops_the_build_before_it_starts() {
    let fx = Fixture::new();
    std::fs::remove_file(site_path(fx.dir.path())).expect("remove");
    std::fs::create_dir(site_path(fx.dir.path())).expect("dir in the way");
    let launcher = FakeLauncher::lines(&[OK]);
    let outcome = fx.run(&launcher).await;
    assert_eq!(outcome.result, Err(Build3dError::Site));
    assert_eq!(outcome.peak_memory_bytes, None);
    assert!(launcher.calls().is_empty());
}

#[test]
fn the_job_points_at_the_site_file_and_work_folder() {
    let root = Path::new("data");
    let job = build_job(
        root,
        &Profile {
            threads: 2,
            resolution: Resolution::Half,
        },
    );
    assert_eq!(Path::new(&job.site), site_path(root));
    assert_eq!(Path::new(&job.work), work_dir(root));
    assert_eq!(job.threads, 2);
    assert_eq!(job.resolution, Resolution::Half);
}

#[test]
fn the_helper_is_found_only_beside_the_app() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app = dir.path().join("peeper.exe");
    assert_eq!(helper_beside(&app), Err(Build3dError::Missing));
    std::fs::write(dir.path().join(HELPER), b"x").expect("helper");
    assert_eq!(helper_beside(&app), Ok(dir.path().join(HELPER)));
}
