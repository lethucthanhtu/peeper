//! One sync round in two phases (ADR-0063, "Applying pulled changes").
//!
//! [`start`] stamps local edits, pulls and merges; the app then applies the returned changes on
//! its own thread and hands back the config it ended with to [`finish`], which settles, pushes
//! and saves. The merged state is saved only in [`finish`], after the changes are in the config.
//! Saving it earlier would let the next round take the old local values as fresh edits and roll
//! the other device back. [`start`] saves just the old state and a marker (see
//! [`applying`](super::applying)), so that if the app stops after applying but before [`finish`],
//! the next round knows the applied data is the remote's and not a local edit.
//!
//! The user can edit while the pull runs. [`Started::base`] lets the app skip the changes for
//! such items, and [`finish`] rewinds their state (see [`guard`](super::guard)) so the edit is
//! stamped newer than the pulled version and pushed.

use camdeck_sync::Keyring;
use camdeck_sync::records::batch::{batches, mark_pushed, outgoing};
use camdeck_sync::records::merge::{Change, LocalItem, merge, settle};
use camdeck_sync::records::open::{open_rows, wanted};
use camdeck_sync::records::pace::{needs_full, pull_floor};
use camdeck_sync::records::{HlcClock, HlcError, RecordError, SyncState};
use thiserror::Error;

use super::applying::{ApplyMarker, Expect, expected};
use super::guard::{Base, rewind};
use super::secret::RoundCodec;
use super::secret_round::{Local, detect_keeping, marker_expects, split};
use super::state_file::{Loaded, StateFile};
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

/// A round between its two phases. Holds counts and stamps, and no payload but the pulled
/// passwords until [`Pending::take_secrets`].
pub struct Pending {
    user_id: String,
    state: SyncState,
    /// The state as saved before the merge.
    committed: SyncState,
    clock: HlcClock,
    full: bool,
    outcome: SyncReport,
    /// What each change should leave in the config, and how the items looked when the pull began
    /// (see [`guard`](super::guard)).
    expect: Vec<Expect>,
    base: Base,
    /// Pulled passwords, applied by the caller once the config changes are in.
    secrets: Vec<Change>,
}

impl Pending {
    /// The pulled passwords, to store before [`finish`], and the [`Base`] to store them with.
    pub fn take_secrets(&mut self) -> (Vec<Change>, &Base) {
        (std::mem::take(&mut self.secrets), &self.base)
    }

    /// Guards the `held` passwords that were not `stored`: one the user changed while the pull
    /// ran then goes out as an edit, not adopted as the pulled version.
    pub fn guard_secrets(&mut self, held: &[Change], stored: &[String]) {
        let kept = marker_expects(held).into_iter();
        self.expect
            .extend(kept.filter(|e| !stored.contains(&e.local_id)));
    }
}

/// The result of [`start`]: changes for the app to apply, then pass `pending` to [`finish`].
pub struct Started {
    /// Changes to apply to the local config, at most one per item.
    pub changes: Vec<Change>,
    /// How the items looked when the pull began. Apply `changes` through
    /// [`Base::keep_edits`] against the live config, so an edit made meanwhile is kept.
    pub base: Base,
    /// The rest of the round.
    pub pending: Pending,
}

/// The signed-in account, or [`TransportError::SignIn`].
fn user_of(t: &dyn RecordTransport) -> Result<String, TransportError> {
    t.user_id().ok_or(TransportError::SignIn)
}

/// The state to start a round from. A marker left by a round that stopped after applying (see
/// [`ApplyMarker`]) is resolved against `local` and dropped from the file first.
fn load(
    file: &StateFile,
    user_id: &str,
    local: &[LocalItem],
    mine: &dyn Fn() -> bool,
) -> Result<SyncState, RoundError> {
    let Some(Loaded { state, applying }) = file.load_round(user_id).map_err(RoundError::Load)?
    else {
        return Ok(SyncState::new(uuid::Uuid::new_v4().to_string()));
    };
    let Some(marker) = applying else {
        return Ok(state);
    };
    let resolved = marker.resolve(state, local);
    match file.save_if(user_id, &resolved, mine) {
        Ok(true) => Ok(resolved),
        Ok(false) => Err(RoundError::Cancelled),
        Err(e) => Err(RoundError::Save(e)),
    }
}

