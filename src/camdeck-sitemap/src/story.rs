//! Stories: one per person who left a camera's view, following them across the blind spots.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use crate::RETENTION;
use crate::appearance::{AppearanceStore, Hist};
use crate::key::{CameraKey, Class, ViewKey};
use crate::sinks::{Sink, SinkModel};
use crate::tracker::{TrackEvent, TrackId};
use crate::transit::{LEARN_N, PairState, TransitModel};
use crate::zones::{ZoneId, ZoneLearner};

mod expire;
mod filter;
mod learned;
mod sinks;
use filter::{Route, SHOWN};

/// Most open stories kept; beyond it the oldest is dropped.
pub const MAX_OPEN: usize = 16;
/// Most blind spots kept per exit zone.
const MAX_BLIND_SPOTS: usize = 8;
/// How long an arrived story is still reported before it is dropped.
const ARRIVED_LINGER: Duration = Duration::from_secs(30);
/// How long after leaving a person may show up when the route is not learned yet, seconds.
const UNLEARNED_LIMIT_S: f32 = 120.0;
/// How much better the best appearance match must be than the second to break a tie.
const TIE_MARGIN: f32 = 0.1;

/// Identifier of one story.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct StoryId(u64);

impl StoryId {
    /// The id with number `n`, for views and test fixtures that build a [`Story`] by hand.
    pub const fn new(n: u64) -> Self {
        StoryId(n)
    }
}

/// A place a person may be.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub enum Node {
    /// In front of a camera, at this entry zone.
    Zone(ZoneId),
    /// In a blind spot registered by the owner (an index into the owner's list).
    BlindSpot(u32),
    /// Left the site.
    LeftSite,
    /// Went indoors.
    Indoors,
    /// Standing still out of sight.
    StandingStill,
}

/// How likely a node is, in words. Never a number.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Likelihood {
    /// The most probable place.
    Likely,
    /// A plausible place.
    Possible,
}

/// The ordinal display band for a posterior share.
pub fn band_for_share(share: f32) -> Option<Likelihood> {
    filter::band(share)
}

/// One posterior-ranked location for an open story.
///
/// The posterior share is ephemeral model output. It is kept with the ordinal band so view-models
/// can show a consistent percentage without recomputing the filter.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RankedNode {
    /// The location ranked by the filter.
    pub node: Node,
    /// Posterior probability mass, from zero through one.
    pub share: f32,
    /// The ordinal wording for [`Self::share`].
    pub band: Likelihood,
}

/// Why a new track was linked to an open story.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum LinkReason {
    /// Only one person could have arrived at that time from that direction.
    TimeAndDirection,
    /// Several could have, and the appearance histograms told them apart.
    Appearance,
}

/// What the story currently says. Whole seconds only.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StoryState {
    /// The route statistics are still being learned: `k` transits of `n`.
    Learning {
        /// Transits seen so far.
        k: u32,
        /// Transits needed.
        n: u32,
    },
    /// An arrival is expected within the window, in seconds since the person left.
    Expected {
        /// Earliest and latest expected arrival, whole seconds.
        window_s: (u32, u32),
    },
    /// The usual time has passed without an arrival.
    Overdue,
    /// The person showed up again.
    Arrived,
    /// The camera they left through is paused, so nothing is expected.
    Paused,
    /// The retention time passed; the story is about to be dropped.
    Ended,
}

/// Round a nominal transit window the same way every story surface does: down at the start and
/// up at the end, so the whole-second range still contains the measured window.
pub fn rounded_window(window_s: (f32, f32)) -> (u32, u32) {
    (window_s.0.floor() as u32, window_s.1.ceil() as u32)
}

