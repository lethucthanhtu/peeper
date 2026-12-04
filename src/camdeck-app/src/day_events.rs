//! The camera's alarm list for the playback day (ADR-0035-events), as the timeline shows it.
//!
//! The reducer asks [`DayEvents::request`] when the playback panel opens or the day changes.
//! It answers "fetch now" at most once per key, serves a cached day without any call, and,
//! with Eco on and the window away, parks the request until the window is back
//! ([`DayEvents::take_deferred`]). There is no timer: one fetch per open, never a loop.
//!
//! Pure data, no I/O; `composition` runs the fetch and reports it as `Msg::DayEventsLoaded`.

use std::collections::{HashMap, HashSet};

use camdeck_core::caps::EventKind;
use camdeck_core::ids::DeviceId;

/// Most events kept for one camera and day (the bridge caps its reply at the same number).
pub const MAX_DAY_EVENTS: usize = 500;
/// A cached "today" is fetched again on the next open once it is this old, in seconds.
pub const TODAY_TTL_SECS: i64 = 60;
/// Most `(camera, day)` lists kept; the one read longest ago goes first.
pub const MAX_CACHED_DAYS: usize = 96;

/// `(device, day start in unix seconds)`.
pub type Key = (DeviceId, i64);

/// One alarm of the day: `(unix seconds, kind)`.
pub type Event = (i64, EventKind);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Cached {
    events: Vec<Event>,
    /// The end of the day (the local midnight of the next day), unix seconds.
    day_end: i64,
    /// When the list was read, unix seconds.
    fetched_unix: i64,
}

impl Cached {
    /// Whether the list can still be served.
    /// A past day read after it ended is final; any other is fresh for [`TODAY_TTL_SECS`].
    fn fresh(&self, now: i64) -> bool {
        if self.fetched_unix >= self.day_end {
            return true;
        }
        now - self.fetched_unix < TODAY_TTL_SECS && now >= self.fetched_unix
    }
}

/// What the timeline shows next to its segment count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Load {
    /// Nothing asked, or the last ask failed or is parked: the in-app history stands alone.
    Idle,
    /// A fetch is running.
    Loading,
    /// The day's list is cached.
    Ready,
}

/// The per camera and day cache plus the requests in flight.
#[derive(Clone, Debug, Default)]
pub struct DayEvents {
    cache: HashMap<Key, Cached>,
    inflight: HashSet<Key>,
    /// A request Eco held back because the window was away.
    deferred: bool,
}

impl DayEvents {
    /// Whether to fetch `key` now. `false` when the day is cached and fresh, a fetch for it
    /// already runs, or `gated` (Eco with the window away): then the ask is remembered for
    /// [`Self::take_deferred`]. A `true` marks the key in flight.
    pub fn request(&mut self, key: &Key, now: i64, gated: bool) -> bool {
        if self.cache.get(key).is_some_and(|c| c.fresh(now)) {
            self.deferred = false;
            return false;
        }
        if self.inflight.contains(key) {
            self.deferred = false;
            return false;
        }
        if gated {
            self.deferred = true;
            return false;
        }
        self.deferred = false;
        self.inflight.insert(key.clone());
        true
    }

    /// Whether a request was parked by the Eco gate, clearing the mark.
    pub fn take_deferred(&mut self) -> bool {
        std::mem::take(&mut self.deferred)
    }

    /// Drops a parked request (the panel closed).
    pub fn forget_deferred(&mut self) {
        self.deferred = false;
    }

    /// Stores the reply of a fetch. `None` is a failure: nothing is cached, so the next open
    /// asks again, and the timeline keeps the in-app history.
    ///
    /// `day_end` ends the day (a 23 h or 25 h day is not 86 400 s). Above [`MAX_DAY_EVENTS`]
    /// the newest are kept. The cache holds at most [`MAX_CACHED_DAYS`] days.
    pub fn loaded(
        &mut self,
        key: Key,
        day_end: i64,
        fetched_unix: i64,
        result: Option<Vec<Event>>,
    ) {
        self.inflight.remove(&key);
        let Some(mut events) = result else {
            return;
        };
        let day_start = key.1;
        events.retain(|(t, _)| day_start <= *t && *t < day_end);
        events.sort_by_key(|(t, _)| *t);
        dedup(&mut events);
        // Oldest first: drop from the front so the newest alarms stay.
        if events.len() > MAX_DAY_EVENTS {
            events.drain(..events.len() - MAX_DAY_EVENTS);
        }
        if !self.cache.contains_key(&key) && self.cache.len() >= MAX_CACHED_DAYS {
            let oldest = self
                .cache
                .iter()
                .min_by_key(|(_, c)| c.fetched_unix)
                .map(|(k, _)| k.clone());
            if let Some(k) = oldest {
                self.cache.remove(&k);
            }
        }
        self.cache.insert(
            key,
            Cached {
                events,
                day_end,
                fetched_unix,
            },
        );
    }