/// Phase one: stamp what changed in `src` (the config, and the passwords when they sync) since
/// the last round, pull and merge. `first_round` is true for the first round of this app run,
/// which always pulls everything.
///
/// When the merge plans changes, a marker is saved before they are returned, so a stop before
/// [`finish`] is not mistaken for a local edit next time. `live` is checked as in [`finish`].
pub fn start<'a>(
    t: &dyn RecordTransport,
    keyring: &Keyring,
    file: &StateFile,
    src: impl Into<Local<'a>>,
    now_ms: u64,
    first_round: bool,
    live: &dyn Fn() -> bool,
) -> Result<Started, RoundError> {
    let user_id = user_of(t)?;
    let mine = || live() && t.user_id().as_deref() == Some(user_id.as_str());
    let src = src.into();
    let (local, kinds) = (src.items(), src.kinds());
    let mut state = load(file, &user_id, &local, &mine)?;
    let committed = state.clone();
    let mut clock = state.clock()?;
    detect_keeping(&mut state, &local, &mut clock, now_ms);
    let full = needs_full(&state, first_round, now_ms);
    // A listing carries no envelopes: list (everything, or only what is newer than the floor),
    // then fetch the rows this device does not have yet.
    let floor = pull_floor(&state).filter(|_| !full);
    let listing = t.list(floor.as_deref())?;
    let want = wanted(&state, &listing, &kinds);
    let rows = if want.is_empty() {
        Vec::new()
    } else {
        t.fetch(&want)?
    };
    let opened = open_rows(keyring, &user_id, &rows, &kinds);
    let codec = RoundCodec { cfg: src.cfg };
    let plan = merge(&mut state, &local, opened, &codec, &mut clock, now_ms);
    let outcome = SyncReport {
        pulled: plan.applied,
        conflicts: plan.conflicts,
        unreadable: plan.unreadable,
        ..SyncReport::default()
    };
    let (changes, secrets) = split(plan.changes);
    let expect = expected(src.cfg, &changes);
    if !changes.is_empty() || !secrets.is_empty() {
        let marked = [expect.clone(), marker_expects(&secrets)].concat();
        let marker = ApplyMarker::new(&state, &marked);
        match file.save_applying_if(&user_id, &committed, &marker, mine) {
            Ok(true) => {}
            Ok(false) => return Err(RoundError::Cancelled),
            Err(e) => return Err(RoundError::Save(e)),
        }
    }
    let base = Base::of(&local);
    Ok(Started {
        changes,
        base: base.clone(),
        pending: Pending {
            user_id,
            state,
            committed,
            clock,
            full,
            outcome,
            expect,
            base,
            secrets,
        },
    })
}

/// Phase two: `src` is the config, and the passwords, after the changes of [`start`] were
/// applied. Settle, save, push in batches and save again.
///
/// `live` says whether the round is still wanted (no cancel or forget since it began). It and the
/// signed-in account are checked before every save and every push, so a round cut by a sign-out
/// neither brings the state file back nor sends the old account's rows to the next session.
pub fn finish<'a>(
    t: &dyn RecordTransport,
    keyring: &Keyring,
    file: &StateFile,
    pending: Pending,
    src: impl Into<Local<'a>>,
    now_ms: u64,
    live: &dyn Fn() -> bool,
) -> Result<SyncReport, RoundError> {
    let Pending {
        user_id,
        mut state,
        committed,
        mut clock,
        full,
        mut outcome,
        expect,
        base,
        secrets: _,
    } = pending;
    let mine = || live() && t.user_id().as_deref() == Some(user_id.as_str());
    let check = || mine().then_some(()).ok_or(RoundError::Cancelled);
    let save = |state: &SyncState| match file.save_if(&user_id, state, mine) {
        Ok(true) => Ok(()),
        Ok(false) => Err(RoundError::Cancelled),
        Err(e) => Err(RoundError::Save(e)),
    };
    check()?;
    let local = src.into().items();
    // An item the user changed while the pull ran was left alone by the app; it must go out as
    // an edit, not be adopted as the version the pull brought.
    if rewind(&mut state, &committed, &local, &expect, &base) > 0 {
        detect_keeping(&mut state, &local, &mut clock, now_ms);
    }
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
