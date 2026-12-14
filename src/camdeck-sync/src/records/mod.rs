//! Record sync engine (ADR-0063): clock stamps, envelopes, merge, queue and batching.
//!
//! Everything here is pure. The app gives it local items and pulled rows and gets back local
//! changes to apply and rows to push; the network and the disk stay with the caller.
//!
//! A round, for one account:
//!
//! 1. [`merge::detect`] stamps local edits and deletes since the last round.
//! 2. The caller pulls rows ([`pace::pull_floor`], [`open::wanted`]) and opens them
//!    ([`open::open_rows`]).
//! 3. [`merge::merge`] decides, per record, last-writer-wins and returns a [`merge::Plan`].
//! 4. The caller applies the plan's changes to its config.
//! 5. [`merge::settle`] takes in the applied result and adopts new local items.
//! 6. [`batch::outgoing`] seals the queue, [`batch::batches`] splits it for upload, and
//!    [`batch::mark_pushed`] clears what the server took.

pub mod batch;
pub mod envelope;
pub mod hlc;
pub mod merge;
pub mod open;
pub mod pace;
mod redact;
pub mod state;

#[cfg(test)]
mod sim_tests;

use thiserror::Error;

use crate::CryptoError;

pub use hlc::{Hlc, HlcClock, HlcError};
pub use state::{Entry, SyncState};

/// Why a record could not be sealed or opened.
#[derive(Debug, Error)]
pub enum RecordError {
    /// A clock stamp is malformed or too far ahead.
    #[error(transparent)]
    Hlc(#[from] HlcError),
    /// The envelope is over [`envelope::MAX_ENVELOPE_BYTES`].
    #[error("record too large")]
    TooLarge,
    /// Sealing or opening failed.
    #[error(transparent)]
    Crypto(#[from] CryptoError),
}

/// One row as the server stores it. Pulled rows and rows to push share this shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Random record id (lowercase uuid).
    pub record_id: String,
    /// Wire kind name.
    pub kind: String,
    /// Clock stamp text.
    pub hlc: String,
    /// The row is a tombstone.
    pub deleted: bool,
    /// Sealed payload, or the sealed tombstone marker on a deleted row. `None` only in listings
    /// that carry no envelope, or on a deleted row from an older client (unreadable here).
    pub envelope: Option<Vec<u8>>,
}