/// A person who left a camera's view and where they probably are now.
#[derive(Clone, PartialEq, Debug)]
pub struct Story {
    /// Stable id.
    pub id: StoryId,
    /// Object class.
    pub class: Class,
    /// Whether the person was seen again and linked.
    pub linked: bool,
    /// The camera they left through.
    pub from: CameraKey,
    /// The camera they are expected at, or arrived at.
    pub toward: Option<CameraKey>,
    /// Where the story stands.
    pub state: StoryState,
    /// Seconds since the person left, used only for transient map geometry.
    pub elapsed_s: f32,
    /// The most likely places, best first, at most three.
    pub top: Vec<RankedNode>,
    /// Candidates above the posterior threshold before the visible cap.
    pub candidates: Vec<RankedNode>,
}

/// Owns the zone, transit and appearance state and turns track events into stories.
pub struct StoryEngine {
    zones: ZoneLearner,
    transit: TransitModel,
    appearance: AppearanceStore,
    paused: HashSet<CameraKey>,
    blind: HashMap<ZoneId, Vec<u32>>,
    sinks: SinkModel,
    open: Vec<Open>,
    next: u64,
}

/// A person who left a view and has not been tied to a new track yet (or just was).
struct Open {
    id: StoryId,
    track: TrackId,
    class: Class,
    exit: ZoneId,
    sink: Sink,
    from: ViewKey,
    opened: Instant,
    arrived: Option<(Instant, CameraKey)>,
}

impl StoryEngine {
    /// An engine that has learned nothing yet.
    pub fn new() -> Self {
        Self {
            zones: ZoneLearner::new(),
            transit: TransitModel::new(),
            appearance: AppearanceStore::new(),
            paused: HashSet::new(),
            blind: HashMap::new(),
            sinks: SinkModel::new(),
            open: Vec::new(),
            next: 1,
        }
    }

    /// The learned zones.
    pub fn zones(&self) -> &ZoneLearner {
        &self.zones
    }

    /// The learned transit statistics.
    pub fn transit(&self) -> &TransitModel {
        &self.transit
    }

    /// Exit zone of an open story, if it is still retained by this engine.
    pub fn exit_zone(&self, id: StoryId) -> Option<ZoneId> {
        self.open
            .iter()
            .find(|open| open.id == id)
            .map(|open| open.exit)
    }

    /// The appearance store, to switch it on or off or clear it.
    pub fn appearance_mut(&mut self) -> &mut AppearanceStore {
        &mut self.appearance
    }

    /// A track ended in `view` (`ev` must be [`TrackEvent::Ended`]): open a story for it.
    /// `hist` is the appearance of the person, kept in RAM only. Returns `None` for a paused
    /// camera or an event that is not an end.
    pub fn on_end(
        &mut self,
        view: &ViewKey,
        ev: &TrackEvent,
        hist: Option<Hist>,
        t: Instant,
    ) -> Option<StoryId> {
        self.on_end_at(view, ev, hist.map(|hist| (hist, t)), t)
    }

    /// Opens a story while retaining the original capture time of an appearance histogram.
    pub fn on_end_at(
        &mut self,
        view: &ViewKey,
        ev: &TrackEvent,
        hist: Option<(Hist, Instant)>,
        t: Instant,
    ) -> Option<StoryId> {
        self.expire(t);
        let TrackEvent::Ended {
            id: track, class, ..
        } = ev
        else {
            return None;
        };
        if self.paused.contains(&view.camera) {
            return None;
        }
        let exit = self.zones.observe(view, ev, t)?;
        self.transit.exit(exit);
        let sink = self.classify(exit, ev);
        if let Some((h, at)) = hist {
            self.appearance.put(*track, h, at);
        }
        if self.open.len() >= MAX_OPEN {
            self.open.remove(0);
        }
        let id = StoryId(self.next);
        self.next += 1;
        self.open.push(Open {
            id,
            track: *track,
            class: *class,
            exit,
            sink,
            from: view.clone(),
            opened: t,
            arrived: None,
        });
        Some(id)
    }

