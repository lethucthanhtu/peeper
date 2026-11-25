//! `playback.list` with `source: "cloud"`: the camera's cloud recordings in a range.
//! The bridge has no SD playback and cannot play cloud recordings yet (the media helper
//! has no HLS source), so `sd` and `playback.open` stay `NOT_SUPPORTED`.

use std::time::Duration;

use camdeck_bridge::proto::codes::TIMEOUT;
use camdeck_bridge::proto::methods::{PlaybackListParams, PlaybackListResult, PlaybackSegmentWire};
use camdeck_bridge_sdk::{RpcError, invalid_params, not_supported};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::devices::serial_of;
use crate::session::{Accounts, rpc_err};

/// Longest range one list may cover.
const MAX_RANGE_SECS: i64 = 7 * 24 * 3600;
/// Longest wait for the cloud recording list.
const LIST_TIMEOUT: Duration = Duration::from_secs(20);

/// Lists the cloud recordings of a camera that can record to the cloud.
pub async fn list(
    accounts: &Accounts,
    p: PlaybackListParams,
) -> Result<PlaybackListResult, RpcError> {
    match p.source.as_deref().unwrap_or("sd") {
        "cloud" => {}
        "sd" => return Err(not_supported("sd playback")),
        _ => return Err(invalid_params("source must be sd or cloud")),
    }
    let (begin, end) = parse_range(&p.from, &p.to)?;
    let device = accounts.device(&p.device_id).await?;
    if !device
        .capabilities
        .playback
        .as_ref()
        .is_some_and(|pb| pb.cloud)
    {
        return Err(not_supported("cloud playback without cloud storage"));
    }
    let serial = serial_of(&p.device_id).ok_or_else(|| invalid_params("unknown deviceId"))?;
    let records = tokio::time::timeout(LIST_TIMEOUT, accounts.cloud_records(serial, begin, end))
        .await
        .map_err(|_| RpcError::new(TIMEOUT, "timed out listing cloud recordings"))?
        .map_err(|e| rpc_err(&e))?;
    let spans: Vec<[i64; 2]> = records
        .iter()
        .map(|r| [r.start_unix, r.stop_unix])
        .collect();
    Ok(PlaybackListResult {
        segments: clip_segments(&spans, begin, end)
            .into_iter()
            .map(|(from, to)| PlaybackSegmentWire {
                from: rfc3339(from),
                to: rfc3339(to),
            })
            .collect(),
    })
}

/// `from` / `to` as Unix seconds; `0 <= from < to` and at most seven days apart.
fn parse_range(from: &str, to: &str) -> Result<(i64, i64), RpcError> {
    let t = |s: &str, what: &str| {
        OffsetDateTime::parse(s, &Rfc3339)
            .map(|t| t.unix_timestamp())
            .map_err(|_| invalid_params(format!("{what} must be an RFC 3339 time")))
    };
    let (b, e) = (t(from, "from")?, t(to, "to")?);
    if b < 0 || e <= b {
        return Err(invalid_params("range must have 0 <= from < to"));
    }
    if e - b > MAX_RANGE_SECS {
        return Err(invalid_params("range is longer than 7 days"));
    }
    Ok((b, e))
}

fn rfc3339(unix: i64) -> String {
    OffsetDateTime::from_unix_timestamp(unix)
        .ok()
        .and_then(|t| t.format(&Rfc3339).ok())
        .unwrap_or_default()
}

/// The recordings clipped to `[begin, end]`, empty ones dropped, sorted, overlapping or
/// touching ones merged.
fn clip_segments(records: &[[i64; 2]], begin: i64, end: i64) -> Vec<(i64, i64)> {
    let mut v: Vec<(i64, i64)> = records
        .iter()
        .map(|r| (r[0].max(begin), r[1].min(end)))
        .filter(|(s, e)| s < e)
        .collect();
    v.sort_unstable();
    let mut out: Vec<(i64, i64)> = Vec::with_capacity(v.len());
    for (s, e) in v {
        match out.last_mut() {
            Some(last) if s <= last.1 => last.1 = last.1.max(e),
            _ => out.push((s, e)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_bridge::proto::codes::INVALID_PARAMS;

    #[test]
    fn segments_are_clipped_sorted_and_merged() {
        let got = clip_segments(&[[50, 60], [0, 15], [10, 20], [20, 25], [90, 200]], 5, 100);
        assert_eq!(got, vec![(5, 25), (50, 60), (90, 100)]);
        assert!(clip_segments(&[[0, 5]], 5, 10).is_empty());
    }

    #[test]
    fn ranges_must_be_ordered_and_short() {
        assert_eq!(
            parse_range("2025-01-01T00:00:00Z", "2025-01-01T01:00:00Z").unwrap(),
            (1_735_689_600, 1_735_693_200)
        );
        for (from, to) in [
            ("2025-01-01T01:00:00Z", "2025-01-01T00:00:00Z"),
            ("2025-01-01T00:00:00Z", "2025-01-09T00:00:00Z"),
            ("yesterday", "2025-01-01T00:00:00Z"),
        ] {
            assert_eq!(parse_range(from, to).unwrap_err().code, INVALID_PARAMS);
        }
    }
}
