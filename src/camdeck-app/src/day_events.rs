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
const DAY_SECS: i64 = 86_400;

/// `(device, day start in unix seconds)`.
pub type Key = (DeviceId, i64);

/// One alarm of the day: `(unix seconds, kind)`.
pub type Event = (i64, EventKind);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Cached {
    events: Vec<Event>,
    /// When the list was read, unix seconds.
    fetched_unix: i64,
}

impl Cached {
    /// Whether the list can still be served for the day starting at `day_start`.
    /// A past day read after it ended is final; any other is fresh for [`TODAY_TTL_SECS`].
    fn fresh(&self, day_start: i64, now: i64) -> bool {
        if self.fetched_unix >= day_start + DAY_SECS {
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
        if self.cache.get(key).is_some_and(|c| c.fresh(key.1, now)) {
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
    pub fn loaded(&mut self, key: Key, fetched_unix: i64, result: Option<Vec<Event>>) {
        self.inflight.remove(&key);
        let Some(mut events) = result else {
            return;
        };
        let day_start = key.1;
        events.retain(|(t, _)| day_start <= *t && *t < day_start + DAY_SECS);
        events.sort_by_key(|(t, _)| *t);
        dedup(&mut events);
        events.truncate(MAX_DAY_EVENTS);
        self.cache.insert(
            key,
            Cached {
                events,
                fetched_unix,
            },
        );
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
        d.loaded(key(), past_now, Some(vec![ev(100, EventKind::Person)]));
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
        d.loaded(key(), t0, Some(Vec::new()));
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
        d.loaded(key(), t0, Some(Vec::new()));
        // Next morning the cached list may lack the evening's alarms.
        assert!(d.request(&key(), DAY + DAY_SECS + 600, false));
    }

    #[test]
    fn caches_are_per_camera_and_day() {
        let mut d = DayEvents::default();
        let now = DAY + DAY_SECS * 3;
        d.request(&key(), now, false);
        d.loaded(key(), now, Some(vec![ev(5, EventKind::Motion)]));
        assert!(d.get(&DeviceId::new("ezviz:other"), DAY).is_empty());
        assert!(d.get(&key().0, DAY + DAY_SECS).is_empty());
        assert!(d.request(&(DeviceId::new("ezviz:other"), DAY), now, false));
        assert!(d.request(&(key().0, DAY + DAY_SECS), now, false));
    }

    #[test]
    fn a_failure_caches_nothing_and_the_next_open_asks_again() {
        let mut d = DayEvents::default();
        assert!(d.request(&key(), DAY + 5, false));
        d.loaded(key(), DAY + 6, None);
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
        d.loaded(key(), now, Some(Vec::new()));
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
        d.loaded(key(), DAY + DAY_SECS + 1, Some(raw));
        let got = d.get(&key().0, DAY);
        assert_eq!(got.len(), MAX_DAY_EVENTS);
        assert_eq!(got[0], ev(100, EventKind::Motion));
        assert_eq!(got[1], ev(300, EventKind::Person));
        assert!(got.windows(2).all(|w| w[0].0 <= w[1].0));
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
