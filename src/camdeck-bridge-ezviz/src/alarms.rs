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
/// Alarms one `unifiedmsg/list` page asks for. A page this full with no known alarm
/// means older unseen alarms may follow, so the poll pages back.
pub const PAGE_SIZE: usize = 30;
/// Most pages one regular poll fetches (pyEzvizApi `MAX_UNIFIEDMSG_PAGES`).
pub const MAX_POLL_PAGES: usize = 6;
/// Days of history fetched once per account after `events.subscribe`
/// (pyEzvizApi `UNIFIEDMSG_LOOKBACK_DAYS`), today included.
pub const HISTORY_DAYS: i64 = 7;
/// Most pages the history fetch makes: one per day plus a few for busy days.
pub const MAX_HISTORY_PAGES: usize = 10;

/// Most alarms one `events.list` range query returns, whatever `limit` asks (ADR-0035-events).
pub const MAX_RANGE_ALARMS: usize = 500;
/// Most `unifiedmsg/list` pages one range query reads: about 360 alarms of one account's
/// day at [`PAGE_SIZE`], so a busy day is cut short instead of hammering the cloud.
pub const MAX_RANGE_PAGES: usize = 12;
/// Most local days one range query reads (a day, plus the neighbour a UTC offset can touch).
pub const MAX_RANGE_DAYS: usize = 3;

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

/// EZVIZ numeric alarm codes and the wire kind each maps to (recon `ezviz-alarms.md` §2).
/// `true` marks a code confirmed in the open.ys7 alarm-type list, the OpenSDK header or
/// pyEzvizApi; `false` marks one inferred from the app's message filters.
pub const CODES: &[(&str, &str, bool)] = &[
    ("10000", "pir", true),
    ("10001", "emergency", true),
    ("10002", "motion", true),
    ("10003", "baby_cry", true),
    ("10004", "door_contact", true),
    ("10005", "smoke", true),
    ("10006", "gas", true),
    ("10008", "water_leak", true),
    ("10009", "emergency", true),
    ("10010", "pir", true),
    ("10011", "tamper", true),
    ("10012", "video_loss", true),
    ("10013", "line_crossing", true),
    ("10014", "intrusion", true),
    ("10015", "face", true),
    ("10016", "doorbell", true),
    ("10019", "door_contact", true),
    ("10020", "scene_change", true),
    ("10021", "tamper", true),
    ("10022", "sound", true),
    ("12021", "tamper", true),
    ("2701", "doorbell", true),
    ("2402", "motion", false),
    ("2403", "person", false),
    ("2404", "vehicle", false),
    ("2405", "sound", false),
];

/// Codes that only say "an alarm happened": the title decides, else motion.
const GENERIC_CODES: &[&str] = &["", "0", "0000", "9904", "2401"];

/// Maps an EZVIZ alarm to the wire `EventKind` string (recon §2): the numeric code first
/// ([`CODES`]), then the vendor's text in the code or title, then motion for the generic
/// "alarm" codes. Anything else keeps the raw code, so the core shows a generic alert
/// with the code in its tooltip instead of dropping it.
pub fn classify_kind(code: &str, title: &str) -> String {
    let code = code.trim();
    if let Some((_, kind, _)) = CODES.iter().find(|(c, _, _)| *c == code) {
        return (*kind).to_string();
    }
    let hint = camdeck_bridge::proto::alarm_kinds::kind_from_text(code)
        .or_else(|| camdeck_bridge::proto::alarm_kinds::kind_from_text(title));
    match hint {
        Some(kind) => kind.to_string(),
        None if GENERIC_CODES.contains(&code) => "motion".to_string(),
        None => code.to_string(),
    }
}

