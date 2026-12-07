//! EZVIZ cloud-stream helper, text side: cloud JSON replies, JWT and base64url pieces, host
//! checks, the secret scrubber and record lists.
//! Stable stand-in: `helpers/ezviz-cas/tests/parser_corpus.rs`.
#![no_main]

use ezviz_cas::cloud;
use ezviz_cas::records;
use ezviz_cas::redact::{Secret, scrub};
use ezviz_cas::urlenc;
use libfuzzer_sys::fuzz_target;
use serde_json::Value;

fuzz_target!(|data: &[u8]| {
    let s = String::from_utf8_lossy(data).into_owned();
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
        if let Some(t) = records::record_time(&v) {
            let _ = records::iso(t);
            let _ = cloud::vtm_time(t);
        }
    }
    // The cloud sends bare strings and numbers as record times too.
    let _ = records::record_time(&Value::String(s));
});