    /// A track started in `view` (`ev` must be [`TrackEvent::Started`]): link it to an open story
    /// when exactly one story can be it, or when appearance separates several clearly. An
    /// ambiguous arrival is left unlinked and teaches nothing.
    pub fn on_start(
        &mut self,
        view: &ViewKey,
        ev: &TrackEvent,
        hist: Option<Hist>,
        t: Instant,
    ) -> Option<(StoryId, LinkReason)> {
        self.on_start_at(view, ev, hist.map(|hist| (hist, t)), t)
    }

    /// Handles a track start while retaining the original capture time of an appearance histogram.
    pub fn on_start_at(
        &mut self,
        view: &ViewKey,
        ev: &TrackEvent,
        hist: Option<(Hist, Instant)>,
        t: Instant,
    ) -> Option<(StoryId, LinkReason)> {
        self.expire(t);
        let TrackEvent::Started {
            id: track,
            class,
            retention_continuation,
            ..
        } = ev
        else {
            return None;
        };
        if *retention_continuation {
            return None;
        }
        if self.paused.contains(&view.camera) {
            return None;
        }
        let entry = self.zones.observe(view, ev, t)?;
        if let Some((h, at)) = hist {
            self.appearance.put(*track, h, at);
        }
        let cands: Vec<usize> = (0..self.open.len())
            .filter(|&i| self.can_link(&self.open[i], view, *class, entry, t))
            .collect();
        let (pick, reason) = match cands.as_slice() {
            [] => return None,
            [one] => (*one, LinkReason::TimeAndDirection),
            many => (self.break_tie(many, *track)?, LinkReason::Appearance),
        };
        let o = &mut self.open[pick];
        self.transit.learn(
            o.exit,
            entry,
            t.saturating_duration_since(o.opened).as_secs_f32(),
        );
        o.arrived = Some((t, view.camera.clone()));
        Some((o.id, reason))
    }

    /// The stories as they stand at `t`. A story past the retention time is returned once with
    /// state [`StoryState::Ended`] and then dropped. Expires old state like every entry point
    /// (see [`StoryEngine::expire`]).
    pub fn tick(&mut self, t: Instant) -> Vec<Story> {
        self.expire(t);
        let mut out = Vec::with_capacity(self.open.len());
        let mut keep = Vec::with_capacity(self.open.len());
        for o in std::mem::take(&mut self.open) {
            if t.saturating_duration_since(o.opened) >= RETENTION {
                self.settle(&o);
                out.push(Self::story(
                    &o,
                    StoryState::Ended,
                    None,
                    t.saturating_duration_since(o.opened).as_secs_f32(),
                    Vec::new(),
                    Vec::new(),
                ));
            } else {
                out.push(self.describe(&o, t));
                keep.push(o);
            }
        }
        self.open = keep;
        out
    }

    /// Delay until the next retained story or appearance entry expires.
    pub fn next_expiry(&self, now: Instant) -> Option<Duration> {
        let stories = self.open.iter().flat_map(|open| {
            let retained = RETENTION.saturating_sub(now.saturating_duration_since(open.opened));
            let arrived = open.arrived.as_ref().map(|(at, _)| {
                ARRIVED_LINGER
                    .saturating_add(Duration::from_nanos(1))
                    .saturating_sub(now.saturating_duration_since(*at))
            });
            [Some(retained), arrived]
                .into_iter()
                .flatten()
                .filter(|remaining| !remaining.is_zero())
        });
        stories.chain(self.appearance.next_expiry(now)).min()
    }

    /// Stop producing expectations for `camera`: its stories show as paused and it learns
    /// nothing until resumed.
    pub fn pause_camera(&mut self, camera: &CameraKey) {
        self.paused.insert(camera.clone());
    }

    /// Resume a paused camera.
    pub fn resume_camera(&mut self, camera: &CameraKey) {
        self.paused.remove(camera);
    }

    /// Register owner-marked blind spots (at most 8) on the way out of `exit`.
    pub fn set_blind_spots(&mut self, exit: ZoneId, mut spots: Vec<u32>) {
        spots.truncate(MAX_BLIND_SPOTS);
        self.blind.insert(exit, spots);
    }

