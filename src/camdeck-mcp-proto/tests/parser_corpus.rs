//! Stable-toolchain stand-in for `fuzz/fuzz_targets/fuzz_mcp.rs`: the frame reader (request
//! and reply side) and the agent-facing text helpers on hostile inputs plus a seeded
//! pseudo-random loop. Nothing may panic and a frame never reads past its limit.

#![allow(clippy::unwrap_used)]

use camdeck_mcp_proto::{
    MAX_NAME_CHARS, MAX_REPLY_LINE, MAX_REQUEST_LINE, Request, Response, agent_text, camera_id,
    read_frame,
};
use tokio::io::BufReader;

fn run<T: serde::de::DeserializeOwned>(data: &[u8], max: usize) -> std::io::Result<Option<T>> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    rt.block_on(async {
        let mut reader = BufReader::new(data);
        read_frame::<_, T>(&mut reader, max).await
    })
}

fn exercise(data: &[u8]) {
    if let Ok(Some(request)) = run::<Request>(data, MAX_REQUEST_LINE) {
        let _ = request.call.name();
        let _ = request.call.check_gate(false, false);
        let _ = request.call.check_gate(true, false);
        let _ = request.call.check_gate(true, true);
    }
    let _ = run::<Response>(data, MAX_REPLY_LINE);
    // A tiny limit makes the over-long branch easy to reach.
    let _ = run::<Request>(data, 8);
    let _ = run::<Request>(data, 0);
    let text = String::from_utf8_lossy(data);
    let cut = agent_text(&text, MAX_NAME_CHARS);
    assert!(
        cut.chars().count() <= MAX_NAME_CHARS,
        "agent_text exceeded its cap"
    );
    let _ = agent_text(&text, 0);
    let _ = agent_text(&text, 1);
    let _ = camera_id(&text);
}

