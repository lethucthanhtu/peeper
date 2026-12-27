//! Drives the real `Tracker` and `StoryEngine` over a scenario the way the app's story hub does
//! and records what they did, with the truth walker of every track.

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use camdeck_geo::synth::SynthDetection;
use camdeck_sitemap::story::rounded_window;
use camdeck_sitemap::{
    CameraKey, Class, Det, Hist, PairState, Story, StoryEngine, StoryId, StoryState, TrackEvent,
    TrackId, TrackMotion, Tracker, View, ViewKey,
};

use crate::scenario::{IMAGE_PX, Scenario};

/// Side of the patch a look is taken from, pixels.
const LOOK_PX: usize = 8;
/// Seconds simulated after the last detection so that the last tracks end.
const TAIL_S: f32 = 10.0;

/// One track of one camera.
#[derive(Debug)]
pub struct TrackRec {
    /// Camera index.
    pub cam: usize,
    /// How many frames each truth walker was assigned to the track.
    votes: BTreeMap<u32, u32>,
    /// Time of the first assigned detection, seconds.
    pub first_t: f32,
    /// Time of the last assigned detection, seconds.
    pub last_t: f32,
    /// Time of the `Started` event, if the track was confirmed.
    pub started: Option<f32>,
    /// Time of the `Ended` event, if it ended.
    pub ended: Option<f32>,
    /// Foot pixel at each assigned detection.
    pub obs: Vec<(f32, [f32; 2])>,
    /// Clothing colour at the first assigned detection.
    pub first_colour: [u8; 3],
    /// Clothing colour at the latest assigned detection.
    pub last_colour: [u8; 3],
}

impl TrackRec {
    /// The walker most of the detections belong to (the lowest id on a tie).
    pub fn walker(&self) -> Option<u32> {
        let mut best: Option<(u32, u32)> = None;
        for (&w, &n) in &self.votes {
            if best.is_none_or(|(_, m)| n > m) {
                best = Some((w, n));
            }
        }
        best.map(|(w, _)| w)
    }
}

/// One story the engine opened.
#[derive(Debug)]
pub struct StoryRec {
    /// Index of the track that ended.
    pub track: usize,
    /// Camera it ended in.
    pub cam: usize,
    /// Time the story opened (the `Ended` event), seconds.
    pub opened: f32,
    /// The state from each time it changed on.
    pub states: Vec<(f32, StoryState)>,
    /// The camera the story pointed at, from each time it changed on.
    pub toward: Vec<(f32, Option<usize>)>,
    /// The selected route's unrounded p10-p90 window, from each time it changed on.
    pub raw_windows: Vec<(f32, Option<(f32, f32)>)>,
    /// First time the story said "overdue".
    pub first_overdue: Option<f32>,
}

impl StoryRec {
    /// The state just before time `t`.
    pub fn state_before(&self, t: f32) -> Option<StoryState> {
        before(&self.states, t)
    }

    /// The last forecast before time `t`: the state and the camera the story pointed at. A story
    /// closed by then, rightly or not, keeps the forecast it had when it was closed.
    pub fn forecast_before(&self, t: f32) -> Option<(StoryState, Option<usize>)> {
        let closed = self.states.iter().find(|(_, s)| *s == StoryState::Arrived);
        let t = closed.map_or(t, |(at, _)| t.min(*at));
        Some((self.state_before(t)?, before(&self.toward, t).flatten()))
    }

    /// The raw p10-p90 window paired with the last forecast before time `t`.
    pub fn raw_window_before(&self, t: f32) -> Option<(f32, f32)> {
        let closed = self
            .states
            .iter()
            .find(|(_, state)| *state == StoryState::Arrived);
        let t = closed.map_or(t, |(at, _)| t.min(*at));
        before(&self.raw_windows, t).flatten()
    }
}

/// The value of a change log just before time `t`.
fn before<T: Copy>(log: &[(f32, T)], t: f32) -> Option<T> {
    log.iter().rev().find(|(at, _)| *at < t).map(|(_, v)| *v)
}

/// A detection on a track, with what the tracker knew of the track's motion in that frame.
#[derive(Debug)]
pub struct Point {
    /// Camera index.
    pub cam: usize,
    /// Time of the detection, seconds.
    pub t_s: f32,
    /// The walker of the detection (truth, for scoring only).
    pub walker: u32,
    /// The tracker's motion of the track, if it had one.
    pub motion: Option<TrackMotion>,
}

