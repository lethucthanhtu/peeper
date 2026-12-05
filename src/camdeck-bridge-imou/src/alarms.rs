//! Alarm caching, vendor event classification, and budget-aware polling.
//!
//! Free tier quota: 30,000 requests/month across all API calls.
//! To keep polling well under that quota, the poll interval starts at 120 s, grows by 30 s
//! (up to 300 s) after each poll whose replies hold no alarm or that fails, and returns to
//! 120 s when a reply holds any alarm. Each poll asks for the last hour, so an alarm stays
//! in the replies for an hour after it is first seen.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use camdeck_bridge::proto::methods::WireAlarm;

use crate::api::CloudAlarm;
use crate::devices::device_id;

/// Maximum number of alarms kept in memory per device.
pub const MAX_PER_DEVICE: usize = 200;
/// Initial default poll interval (120 s -> ~21,600 requests/month, well under 30k free tier).
pub const POLL_INITIAL: Duration = Duration::from_secs(120);
/// Maximum backoff poll interval.
pub const POLL_MAX: Duration = Duration::from_secs(300);

/// Computes the next polling interval: resets to the initial interval when new alarms
/// arrived, otherwise grows by 30 s up to the maximum (a failed poll counts as no new alarms).
#[must_use]
pub fn next_interval(current: Duration, had_new_alarms: bool) -> Duration {
    if had_new_alarms {
        POLL_INITIAL
    } else {
        (current + Duration::from_secs(30)).min(POLL_MAX)
    }
}

/// Maps an Imou alarm type (`humanDetect`, `videoMotion`, `crossLine`, …) to the wire
/// `EventKind` string through the brand-agnostic text hints. Empty means plain motion;
/// anything unrecognised keeps its raw spelling so the core shows a generic alert with the
/// code instead of dropping it.
#[must_use]
pub fn classify_kind(raw: &str) -> String {
    let raw = raw.trim();
    match camdeck_bridge::proto::alarm_kinds::kind_from_text(raw) {
        Some(kind) => kind.to_string(),
        None if raw.is_empty() || raw.eq_ignore_ascii_case("md") => "motion".to_string(),
        None => raw.to_string(),
    }
}

/// One cached alarm record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlarmRecord {
    pub wire: WireAlarm,
    pub pic_url: Option<String>,
}

/// Per-device alarm store.
#[derive(Default)]
pub struct AlarmBook {
    by_serial: HashMap<String, VecDeque<AlarmRecord>>,
    account_serials: HashMap<String, HashSet<String>>,
    cursor: HashMap<String, i64>,
}

impl AlarmBook {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The timestamp cursor for the next poll.
    #[must_use]
    pub fn cursor(&self, account_id: &str) -> Option<i64> {
        self.cursor.get(account_id).copied()
    }

    /// Discards alarms for an account on disconnect.
    pub fn remove_account(&mut self, account_id: &str) {
        self.cursor.remove(account_id);
        if let Some(serials) = self.account_serials.remove(account_id) {
            for serial in serials {
                let shared = self.account_serials.values().any(|s| s.contains(&serial));
                if !shared {
                    self.by_serial.remove(&serial);
                }
            }
        }
    }

    /// Ingests fresh alarms, returning previously unseen alarms in chronological order
    /// (oldest first).
    pub fn ingest(&mut self, account_id: &str, alarms: Vec<CloudAlarm>) -> Vec<AlarmRecord> {
        let mut fresh = Vec::new();

        for a in alarms {
            let serial = a.serial.clone();
            self.account_serials
                .entry(account_id.to_string())
                .or_default()
                .insert(serial.clone());

            let deque = self.by_serial.entry(serial.clone()).or_default();
            if deque.iter().any(|r| r.wire.id == a.id) {
                continue;
            }

            let kind = classify_kind(&a.raw_kind);
            let has_picture = a.pic_url.is_some();
            let wire = WireAlarm {
                id: a.id.clone(),
                device_id: device_id(&serial),
                kind,
                at: a.at.clone(),
                has_picture,
            };

            let record = AlarmRecord {
                wire,
                pic_url: a.pic_url,
            };

            // Maintain newest-first order in deque
            deque.push_front(record.clone());
            if deque.len() > MAX_PER_DEVICE {
                deque.pop_back();
            }

            fresh.push(record);
        }

        fresh
    }

    /// Lists cached alarms for a device, newest first.
    #[must_use]
    pub fn list(
        &self,
        device_id: &str,
        limit: Option<usize>,
        before: Option<&str>,
    ) -> Vec<WireAlarm> {
        let serial = match crate::devices::serial_of(device_id) {
            Some(s) => s,
            None => return Vec::new(),
        };

        let deque = match self.by_serial.get(serial) {
            Some(d) => d,
            None => return Vec::new(),
        };

        let cap = limit.unwrap_or(30).min(MAX_PER_DEVICE);
        let mut alarms: Vec<WireAlarm> = match before {
            Some(target_id) => {
                let skip = deque
                    .iter()
                    .position(|r| r.wire.id == target_id)
                    .map_or(0, |idx| idx + 1);
                deque
                    .iter()
                    .skip(skip)
                    .take(cap)
                    .map(|r| r.wire.clone())
                    .collect()
            }
            None => deque.iter().take(cap).map(|r| r.wire.clone()).collect(),
        };

        alarms.sort_by(|a, b| b.at.cmp(&a.at));
        alarms
    }

    /// Looks up picture URL for an alarm.
    #[must_use]
    pub fn picture_url(&self, device_id: &str, alarm_id: &str) -> Option<String> {
        let serial = crate::devices::serial_of(device_id)?;
        let deque = self.by_serial.get(serial)?;
        deque
            .iter()
            .find(|r| r.wire.id == alarm_id)
            .and_then(|r| r.pic_url.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imou_alarm_types_map_to_shared_kinds() {
        assert_eq!(classify_kind("humanDetect"), "person");
        assert_eq!(classify_kind("videoMotion"), "motion");
        assert_eq!(classify_kind("faceDetect"), "face");
        assert_eq!(classify_kind("crossLine"), "line_crossing");
        assert_eq!(classify_kind("crossRegion"), "intrusion");
        assert_eq!(classify_kind("babyCry"), "baby_cry");
        assert_eq!(classify_kind("audioAbnormal"), "sound");
        assert_eq!(classify_kind("MD"), "motion");
        assert_eq!(classify_kind(""), "motion");
        assert_eq!(classify_kind("customAlarm42"), "customAlarm42");
    }
}
