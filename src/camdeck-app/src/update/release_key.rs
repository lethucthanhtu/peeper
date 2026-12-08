//! The minisign key update MSIs are signed with (ADR-0057).
//!
//! The release workflow signs every asset with the owner's minisign secret key and uploads
//! `<asset>.minisig` next to it. Before an update MSI is kept, [`verify_file`] checks it against
//! the public key pinned here. A missing, malformed or wrong signature means the MSI is refused:
//! the update fails closed.
//!
//! The trusted comment of the signature (signed together with the file) must name the file as
//! `file:<name>`, so an older signed MSI cannot be served under a newer name.
//!
//! Rotation: a new key ships as a new [`RELEASE_PUBLIC_KEY`] in a release that is still signed
//! with the old key. Builds that trust only the old key accept that release, and from then on
//! trust only the new key.

use std::fs;
use std::io::Read;
use std::path::Path;

use minisign_verify::{PublicKey, Signature};

use super::UpdateError;

/// The owner's minisign public key: the base64 line (`RW...`) of `minisign.pub`.
///
/// Empty until the owner generates the release key pair. While it is empty no update can be
/// installed ([`UpdateError::NoReleaseKey`]): the updater never falls back to SHA-256 alone.
// TODO(owner-pubkey): put the owner's public key line here (one `RW...` base64 line).
pub const RELEASE_PUBLIC_KEY: &str = "";

/// The largest `.minisig` file accepted. A real one is about 300 bytes.
pub const MAX_SIG_BYTES: u64 = 4096;

/// The name of the signature asset of `file_name`.
pub fn signature_name(file_name: &str) -> String {
    format!("{file_name}.minisig")
}

/// The pinned public key, or [`UpdateError::NoReleaseKey`] while none is set.
pub fn pinned() -> Result<PublicKey, UpdateError> {
    parse_key(RELEASE_PUBLIC_KEY)
}

/// Parses a base64 public key line (`RW...`).
pub fn parse_key(base64: &str) -> Result<PublicKey, UpdateError> {
    let base64 = base64.trim();
    if base64.is_empty() {
        return Err(UpdateError::NoReleaseKey);
    }
    PublicKey::from_base64(base64).map_err(|_| UpdateError::NoReleaseKey)
}

/// Whether the trusted comment names `file_name` as one `file:<name>` word.
pub fn names_file(trusted_comment: &str, file_name: &str) -> bool {
    trusted_comment
        .split_whitespace()
        .any(|word| word.strip_prefix("file:") == Some(file_name))
}

/// The `.minisig` kept next to the staged MSI at `msi`, for the update helper to check again.
pub fn signature_path(msi: &Path) -> std::path::PathBuf {
    let mut name = msi.as_os_str().to_owned();
    name.push(".minisig");
    name.into()
}

/// Checks the file at `path` against the `.minisig` text `sig_text` and `key`. The signature
/// must be a prehashed (non-legacy) one, made by `key`, over these exact bytes, and its trusted
/// comment must name `file_name`. Any failure is [`UpdateError::BadSignature`], except a file that
/// cannot be read ([`UpdateError::Io`]).
pub fn verify_file(
    key: &PublicKey,
    path: &Path,
    sig_text: &str,
    file_name: &str,
) -> Result<(), UpdateError> {
    let sig = Signature::decode(sig_text).map_err(|_| UpdateError::BadSignature)?;
    let mut file = fs::File::open(path).map_err(|e| UpdateError::Io(e.to_string()))?;
    verify_reader(key, &mut file, &sig, file_name)
}

/// Decodes `.minisig` text; anything that is not one is [`UpdateError::BadSignature`].
pub fn decode(sig_text: &str) -> Result<Signature, UpdateError> {
    Signature::decode(sig_text).map_err(|_| UpdateError::BadSignature)
}

/// [`verify_file`] over the bytes `reader` yields. The reader is read to its end only when the
/// signature's trusted comment names `file_name` and the key matches.
pub fn verify_reader(
    key: &PublicKey,
    reader: &mut dyn Read,
    sig: &Signature,
    file_name: &str,
) -> Result<(), UpdateError> {
    if !names_file(sig.trusted_comment(), file_name) {
        return Err(UpdateError::BadSignature);
    }
    // Legacy (non-prehashed) signatures and other keys are refused here.
    let mut verifier = key
        .verify_stream(sig)
        .map_err(|_| UpdateError::BadSignature)?;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| UpdateError::Io(e.to_string()))?;
        if n == 0 {
            break;
        }
        verifier.update(&buf[..n]);
    }
    verifier.finalize().map_err(|_| UpdateError::BadSignature)
}

/// Throwaway keys and signatures for tests. Nothing here is a real key: every key pair is made
/// fresh, in memory, for one test run.
#[cfg(test)]
pub(crate) mod test_keys {
    use minisign::KeyPair;

    /// A fresh TEST-ONLY key pair, never written anywhere.
    pub struct TestKey(KeyPair);

    impl TestKey {
        pub fn new() -> TestKey {
            TestKey(KeyPair::generate_unencrypted_keypair().unwrap())
        }