/// An arrival the engine linked to an open story.
#[derive(Debug)]
pub struct Link {
    /// Index of the story.
    pub story: usize,
    /// Index of the track that arrived.
    pub to_track: usize,
}

/// Everything the engine did over the scenario.
#[derive(Debug, Default)]
pub struct Run {
    /// Tracks of all cameras in order of first appearance.
    pub tracks: Vec<TrackRec>,
    /// Stories in order of opening.
    pub stories: Vec<StoryRec>,
    /// Links in order of time.
    pub links: Vec<Link>,
    /// Every detection on a track in order of time.
    pub points: Vec<Point>,
    /// Transits learned per zone pair at the end of the run.
    pub pair_counts: Vec<u32>,
}

impl Run {
    /// Tracks the tracker confirmed, with their index.
    pub fn confirmed(&self) -> impl Iterator<Item = (usize, &TrackRec)> {
        self.tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.started.is_some())
    }
}

/// Runs the engine over `scenario`. With `appearance` the engine gets every track's look (as
/// with the owner's appearance setting on); without it, it pairs on time, direction and class.
pub fn run(scenario: &Scenario, appearance: bool) -> Run {
    let mut d = Driver::new(scenario.cameras(), appearance);
    let tail = (TAIL_S * scenario.fps).ceil() as usize;
    for f in 0..scenario.frames() + tail {
        let dets = if f < scenario.frames() {
            scenario.frame(f)
        } else {
            &[]
        };
        d.step(scenario.time(f), dets);
    }
    d.run.pair_counts = d.engine.transit().stats().iter().map(|s| s.count).collect();
    d.run
}

struct Driver {
    keys: Vec<ViewKey>,
    trackers: Vec<Tracker>,
    engine: StoryEngine,
    base: Instant,
    run: Run,
    appearance: bool,
    track_ix: HashMap<TrackId, usize>,
    story_ix: HashMap<StoryId, usize>,
}

impl Driver {
    fn new(cameras: usize, appearance: bool) -> Self {
        let mut engine = StoryEngine::new();
        engine.appearance_mut().enabled = appearance;
        Self {
            keys: (0..cameras)
                .map(|c| ViewKey {
                    camera: CameraKey(format!("cam{c}")),
                    view: View::Home,
                })
                .collect(),
            trackers: (0..cameras).map(|_| Tracker::new()).collect(),
            engine,
            base: Instant::now(),
            run: Run::default(),
            appearance,
            track_ix: HashMap::new(),
            story_ix: HashMap::new(),
        }
    }

    /// One frame: every camera's tracker, then the engine's clock.
    fn step(&mut self, t_s: f32, frame: &[SynthDetection]) {
        let now = self.base + Duration::from_secs_f32(t_s);
        for cam in 0..self.trackers.len() {
            let mine: Vec<&SynthDetection> = frame.iter().filter(|d| d.cam == cam).collect();
            let dets: Vec<Det> = mine.iter().map(|d| det_of(d)).collect();
            let events = self.trackers[cam].update(&dets, now);
            self.assign(cam, t_s, &mine);
            for ev in &events {
                self.event(cam, t_s, now, ev);
            }
        }
        self.tick(t_s, now);
    }

    /// Records which truth walker every assigned detection belongs to.
    fn assign(&mut self, cam: usize, t_s: f32, mine: &[&SynthDetection]) {
        let pairs: Vec<(usize, TrackId)> = self.trackers[cam].assignments().to_vec();
        for (di, id) in pairs {
            let Some(det) = mine.get(di) else { continue };
            self.run.points.push(Point {
                cam,
                t_s,
                walker: det.track_truth,
                motion: self.trackers[cam].motion(id),
            });
            let ix = *self.track_ix.entry(id).or_insert_with(|| {
                self.run.tracks.push(TrackRec {
                    cam,
                    votes: BTreeMap::new(),
                    first_t: t_s,
                    last_t: t_s,
                    started: None,
                    ended: None,
                    obs: Vec::new(),
                    first_colour: det.colour,
                    last_colour: det.colour,
                });
                self.run.tracks.len() - 1
            });
            let rec = &mut self.run.tracks[ix];
            *rec.votes.entry(det.track_truth).or_insert(0) += 1;
            rec.last_t = t_s;
            rec.obs.push((t_s, foot(det)));
            rec.last_colour = det.colour;
        }
    }

