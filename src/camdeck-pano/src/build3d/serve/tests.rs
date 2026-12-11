use std::path::Path;
use std::sync::mpsc;

use serde_json::Value;

use super::*;
use crate::build3d::{BuildError, Stage, StageCtx};
use crate::protocol::build3d::{RESULT_FILE, Resolution, Status};

fn quick() -> Build3dConfig {
    Build3dConfig {
        idle_timeout: Duration::from_millis(200),
        on_stuck: || {},
        ..Build3dConfig::default()
    }
}

fn serve_lines(inputs: Vec<Input>, cfg: &Build3dConfig, pipeline: &Pipeline) -> Vec<Reply> {
    let (tx, rx) = mpsc::sync_channel(inputs.len() + 1);
    for input in inputs {
        tx.send(input).expect("send");
    }
    drop(tx);
    let mut out = Vec::new();
    serve_one(&rx, &mut out, cfg, pipeline).expect("serve");
    String::from_utf8(out)
        .expect("utf8")
        .lines()
        .map(|l| serde_json::from_str(l).expect("reply line"))
        .collect()
}

fn request(dir: &Path) -> String {
    let site = dir.join("site.json");
    std::fs::write(&site, r#"{"cameras":[]}"#).expect("site");
    let job = Job {
        site: site.to_string_lossy().into_owned(),
        work: dir.join("build3d").to_string_lossy().into_owned(),
        threads: 2,
        resolution: Resolution::Half,
    };
    serde_json::to_string(&Request::new(job)).expect("request")
}

fn failure(reply: &Reply) -> Option<FailReason> {
    match &reply.body {
        ReplyBody::Result {
            status: Status::Failed,
            reason,
            ..
        } => *reason,
        _ => None,
    }
}

#[test]
fn protocol_version_mismatch_rejected() {
    let dir = tempfile::tempdir().expect("temp dir");
    let mut line: Value = serde_json::from_str(&request(dir.path())).expect("json");
    line["v"] = Value::from(VERSION + 1);

    let replies = serve_lines(
        vec![Input::Line(line.to_string())],
        &quick(),
        &Pipeline::first_build(),
    );

    assert_eq!(replies.len(), 1);
    assert_eq!(failure(&replies[0]), Some(FailReason::UnsupportedVersion));
    assert!(!dir.path().join("build3d").exists(), "nothing ran");
}

#[test]
fn bad_requests_are_answered_and_nothing_runs() {
    for input in [
        Input::Line("not json".into()),
        Input::Line(r#"{"site":"a","work":"b","threads":1,"resolution":"full"}"#.into()),
        Input::Line(r#"{"v":1,"site":"a"}"#.into()),
        Input::Rejected("too long".into()),
    ] {
        let replies = serve_lines(vec![input.clone()], &quick(), &Pipeline::first_build());
        assert_eq!(replies.len(), 1, "{input:?}");
        assert_eq!(
            failure(&replies[0]),
            Some(FailReason::BadRequest),
            "{input:?}"
        );
    }
}

#[test]
fn a_build_reports_progress_and_ends_with_ok() {
    let dir = tempfile::tempdir().expect("temp dir");

    let replies = serve_lines(
        vec![Input::Line(request(dir.path()))],
        &quick(),
        &Pipeline::first_build(),
    );

    assert!(matches!(
        replies.first().map(|r| &r.body),
        Some(ReplyBody::Progress { .. })
    ));
    assert_eq!(replies.last(), Some(&Reply::ok()));
    assert!(replies.iter().all(|r| r.v == VERSION));
    assert!(dir.path().join("build3d").join(RESULT_FILE).is_file());
}

/// Reports progress 1000 times as fast as it can.
struct Chatty;

impl Stage for Chatty {
    fn name(&self) -> &'static str {
        "chatty"
    }

    fn run(&self, ctx: &mut StageCtx<'_>, input: Value) -> Result<Value, BuildError> {
        for i in 0..1000u16 {
            ctx.progress(f32::from(i) / 1000.0);
        }
        Ok(input)
    }
}

#[test]
fn progress_lines_are_throttled() {
    let dir = tempfile::tempdir().expect("temp dir");

    let replies = serve_lines(
        vec![Input::Line(request(dir.path()))],
        &quick(),
        &Pipeline::new(vec![Box::new(Chatty)]),
    );

    // A fast build sends its first progress line and its result, nothing in between.
    assert_eq!(replies.len(), 2, "{replies:?}");
    assert_eq!(replies.last(), Some(&Reply::ok()));
}

#[test]
fn a_timeout_is_a_typed_failure() {
    let dir = tempfile::tempdir().expect("temp dir");
    let cfg = Build3dConfig {
        job_timeout: Duration::ZERO,
        ..quick()
    };

    let replies = serve_lines(
        vec![Input::Line(request(dir.path()))],
        &cfg,
        &Pipeline::first_build(),
    );

    assert_eq!(replies.last().and_then(failure), Some(FailReason::Timeout));
}

#[test]
fn no_request_means_no_reply() {
    let (_tx, rx) = mpsc::sync_channel::<Input>(1);
    let mut out = Vec::new();

    serve_one(&rx, &mut out, &quick(), &Pipeline::first_build()).expect("serve");

    assert!(out.is_empty());
}

#[test]
fn site_and_work_must_be_absolute_paths() {
    let dir = tempfile::tempdir().expect("temp dir");
    let good: Value = serde_json::from_str(&request(dir.path())).expect("json");
    for (field, path) in [
        ("site", ""),
        ("site", "site.json"),
        ("work", ""),
        ("work", "build3d"),
    ] {
        let mut line = good.clone();
        line[field] = Value::from(path);

        let replies = serve_lines(
            vec![Input::Line(line.to_string())],
            &quick(),
            &Pipeline::first_build(),
        );

        assert_eq!(replies.len(), 1, "{field}={path:?}");
        assert_eq!(failure(&replies[0]), Some(FailReason::BadRequest));
    }
    assert!(!dir.path().join("build3d").exists(), "nothing ran");
}

/// A pipe whose reader has gone.
struct Closed;

impl Write for Closed {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_progress_write_error_stops_the_build() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tx, rx) = mpsc::sync_channel(1);
    tx.send(Input::Line(request(dir.path()))).expect("send");

    let outcome = serve_one(&rx, &mut Closed, &quick(), &Pipeline::first_build());

    assert!(outcome.is_err());
    let work = dir.path().join("build3d");
    assert!(!work.join(RESULT_FILE).exists(), "the build stopped");
}
