//! Tests for the helper conversation, over in-memory pipes.

use camdeck_pano::protocol::build3d::{FailReason, Resolution};

use super::*;

fn job() -> Job {
    Job {
        site: "site.json".into(),
        work: "work".into(),
        threads: 2,
        resolution: Resolution::Half,
    }
}

/// Runs `talk` against a helper that sends `replies` raw; returns the outcome, the progress
/// seen and the request line the helper received.
async fn exchange(replies: &str) -> (Result<(), Build3dError>, Vec<Progress>, String) {
    let (mut app_in, mut helper_in) = tokio::io::duplex(4096);
    let (mut helper_out, app_out) = tokio::io::duplex(4096);
    let replies = replies.to_owned();
    let helper = tokio::spawn(async move {
        let mut request = String::new();
        let mut reader = BufReader::new(&mut helper_in);
        reader.read_line(&mut request).await.expect("request");
        // The app may stop reading early (an over-long line), so a broken pipe is fine.
        let _ = helper_out.write_all(replies.as_bytes()).await;
        drop(helper_out);
        request
    });
    let mut seen = Vec::new();
    let result = talk(&mut app_in, app_out, &job(), |p| seen.push(p)).await;
    (result, seen, helper.await.expect("helper"))
}

#[tokio::test]
async fn the_request_line_is_one_versioned_json_line() {
    let (_, _, request) = exchange("").await;
    assert!(request.ends_with('\n'));
    let parsed: Request = serde_json::from_str(&request).expect("request");
    assert_eq!(parsed, Request::new(job()));
}

#[tokio::test]
async fn progress_is_forwarded_then_ok_ends_the_talk() {
    let replies = concat!(
        r#"{"v":1,"event":"progress","stage":"site","fraction":0.4,"eta_s":90}"#,
        "\n",
        r#"{"v":1,"event":"progress","stage":"mesh","fraction":7.0}"#,
        "\n",
        r#"{"v":1,"event":"result","status":"ok"}"#,
        "\n",
    );
    let (result, seen, _) = exchange(replies).await;
    assert_eq!(result, Ok(()));
    assert_eq!(
        seen,
        vec![
            Progress {
                stage: "site".into(),
                fraction: 0.4,
                eta_s: Some(90)
            },
            Progress {
                stage: "mesh".into(),
                fraction: 1.0,
                eta_s: None
            },
        ]
    );
}

#[tokio::test]
async fn a_failed_result_carries_its_reason() {
    let line = r#"{"v":1,"event":"result","status":"failed","reason":"bad_site"}"#;
    let (result, _, _) = exchange(&format!("{line}\n")).await;
    assert_eq!(result, Err(Build3dError::Failed(Some(FailReason::BadSite))));
}

#[tokio::test]
async fn a_closed_pipe_before_a_result_is_ended() {
    let line = r#"{"v":1,"event":"progress","stage":"site","fraction":0.1}"#;
    let (result, seen, _) = exchange(&format!("{line}\n")).await;
    assert_eq!(result, Err(Build3dError::Ended));
    assert_eq!(seen.len(), 1);
}

#[tokio::test]
async fn another_version_is_a_mismatch_even_with_an_unknown_body() {
    let (result, seen, _) = exchange("{\"v\":2,\"event\":\"warp\",\"x\":1}\n").await;
    assert_eq!(result, Err(Build3dError::VersionMismatch { found: 2 }));
    assert!(seen.is_empty());
}

#[tokio::test]
async fn garbage_and_over_long_lines_are_protocol_errors() {
    let (result, _, _) = exchange("not json\n").await;
    assert_eq!(result, Err(Build3dError::Protocol));
    let long = "x".repeat(MAX_LINE as usize + 10);
    let (result, _, _) = exchange(&long).await;
    assert_eq!(result, Err(Build3dError::Protocol));
}

#[tokio::test]
async fn an_unreadable_pipe_is_ended() {
    let (mut app_in, helper_in) = tokio::io::duplex(8);
    drop(helper_in);
    let (_, app_out) = tokio::io::duplex(8);
    let result = talk(&mut app_in, app_out, &job(), |_| {}).await;
    assert_eq!(result, Err(Build3dError::Ended));
}

#[tokio::test]
async fn a_character_cut_at_the_line_limit_is_a_protocol_error() {
    // "é" is two bytes; the limit falls between them, so the cut line is not valid UTF-8.
    let long = format!("{}é tail\n", "x".repeat(MAX_LINE as usize - 1));
    let (result, _, _) = exchange(&long).await;
    assert_eq!(result, Err(Build3dError::Protocol));
}
