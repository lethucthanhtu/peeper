//! Stable-toolchain stand-in for `fuzz/fuzz_targets/fuzz_imou_json.rs`: the same entry
//! points on a fixed set of hostile inputs plus a seeded pseudo-random byte loop. Nothing
//! may panic; `parse_alarm_region` must only ever return a valid area.

use camdeck_bridge_imou::api::models::{
    AlarmListData, ApiResponse, CollectionData, DeviceListData, TokenData,
};
use camdeck_bridge_imou::api::vendor::parse_alarm_region;
use serde_json::Value;

/// Every reply shape the client decodes, plus the alarm-region reader.
fn exercise(data: &[u8]) {
    let _ = serde_json::from_slice::<ApiResponse<TokenData>>(data);
    let _ = serde_json::from_slice::<ApiResponse<DeviceListData>>(data);
    let _ = serde_json::from_slice::<ApiResponse<CollectionData>>(data);
    let _ = serde_json::from_slice::<ApiResponse<AlarmListData>>(data);
    if let Ok(v) = serde_json::from_slice::<Value>(data) {
        let inner = v.get("result").and_then(|r| r.get("data")).unwrap_or(&v);
        if let Some(area) = parse_alarm_region(inner) {
            assert!(area.is_valid());
        }
    }
}

fn xorshift(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

fn region(row: &str, column: &str, region: &str) -> Vec<u8> {
    format!(r#"{{"row":{row},"column":{column},"region":"{region}"}}"#).into_bytes()
}

fn corpus() -> Vec<Vec<u8>> {
    let mut cases: Vec<Vec<u8>> = vec![
        Vec::new(),
        b"{".to_vec(),
        b"{}".to_vec(),
        b"null".to_vec(),
        b"[]".to_vec(),
        b"\xff\xfe\xfd".to_vec(),
        b"{\"result\":{\"code\":\"\xff\"}}".to_vec(),
        br#"{"result":{"code":"0","data":{"accessToken":"t","expireTime":1e999}}}"#.to_vec(),
        br#"{"result":{"code":"0","data":{"accessToken":"t","expireTime":99999999999999999999999}}}"#
            .to_vec(),
        br#"{"result":{"code":"0","data":{"deviceList":[{"deviceId":"a","channels":[null]}]}}}"#
            .to_vec(),
        br#"{"result":{"code":"0","data":{"collections":[{"id":-1},{"id":4294967296}]}}}"#.to_vec(),
        br#"{"result":{"code":"0","data":{"alarms":[{"alarmId":1,"deviceId":2,"time":1.5}]}}}"#
            .to_vec(),
        // Region replies: valid, off by one, huge and malformed values.
        region("2", "3", "7,5"),
        region("2", "3", "7,8"),
        region("2", "3", "7"),
        region("0", "0", ""),
        region("32", "32", &vec!["4294967295"; 32].join(",")),
        region("33", "33", "1"),
        region("64", "64", "1"),
        region("18446744073709551615", "18446744073709551615", "1"),
        region("-1", "-1", "-1"),
        region("1", "1", "99999999999999999999999999"),
        region("2", "2", ",,,,"),
        region("2", "2", "1, 1"),
        br#"{"row":"3","column":"4","region":"1,2,3"}"#.to_vec(),
        br#"{"row":1e999,"column":1,"region":"1"}"#.to_vec(),
        br#"{"row":3.5,"column":4,"region":"1,2,3"}"#.to_vec(),
        // Deep nesting is refused by the serde_json recursion limit, not the stack.
        [b"[".repeat(200_000), b"]".repeat(200_000)].concat(),
        format!("{}1{}", "{\"a\":".repeat(100_000), "}".repeat(100_000)).into_bytes(),
        // A very long string and a very long array.
        format!(r#"{{"result":{{"code":"{}"}}}}"#, "x".repeat(2_000_000)).into_bytes(),
        format!("[{}]", "0,".repeat(500_000) + "0").into_bytes(),
    ];
    // Every truncated prefix of a valid reply.
    let ok = br#"{"result":{"code":"0","msg":"ok","data":{"deviceList":[{"deviceId":"D1","channels":[{"channelId":"0"}]}]}},"id":"1"}"#;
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
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    for _ in 0..3000 {
        let len = (xorshift(&mut state) % 300) as usize;
        let bytes: Vec<u8> = (0..len).map(|_| xorshift(&mut state) as u8).collect();
        exercise(&bytes);
    }
}

#[test]
fn seeded_json_shaped_input_does_not_panic() {
    // Random bytes almost never parse as JSON, so splice random values into real keys.
    const NUMBERS: [&str; 8] = [
        "0",
        "1",
        "33",
        "-1",
        "4294967296",
        "1e999",
        "18446744073709551616",
        "\"7,7,7\"",
    ];
    let mut state = 0xD1B5_4A32_D192_ED03_u64;
    for _ in 0..3000 {
        let mut pick = || NUMBERS[(xorshift(&mut state) % NUMBERS.len() as u64) as usize];
        let body = format!(
            r#"{{"row":{},"column":{},"region":{},"count":{},"expireTime":{}}}"#,
            pick(),
            pick(),
            pick(),
            pick(),
            pick()
        );
        exercise(body.as_bytes());
        let reply = format!(
            r#"{{"result":{{"code":"0","data":{{"count":{0},"expireTime":{0},"collections":[{{"id":{0}}}]}}}}}}"#,
            pick()
        );
        exercise(reply.as_bytes());
    }
}

#[test]
fn region_reader_accepts_only_exact_shapes() {
    let ok: Value = serde_json::from_slice(&region("2", "3", "7,5")).unwrap();
    assert!(parse_alarm_region(&ok).is_some());
    for bad in [
        region("2", "3", "7,8"),
        region("2", "3", "7"),
        region("33", "33", "1"),
        region("0", "1", "0"),
    ] {
        let v: Value = serde_json::from_slice(&bad).unwrap();
        assert!(parse_alarm_region(&v).is_none());
    }
}
