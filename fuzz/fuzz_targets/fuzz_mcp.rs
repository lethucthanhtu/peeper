//! MCP pipe protocol: the line-frame reader (request and reply side) and the agent-facing
//! text helpers. Stable stand-in: `src/camdeck-mcp-proto/tests/parser_corpus.rs`.
#![no_main]

use camdeck_mcp_proto::{
    MAX_NAME_CHARS, MAX_REPLY_LINE, MAX_REQUEST_LINE, Request, Response, agent_text, camera_id,
    read_frame,
};
use libfuzzer_sys::fuzz_target;
use tokio::io::BufReader;

fn run<T: serde::de::DeserializeOwned>(
    rt: &tokio::runtime::Runtime,
    data: &[u8],
    max: usize,
) -> std::io::Result<Option<T>> {
    rt.block_on(async {
        let mut reader = BufReader::new(data);
        read_frame::<_, T>(&mut reader, max).await
    })
}

fuzz_target!(|data: &[u8]| {
    let Ok(rt) = tokio::runtime::Builder::new_current_thread().build() else {
        return;
    };
    if let Ok(Some(request)) = run::<Request>(&rt, data, MAX_REQUEST_LINE) {
        let _ = request.call.name();
        let _ = request.call.check_gate(false, false);
        let _ = request.call.check_gate(true, false);
        let _ = request.call.check_gate(true, true);
    }
    let _ = run::<Response>(&rt, data, MAX_REPLY_LINE);
    // A tiny limit makes the over-long branch easy to reach.
    let _ = run::<Request>(&rt, data, 8);
    let _ = run::<Request>(&rt, data, 0);
    let text = String::from_utf8_lossy(data);
    let cut = agent_text(&text, MAX_NAME_CHARS);
    assert!(
        cut.chars().count() <= MAX_NAME_CHARS,
        "agent_text exceeded its cap"
    );
    let _ = agent_text(&text, 0);
    let _ = agent_text(&text, 1);
    let _ = camera_id(&text);
});
