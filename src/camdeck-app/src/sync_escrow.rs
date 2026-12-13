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

use std::sync::Arc;

use camdeck_sync::RecoveryCode;
use camdeck_sync::keys::DirError;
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
}

/// Escrow access for one account. Holds no key material of its own.
pub struct Escrow {
    dir: Arc<dyn EscrowDirectory>,
}

impl Escrow {
    pub fn new(dir: Arc<dyn EscrowDirectory>) -> Self {
        Self { dir }
    }

    /// Easy when a row exists, Strict otherwise.
    pub fn mode(&self) -> Result<EscrowMode, DirError> {
        match self.dir.read_escrow()? {
            Some(_) => Ok(EscrowMode::Easy),
            None => Ok(EscrowMode::Strict),
        }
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
}

impl EscrowDirectory for crate::cloud::directory::SupabaseDirectory {
    fn put_escrow(&self, data: &[u8], generation: u64) -> Result<(), DirError> {
        crate::cloud::directory::SupabaseDirectory::put_escrow(self, data, generation)
    }

    fn read_escrow(&self) -> Result<Option<(Vec<u8>, u64)>, DirError> {
        crate::cloud::directory::SupabaseDirectory::read_escrow(self)
    }

    fn delete_escrow(&self) -> Result<(), DirError> {
        crate::cloud::directory::SupabaseDirectory::delete_escrow(self)
    }
}
