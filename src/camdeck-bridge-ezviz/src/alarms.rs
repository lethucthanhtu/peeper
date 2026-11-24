//! The bridge's per-account alarm cache and vendor-kind classification
//! (`docs/recon/ezviz-alarms.md` §2, §4).
//!
//! [`AlarmBook`] mirrors `devices::DeviceBook`'s shape: plain data, no I/O, no locks of its
//! own (the account manager wraps it in a mutex). The actual poll loop lives in
//! `session.rs`, the same split `devices.rs`/`session.rs` already use (`POLL_EVERY`/
//! `FRESH_FOR` are data here, `poll_once`/`poll_forever` are behaviour there).

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use camdeck_bridge::proto::methods::WireAlarm;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::api::CloudAlarm;
use crate::devices::device_id;

/// Alarms kept per camera, capped at this many (recon §4).
pub const MAX_PER_DEVICE: usize = 200;
/// The poller's starting interval (recon §3).
pub const POLL_INITIAL: Duration = Duration::from_secs(30);
/// The poller's interval never grows past this (recon §3).
pub const POLL_MAX: Duration = Duration::from_secs(300);

/// The interval to wait before the next poll: doubled after a failed poll (capped at
/// [`POLL_MAX`]), reset to [`POLL_INITIAL`] after a successful one. Mirrors the backoff
/// shape `devices.rs`'s `POLL_EVERY` comment describes (recon §3).
pub fn next_interval(current: Duration, ok: bool) -> Duration {
    if ok {
        POLL_INITIAL
    } else {
        (current * 2).min(POLL_MAX)
    }
}

/// Maps a raw vendor alarm sub-type/alert hint to the wire `EventKind` string (recon §2).
/// Anything unrecognised is returned unchanged, lowercased only for the match itself, so
/// the core's `EventKind::Other` keeps the vendor's own spelling rather than losing it.
pub fn classify_kind(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| lower.contains(n));
    if has(&["person", "human"]) {
        "person".to_string()
    } else if has(&["car", "vehicle"]) {
        "vehicle".to_string()
    } else if has(&["sound", "audio"]) {
        "sound".to_string()
    } else if has(&["visitor", "doorbell", "ring"]) {
        "doorbell".to_string()
    } else if has(&["motion"]) || lower.is_empty() {
        "motion".to_string()
    } else {
        raw.to_string()
    }
}

/// One alarm as kept in the book: the wire shape, plus the cloud's picture URL (never
/// sent to the core; `events.picture` fetches it through [`crate::api::CloudApi`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlarmRecord {
    /// What the core sees.
    pub wire: WireAlarm,
    /// Where `events.picture` fetches the still from, when there is one.
    pub pic_url: Option<String>,
}

/// Per-camera alarm cache, newest first, capped and deduplicated by alarm id.
#[derive(Default)]
pub struct AlarmBook {
    by_serial: HashMap<String, VecDeque<AlarmRecord>>,
    account_serials: HashMap<String, HashSet<String>>,
    /// The cursor for the next `alarms()` call per account: the newest alarm id seen.
    cursor: HashMap<String, String>,
}

impl AlarmBook {
    /// An empty book.
    pub fn new() -> Self {
        Self::default()
    }

    /// The cursor to pass to the next `alarms()` call for this account, or `None` for the
    /// first poll.
    pub fn cursor(&self, account_id: &str) -> Option<&str> {
        self.cursor.get(account_id).map(String::as_str)
    }

    /// Forgets everything for an account that disconnected. A serial shared with another
    /// connected account keeps its history.
    pub fn remove_account(&mut self, account_id: &str) {
        self.cursor.remove(account_id);
        let Some(serials) = self.account_serials.remove(account_id) else {
            return;
        };
        for serial in serials {
            let still_owned = self
                .account_serials
                .values()
                .any(|set| set.contains(&serial));
            if !still_owned {
                self.by_serial.remove(&serial);
            }
        }
    }

