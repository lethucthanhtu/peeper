//! Stable-toolchain stand-in for `fuzz/fuzz_targets/fuzz_ezviz_cas.rs`: the same entry
//! points on a fixed set of hostile inputs plus a seeded pseudo-random byte loop. Nothing
//! may panic, and every loop that drains a parser must end.

use std::io::Cursor;

use ezviz_cas::cloud;
use ezviz_cas::crypto::{HeaderMode, StreamKey, start_codes};
use ezviz_cas::framing::read_record;
use ezviz_cas::imkh;
use ezviz_cas::nal;
use ezviz_cas::ps::PsDemux;
use ezviz_cas::records;
use ezviz_cas::redact::{Secret, scrub};
use ezviz_cas::rtp::{self, Depacketizer};
use ezviz_cas::stream::{Pipeline, clear_param_set};
use ezviz_cas::urlenc;
use ezviz_cas::vtm::{self, pb};
use serde_json::Value;

/// Upper bound on units drained from one demuxer; hostile input must not make `pop` endless.
const DRAIN_LIMIT: usize = 100_000;

fn text(data: &[u8]) -> String {
    String::from_utf8_lossy(data).into_owned()
}

/// Binary framing and media containers: bytes straight off the VTM socket or the pipe.
fn exercise_binary(data: &[u8]) {
    let mut cur = Cursor::new(data);
    while let Ok(Some(_)) = read_record(&mut cur, 1 << 20) {}

    let _ = vtm::decode_header(data);
    let _ = pb::fields(data);
    let _ = vtm::parse_stream_info(data);
    let _ = vtm::url_endpoint(&Secret::new(text(data)));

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
}

/// Text and JSON from the EZVIZ cloud.
fn exercise_text(data: &[u8]) {
    let s = text(data);
    let _ = cloud::b64url_decode(&s);
    let _ = cloud::jwt_claim_s(&Secret::new(s.clone()));
    let _ = cloud::auth_host(&s);
    let _ = cloud::valid_api_host(&s);
    let _ = urlenc::enc(&s);
    let _ = scrub(&s, &[&Secret::new("ABCDEF"), &Secret::new(s.clone())]);
    let _ = records::decode_payload(&s);

    if let Ok(v) = serde_json::from_slice::<Value>(data) {
        let _ = cloud::parse_login(&v);
        let _ = cloud::parse_page_list(&v);
        let _ = cloud::parse_vtm_info(&v);
        let _ = cloud::parse_vtdu_tokens(&v);
        let _ = cloud::parse_encrypt_key(&v);
        let _ = records::index_records(&v);
        let _ = records::record_time(&v);
        if let Some(t) = records::record_time(&v) {
            let _ = records::iso(t);
            let _ = cloud::vtm_time(t);
        }
    }
    // The cloud sends bare strings and numbers as record times too.
    let _ = records::record_time(&Value::String(s));
}

fn exercise(data: &[u8]) {
    exercise_binary(data);
    exercise_text(data);
}

