//! Stable-toolchain stand-in for `fuzz/fuzz_targets/fuzz_ezviz_{json,picture,helper}.rs`: the
//! same entry points (`camdeck_bridge_ezviz::fuzz_support`) on fixed hostile inputs plus a
//! seeded pseudo-random byte loop. Nothing may panic or hang.

use camdeck_bridge_ezviz::api::fuzz_support::{helper_text, picture_body, vendor_json};

fn xorshift(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

fn random_bytes(state: &mut u64, max: u64) -> Vec<u8> {
    let len = xorshift(state) % max;
    (0..len).map(|_| xorshift(state) as u8).collect()
}

/// Every prefix of `data`, to cover truncation at each byte.
fn prefixes(data: &[u8]) -> Vec<Vec<u8>> {
    (0..data.len()).map(|n| data[..n].to_vec()).collect()
}

fn json_cases() -> Vec<Vec<u8>> {
    let login = br#"{"meta":{"code":200,"message":"ok"},"loginSession":{"sessionId":"S","rfSessionId":"R"},"loginArea":{"apiDomain":"apiieu.ezvizlife.com"}}"#;
    let page = br#"{"meta":{"code":200},"DEVICE":{"SN1":{"name":"cam","deviceSerial":"SN1"}},"SWITCH":{"SN1":[{"type":7,"enable":true}]},"STATUS":{"SN1":{"optionals":"{\"a\":1}"}},"FEATURE_INFO":{"SN1":{"Video":{"x":1}}},"CLOUD":{"SN1":{"status":1}}}"#;
    let msgs = br#"{"message":[{"msgId":"1","time":"1700000000000","timeStr":"2023-11-14 22:13:20","ext":"{\"alarmType\":\"10002\",\"pics\":\"a;b\"}"}]}"#;
    let area = br#"{"data":{"width":22,"height":18,"area":"4194303, 1"}}"#;
    let mut cases: Vec<Vec<u8>> = vec![
        Vec::new(),
        b"null".to_vec(),
        b"[]".to_vec(),
        b"{}".to_vec(),
        b"\xff\xfe".to_vec(),
        login.to_vec(),
        page.to_vec(),
        msgs.to_vec(),
        area.to_vec(),
        // Time edges: the year range limits, a zero epoch, giant and negative epochs.
        br#"{"message":[{"time":"253402300799000","timeStr":"9999-12-31 23:59:59"}]}"#.to_vec(),
        br#"{"message":[{"time":"-62135596800","timeStr":"0001-01-01 00:00:00"}]}"#.to_vec(),
        br#"{"message":[{"time":"9223372036854775807","timeStr":"2023-11-14 22:13:20"}]}"#.to_vec(),
        br#"{"message":[{"time":"-9223372036854775808"}]}"#.to_vec(),
        br#"{"message":[{"ext":{"alarmStartTime":99999999999999999999}}]}"#.to_vec(),
        br#"{"message":[{"time":"1e999","ext":"{\"alarmStartTime\":\"9999-12-31 23:59:59\"}"}]}"#
            .to_vec(),
        // Area edges: zero and huge sizes, odd and giant masks.
        br#"{"width":255,"height":255,"area":"4294967295"}"#.to_vec(),
        br#"{"width":0,"height":0,"area":""}"#.to_vec(),
        br#"{"width":33,"height":1,"area":"1"}"#.to_vec(),
        br#"{"width":1e999,"height":-1,"area":"-1"}"#.to_vec(),
        br#"{"data":{"width":"2","height":"1","area":"!!!!"}}"#.to_vec(),
        // Codes and region hosts.
        br#"{"meta":{"code":9223372036854775807},"resultCode":-9223372036854775808}"#.to_vec(),
        br#"{"loginArea":{"apiDomain":"evil.example.com"},"loginSession":{}}"#.to_vec(),
        // Deep nesting and long text.
        [b"[".repeat(200_000), b"]".repeat(200_000)].concat(),
        format!("{}1{}", "{\"a\":".repeat(100_000), "}".repeat(100_000)).into_bytes(),
        format!(r#"{{"message":"{}"}}"#, "9".repeat(2_000_000)).into_bytes(),
        format!(r#"{{"message":"{}"}}"#, "\u{1F4F7}".repeat(100_000)).into_bytes(),
    ];
    for doc in [login.as_slice(), page, msgs, area] {
        cases.extend(prefixes(doc));
    }
    cases
}

#[test]
fn vendor_json_fixed_hostile_inputs_do_not_panic() {
    for case in json_cases() {
        vendor_json(&case);
    }
}

#[test]
fn vendor_json_seeded_random_bytes_do_not_panic() {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    for _ in 0..3000 {
        vendor_json(&random_bytes(&mut state, 300));
    }
}

#[test]
fn vendor_json_seeded_shaped_input_does_not_panic() {
    const VALUES: [&str; 10] = [
        "0",
        "-1",
        "255",
        "4294967296",
        "1e999",
        "99999999999999999999",
        "\"2023-11-14 22:13:20\"",
        "\"9999-12-31 23:59:59\"",
        "\"1,2,3\"",
        "null",
    ];
    let mut state = 0xD1B5_4A32_D192_ED03_u64;
    for _ in 0..3000 {
        let mut pick = || VALUES[(xorshift(&mut state) % VALUES.len() as u64) as usize];
        let doc = format!(
            r#"{{"width":{},"height":{},"area":{},"message":[{{"time":{},"timeStr":{},"ext":{{"alarmStartTime":{}}}}}],"meta":{{"code":{}}}}}"#,
            pick(),
            pick(),
            pick(),
            pick(),
            pick(),
            pick(),
            pick()
        );
        vendor_json(doc.as_bytes());
    }
}

fn picture_cases() -> Vec<Vec<u8>> {
    let mut multi = b"mutichhikpic".to_vec();
    multi.extend_from_slice(&[0, 0]);
    multi.extend_from_slice(&[0; 8]);
    multi.extend_from_slice(&u32::MAX.to_be_bytes());
    vec![
        Vec::new(),
        b"hikencodepicture".to_vec(),
        b"hikencodepicturehikencodepicture".to_vec(),
        b"mutichhikpic".to_vec(),
        multi,
        b"\x89PNG\r\n\x1a\n".to_vec(),
        b"\xff\xd8\xff".to_vec(),
        b"RIFF\0\0\0\0WEBP".to_vec(),
        b"<html></html>".to_vec(),
        br#"{"meta":{"code":200}}"#.to_vec(),
        vec![0xFF; 100_000],
        vec![0; 100_000],
    ]
}

#[test]
fn picture_fixed_hostile_inputs_do_not_panic() {
    for case in picture_cases() {
        picture_body(&case);
    }
}

#[test]
fn picture_seeded_random_bytes_do_not_panic() {
    let mut state = 0xA076_1D64_78BD_642F_u64;
    for _ in 0..3000 {
        picture_body(&random_bytes(&mut state, 400));
    }
}

fn helper_cases() -> Vec<Vec<u8>> {
    vec![
        Vec::new(),
        b"\n\n\n".to_vec(),
        b"[ezviz-cas] stage cloud 12ms".to_vec(),
        b"[ezviz-cas] stage cloud 99999999999999999999ms".to_vec(),
        b"progress 99999999999999999999".to_vec(),
        b"progress -9223372036854775808".to_vec(),
        b"error: vtm: nope (5400)\nprogress 5".to_vec(),
        b"\\\\.\\pipe\\camdeck-abc".to_vec(),
        b"\xff\xfe\xfd\n\xff".to_vec(),
        b"2023-11-14T22:13:20Z".to_vec(),
        b"9999-12-31T23:59:59Z\n0001-01-01T00:00:00Z".to_vec(),
        b"main\nsub\nsd\ncloud".to_vec(),
        vec![b'a'; 2_000_000],
        b"line\n".repeat(200_000),
    ]
}

#[test]
fn helper_fixed_hostile_inputs_do_not_panic() {
    for case in helper_cases() {
        helper_text(&case);
    }
}

#[test]
fn helper_seeded_random_bytes_do_not_panic() {
    let mut state = 0xE703_7ED1_A0B4_28DB_u64;
    for _ in 0..3000 {
        helper_text(&random_bytes(&mut state, 300));
    }
}
