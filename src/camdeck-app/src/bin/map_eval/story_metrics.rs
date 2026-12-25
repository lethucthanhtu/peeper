//! Metrics of the story engine's hand-off linking and transit windows against the truth.

use std::collections::{BTreeMap, BTreeSet};

use camdeck_sitemap::{LEARN_N, RETENTION, StoryState};

use crate::evidence::Handoff;
use crate::report::{SeedReport, ratio};
use crate::story_run::Run;

const GROUP: &str = "story engine (Tracker + StoryEngine, appearance off)";

/// Adds the story rows of `run` to `report`; `oracle` are the true hand-offs, `hours` the
/// simulated time.
pub fn push_rows(report: &mut SeedReport, run: &Run, oracle: &[Handoff], hours: f64) {
    let walker = |t: usize| run.tracks[t].walker();
    let eligible = eligible(run, oracle);
    let correct = run
        .links
        .iter()
        .filter(|l| {
            walker(run.stories[l.story].track) == walker(l.to_track) && walker(l.to_track).is_some()
        })
        .count();
    let found = eligible
        .iter()
        .filter(|(h, _)| {
            run.links
                .iter()
                .any(|l| l.to_track == h.to && walker(run.stories[l.story].track) == walker(h.to))
        })
        .count();
    let (hit, miss, ready) = coverage(run, &eligible);
    let (false_over, missed_link) = false_overdue(run);

    report.push(
        GROUP,
        "tracks per walker-camera visit",
        "x",
        fragmentation(run),
    );
    report.push(
        GROUP,
        "true hand-offs with a story open",
        "%",
        pct(eligible.len(), oracle.len()),
    );
    report.push(GROUP, "links made", "count", Some(run.links.len() as f64));
    let learned = run.pair_counts.iter().filter(|&&n| n >= LEARN_N).count();
    report.push(
        GROUP,
        "zone pairs with a transit",
        "count",
        Some(run.pair_counts.len() as f64),
    );
    report.push(
        GROUP,
        "zone pairs learned (20 transits)",
        "count",
        Some(learned as f64),
    );
    report.push(
        GROUP,
        "handoff precision",
        "%",
        pct(correct, run.links.len()),
    );
    report.push(
        GROUP,
        "handoff recall (of open stories)",
        "%",
        pct(found, eligible.len()),
    );
    report.push(
        GROUP,
        "arrivals with a ready window",
        "%",
        pct(hit + miss, eligible.len()),
    );
    report.push(
        GROUP,
        "transit interval coverage (nominal 80)",
        "%",
        pct(hit, hit + miss),
    );
    report.push(
        GROUP,
        "arrivals after overdue or window",
        "%",
        pct(ready.saturating_sub(hit), ready),
    );
    report.push(
        GROUP,
        "false overdue",
        "per h",
        Some(false_over as f64 / hours),
    );
    report.push(
        GROUP,
        "  of which walker already re-seen",
        "per h",
        Some(missed_link as f64 / hours),
    );
}

/// The true hand-offs with a story open at the arrival, each with the index of that story.
pub fn eligible<'a>(run: &Run, oracle: &'a [Handoff]) -> Vec<(&'a Handoff, usize)> {
    let story_of: BTreeMap<usize, usize> = run
        .stories
        .iter()
        .enumerate()
        .map(|(i, s)| (s.track, i))
        .collect();
    oracle
        .iter()
        .filter_map(|h| {
            let s = *story_of.get(&h.from)?;
            let dt = run.tracks[h.to].started? - run.stories[s].opened;
            (0.0..RETENTION.as_secs_f32())
                .contains(&dt)
                .then_some((h, s))
        })
        .collect()
}

/// Tracks the tracker made per distinct (walker, camera) it was truly in: 1.0 is no splits.
fn fragmentation(run: &Run) -> Option<f64> {
    let visits: BTreeSet<(u32, usize)> = run
        .confirmed()
        .filter_map(|(_, t)| Some((t.walker()?, t.cam)))
        .collect();
    let tracks = run
        .confirmed()
        .filter(|(_, t)| t.walker().is_some())
        .count();
    ratio(tracks, visits.len())
}

/// `(hits, misses, with a window)` over the true hand-offs with an open story. A hit is an
/// arrival inside the `Expected` window; an arrival after the window closed or once the story
/// said overdue is a miss; a story still learning (or arrived or paused) has no window.
fn coverage(run: &Run, eligible: &[(&Handoff, usize)]) -> (usize, usize, usize) {
    let (mut hit, mut miss) = (0, 0);
    for (h, s) in eligible {
        let story = &run.stories[*s];
        let Some(at) = run.tracks[h.to].started else {
            continue;
        };
        match story.state_before(at) {
            Some(StoryState::Expected { window_s: (lo, hi) }) => {
                let dt = at - story.opened;
                if dt >= lo as f32 && dt <= hi as f32 {
                    hit += 1;
                } else {
                    miss += 1;
                }
            }
            Some(StoryState::Overdue) => miss += 1,
            _ => {}
        }
    }
    (hit, miss, hit + miss)
}

/// Stories that said overdue although their walker showed up in another camera later, and how
/// many of those had the walker already seen again (a missed link) when they said it.
fn false_overdue(run: &Run) -> (usize, usize) {
    let (mut all, mut relinked) = (0, 0);
    for story in &run.stories {
        let Some(overdue_at) = story.first_overdue else {
            continue;
        };
        let Some(walker) = run.tracks[story.track].walker() else {
            continue;
        };
        let next = run
            .confirmed()
            .filter(|(_, t)| t.walker() == Some(walker) && t.cam != story.cam)
            .filter_map(|(_, t)| t.started.filter(|&s| s >= story.opened))
            .min_by(f32::total_cmp);
        if let Some(next) = next {
            all += 1;
            relinked += usize::from(next <= overdue_at);
        }
    }
    (all, relinked)
}

fn pct(a: usize, b: usize) -> Option<f64> {
    ratio(a, b).map(|r| r * 100.0)
}
