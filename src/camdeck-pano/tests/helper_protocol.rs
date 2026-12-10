//! The built `peeper-stitch` process: protocol, version check, timeout, idle exit.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

mod common;

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use camdeck_pano::protocol::{FailReason, JobStatus, Reply, ReplyBody};
use common::{camera, scene, sweep, write};

fn spawn(args: &[&str]) -> Child {
    Command::new(env!("CARGO_BIN_EXE_peeper-stitch"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn helper")
}

fn send(child: &mut Child, line: &str) {
    let stdin = child.stdin.as_mut().expect("stdin");
    writeln!(stdin, "{line}").expect("write");
    stdin.flush().expect("flush");
}

fn replies(child: &mut Child) -> Vec<Reply> {
    let out = child.stdout.take().expect("stdout");
    BufReader::new(out)
        .lines()
        .map(|l| serde_json::from_str(&l.expect("line")).expect("reply"))
        .collect()
}

fn scan_folder() -> tempfile::TempDir {
    let cam = camera(&scene(), 0.0, 0.0);
    let (frames, _) = sweep(&cam, &[1000, 1000]);
    let dir = tempfile::tempdir().expect("dir");
    write(dir.path(), &frames);
    dir
}

#[test]
fn a_stitch_job_streams_progress_and_ends_with_one_result() {
    let dir = scan_folder();
    let mut child = spawn(&[]);
    let path = dir.path().to_string_lossy().replace('\\', "/");
    send(
        &mut child,
        &format!(r#"{{"v":1,"cmd":"stitch","scan":"{path}"}}"#),
    );
    send(&mut child, r#"{"v":1,"cmd":"quit"}"#);
    let all = replies(&mut child);
    assert!(child.wait().expect("wait").success());
    let (last, progress) = all.split_last().expect("replies");
    assert!(
        matches!(
            last.body,
            ReplyBody::Result {
                status: JobStatus::Ok,
                ..
            }
        ),
        "{last:?}"
    );
    let stages: Vec<&str> = progress
        .iter()
        .map(|r| match &r.body {
            ReplyBody::Progress { stage, .. } => stage.as_str(),
            other => panic!("only progress before the result, got {other:?}"),
        })
        .collect();
    assert!(
        stages.contains(&"features") && stages.contains(&"matching") && stages.contains(&"render"),
        "{stages:?}"
    );
    assert!(dir.path().join("panorama.jpg").is_file());
}

#[test]
fn a_wrong_version_is_refused_without_running_anything() {
    let dir = scan_folder();
    let mut child = spawn(&[]);
    let path = dir.path().to_string_lossy().replace('\\', "/");
    send(
        &mut child,
        &format!(r#"{{"v":99,"cmd":"stitch","scan":"{path}"}}"#),
    );
    send(&mut child, r#"{"v":1,"cmd":"quit"}"#);
    let all = replies(&mut child);
    child.wait().expect("wait");
    assert_eq!(all.len(), 1);
    assert!(matches!(
        all[0].body,
        ReplyBody::Result {
            reason: Some(FailReason::UnsupportedVersion),
            ..
        }
    ));
    assert!(!dir.path().join("panorama.jpg").exists());
}

#[test]
fn a_job_over_its_time_limit_fails_with_a_timeout() {
    let dir = scan_folder();
    let mut child = spawn(&["--job-timeout-ms", "1"]);
    let path = dir.path().to_string_lossy().replace('\\', "/");
    send(
        &mut child,
        &format!(r#"{{"v":1,"cmd":"stitch","scan":"{path}"}}"#),
    );
    send(&mut child, r#"{"v":1,"cmd":"quit"}"#);
    let all = replies(&mut child);
    child.wait().expect("wait");
    let last = all.last().expect("reply");
    assert!(
        matches!(
            last.body,
            ReplyBody::Result {
                status: JobStatus::Failed,
                reason: Some(FailReason::Timeout),
                ..
            }
        ),
        "{last:?}"
    );
}

#[test]
fn the_helper_exits_when_idle_and_when_its_input_closes() {
    let mut idle = spawn(&["--idle-ms", "300"]);
    let started = Instant::now();
    assert!(idle.wait().expect("wait").success());
    assert!(started.elapsed() < Duration::from_secs(10), "idle exit");

    let mut closed = spawn(&[]);
    drop(closed.stdin.take());
    assert!(closed.wait().expect("wait").success());
}

#[test]
fn bad_options_exit_with_an_error() {
    let mut child = spawn(&["--bogus", "1"]);
    assert_eq!(child.wait().expect("wait").code(), Some(2));
}

fn send_raw(child: &mut Child, bytes: &[u8]) {
    let stdin = child.stdin.as_mut().expect("stdin");
    stdin.write_all(bytes).expect("write");
    stdin.flush().expect("flush");
}

fn failure_reasons(all: &[Reply]) -> Vec<Option<FailReason>> {
    all.iter()
        .map(|r| match &r.body {
            ReplyBody::Result { reason, .. } => *reason,
            other => panic!("unexpected {other:?}"),
        })
        .collect()
}

#[test]
fn an_oversized_line_gets_bad_request_and_the_helper_keeps_serving() {
    let mut child = spawn(&[]);
    let mut huge = vec![b'a'; 300_000];
    huge.push(b'\n');
    send_raw(&mut child, &huge);
    send(&mut child, "not json");
    send(&mut child, r#"{"v":1,"cmd":"quit"}"#);
    let all = replies(&mut child);
    assert!(child.wait().expect("wait").success());
    assert_eq!(
        failure_reasons(&all),
        [Some(FailReason::BadRequest), Some(FailReason::BadRequest)]
    );
}

#[test]
fn a_non_utf8_line_gets_an_error_reply_instead_of_ending_the_helper() {
    let mut child = spawn(&[]);
    send_raw(&mut child, b"{\"v\":1,\"cmd\":\"\xff\xfe\"}\n");
    send(&mut child, r#"{"v":1,"cmd":"quit"}"#);
    let all = replies(&mut child);
    assert!(child.wait().expect("wait").success());
    assert_eq!(failure_reasons(&all), [Some(FailReason::BadRequest)]);
}

#[test]
fn malformed_json_and_unknown_commands_are_bad_requests() {
    let mut child = spawn(&[]);
    send(&mut child, r#"{"v":1,"cmd":"stitch""#);
    send(&mut child, r#"{"v":1,"cmd":"format_disk"}"#);
    send(&mut child, r#"{"v":1,"cmd":"quit"}"#);
    let all = replies(&mut child);
    assert!(child.wait().expect("wait").success());
    assert_eq!(
        failure_reasons(&all),
        [Some(FailReason::BadRequest), Some(FailReason::BadRequest)]
    );
}

#[test]
fn locate_refuses_a_frame_path_that_leaves_the_scan_folder() {
    let dir = scan_folder();
    let outside = tempfile::tempdir().expect("outside");
    std::fs::write(outside.path().join("x.jpg"), b"x").expect("file");
    let mut child = spawn(&[]);
    let path = dir.path().to_string_lossy().replace('\\', "/");
    for frame in ["../x.jpg", "/etc/passwd", "C:/Windows/win.ini"] {
        send(
            &mut child,
            &format!(r#"{{"v":1,"cmd":"locate","scan":"{path}","frame":"{frame}"}}"#),
        );
    }
    send(&mut child, r#"{"v":1,"cmd":"quit"}"#);
    let all = replies(&mut child);
    assert!(child.wait().expect("wait").success());
    assert_eq!(failure_reasons(&all), [Some(FailReason::BadScan); 3]);
}