    /// Merges one page of cloud alarms (newest first, as `CloudApi::alarms` returns) into
    /// the book, advances the account's cursor to the newest id seen, and returns the
    /// alarms that were not already known, oldest first (the order `event.alarm`
    /// notifications should be sent in).
    pub fn ingest(&mut self, account_id: &str, alarms: Vec<CloudAlarm>) -> Vec<AlarmRecord> {
        let Some(newest_id) = alarms.first().map(|a| a.id.clone()) else {
            return Vec::new();
        };
        self.cursor.insert(account_id.to_string(), newest_id);
        let mut fresh = Vec::new();
        for a in alarms.into_iter().rev() {
            self.account_serials
                .entry(account_id.to_string())
                .or_default()
                .insert(a.serial.clone());
            let bucket = self.by_serial.entry(a.serial.clone()).or_default();
            if bucket.iter().any(|r| r.wire.id == a.id) {
                continue;
            }
            let record = AlarmRecord {
                wire: WireAlarm {
                    id: a.id.clone(),
                    device_id: device_id(&a.serial),
                    kind: classify_kind(&a.raw_kind),
                    at: a.at,
                    has_picture: a.pic_url.is_some(),
                },
                pic_url: a.pic_url,
            };
            bucket.push_front(record.clone());
            if bucket.len() > MAX_PER_DEVICE {
                bucket.pop_back();
            }
            fresh.push(record);
        }
        fresh
    }

    /// A camera's alarms, newest first, at most `limit`, strictly older than `before` when
    /// given. An unknown serial or an unparsable `before` time (bp §8: `before` is RFC
    /// 3339) is simply "no alarms" rather than an error: the data came from the cloud, not
    /// from the request.
    pub fn list(&self, serial: &str, limit: u32, before: Option<&str>) -> Vec<WireAlarm> {
        let cutoff = before.and_then(|b| OffsetDateTime::parse(b, &Rfc3339).ok());
        let Some(bucket) = self.by_serial.get(serial) else {
            return Vec::new();
        };
        bucket
            .iter()
            .filter(|r| match cutoff {
                Some(cutoff) => {
                    OffsetDateTime::parse(&r.wire.at, &Rfc3339).is_ok_and(|at| at < cutoff)
                }
                None => true,
            })
            .take(limit as usize)
            .map(|r| r.wire.clone())
            .collect()
    }

