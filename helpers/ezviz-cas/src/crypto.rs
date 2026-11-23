//! Stream payload decryption. EZVIZ "video encryption" uses AES-128-ECB, no IV, keyed with the
//! device verification code zero-padded to 16 bytes, and encrypts only a prefix of each NAL
//! payload (whole blocks). The parameters stay explicit so the RE strand can correct them
//! without touching the callers.

use aes::Aes128;
use aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit, generic_array::GenericArray};

use crate::redact::Secret;

/// Bytes of each NAL payload that are encrypted (whole 16-byte blocks within this prefix).
pub const DEFAULT_PREFIX: usize = 4096;

pub struct StreamKey {
    cipher: Aes128,
}

impl StreamKey {
    /// Key from the device verification code: ASCII bytes, zero-padded or truncated to 16.
    pub fn from_code(code: &Secret) -> Self {
        let mut k = [0u8; 16];
        let b = code.expose().as_bytes();
        let n = b.len().min(16);
        k[..n].copy_from_slice(&b[..n]);
        let cipher = Aes128::new(GenericArray::from_slice(&k));
        k.fill(0);
        Self { cipher }
    }

    /// Decrypts whole blocks of `buf[..min(len, prefix)]` in place; a trailing partial block
    /// and everything past `prefix` stay as they are.
    pub fn decrypt_prefix(&self, buf: &mut [u8], prefix: usize) {
        let end = buf.len().min(prefix) / 16 * 16;
        for blk in buf[..end].chunks_exact_mut(16) {
            self.cipher.decrypt_block(GenericArray::from_mut_slice(blk));
        }
    }

    /// Inverse of [`Self::decrypt_prefix`]; used by tests to build fixtures.
    pub fn encrypt_prefix(&self, buf: &mut [u8], prefix: usize) {
        let end = buf.len().min(prefix) / 16 * 16;
        for blk in buf[..end].chunks_exact_mut(16) {
            self.cipher.encrypt_block(GenericArray::from_mut_slice(blk));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fips197_vector() {
        // FIPS-197 C.1 with key 000102..0f is not ASCII; check the cipher via a raw key instead.
        let c = Aes128::new(GenericArray::from_slice(&hex("000102030405060708090a0b0c0d0e0f")));
        let mut b = hex("00112233445566778899aabbccddeeff");
        c.encrypt_block(GenericArray::from_mut_slice(&mut b));
        assert_eq!(b, hex("69c4e0d86a7b0430d8cdb78070b4c55a"));
    }

    #[test]
    fn prefix_roundtrip_leaves_tail_and_partial_block() {
        let k = StreamKey::from_code(&Secret::new("ABCDEF"));
        let orig: Vec<u8> = (0..5000u32).map(|i| (i * 7) as u8).collect();
        let mut b = orig.clone();
        k.encrypt_prefix(&mut b, DEFAULT_PREFIX);
        assert_ne!(b[..4096], orig[..4096]);
        assert_eq!(b[4096..], orig[4096..]);
        k.decrypt_prefix(&mut b, DEFAULT_PREFIX);
        assert_eq!(b, orig);

        let mut short = orig[..37].to_vec();
        k.encrypt_prefix(&mut short, DEFAULT_PREFIX);
        assert_eq!(short[32..], orig[32..37], "partial block untouched");
    }

    #[test]
    fn key_is_zero_padded_code() {
        let a = StreamKey::from_code(&Secret::new("ABCDEF"));
        let mut raw = [0u8; 16];
        raw[..6].copy_from_slice(b"ABCDEF");
        let b = Aes128::new(GenericArray::from_slice(&raw));
        let mut x = [0x5au8; 16];
        let mut y = x;
        a.cipher.encrypt_block(GenericArray::from_mut_slice(&mut x));
        b.encrypt_block(GenericArray::from_mut_slice(&mut y));
        assert_eq!(x, y);
    }

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }
}
