//! The helper conversation, with an in-memory pipe standing in for the process.

use camdeck_pano::manifest::{
    Exclusions, MANIFEST_FILE, MANIFEST_VERSION, Outcome, ScanManifest, ScanMode,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};

use super::*;

/// Runs [`talk`] against a fake helper that answers `lines`. Returns the result, the progress
/// seen and the request line the fake got.
async fn converse(lines: &[&str]) -> (Result<(), StitchError>, Vec<(u32, u32)>, String) {
    let (app_in, mut helper_in) = duplex(4096);
    let (mut helper_out, app_out) = duplex(4096);
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    // Written from its own task: a line longer than the pipe must not block the test. The
    // app may stop reading early, so a broken pipe here is expected.
    tokio::spawn(async move {
        let _ = helper_out.write_all(text.as_bytes()).await;
    });
    let mut seen = Vec::new();
    let res = talk(app_in, app_out, Path::new("scan-dir"), |d, t| {
        seen.push((d, t))
    })
    .await;
    let mut request = String::new();
    helper_in.read_to_string(&mut request).await.expect("read");
    (res, seen, request)
}

#[tokio::test]
async fn a_versioned_stitch_request_is_sent_and_progress_is_passed_on() {
    let (res, seen, request) = converse(&[
        r#"{"v":1,"event":"progress","stage":"features","done":1,"total":3}"#,
        r#"{"v":1,"event":"progress","stage":"features","done":3,"total":3}"#,
        r#"{"v":1,"event":"result","status":"ok"}"#,
    ])
    .await;
    assert_eq!(res, Ok(()));
    assert_eq!(seen, vec![(1, 3), (3, 3)]);
    let req: Request = serde_json::from_str(request.trim_end()).expect("one json line");
    assert_eq!(req.v, PROTOCOL_VERSION);
    assert_eq!(
        req.command,
        Command::Stitch {
            scan: "scan-dir".into()
        }
    );
    assert!(request.ends_with('\n'));
}

#[tokio::test]
async fn a_failed_job_carries_the_helpers_reason() {
    let (res, _, _) = converse(&[
        r#"{"v":1,"event":"result","status":"failed","reason":"chain_broken","detail":"x"}"#,
    ])
    .await;
    assert_eq!(res, Err(StitchError::Failed(FailReason::ChainBroken)));
    assert_eq!(
        StitchError::Failed(FailReason::ChainBroken).to_string(),
        "the frames do not overlap enough to be joined"
    );
}