    /// The picture URL for one alarm, if the book knows it.
    pub fn picture_url(&self, serial: &str, alarm_id: &str) -> Option<String> {
        self.by_serial
            .get(serial)?
            .iter()
            .find(|r| r.wire.id == alarm_id)?
            .pic_url
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cloud(id: &str, serial: &str, raw_kind: &str, at: &str, pic: bool) -> CloudAlarm {
        CloudAlarm {
            id: id.into(),
            serial: serial.into(),
            raw_kind: raw_kind.into(),
            at: at.into(),
            pic_url: pic.then(|| format!("https://example.invalid/{id}")),
        }
    }

    #[test]
    fn classify_kind_matches_recon_table() {
        assert_eq!(classify_kind("Human_detect"), "person");
        assert_eq!(classify_kind("person"), "person");
        assert_eq!(classify_kind("CAR_ALARM"), "vehicle");
        assert_eq!(classify_kind("vehicle_detect"), "vehicle");
        assert_eq!(classify_kind("sound_alarm"), "sound");
        assert_eq!(classify_kind("audio_detect"), "sound");
        assert_eq!(classify_kind("visitor_ring"), "doorbell");
        assert_eq!(classify_kind("doorbell"), "doorbell");
        assert_eq!(classify_kind("motion_alarm"), "motion");
        assert_eq!(classify_kind(""), "motion");
        assert_eq!(classify_kind("weird_vendor_code_7"), "weird_vendor_code_7");
    }

    #[test]
    fn next_interval_doubles_on_failure_capped_and_resets_on_success() {
        assert_eq!(next_interval(POLL_INITIAL, true), POLL_INITIAL);
        let mut t = POLL_INITIAL;
        for _ in 0..10 {
            t = next_interval(t, false);
        }
        assert_eq!(t, POLL_MAX);
        assert_eq!(next_interval(POLL_MAX, true), POLL_INITIAL);
    }

    #[test]
    fn ingest_dedupes_by_id_and_advances_the_cursor() {
        let mut book = AlarmBook::new();
        let fresh = book.ingest(
            "acc-1",
            vec![
                cloud("a2", "S1", "human", "2026-11-24T08:05:00Z", true),
                cloud("a1", "S1", "motion", "2026-11-24T08:00:00Z", false),
            ],
        );
        assert_eq!(
            fresh.iter().map(|r| r.wire.id.as_str()).collect::<Vec<_>>(),
            ["a1", "a2"],
            "fresh alarms come out oldest first"
        );
        assert_eq!(book.cursor("acc-1"), Some("a2"));

        // The same page again (as a poll after no new alarms would see): nothing fresh.
        let again = book.ingest(
            "acc-1",
            vec![
                cloud("a2", "S1", "human", "2026-11-24T08:05:00Z", true),
                cloud("a1", "S1", "motion", "2026-11-24T08:00:00Z", false),
            ],
        );
        assert!(again.is_empty());
    }

    #[test]
    fn ingest_caps_per_device_at_max() {
        let mut book = AlarmBook::new();
        let page: Vec<CloudAlarm> = (0..MAX_PER_DEVICE + 10)
            .map(|i| {
                cloud(
                    &format!("a{i}"),
                    "S1",
                    "motion",
                    &format!("2026-11-24T08:{:02}:00Z", i % 60),
                    false,
                )
            })
            .collect();
        book.ingest("acc-1", page);
        assert_eq!(
            book.list("S1", MAX_PER_DEVICE as u32 + 50, None).len(),
            MAX_PER_DEVICE
        );
    }

    #[test]
    fn list_filters_by_before_and_limit() {
        let mut book = AlarmBook::new();
        book.ingest(
            "acc-1",
            vec![
                cloud("a3", "S1", "motion", "2026-11-24T08:10:00Z", false),
                cloud("a2", "S1", "motion", "2026-11-24T08:05:00Z", false),
                cloud("a1", "S1", "motion", "2026-11-24T08:00:00Z", false),
            ],
        );
        let all = book.list("S1", 10, None);
        assert_eq!(
            all.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
            ["a3", "a2", "a1"]
        );
        let older = book.list("S1", 10, Some("2026-11-24T08:10:00Z"));
        assert_eq!(
            older.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
            ["a2", "a1"]
        );
        let limited = book.list("S1", 1, None);
        assert_eq!(limited.len(), 1);
        assert_eq!(limited[0].id, "a3");
        assert!(book.list("unknown", 10, None).is_empty());
    }

    #[test]
    fn picture_url_is_kept_per_alarm() {
        let mut book = AlarmBook::new();
        book.ingest(
            "acc-1",
            vec![
                cloud("a2", "S1", "motion", "2026-11-24T08:05:00Z", true),
                cloud("a1", "S1", "motion", "2026-11-24T08:00:00Z", false),
            ],
        );
        assert!(book.picture_url("S1", "a2").is_some());
        assert!(book.picture_url("S1", "a1").is_none());
        assert!(book.picture_url("S1", "nope").is_none());
    }

    #[test]
    fn remove_account_drops_only_cameras_it_alone_owns() {
        let mut book = AlarmBook::new();
        book.ingest(
            "first",
            vec![cloud("a1", "S1", "motion", "2026-11-24T08:00:00Z", false)],
        );
        book.ingest(
            "second",
            vec![cloud("a2", "S1", "motion", "2026-11-24T08:05:00Z", false)],
        );
        book.ingest(
            "second",
            vec![cloud("b1", "S2", "motion", "2026-11-24T08:00:00Z", false)],
        );
        book.remove_account("first");
        // S1 is still owned by "second", so its alarms remain.
        assert_eq!(book.list("S1", 10, None).len(), 2);
        book.remove_account("second");
        assert!(book.list("S1", 10, None).is_empty());
        assert!(book.list("S2", 10, None).is_empty());
        assert!(book.cursor("second").is_none());
    }
}
