//! The locate conversation, with an in-memory pipe standing in for the process.

use camdeck_pano::protocol::{PROTOCOL_VERSION, Request};
use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};

use super::*;

/// Runs [`talk`] against a fake helper that answers `lines`. Returns the result and the
/// request line the fake got.
async fn converse(lines: &[&str]) -> (Result<Located, StitchError>, String) {
    let (app_in, mut helper_in) = duplex(4096);
    let (mut helper_out, app_out) = duplex(4096);
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    tokio::spawn(async move {
        let _ = helper_out.write_all(text.as_bytes()).await;
    });
    let res = talk(app_in, app_out, Path::new("scan-dir"), "live.jpg").await;
    let mut request = String::new();
    helper_in.read_to_string(&mut request).await.expect("read");
    (res, request)
}

#[tokio::test]
async fn a_versioned_locate_request_names_the_scan_and_the_frame() {
    let (_, request) =
        converse(&[r#"{"v":1,"event":"located","yaw":1.0,"pitch":2.0,"inliers":3}"#]).await;
    let req: Request = serde_json::from_str(request.trim_end()).expect("one json line");
    assert_eq!(req.v, PROTOCOL_VERSION);
    assert_eq!(
        req.command,
        Command::Locate {
            scan: "scan-dir".into(),
            frame: "live.jpg".into()
        }
    );
    assert!(request.ends_with('\n'));
}

#[tokio::test]
async fn the_answer_carries_yaw_pitch_and_inliers_after_progress() {
    let (res, _) = converse(&[
        r#"{"v":1,"event":"progress","stage":"features","done":1,"total":2}"#,
        r#"{"v":1,"event":"located","yaw":-12.5,"pitch":3.25,"inliers":41}"#,
    ])
    .await;
    assert_eq!(
        res,
        Ok(Located {
            yaw: -12.5,
            pitch: 3.25,
            inliers: 41
        })
    );
}

#[tokio::test]
async fn an_ok_result_without_a_place_is_a_protocol_error() {
    let (res, _) = converse(&[r#"{"v":1,"event":"result","status":"ok"}"#]).await;
    assert_eq!(res, Err(StitchError::Protocol));
}

#[tokio::test]
async fn a_failed_result_carries_the_helpers_reason() {
    let (res, _) = converse(&[
        r#"{"v":1,"event":"result","status":"failed","reason":"no_match","detail":"x"}"#,
    ])
    .await;
    assert_eq!(res, Err(StitchError::Failed(FailReason::NoMatch)));
}

#[tokio::test]
async fn a_helper_that_ends_without_an_answer_fails() {
    let (res, _) =
        converse(&[r#"{"v":1,"event":"progress","stage":"x","done":0,"total":1}"#]).await;
    assert_eq!(res, Err(StitchError::Ended));
}

#[tokio::test]
async fn another_protocol_version_or_a_garbled_line_is_refused() {
    let (res, _) =
        converse(&[r#"{"v":2,"event":"located","yaw":0.0,"pitch":0.0,"inliers":9}"#]).await;
    assert_eq!(res, Err(StitchError::Protocol));
    let (res, _) = converse(&["not json"]).await;
    assert_eq!(res, Err(StitchError::Protocol));
}