    fn event(&mut self, cam: usize, t_s: f32, now: Instant, ev: &TrackEvent) {
        let key = &self.keys[cam];
        match ev {
            TrackEvent::Started { id, .. } => {
                let Some(&ti) = self.track_ix.get(id) else {
                    return;
                };
                self.run.tracks[ti].started = Some(t_s);
                let hist = self.look(self.run.tracks[ti].first_colour);
                let linked = self.engine.on_start(key, ev, hist, now);
                if let Some(&si) = linked.and_then(|(sid, _)| self.story_ix.get(&sid)) {
                    self.run.links.push(Link {
                        story: si,
                        to_track: ti,
                    });
                }
            }
            TrackEvent::Ended { id, .. } => {
                let Some(&ti) = self.track_ix.get(id) else {
                    return;
                };
                self.run.tracks[ti].ended = Some(t_s);
                let hist = self.look(self.run.tracks[ti].last_colour);
                if let Some(sid) = self.engine.on_end(key, ev, hist, now) {
                    self.story_ix.insert(sid, self.run.stories.len());
                    self.run.stories.push(StoryRec {
                        track: ti,
                        cam,
                        opened: t_s,
                        states: Vec::new(),
                        toward: Vec::new(),
                        raw_windows: Vec::new(),
                        first_overdue: None,
                    });
                }
            }
        }
    }

    /// The histogram the engine gets for a track, when appearance is on.
    fn look(&self, colour: [u8; 3]) -> Option<Hist> {
        self.appearance.then(|| look(colour)).flatten()
    }

    fn tick(&mut self, t_s: f32, now: Instant) {
        for story in self.engine.tick(now) {
            let Some(&si) = self.story_ix.get(&story.id) else {
                continue;
            };
            let rec = &mut self.run.stories[si];
            if rec.states.last().is_none_or(|(_, s)| *s != story.state) {
                rec.states.push((t_s, story.state));
            }
            let toward = story
                .toward
                .as_ref()
                .and_then(|to| self.keys.iter().position(|k| k.camera == *to));
            if rec.toward.last().is_none_or(|(_, c)| *c != toward) {
                rec.toward.push((t_s, toward));
            }
            let raw_window = raw_window(&self.engine, &story);
            if let StoryState::Expected { window_s } = story.state {
                // `raw_window` picks the route again: stop if it is not the one the app shows.
                assert_eq!(
                    raw_window.map(rounded_window),
                    Some(window_s),
                    "the unrounded window is not the one the story shows"
                );
            }
            if rec
                .raw_windows
                .last()
                .is_none_or(|(_, previous)| *previous != raw_window)
            {
                rec.raw_windows.push((t_s, raw_window));
            }
            if story.state == StoryState::Overdue && rec.first_overdue.is_none() {
                rec.first_overdue = Some(t_s);
            }
        }
    }
}

/// The unrounded window of the route selected as the story's `toward` camera.
fn raw_window(engine: &StoryEngine, story: &Story) -> Option<(f32, f32)> {
    let exit = engine.exit_zone(story.id)?;
    let toward = story.toward.as_ref()?;
    engine
        .transit()
        .routes_from(exit)
        .into_iter()
        .filter_map(|(zone, state)| match state {
            PairState::Ready {
                window_s, share, ..
            } if engine
                .zones()
                .view_of(zone)
                .is_some_and(|view| view.camera == *toward) =>
            {
                Some((zone, share, window_s))
            }
            PairState::Ready { .. } | PairState::Learning { .. } => None,
        })
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
        .map(|(_, _, window)| window)
}

/// The detection as the tracker takes it: normalised corners.
fn det_of(d: &SynthDetection) -> Det {
    let [x, y, w, h] = d.rect;
    Det {
        rect: [
            x / IMAGE_PX[0],
            y / IMAGE_PX[1],
            (x + w) / IMAGE_PX[0],
            (y + h) / IMAGE_PX[1],
        ],
        class: Class::Person,
        score: 0.9,
    }
}

