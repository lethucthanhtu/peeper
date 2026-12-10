//! The time limit and progress reporting shared by every stitcher stage.

use std::time::{Duration, Instant};

use super::StitchError;

/// A deadline that long loops check between units of work.
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    deadline: Instant,
}

impl Budget {
    /// A budget that runs out `limit` from now.
    pub fn new(limit: Duration) -> Self {
        Self {
            deadline: Instant::now() + limit,
        }
    }

    /// `Err(Timeout)` once the deadline has passed.
    pub fn check(&self) -> Result<(), StitchError> {
        if Instant::now() >= self.deadline {
            Err(StitchError::Timeout)
        } else {
            Ok(())
        }
    }
}

/// Receives `(stage, done, total)` as the job advances.
pub type Progress<'a> = &'a mut dyn FnMut(&str, u32, u32);