fn xorshift(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

fn varint(v: u64) -> Vec<u8> {
    let mut out = Vec::new();
    pb::varint(&mut out, v);
    out
}

fn corpus() -> Vec<Vec<u8>> {
    let mut cases: Vec<Vec<u8>> = vec![
        Vec::new(),
        vec![0],
        vec![0xff; 16],
        b"\xff\xfe\xfd".to_vec(),
        // Record framing: length field of 0, of overhead - 1, of u32::MAX, and one that
        // claims more than the stream holds.
        vec![0, 0, 0, 0],
        vec![8, 0, 0, 0, 1],
        vec![0xff, 0xff, 0xff, 0xff, 1, 0, 0, 0, 0, 0, 0, 0, 0],
        vec![0x00, 0x00, 0x10, 0x00, 1, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3],
        // VTM header: magic byte alone, a huge body length and a bad version.
        vec![0x24],
        [vec![0x24, 0x01, 0xff, 0xff, 0xff, 0xff], vec![0xff; 12]].concat(),
        // Protobuf: unterminated varint, field 0, length past the end, 11-byte varint.
        vec![0x80; 10],
        vec![0x00, 0x01],
        vec![0x0a, 0xff, 0xff, 0xff, 0xff, 0x0f, 1],
        [vec![0x08], vec![0xff; 10], vec![0x01]].concat(),
        [varint(u64::MAX), varint(1 << 40)].concat(),
        // IMKH header magic then nothing, then a header with absurd fields.
        b"IMKH".to_vec(),
        [b"IMKH".to_vec(), vec![0xff; 36]].concat(),
        // Annex B: start codes only, back to back, and with zero runs.
        vec![0, 0, 1],
        vec![0, 0, 0, 1],
        vec![0, 0, 1, 0, 0, 1, 0, 0, 1],
        vec![0; 100_000],
        [vec![0, 0, 1], vec![0x67, 0x42, 0x00, 0x1f], vec![0, 0, 1, 0x65]].concat(),
        [vec![0, 0, 1, 0x40, 0x01], vec![0xff; 6]].concat(),
        // PS: pack header with a huge stuffing length, PES with a huge length, truncated PSM.
        vec![0, 0, 1, 0xba, 0x44, 0, 4, 0, 4, 1, 0x89, 0xc3, 0xf8],
        vec![0, 0, 1, 0xba, 0x44, 0, 4, 0, 4, 1, 0x89, 0xc3, 0xff],
        vec![0, 0, 1, 0xe0, 0xff, 0xff, 0x80, 0x80, 0xff, 1, 2, 3],
        vec![0, 0, 1, 0xe0, 0x00, 0x00, 0x80, 0x80, 0x05],
        vec![0, 0, 1, 0xbc, 0xff, 0xff, 0xe0, 0xff, 0xff, 0xff],
        vec![0, 0, 1, 0xbc, 0x00, 0x08, 0xe0, 0xff, 0xff, 0xff, 0xff, 0xff],
        // RTP: version 2 with maximal CSRC count, extension and padding claims.
        vec![0x8f, 0x60, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0],
        vec![0xb0, 0x60, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff],
        vec![0xa0, 0x60, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 0xff],
        // FU-A and STAP-A with lengths past the end.
        vec![0x80, 0x60, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0x7c, 0x85, 1],
        vec![0x80, 0x60, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0x78, 0xff, 0xff, 1],
        // Text and JSON, valid UTF-8 and not.
        b"{".to_vec(),
        b"{}".to_vec(),
        b"null".to_vec(),
        b"[]".to_vec(),
        b"{\"meta\":{\"code\":\"\xff\"}}".to_vec(),
        br#"{"meta":{"code":200},"loginSession":{"sessionId":"s"},"loginArea":{"apiDomain":"https://apiieu.ezvizlife.com/"}}"#
            .to_vec(),
        br#"{"meta":{"code":1e999}}"#.to_vec(),
        br#"{"meta":{"code":-9223372036854775808}}"#.to_vec(),
        br#"{"meta":{"code":99999999999999999999999}}"#.to_vec(),
        br#"{"meta":{"code":200},"VTM":{"s":{"port":99999999999,"domain":"x"}}}"#.to_vec(),
        br#"{"meta":{"code":200},"resourceInfos":[null,{"resourceId":"r","deviceSerial":"S","localIndex":-1}]}"#
            .to_vec(),
        br#"{"meta":{"code":200},"tokens":[1,2,"x",null]}"#.to_vec(),
        br#"{"meta":{"code":200},"encryptKey":{"key":"k"}}"#.to_vec(),
        // Record times: valid shapes, multi-byte characters at the cut points, huge years.
        br#""20240101T000000Z""#.to_vec(),
        br#""2024-01-01T00:00:00Z""#.to_vec(),
        br#""99999999999999999999999""#.to_vec(),
        br#"9223372036854775807"#.to_vec(),
        "\"2024\u{e9}01-01T00:00:00\"".as_bytes().to_vec(),
        "\"2024-0\u{e9}-01T00:00:00\"".as_bytes().to_vec(),
        "\"2024-01-01T00\u{e9}00:00\"".as_bytes().to_vec(),
        "\"2024-01-01T00:00:0\u{e9}\"".as_bytes().to_vec(),
        "\"20240101T00000\u{e9}Z\"".as_bytes().to_vec(),
        "\"\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\"".as_bytes().to_vec(),
        // base64url: padding in the middle, invalid characters, long input.
        b"====".to_vec(),
        b"eyJz=fQ".to_vec(),
        b"a.b.c".to_vec(),
        b"x.eyJzIjoxfQ.y".to_vec(),
        // Deep nesting is refused by the serde_json recursion limit, not the stack.
        [b"[".repeat(200_000), b"]".repeat(200_000)].concat(),
        format!("{}1{}", "{\"a\":".repeat(100_000), "}".repeat(100_000)).into_bytes(),
        // A very long string and a long run of start codes.
        format!(r#"{{"meta":{{"code":"{}"}}}}"#, "x".repeat(2_000_000)).into_bytes(),
        [0u8, 0, 1].repeat(100_000),
    ];
    let ok = br#"{"meta":{"code":200},"loginSession":{"sessionId":"s","rfSessionId":"r"},"loginArea":{"apiDomain":"apiieu.ezvizlife.com"}}"#;
    for end in 0..ok.len() {
        cases.push(ok[..end].to_vec());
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
        let data: Vec<u8> = (0..len).map(|_| xorshift(&mut state) as u8).collect();
        exercise(&data);
    }
}

/// Random bytes behind a plausible prefix reach deeper than uniform noise does.
#[test]
fn seeded_structured_prefixes_do_not_panic() {
    let prefixes: [&[u8]; 6] = [
        &[0, 0, 1, 0xba],
        &[0, 0, 1, 0xe0],
        &[0, 0, 1, 0xbc],
        &[0x80, 0x60, 0, 1],
        b"IMKH",
        &[0, 0, 0, 1, 0x67],
    ];
    let mut state = 0xD1B5_4A32_D192_ED03u64;
    for _ in 0..3_000 {
        let prefix = prefixes[(xorshift(&mut state) % prefixes.len() as u64) as usize];
        let len = (xorshift(&mut state) % 400) as usize;
        let mut data = prefix.to_vec();
        data.extend((0..len).map(|_| xorshift(&mut state) as u8));
        exercise(&data);
    }
}

#[test]
fn record_length_limit_holds() {
    // A record that claims 4 GiB must be refused before any allocation of that size.
    let mut cur = Cursor::new(vec![0xff, 0xff, 0xff, 0xfe, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert!(read_record(&mut cur, 1 << 20).is_err());
    // One that claims less than the fixed overhead is refused too.
    let mut cur = Cursor::new(vec![3, 0, 0, 0, 1, 2, 3]);
    assert!(read_record(&mut cur, 1 << 20).is_err());
}