/// The colour histogram of a person in `colour`, as the app takes it from a frame.
pub fn look(colour: [u8; 3]) -> Option<Hist> {
    let [r, g, b] = colour;
    let px: Vec<u8> = (0..LOOK_PX * LOOK_PX)
        .flat_map(|_| [b, g, r, 255])
        .collect();
    Hist::from_bgra(
        &px,
        LOOK_PX as u32,
        LOOK_PX as u32,
        LOOK_PX * 4,
        [0.0, 0.0, 1.0, 1.0],
    )
}

/// The foot pixel of a detection box.
pub fn foot(d: &SynthDetection) -> [f32; 2] {
    [d.rect[0] + d.rect[2] / 2.0, d.rect[1] + d.rect[3]]
}

/// A run of one true transit: a walker leaves camera 0 at 0 s and starts a track in camera 1 at
/// `at` seconds. The story points at `toward` from 0 s with a window of 5 to 15 s, or is still
/// learning when `toward` is `None`.
#[cfg(test)]
pub fn one_transit(toward: Option<usize>, at: f32) -> Run {
    let track = |cam, first_t, last_t, ended| TrackRec {
        cam,
        votes: BTreeMap::from([(7, 1)]),
        first_t,
        last_t,
        started: Some(first_t),
        ended,
        obs: Vec::new(),
        first_colour: [0; 3],
        last_colour: [0; 3],
    };
    let state = match toward {
        Some(_) => StoryState::Expected { window_s: (5, 15) },
        None => StoryState::Learning { k: 0, n: 20 },
    };
    Run {
        tracks: vec![
            track(0, -10.0, 0.0, Some(0.0)),
            track(1, at, at + 10.0, None),
        ],
        stories: vec![StoryRec {
            track: 0,
            cam: 0,
            opened: 0.0,
            states: vec![(0.0, state)],
            toward: vec![(0.0, toward)],
            raw_windows: toward.map_or_else(Vec::new, |_| vec![(0.0, Some((5.0, 15.0)))]),
            first_overdue: None,
        }],
        ..Run::default()
    }
}

#[cfg(test)]
mod tests {
    use camdeck_geo::synth::SynthClass;

    use super::*;

    const FPS: f32 = 4.0;
    /// Seconds between two walkers.
    const EVERY_S: f32 = 40.0;
    /// When a walker shows up in camera 1, seconds after it showed up in camera 0.
    const ARRIVES_S: f32 = 14.0;

    /// `walker` crossing the picture of `cam` in 4 s, `t` seconds after it came in.
    fn crossing(cam: usize, walker: u32, t: f32) -> Option<SynthDetection> {
        let (w, h) = (0.1 * IMAGE_PX[0], 0.3 * IMAGE_PX[1]);
        (0.0..=4.0).contains(&t).then(|| SynthDetection {
            cam,
            t_s: t,
            rect: [(0.05 + 0.2 * t) * IMAGE_PX[0], 0.4 * IMAGE_PX[1], w, h],
            class: SynthClass::Person,
            track_truth: walker,
            colour: [90, 90, 90],
        })
    }

    #[test]
    fn a_live_run_records_the_camera_a_story_points_at() {
        let walkers = 30;
        let mut d = Driver::new(2, false);
        for f in 0..(walkers as f32 * EVERY_S * FPS) as usize {
            let t_s = f as f32 / FPS;
            let walker = (t_s / EVERY_S) as u32;
            let t = t_s - walker as f32 * EVERY_S;
            let seen: Vec<SynthDetection> = [(0, t), (1, t - ARRIVES_S)]
                .into_iter()
                .filter_map(|(cam, t)| crossing(cam, walker, t))
                .collect();
            d.step(t_s, &seen);
        }
        let from_first: Vec<&StoryRec> = d.run.stories.iter().filter(|s| s.cam == 0).collect();
        let (first, last) = (from_first[0], from_first[from_first.len() - 1]);
        assert_eq!(first.toward.first().map(|(_, c)| *c), Some(None));
        let arrival = (walkers - 1) as f32 * EVERY_S + ARRIVES_S;
        let forecast = last.forecast_before(arrival);
        assert_eq!(forecast.and_then(|(_, toward)| toward), Some(1));
    }
}
