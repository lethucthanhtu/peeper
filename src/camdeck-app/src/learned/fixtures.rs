//! Test doubles and a synthetic walk through the live pipeline for the saver tests.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use camdeck_sitemap::model::{LearnedFile, Opened};
use camdeck_sitemap::{
    CameraKey, Class, Det, Node, StoryEngine, TrackEvent, Tracker, View, ViewKey,
};

use super::{LearnedError, LearnedStore, SyncInput};

/// Where a person leaves a camera, and where they appear on the next one.
pub(super) const EXIT: [f32; 2] = [0.9, 0.5];

pub(super) fn secs(t: Instant, s: u64) -> Instant {
    t + Duration::from_secs(s)
}

pub(super) fn key(cam: &str) -> CameraKey {
    CameraKey(cam.to_owned())
}

pub(super) fn vk(cam: &str) -> ViewKey {
    ViewKey {
        camera: key(cam),
        view: View::Home,
    }
}

/// A preview build with tracking on and these cameras configured.
pub(super) fn input(cams: &[&str]) -> SyncInput {
    SyncInput {
        preview: true,
        tracking: true,
        forget_epoch: 0,
        cameras: cams.iter().map(|c| key(c)).collect::<BTreeSet<_>>(),
    }
}

/// An in-memory store that counts what the saver asks of it.
#[derive(Default)]
pub(super) struct Fake {
    pub file: RefCell<Option<LearnedFile>>,
    pub read_only: bool,
    pub loads: Cell<u32>,
    pub saves: Cell<u32>,
    pub deletes: Cell<u32>,
    /// Another program holds the file: deleting it fails.
    pub locked: Cell<bool>,
}

impl Fake {
    pub fn calls(&self) -> (u32, u32, u32) {
        (self.loads.get(), self.saves.get(), self.deletes.get())
    }
}

impl LearnedStore for Fake {
    fn load(&self) -> Result<Option<Opened<LearnedFile>>, LearnedError> {
        self.loads.set(self.loads.get() + 1);
        Ok(self.file.borrow().clone().map(|file| Opened {
            file,
            read_only: self.read_only,
        }))
    }

    fn save(&self, file: &LearnedFile) -> Result<(), LearnedError> {
        self.saves.set(self.saves.get() + 1);
        *self.file.borrow_mut() = Some(file.clone());
        Ok(())
    }

    fn delete(&self) -> Result<(), LearnedError> {
        self.deletes.set(self.deletes.get() + 1);
        if self.locked.get() {
            return Err(std::io::Error::other("locked").into());
        }
        *self.file.borrow_mut() = None;
        Ok(())
    }
}

/// A person's box with the feet at `(x, 0.5)`.
fn person(x: f32) -> Det {
    Det {
        rect: [x - 0.04, 0.3, x + 0.04, 0.5],
        class: Class::Person,
        score: 0.9,
    }
}

/// One person walks out of `from` at [`EXIT`] and shows up at `to` `gap_s` seconds after the
/// track ended. Both go through a real [`Tracker`]; the events it returns feed the engine.
/// Returns the time the person appeared at `to`.
pub(super) fn cycle(
    e: &mut StoryEngine,
    from: &str,
    to: &str,
    base: Instant,
    gap_s: u64,
) -> Instant {
    let mut leaving = Tracker::new();
    for i in 0..6u8 {
        let t = base + Duration::from_millis(500 * u64::from(i));
        leaving.update(&[person(0.6 + 0.06 * f32::from(i))], t);
    }
    let gone = base + Duration::from_millis(6500);
    let ended = leaving.update(&[], gone);
    assert_eq!(ended.len(), 1, "the track ends: {ended:?}");
    assert!(e.on_end(&vk(from), &ended[0], None, gone).is_some());

    let mut arriving = Tracker::new();
    let first = secs(gone, gap_s);
    assert!(arriving.update(&[person(0.1)], first).is_empty());
    let second = first + Duration::from_millis(500);
    let started = arriving.update(&[person(0.1)], second);
    assert_eq!(started.len(), 1, "the track starts: {started:?}");
    e.on_start(&vk(to), &started[0], None, second);
    second
}

/// Enough walks (a minute apart, 8 to 15 s between the two cameras) for the pair to be ready.
/// Returns the time after the last one.
pub(super) fn teach(e: &mut StoryEngine, from: &str, to: &str, t0: Instant) -> Instant {
    for i in 0..22u64 {
        cycle(e, from, to, secs(t0, i * 60), 8 + i % 8);
    }
    secs(t0, 22 * 60)
}

/// One more person leaves `from` at `t` (no arrival): a change the engine has to save.
pub(super) fn touch(e: &mut StoryEngine, from: &str, t: Instant) {
    let mut tracker = Tracker::new();
    for i in 0..6u8 {
        let at = t + Duration::from_millis(500 * u64::from(i));
        tracker.update(&[person(0.6 + 0.06 * f32::from(i))], at);
    }
    let gone = t + Duration::from_millis(6500);
    let ended = tracker.update(&[], gone);
    assert_eq!(ended.len(), 1);
    assert!(e.on_end(&vk(from), &ended[0], None, gone).is_some());
}

/// What the engine says about a person who just left `from` through [`EXIT`]: the best guess.
pub(super) fn best_guess(e: &mut StoryEngine, from: &str, t: Instant) -> Option<Node> {
    let ev = TrackEvent::Ended {
        id: camdeck_sitemap::TrackId::fresh(),
        at: EXIT,
        heading: 0.0,
        speed: 0.0,
        class: Class::Person,
    };
    let id = e.on_end(&vk(from), &ev, None, t)?;
    let stories = e.tick(secs(t, 5));
    let story = stories.into_iter().find(|s| s.id == id)?;
    story.top.first().map(|(node, _)| *node)
}
