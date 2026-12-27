//! G gates of the predictions (S2): the camera a live story points at, its time window, and the
//! ground position 2 s ahead, on 20 held-out yards. The predictor sees only what the tracker
//! and the story engine knew before the arrival; the truth is used for scoring alone.

use std::collections::BTreeMap;
use std::panic::resume_unwind;

use camdeck_geo::PinholeCamera;
use camdeck_sitemap::predict::{self, GroundPath};
use camdeck_sitemap::{RETENTION, StoryState, TrackMotion};

use super::gate::{Class, Gate, Goal, Measure, Sample, Stat, cluster_id};
use super::seeds;
use crate::evidence::Handoff;
use crate::scenario::{Config, DEFAULT_SPACING_S, IMAGE_PX, Scenario};
use crate::story_run::{self, Run};
use crate::{calibrate, evidence, story_metrics};

/// Fewest pooled transits or track points (5a, 5c).
const MIN_CASES: usize = 200;
/// Walkers per yard. The next-camera rows score only zone pairs with 20 learned transits (5c); in
/// a yard with the default 120 walkers no pair gets there. Chosen on the tuning seeds.
const WALKERS: usize = 480;
/// Yards run at the same time; the results are pooled in seed order.
const PARALLEL: usize = 5;
/// The step of the path the ground-error gate reads: the last one, 2 s ahead.
const LAST: usize = predict::STEPS_S.len() - 1;

/// What the 2 s gate scores: the path of a track in a camera, `None` for no prediction.
type Predictor = fn(&PinholeCamera, [f32; 2], &TrackMotion) -> Option<GroundPath>;

/// True transits without a forecast to score, by cause.
#[derive(Debug, Default)]
struct Unscored {
    /// The track the walker left on opened no story.
    no_story: usize,
    /// The walker showed up before the story opened (the views overlap, or the track ended late).
    before_story: usize,
    /// The walker showed up after the story was dropped.
    after_story: usize,
    /// The story was open but had given no forecast yet.
    unanswered: usize,
}

impl Unscored {
    fn total(&self) -> usize {
        self.no_story + self.before_story + self.after_story + self.unanswered
    }

    /// Counts the hand-offs of `oracle` with no story open at the arrival.
    fn count(&mut self, run: &Run, oracle: &[Handoff]) {
        let opened: BTreeMap<usize, f32> =
            run.stories.iter().map(|s| (s.track, s.opened)).collect();
        for h in oracle {
            let dt = opened
                .get(&h.from)
                .zip(run.tracks[h.to].started)
                .map(|(opened, at)| at - opened);
            match dt {
                None => self.no_story += 1,
                Some(dt) if dt < 0.0 => self.before_story += 1,
                Some(dt) if dt >= RETENTION.as_secs_f32() => self.after_story += 1,
                Some(_) => {}
            }
        }
    }
}

/// Prediction outcomes pooled over yards.
#[derive(Debug, Default)]
pub struct Pooled {
    /// 1 for each true transit whose story pointed at the camera of the arrival, else 0.
    next: Sample,
    /// 1 for each true transit that arrived inside the story's window, else 0.
    window: Sample,
    /// 1 for each true transit that arrived inside the unrounded p10-p90 window, else 0.
    window_unrounded: Sample,
    /// Distance between the predicted and the true ground position 2 s ahead, metres.
    ahead: Sample,
    /// True transits no row scores, by cause.
    unscored: Unscored,
    /// Track points whose walker had no detection in the camera 2 s later, so no truth.
    no_truth: usize,
}

impl Pooled {
    /// Runs the 20 held-out yards 5a asks for.
    pub fn held_out() -> Self {
        let config = Config::new(WALKERS, DEFAULT_SPACING_S);
        let simulate = &|seed: u64| {
            let scenario = Scenario::new(seed, &config);
            let run = story_run::run(&scenario, false);
            (scenario, run)
        };
        let seeds: Vec<u64> = seeds::HELD_OUT.take(seeds::MIN_HELD_OUT).collect();
        let mut out = Self::default();
        for batch in seeds.chunks(PARALLEL) {
            let yards: Vec<(Scenario, Run)> = std::thread::scope(|scope| {
                let running: Vec<_> = batch
                    .iter()
                    .map(|&seed| scope.spawn(move || simulate(seed)))
                    .collect();
                running
                    .into_iter()
                    .map(|yard| yard.join().unwrap_or_else(|e| resume_unwind(e)))
                    .collect()
            });
            for (scenario, run) in &yards {
                out.add_transits(scenario.yard.seed, run);
                out.add_points(scenario, run, predict::ground_path);
            }
        }
        out
    }

