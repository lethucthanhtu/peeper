//! The account's recovery mode as the flow keeps it: Easy or Strict (ADR-0077).
//!
//! Reading the mode costs server reads and a key derivation, so the flow reads it once per
//! sign-in or unlock, once more after a device removal or a regenerated code, and sets it from
//! the answer of [`KeyAction::SetMode`](super::KeyAction::SetMode) without asking again. The UI
//! only looks at the cached [`ModeState`]; it never reads per frame. A failed read shows as
//! [`ModeView::Unknown`] with a retry and never changes what the UI offers.
//!
//! This is display state. A local, security-relevant decision (the camera-password gate) must not
//! read it: see [`crate::sync_mode`].

use camdeck_config::model::{ModeChoice, RecoveryMode};

use crate::sync_escrow::{EscrowMode, EscrowStatus};

use super::{Account, KeyAction, KeyDone, KeyOutcome, KeyPhase, SyncError, SyncFlow};

/// What the flow knows about the mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeView {
    /// Not asked yet in this sign-in.
    Unread,
    /// The read is on its way.
    Reading,
    Known(EscrowMode),
    /// The read failed. The UI says so and offers a retry.
    Unknown,
}

/// The cached mode and what a switch is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModeState {
    pub view: ModeView,
    /// Whether the server holds the recovery code, as the last change left it.
    pub escrow: EscrowStatus,
    /// A switch to this mode is running.
    pub switching: Option<EscrowMode>,
    /// The last switch to Strict stopped half way: the server no longer holds the code, the new
    /// code was not made. Switching to Strict again finishes it.
    pub half_done: bool,
    /// Tags the read in flight. It changes on sign-out and whenever the answer is thrown away, so
    /// an answer from before (a read that outlived a sign-out, a quick sign-in as someone else)
    /// is recognised and dropped.
    pub epoch: u64,
}

impl Default for ModeState {
    fn default() -> Self {
        ModeState {
            view: ModeView::Unread,
            escrow: EscrowStatus::NotUsed,
            switching: None,
            half_done: false,
            epoch: 0,
        }
    }
}

/// An answer to the one mode read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModeRead {
    pub mode: EscrowMode,
    pub escrow: EscrowStatus,
}

impl ModeState {
    /// The mode is known without a read.
    pub fn known(mode: EscrowMode, escrow: EscrowStatus) -> ModeState {
        ModeState {
            view: ModeView::Known(mode),
            escrow,
            ..ModeState::default()
        }
    }

    /// The mode is known without a read, and the epoch carries on: a read still in flight stays
    /// a stranger to whatever comes next.
    pub fn set_known(&mut self, mode: EscrowMode, escrow: EscrowStatus) {
        *self = ModeState {
            epoch: self.epoch,
            ..ModeState::known(mode, escrow)
        };
    }

    /// Sign-out: back to nothing known, and every answer on its way is now stale.
    pub fn reset(&mut self) {
        *self = ModeState {
            epoch: self.epoch + 1,
            ..ModeState::default()
        };
    }

    /// Start the one read of this sign-in. True only the first time: the caller then sends it.
    pub fn begin_read(&mut self) -> bool {
        if self.view != ModeView::Unread {
            return false;
        }
        self.view = ModeView::Reading;
        true
    }

    /// The user asked to try a failed read again. True when the read should be sent.
    pub fn retry_read(&mut self) -> bool {
        if self.view != ModeView::Unknown {
            return false;
        }
        self.view = ModeView::Reading;
        true
    }

    /// The read tagged `epoch` came back. An answer nobody asked for, or from before the last
    /// sign-out or [`Self::invalidate`], is dropped.
    pub fn read_done(&mut self, epoch: u64, result: Result<ModeRead, SyncError>) {
        if self.view != ModeView::Reading || epoch != self.epoch {
            return;
        }
        match result {
            Ok(read) => {
                self.view = ModeView::Known(read.mode);
                self.escrow = read.escrow;
            }
            Err(_) => self.view = ModeView::Unknown,
        }
    }

    /// Forget the answer, so the next [`Self::begin_read`] asks again. A read still on its way
    /// is forgotten too: it began before the change that made this necessary, so its answer
    /// could be the old one.
    pub fn invalidate(&mut self) {
        self.view = ModeView::Unread;
        self.epoch += 1;
    }

    /// The mode to show, when known.
    pub fn mode(&self) -> Option<EscrowMode> {
        match self.view {
            ModeView::Known(m) => Some(m),
            _ => None,
        }
    }
}

