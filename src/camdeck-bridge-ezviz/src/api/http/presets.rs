//! Cloud presets (`api/device/preset/list`, `update` and `config`).
//!
//! The list is read-only, verified against a live account (`docs/recon/ezviz-preset-names.md`)
//! and always on. Rename, goto and clear write to the cloud or move the camera; their paths
//! and form fields come from static reverse engineering of EZVIZ Studio
//! (`docs/recon/ezviz-live-quality-light-presets.md` section 3), are UNVERIFIED and stay behind
//! the opt-in gate `HttpApi::with_cloud_presets` (`CAMDECK_EZVIZ_CLOUD_PRESETS=1`), off by
//! default. Names are read and written, and the camera can be sent to or cleared from a saved preset
//! (`config` with `GOTO_PRESET` / `CLE_PRESET`). Saving a new position stays `NotSupported`:
//! `api/device/preset/set` returns no documented index. A picture URL in the reply is never kept or logged, nor is a serial.

use camdeck_bridge::text::is_invisible;
use reqwest::Method;
use secrecy::ExposeSecret;
use serde_json::Value;

use super::super::wire::value_as_i64;
use super::HttpApi;
use super::controls::check_serial;
use crate::api::{ApiError, CloudPreset, Session};

const LIST_PATH: &str = "/api/device/preset/list";
const UPDATE_PATH: &str = "/api/device/preset/update";
const CONFIG_PATH: &str = "/api/device/preset/config";
/// Keys the preset array may sit under, at the top or one level down in `data`.
const LIST_KEYS: [&str; 3] = ["presetList", "presets", "data"];
/// The legacy v1 form carries `clientType` as a field; 3 is what the other calls send as a
/// header. `clientVersion` is empty there too.
const CLIENT_TYPE: &str = "3";
/// Longest preset name kept, in characters. The EZVIZ app allows far shorter names; this only
/// bounds what a misbehaving reply can push into the UI and logs.
pub(crate) const NAME_MAX_CHARS: usize = 64;

impl HttpApi {
    /// `POST /api/device/preset/list`, form `sessionId, channelNo, subSerial, clientType,
    /// clientVersion`. Read-only and not gated: a live check (2026-12-08) confirmed the form
    /// POST and the `{"resultCode": "0", "data": [...]}` reply.
    pub(super) async fn presets_impl(
        &self,
        session: &Session,
        serial: &str,
    ) -> Result<Vec<CloudPreset>, ApiError> {
        check_serial(serial)?;
        let host = Self::session_host(session)?;
        let rb = self
            .builder(
                Method::POST,
                &host,
                LIST_PATH,
                &session.feature_code,
                Some(&session.session_id),
            )?
            .form(&[
                ("sessionId", session.session_id.expose_secret()),
                ("channelNo", "1"),
                ("subSerial", serial),
                ("clientType", CLIENT_TYPE),
                ("clientVersion", ""),
            ]);
        let reply = offline_aware(self.read_reply(rb, "preset list").await)?;
        Ok(parse_presets(&reply.body))
    }

    /// `POST /api/device/preset/update`, form `sessionId, channelNo, index, name, subSerial,
    /// clientType, clientVersion, filePath`; `filePath` stays empty, so no picture is sent.
    pub(super) async fn rename_preset_impl(
        &self,
        session: &Session,
        serial: &str,
        index: u32,
        name: &str,
    ) -> Result<(), ApiError> {
        if !self.cloud_presets {
            return Err(ApiError::NotSupported);
        }
        check_serial(serial)?;
        if name.trim().is_empty() {
            return Err(ApiError::Protocol("preset name must not be empty".into()));
        }
        let host = Self::session_host(session)?;
        let index = index.to_string();
        let rb = self
            .builder(
                Method::POST,
                &host,
                UPDATE_PATH,
                &session.feature_code,
                Some(&session.session_id),
            )?
            .form(&[
                ("sessionId", session.session_id.expose_secret()),
                ("channelNo", "1"),
                ("index", index.as_str()),
                ("name", name),
                ("subSerial", serial),
                ("clientType", CLIENT_TYPE),
                ("clientVersion", ""),
                ("filePath", ""),
            ]);
        offline_aware(self.read_reply(rb, "preset rename").await).map(|_| ())
    }

