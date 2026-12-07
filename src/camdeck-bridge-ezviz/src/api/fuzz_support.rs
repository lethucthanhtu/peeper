//! Entry points for the fuzz targets and the matching stable-toolchain corpus tests
//! (`tests/parser_corpus.rs`). Hidden from the docs: not part of the bridge's API.
//!
//! Each function takes untrusted bytes, runs the hand-written readers of one kind of input
//! and drops the results. It must never panic, hang or allocate without bound.

use serde::Deserialize;
use serde_json::Value;

use super::wire::{
    LoginPayload, PagelistPayload, RefreshPayload, SwitchList, UnifiedMsgPayload, cloud_message,
    cloud_msg_detail, decode_json_object, describe_shape, feature_info_shape,
    feature_video_entries, key_names, meta_code, motion_area_stats, motion_area_string,
    parse_motion_area, parse_sensitivity, status_optionals, support_ext_has, supports_ptz,
    usable_ip, valid_iot_segment, value_as_bool, value_as_i64,
};
use super::{picture_crypto, region};

/// A cloud JSON reply: the envelope readers, the typed payloads and the tolerant helpers.
pub fn vendor_json(data: &[u8]) {
    let Ok(v) = serde_json::from_slice::<Value>(data) else {
        return;
    };
    let _ = (meta_code(&v), cloud_message(&v), cloud_msg_detail(&v));
    let _ = (key_names(&v), describe_shape(&v), feature_info_shape(&v));
    let _ = LoginPayload::deserialize(v.clone()).map(|p| {
        p.login_area
            .and_then(|a| a.api_domain)
            .and_then(|d| region::validated_host(&d))
    });
    let _ = RefreshPayload::deserialize(v.clone());
    let _ = PagelistPayload::deserialize(v.clone());
    let _ = SwitchList::deserialize(v.clone());
    if let Ok(page) = UnifiedMsgPayload::deserialize(v.clone()) {
        for item in page.into_items() {
            let _ = (
                item.at(),
                item.picture(),
                item.alarm_type(),
                item.display_title(),
            );
        }
    }
    let _ = (
        supports_ptz(Some(&v)),
        support_ext_has(Some(&v), &["Ptz", "x"]),
    );
    let _ = (decode_json_object(&v), status_optionals(Some(&v)));
    let _ = (value_as_bool(&v), value_as_i64(&v));
    let _ = feature_video_entries(Some(&v));
    let _ = (parse_sensitivity(&v), motion_area_stats(&v));
    if let Ok(area) = parse_motion_area(&v) {
        let _ = motion_area_string(&area.rows, area.width, area.encoding);
    }
    if let Some(s) = v.as_str() {
        let _ = (
            valid_iot_segment(s),
            usable_ip(Some(s)),
            region::validated_host(s),
        );
        let _ = region::host_for(Some(s));
    }
}

/// A body fetched for an alarm picture: the encrypted-picture envelope reader, alone and
/// behind a valid header.
pub fn picture_body(data: &[u8]) {
    picture_crypto::exercise(data);
}

/// Text the helper process and the RPC arguments feed to the stream supervisor: stderr
/// lines, pipe names, stream and source names, RFC 3339 ranges and recording lists.
pub fn helper_text(data: &[u8]) {
    crate::stream::exercise(data);
}
