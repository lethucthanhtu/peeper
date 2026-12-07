//! Decryption of EZVIZ encrypted alarm pictures.
//!
//! Layout (pyEzvizApi `image_crypto`): an optional preamble, the 16-byte marker
//! `hikencodepicture`, 32 ASCII hex characters holding `md5hex(md5hex(code))`, then an
//! AES-128-CBC ciphertext (PKCS7, IV = `"01234567"` followed by 8 zero bytes, key = the
//! verification code zero-padded or truncated to 16 bytes). Only the first envelope of a
//! body is decrypted; the code never leaves this module and is never logged.
//!
//! Like pyEzvizApi, a body that starts with `mutichhikpic` is a length-framed multi-image
//! envelope (a 14-byte prefix, then records of 4 opaque bytes, a 4-byte big-endian
//! remaining length, a 4-byte big-endian ciphertext-block length and the block itself);
//! its first record is opened. Bytes after the last whole cipher block (a trailer or a
//! footer) are ignored.

use aes::Aes128;
use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockDecrypt, KeyInit};
use md5::{Digest, Md5};

const MARKER: &[u8] = b"hikencodepicture";
const MULTI_MAGIC: &[u8] = b"mutichhikpic";
const MULTI_PREFIX: usize = 14;
const MULTI_RECORD: usize = 12;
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
    /// The envelope is cut short or its framing does not add up; no code can open it.
    Malformed,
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

/// The first envelope of a body, marker included.
fn first_envelope(body: &[u8]) -> Result<&[u8], CryptoError> {
    if body.starts_with(MULTI_MAGIC) {
        let record = body
            .get(MULTI_PREFIX..MULTI_PREFIX + MULTI_RECORD)
            .ok_or(CryptoError::Malformed)?;
        let len = u32::from_be_bytes([record[8], record[9], record[10], record[11]]);
        let start = MULTI_PREFIX + MULTI_RECORD;
        let end = usize::try_from(len)
            .ok()
            .and_then(|l| start.checked_add(l))
            .ok_or(CryptoError::Malformed)?;
        let block = body.get(start..end).ok_or(CryptoError::Malformed)?;
        if !block.starts_with(MARKER) {
            return Err(CryptoError::Malformed);
        }
        return Ok(block);
    }
    let start = find(body, MARKER).ok_or(CryptoError::NotEncrypted)?;
    let rest = &body[start..];
    // A body made of several envelopes: take the first.
    let end = find(&rest[MARKER.len()..], MARKER).map_or(rest.len(), |e| e + MARKER.len());
    Ok(&rest[..end])
}

/// Opens an encrypted picture with the device verification code.
pub fn decrypt_picture(body: &[u8], code: &str) -> Result<Vec<u8>, CryptoError> {
    let envelope = first_envelope(body)?;
    let rest = &envelope[MARKER.len()..];
    if rest.len() < HASH_LEN + BLOCK {
        return Err(CryptoError::Malformed);
    }
    let (hash, cipher_all) = rest.split_at(HASH_LEN);
    let expect = md5_hex_bytes(md5_hex_bytes(code.as_bytes()).as_bytes());
    if !hash.eq_ignore_ascii_case(expect.as_bytes()) {
        return Err(CryptoError::WrongCode);
    }
    // Bytes after the last whole block are a trailer, not cipher text.
    let cipher_text = &cipher_all[..cipher_all.len() - cipher_all.len() % BLOCK];
    if cipher_text.is_empty() {
        return Err(CryptoError::Malformed);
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

/// Fuzz entry point: opens `data` as sent, and again behind a valid envelope header (right
/// hash for a fixed fake code) so the cipher and padding code is reached too.
pub(crate) fn exercise(data: &[u8]) {
    const CODE: &str = "ABCDEF";
    let _ = decrypt_picture(data, CODE);
    let mut wrapped = MARKER.to_vec();
    wrapped.extend(md5_hex_bytes(md5_hex_bytes(CODE.as_bytes()).as_bytes()).as_bytes());
    wrapped.extend_from_slice(data);
    let _ = decrypt_picture(&wrapped, CODE);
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
        assert_eq!(decrypt_picture(&enc, "ABCDEF"), Err(CryptoError::Malformed));
        let short = &encrypt_picture(b"data", "ABCDEF")[..30];
        assert_eq!(
            decrypt_picture(short, "ABCDEF"),
            Err(CryptoError::Malformed)
        );
    }

    #[test]
    fn bytes_after_the_last_block_are_a_trailer() {
        let plain = b"\xFF\xD8\xFFpicture with a trailer after the cipher text";
        for trailer in [&b"$"[..], b"\r\n", b"0123456789abcde"] {
            let enc = [encrypt_picture(plain, "ABCDEF"), trailer.to_vec()].concat();
            assert_eq!(decrypt_picture(&enc, "ABCDEF").unwrap(), plain);
        }
    }

    /// One `mutichhikpic` record around an envelope, with the two trailer bytes after it.
    fn framed(plain: &[u8], code: &str, extra: &[u8]) -> Vec<u8> {
        let block = encrypt_picture(plain, code);
        let mut out = MULTI_MAGIC.to_vec();
        out.extend_from_slice(&[0, 1]); // two opaque bytes: the prefix is 14 long
        out.extend_from_slice(&[9, 9, 9, 9]); // opaque record metadata
        let remaining = (4 + block.len() + extra.len()) as u32;
        out.extend_from_slice(&remaining.to_be_bytes());
        out.extend_from_slice(&(block.len() as u32).to_be_bytes());
        out.extend_from_slice(&block);
        out.extend_from_slice(extra);
        out
    }

    #[test]
    fn a_framed_multi_image_body_opens_its_first_record() {
        let plain = b"\xFF\xD8\xFFthe first of two pictures, longer than a block";
        let mut body = framed(plain, "ABCDEF", &[0xAA; 7]);
        body.extend(framed(b"second", "ABCDEF", &[]));
        assert_eq!(decrypt_picture(&body, "ABCDEF").unwrap(), plain);
        assert_eq!(
            decrypt_picture(&body, "ZZZZZZ"),
            Err(CryptoError::WrongCode)
        );
    }

    #[test]
    fn a_broken_frame_is_malformed_not_a_wrong_code() {
        let mut body = framed(b"data", "ABCDEF", &[]);
        body.truncate(body.len() - 5);
        assert_eq!(
            decrypt_picture(&body, "ABCDEF"),
            Err(CryptoError::Malformed)
        );
        assert_eq!(
            decrypt_picture(b"mutichhikpic", "ABCDEF"),
            Err(CryptoError::Malformed)
        );
        let mut bad_marker = framed(b"data", "ABCDEF", &[]);
        bad_marker[26] = b'X';
        assert_eq!(
            decrypt_picture(&bad_marker, "ABCDEF"),
            Err(CryptoError::Malformed)
        );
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