    /// `POST /api/device/preset/config`, form `sessionId, channelNo, subSerial, index,
    /// configPreset, clientType, clientVersion`; `op` is `GOTO_PRESET` or `CLE_PRESET`.
    pub(super) async fn config_preset_impl(
        &self,
        session: &Session,
        serial: &str,
        index: u32,
        op: PresetOp,
    ) -> Result<(), ApiError> {
        if !self.cloud_presets {
            return Err(ApiError::NotSupported);
        }
        check_serial(serial)?;
        let host = Self::session_host(session)?;
        let index = index.to_string();
        let rb = self
            .builder(
                Method::POST,
                &host,
                CONFIG_PATH,
                &session.feature_code,
                Some(&session.session_id),
            )?
            .form(&[
                ("sessionId", session.session_id.expose_secret()),
                ("channelNo", "1"),
                ("subSerial", serial),
                ("index", index.as_str()),
                ("configPreset", op.wire()),
                ("clientType", CLIENT_TYPE),
                ("clientVersion", ""),
            ]);
        offline_aware(self.read_reply(rb, op.label()).await).map(|_| ())
    }
}

/// The two `configPreset` operations of `api/device/preset/config`.
#[derive(Clone, Copy, Debug)]
pub(super) enum PresetOp {
    Goto,
    Clear,
}

impl PresetOp {
    fn wire(self) -> &'static str {
        match self {
            PresetOp::Goto => "GOTO_PRESET",
            PresetOp::Clear => "CLE_PRESET",
        }
    }

    fn label(self) -> &'static str {
        match self {
            PresetOp::Goto => "preset goto",
            PresetOp::Clear => "preset clear",
        }
    }
}

/// 2009 is "device not reachable", as on the other device calls.
fn offline_aware<T>(result: Result<T, ApiError>) -> Result<T, ApiError> {
    match result {
        Err(ApiError::Vendor { code }) if code == "2009" => Err(ApiError::DeviceOffline),
        other => other,
    }
}

/// Reads the presets from the first array under a known key, at the top or one level down in
/// `data`. An item without a usable non-negative index is skipped; a missing or null name is
/// the empty string (the app then falls back to its own name). Sorted by index.
pub(crate) fn parse_presets(body: &Value) -> Vec<CloudPreset> {
    let list = find_list(body).or_else(|| body.get("data").and_then(find_list));
    let Some(list) = list else {
        return Vec::new();
    };
    let mut out: Vec<CloudPreset> = list.iter().filter_map(parse_item).collect();
    out.sort_by_key(|p| p.index);
    out
}

fn find_list(v: &Value) -> Option<&Vec<Value>> {
    LIST_KEYS
        .iter()
        .find_map(|k| v.get(k).and_then(Value::as_array))
}

fn parse_item(v: &Value) -> Option<CloudPreset> {
    let obj = v.as_object()?;
    let index = obj
        .get("index")
        .and_then(value_as_i64)
        .and_then(|i| u32::try_from(i).ok())?;
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(sanitize_name)
        .unwrap_or_default();
    Some(CloudPreset { index, name })
}

