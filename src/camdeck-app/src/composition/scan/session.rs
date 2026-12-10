//! What the runner keeps between the effects of one scan.
//!
//! Each effect runs on its own task, so the frame a capture took waits here for the save
//! that follows, next to the scan's folder and mask model. Everything is keyed by the scan number: a late task of an earlier scan
//! finds a newer number and leaves its result on the floor.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use image::RgbImage;

use super::save::Work;

/// The scan's work, shared by the save and finish tasks; a save holds it while it runs.
pub(super) type SharedWork = Arc<Mutex<Work>>;

#[derive(Default)]
struct Session {
    seq: u64,
    frame: Option<RgbImage>,
    work: Option<SharedWork>,
}

fn session() -> MutexGuard<'static, Session> {
    static SESSION: OnceLock<Mutex<Session>> = OnceLock::new();
    SESSION
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Scan `seq` starts with `work`; whatever an earlier scan left is dropped.
pub(super) fn begin(seq: u64, work: Work) {
    *session() = Session {
        seq,
        frame: None,
        work: Some(Arc::new(Mutex::new(work))),
    };
}

/// The work of scan `seq`, when it is still current.
pub(super) fn work(seq: u64) -> Option<SharedWork> {
    let s = session();
    if s.seq != seq {
        return None;
    }
    s.work.clone()
}

/// Keeps the frame scan `seq` just captured. `false` when that scan is no longer current.
pub(super) fn put_frame(seq: u64, frame: RgbImage) -> bool {
    let mut s = session();
    if s.seq != seq {
        return false;
    }
    s.frame = Some(frame);
    true
}

/// Takes the last frame of scan `seq`.
pub(super) fn take_frame(seq: u64) -> Option<RgbImage> {
    let mut s = session();
    if s.seq != seq {
        return None;
    }
    s.frame.take()
}

/// Scan `seq` ended; its frame is dropped and its work handed over for the last write.
pub(super) fn end(seq: u64) -> Option<SharedWork> {
    let mut s = session();
    if s.seq != seq {
        return None;
    }
    s.frame = None;
    s.work.take()
}

/// Locks `work`, also after a panic in an earlier holder.
pub(super) fn lock(work: &SharedWork) -> MutexGuard<'_, Work> {
    work.lock().unwrap_or_else(|e| e.into_inner())
}
