//! The built `peeper-stitch build3d` process: one request, progress lines, one result.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};

use camdeck_pano::protocol::build3d::{
    FailReason, Job, RESULT_FILE, Reply, ReplyBody, Request, Resolution, SUBCOMMAND, Status,
};

/// Runs `peeper-stitch build3d` with one request line and returns its reply lines.
fn run_build3d(line: &str) -> std::io::Result<(Output, Vec<String>)> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_peeper-stitch"))
        .arg(SUBCOMMAND)
        .args(["--idle-ms", "5000"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    if let Some(stdin) = child.stdin.as_mut() {
        writeln!(stdin, "{line}")?;
    }
    let output = child.wait_with_output()?;
    let lines = BufReader::new(output.stdout.as_slice())
        .lines()
        .collect::<std::io::Result<Vec<_>>>()?;
    Ok((output, lines))
}

fn job(dir: &Path) -> Job {
    Job {
        site: dir.join("site.json").to_string_lossy().into_owned(),
        work: dir.join("build3d").to_string_lossy().into_owned(),
        threads: 2,
        resolution: Resolution::Half,
    }
}

#[test]
fn a_first_build_streams_progress_and_ends_with_ok() {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join("site.json"), r#"{"cameras":[]}"#).expect("site");
    let request = serde_json::to_string(&Request::new(job(dir.path()))).expect("request");

    let (output, lines) = run_build3d(&request).expect("helper");

    assert!(output.status.success());
    let replies: Vec<Reply> = lines
        .iter()
        .map(|l| serde_json::from_str(l).expect("reply line"))
        .collect();
    let (last, progress) = replies.split_last().expect("replies");
    assert_eq!(last, &Reply::ok());
    assert!(!progress.is_empty());
    assert!(
        progress
            .iter()
            .all(|r| matches!(r.body, ReplyBody::Progress { .. }))
    );
    let result = std::fs::read(dir.path().join("build3d").join(RESULT_FILE)).expect("result");
    let result: serde_json::Value = serde_json::from_slice(&result).expect("result json");
    assert_eq!(result, serde_json::json!({"cameras": []}));
}

#[test]
fn a_newer_protocol_version_is_rejected() {
    let dir = tempfile::tempdir().expect("temp dir");
    let mut request = serde_json::to_value(Request::new(job(dir.path()))).expect("request");
    request["v"] = serde_json::Value::from(2);

    let (output, lines) = run_build3d(&request.to_string()).expect("helper");

    assert!(output.status.success());
    assert_eq!(lines.len(), 1);
    let reply: Reply = serde_json::from_str(&lines[0]).expect("reply line");
    assert!(matches!(
        reply.body,
        ReplyBody::Result {
            status: Status::Failed,
            reason: Some(FailReason::UnsupportedVersion),
            ..
        }
    ));
}
