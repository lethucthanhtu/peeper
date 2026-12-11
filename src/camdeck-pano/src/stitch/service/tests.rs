use std::io::Cursor;

use super::*;

fn run(lines: &[&str], cfg: ServeConfig) -> (Exit, Vec<Reply>) {
    let (tx, rx) = mpsc::sync_channel(lines.len() + 1);
    for l in lines {
        tx.send(Input::Line((*l).to_owned())).expect("send");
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
    let (tx, rx) = input_queue();
    let cfg = ServeConfig {
        job_timeout: Duration::from_secs(1),
        idle_timeout: Duration::from_millis(50),
        ..ServeConfig::default()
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

fn read_all(bytes: &[u8]) -> Vec<Input> {
    let (tx, rx) = mpsc::sync_channel(64);
    read_lines(Cursor::new(bytes.to_vec()), &tx);
    drop(tx);
    rx.iter().collect()
}

#[test]
fn the_reader_splits_lines_and_keeps_a_last_line_without_newline() {
    assert_eq!(
        read_all(b"a\r\nb\n\nc"),
        [
            Input::Line("a\r".into()),
            Input::Line("b".into()),
            Input::Line(String::new()),
            Input::Line("c".into())
        ]
    );
}

#[test]
fn the_reader_rejects_long_and_non_utf8_lines_and_carries_on() {
    let mut bytes = vec![b'x'; MAX_LINE_BYTES + 1];
    bytes.extend_from_slice(b"\nok\n\xff\xfe\nend\n");
    let got = read_all(&bytes);
    assert!(matches!(got[0], Input::Rejected(_)), "{:?}", got[0]);
    assert_eq!(got[1], Input::Line("ok".into()));
    assert!(matches!(got[2], Input::Rejected(_)));
    assert_eq!(got[3], Input::Line("end".into()));
    assert_eq!(got.len(), 4);
    // Exactly at the limit is fine.
    let mut at_limit = vec![b'y'; MAX_LINE_BYTES];
    at_limit.push(b'\n');
    assert!(matches!(read_all(&at_limit)[0], Input::Line(_)));
}

#[test]
fn a_too_long_last_line_without_newline_is_rejected() {
    let got = read_all(&vec![b'x'; MAX_LINE_BYTES + 1]);
    assert_eq!(got.len(), 1);
    assert!(matches!(got[0], Input::Rejected(_)), "{:?}", got[0]);
}

#[test]
fn rejected_input_is_answered_with_bad_request() {
    let (tx, rx) = input_queue();
    tx.send(Input::Rejected("too long".into())).expect("send");
    drop(tx);
    let mut out = Vec::new();
    assert_eq!(
        serve(&rx, &mut out, &ServeConfig::default()).expect("serve"),
        Exit::InputClosed
    );
    let reply: Reply = serde_json::from_slice(&out).expect("reply");
    assert!(matches!(
        reply.body,
        ReplyBody::Result {
            reason: Some(FailReason::BadRequest),
            ..
        }
    ));
}

static STUCK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[test]
fn the_watchdog_fires_for_a_job_that_overruns_and_stays_quiet_otherwise() {
    fn mark() {
        STUCK.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    let quick = Watchdog::arm(Duration::from_millis(300), mark);
    drop(quick);
    std::thread::sleep(Duration::from_millis(500));
    assert!(!STUCK.load(std::sync::atomic::Ordering::SeqCst));
    let _slow = Watchdog::arm(Duration::from_millis(50), mark);
    std::thread::sleep(Duration::from_millis(500));
    assert!(STUCK.load(std::sync::atomic::Ordering::SeqCst));
}