    /// Forgets everything about a camera (it was removed).
    pub fn forget_device(&mut self, device: &DeviceId) {
        self.cache.retain(|(d, _), _| d != device);
        self.inflight.retain(|(d, _)| d != device);
    }

    /// The cached events of the day, oldest first.
    pub fn get(&self, device: &DeviceId, day_start: i64) -> &[Event] {
        self.cache
            .get(&(device.clone(), day_start))
            .map_or(&[], |c| c.events.as_slice())
    }

    /// What to show for the day.
    pub fn load(&self, device: &DeviceId, day_start: i64) -> Load {
        let key = (device.clone(), day_start);
        if self.inflight.contains(&key) {
            Load::Loading
        } else if self.cache.contains_key(&key) {
            Load::Ready
        } else {
            Load::Idle
        }
    }
}

/// The in-app history and the cloud list as one oldest-first list, one marker per second and
/// kind.
pub fn merge(history: Vec<Event>, cloud: &[Event]) -> Vec<Event> {
    let mut out = history;
    out.extend_from_slice(cloud);
    out.sort_by_key(|(t, _)| *t);
    dedup(&mut out);
    out
}

/// Drops repeats of the same (second, kind), keeping the first, whatever their order.
fn dedup(events: &mut Vec<Event>) {
    let mut seen = HashSet::new();
    events.retain(|e| seen.insert(e.clone()));
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 1_700_006_400; // a day start (any value works)
    const DAY_SECS: i64 = 86_400;
    const END: i64 = DAY + DAY_SECS;

    fn key() -> Key {
        (DeviceId::new("ezviz:cam"), DAY)
    }

    fn ev(offset: i64, kind: EventKind) -> Event {
        (DAY + offset, kind)
    }

    #[test]
    fn a_first_request_fetches_once_and_a_second_waits_for_the_first() {
        let mut d = DayEvents::default();
        assert!(d.request(&key(), DAY + 10, false));
        assert_eq!(d.load(&key().0, DAY), Load::Loading);
        assert!(!d.request(&key(), DAY + 11, false), "already in flight");
    }

    #[test]
    fn a_loaded_day_is_served_from_the_cache_without_a_fetch() {
        let mut d = DayEvents::default();
        let past_now = DAY + DAY_SECS + 500;
        assert!(d.request(&key(), past_now, false));
        d.loaded(key(), END, past_now, Some(vec![ev(100, EventKind::Person)]));
        assert_eq!(d.load(&key().0, DAY), Load::Ready);
        assert_eq!(d.get(&key().0, DAY), [ev(100, EventKind::Person)]);
        // A day that ended before it was read is final: no refresh, however long after.
        assert!(!d.request(&key(), past_now + 10_000_000, false));
    }

    #[test]
    fn today_is_read_again_after_the_ttl_and_not_before() {
        let mut d = DayEvents::default();
        let t0 = DAY + 3_000;
        assert!(d.request(&key(), t0, false));
        d.loaded(key(), END, t0, Some(Vec::new()));
        assert!(!d.request(&key(), t0 + TODAY_TTL_SECS - 1, false));
        assert!(d.request(&key(), t0 + TODAY_TTL_SECS, false));
        // The old list stays on show while the new one loads.
        assert_eq!(d.load(&key().0, DAY), Load::Loading);
    }

    #[test]
    fn a_day_cached_before_it_ended_is_read_again_once_it_is_past() {
        let mut d = DayEvents::default();
        let t0 = DAY + 80_000;
        assert!(d.request(&key(), t0, false));
        d.loaded(key(), END, t0, Some(Vec::new()));
        // Next morning the cached list may lack the evening's alarms.
        assert!(d.request(&key(), DAY + DAY_SECS + 600, false));
    }

    #[test]
    fn caches_are_per_camera_and_day() {
        let mut d = DayEvents::default();
        let now = DAY + DAY_SECS * 3;
        d.request(&key(), now, false);
        d.loaded(key(), END, now, Some(vec![ev(5, EventKind::Motion)]));
        assert!(d.get(&DeviceId::new("ezviz:other"), DAY).is_empty());
        assert!(d.get(&key().0, DAY + DAY_SECS).is_empty());
        assert!(d.request(&(DeviceId::new("ezviz:other"), DAY), now, false));
        assert!(d.request(&(key().0, DAY + DAY_SECS), now, false));
    }

    #[test]
    fn a_failure_caches_nothing_and_the_next_open_asks_again() {
        let mut d = DayEvents::default();
        assert!(d.request(&key(), DAY + 5, false));
        d.loaded(key(), END, DAY + 6, None);
        assert_eq!(d.load(&key().0, DAY), Load::Idle);
        assert!(d.get(&key().0, DAY).is_empty());
        assert!(d.request(&key(), DAY + 7, false));
    }

    #[test]
    fn the_eco_gate_parks_the_request_until_the_window_is_back() {
        let mut d = DayEvents::default();
        assert!(!d.request(&key(), DAY + 5, true), "gated: no fetch");
        assert_eq!(
            d.load(&key().0, DAY),
            Load::Idle,
            "and nothing is in flight"
        );
        assert!(d.take_deferred());
        assert!(!d.take_deferred(), "taken once");
        // The retry after the window returns goes through, once.
        assert!(d.request(&key(), DAY + 9, false));
        assert!(!d.take_deferred());
    }

    #[test]
    fn a_cached_day_is_not_parked_by_the_gate() {
        let mut d = DayEvents::default();
        let now = DAY + DAY_SECS + 1;
        d.request(&key(), now, false);
        d.loaded(key(), END, now, Some(Vec::new()));
        assert!(!d.request(&key(), now + 5, true));
        assert!(!d.take_deferred(), "nothing to fetch, nothing to defer");
    }

    #[test]
    fn loaded_keeps_only_the_day_sorts_dedups_and_caps() {
        let mut d = DayEvents::default();
        d.request(&key(), DAY + DAY_SECS + 1, false);
        let mut raw = vec![
            ev(300, EventKind::Person),
            ev(100, EventKind::Motion),
            ev(100, EventKind::Motion),
            (DAY - 1, EventKind::Motion),
            (DAY + DAY_SECS, EventKind::Motion),
        ];
        raw.extend((0..2_000).map(|i| ev(i % 80_000 + 400, EventKind::Sound)));
        d.loaded(key(), END, DAY + DAY_SECS + 1, Some(raw));
        let got = d.get(&key().0, DAY);
        assert_eq!(got.len(), MAX_DAY_EVENTS);
        assert!(got.windows(2).all(|w| w[0].0 <= w[1].0));
        // The newest 500 stay (offsets 1900..=2399), the oldest are dropped.
        assert_eq!(got[0], ev(1_900, EventKind::Sound));
        assert_eq!(got[MAX_DAY_EVENTS - 1], ev(2_399, EventKind::Sound));
        assert!(!got.contains(&ev(100, EventKind::Motion)));
        assert!(!got.contains(&(DAY - 1, EventKind::Motion)));
    }

    #[test]
    fn small_days_are_sorted_and_deduped_whole() {
        let mut d = DayEvents::default();
        d.request(&key(), END + 1, false);
        let raw = vec![
            ev(300, EventKind::Person),
            ev(100, EventKind::Motion),
            ev(100, EventKind::Motion),
        ];
        d.loaded(key(), END, END + 1, Some(raw));
        assert_eq!(
            d.get(&key().0, DAY),
            [ev(100, EventKind::Motion), ev(300, EventKind::Person)]
        );
    }

    #[test]
    fn the_day_end_decides_which_events_belong_to_a_short_or_long_day() {
        let mut d = DayEvents::default();
        let short_end = DAY + 23 * 3_600;
        d.request(&key(), short_end + 1, false);
        d.loaded(
            key(),
            short_end,
            short_end + 1,
            Some(vec![
                ev(22 * 3_600, EventKind::Motion),
                ev(23 * 3_600, EventKind::Motion), // the next day's first second
            ]),
        );
        assert_eq!(d.get(&key().0, DAY), [ev(22 * 3_600, EventKind::Motion)]);

        let k2 = (DeviceId::new("ezviz:long"), DAY);
        let long_end = DAY + 25 * 3_600;
        d.request(&k2, long_end + 1, false);
        d.loaded(
            k2.clone(),
            long_end,
            long_end + 1,
            Some(vec![ev(24 * 3_600 + 10, EventKind::Motion)]),
        );
        assert_eq!(d.get(&k2.0, DAY).len(), 1, "inside a 25 h day");
        // Final only once it has ended: read before the 25 h day was over, it is read again.
        let k3 = (DeviceId::new("ezviz:late"), DAY);
        d.request(&k3, DAY + 24 * 3_600 + 30, false);
        d.loaded(
            k3.clone(),
            long_end,
            DAY + 24 * 3_600 + 30,
            Some(Vec::new()),
        );
        assert!(d.request(&k3, DAY + 24 * 3_600 + 5_000, false));
    }

    #[test]
    fn the_cache_is_bounded_and_drops_the_list_read_longest_ago() {
        let mut d = DayEvents::default();
        let dev = DeviceId::new("ezviz:cam");
        for i in 0..(MAX_CACHED_DAYS as i64 + 10) {
            let key = (dev.clone(), DAY + i * DAY_SECS);
            d.request(&key, 1_000_000_000 + i, false);
            d.loaded(
                key.clone(),
                key.1 + DAY_SECS,
                1_000_000_000 + i,
                Some(Vec::new()),
            );
        }
        assert_eq!(d.cache.len(), MAX_CACHED_DAYS);
        assert_eq!(d.load(&dev, DAY), Load::Idle, "the oldest read went first");
        let newest = DAY + (MAX_CACHED_DAYS as i64 + 9) * DAY_SECS;
        assert_eq!(d.load(&dev, newest), Load::Ready);
        // Replacing an entry already there evicts nobody.
        let key = (dev.clone(), newest);
        d.loaded(
            key.clone(),
            key.1 + DAY_SECS,
            2_000_000_000,
            Some(Vec::new()),
        );
        assert_eq!(d.cache.len(), MAX_CACHED_DAYS);
    }

    #[test]
    fn forgetting_a_camera_drops_its_lists_and_running_fetches_only() {
        let mut d = DayEvents::default();
        let other = (DeviceId::new("ezviz:other"), DAY);
        d.request(&key(), END + 1, false);
        d.loaded(key(), END, END + 1, Some(vec![ev(5, EventKind::Motion)]));
        d.request(&other, END + 1, false);
        d.loaded(other.clone(), END, END + 1, Some(Vec::new()));
        let running = (key().0, DAY + DAY_SECS);
        assert!(d.request(&running, END + 1, false));
        d.forget_device(&key().0);
        assert_eq!(d.load(&key().0, DAY), Load::Idle);
        assert_eq!(d.load(&running.0, running.1), Load::Idle);
        assert_eq!(d.load(&other.0, DAY), Load::Ready);
    }

    #[test]
    fn merge_dedups_by_time_and_kind_and_keeps_both_sources() {
        let history = vec![ev(50, EventKind::Motion), ev(10, EventKind::Person)];
        let cloud = [
            ev(10, EventKind::Person), // the same alarm: one marker
            ev(10, EventKind::Motion), // same second, other kind: kept
            ev(5, EventKind::Sound),   // only in the cloud list (before the app started)
        ];
        let got = merge(history, &cloud);
        assert_eq!(got.len(), 4);
        assert_eq!(got[0], ev(5, EventKind::Sound));
        assert_eq!(got[3], ev(50, EventKind::Motion));
        assert!(got.contains(&ev(10, EventKind::Person)));
        assert!(got.contains(&ev(10, EventKind::Motion)));
        assert!(got.windows(2).all(|w| w[0].0 <= w[1].0));
    }
    #[test]
    fn merge_of_nothing_is_nothing() {
        assert!(merge(Vec::new(), &[]).is_empty());
    }
}
