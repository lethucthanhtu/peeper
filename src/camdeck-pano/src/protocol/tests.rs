use super::*;

#[test]
fn request_lines_have_the_documented_shape() {
    let line = serde_json::to_string(&Request::new(Command::Stitch {
        scan: "scans/x".into(),
    }))
    .expect("json");
    assert_eq!(line, r#"{"v":1,"cmd":"stitch","scan":"scans/x"}"#);
    let back: Request =
        serde_json::from_str(r#"{"v":1,"cmd":"locate","scan":"s","frame":"f.jpg"}"#)
            .expect("parse");
    assert_eq!(
        back.command,
        Command::Locate {
            scan: "s".into(),
            frame: "f.jpg".into()
        }
    );
    let quit: Request = serde_json::from_str(r#"{"v":1,"cmd":"quit"}"#).expect("parse");
    assert_eq!(quit.command, Command::Quit);
}

#[test]
fn reply_lines_have_the_documented_shape() {
    let progress = Reply::new(ReplyBody::Progress {
        stage: "features".into(),
        done: 3,
        total: 12,
    });
    assert_eq!(
        serde_json::to_string(&progress).expect("json"),
        r#"{"v":1,"event":"progress","stage":"features","done":3,"total":12}"#
    );
    let failed = Reply::failed(FailReason::ChainBroken, "frames 3 and 4 do not overlap");
    let text = serde_json::to_string(&failed).expect("json");
    assert!(text.contains(r#""status":"failed""#) && text.contains(r#""reason":"chain_broken""#));
    assert_eq!(serde_json::from_str::<Reply>(&text).expect("parse"), failed);
}

#[test]
fn unknown_commands_do_not_parse() {
    assert!(serde_json::from_str::<Request>(r#"{"v":1,"cmd":"open_camera"}"#).is_err());
}
