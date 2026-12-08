//! Stable-toolchain stand-in for `fuzz/fuzz_targets/fuzz_config.rs`: the same entry points
//! on a fixed set of hostile inputs plus a seeded pseudo-random byte loop. Nothing may
//! panic: config and layout load, `migrate`, and every Studio import parser.

use camdeck_config::import::ini::{Ini, decode_text};
use camdeck_config::import::{
    parse_dev_info, parse_photo_path, parse_play_scene, parse_user_config,
};
use camdeck_config::migrate::{migrate, version_of};
use camdeck_config::store::exercise_parse;

fn exercise(data: &[u8]) {
    exercise_parse(data);
    if let Ok(text) = std::str::from_utf8(data)
        && let Ok(table) = toml::from_str::<toml::Table>(text)
    {
        let _ = version_of(&table);
        let _ = migrate(table);
    }

    let _ = decode_text(data);
    if let Ok(ini) = Ini::from_bytes(data) {
        let _ = ini.get("DevInfo", "x");
        for _ in ini.entries() {}
        for _ in ini.section("DevInfo") {}
    }
    let _ = parse_dev_info(data);
    let _ = parse_photo_path(data);
    let _ = parse_play_scene(data);
    let _ = parse_user_config(data);
}

fn xorshift(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

fn utf16le(text: &str) -> Vec<u8> {
    let mut out = vec![0xFF, 0xFE];
    for u in text.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

fn corpus() -> Vec<Vec<u8>> {
    let device = r#"<UserData><Device serial="D1"><Name>Cam</Name></Device></UserData>"#;
    let mut cases: Vec<Vec<u8>> = vec![
        Vec::new(),
        b"\n".to_vec(),
        b"\xff\xfe\xfd".to_vec(),
        // TOML: versions at the edges, wrong types and duplicate keys.
        b"version = 1".to_vec(),
        b"version = 0".to_vec(),
        b"version = -1".to_vec(),
        b"version = 4294967295".to_vec(),
        b"version = 4294967296".to_vec(),
        b"version = 9223372036854775807".to_vec(),
        b"version = 1e999".to_vec(),
        b"version = inf".to_vec(),
        b"version = \"1\"".to_vec(),
        b"version = [1]".to_vec(),
        b"version = 1\nversion = 2".to_vec(),
        b"[ui]\nscale = 1e999".to_vec(),
        b"[ui]\nscale = nan".to_vec(),
        b"[[camera]]\nname = 5\n".to_vec(),
        b"[[camera]]\n[[camera]]\n[[camera]]\n".to_vec(),
        b"camera = 5".to_vec(),
        b"areas = 5".to_vec(),
        b"[[areas]]\nid = \"a\"\nname = 1\n".to_vec(),
        b"[[areas]]\nid = \"a\"\nname = \"Garden\"\ncameras = [\"lan:1\"]\n".to_vec(),
        b"version = 2\n[[areas]]\nid = \"a\"\nname = \"G\"\nmap_rect = { x = nan, y = inf, w = -1.0, h = 0.0 }\n".to_vec(),
        b"version = 2\nmap_cameras = 5\n".to_vec(),
        b"version = 2\n[map_cameras]\n\"lan:1\" = { x = nan, y = 1.0 }\n\"lan:2\" = \"bad\"\n".to_vec(),
        b"x = '''\xff'''".to_vec(),
        b"x = \"\\ud800\"".to_vec(),
        b"x = 9999-99-99".to_vec(),
        b"x = 99999999999999999999999999".to_vec(),
        b"x = 0xFFFFFFFFFFFFFFFFFFFF".to_vec(),
        // Deep nesting: inline tables and arrays, and a dotted key with a long chain.
        [b"x = ".to_vec(), b"[".repeat(100_000), b"]".repeat(100_000)].concat(),
        [b"x = ".to_vec(), b"{a=".repeat(50_000), b"1".to_vec(), b"}".repeat(50_000)].concat(),
        format!("{} = 1", vec!["a"; 50_000].join(".")).into_bytes(),
        // INI: BOMs with odd lengths, lone surrogates, huge lines and many sections.
        b"\xFF\xFE\x00".to_vec(),
        b"\xFE\xFF\x00".to_vec(),
        b"\xEF\xBB\xBF\xff".to_vec(),
        b"\xFF\xFE\x00\xd8\x41\x00".to_vec(),
        b"\xFE\xFF\xd8\x00\x00\x41".to_vec(),
        b"[DevInfo]\nA=1\na=2\n=3\n[devinfo]\nB".to_vec(),
        b"[".to_vec(),
        b"[]\n[[]]\n]]\n".to_vec(),
        b"[Path]\nPhotoPath=\n".to_vec(),
        b"[Path]\nPhotoPath=\\\\\\\\\\\\\\\\\n".to_vec(),
        b"[Path]\nPhotoPath=\"\n".to_vec(),
        b"[Path]\nPhotoPath=C:\\\\x\\\\\\\\y\n".to_vec(),
        b"[Path]\nPhotoPath=\x00\x01\n".to_vec(),
        b"[Path]\nPhotoPath=\xe9\xe8\n".to_vec(),
        b"[WindowInfo]\nWindow99999999999=1\nWindow-1=x\nWindow=\nWindow255=SERIAL\n".to_vec(),
        b"[PlayScene]\nLayoutCount=99999999999999999999\n".to_vec(),
        b"[PlayScene]\nLayoutCount=-1\nWindow0=\xff\n".to_vec(),
        utf16le("[DevInfo]\r\nA=1\r\n"),
        utf16le("[Path]\r\nPhotoPath=D:\\\\x\r\n"),
        // XML: unterminated, mismatched, DOCTYPE with entities, deep nesting, bad refs.
        b"<".to_vec(),
        b"<UserData>".to_vec(),
        b"<UserData><Device".to_vec(),
        b"<UserData></Device>".to_vec(),
        b"<UserData><Device serial=\"a\" serial=\"b\"/></UserData>".to_vec(),
        b"<UserData><Device serial=\"\xff\"/></UserData>".to_vec(),
        b"<!DOCTYPE x [<!ENTITY a \"&b;&b;\"><!ENTITY b \"&c;&c;\">]><UserData>&a;</UserData>"
            .to_vec(),
        b"<UserData><Device serial=\"D\"><Name>&#x110000;&#xD800;&#99999999999;&bogus;</Name></Device></UserData>"
            .to_vec(),
        b"<UserData><Device serial=\"D\"><Name><![CDATA[x]]]]><![CDATA[>]]></Name></Device></UserData>"
            .to_vec(),
        device.as_bytes().to_vec(),
        utf16le(device),
        [b"<UserData>".to_vec(), b"<a>".repeat(100_000), b"</a>".repeat(100_000)].concat(),
        format!("<UserData>{}</UserData>", device.repeat(5_000)).into_bytes(),
        format!("<UserData><Device serial=\"D\"><Name>{}</Name></Device></UserData>", "x".repeat(2_000_000))
            .into_bytes(),
        // A very long line and a very long run of sections.
        [b"A=".to_vec(), vec![b'x'; 2_000_000]].concat(),
        b"[a]\n".repeat(200_000),
    ];
    // Every truncated prefix of a valid UTF-16 INI and of a valid XML document.
    let ini = utf16le("[DevInfo]\r\nAB12=1\r\n[Path]\r\nPhotoPath=D:\\\\Pics\r\n");
    for end in 0..ini.len() {
        cases.push(ini[..end].to_vec());
    }
    for end in 0..device.len() {
        cases.push(device.as_bytes()[..end].to_vec());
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

/// Random mutations of valid inputs get past the first parse error that uniform noise hits.
#[test]
fn seeded_mutations_of_valid_files_do_not_panic() {
    let seeds: [&[u8]; 4] = [
        b"version = 1\n[ui]\nscale = 1.5\n[[camera]]\nname = \"Cam\"\nserial = \"D1\"\n",
        b"[DevInfo]\nAB12=1\n[Path]\nPhotoPath=D:\\\\Pics\n[WindowInfo]\nWindow0=AB12\n",
        br#"<UserData><Device serial="D1"><Name>Cam</Name><User>u</User></Device></UserData>"#,
        b"version = 1\n[layout]\ncount = 4\n",
    ];
    let mut state = 0xD1B5_4A32_D192_ED03u64;
    for _ in 0..4_000 {
        let mut data = seeds[(xorshift(&mut state) % seeds.len() as u64) as usize].to_vec();
        for _ in 0..(1 + xorshift(&mut state) % 6) {
            let at = (xorshift(&mut state) % data.len() as u64) as usize;
            match xorshift(&mut state) % 3 {
                0 => data[at] = xorshift(&mut state) as u8,
                1 => data.insert(at, xorshift(&mut state) as u8),
                _ => {
                    data.remove(at);
                    if data.is_empty() {
                        data.push(b'[');
                    }
                }
            }
        }
        exercise(&data);
    }
}
