//! Cloud recordings (`/v3/clouds/videos/list`). Shape from pyEzvizApi; the list key and the
//! time unit of `startTime`/`stopTime` are unconfirmed, so the parser is tolerant. See
//! `docs/recon/clips-and-cloud.md`. Stream and download URLs in the answer are never kept
//! or logged.

use reqwest::Method;
use serde_json::Value;

use super::super::wire::value_as_i64;
use super::HttpApi;
use super::controls::check_serial;
use crate::api::{ApiError, CloudVideo, Session};

/// Most recordings asked for in one call.
pub(crate) const CLOUD_PAGE: &str = "100";
/// Keys the recording list may sit under.
const LIST_KEYS: [&str; 4] = ["videos", "cloudVideos", "data", "list"];
/// Unix times above this are milliseconds (year 2286 in seconds).
const MS_THRESHOLD: i64 = 10_000_000_000;

impl HttpApi {
    /// `GET /v3/clouds/videos/list?deviceSerial=&channelNo=1&limit=&videoType=2`.
    pub(super) async fn cloud_videos_impl(
        &self,
        session: &Session,
        serial: &str,
    ) -> Result<Vec<CloudVideo>, ApiError> {
        check_serial(serial)?;
        let host = Self::session_host(session)?;
        let rb = self
            .builder(
                Method::GET,
                &host,
                "/v3/clouds/videos/list",
                &session.feature_code,
                Some(&session.session_id),
            )?
            .query(&[
                ("deviceSerial", serial),
                ("channelNo", "1"),
                ("limit", CLOUD_PAGE),
                ("videoType", "2"),
                ("supportMultiChannelSharedService", "0"),
            ]);
        match self.authorised(rb).await {
            Ok(body) => Ok(parse_cloud_videos(&body)),
            Err(ApiError::Vendor { code }) if code == "2009" => Err(ApiError::DeviceOffline),
            Err(e) => Err(e),
        }
    }
}

/// Reads the recordings from the first array of objects under a known key (or at the top,
/// or one level down in `data`). Items without a usable start and stop are skipped.
pub(crate) fn parse_cloud_videos(body: &Value) -> Vec<CloudVideo> {
    let list = find_list(body).or_else(|| body.get("data").and_then(find_list));
    let Some(list) = list else {
        return Vec::new();
    };
    let mut out: Vec<CloudVideo> = list.iter().filter_map(parse_item).collect();
    out.sort_by_key(|v| v.start_unix);
    out
}

fn find_list(v: &Value) -> Option<&Vec<Value>> {
    if let Some(a) = v.as_array() {
        return Some(a);
    }
    LIST_KEYS
        .iter()
        .find_map(|k| v.get(k).and_then(Value::as_array))
}

fn parse_item(v: &Value) -> Option<CloudVideo> {
    let obj = v.as_object()?;
    let time = |keys: &[&str]| keys.iter().find_map(|k| obj.get(*k).and_then(value_as_i64));
    let start = to_unix(time(&["startTime", "beginTime"])?);
    let stop = to_unix(time(&["stopTime", "endTime"])?);
    (stop > start && start > 0).then_some(CloudVideo {
        start_unix: start,
        stop_unix: stop,
    })
}

fn to_unix(t: i64) -> i64 {
    if t > MS_THRESHOLD { t / 1000 } else { t }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn videos_parse_from_any_known_key_in_ms_or_s() {
        for key in ["videos", "cloudVideos", "data", "list"] {
            let body = json!({"meta": {"code": 200}, key: [
                {"seqId": "2", "startTime": 1_735_693_200_000_i64, "stopTime": "1735693230000",
                 "streamUrl": "https://example.invalid/x"},
                {"startTime": 1_735_689_600, "stopTime": 1_735_689_630},
            ]});
            let got = parse_cloud_videos(&body);
            assert_eq!(
                got,
                vec![
                    CloudVideo {
                        start_unix: 1_735_689_600,
                        stop_unix: 1_735_689_630
                    },
                    CloudVideo {
                        start_unix: 1_735_693_200,
                        stop_unix: 1_735_693_230
                    },
                ],
                "{key}"
            );
        }
        let nested = json!({"data": {"videos": [{"beginTime": 10, "endTime": 20}]}});
        assert_eq!(parse_cloud_videos(&nested).len(), 1);
    }

    #[test]
    fn broken_items_and_missing_lists_are_skipped() {
        assert!(parse_cloud_videos(&json!({"meta": {"code": 200}})).is_empty());
        let body = json!({"videos": [
            1, "x", {"startTime": 20, "stopTime": 10}, {"startTime": 5}, {"stopTime": 9}
        ]});
        assert!(parse_cloud_videos(&body).is_empty());
    }
}