/// Easy skips "I saved my recovery code" (ADR-0077): a new account whose recovery code the server
/// now holds has nothing for the user to save. A code that was not stored (or a Strict build)
/// still shows the code.
pub fn skip_saved_step(
    outcome: Result<KeyOutcome, SyncError>,
    escrow: EscrowStatus,
) -> Result<KeyOutcome, SyncError> {
    match outcome {
        Ok(KeyOutcome::NewRecovery(_)) if escrow == EscrowStatus::Stored => {
            Ok(KeyOutcome::Escrowed)
        }
        other => other,
    }
}

/// Removing a device rotates the key and makes a new recovery code. When the server holds that
/// code (Easy, stored) the user has nothing to save, so the code is not shown; an explicit "New
/// recovery code" still shows it, because the user asked for one.
pub fn skip_saved_step_done(
    action: &KeyAction,
    done: Result<KeyDone, SyncError>,
    escrow: EscrowStatus,
) -> Result<KeyDone, SyncError> {
    match done {
        Ok(KeyDone::NewRecovery(_))
            if matches!(action, KeyAction::Remove(_)) && escrow == EscrowStatus::Stored =>
        {
            Ok(KeyDone::Rotated)
        }
        other => other,
    }
}

impl SyncFlow {
    /// Send the one mode read when it is due: the keys are usable here and nothing is cached.
    pub fn mode_read_due(&mut self) -> Option<Account> {
        if self.needs_keys() || self.account.is_none() || !self.mode.begin_read() {
            return None;
        }
        self.account.clone()
    }

    /// "Try again" on a failed read. Returns the account to read for.
    pub fn retry_mode_read(&mut self) -> Option<Account> {
        if self.needs_keys() || !self.mode.retry_read() {
            return None;
        }
        self.account.clone()
    }

    /// The mode read tagged `epoch` came back.
    pub fn mode_read_done(&mut self, epoch: u64, result: Result<ModeRead, SyncError>) {
        if self.account.is_some() {
            self.mode.read_done(epoch, result);
        }
    }

    /// A key action is about to run: note a mode switch, so the UI can show it.
    pub fn note_key_action(&mut self, action: &KeyAction) {
        if let KeyAction::SetMode(mode) = action {
            self.mode.switching = Some(*mode);
            self.mode.half_done = false;
        }
    }

    /// Takes the results that belong to the mode out of a finished key action, and drops the
    /// cached mode when the action may have changed it. Returns the result for the caller to go
    /// on with, or `None` when it was dealt with here.
    pub(super) fn settle_mode(
        &mut self,
        result: Result<KeyDone, SyncError>,
    ) -> Option<Result<KeyDone, SyncError>> {
        let switching = self.mode.switching.take();
        match result {
            Ok(KeyDone::ModeSet {
                mode,
                code,
                escrowed,
            }) => {
                let escrow = match (mode, escrowed) {
                    (EscrowMode::Easy, true) => EscrowStatus::Stored,
                    (EscrowMode::Easy, false) => EscrowStatus::NotStored,
                    (EscrowMode::Strict, _) => EscrowStatus::NotUsed,
                };
                self.mode.set_known(mode, escrow);
                // The server holds an Easy code: nothing to save. Strict, or a code the server
                // does not hold yet: the user sees it once.
                if !(mode == EscrowMode::Easy && escrowed) {
                    self.keys = KeyPhase::ShowRecovery {
                        code,
                        replaced: true,
                    };
                }
                None
            }
            Ok(KeyDone::ModeHalfDone(_)) => {
                self.mode.half_done = true;
                None
            }
            Err(e) if switching.is_some() => {
                self.key_error = Some(e);
                None
            }
            Ok(KeyDone::Recovered | KeyDone::NewRecovery(_)) => {
                // A removed device or a regenerated code may leave the escrow different.
                self.mode.invalidate();
                Some(result)
            }
            Ok(KeyDone::Rotated) => {
                // Nothing to show, but the escrow is new: read it again.
                self.mode.invalidate();
                None
            }
            other => Some(other),
        }
    }
}

/// The mode a sign-in that creates the account starts in: the one the user picked on the form.
/// No recorded choice means Strict (privacy by default).
pub fn first_mode(choice: Option<&ModeChoice>) -> EscrowMode {
    match choice.map(|c| c.mode) {
        Some(RecoveryMode::Easy) => EscrowMode::Easy,
        Some(RecoveryMode::Strict) | None => EscrowMode::Strict,
    }
}

/// The form's choice as the config stores it, stamped with the time it was made.
pub fn mode_choice(mode: EscrowMode, at: time::OffsetDateTime) -> ModeChoice {
    let mode = match mode {
        EscrowMode::Easy => RecoveryMode::Easy,
        EscrowMode::Strict => RecoveryMode::Strict,
    };
    ModeChoice::new(mode, at)
}

#[cfg(test)]
mod tests;