#[tokio::test]
async fn a_helper_that_ends_without_a_result_fails() {
    let (res, _, _) =
        converse(&[r#"{"v":1,"event":"progress","stage":"x","done":0,"total":1}"#]).await;
    assert_eq!(res, Err(StitchError::Ended));
}

#[tokio::test]
async fn another_protocol_version_is_refused() {
    let (res, _, _) = converse(&[r#"{"v":2,"event":"result","status":"ok"}"#]).await;
    assert_eq!(res, Err(StitchError::Protocol));
}

#[tokio::test]
async fn a_garbled_line_is_refused() {
    let (res, _, _) = converse(&["not json"]).await;
    assert_eq!(res, Err(StitchError::Protocol));
}

#[tokio::test]
async fn a_locate_answer_to_a_stitch_is_refused() {
    let (res, _, _) =
        converse(&[r#"{"v":1,"event":"located","yaw":1.0,"pitch":2.0,"inliers":3}"#]).await;
    assert_eq!(res, Err(StitchError::Protocol));
}

#[tokio::test]
async fn an_endless_line_is_refused_without_reading_it_all() {
    let long = "x".repeat(MAX_LINE as usize + 10);
    let (res, _, _) = converse(&[&long]).await;
    assert_eq!(res, Err(StitchError::Protocol));
}

#[tokio::test(start_paused = true)]
async fn a_silent_helper_hits_the_timeout() {
    let (app_in, _helper_in) = duplex(4096);
    let (_helper_out, app_out) = duplex(4096);
    let job = talk(app_in, app_out, Path::new("scan-dir"), |_, _| {});
    let res = tokio::time::timeout(TIMEOUT, job).await;
    assert!(res.is_err(), "the fake clock runs past the job's limit");
}

/// A program that reads its input to the end and says nothing until then.
fn silent_program() -> PathBuf {
    let root = std::env::var_os("SystemRoot").expect("SystemRoot");
    Path::new(&root).join("System32").join("sort.exe")
}

/// Whether the process behind `stdout` is gone, while its input is still open.
async fn is_gone((_stdin, mut stdout): (ChildStdin, ChildStdout)) -> bool {
    let mut rest = Vec::new();
    let read = stdout.read_to_end(&mut rest);
    tokio::time::timeout(Duration::from_secs(10), read)
        .await
        .is_ok()
}

#[tokio::test]
async fn a_real_helper_past_its_limit_is_killed() {
    let tmp = tempfile::tempdir().expect("tmp");
    let (give, pipes) = tokio::sync::oneshot::channel();
    let limit = Duration::from_millis(200);
    let program = silent_program();
    let run = run_helper(&program, tmp.path(), limit, |i, o| async move {
        let _ = give.send((i, o));
        std::future::pending::<Result<(), StitchError>>().await
    });
    assert!(matches!(run.await, Err(StitchError::Timeout)));
    assert!(is_gone(pipes.await.expect("started")).await);
}

#[tokio::test]
async fn a_real_helper_is_killed_when_its_caller_is_cancelled() {
    let tmp = tempfile::tempdir().expect("tmp");
    let dir = tmp.path().to_owned();
    let (give, pipes) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(async move {
        run_helper(&silent_program(), &dir, TIMEOUT, |i, o| async move {
            let _ = give.send((i, o));
            std::future::pending::<Result<(), StitchError>>().await
        })
        .await
    });
    let pipes = pipes.await.expect("started");
    task.abort();
    assert!(is_gone(pipes).await);
}

fn manifest(stitch: Option<StitchResult>) -> ScanManifest {
    ScanManifest {
        version: MANIFEST_VERSION,
        id: "20261210-010910-aaaa".into(),
        device_id: "0123456789abcdef".into(),
        created: "2026-12-10T01:09:10Z".into(),
        mode: ScanMode::Preset,
        outcome: Outcome::Done,
        abort_reason: None,
        hfov_prior_deg: 90.0,
        home_preset: Some(1),
        exclusions: Exclusions::default(),
        frames: Vec::new(),
        stitch,
        parked: Some(true),
        origin: None,
    }
}

fn result(status: StitchStatus) -> StitchResult {
    StitchResult {
        status,
        focal_px: 800.0,
        hfov_deg: None,
        width: 4000,
        height: 1000,
        yaw_range_deg: [-90.0, 90.0],
        pitch_range_deg: [-20.0, 20.0],
        poses: Vec::new(),
        unregistered: Vec::new(),
    }
}

fn write(dir: &Path, m: &ScanManifest) {
    std::fs::write(dir.join(MANIFEST_FILE), m.to_json().expect("json")).expect("write");
}

#[test]
fn the_helpers_stitch_section_is_read_back() {
    let tmp = tempfile::tempdir().expect("tmp");
    write(tmp.path(), &manifest(Some(result(StitchStatus::Ok))));
    assert_eq!(read_result(tmp.path()), Ok(result(StitchStatus::Ok)));
}

#[test]
fn a_missing_or_failed_stitch_section_is_not_a_panorama() {
    let tmp = tempfile::tempdir().expect("tmp");
    assert_eq!(read_result(tmp.path()), Err(StitchError::Result));
    write(tmp.path(), &manifest(None));
    assert_eq!(read_result(tmp.path()), Err(StitchError::Result));
    write(tmp.path(), &manifest(Some(result(StitchStatus::Failed))));
    assert_eq!(read_result(tmp.path()), Err(StitchError::Result));
}
