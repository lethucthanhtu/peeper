//! What the runner keeps between the effects of one scan.
//!
//! Each effect runs on its own task, so the frame a capture took waits here for the save
//! that follows. Everything is keyed by the scan number: a late task of an earlier scan
//! finds a newer number and leaves its result on the floor.

use std::sync::{Mutex, MutexGuard, OnceLock};

use image::RgbImage;

#[derive(Default)]
struct Session {
    seq: u64,
    frame: Option<RgbImage>,
}

fn session() -> MutexGuard<'static, Session> {
    static SESSION: OnceLock<Mutex<Session>> = OnceLock::new();
    SESSION
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Scan `seq` starts; whatever an earlier scan left is dropped.
pub(super) fn begin(seq: u64) {
    *session() = Session { seq, frame: None };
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

/// Scan `seq` ended; its frame is dropped.
pub(super) fn end(seq: u64) {
    let mut s = session();
    if s.seq == seq {
        s.frame = None;
    }
}
