use super::*;

#[test]
fn request_line_has_version_and_flat_job() {
    let line = serde_json::to_string(&Request::new(Job {
        site: "C:/data/sitemap/site.json".into(),
        work: "C:/data/sitemap/build3d".into(),
        threads: 2,
        resolution: Resolution::Half,
    }))
    .unwrap();
    assert_eq!(
        line,
        r#"{"v":1,"site":"C:/data/sitemap/site.json","work":"C:/data/sitemap/build3d","threads":2,"resolution":"half"}"#
    );
}

#[test]
fn progress_line_round_trips() {
    let reply = Reply::new(ReplyBody::Progress {
        stage: "site".into(),
        fraction: 0.5,
        eta_s: Some(30),
    });
    let line = serde_json::to_string(&reply).unwrap();
    assert_eq!(
        line,
        r#"{"v":1,"event":"progress","stage":"site","fraction":0.5,"eta_s":30}"#
    );
    assert_eq!(serde_json::from_str::<Reply>(&line).unwrap(), reply);
}

#[test]
fn failure_names_its_reason() {
    let line = serde_json::to_string(&Reply::failed(FailReason::Timeout, "60 min")).unwrap();
    assert_eq!(
        line,
        r#"{"v":1,"event":"result","status":"failed","reason":"timeout","detail":"60 min"}"#
    );
}
