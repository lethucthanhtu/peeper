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
use crate::sync_flow::SyncReport;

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
    /// The state file could not be read, or was damaged (and set aside).
    #[error("the sync state could not be read")]
    Load(#[source] std::io::Error),
    /// The state file could not be written.
    #[error("the sync state could not be saved")]
    Save(#[source] std::io::Error),
    /// A cancel or forget, or a switch of account, cut the round after it began.
    #[error("the round was cancelled")]
    Cancelled,
}

/// A round between its two phases. Holds counts and stamps, no payloads.
pub struct Pending {
    user_id: String,
    state: SyncState,
    clock: HlcClock,
    full: bool,
    outcome: SyncReport,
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
        .map_err(RoundError::Load)?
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
    let outcome = SyncReport {
        pulled: plan.applied,
        conflicts: plan.conflicts,
        unreadable: plan.unreadable,
        ..SyncReport::default()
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
///
/// `live` says whether the round is still wanted (no cancel or forget since it began). It and the
/// signed-in account are checked before every save and every push, so a round cut by a sign-out
/// neither brings the state file back nor sends the old account's rows to the next session.
pub fn finish(
    t: &dyn RecordTransport,
    keyring: &Keyring,
    file: &StateFile,
    pending: Pending,
    cfg: &Config,
    now_ms: u64,
    live: &dyn Fn() -> bool,
) -> Result<SyncReport, RoundError> {
    let Pending {
        user_id,
        mut state,
        mut clock,
        full,
        mut outcome,
    } = pending;
    let mine = || live() && t.user_id().as_deref() == Some(user_id.as_str());
    let check = || mine().then_some(()).ok_or(RoundError::Cancelled);
    let save = |state: &SyncState| match file.save_if(&user_id, state, mine) {
        Ok(true) => Ok(()),
        Ok(false) => Err(RoundError::Cancelled),
        Err(e) => Err(RoundError::Save(e)),
    };
    check()?;
    let local = items(cfg);
    settle(&mut state, &local, &mut clock, now_ms, || {
        uuid::Uuid::new_v4().to_string()
    });
    if full {
        state.last_full_ms = Some(now_ms);
    }
    state.save_clock(&clock);
    save(&state)?;
    let out = outgoing(&state, &local, keyring, &user_id)?;
    outcome.too_large = out.too_large;
    for batch in batches(out.rows) {
        check()?;
        let stored = t.put(&batch);
        if stored.is_ok() {
            mark_pushed(&mut state, &batch);
        }
        save(&state)?;
        outcome.pushed += stored?;
    }
    Ok(outcome)
}

#[cfg(test)]
#[path = "round_tests.rs"]
mod tests;