/// The wire shape of a cloud alarm (the picture URL never leaves the bridge).
pub fn to_wire(a: &CloudAlarm) -> WireAlarm {
    WireAlarm {
        id: a.id.clone(),
        device_id: device_id(&a.serial),
        kind: classify_kind(&a.raw_kind, a.title.as_deref().unwrap_or("")),
        at: a.at.clone(),
        has_picture: a.pic_url.is_some(),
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
    /// The local day (`YYYYMMDD`) of each account's last successful poll, so the first
    /// poll after midnight also reads the rest of the previous day.
    last_day: HashMap<String, String>,
    /// Accounts whose history was fetched and sent.
    history_sent: HashSet<String>,
}

impl AlarmBook {
    /// An empty book.
    pub fn new() -> Self {
        Self::default()
    }

    /// The local day of the account's last successful poll, if any.
    pub fn last_day(&self, account_id: &str) -> Option<&str> {
        self.last_day.get(account_id).map(String::as_str)
    }

    /// Records the local day of a successful poll.
    pub fn set_last_day(&mut self, account_id: &str, day: &str) {
        self.last_day
            .insert(account_id.to_string(), day.to_string());
    }

    /// Whether the account's history was already fetched and sent.
    pub fn history_sent(&self, account_id: &str) -> bool {
        self.history_sent.contains(account_id)
    }

    /// Marks the account's history as fetched and sent.
    pub fn set_history_sent(&mut self, account_id: &str) {
        self.history_sent.insert(account_id.to_string());
    }

    /// Whether any alarm of a page is already in the book: the page reaches back to
    /// alarms an earlier poll saw, so there is nothing older to fetch.
    pub fn knows_any(&self, page: &[CloudAlarm]) -> bool {
        page.iter().any(|a| {
            self.by_serial
                .get(&a.serial)
                .is_some_and(|bucket| bucket.iter().any(|r| r.wire.id == a.id))
        })
    }

    /// Forgets everything for an account that disconnected. A serial shared with another
    /// connected account keeps its history.
    pub fn remove_account(&mut self, account_id: &str) {
        self.last_day.remove(account_id);
        self.history_sent.remove(account_id);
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

    /// Merges cloud alarms (newest first, as `CloudApi::alarms` returns) into the book
    /// and returns the alarms that were not already known, oldest first (the order
    /// `event.alarm` notifications should be sent in).
    pub fn ingest(&mut self, account_id: &str, alarms: Vec<CloudAlarm>) -> Vec<AlarmRecord> {
        self.merge(account_id, alarms, false)
    }

    /// Like [`AlarmBook::ingest`], but returns every alarm of the list once, known or
    /// not, oldest first: the history sent after `events.subscribe` must include alarms
    /// an earlier poll stored while nobody was subscribed. The app dedupes by id.
    pub fn ingest_history(
        &mut self,
        account_id: &str,
        alarms: Vec<CloudAlarm>,
    ) -> Vec<AlarmRecord> {
        self.merge(account_id, alarms, true)
    }

    fn merge(&mut self, account_id: &str, alarms: Vec<CloudAlarm>, all: bool) -> Vec<AlarmRecord> {
        let mut out: Vec<AlarmRecord> = Vec::new();
        for a in alarms.into_iter().rev() {
            self.account_serials
                .entry(account_id.to_string())
                .or_default()
                .insert(a.serial.clone());
            let bucket = self.by_serial.entry(a.serial.clone()).or_default();
            if let Some(known) = bucket.iter().find(|r| r.wire.id == a.id) {
                if all && !out.iter().any(|r| r.wire.id == a.id) {
                    out.push(known.clone());
                }
                continue;
            }
            let record = AlarmRecord {
                wire: to_wire(&a),
                pic_url: a.pic_url,
            };
            bucket.push_front(record.clone());
            if bucket.len() > MAX_PER_DEVICE {
                bucket.pop_back();
            }
            out.push(record);
        }
        out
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
            title: None,
            at: at.into(),
            pic_url: pic.then(|| format!("https://example.invalid/{id}")),
        }
    }

    #[test]
    fn classify_kind_matches_recon_table() {
        assert_eq!(classify_kind("Human_detect", ""), "person");
        assert_eq!(classify_kind("person", ""), "person");
        assert_eq!(classify_kind("CAR_ALARM", ""), "vehicle");
        assert_eq!(classify_kind("vehicle_detect", ""), "vehicle");
        assert_eq!(classify_kind("sound_alarm", ""), "sound");
        assert_eq!(classify_kind("audio_detect", ""), "sound");
        assert_eq!(classify_kind("visitor_ring", ""), "doorbell");
        assert_eq!(classify_kind("doorbell", ""), "doorbell");
        assert_eq!(classify_kind("motion_alarm", ""), "motion");
        assert_eq!(classify_kind("", ""), "motion");
        assert_eq!(
            classify_kind("weird_vendor_code_7", ""),
            "weird_vendor_code_7"
        );
    }

    #[test]
    fn numeric_codes_map_before_the_title() {
        assert_eq!(classify_kind("10002", "Human detected"), "motion");
        assert_eq!(classify_kind("10003", ""), "baby_cry");
        assert_eq!(classify_kind("10011", ""), "tamper");
        assert_eq!(classify_kind("10013", ""), "line_crossing");
        assert_eq!(classify_kind("10014", ""), "intrusion");
        assert_eq!(classify_kind("10015", ""), "face");
        assert_eq!(classify_kind("2701", ""), "doorbell");
        assert_eq!(classify_kind(" 10016 ", ""), "doorbell");
    }

    #[test]
    fn generic_alarm_codes_use_the_title_then_fall_back_to_motion() {
        assert_eq!(classify_kind("9904", "Human detected"), "person");
        assert_eq!(classify_kind("0000", "Vehicle detected"), "vehicle");
        assert_eq!(classify_kind("9904", ""), "motion");
        assert_eq!(classify_kind("0", "Something moved"), "motion");
    }

    #[test]
    fn unknown_codes_keep_their_raw_code_never_dropped() {
        assert_eq!(classify_kind("10099", ""), "10099");
        assert_eq!(classify_kind("10099", "Smart alert"), "10099");
    }

    #[test]
    fn every_mapped_code_is_a_known_core_kind() {
        for (code, kind, _) in CODES {
            assert!(
                camdeck_core::caps::EventKind::from(*kind).raw().is_none(),
                "{code} maps to unknown kind {kind}"
            );
        }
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
    fn ingest_dedupes_by_id() {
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
        assert!(book.knows_any(&[cloud("a2", "S1", "human", "", false)]));
        assert!(!book.knows_any(&[cloud("a9", "S1", "human", "", false)]));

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
        assert!(book.last_day("second").is_none());
        assert!(!book.history_sent("second"));
    }

    #[test]
    fn history_returns_known_alarms_too_once_each() {
        let mut book = AlarmBook::new();
        // A poll stored a1 while nobody was subscribed.
        book.ingest(
            "acc-1",
            vec![cloud("a1", "S1", "motion", "2026-11-24T08:00:00Z", false)],
        );
        let sent = book.ingest_history(
            "acc-1",
            vec![
                cloud("a2", "S1", "motion", "2026-11-24T08:05:00Z", false),
                cloud("a1", "S1", "motion", "2026-11-24T08:00:00Z", false),
                cloud("a1", "S1", "motion", "2026-11-24T08:00:00Z", false),
            ],
        );
        assert_eq!(
            sent.iter().map(|r| r.wire.id.as_str()).collect::<Vec<_>>(),
            ["a1", "a2"]
        );
        assert_eq!(book.list("S1", 10, None).len(), 2);
    }
}
