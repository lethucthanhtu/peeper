//! ONVIF SOAP replies and WS-Discovery `ProbeMatches`.
//! Stable stand-in: `src/camdeck-lan/tests/parser_corpus.rs`.
#![no_main]

use camdeck_lan::discovery::exercise_probe;
use camdeck_lan::onvif::parse::{
    check_xaddr, decode_active_cells, parse_active_cells, parse_cell_layout, parse_device_info,
    parse_fault, parse_presets, parse_profiles, parse_services, parse_set_preset, parse_status,
    parse_stream_uri, parse_system_time, parse_zoom_support,
};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = parse_system_time(data);
    let _ = parse_device_info(data);
    let _ = parse_services(data);
    let _ = parse_profiles(data);
    let _ = parse_cell_layout(data);
    let _ = parse_active_cells(data);
    let _ = parse_stream_uri(data);
    let _ = parse_status(data);
    let _ = parse_presets(data);
    let _ = parse_set_preset(data);
    let _ = parse_zoom_support(data);
    let _ = parse_fault(data);
    exercise_probe(data);
    let text = String::from_utf8_lossy(data);
    let _ = check_xaddr(&text);
    let _ = decode_active_cells(
        data.first().copied().unwrap_or(0),
        data.get(1).copied().unwrap_or(0),
        &text,
    );
});
