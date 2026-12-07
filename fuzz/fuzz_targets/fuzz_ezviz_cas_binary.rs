//! EZVIZ cloud-stream helper, binary side: record framing, VTM headers and protobuf, IMKH,
//! NAL, PS and RTP demuxers, the AES decrypt paths and the whole pipeline.
//! Stable stand-in: `helpers/ezviz-cas/tests/parser_corpus.rs`.
#![no_main]

use std::io::Cursor;

use ezviz_cas::crypto::{HeaderMode, StreamKey, start_codes};
use ezviz_cas::framing::read_record;
use ezviz_cas::imkh;
use ezviz_cas::nal;
use ezviz_cas::ps::PsDemux;
use ezviz_cas::redact::Secret;
use ezviz_cas::rtp::{self, Depacketizer};
use ezviz_cas::stream::{Pipeline, clear_param_set};
use ezviz_cas::vtm::{self, pb};
use libfuzzer_sys::fuzz_target;

/// Upper bound on units drained from one demuxer; hostile input must not make `pop` endless.
const DRAIN_LIMIT: usize = 100_000;

fuzz_target!(|data: &[u8]| {
    let mut cur = Cursor::new(data);
    while let Ok(Some(_)) = read_record(&mut cur, 1 << 20) {}

    let _ = vtm::decode_header(data);
    let _ = pb::fields(data);
    let _ = vtm::parse_stream_info(data);
    let _ = vtm::url_endpoint(&Secret::new(String::from_utf8_lossy(data).into_owned()));

    let _ = imkh::parse(data);
    let _ = nal::split(data);
    let _ = nal::sniff(data);
    for codec in [imkh::VideoCodec::H264, imkh::VideoCodec::H265] {
        let _ = nal::param_sets(codec, data);
        for n in nal::split(data) {
            let _ = nal::is_keyframe(codec, n);
        }
    }
    let _ = clear_param_set(data);
    let _ = rtp::parse(data);
    let _ = rtp::sniff(data);

    let mut demux = PsDemux::new(Some(imkh::VideoCodec::H264), Some(imkh::AudioCodec::Aac));
    demux.push(data);
    demux.flush();
    let mut drained = 0;
    while demux.pop().is_some() {
        drained += 1;
        assert!(drained < DRAIN_LIMIT, "ps demux did not stop");
    }

    let mut dep = Depacketizer::new(None);
    dep.push(data);
    dep.flush();
    let mut drained = 0;
    while dep.pop().is_some() {
        drained += 1;
        assert!(drained < DRAIN_LIMIT, "rtp depacketizer did not stop");
    }

    let key = StreamKey::from_code(&Secret::new("ABCDEF"));
    let _ = start_codes(data);
    for mode in [
        HeaderMode::Encrypted,
        HeaderMode::H264Clear,
        HeaderMode::H265Clear,
    ] {
        let mut au = data.to_vec();
        key.decrypt_video_au(&mut au, mode);
    }
    let mut au = data.to_vec();
    key.decrypt_aac_au(&mut au);

    // The whole pipeline, fed in uneven chunks.
    let mut pipe = Pipeline::new(Vec::new(), None, Some(key));
    for chunk in data.chunks(97) {
        let _ = pipe.push(chunk);
    }
});
