//! Cloud recordings: `queryCloudRecords`. Shapes follow the Imou Open Platform docs; the
//! time zone of `beginTime` / `endTime` is not confirmed, see `docs/recon/clips-and-cloud.md`.

use secrecy::ExposeSecret;
use serde_json::{Value, json};
use time::macros::format_description;
use time::{OffsetDateTime, PrimitiveDateTime};

use super::HttpApi;
use crate::api::{ApiError, CloudRecord, Session};

/// The most records one call asks for (`queryRange` is `1-100`).
const MAX_RECORDS: usize = 100;
/// The query is widened by this much on each side so a camera that keeps local time still
/// answers for the whole range; the bridge clips the answer back.
const ZONE_SLACK_SECS: i64 = 14 * 3600;

impl HttpApi {
    /// `queryCloudRecords {token, deviceId, channelId, beginTime, endTime, queryRange}`.
    pub(super) async fn cloud_records_impl(
        &self,
        s: &Session,
        serial: &str,
        begin: i64,
        end: i64,
    ) -> Result<Vec<CloudRecord>, ApiError> {
        if serial.is_empty() || !serial.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(ApiError::Protocol("bad device serial".into()));
        }
        let url = self.resolve_url(&s.api_domain, "openapi/queryCloudRecords")?;
        let params = json!({
            "token": s.access_token.expose_secret(),
            "deviceId": serial,
            "channelId": "0",
            "beginTime": format_time(begin.saturating_sub(ZONE_SLACK_SECS))?,
            "endTime": format_time(end.saturating_add(ZONE_SLACK_SECS))?,
            "queryRange": format!("1-{MAX_RECORDS}"),
        });
        let data: Value = self
            .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
            .await?;
        Ok(parse_records(&data))
    }
}

/// `yyyy-MM-dd HH:mm:ss` in UTC.
fn format_time(unix: i64) -> Result<String, ApiError> {
    let fmt = format_description!("[year]-[month]-[day] [hour]:[minute]:[second]");
    OffsetDateTime::from_unix_timestamp(unix)
        .ok()
        .and_then(|t| t.format(&fmt).ok())
        .ok_or_else(|| ApiError::Protocol("time out of range".into()))
}

/// One time value: Unix seconds or milliseconds (number or string), or
/// `yyyy-MM-dd HH:mm:ss` read as UTC.
fn parse_time(v: &Value) -> Option<i64> {
    let n = v
        .as_i64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()));
    if let Some(n) = n {
        return Some(if n > 10_000_000_000 { n / 1000 } else { n });
    }
    let fmt = format_description!("[year]-[month]-[day] [hour]:[minute]:[second]");
    PrimitiveDateTime::parse(v.as_str()?.trim(), &fmt)
        .ok()
        .map(|t| t.assume_utc().unix_timestamp())
}

/// Reads `data.records[]`; records with a missing or reversed time are dropped. The result
/// is sorted by start and capped at [`MAX_RECORDS`].
pub(crate) fn parse_records(data: &Value) -> Vec<CloudRecord> {
    let mut out: Vec<CloudRecord> = data
        .get("records")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let start_unix = parse_time(r.get("beginTime")?)?;
            let stop_unix = parse_time(r.get("endTime")?)?;
            (start_unix < stop_unix).then_some(CloudRecord {
                start_unix,
                stop_unix,
            })
        })
        .take(MAX_RECORDS)
        .collect();
    out.sort_unstable_by_key(|r| r.start_unix);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_parse_text_seconds_and_millis() {
        let got = parse_records(&json!({"records": [
            {"recordId": "3", "beginTime": "2025-01-01 00:40:00", "endTime": "2025-01-01 00:41:00"},
            {"recordId": "1", "beginTime": 1_735_690_200, "endTime": "1735690230"},
            {"recordId": "2", "beginTime": 1_735_691_000_000_i64, "endTime": 1_735_691_010_000_i64},
            {"recordId": "bad", "beginTime": "soon", "endTime": "later"},
            {"recordId": "rev", "beginTime": 20, "endTime": 10},
            {"recordId": "half", "beginTime": 20}
        ]}));
        assert_eq!(
            got,
            vec![
                CloudRecord {
                    start_unix: 1_735_690_200,
                    stop_unix: 1_735_690_230
                },
                CloudRecord {
                    start_unix: 1_735_691_000,
                    stop_unix: 1_735_691_010
                },
                CloudRecord {
                    start_unix: 1_735_692_000,
                    stop_unix: 1_735_692_060
                },
            ]
        );
        assert!(parse_records(&json!({})).is_empty());
        assert!(parse_records(&json!({"records": null})).is_empty());
    }

    #[test]
    fn times_are_sent_as_utc_text() {
        assert_eq!(format_time(1_735_690_200).unwrap(), "2025-01-01 00:10:00");
        assert!(format_time(i64::MAX).is_err());
    }
}
