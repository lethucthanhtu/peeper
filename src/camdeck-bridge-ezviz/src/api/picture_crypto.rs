//! Decryption of EZVIZ encrypted alarm pictures.
//!
//! Layout (pyEzvizApi `image_crypto`): an optional preamble, the 16-byte marker
//! `hikencodepicture`, 32 ASCII hex characters holding `md5hex(md5hex(code))`, then an
//! AES-128-CBC ciphertext (PKCS7, IV = `"01234567"` followed by 8 zero bytes, key = the
//! verification code zero-padded or truncated to 16 bytes). Only the first envelope of a
//! body is decrypted; the code never leaves this module and is never logged.

use aes::Aes128;
use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockDecrypt, KeyInit};
use md5::{Digest, Md5};

const MARKER: &[u8] = b"hikencodepicture";
const HASH_LEN: usize = 32;
const BLOCK: usize = 16;
const IV: [u8; BLOCK] = *b"01234567\0\0\0\0\0\0\0\0";

/// Why an envelope could not be opened.
#[derive(Debug, PartialEq, Eq)]
pub enum CryptoError {
    /// The body carries no `hikencodepicture` marker, so it is not this format.
    NotEncrypted,
    /// The code does not match the envelope hash, or the plaintext padding is invalid.
    WrongCode,
}

fn md5_hex_bytes(input: &[u8]) -> String {
    Md5::digest(input)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Opens an encrypted picture with the device verification code.
pub fn decrypt_picture(body: &[u8], code: &str) -> Result<Vec<u8>, CryptoError> {
    let start = find(body, MARKER).ok_or(CryptoError::NotEncrypted)? + MARKER.len();
    let rest = &body[start..];
    if rest.len() < HASH_LEN + BLOCK {
        return Err(CryptoError::WrongCode);
    }
    let (hash, cipher_all) = rest.split_at(HASH_LEN);
    let expect = md5_hex_bytes(md5_hex_bytes(code.as_bytes()).as_bytes());
    if !hash.eq_ignore_ascii_case(expect.as_bytes()) {
        return Err(CryptoError::WrongCode);
    }
    // A body made of several envelopes: take the first.
    let cipher_text = match find(cipher_all, MARKER) {
        Some(end) => &cipher_all[..end],
        None => cipher_all,
    };
    if cipher_text.is_empty() || cipher_text.len() % BLOCK != 0 {
        return Err(CryptoError::WrongCode);
    }

    let mut key = [0u8; BLOCK];
    let n = code.len().min(BLOCK);
    key[..n].copy_from_slice(&code.as_bytes()[..n]);
    let cipher = Aes128::new(GenericArray::from_slice(&key));

    let mut out = Vec::with_capacity(cipher_text.len());
    let mut prev = IV;
    // The length is a multiple of BLOCK (checked above), so there is no remainder.
    for chunk in cipher_text.as_chunks::<BLOCK>().0 {
        let mut block = GenericArray::clone_from_slice(chunk);
        cipher.decrypt_block(&mut block);
        out.extend(block.iter().zip(prev.iter()).map(|(p, c)| p ^ c));
        prev.copy_from_slice(chunk);
    }
    let pad = usize::from(*out.last().ok_or(CryptoError::WrongCode)?);
    if pad == 0
        || pad > BLOCK
        || pad > out.len()
        || out[out.len() - pad..]
            .iter()
            .any(|&b| usize::from(b) != pad)
    {
        return Err(CryptoError::WrongCode);
    }
    out.truncate(out.len() - pad);
    Ok(out)
}

/// Test helper: builds an envelope the way the cloud does (fake codes only).
#[cfg(test)]
pub(crate) fn encrypt_picture(plain: &[u8], code: &str) -> Vec<u8> {
    use aes::cipher::BlockEncrypt;
    let mut key = [0u8; BLOCK];
    let n = code.len().min(BLOCK);
    key[..n].copy_from_slice(&code.as_bytes()[..n]);
    let cipher = Aes128::new(GenericArray::from_slice(&key));
    let pad = BLOCK - plain.len() % BLOCK;
    let mut data = plain.to_vec();
    data.extend(std::iter::repeat_n(pad as u8, pad));
    let mut out = MARKER.to_vec();
    out.extend(md5_hex_bytes(md5_hex_bytes(code.as_bytes()).as_bytes()).as_bytes());
    let mut prev = IV;
    for chunk in data.as_chunks::<BLOCK>().0 {
        let mut block = GenericArray::clone_from_slice(chunk);
        for (b, p) in block.iter_mut().zip(prev.iter()) {
            *b ^= p;
        }
        cipher.encrypt_block(&mut block);
        out.extend_from_slice(&block);
        prev.copy_from_slice(&block);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_with_the_right_code() {
        let plain = b"\xFF\xD8\xFFhello picture bytes that span more than one block";
        let enc = encrypt_picture(plain, "ABCDEF");
        assert_eq!(decrypt_picture(&enc, "ABCDEF").unwrap(), plain);
    }

    #[test]
    fn a_preamble_before_the_marker_is_skipped() {
        let enc = [b"junk".as_slice(), &encrypt_picture(b"data", "ABCDEF")].concat();
        assert_eq!(decrypt_picture(&enc, "ABCDEF").unwrap(), b"data");
    }

    #[test]
    fn a_wrong_code_fails_on_the_hash() {
        let enc = encrypt_picture(b"data", "ABCDEF");
        assert_eq!(decrypt_picture(&enc, "ZZZZZZ"), Err(CryptoError::WrongCode));
    }

    #[test]
    fn a_body_without_the_marker_is_not_encrypted() {
        assert_eq!(
            decrypt_picture(b"{\"meta\":{}}", "ABCDEF"),
            Err(CryptoError::NotEncrypted)
        );
    }

    #[test]
    fn a_truncated_ciphertext_is_rejected() {
        let mut enc = encrypt_picture(b"data", "ABCDEF");
        enc.truncate(enc.len() - 3);
        assert_eq!(decrypt_picture(&enc, "ABCDEF"), Err(CryptoError::WrongCode));
    }

    #[test]
    fn a_second_envelope_is_ignored() {
        let enc = [
            encrypt_picture(b"first", "ABCDEF"),
            encrypt_picture(b"second", "ABCDEF"),
        ]
        .concat();
        assert_eq!(decrypt_picture(&enc, "ABCDEF").unwrap(), b"first");
    }
}
