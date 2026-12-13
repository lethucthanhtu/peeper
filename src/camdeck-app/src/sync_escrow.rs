//! Escrow for one-step sign-in on a new device (Easy mode).
//!
//! An Easy account keeps its current recovery code in one escrow row on the server. A new device
//! that signs in with Google reads the row and unlocks itself, with no other device online. A
//! Strict account has no row, and its new devices pair as before.
//!
//! A row is tied to the recovery generation it was written for (the `RecoveryRecipient` id). A row
//! whose generation is not the account's current one is stale and must not be used.
//!
//! Threat model: the server can read an escrowed code, so it can also unlock the account key. Easy
//! mode trades that for one-step sign-in. Strict mode keeps the code off the server.
//!
//! The row is data the server controls, so it is never trusted as a switch. An account is Easy
//! only while its row holds a code that derives the live recovery recipient (see
//! [`Escrow::check`]); a planted or stale row leaves the account Strict, and nothing is uploaded
//! because of it.

use std::sync::Arc;

use camdeck_sync::keys::{DirError, KeyDirectory, KeyService};
use camdeck_sync::{RecoveryCode, RecoveryRecipient, recovery_secret};
use zeroize::Zeroizing;

/// Whether the account keeps an escrow row. Derived from the row, never stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscrowMode {
    Easy,
    Strict,
}

/// The escrow row operations. Implemented by the Supabase directory and by test doubles.
pub trait EscrowDirectory: Send + Sync {
    /// Store `data` for `generation`, replacing any earlier row.
    fn put_escrow(&self, data: &[u8], generation: u64) -> Result<(), DirError>;
    /// The stored row and its generation, or `None` when there is no row.
    fn read_escrow(&self) -> Result<Option<(Vec<u8>, u64)>, DirError>;
    /// Remove the row. A missing row is not an error.
    fn delete_escrow(&self) -> Result<(), DirError>;
    /// End every other session of the account and keep this one. Only a confirmed success may
    /// return `Ok`: a removed device holds a session that stays valid for a while otherwise.
    fn sign_out_other_sessions(&self) -> Result<(), DirError>;
}

/// What a check of the escrow row found.
#[derive(Debug, PartialEq)]
pub enum RowCheck {
    /// There is no row.
    NoRow,
    /// The row holds the code of the live recovery recipient (the payload).
    Valid(RecoveryRecipient),
    /// There is a row, but it is garbage, stale or holds the wrong code.
    Bad,
}

/// What stands between the account and the escrow upload that follows a rotation.
#[derive(Debug, PartialEq, Eq)]
pub enum Prep {
    /// A trusted row exists: replace it after the rotation, with this generation.
    Replace(u64),
    /// There is no row yet (a switch to Easy): create it after the rotation, with this
    /// generation.
    Create(u64),
    /// No row, so nothing to do: the account is Strict.
    Skip,
    /// A row that cannot be trusted: delete it after the rotation, upload nothing.
    Clear,
    /// Easy account, but the other sessions could not be ended: delete the row after the
    /// rotation and upload nothing, so the account ends up Strict.
    RevokeFailed,
    /// The account's state could not be read, so nothing is uploaded and nothing deleted.
    Unverified,
}

/// How a rotation left the escrow, for the caller to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscrowStatus {
    /// The server holds the new code as the escrow.
    Stored,
    /// The account was meant to be Easy, but the new code is not escrowed (upload, session
    /// revoke or read failed). Show the code and offer to try again.
    NotStored,
    /// The account is Strict; no escrow was wanted.
    NotUsed,
}

/// The rotation about to happen, which decides what must come before the upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rotation {
    /// A new recovery code on request. Keeps the mode.
    Regenerate,
    /// A device is removed. Keeps the mode; an Easy account also ends the other sessions first.
    Remove,
    /// Switch to Easy. Ends the other sessions first, whatever the mode was.
    ToEasy,
}

/// Escrow access for one account. Holds no key material of its own.
pub struct Escrow {
    dir: Arc<dyn EscrowDirectory>,
}

impl Escrow {
    pub fn new(dir: Arc<dyn EscrowDirectory>) -> Self {
        Self { dir }
    }