        /// The public key as the base64 line `minisign.pub` holds.
        pub fn public_base64(&self) -> String {
            self.0.pk.to_base64()
        }

        pub fn public(&self) -> minisign_verify::PublicKey {
            super::parse_key(&self.public_base64()).unwrap()
        }

        /// A `.minisig` for `data` with `trusted_comment`, as the release workflow writes it.
        pub fn sign_with_comment(&self, data: &[u8], trusted_comment: &str) -> String {
            minisign::sign(
                Some(&self.0.pk),
                &self.0.sk,
                data,
                Some(trusted_comment),
                None,
            )
            .unwrap()
            .to_string()
        }

        /// A `.minisig` for `data` whose trusted comment names `file_name`.
        pub fn sign(&self, data: &[u8], file_name: &str) -> String {
            self.sign_with_comment(
                data,
                &format!("timestamp:1700000000 file:{file_name} Peeper 9.9.9"),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_keys::TestKey;
    use super::*;

    const NAME: &str = "Peeper-9.9.9-x64.msi";

    fn on_disk(data: &[u8]) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(NAME);
        fs::write(&path, data).unwrap();
        (dir, path)
    }

    #[test]
    fn a_good_signature_passes() {
        let key = TestKey::new();
        let (_d, path) = on_disk(b"installer bytes");
        let sig = key.sign(b"installer bytes", NAME);
        assert_eq!(verify_file(&key.public(), &path, &sig, NAME), Ok(()));
    }

    #[test]
    fn a_signature_by_another_key_is_refused() {
        let signer = TestKey::new();
        let pinned = TestKey::new();
        let (_d, path) = on_disk(b"installer bytes");
        let sig = signer.sign(b"installer bytes", NAME);
        assert_eq!(
            verify_file(&pinned.public(), &path, &sig, NAME),
            Err(UpdateError::BadSignature)
        );
    }

    #[test]
    fn a_tampered_file_is_refused() {
        let key = TestKey::new();
        let (_d, path) = on_disk(b"installer bytes, changed");
        let sig = key.sign(b"installer bytes", NAME);
        assert_eq!(
            verify_file(&key.public(), &path, &sig, NAME),
            Err(UpdateError::BadSignature)
        );
    }

    #[test]
    fn garbage_is_not_a_signature() {
        let key = TestKey::new();
        let (_d, path) = on_disk(b"installer bytes");
        for sig in ["", "not a signature", "untrusted comment: x\n!!!!\n"] {
            assert_eq!(
                verify_file(&key.public(), &path, sig, NAME),
                Err(UpdateError::BadSignature),
                "{sig:?}"
            );
        }
    }

    #[test]
    fn the_trusted_comment_must_name_the_file() {
        let key = TestKey::new();
        let (_d, path) = on_disk(b"installer bytes");
        let other = key.sign(b"installer bytes", "Peeper-1.0.0-x64.msi");
        assert_eq!(
            verify_file(&key.public(), &path, &other, NAME),
            Err(UpdateError::BadSignature)
        );
        let bare = key.sign_with_comment(b"installer bytes", "timestamp:1700000000");
        assert_eq!(
            verify_file(&key.public(), &path, &bare, NAME),
            Err(UpdateError::BadSignature)
        );
    }

    #[test]
    fn trusted_comment_parsing() {
        assert!(names_file("timestamp:1 file:a.msi Peeper 1.0.0", "a.msi"));
        assert!(names_file("file:a.msi", "a.msi"));
        assert!(!names_file("timestamp:1 file:a.msi.sha256", "a.msi"));
        assert!(!names_file("timestamp:1 a.msi", "a.msi"));
        assert!(!names_file("timestamp:1 xfile:a.msi", "a.msi"));
        assert!(!names_file("file: a.msi", "a.msi"));
        assert!(!names_file("", "a.msi"));
    }

    #[test]
    fn keys_parse_and_an_empty_key_is_no_key() {
        let key = TestKey::new();
        assert!(parse_key(&key.public_base64()).is_ok());
        assert!(parse_key(&format!(" {}\n", key.public_base64())).is_ok());
        assert_eq!(parse_key(""), Err(UpdateError::NoReleaseKey));
        assert_eq!(parse_key("RWnot-a-key"), Err(UpdateError::NoReleaseKey));
    }

    #[test]
    fn the_pinned_key_is_either_unset_or_valid() {
        // Until the owner's key is in place the updater refuses every MSI (fails closed).
        if RELEASE_PUBLIC_KEY.trim().is_empty() {
            assert_eq!(pinned(), Err(UpdateError::NoReleaseKey));
        } else {
            assert!(pinned().is_ok(), "RELEASE_PUBLIC_KEY is not a minisign key");
            assert!(RELEASE_PUBLIC_KEY.starts_with("RW"));
        }
    }

    #[test]
    fn a_missing_file_is_an_io_error() {
        let key = TestKey::new();
        let dir = tempfile::tempdir().unwrap();
        let sig = key.sign(b"x", NAME);
        assert!(matches!(
            verify_file(&key.public(), &dir.path().join(NAME), &sig, NAME),
            Err(UpdateError::Io(_))
        ));
    }
}
