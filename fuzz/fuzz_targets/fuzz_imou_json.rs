//! Imou Open API replies: every envelope the client decodes and the alarm-region reader.
//! Stable stand-in: `src/camdeck-bridge-imou/tests/parser_corpus.rs`.
#![no_main]

use camdeck_bridge_imou::api::models::{
    AlarmListData, ApiResponse, CollectionData, DeviceListData, TokenData,
};
use camdeck_bridge_imou::api::vendor::parse_alarm_region;
use libfuzzer_sys::fuzz_target;
use serde_json::Value;

fuzz_target!(|data: &[u8]| {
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
});
