//! Config and layout load, `migrate`, and every Studio import parser.
//! Stable stand-in: `src/camdeck-config/tests/parser_corpus.rs`.
#![no_main]

use camdeck_config::import::ini::{Ini, decode_text};
use camdeck_config::import::{
    parse_dev_info, parse_photo_path, parse_play_scene, parse_user_config,
};
use camdeck_config::migrate::{migrate, version_of};
use camdeck_config::store::exercise_parse;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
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
});
