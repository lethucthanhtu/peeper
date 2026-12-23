//! What the map remembers about the cameras it follows by picture: their last fix, when they are
//! due, and the one looked at now.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use camdeck_sitemap::CameraKey;
use tokio::sync::watch;

/// How long after an answer a camera is looked at again, and the first wait after a failure.
const PERIOD: Duration = Duration::from_secs(60);
/// The longest wait after repeated failures.
const BACK_OFF_MAX: Duration = Duration::from_secs(10 * 60);
/// How long an answer counts.
const FIX_LIFE: Duration = Duration::from_secs(3 * 60);
/// How long the picture gets to settle after a move, a stop or a scene jump.
const SETTLE: Duration = Duration::from_secs(10);
/// The same for a move that goes on until its stop; the stop then sets [`SETTLE`].
const UNTIL_STOP: Duration = Duration::from_secs(60);

/// Ends a job early and wakes whoever waits for that. Equal only to its own clones.
#[derive(Clone, Debug)]
pub struct StopSignal(Arc<watch::Sender<bool>>);

impl Default for StopSignal {
    fn default() -> Self {
        Self(Arc::new(watch::Sender::new(false)))
    }
}

impl PartialEq for StopSignal {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl StopSignal {
    pub(crate) fn set(&self) {
        self.0.send_replace(true);
    }

    #[cfg(test)]
    pub(crate) fn is_set(&self) -> bool {
        *self.0.borrow()
    }

    /// Returns once [`StopSignal::set`] was called.
    pub(crate) async fn stopped(&self) {
        // The sender lives in `self`, so the wait cannot fail.
        let _ = self.0.subscribe().wait_for(|stop| *stop).await;
    }
}

/// What looking at one camera found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Found {
    /// The picture was placed on the scan.
    Fix {
        /// How far the camera is turned from its home frame, in degrees, positive to the right.
        turned_deg: f32,
        /// It stands at home by the rule of the check after a scan.
        home: bool,
    },
    /// No answer from this picture; a later one may do better.
    NotNow,
    /// The scan cannot answer for this camera.
    Never,
}

/// What the pictures say about how far a camera is turned from home.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::sitemap) enum Turned {
    /// Nothing; the rules for presets, pans and scans decide.
    Rules,
    /// It is turned, and nobody knows how far.
    Lost,
    /// This many degrees, positive to the right.
    By(f32),
}

/// What decides the heading of one camera.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Heading {
    /// The rules for presets, pans and scans.
    #[default]
    Rules,
    /// The picture taken `at` was placed.
    Fix { turned_deg: f32, at: Instant },
    /// The camera turned since its last fix, and nothing says where to.
    Lost,
}

#[derive(Clone, Debug, Default)]
struct Entry {
    heading: Heading,
    /// Not looked at before this moment; none means at once.
    due: Option<Instant>,
    /// Failures in a row.
    failures: u32,
    /// Its scan cannot answer in this Map visit.
    never: bool,
}

#[derive(Clone, Debug)]
struct Job {
    ticket: u64,
    cam: CameraKey,
    started: Instant,
    stop: StopSignal,
}

/// When a camera was last placed, then since when it is due; what comes first is looked at first.
pub(in crate::sitemap) type Turn = (Option<Instant>, Option<Instant>);

/// The cameras this module follows, and the one it looks at now.
#[derive(Clone, Debug, Default)]
pub(in crate::sitemap) struct LiveHeadings {
    entries: BTreeMap<CameraKey, Entry>,
    job: Option<Job>,
    /// The last ticket given out, for jobs and wake-ups alike.
    ticket: u64,
    /// The wake-up under way.
    wake: Option<u64>,
}

impl LiveHeadings {
    fn next_ticket(&mut self) -> u64 {
        self.ticket = self.ticket.wrapping_add(1);
        self.ticket
    }

    fn entry(&mut self, cam: &CameraKey) -> &mut Entry {
        self.entries.entry(cam.clone()).or_default()
    }

    pub(in crate::sitemap) fn stop_job(&mut self) {
        if let Some(job) = self.job.take() {
            job.stop.set();
        }
    }

    /// An answer about `cam` from before now no longer holds.
    fn discard(&mut self, cam: &CameraKey) {
        if self.job.as_ref().is_some_and(|j| j.cam == *cam) {
            self.stop_job();
        }
    }

    /// `cam` can be looked at for as long as this Map visit lasts.
    pub(in crate::sitemap) fn may_answer(&self, cam: &CameraKey) -> bool {
        !self.entries.get(cam).is_some_and(|e| e.never)
    }

