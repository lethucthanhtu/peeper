//! Stable-toolchain stand-in for `fuzz/fuzz_targets/fuzz_onvif.rs`: the same entry points on
//! a fixed set of hostile inputs plus seeded pseudo-random and mutation loops. Nothing may
//! panic: every ONVIF SOAP reply parser and the WS-Discovery `ProbeMatches` parser.

use camdeck_lan::discovery::exercise_probe;
use camdeck_lan::onvif::parse::{
    check_xaddr, decode_active_cells, parse_active_cells, parse_cell_layout, parse_device_info,
    parse_fault, parse_presets, parse_profiles, parse_services, parse_set_preset, parse_status,
    parse_stream_uri, parse_system_time, parse_zoom_support,
};

fn exercise(data: &[u8]) {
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
}

fn xorshift(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!("../../../tests/fixtures/onvif/", $name)) as &[u8]
    };
}

const FIXTURES: [&[u8]; 8] = [
    fixture!("device_information.xml"),
    fixture!("fault_action_not_supported.xml"),
    fixture!("presets.xml"),
    fixture!("profiles_media1.xml"),
    fixture!("profiles_media2.xml"),
    fixture!("services.xml"),
    fixture!("status.xml"),
    fixture!("stream_uri_userinfo.xml"),
];

const PROBE_MATCHES: &str = concat!(
    r#"<e:Envelope xmlns:e="http://www.w3.org/2003/05/soap-envelope" "#,
    r#"xmlns:w="http://schemas.xmlsoap.org/ws/2005/04/discovery" "#,
    r#"xmlns:a="http://schemas.xmlsoap.org/ws/2004/08/addressing"><e:Header>"#,
    r#"<a:RelatesTo>uuid:00000000-0000-0000-0000-000000000000</a:RelatesTo></e:Header>"#,
    r#"<e:Body><w:ProbeMatches><w:ProbeMatch><w:Scopes>"#,
    r#"onvif://www.onvif.org/name/Test%20Cam onvif://www.onvif.org/hardware/X</w:Scopes>"#,
    r#"<w:XAddrs>https://192.0.2.9/onvif http://192.0.2.9:80/onvif/device_service</w:XAddrs>"#,
    r#"</w:ProbeMatch></w:ProbeMatches></e:Body></e:Envelope>"#,
);

