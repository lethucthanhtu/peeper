//! Sealing and opening record payloads: envelope v1 with the v2 associated data (ADR-0063).

use crate::RecordKind;
use crate::keyring::Keyring;

use super::RecordError;
use super::hlc::Hlc;

/// Largest envelope the server stores for one record (256 KiB).
pub const MAX_ENVELOPE_BYTES: usize = 256 * 1024;

/// Plaintext every tombstone seals. A deleted row only counts when its envelope opens under its own
/// binding to exactly this, so a server cannot delete a record by flipping the flag.
pub const TOMBSTONE_MARKER: &[u8] = b"peeper-tombstone/v1";

/// Associated data v2: `"peeper-sync/v2" 0 kind 0 record_id 0 user_id 0 hlc`.
///
/// It binds the ciphertext to its record, its account and its clock stamp, so a server cannot
/// move it to another record or account, or re-stamp an old copy to win last-writer-wins.
pub fn record_aad_v2(kind: RecordKind, record_id: &str, user_id: &str, hlc: &Hlc) -> Vec<u8> {
    let hlc = hlc.to_string();
    let mut out = Vec::with_capacity(20 + record_id.len() + user_id.len() + hlc.len());
    out.extend_from_slice(b"peeper-sync/v2");
    for part in [kind.as_str(), record_id, user_id, hlc.as_str()] {
        out.push(0);
        out.extend_from_slice(part.as_bytes());
    }
    out
}

/// Who and what a sealed payload belongs to.
#[derive(Debug, Clone, Copy)]
pub struct Binding<'a> {
    /// Record kind.
    pub kind: RecordKind,
    /// Record id (uuid).
    pub record_id: &'a str,
    /// Account user id.
    pub user_id: &'a str,
    /// Clock stamp of this version.
    pub hlc: &'a Hlc,
}

impl Binding<'_> {
    fn aad(&self) -> Vec<u8> {
        record_aad_v2(self.kind, self.record_id, self.user_id, self.hlc)
    }
}

/// Seal `payload` under the keyring's current key. Refuses an envelope over
/// [`MAX_ENVELOPE_BYTES`].
pub fn seal_record(
    keyring: &Keyring,
    binding: Binding<'_>,
    payload: &[u8],
) -> Result<Vec<u8>, RecordError> {
    let envelope = keyring.seal(&binding.aad(), payload)?;
    if envelope.len() > MAX_ENVELOPE_BYTES {
        return Err(RecordError::TooLarge);
    }
    Ok(envelope)
}

/// Seal the tombstone of the record named by `binding`: the [`TOMBSTONE_MARKER`] under the same key
/// and associated data a live version would use.
pub fn seal_tombstone(keyring: &Keyring, binding: Binding<'_>) -> Result<Vec<u8>, RecordError> {
    seal_record(keyring, binding, TOMBSTONE_MARKER)
}

/// Open an envelope sealed by [`seal_record`] with the same binding.
pub fn open_record(
    keyring: &Keyring,
    binding: Binding<'_>,
    envelope: &[u8],
) -> Result<Vec<u8>, RecordError> {
    if envelope.len() > MAX_ENVELOPE_BYTES {
        return Err(RecordError::TooLarge);
    }
    Ok(keyring.open(&binding.aad(), envelope)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CryptoError;

    const W: &str = "00000000-0000-4000-8000-000000000001";
    const R: &str = "00000000-0000-4000-8000-0000000000aa";
    const U: &str = "00000000-0000-4000-8000-0000000000bb";

    fn hlc(ms: u64) -> Hlc {
        Hlc::parse(&format!("{ms:013}-000000-{W}")).expect("hlc")
    }

    fn bind(hlc: &Hlc) -> Binding<'_> {
        Binding {
            kind: RecordKind::Camera,
            record_id: R,
            user_id: U,
            hlc,
        }
    }

    #[test]
    fn aad_layout_is_fixed() {
        let h = hlc(1);
        let aad = record_aad_v2(RecordKind::Prefs, "r", "u", &h);
        let mut want = b"peeper-sync/v2\0prefs\0r\0u\0".to_vec();
        want.extend_from_slice(h.to_string().as_bytes());
        assert_eq!(aad, want);
    }

    #[test]
    fn seal_then_open_round_trips() {
        let keyring = Keyring::generate().expect("keyring");
        let h = hlc(5);
        let env = seal_record(&keyring, bind(&h), b"{\"schema\":1}").expect("seal");
        assert_eq!(
            open_record(&keyring, bind(&h), &env).expect("open"),
            b"{\"schema\":1}"
        );
    }

    #[test]
    fn a_tombstone_seals_the_marker_under_the_same_binding() {
        let keyring = Keyring::generate().expect("keyring");
        let h = hlc(5);
        let env = seal_tombstone(&keyring, bind(&h)).expect("seal");
        assert_eq!(
            open_record(&keyring, bind(&h), &env).expect("open"),
            TOMBSTONE_MARKER
        );
        let newer = hlc(6);
        assert!(open_record(&keyring, bind(&newer), &env).is_err());
    }

    #[test]
    fn a_restamped_moved_or_foreign_envelope_does_not_open() {
        let keyring = Keyring::generate().expect("keyring");
        let h = hlc(5);
        let env = seal_record(&keyring, bind(&h), b"x").expect("seal");
        let newer = hlc(6);
        let wrong = [
            bind(&newer),
            Binding {
                record_id: "00000000-0000-4000-8000-0000000000cc",
                ..bind(&h)
            },
            Binding {
                user_id: "someone-else",
                ..bind(&h)
            },
            Binding {
                kind: RecordKind::Prefs,
                ..bind(&h)
            },
        ];
        for b in wrong {
            assert!(matches!(
                open_record(&keyring, b, &env),
                Err(RecordError::Crypto(CryptoError::WrongKey))
            ));
        }
    }

    #[test]
    fn oversized_payloads_are_refused_before_upload() {
        let keyring = Keyring::generate().expect("keyring");
        let h = hlc(5);
        let big = vec![b'a'; MAX_ENVELOPE_BYTES];
        assert!(matches!(
            seal_record(&keyring, bind(&h), &big),
            Err(RecordError::TooLarge)
        ));
        let fits = vec![b'a'; MAX_ENVELOPE_BYTES - 64];
        assert!(seal_record(&keyring, bind(&h), &fits).is_ok());
    }

    #[test]
    fn a_key_from_another_account_cannot_open() {
        let mine = Keyring::generate().expect("mine");
        let theirs = Keyring::generate().expect("theirs");
        let h = hlc(5);
        let env = seal_record(&mine, bind(&h), b"x").expect("seal");
        assert!(open_record(&theirs, bind(&h), &env).is_err());
    }
}