    /// What the escrow row says about the live recovery recipient. Reads the row and the
    /// recovery row, then runs one Argon2id: a row that does not parse, belongs to another
    /// generation or does not derive the recipient is [`RowCheck::Bad`].
    pub fn check(&self, dir: &dyn KeyDirectory) -> Result<RowCheck, DirError> {
        let Some((data, generation)) = self.dir.read_escrow()? else {
            return Ok(RowCheck::NoRow);
        };
        let data = Zeroizing::new(data);
        let Some(code) = std::str::from_utf8(&data)
            .ok()
            .and_then(|text| RecoveryCode::parse(text).ok())
        else {
            return Ok(RowCheck::Bad);
        };
        let Some((live, _)) = dir.recovery()? else {
            return Ok(RowCheck::Bad);
        };
        if generation != u64::from(live.id) || recovery_secret(&code, &live).is_err() {
            return Ok(RowCheck::Bad);
        }
        Ok(RowCheck::Valid(live))
    }

    /// Easy only for a row that passes [`check`](Self::check), Strict for no row or a bad one.
    ///
    /// Costs one `escrow_read` and one `recovery` read from their 20-per-hour budgets, plus an
    /// Argon2id run. Call it once and keep the answer; do not poll it.
    pub fn mode(&self, dir: &dyn KeyDirectory) -> Result<EscrowMode, DirError> {
        Ok(match self.check(dir)? {
            RowCheck::Valid(_) => EscrowMode::Easy,
            RowCheck::NoRow | RowCheck::Bad => EscrowMode::Strict,
        })
    }

    /// Store `code` as the escrow for `generation`.
    pub fn upload(&self, code: &RecoveryCode, generation: u64) -> Result<(), DirError> {
        let data = Zeroizing::new(code.display().as_bytes().to_vec());
        let result = self.dir.put_escrow(&data, generation);
        match &result {
            Ok(()) => tracing::info!("sync escrow stored"),
            Err(e) => tracing::warn!("sync escrow store failed: {e:?}"),
        }
        result
    }

    /// The escrowed code and its generation. A row that is not a recovery code is logged and
    /// treated as no row, so the caller falls back to pairing.
    pub fn fetch(&self) -> Result<Option<(RecoveryCode, u64)>, DirError> {
        let Some((data, generation)) = self.dir.read_escrow()? else {
            tracing::info!("sync escrow read: no row");
            return Ok(None);
        };
        let data = Zeroizing::new(data);
        let parsed = std::str::from_utf8(&data)
            .ok()
            .and_then(|text| RecoveryCode::parse(text).ok());
        match parsed {
            Some(code) => {
                tracing::info!("sync escrow read");
                Ok(Some((code, generation)))
            }
            None => {
                tracing::warn!("sync escrow row is not a recovery code; ignored");
                Ok(None)
            }
        }
    }

    /// Remove the row. Strict mode calls this before it rotates the code.
    pub fn remove(&self) -> Result<(), DirError> {
        let result = self.dir.delete_escrow();
        match &result {
            Ok(()) => tracing::info!("sync escrow removed"),
            Err(e) => tracing::warn!("sync escrow remove failed: {e:?}"),
        }
        result
    }

    /// Try to unlock a Locked device with the escrowed code. `true` means the device now holds
    /// the keys; `false` means nothing changed and the caller falls back to pairing.
    ///
    /// One attempt, no retry: it makes one escrow read, one read of the recovery row and (only
    /// when the row is current) one `recover`. Any failure, a missing, stale or unreadable row or
    /// a code that does not open the wrap, is logged without the code and answered with `false`.
    pub fn unlock(&self, svc: &KeyService<'_>, dir: &dyn KeyDirectory) -> bool {
        let (code, generation) = match self.fetch() {
            Ok(Some(row)) => row,
            Ok(None) => return false,
            Err(e) => {
                tracing::warn!("sync escrow unlock skipped, read failed: {e:?}");
                return false;
            }
        };
        match current_generation(dir) {
            Some(live) if live == generation => {}
            Some(live) => {
                tracing::warn!("sync escrow is stale (generation {generation}, live {live})");
                return false;
            }
            None => {
                tracing::warn!("sync escrow unlock skipped, recovery row unreadable");
                return false;
            }
        }
        match svc.recover(&code) {
            Ok(()) => {
                tracing::info!("sync recover from escrow ok");
                true
            }
            Err(e) => {
                tracing::warn!("sync recover from escrow failed: {e:?}");
                false
            }
        }
    }