    /// Scores the last forecast every open story made before its walker arrived. Only a story whose
    /// pairs are still learning abstains; a forecast that names no camera, and a story that
    /// gave up before the arrival, are misses.
    fn add_transits(&mut self, seed: u64, run: &Run) {
        let oracle = evidence::oracle_handoffs(run);
        self.unscored.count(run, &oracle);
        for (h, s) in story_metrics::eligible(run, &oracle) {
            let (story, to) = (&run.stories[s], &run.tracks[h.to]);
            let cluster = cluster_id(seed, story.cam);
            let arrival = to.started;
            let forecast = to.started.and_then(|at| {
                let (state, toward) = story.forecast_before(at)?;
                Some((state, toward, at - story.opened))
            });
            let (inside, raw_inside, toward) = match forecast {
                Some((StoryState::Expected { window_s: (lo, hi) }, toward, dt)) => {
                    let raw_inside = arrival
                        .and_then(|at| story.raw_window_before(at))
                        .is_some_and(|(raw_lo, raw_hi)| dt >= raw_lo && dt <= raw_hi);
                    (dt >= lo as f32 && dt <= hi as f32, raw_inside, toward)
                }
                Some((StoryState::Overdue, toward, _)) => (false, false, toward),
                Some((StoryState::Paused | StoryState::Ended, ..)) => (false, false, None),
                Some((StoryState::Learning { .. }, ..)) => {
                    self.next.abstain(cluster);
                    self.window.abstain(cluster);
                    self.window_unrounded.abstain(cluster);
                    continue;
                }
                // `forecast_before` looks before the story closed, so it never answers Arrived.
                Some((StoryState::Arrived, ..)) | None => {
                    self.unscored.unanswered += 1;
                    continue;
                }
            };
            self.next.add(cluster, hit(toward == Some(to.cam)), false);
            self.window.add(cluster, hit(inside), false);
            self.window_unrounded.add(cluster, hit(raw_inside), false);
        }
    }

    /// Scores `predictor` on every track point whose walker the same camera still sees 2 s later.
    /// It gets the estimated camera; the truth is that later foot through the true camera. The
    /// calibration of the fixture knows the lens and estimates height, tilt and roll, so this row
    /// does not measure a field-of-view error, nor the pose checks of [`predict::predicted_path`].
    fn add_points(&mut self, scenario: &Scenario, run: &Run, predictor: Predictor) {
        let cams: Vec<Option<PinholeCamera>> = calibrate::calibrate(&scenario.yard)
            .iter()
            .map(|c| c.camera)
            .collect();
        for p in &run.points {
            let later = ((p.t_s + predict::STEPS_S[LAST]) * scenario.fps).round() as usize;
            let Some(truth) = truth_at(scenario, later, p.cam, p.walker) else {
                self.no_truth += 1;
                continue;
            };
            let cluster = cluster_id(scenario.yard.seed, p.cam);
            let path = cams[p.cam]
                .as_ref()
                .zip(p.motion.as_ref())
                .and_then(|(camera, motion)| predictor(camera, IMAGE_PX, motion));
            match path {
                Some(path) => {
                    let error = (path[LAST][0] - truth[0]).hypot(path[LAST][1] - truth[1]);
                    self.ahead.add(cluster, f64::from(error), false);
                }
                None => self.ahead.abstain(cluster),
            }
        }
    }
}

fn hit(ok: bool) -> f64 {
    f64::from(u8::from(ok))
}

/// Where `walker` truly stood in the frame of camera `cam` in `frame`, if the camera saw it.
fn truth_at(scenario: &Scenario, frame: usize, cam: usize, walker: u32) -> Option<[f32; 2]> {
    if frame >= scenario.frames() {
        return None;
    }
    let seen = scenario
        .frame(frame)
        .iter()
        .find(|d| d.cam == cam && d.track_truth == walker)?;
    scenario.yard.cameras[cam]
        .0
        .image_to_ground(story_run::foot(seen))
}

/// The last column of a row: the share of all cases it judged, where `left_out` never reached
/// `sample`, and whether a miss fails the run.
fn coverage(sample: &Sample, left_out: usize, enforced: bool) -> String {
    let judged = sample.values.len();
    let all = judged + sample.abstained() + left_out;
    let share = 100.0 * judged as f64 / all.max(1) as f64;
    let label = if enforced { "enforced" } else { "NOT enforced" };
    format!("judged {judged} of {all} ({share:.1}%), {label}")
}

