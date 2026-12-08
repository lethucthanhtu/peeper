//! Crate-private helpers: OS randomness and Crockford base32.

use zeroize::Zeroizing;

use crate::error::CryptoError;

/// `N` random bytes from the OS CSPRNG, wiped on drop.
pub(crate) fn random_bytes<const N: usize>() -> Result<Zeroizing<[u8; N]>, CryptoError> {
    let mut bytes = Zeroizing::new([0u8; N]);
    getrandom::fill(&mut bytes[..]).map_err(|_| CryptoError::Rng)?;
    Ok(bytes)
}

/// Crockford base32: digits and letters without I, L, O, U.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Encode bytes as Crockford base32, five bits per character, most significant bit first.
/// Callers pass a bit length that is a multiple of five (5 bytes -> 8 chars, 15 bytes -> 24).
pub(crate) fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity((bytes.len() * 8).div_ceil(5));
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    for &b in bytes {
        acc = (acc << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(ALPHABET[((acc >> bits) & 31) as usize]));
        }
        acc &= (1 << bits) - 1;
    }
    if bits > 0 {
        out.push(char::from(ALPHABET[((acc << (5 - bits)) & 31) as usize]));
    }
    out
}

/// Value of one already upper-cased, confusable-free Crockford character.
pub(crate) fn decode_char(c: u8) -> Option<u8> {
    ALPHABET.iter().position(|&a| a == c).map(|p| p as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_known_vectors() {
        assert_eq!(encode(&[0, 0, 0, 0, 0]), "00000000");
        assert_eq!(encode(&[0xFF; 5]), "ZZZZZZZZ");
        assert_eq!(encode(&[0x00, 0x02, 0x21, 0x90, 0xA6]), "00123456");
    }

    #[test]
    fn decode_char_rejects_outside_alphabet() {
        assert_eq!(decode_char(b'0'), Some(0));
        assert_eq!(decode_char(b'Z'), Some(31));
        assert_eq!(decode_char(b'U'), None);
        assert_eq!(decode_char(b'I'), None);
    }
}