    /// When the fix of `cam` was taken and when it is due, or `None` while it is not due.
    pub(in crate::sitemap) fn due(&self, cam: &CameraKey, now: Instant) -> Option<Turn> {
        let Some(entry) = self.entries.get(cam) else {
            return Some((None, None));
        };
        let fixed_at = match entry.heading {
            Heading::Fix { at, .. } => Some(at),
            Heading::Rules | Heading::Lost => None,
        };
        let waits = entry.due.is_some_and(|due| due > now);
        (!waits).then_some((fixed_at, entry.due))
    }

    /// The camera looked at now.
    pub(in crate::sitemap) fn looks_at(&self) -> Option<&CameraKey> {
        self.job.as_ref().map(|j| &j.cam)
    }

    /// Starts looking at `cam`; returns what the job needs.
    pub(in crate::sitemap) fn start(&mut self, cam: CameraKey, now: Instant) -> (u64, StopSignal) {
        let (ticket, stop) = (self.next_ticket(), StopSignal::default());
        self.job = Some(Job {
            ticket,
            cam,
            started: now,
            stop: stop.clone(),
        });
        (ticket, stop)
    }

    /// The ticket of a new wake-up, or `None` while one is under way.
    pub(in crate::sitemap) fn arm_wake(&mut self) -> Option<u64> {
        if self.wake.is_some() {
            return None;
        }
        self.wake = Some(self.next_ticket());
        self.wake
    }

    /// Wake-up `ticket` is over.
    pub(in crate::sitemap) fn woke(&mut self, ticket: u64) {
        self.wake.take_if(|w| *w == ticket);
    }

    /// No camera needs a wake-up; one still under way is ignored.
    pub(in crate::sitemap) fn drop_wake(&mut self) {
        self.wake = None;
    }

    /// The answer of job `ticket`. A job that was ended, or replaced, has no say. Returns the
    /// camera when it stands at home.
    pub(in crate::sitemap) fn answered(
        &mut self,
        ticket: u64,
        found: Found,
        now: Instant,
    ) -> Option<CameraKey> {
        let job = self.job.take_if(|j| j.ticket == ticket)?;
        let entry = self.entry(&job.cam);
        match found {
            Found::Fix { turned_deg, home } => {
                entry.heading = Heading::Fix {
                    turned_deg,
                    at: job.started,
                };
                entry.failures = 0;
                entry.due = Some(now + PERIOD);
                home.then_some(job.cam)
            }
            Found::NotNow => {
                entry.failures = entry.failures.saturating_add(1);
                entry.due = Some(now + back_off(entry.failures));
                None
            }
            Found::Never => {
                entry.never = true;
                None
            }
        }
    }

    /// Peeper is about to move `cam`. The preset rules say where it looks until the next fix.
    pub(in crate::sitemap) fn moved(&mut self, cam: &CameraKey, until_stop: bool, now: Instant) {
        self.discard(cam);
        let entry = self.entry(cam);
        entry.heading = Heading::Rules;
        entry.due = Some(now + if until_stop { UNTIL_STOP } else { SETTLE });
    }

    /// `cam` was stopped, or its picture jumped: a fix from before says nothing any more.
    pub(in crate::sitemap) fn disturbed(&mut self, cam: &CameraKey, now: Instant) {
        self.discard(cam);
        let entry = self.entry(cam);
        if matches!(entry.heading, Heading::Fix { .. }) {
            entry.heading = Heading::Lost;
        }
        entry.due = Some(now + SETTLE);
    }

    /// A new scan of `cam` runs, which may answer where the old one could not.
    pub(in crate::sitemap) fn scanned(&mut self, cam: &CameraKey) {
        self.entry(cam).never = false;
    }

    /// `cam` reports its position, or is removed.
    pub(in crate::sitemap) fn forget(&mut self, cam: &CameraKey) {
        self.discard(cam);
        self.entries.remove(cam);
    }

    /// A new map was built from what `cam` shows now.
    pub(in crate::sitemap) fn rebuilt(&mut self, cam: &CameraKey) {
        self.entry(cam).heading = Heading::Rules;
    }

    /// The Map was left.
    pub(in crate::sitemap) fn leave(&mut self) {
        self.stop_job();
        self.wake = None;
        for entry in self.entries.values_mut() {
            entry.never = false;
        }
    }

    /// How far `cam` is turned from home at `now`.
    pub(in crate::sitemap) fn turned(&self, cam: &CameraKey, now: Instant) -> Turned {
        match self.entries.get(cam).map(|e| e.heading) {
            None | Some(Heading::Rules) => Turned::Rules,
            Some(Heading::Fix { turned_deg, at })
                if now.saturating_duration_since(at) <= FIX_LIFE =>
            {
                Turned::By(turned_deg)
            }
            Some(Heading::Fix { .. } | Heading::Lost) => Turned::Lost,
        }
    }
}

/// The wait after `failures` failures in a row.
fn back_off(failures: u32) -> Duration {
    let doubled = 2u32.saturating_pow(failures.saturating_sub(1));
    PERIOD.saturating_mul(doubled).min(BACK_OFF_MAX)
}
