//! Stable-toolchain stand-in for `fuzz/fuzz_targets/fuzz_bridge_proto.rs`: the same entry
//! points on a fixed set of hostile inputs plus a seeded pseudo-random byte loop. Nothing
//! may panic, hang or allocate past the frame limit.

use camdeck_bridge::proto::framing::{MAX_FRAME, read_frame};
use camdeck_bridge::proto::message::Message;
use tokio::io::BufReader;

/// Reads every frame in `data` and parses each body, the way both ends of the pipe do.
async fn drive(data: &[u8]) -> usize {
    let mut reader = BufReader::new(data);
    let mut frames = 0;
    // A stream of `n` bytes holds at most `n` frames; the cap keeps a bug from looping.
    while frames <= data.len() {
        match read_frame(&mut reader).await {
            Ok(Some(body)) => {
                assert!(body.len() <= MAX_FRAME);
                let _ = Message::parse(&body);
                frames += 1;
            }
            Ok(None) | Err(_) => break,
        }
    }
    frames
}

fn xorshift(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

fn framed(body: &[u8]) -> Vec<u8> {
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    out
}

fn corpus() -> Vec<Vec<u8>> {
    let ok = br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
    let mut cases: Vec<Vec<u8>> = vec![
        Vec::new(),
        b"\r\n".to_vec(),
        b"\n".to_vec(),
        b"Content-Length".to_vec(),
        b"Content-Length: ".to_vec(),
        b"Content-Length: 5\r\n\r\n".to_vec(),
        b"Content-Length: 5\r\n\r\nabc".to_vec(),
        b"Content-Length: -1\r\n\r\n".to_vec(),
        b"Content-Length: 18446744073709551616\r\n\r\n".to_vec(),
        b"Content-Length: 99999999999999999999999999\r\n\r\n".to_vec(),
        format!("Content-Length: {}\r\n\r\n", MAX_FRAME + 1).into_bytes(),
        format!("Content-Length: {MAX_FRAME}\r\n\r\n").into_bytes(),
        b"Content-Length: 2\r\nContent-Length: 3\r\n\r\n{}".to_vec(),
        b"content-length:\t7\r\n\r\n[1,2,3]\n".to_vec(),
        b"X: \xff\xfe\r\n\r\n".to_vec(),
        b"Content-Length: 4\r\n\r\n\xff\xfe\xfd\xfc".to_vec(),
        framed(ok),
        framed(&[ok.as_slice(), ok.as_slice()].concat()),
        [framed(ok), framed(ok), framed(b"{")].concat(),
        framed(b""),
        framed(b"null"),
        framed(b"[]"),
        framed(br#"{"jsonrpc":"2.0","id":1e999,"method":"x"}"#),
        framed(br#"{"jsonrpc":"2.0","id":18446744073709551616,"method":"x"}"#),
        framed(br#"{"jsonrpc":"2.0","id":-9223372036854775809,"result":null}"#),
        framed(br#"{"jsonrpc":"2.0","id":"a","error":{"code":99999999999999999999,"message":1}}"#),
        framed(br#"{"jsonrpc":"1.0","id":1,"method":"x"}"#),
        framed(&[0xFF; 64]),
    ];
    // Header line far past the 1 KiB line limit, with and without a line end.
    cases.push([b"A: ".as_slice(), &[b'a'; 4096], b"\r\n\r\n"].concat());
    cases.push([b"A: ".as_slice(), &[b'a'; 4096]].concat());
    // Deep nesting: serde_json refuses past its recursion limit instead of overflowing.
    cases.push(framed(&[b'['; 200_000]));
    cases.push(framed(
        &[b"{\"a\":".repeat(100_000), b"1".to_vec()].concat(),
    ));
    // Many tiny frames in one stream.
    cases.push(framed(b"{}").repeat(2_000));
    cases
}

#[tokio::test]
async fn fixed_hostile_inputs_do_not_panic() {
    for case in corpus() {
        drive(&case).await;
    }
}

#[tokio::test]
async fn truncating_every_prefix_does_not_panic() {
    let whole = [
        framed(
            br#"{"jsonrpc":"2.0","id":7,"method":"camera.list","params":{"a":[1,2,{"b":null}]}}"#,
        ),
        framed(br#"{"jsonrpc":"2.0","method":"event","params":{"x":"\u00e9\ud800"}}"#),
    ]
    .concat();
    for end in 0..=whole.len() {
        drive(&whole[..end]).await;
    }
}

#[tokio::test]
async fn seeded_random_bytes_do_not_panic() {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    for round in 0..3_000 {
        let len = (xorshift(&mut state) % 300) as usize;
        let mut data: Vec<u8> = (0..len).map(|_| xorshift(&mut state) as u8).collect();
        // Half the rounds start from a valid header so the body parser gets exercised.
        if round % 2 == 0 {
            let mut framed_data = format!("Content-Length: {len}\r\n\r\n").into_bytes();
            framed_data.append(&mut data);
            data = framed_data;
        }
        drive(&data).await;
    }
}

#[tokio::test]
async fn frame_limit_holds_for_a_short_stream() {
    let header = format!("Content-Length: {MAX_FRAME}\r\n\r\nshort");
    assert_eq!(drive(header.as_bytes()).await, 0);
}