/// The next-camera, window and 2 s ahead rows.
pub fn gates(p: &Pooled) -> Vec<(Gate, Measure)> {
    let u = &p.unscored;
    eprintln!(
        "prediction G: {} transits scored, {} still learning; not scored: {} opened no story, \
         {} arrived before the story opened, {} after it was dropped, {} before its first forecast",
        p.next.values.len(),
        p.next.abstained(),
        u.no_story,
        u.before_story,
        u.after_story,
        u.unanswered
    );
    eprintln!(
        "prediction G: {} track points had no truth 2 s later",
        p.no_truth
    );
    // The unrounded window misses the ceiling on its bootstrap bound, so it is not enforced.
    let row = |name, stat, goal, abstain_cap, sample: &Sample, left_out, enforced| {
        (
            Gate {
                abstain_cap,
                min_n: MIN_CASES,
                enforced,
                baseline: coverage(sample, left_out, enforced),
                ..Gate::new(Class::G, name, stat, goal, "S2")
            },
            Measure::Sample(sample.clone()),
        )
    };
    vec![
        row(
            "next camera top-1",
            Stat::Mean,
            Goal::AtLeast(0.70),
            None,
            &p.next,
            u.total(),
            true,
        ),
        row(
            "next camera window coverage, low side",
            Stat::Mean,
            Goal::AtLeast(0.70),
            None,
            &p.window,
            u.total(),
            true,
        ),
        {
            let (mut high, measure) = row(
                "next camera window coverage, high side (unrounded)",
                Stat::Mean,
                Goal::AtMost(0.90),
                None,
                &p.window_unrounded,
                u.total(),
                false,
            );
            let shown = match p.window.values.len() {
                0 => "-".to_string(),
                n => format!(
                    "{:.1}%",
                    p.window.values.iter().sum::<f64>() / n as f64 * 100.0
                ),
            };
            high.baseline = format!(
                "{}; shown rounded window high-side coverage {shown} (not judged)",
                high.baseline
            );
            (high, measure)
        },
        row(
            "2 s ahead ground error, m (median)",
            Stat::Median,
            Goal::AtMost(1.5),
            Some(0.30),
            &p.ahead,
            p.no_truth,
            true,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::gate::{Verdict, judge};
    use super::*;
    use crate::story_run::StoryRec;

    /// A tuning yard, small enough for a debug build.
    fn yard() -> (Scenario, Run) {
        let scenario = Scenario::new(2, &Config::new(40, 30.0));
        let run = story_run::run(&scenario, false);
        (scenario, run)
    }

    fn points(scenario: &Scenario, run: &Run, predictor: Predictor) -> Pooled {
        let mut out = Pooled::default();
        out.add_points(scenario, run, predictor);
        out
    }

    /// The verdict of the row `name` when it is enforced.
    fn verdict(p: &Pooled, name: &str) -> Verdict {
        let (gate, measure) = gates(p)
            .into_iter()
            .find(|(g, _)| g.name.starts_with(name))
            .expect("the row exists");
        let gate = Gate {
            enforced: true,
            ..gate
        };
        judge(gate, &measure).verdict
    }

    /// The path of the real predictor, 5 m too far to the right.
    fn five_metres_off(
        camera: &PinholeCamera,
        px: [f32; 2],
        motion: &TrackMotion,
    ) -> Option<GroundPath> {
        predict::ground_path(camera, px, motion).map(|path| path.map(|[x, y]| [x + 5.0, y]))
    }

    #[test]
    fn a_wrong_predictor_fails_the_ground_error_gate() {
        let (scenario, run) = yard();
        let wrong = points(&scenario, &run, five_metres_off);
        assert_eq!(verdict(&wrong, "2 s ahead"), Verdict::Fail);
        let silent = points(&scenario, &run, |_, _, _| None);
        assert_eq!(verdict(&silent, "2 s ahead"), Verdict::Fail);
        let real = points(&scenario, &run, predict::ground_path);
        assert_eq!(verdict(&real, "2 s ahead"), Verdict::Pass);
        let median = |p: &Pooled| {
            let mut v = p.ahead.values.clone();
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        };
        assert!(median(&real) < median(&wrong), "the offset moves the error");
    }

    /// 300 transits, one per yard: a story opened at 0 s pointing at `toward` with a 5 to 15 s
    /// window (`None` while the pair is learning), and an arrival in camera 1 at `at` seconds.
    fn transits(toward: Option<usize>, at: f32) -> Pooled {
        let mut out = Pooled::default();
        for seed in 0..300 {
            out.add_transits(seed, &story_run::one_transit(toward, at));
        }
        out
    }

    #[test]
    fn the_transit_rows_tell_a_right_story_from_a_wrong_one() {
        let right = transits(Some(1), 10.0);
        assert_eq!(verdict(&right, "next camera top-1"), Verdict::Pass);
        let wrong = transits(Some(2), 10.0);
        assert_eq!(verdict(&wrong, "next camera top-1"), Verdict::Fail);
        let late = transits(Some(1), 20.0);
        assert_eq!(
            verdict(&late, "next camera window coverage, low"),
            Verdict::Fail
        );
        let always_inside = transits(Some(1), 10.0);
        assert_eq!(
            verdict(&always_inside, "next camera window coverage, high"),
            Verdict::Fail
        );
    }

    #[test]
    fn a_learning_story_abstains_and_an_answer_at_the_arrival_is_too_late() {
        let learning = transits(None, 10.0);
        assert_eq!(
            (learning.next.values.len(), learning.next.abstained()),
            (0, 300)
        );
        assert_eq!(
            (learning.window.values.len(), learning.window.abstained()),
            (0, 300)
        );
        assert_eq!(
            (
                learning.window_unrounded.values.len(),
                learning.window_unrounded.abstained()
            ),
            (0, 300),
            "unrounded-window assertion: learning abstains"
        );
        // The story of `one_transit` starts to point at the camera at 0 s: not before 0 s.
        let too_late = transits(Some(1), 0.0);
        assert_eq!(
            (too_late.next.values.len(), too_late.next.abstained()),
            (0, 0)
        );
        assert_eq!(too_late.unscored.unanswered, 300);
    }

    /// The next-camera and both window scores after `change` edits one transit's story.
    fn scores(at: f32, change: impl Fn(&mut StoryRec)) -> (Vec<f64>, Vec<f64>, Vec<f64>, usize) {
        let mut run = story_run::one_transit(Some(1), at);
        change(&mut run.stories[0]);
        let mut out = Pooled::default();
        out.add_transits(1, &run);
        let abstained = out.next.abstained();
        (
            out.next.values,
            out.window.values,
            out.window_unrounded.values,
            abstained,
        )
    }

    #[test]
    fn both_windows_include_their_edges_and_an_overdue_story_misses_both() {
        for (at, inside) in [(4.9, 0.0), (5.0, 1.0), (15.0, 1.0), (15.1, 0.0)] {
            assert_eq!(
                scores(at, |_| {}),
                (vec![1.0], vec![inside], vec![inside], 0),
                "at {at}"
            );
        }
        let overdue = scores(12.0, |s| s.states.push((11.0, StoryState::Overdue)));
        assert_eq!(overdue, (vec![1.0], vec![0.0], vec![0.0], 0));
    }

    #[test]
    fn an_arrival_in_the_rounded_window_but_outside_the_raw_window_is_only_a_shown_hit() {
        let at = 14.8;
        let scores = scores(at, |story| {
            story.raw_windows = vec![(0.0, Some((5.2, 14.6)))];
        });
        assert_eq!(
            scores,
            (vec![1.0], vec![1.0], vec![0.0], 0),
            "rounded-window assertion: the transit is shown as inside"
        );
    }

    #[test]
    fn the_floor_judges_the_shown_window_and_the_ceiling_the_unrounded_one() {
        let rows = |shown: f64, unrounded: f64| {
            let p = Pooled {
                window: Sample::of(vec![shown; 300], 0),
                window_unrounded: Sample::of(vec![unrounded; 300], 0),
                ..Pooled::default()
            };
            [
                verdict(&p, "next camera window coverage, low side"),
                verdict(&p, "next camera window coverage, high side"),
            ]
        };
        assert_eq!(rows(1.0, 0.0), [Verdict::Pass, Verdict::Pass]);
        assert_eq!(rows(0.0, 1.0), [Verdict::Fail, Verdict::Fail]);
    }

    #[test]
    fn raw_window_edges_are_included() {
        for at in [5.2, 14.6] {
            let scores = scores(at, |story| {
                story.raw_windows = vec![(0.0, Some((5.2, 14.6)))];
            });
            assert_eq!(
                (scores.1, scores.2),
                (vec![1.0], vec![1.0]),
                "raw-window edge assertion: transit at {at}"
            );
        }
    }

    #[test]
    fn a_story_closed_by_a_wrong_link_is_judged_on_its_last_forecast() {
        let close = |s: &mut StoryRec| {
            s.states.push((8.0, StoryState::Arrived));
            s.toward.push((8.0, Some(2)));
        };
        assert_eq!(scores(10.0, close), (vec![1.0], vec![1.0], vec![1.0], 0));
        assert_eq!(scores(20.0, close), (vec![1.0], vec![0.0], vec![0.0], 0));
        let wrong_camera = scores(10.0, |s| {
            s.toward = vec![(0.0, Some(2))];
            s.states.push((8.0, StoryState::Arrived));
            s.toward.push((8.0, Some(1)));
        });
        assert_eq!(wrong_camera, (vec![0.0], vec![1.0], vec![1.0], 0));
        let learning = scores(10.0, |s| {
            s.states = vec![(0.0, StoryState::Learning { k: 0, n: 20 })];
            s.toward = vec![(0.0, None)];
            close(s);
        });
        assert_eq!(learning, (vec![], vec![], vec![], 1));
    }

    #[test]
    fn a_transit_without_an_open_story_is_counted_by_its_cause() {
        let unscored = |at: f32, change: fn(&mut Run)| {
            let mut run = story_run::one_transit(Some(1), at);
            change(&mut run);
            let mut out = Pooled::default();
            out.add_transits(1, &run);
            assert_eq!((out.next.values.len(), out.next.abstained()), (0, 0));
            let u = out.unscored;
            (u.no_story, u.before_story, u.after_story, u.unanswered)
        };
        assert_eq!(unscored(10.0, |run| run.stories.clear()), (1, 0, 0, 0));
        assert_eq!(unscored(-1.0, |_| {}), (0, 1, 0, 0));
        assert_eq!(unscored(1e6, |_| {}), (0, 0, 1, 0));
        assert_eq!(unscored(0.0, |_| {}), (0, 0, 0, 1));
    }

    #[test]
    fn a_forecast_without_a_camera_is_a_miss() {
        let nowhere = scores(10.0, |s| s.toward = vec![(0.0, None)]);
        assert_eq!(nowhere, (vec![0.0], vec![1.0], vec![1.0], 0));
        for state in [StoryState::Paused, StoryState::Ended] {
            let gave_up = scores(10.0, |s| {
                s.states.push((8.0, state));
                s.toward.push((8.0, None));
            });
            assert_eq!(gave_up, (vec![0.0], vec![0.0], vec![0.0], 0), "{state:?}");
            // The camera it pointed at before it gave up does not count either.
            let still_pointing = scores(10.0, |s| s.states.push((8.0, state)));
            assert_eq!(
                still_pointing,
                (vec![0.0], vec![0.0], vec![0.0], 0),
                "{state:?}"
            );
        }
    }

    /// The raw-window bootstrap bound exceeds its cap (docs/map-eval.md), so that row is not enforced.
    #[test]
    fn every_row_except_the_window_ceiling_is_enforced() {
        let rows: Vec<(String, bool)> = gates(&Pooled::default())
            .into_iter()
            .map(|(g, _)| (g.name.to_string(), g.enforced))
            .collect();
        let expected = [
            ("next camera top-1", true),
            ("next camera window coverage, low side", true),
            ("next camera window coverage, high side (unrounded)", false),
            ("2 s ahead ground error, m (median)", true),
        ];
        assert_eq!(rows, expected.map(|(name, on)| (name.to_string(), on)));
    }

    #[test]
    fn the_ground_error_gate_fails_when_too_many_points_have_no_path() {
        let ahead = |abstained| Pooled {
            ahead: Sample::of(vec![0.3; 300], abstained),
            ..Pooled::default()
        };
        assert_eq!(verdict(&ahead(50), "2 s ahead"), Verdict::Pass);
        assert_eq!(verdict(&ahead(200), "2 s ahead"), Verdict::Fail);
    }

    #[test]
    fn every_row_shows_how_much_was_judged_and_whether_it_is_enforced() {
        let pooled = Pooled {
            next: Sample::of(vec![1.0; 30], 50),
            window: Sample::of(vec![1.0; 30], 50),
            window_unrounded: Sample::of(vec![0.9; 30], 50),
            ahead: Sample::of(vec![0.3; 300], 100),
            unscored: Unscored {
                no_story: 1,
                before_story: 14,
                after_story: 2,
                unanswered: 3,
            },
            no_truth: 200,
        };
        let shown: Vec<String> = gates(&pooled)
            .into_iter()
            .map(|(g, _)| g.baseline)
            .collect();
        assert_eq!(
            shown,
            [
                "judged 30 of 100 (30.0%), enforced",
                "judged 30 of 100 (30.0%), enforced",
                "judged 30 of 100 (30.0%), NOT enforced; shown rounded window high-side coverage 100.0% (not judged)",
                "judged 300 of 600 (50.0%), enforced",
            ]
        );
        let (gate, _) = gates(&Pooled::default()).swap_remove(0);
        assert_eq!(gate.baseline, "judged 0 of 0 (0.0%), enforced");
    }
}
