//! Bridge pipe protocol: the `Content-Length` frame reader and the JSON-RPC parser, as the
//! host and the SDK both run them. Stable stand-in: `src/camdeck-bridge/tests/parser_corpus.rs`.
#![no_main]

use camdeck_bridge::proto::framing::{MAX_FRAME, read_frame};
use camdeck_bridge::proto::message::Message;
use libfuzzer_sys::fuzz_target;
use tokio::io::BufReader;

fuzz_target!(|data: &[u8]| {
    let Ok(rt) = tokio::runtime::Builder::new_current_thread().build() else {
        return;
    };
    rt.block_on(async {
        let mut reader = BufReader::new(data);
        let mut frames = 0;
        // A stream of `n` bytes holds at most `n` frames.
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
    });
});