    /// Store `code`, which the directory now holds as its recovery code, as the escrow. One
    /// attempt: on failure the row stays as it was (or missing) and a new device pairs instead.
    /// `true` when the row was stored.
    pub fn publish(&self, dir: &dyn KeyDirectory, code: &RecoveryCode) -> bool {
        match current_generation(dir) {
            Some(generation) => self.upload(code, generation).is_ok(),
            None => {
                tracing::warn!("sync escrow not stored, recovery row unreadable");
                false
            }
        }
    }

    /// Decide, before the recovery code is rotated, whether the new code may be escrowed
    /// afterwards. Never uploads. For an Easy account that ends the other sessions first
    /// (`Remove`, `ToEasy`), so a device that was just removed cannot read the new code with
    /// its still-valid session.
    pub fn prepare_rotation(&self, dir: &dyn KeyDirectory, rotation: Rotation) -> Prep {
        let live = match dir.recovery() {
            Ok(live) => live.map(|(recipient, _)| recipient),
            Err(e) => {
                tracing::warn!("sync escrow rotation unverified, recovery row unreadable: {e:?}");
                return Prep::Unverified;
            }
        };
        // `new_recovery` numbers the next code `id + 1`, or 1 when there is none.
        let next = live.as_ref().map_or(1, |r| u64::from(r.id.wrapping_add(1)));
        if rotation == Rotation::ToEasy {
            return if self.end_other_sessions() {
                Prep::Create(next)
            } else {
                Prep::RevokeFailed
            };
        }
        match self.check(dir) {
            Ok(RowCheck::NoRow) => Prep::Skip,
            Ok(RowCheck::Bad) => {
                tracing::warn!("sync escrow row is not the live code; it will be removed");
                Prep::Clear
            }
            Ok(RowCheck::Valid(_)) if rotation == Rotation::Remove => {
                if self.end_other_sessions() {
                    Prep::Replace(next)
                } else {
                    Prep::RevokeFailed
                }
            }
            Ok(RowCheck::Valid(_)) => Prep::Replace(next),
            Err(e) => {
                tracing::warn!("sync escrow rotation unverified, row unreadable: {e:?}");
                Prep::Unverified
            }
        }
    }

    /// After the rotation succeeded: act on `prep` with the new `code`. Returns how the escrow
    /// ended up. An upload is skipped when the row vanished since the check, because another
    /// device switched the account to Strict in the meantime.
    pub fn finish_rotation(&self, prep: Prep, code: &RecoveryCode) -> EscrowStatus {
        match prep {
            Prep::Create(generation) => self.store(code, generation),
            Prep::Replace(generation) => match self.dir.read_escrow() {
                Ok(Some(_)) => self.store(code, generation),
                Ok(None) => {
                    tracing::info!("sync escrow row gone since the check; not stored");
                    EscrowStatus::NotUsed
                }
                Err(e) => {
                    tracing::warn!("sync escrow not stored, row unreadable: {e:?}");
                    EscrowStatus::NotStored
                }
            },
            Prep::Skip => EscrowStatus::NotUsed,
            Prep::Clear => {
                let _ = self.remove(); // best effort; `remove` logs the failure
                EscrowStatus::NotUsed
            }
            Prep::RevokeFailed => {
                let _ = self.remove(); // best effort; `remove` logs the failure
                EscrowStatus::NotStored
            }
            Prep::Unverified => EscrowStatus::NotStored,
        }
    }

    fn store(&self, code: &RecoveryCode, generation: u64) -> EscrowStatus {
        match self.upload(code, generation) {
            Ok(()) => EscrowStatus::Stored,
            Err(_) => EscrowStatus::NotStored,
        }
    }

    fn end_other_sessions(&self) -> bool {
        match self.dir.sign_out_other_sessions() {
            Ok(()) => {
                tracing::info!("sync other sessions ended");
                true
            }
            Err(e) => {
                tracing::warn!("sync other sessions not ended: {e:?}");
                false
            }
        }
    }
}

/// The id of the live recovery recipient, which is the generation an escrow row must carry.
fn current_generation(dir: &dyn KeyDirectory) -> Option<u64> {
    match dir.recovery() {
        Ok(Some((recipient, _))) => Some(u64::from(recipient.id)),
        Ok(None) => None,
        Err(e) => {
            tracing::warn!("sync recovery row read failed: {e:?}");
            None
        }
    }
}

#[cfg(test)]
mod tests;
