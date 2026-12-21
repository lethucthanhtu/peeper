//! Keeping what the story engine learned across restarts (ADR-0078 section 6a).
//!
//! [`Saver`] copies the engine's aggregates (zones, transit histograms, sink counts) to
//! `<DataDir>/sitemap/learned.json` and back. Developer-preview builds only: without the preview
//! gate it never reads, writes or deletes anything. Turning `story_tracking` off, the "Forget
//! learned paths" action and removing a camera each wipe the data, in RAM and on disk. The file
//! holds counts only: no person, track or time of day.

mod saver;
mod store;

pub use saver::{Saver, SyncInput};
pub use store::{FsLearnedStore, LearnedError, LearnedStore};

#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod tests;