fn corpus() -> Vec<Vec<u8>> {
    let mut cases: Vec<Vec<u8>> = vec![
        Vec::new(),
        b" ".to_vec(),
        b"<".to_vec(),
        b"\xff\xfe\xfd".to_vec(),
        b"\xEF\xBB\xBF".to_vec(),
        b"\xEF\xBB\xBF<a/>".to_vec(),
        b"<?xml version=\"1.0\" encoding=\"UTF-16\"?><a/>".to_vec(),
        b"<a>\xff</a>".to_vec(),
        // Entities: unknown, huge character references, billion-laughs style DOCTYPE.
        b"<a>&bogus;&#x110000;&#xD800;&#99999999999;&#;&#x;&</a>".to_vec(),
        b"<!DOCTYPE x [<!ENTITY a \"&b;&b;\"><!ENTITY b \"&c;&c;\">]><x>&a;</x>".to_vec(),
        b"<a><![CDATA[x]]]]><![CDATA[>]]></a>".to_vec(),
        b"<a><!--".to_vec(),
        b"<a b=\"1\" b=\"2\"/>".to_vec(),
        // Deep nesting and wide documents.
        [b"<a>".repeat(100_000), b"</a>".repeat(100_000)].concat(),
        [b"<a>".repeat(100_000)].concat(),
        format!("<a>{}</a>", "<b/>".repeat(200_000)).into_bytes(),
        format!("<a>{}</a>", "x".repeat(4_000_000)).into_bytes(),
        // The field values the parsers convert: giant numbers, bad base64, bad packbits.
        wrap(
            "SystemDateAndTime",
            "<Year>99999999999999999999</Year><Month>-1</Month><Day>0</Day>",
        ),
        wrap(
            "SystemDateAndTime",
            "<Year>9999</Year><Month>13</Month><Day>32</Day><Hour>99</Hour>",
        ),
        wrap("Width", "4294967296"),
        wrap("Zoom", "1e999"),
        wrap("PanTilt", "x=\"nan\" y=\"-inf\""),
        wrap("Rows", "255"),
        wrap("Columns", "-1"),
        wrap("ActiveCells", "!!!not-base64!!!"),
        wrap("ActiveCells", "AAAA"),
        wrap("ActiveCells", "/////w=="),
        wrap("Uri", "rtsp://u:p@[::1/x"),
        wrap("Uri", "rtsp://\u{e9}\u{4e2d}/x"),
        wrap("Uri", "rtsp://host:99999999/x"),
        wrap("XAddr", "http://[/onvif"),
        // Multi-byte characters in every free-text position.
        wrap("Manufacturer", "\u{1F4F7}\u{4e2d}\u{6587}\u{e9}"),
        wrap("Name", "\u{202e}\u{0}\u{feff}"),
        // WS-Discovery strings.
        PROBE_MATCHES.as_bytes().to_vec(),
        PROBE_MATCHES.replace("%20", "%").into_bytes(),
        PROBE_MATCHES.replace("%20", "%2").into_bytes(),
        PROBE_MATCHES.replace("%20", "%zz%ff%c3").into_bytes(),
        PROBE_MATCHES
            .replace("name/Test%20Cam", "name/%00")
            .into_bytes(),
        PROBE_MATCHES
            .replace("https://192.0.2.9/onvif ", "")
            .into_bytes(),
        PROBE_MATCHES
            .replace("http://192.0.2.9:80", "http://[")
            .into_bytes(),
        PROBE_MATCHES
            .replace("ProbeMatch>", "ProbeMatch >")
            .repeat(3)
            .into_bytes(),
        b"onvif://www.onvif.org/name/".to_vec(),
        b"onvif://www.onvif.org/name/%".to_vec(),
        b"%".repeat(100_000),
        b"%41".repeat(100_000),
        b"http:// http://: http://@ ftp://x \xe2\x82".to_vec(),
    ];
    // Every truncated prefix of a valid probe reply and of each recorded-shape fixture.
    let probe = PROBE_MATCHES.as_bytes();
    for end in 0..probe.len() {
        cases.push(probe[..end].to_vec());
    }
    for fixture in FIXTURES {
        cases.push(fixture.to_vec());
        for end in (0..fixture.len()).step_by(7) {
            cases.push(fixture[..end].to_vec());
        }
    }
    cases
}

fn wrap(tag: &str, value: &str) -> Vec<u8> {
    format!("<Envelope><Body><Response><{tag}>{value}</{tag}></Response></Body></Envelope>")
        .into_bytes()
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

/// Random mutations of valid replies get past the first parse error that noise hits.
#[test]
fn seeded_mutations_of_valid_replies_do_not_panic() {
    let mut seeds: Vec<&[u8]> = FIXTURES.to_vec();
    seeds.push(PROBE_MATCHES.as_bytes());
    let mut state = 0xD1B5_4A32_D192_ED03u64;
    for _ in 0..3_000 {
        let mut data = seeds[(xorshift(&mut state) % seeds.len() as u64) as usize].to_vec();
        for _ in 0..(1 + xorshift(&mut state) % 6) {
            let at = (xorshift(&mut state) % data.len() as u64) as usize;
            match xorshift(&mut state) % 3 {
                0 => data[at] = xorshift(&mut state) as u8,
                1 => data.insert(at, xorshift(&mut state) as u8),
                _ => {
                    data.remove(at);
                    if data.is_empty() {
                        data.push(b'<');
                    }
                }
            }
        }
        exercise(&data);
    }
}

#[test]
fn active_cells_decoder_handles_every_grid_size() {
    for rows in [0u8, 1, 7, 8, 9, 255] {
        for cols in [0u8, 1, 7, 8, 9, 255] {
            for b64 in ["", "AA==", "/w==", "gA==", "AAAAAAAAAAAAAAAAAAAA", "!"] {
                let _ = decode_active_cells(rows, cols, b64);
            }
        }
    }
}
