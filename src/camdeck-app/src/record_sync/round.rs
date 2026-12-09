//! One sync round in two phases (ADR-0063, "Applying pulled changes").
//!
//! [`start`] stamps local edits, pulls and merges; the app then applies the returned changes on
//! its own thread and hands back the config it ended with to [`finish`], which settles, pushes
//! and saves. The state file is written only in [`finish`], after the changes are in the config:
//! if the app stops in between, the next round simply runs again. Saving earlier would let the
//! next round take the old local values as fresh edits and roll the other device back.

use camdeck_config::model::Config;
use camdeck_sync::Keyring;
use camdeck_sync::records::batch::{batches, mark_pushed, outgoing};
use camdeck_sync::records::merge::{Change, detect, merge, settle};
use camdeck_sync::records::open::{open_rows, wanted};
use camdeck_sync::records::pace::{needs_full, pull_floor};
use camdeck_sync::records::{HlcClock, HlcError, RecordError, SyncState};
use thiserror::Error;

use super::mapper::{ConfigCodec, KINDS, items};
use super::state_file::StateFile;
use crate::cloud::records::{RecordTransport, TransportError};

/// Why a round stopped.
#[derive(Debug, Error)]
pub enum RoundError {
    /// The service could not be used; see [`TransportError`].
    #[error(transparent)]
    Transport(#[from] TransportError),
    /// The saved clock is damaged or this PC's clock is far off.
    #[error(transparent)]
    Clock(#[from] HlcError),
    /// A record could not be sealed.
    #[error(transparent)]
    Record(#[from] RecordError),
    /// The state file could not be written.
    #[error("the sync state could not be saved")]
    Save(#[source] std::io::Error),
    /// `finish` was handed the state of another account (the user switched accounts mid-round).
    #[error("the account changed during the round")]
    AccountChanged,
}

/// What a round did, in counts only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Remote versions taken in.
    pub pulled: usize,
    /// Rows the server stored.
    pub pushed: usize,
    /// Local edits replaced by a newer edit from another device before they were pushed.
    pub conflicts: usize,
    /// Records this device cannot open (newer app, or a key it does not have).
    pub unreadable: usize,
    /// Items too large to sync.
    pub too_large: usize,
}

/// A round between its two phases. Holds counts and stamps, no payloads.
pub struct Pending {
    user_id: String,
    state: SyncState,
    clock: HlcClock,
    full: bool,
    outcome: Outcome,
}

/// The result of [`start`]: changes for the app to apply, then pass `pending` to [`finish`].
pub struct Started {
    /// Changes to apply to the local config, at most one per item.
    pub changes: Vec<Change>,
    /// The rest of the round.
    pub pending: Pending,
}

/// The signed-in account, or [`TransportError::SignIn`].
fn user_of(t: &dyn RecordTransport) -> Result<String, TransportError> {
    t.user_id().ok_or(TransportError::SignIn)
}

/// Phase one: stamp what changed in `cfg` since the last round, pull and merge. `first_round` is
/// true for the first round of this app run, which always pulls everything.
pub fn start(
    t: &dyn RecordTransport,
    keyring: &Keyring,
    file: &StateFile,
    cfg: &Config,
    now_ms: u64,
    first_round: bool,
) -> Result<Started, RoundError> {
    let user_id = user_of(t)?;
    let mut state = file
        .load(&user_id)
        .unwrap_or_else(|| SyncState::new(uuid::Uuid::new_v4().to_string()));
    let mut clock = state.clock()?;
    let local = items(cfg);
    detect(&mut state, &local, &mut clock, now_ms);
    let full = needs_full(&state, first_round, now_ms);
    // A listing carries no envelopes: list (everything, or only what is newer than the floor),
    // then fetch the rows this device does not have yet.
    let floor = pull_floor(&state).filter(|_| !full);
    let listing = t.list(floor.as_deref())?;
    let want = wanted(&state, &listing, KINDS);
    let rows = if want.is_empty() {
        Vec::new()
    } else {
        t.fetch(&want)?
    };
    let opened = open_rows(keyring, &user_id, &rows, KINDS);
    let plan = merge(&mut state, &local, opened, &ConfigCodec, &mut clock, now_ms);
    let outcome = Outcome {
        pulled: plan.applied,
        conflicts: plan.conflicts,
        unreadable: plan.unreadable,
        ..Outcome::default()
    };
    Ok(Started {
        changes: plan.changes,
        pending: Pending {
            user_id,
            state,
            clock,
            full,
            outcome,
        },
    })
}

/// Phase two: `cfg` is the config after the changes of [`start`] were applied. Settle, save,
/// push in batches and save again.
pub fn finish(
    t: &dyn RecordTransport,
    keyring: &Keyring,
    file: &StateFile,
    pending: Pending,
    cfg: &Config,
    now_ms: u64,
) -> Result<Outcome, RoundError> {
    let Pending {
        user_id,
        mut state,
        mut clock,
        full,
        mut outcome,
    } = pending;
    if user_of(t)? != user_id {
        return Err(RoundError::AccountChanged);
    }
    let local = items(cfg);
    settle(&mut state, &local, &mut clock, now_ms, || {
        uuid::Uuid::new_v4().to_string()
    });
    if full {
        state.last_full_ms = Some(now_ms);
    }
    state.save_clock(&clock);
    file.save(&user_id, &state).map_err(RoundError::Save)?;
    let out = outgoing(&state, &local, keyring, &user_id)?;
    outcome.too_large = out.too_large;
    for batch in batches(out.rows) {
        let stored = t.put(&batch);
        if stored.is_ok() {
            mark_pushed(&mut state, &batch);
        }
        file.save(&user_id, &state).map_err(RoundError::Save)?;
        outcome.pushed += stored?;
    }
    Ok(outcome)
}

#[cfg(test)]
#[path = "round_tests.rs"]
mod tests;
