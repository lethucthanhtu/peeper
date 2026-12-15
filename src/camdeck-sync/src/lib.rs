//! End-to-end encrypted account sync core: pure crypto and key management, no I/O.
//!
//! The crate is the seam between the apps and a sync backend (ADR-0051). It encrypts and
//! decrypts record payloads and manages who holds the account key. It never touches the network,
//! the disk or TLS.
//!
//! # Model
//!
//! - The **account keyring** ([`Keyring`]) holds versioned symmetric keys. Records are sealed
//!   under the current key; old keys stay readable (up to 16 old ones). Removing a device rotates
//!   the keyring.
//! - Each device has an **X25519 key pair** ([`DeviceSecret`]) kept in its secret store. The
//!   keyring is wrapped per device ([`seal_to`]), so the server stores ciphertext only. Every wrap
//!   is sender-authenticated (by a device key the recipient trusts, or by the recovery
//!   authentication key) and carries the account epoch, so the server cannot forge or replay one.
//! - A new device is approved from an old one by comparing a [`pairing_sas`] code that commits to
//!   both public keys and a fresh nonce from each side ([`pair_commit`]).
//! - A one-time [`RecoveryCode`] is one more recipient of the keyring. It is derived through
//!   Argon2id and never stored.
//! - [`keys::KeyService`] ties these together over the [`keys::KeyDirectory`] and
//!   [`keys::LocalKeyStore`] seams.
//!
//! # Record envelope v1
//!
//! ```text
//! offset  size  field
//! 0       3     magic  b"PSE"
//! 3       1     version (1)
//! 4       4     key id (u32 BE)
//! 8       24    random XChaCha20 nonce
//! 32      n+16  ciphertext || Poly1305 tag
//! ```
//!
//! The AEAD associated data is the 32 header bytes followed by the caller's `aad`, so changing the
//! key id or nonce, or moving the ciphertext to another record, fails authentication. Callers pass
//! [`record_aad`] as `aad`.

mod error;
mod util;

pub mod device;
pub mod keyring;
pub mod keys;
#[cfg(any(test, feature = "test-support"))]
pub mod memory;
pub mod records;
pub mod recovery;

pub use device::{
    DevicePublic, DeviceSecret, Opened, WrapAuth, WrapCheck, WrappedKeyring, open_from,
    pair_commit, pairing_sas, seal_to,
};
pub use error::CryptoError;
pub use keyring::{KeyId, Keyring};
pub use recovery::{KdfParams, RecoveryCode, RecoveryRecipient, recovery_secret, recovery_setup};

/// What kind of item a synced record holds.
///
/// [`RecordKind::Secret`] carries a LAN camera's password (ADR-0081) or a cloud bridge sign-in the
/// user typed (ADR-0083), and only while the user lets it. Verification codes, captcha answers and
/// vendor tokens are never synced (ADR-0051).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum RecordKind {
    /// A camera's connection and display settings.
    Camera,
    /// Per-camera preferences (preset names, schedules, quality).
    CameraPrefs,
    /// A bridge account's display data, not its credentials.
    BridgeAccount,
    /// Global preferences (language, theme, notification kinds).
    Prefs,
    /// Grid and page layout.
    Layout,
    /// Recording or alarm schedules.
    Schedule,
    /// A LAN camera's password, tied to the login it was typed for (ADR-0081), or a cloud bridge
    /// sign-in the user typed (ADR-0083). A build that does not know this kind skips its rows.
    Secret,
}

impl RecordKind {
    /// Stable wire name used in the associated data. Never rename a released value.
    pub fn as_str(self) -> &'static str {
        match self {
            RecordKind::Camera => "camera",
            RecordKind::CameraPrefs => "camera_prefs",
            RecordKind::BridgeAccount => "bridge_account",
            RecordKind::Prefs => "prefs",
            RecordKind::Layout => "layout",
            RecordKind::Schedule => "schedule",
            RecordKind::Secret => "secret",
        }
    }

    /// The kind with wire name `text`, if any.
    pub fn parse(text: &str) -> Option<RecordKind> {
        RecordKind::ALL.into_iter().find(|k| k.as_str() == text)
    }

    /// Every kind.
    pub const ALL: [RecordKind; 7] = [
        RecordKind::Camera,
        RecordKind::CameraPrefs,
        RecordKind::BridgeAccount,
        RecordKind::Prefs,
        RecordKind::Layout,
        RecordKind::Schedule,
        RecordKind::Secret,
    ];
}

/// Associated data that binds a ciphertext to its record: `"peeper-sync/v1" 0x00 kind 0x00 id`.
/// The NUL separators keep `("a", "bc")` and `("ab", "c")` apart.
pub fn record_aad(kind: RecordKind, record_id: &str) -> Vec<u8> {
    let kind = kind.as_str();
    let mut out = Vec::with_capacity(16 + kind.len() + record_id.len());
    out.extend_from_slice(b"peeper-sync/v1");
    out.push(0);
    out.extend_from_slice(kind.as_bytes());
    out.push(0);
    out.extend_from_slice(record_id.as_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_aad_layout_is_fixed() {
        assert_eq!(
            record_aad(RecordKind::Camera, "c1"),
            b"peeper-sync/v1\0camera\0c1"
        );
    }

    #[test]
    fn record_aad_differs_by_kind_and_id() {
        let a = record_aad(RecordKind::Camera, "x");
        assert_ne!(a, record_aad(RecordKind::Prefs, "x"));
        assert_ne!(a, record_aad(RecordKind::Camera, "y"));
    }

    #[test]
    fn aad_binds_a_sealed_record_to_its_identity() {
        let ring = Keyring::generate().unwrap();
        let sealed = ring
            .seal(&record_aad(RecordKind::Camera, "c1"), b"{}")
            .unwrap();
        assert_eq!(
            ring.open(&record_aad(RecordKind::Camera, "c1"), &sealed)
                .unwrap(),
            b"{}"
        );
        assert_eq!(
            ring.open(&record_aad(RecordKind::Camera, "c2"), &sealed)
                .err(),
            Some(CryptoError::WrongKey)
        );
        assert_eq!(
            ring.open(&record_aad(RecordKind::Layout, "c1"), &sealed)
                .err(),
            Some(CryptoError::WrongKey)
        );
    }

    #[test]
    fn every_record_kind_has_a_distinct_wire_name() {
        let kinds = RecordKind::ALL;
        for kind in kinds {
            assert_eq!(RecordKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(RecordKind::parse("bridge_secret"), None);
        let mut names: Vec<&str> = kinds.iter().map(|k| k.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), kinds.len());
    }
}