    /// Whether the open story `o` could be the person who just started in `view` at `entry`.
    fn can_link(&self, o: &Open, view: &ViewKey, class: Class, entry: ZoneId, t: Instant) -> bool {
        if o.arrived.is_some()
            || o.class != class
            || o.from.camera == view.camera
            || self.paused.contains(&o.from.camera)
        {
            return false;
        }
        let limit = match self.transit.state(o.exit, entry) {
            PairState::Ready {
                overdue_after_s, ..
            } => overdue_after_s,
            PairState::Learning { .. } => UNLEARNED_LIMIT_S,
        };
        t.checked_duration_since(o.opened)
            .is_some_and(|d| d.as_secs_f32() <= limit)
    }

    /// Pick the candidate whose appearance is clearly the closest to the new track's, if the
    /// appearance store is on and everyone has a histogram.
    fn break_tie(&self, cands: &[usize], track: TrackId) -> Option<usize> {
        let new = self.appearance.get(track)?;
        let mut scored = Vec::with_capacity(cands.len());
        for &i in cands {
            let old = self.appearance.get(self.open[i].track)?;
            scored.push((i, new.similarity(old)));
        }
        scored.sort_by(|a, b| b.1.total_cmp(&a.1));
        match scored.as_slice() {
            [(best, a), (_, b), ..] if a - b >= TIE_MARGIN => Some(*best),
            _ => None,
        }
    }

    /// What an open story says at `t`.
    fn describe(&self, o: &Open, t: Instant) -> Story {
        let elapsed = t.saturating_duration_since(o.opened).as_secs_f32();
        if self.paused.contains(&o.from.camera) {
            return Self::story(o, StoryState::Paused, None, elapsed, Vec::new(), Vec::new());
        }
        if let Some((_, cam)) = &o.arrived {
            return Self::story(
                o,
                StoryState::Arrived,
                Some(cam.clone()),
                elapsed,
                Vec::new(),
                Vec::new(),
            );
        }
        let ready: Vec<(ZoneId, f32, (f32, f32), f32)> = self
            .transit
            .routes_from(o.exit)
            .into_iter()
            .filter_map(|(z, st)| match st {
                PairState::Ready {
                    window_s,
                    overdue_after_s,
                    share,
                } => Some((z, share, window_s, overdue_after_s)),
                PairState::Learning { .. } => None,
            })
            .collect();
        let Some(main) = ready
            .iter()
            .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
        else {
            let k = self.transit.learning_progress(o.exit);
            return Self::story(
                o,
                StoryState::Learning { k, n: LEARN_N },
                None,
                elapsed,
                Vec::new(),
                Vec::new(),
            );
        };
        let routes: Vec<Route> = ready
            .iter()
            .map(|&(zone, share, ..)| Route {
                zone,
                share,
                survival: self.transit.survival(o.exit, zone, elapsed),
            })
            .collect();
        let blind = self.blind.get(&o.exit).map_or(&[][..], Vec::as_slice);
        let candidates = filter::rank_all(&filter::posterior(&routes, blind));
        let top = candidates.iter().copied().take(SHOWN).collect();
        let state = if elapsed > main.3 {
            StoryState::Overdue
        } else {
            StoryState::Expected {
                window_s: rounded_window(main.2),
            }
        };
        let toward = self.zones.view_of(main.0).map(|v| v.camera.clone());
        Self::story(o, state, toward, elapsed, top, candidates)
    }

    fn story(
        o: &Open,
        state: StoryState,
        toward: Option<CameraKey>,
        elapsed_s: f32,
        top: Vec<RankedNode>,
        candidates: Vec<RankedNode>,
    ) -> Story {
        Story {
            id: o.id,
            class: o.class,
            linked: o.arrived.is_some(),
            from: o.from.camera.clone(),
            toward,
            state,
            elapsed_s,
            top,
            candidates,
        }
    }
}

impl Default for StoryEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod restore_tests;
#[cfg(test)]
mod sink_tests;
#[cfg(test)]
mod tests;