/// Makes a vendor name safe to show and log, with the same character set the MCP replies use
/// ([`camdeck_bridge::text::is_invisible`]): control characters other than whitespace and
/// invisible, zero-width and bidi characters are dropped, every run of whitespace (newlines,
/// tabs, line and paragraph separators included) becomes one space, the ends are trimmed, and
/// the result is capped at [`NAME_MAX_CHARS`] characters.
fn sanitize_name(raw: &str) -> String {
    let mut out = String::new();
    let mut pending_space = false;
    for c in raw.chars() {
        if c.is_whitespace() {
            pending_space = !out.is_empty();
            continue;
        }
        if c.is_control() || is_invisible(c) {
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        out.push(c);
    }
    let capped: String = out.chars().take(NAME_MAX_CHARS).collect();
    capped.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_top_level_array_is_not_guessed_at() {
        // Only the named wrappers are read; a bare array has no result code to trust anyway.
        assert!(parse_presets(&json!([{"index": 1, "name": "A"}])).is_empty());
    }

    #[test]
    fn index_may_be_a_number_or_a_string_and_the_list_is_sorted() {
        let body = json!({"presetList": [
            {"index": "10", "name": "B"}, {"index": 2, "name": "A"}
        ]});
        let got = parse_presets(&body);
        assert_eq!(got.iter().map(|p| p.index).collect::<Vec<_>>(), vec![2, 10]);
    }

    #[test]
    fn the_live_reply_shape_is_read() {
        // Synthetic copy of the shape seen live (2026-12-08): the array sits directly under
        // `data`, with extra fields that are dropped.
        let body = json!({"resultCode": "0", "resultDes": "ok", "data": [
            {"channelNo": 1, "index": 2, "name": "Gate", "picUrl": "https://x.invalid/p.jpg",
             "subSerial": "TEST00000"},
            {"channelNo": 1, "index": 1, "name": "Phòng khách", "picUrl": "", "subSerial": "TEST00000"}
        ]});
        let got = parse_presets(&body);
        assert_eq!(
            got,
            vec![
                CloudPreset {
                    index: 1,
                    name: "Phòng khách".into()
                },
                CloudPreset {
                    index: 2,
                    name: "Gate".into()
                },
            ]
        );
    }

    #[test]
    fn an_empty_list_gives_no_presets() {
        assert!(parse_presets(&json!({"resultCode": "0", "data": []})).is_empty());
        assert!(parse_presets(&json!({"resultCode": "0"})).is_empty());
    }

    #[test]
    fn a_missing_name_is_empty_and_a_missing_index_is_skipped() {
        let body =
            json!({"data": [{"index": 3}, {"name": "No index"}, {"index": -1, "name": "x"}]});
        assert_eq!(
            parse_presets(&body),
            vec![CloudPreset {
                index: 3,
                name: String::new()
            }]
        );
    }

    #[test]
    fn control_characters_are_stripped_from_names() {
        let body =
            json!({"data": [{"index": 1, "name": " Gate\u{1b}[31m\nnorth\u{7f}\u{202e}\t "}]});
        assert_eq!(parse_presets(&body)[0].name, "Gate[31m north");
    }

    #[test]
    fn long_names_are_capped_by_characters() {
        let long = "ạ".repeat(NAME_MAX_CHARS + 10);
        let body = json!({"data": [{"index": 1, "name": long}]});
        let name = &parse_presets(&body)[0].name;
        assert_eq!(name.chars().count(), NAME_MAX_CHARS);
    }

    fn clean(raw: &str) -> String {
        parse_presets(&json!({"data": [{"index": 1, "name": raw}]}))[0]
            .name
            .clone()
    }

    #[test]
    fn zero_width_characters_are_stripped_from_names() {
        assert_eq!(clean("Ga\u{200b}te\u{200c}\u{200d}"), "Gate");
    }

    #[test]
    fn bidi_marks_are_stripped_from_names() {
        assert_eq!(clean("\u{200e}Ga\u{200f}te\u{061c}"), "Gate");
    }

    #[test]
    fn line_and_paragraph_separators_become_one_space() {
        assert_eq!(clean("Gate\u{2028}\u{2029}north\u{2028}"), "Gate north");
    }

    #[test]
    fn word_joiner_and_invisible_operators_are_stripped_from_names() {
        assert_eq!(clean("Ga\u{2060}te\u{2062}\u{206a}\u{206f}"), "Gate");
    }

    #[test]
    fn a_byte_order_mark_is_stripped_from_names() {
        assert_eq!(clean("\u{feff}Gate"), "Gate");
    }

    #[test]
    fn soft_hyphens_are_stripped_from_names() {
        assert_eq!(clean("Ga\u{ad}te"), "Gate");
    }

    #[test]
    fn tag_characters_are_stripped_from_names() {
        assert_eq!(clean("Gate\u{e0001}\u{e0069}\u{e0067}\u{e007f}"), "Gate");
    }

    #[test]
    fn variation_selectors_are_stripped_from_names() {
        assert_eq!(clean("Gate\u{fe0f}\u{fe00}\u{e0100}"), "Gate");
    }

    #[test]
    fn inner_whitespace_runs_become_one_space() {
        assert_eq!(clean("  Gate \u{3000}  north  "), "Gate north");
    }

    #[test]
    fn a_name_of_only_control_characters_is_empty() {
        let body = json!({"data": [{"index": 1, "name": "\u{0}\u{8}"}]});
        assert_eq!(parse_presets(&body)[0].name, "");
    }
}