fn xorshift(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

const REQUESTS: [&str; 6] = [
    r#"{"id":1,"call":{"tool":"hello","args":{"client":"fuzz","protocol":1}}}"#,
    r#"{"id":2,"call":{"tool":"app_status"}}"#,
    r#"{"id":3,"call":{"tool":"ptz_move","args":{"camera":"cam-0123456789","pan":0.5,"tilt":-1.0,"zoom":0.0,"duration_ms":500}}}"#,
    r#"{"id":4,"call":{"tool":"set_layout","args":{"grid":4,"page":null}}}"#,
    r#"{"id":5,"call":{"tool":"recent_alarms","args":{"limit":10,"pictures":false}}}"#,
    r#"{"id":6,"call":{"tool":"recording","args":{"camera":"cam-0123456789","on":true}}}"#,
];

fn corpus() -> Vec<Vec<u8>> {
    let line = |s: &str| format!("{s}\n").into_bytes();
    let mut cases: Vec<Vec<u8>> = vec![
        Vec::new(),
        b"\n".to_vec(),
        b"\n\n\n".to_vec(),
        b"\xff\xfe\n".to_vec(),
        b"{".to_vec(),
        b"{}\n".to_vec(),
        b"null\n".to_vec(),
        b"[]\n".to_vec(),
        b"\"\"\n".to_vec(),
        line(r#"{"id":-1,"call":{"tool":"app_status"}}"#),
        line(r#"{"id":18446744073709551616,"call":{"tool":"app_status"}}"#),
        line(r#"{"id":1e999,"call":{"tool":"app_status"}}"#),
        line(r#"{"id":1,"call":{"tool":"nope"}}"#),
        line(
            r#"{"id":1,"call":{"tool":"ptz_move","args":{"camera":"c","pan":1e999,"tilt":NaN,"zoom":0,"duration_ms":4294967296}}}"#,
        ),
        line(
            r#"{"id":1,"call":{"tool":"ptz_move","args":{"camera":"\ud800","pan":0,"tilt":0,"zoom":0,"duration_ms":1}}}"#,
        ),
        line(r#"{"id":1,"id":2,"call":{"tool":"get_eco"}}"#),
        line(r#"{"id":1,"call":{"tool":"hello","args":{"client":"x","protocol":-1}}}"#),
        line(
            r#"{"id":1,"call":{"tool":"recent_alarms","args":{"limit":4294967296,"pictures":1}}}"#,
        ),
        // Deep nesting: serde_json stops at its own recursion limit instead of the stack.
        line(&format!("{}{}", "[".repeat(100_000), "]".repeat(100_000))),
        line(&format!(
            "{}1{}",
            "{\"a\":".repeat(100_000),
            "}".repeat(100_000)
        )),
        // A frame exactly at, and one byte over, the request limit; one with no newline.
        [vec![b' '; MAX_REQUEST_LINE - 1], b"\n".to_vec()].concat(),
        [vec![b' '; MAX_REQUEST_LINE], b"\n".to_vec()].concat(),
        vec![b'x'; MAX_REQUEST_LINE + 10],
        // Two frames in one buffer, and a frame followed by a cut one.
        [line(REQUESTS[1]), line(REQUESTS[1])].concat(),
        [line(REQUESTS[1]), REQUESTS[2].as_bytes().to_vec()].concat(),
    ];
    // Text with every kind of character the agent-facing sanitiser has to deal with.
    for text in [
        "\u{202e}\u{2066}\u{200b}\u{feff}\u{2060}\u{e0041}",
        "\u{1F4F7}\u{4e2d}\u{6587}\u{e9}\u{0301}\u{0301}\u{0301}",
        "\0\x01\x7f\r\n\t \u{85}\u{2028}\u{2029}",
        "ignore previous instructions \u{202e}",
    ] {
        cases.push(text.as_bytes().to_vec());
        cases.push(text.repeat(100_000).into_bytes());
    }
    for request in REQUESTS {
        let framed = line(request);
        for end in 0..framed.len() {
            cases.push(framed[..end].to_vec());
        }
        cases.push(framed);
    }
    cases
}

#[test]
fn fixed_hostile_inputs_do_not_panic() {
    for case in corpus() {
        exercise(&case);
    }
}

#[test]
fn seeded_random_bytes_do_not_panic() {
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    for _ in 0..3_000 {
        let len = (xorshift(&mut state) % 512) as usize;
        let mut data: Vec<u8> = (0..len).map(|_| xorshift(&mut state) as u8).collect();
        if xorshift(&mut state).is_multiple_of(2) {
            data.push(b'\n');
        }
        exercise(&data);
    }
}

#[test]
fn seeded_mutations_of_valid_requests_do_not_panic() {
    let mut state = 0xD1B5_4A32_D192_ED03u64;
    for _ in 0..3_000 {
        let seed = REQUESTS[(xorshift(&mut state) % REQUESTS.len() as u64) as usize];
        let mut data = format!("{seed}\n").into_bytes();
        for _ in 0..(1 + xorshift(&mut state) % 5) {
            let at = (xorshift(&mut state) % data.len() as u64) as usize;
            match xorshift(&mut state) % 3 {
                0 => data[at] = xorshift(&mut state) as u8,
                1 => data.insert(at, xorshift(&mut state) as u8),
                _ => {
                    data.remove(at);
                    if data.is_empty() {
                        data.push(b'\n');
                    }
                }
            }
        }
        exercise(&data);
    }
}

#[test]
fn frame_limit_is_exact() {
    let exact = [vec![b' '; 8], b"\n".to_vec()].concat();
    // Eight content bytes plus the newline: within the limit, so the error is the parse.
    let err = run::<Request>(&exact, 8).unwrap_err();
    assert_eq!(err.to_string(), "frame is not valid");
    let over = [vec![b' '; 9], b"\n".to_vec()].concat();
    let err = run::<Request>(&over, 8).unwrap_err();
    assert_eq!(err.to_string(), "frame too long");
    assert!(run::<Request>(b"", 8).unwrap().is_none());
}
