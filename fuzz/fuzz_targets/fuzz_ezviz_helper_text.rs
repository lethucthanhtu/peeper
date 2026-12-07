//! Text the EZVIZ stream supervisor takes from the helper process and the RPC arguments.
//! Stable stand-in: `src/camdeck-bridge-ezviz/tests/parser_corpus.rs`.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    camdeck_bridge_ezviz::api::fuzz_support::helper_text(data);
});
