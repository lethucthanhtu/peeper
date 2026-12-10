use std::sync::mpsc;

use super::*;

fn run(lines: &[&str], cfg: ServeConfig) -> (Exit, Vec<Reply>) {
    let (tx, rx) = mpsc::channel();
    for l in lines {
        tx.send((*l).to_owned()).expect("send");
    }
    let mut out = Vec::new();
    let exit = if lines.iter().any(|l| l.contains("quit")) {
        serve(&rx, &mut out, &cfg).expect("serve")
    } else {
        drop(tx);
        serve(&rx, &mut out, &cfg).expect("serve")
    };
    let replies = String::from_utf8(out)
        .expect("utf8")
        .lines()
        .map(|l| serde_json::from_str(l).expect("reply line"))
        .collect();
    (exit, replies)
}

#[test]
fn bad_lines_and_versions_are_answered_and_nothing_runs() {
    let (exit, replies) = run(
        &[
            "not json",
            r#"{"v":2,"cmd":"stitch","scan":"x"}"#,
            r#"{"cmd":"quit"}"#,
            r#"{"v":1,"cmd":"open_camera"}"#,
            "",
            r#"{"v":1,"cmd":"quit"}"#,
        ],
        ServeConfig::default(),
    );
    assert_eq!(exit, Exit::Quit);
    let reasons: Vec<_> = replies
        .iter()
        .map(|r| match &r.body {
            ReplyBody::Result { reason, .. } => *reason,
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(
        reasons,
        [
            Some(FailReason::BadRequest),
            Some(FailReason::UnsupportedVersion),
            Some(FailReason::BadRequest),
            Some(FailReason::BadRequest)
        ]
    );
}

#[test]
fn a_missing_scan_folder_is_a_typed_failure() {
    let (_, replies) = run(
        &[r#"{"v":1,"cmd":"stitch","scan":"Z:/definitely/not/here"}"#],
        ServeConfig::default(),
    );
    assert!(matches!(
        replies.last().map(|r| &r.body),
        Some(ReplyBody::Result {
            status: JobStatus::Failed,
            reason: Some(FailReason::BadScan),
            ..
        })
    ));
}

#[test]
fn the_loop_ends_when_idle_or_when_input_closes() {
    let (tx, rx) = mpsc::channel::<String>();
    let cfg = ServeConfig {
        job_timeout: Duration::from_secs(1),
        idle_timeout: Duration::from_millis(50),
    };
    let mut out = Vec::new();
    assert_eq!(serve(&rx, &mut out, &cfg).expect("serve"), Exit::Idle);
    drop(tx);
    assert_eq!(
        serve(&rx, &mut out, &cfg).expect("serve"),
        Exit::InputClosed
    );
    assert!(out.is_empty());
}
