//! Media parsers: Annex B NAL scanning, ADTS headers and the bridge pipe record stream.
//! Stable stand-in: `src/camdeck-media/tests/parser_corpus.rs`.
#![no_main]

use camdeck_media::fuzz_support::{adts_config, annex_b, pipe_records};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    annex_b(data);
    if let Ok(rt) = tokio::runtime::Builder::new_current_thread().build() {
        rt.block_on(pipe_records(data));
    }
    adts_config(data, data.len());
    adts_config(data, 0x1FFF);
    adts_config(data, usize::MAX - 7);
    #[cfg(windows)]
    camdeck_media::fuzz_support::adts_stream(data);
});
