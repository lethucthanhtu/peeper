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
        for blk in buf[..end].as_chunks_mut::<16>().0 {
            self.cipher.decrypt_block(GenericArray::from_mut_slice(blk));
        }
    }

    /// Inverse of [`Self::decrypt_prefix`]; used by tests to build fixtures.
    pub fn encrypt_prefix(&self, buf: &mut [u8], prefix: usize) {
        let end = buf.len().min(prefix) / 16 * 16;
        for blk in buf[..end].as_chunks_mut::<16>().0 {
            self.cipher.encrypt_block(GenericArray::from_mut_slice(blk));
        }
    }
}

/// Clear codec-header bytes kept in front of each encrypted NAL body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderMode {
    /// NAL header encrypted too (PlayCtrl `FUN_10368350`: offset = start-code length).
    Encrypted,
    /// H.264 with a clear 1-byte header.
    H264Clear,
    /// H.265 with a clear 2-byte header.
    H265Clear,
}

impl HeaderMode {
    fn clear_len(self) -> usize {
        match self {
            HeaderMode::Encrypted => 0,
            HeaderMode::H264Clear => 1,
            HeaderMode::H265Clear => 2,
        }
    }
}

/// Annex B start codes `(pos, len)` in `buf`.
pub fn start_codes(buf: &[u8]) -> Vec<(usize, usize)> {
    let mut v = Vec::new();
    let mut i = 0;
    while i + 3 < buf.len() {
        if buf[i] == 0 && buf[i + 1] == 0 {
            if buf[i + 2] == 1 {
                v.push((i, 3));
                i += 3;
                continue;
            }
            if buf[i + 2] == 0 && buf[i + 3] == 1 {
                v.push((i, 4));
                i += 4;
                continue;
            }
        }
        i += 1;
    }
    v
}

fn hevc_plausible(h: &[u8]) -> bool {
    if h.len() < 2 {
        return false;
    }
    let layer = ((h[0] & 1) << 5) | (h[1] >> 3);
    h[0] & 0x80 == 0 && layer == 0 && h[1] & 7 != 0 && (h[0] >> 1) & 0x3f <= 40
}

fn h264_plausible(b: u8) -> bool {
    b & 0x80 == 0 && (1..=23).contains(&(b & 0x1f))
}

fn h264_score(t: u8) -> u32 {
    match t {
        1 | 5 | 7 | 8 => 4,
        2..=4 => 2,
        _ => 1,
    }
}

fn hevc_score(t: u8) -> u32 {
    match t {
        32..=34 => 4,
        0..=31 => 2,
        _ => 1,
    }
}

/// Header-mode evidence, accumulated over access units (port of pyEzvizApi
/// `detect_hikvision_ps_video_nalu_header_size`, Apache-2.0).
#[derive(Default, Debug, Clone, Copy)]
pub struct ModeScores {
    hevc: u32,
    hevc_enc: u32,
    h264_clear: u32,
    h264_enc: u32,
}

impl ModeScores {
    pub fn total(&self) -> u32 {
        self.hevc + self.hevc_enc + self.h264_clear + self.h264_enc
    }

    pub fn decide(&self) -> Option<HeaderMode> {
        let s = self;
        if s.total() == 0 {
            return None;
        }
        if s.hevc_enc > s.hevc && s.hevc_enc >= s.h264_enc && s.hevc_enc >= s.h264_clear {
            return Some(HeaderMode::Encrypted);
        }
        if s.h264_enc > s.hevc && s.h264_enc > s.h264_clear {
            return Some(HeaderMode::Encrypted);
        }
        if s.h264_clear > s.hevc {
            return Some(HeaderMode::H264Clear);
        }
        Some(HeaderMode::H265Clear)
    }
}

impl StreamKey {
    fn dec16(&self, b: &[u8]) -> [u8; 16] {
        let mut x = [0u8; 16];
        x.copy_from_slice(&b[..16]);
        self.cipher
            .decrypt_block(GenericArray::from_mut_slice(&mut x));
        x
    }

    /// Adds header-mode evidence from one video access unit.
    pub fn score_au(&self, au: &[u8], s: &mut ModeScores) {
        for (p, l) in start_codes(au) {
            let h = p + l;
            if h + 1 < au.len() && hevc_plausible(&au[h..h + 2]) {
                s.hevc += hevc_score((au[h] >> 1) & 0x3f);
            }
            if h < au.len() && h264_plausible(au[h]) {
                s.h264_clear += h264_score(au[h] & 0x1f);
            }
            if h + 16 <= au.len() {
                let d = self.dec16(&au[h..]);
                if hevc_plausible(&d[..2]) {
                    s.hevc_enc += hevc_score((d[0] >> 1) & 0x3f);
                }
                if h264_plausible(d[0]) {
                    s.h264_enc += h264_score(d[0] & 0x1f);
                }
            }
        }
    }

    /// Start codes that can be real NAL boundaries (ciphertext can contain `00 00 01`).
    fn nal_starts(&self, au: &[u8], mode: HeaderMode) -> Vec<(usize, usize)> {
        let c = start_codes(au);
        let mut out = Vec::new();
        for (i, &(p, l)) in c.iter().enumerate() {
            let h = p + l;
            let next = c.get(i + 1).map_or(au.len(), |x| x.0);
            let ok = match mode {
                HeaderMode::H265Clear => h + 1 < au.len() && (au[h] >> 1) & 0x3f <= 40,
                HeaderMode::H264Clear => h < au.len() && (1..=23).contains(&(au[h] & 0x1f)),
                HeaderMode::Encrypted => {
                    let short_pps = h < next && (2..16).contains(&(next - h)) && au[h] & 0x1f == 8;
                    short_pps
                        || (h + 16 <= au.len() && {
                            let d = self.dec16(&au[h..]);
                            hevc_plausible(&d[..2]) || h264_plausible(d[0])
                        })
                }
            };
            if ok {
                out.push((p, l));
            }
        }
        out
    }

    /// Decrypts one video access unit in place: for each NAL, whole 16-byte blocks of the
    /// first [`DEFAULT_PREFIX`] bytes after the clear header. Cipher state never crosses an
    /// access unit (pyEzvizApi resets it on every new PES PTS).
    pub fn decrypt_video_au(&self, au: &mut [u8], mode: HeaderMode) {
        let hdr = mode.clear_len();
        let mut bounds: Vec<(usize, usize)> = Vec::new(); // (start-code pos, body start)
        for (p, l) in self.nal_starts(au, mode) {
            if let Some(&(_, body)) = bounds.last() {
                // A start code at the body start is not a boundary; neither is a non-VCL
                // lookalike in the clear tail of a long NAL.
                if p <= body {
                    continue;
                }
                if hdr != 0 && p > body + DEFAULT_PREFIX {
                    let h = p + l;
                    let tail_lookalike = match mode {
                        HeaderMode::H264Clear => !(1..=5).contains(&(au[h] & 0x1f)),
                        _ => (au[h] >> 1) & 0x3f >= 32,
                    };
                    if tail_lookalike {
                        continue;
                    }
                }
            }
            bounds.push((p, p + l + hdr));
        }
        for i in 0..bounds.len() {
            let body = bounds[i].1;
            let end = bounds.get(i + 1).map_or(au.len(), |b| b.0);
            if body < end {
                self.decrypt_prefix(&mut au[body..end], DEFAULT_PREFIX);
            }
        }
    }

    /// Inverse of [`Self::decrypt_video_au`] for fixtures; boundaries come from the clear
    /// input.
    pub fn encrypt_video_au(&self, au: &mut [u8], mode: HeaderMode) {
        let starts = start_codes(au);
        let hdr = mode.clear_len();
        for (i, &(p, l)) in starts.iter().enumerate() {
            let end = starts.get(i + 1).map_or(au.len(), |b| b.0);
            let body = (p + l + hdr).min(end);
            self.encrypt_prefix(&mut au[body..end], DEFAULT_PREFIX);
        }
    }

    /// AAC access unit (PlayCtrl format `0x2001`): skip the 7-byte ADTS header.
    pub fn decrypt_aac_au(&self, au: &mut [u8]) {
        if au.len() > 7 {
            self.decrypt_prefix(&mut au[7..], DEFAULT_PREFIX);
        }
    }
}

/// Stateful video decryptor: detects the header mode from the first access units that carry
/// enough evidence, then keeps it.
pub struct VideoDecryptor {
    key: StreamKey,
    scores: ModeScores,
    mode: Option<HeaderMode>,
}

impl VideoDecryptor {
    pub fn new(key: StreamKey, mode: Option<HeaderMode>) -> Self {
        Self {
            key,
            scores: ModeScores::default(),
            mode,
        }
    }

    pub fn mode(&self) -> Option<HeaderMode> {
        self.mode
    }

    pub fn video(&mut self, au: &mut [u8]) {
        if self.mode.is_none() {
            self.key.score_au(au, &mut self.scores);
            // A keyframe AU (parameter sets + IRAP) scores at least 8 in every mode.
            if self.scores.total() >= 8 {
                self.mode = self.scores.decide();
            }
        }
        let mode = self
            .mode
            .or_else(|| self.scores.decide())
            .unwrap_or(HeaderMode::H265Clear);
        self.key.decrypt_video_au(au, mode);
    }

    pub fn aac(&self, au: &mut [u8]) {
        self.key.decrypt_aac_au(au);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fips197_vector() {
        // FIPS-197 C.1 with key 000102..0f is not ASCII; check the cipher via a raw key instead.
        let c = Aes128::new(GenericArray::from_slice(&hex(
            "000102030405060708090a0b0c0d0e0f",
        )));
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

    fn nal(hdr: &[u8], len: usize, seed: u8) -> Vec<u8> {
        let mut v = vec![0, 0, 0, 1];
        v.extend_from_slice(hdr);
        // Odd body bytes: the plaintext has no stray start codes.
        v.extend((0..len).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed) | 1));
        v
    }

    fn hevc_au() -> Vec<u8> {
        let mut au = nal(&[0x40, 0x01], 20, 1); // VPS
        au.extend(nal(&[0x42, 0x01], 40, 2)); // SPS
        au.extend(nal(&[0x44, 0x01], 6, 3)); // PPS
        au.extend(nal(&[0x26, 0x01], 9000, 4)); // IDR, longer than the 4096 prefix
        au
    }

    fn h264_au() -> Vec<u8> {
        let mut au = nal(&[0x67], 30, 1);
        au.extend(nal(&[0x68], 3, 2)); // short PPS
        au.extend(nal(&[0x65], 5000, 3));
        au
    }

    fn key() -> StreamKey {
        StreamKey::from_code(&Secret::new("ABCDEF"))
    }

    #[test]
    fn hevc_clear_header_roundtrip_and_detection() {
        let k = key();
        let plain = hevc_au();
        let mut enc = plain.clone();
        k.encrypt_video_au(&mut enc, HeaderMode::H265Clear);
        assert_ne!(enc, plain);
        assert_eq!(
            enc[enc.len() - 100..],
            plain[plain.len() - 100..],
            "tail past 4096 is clear"
        );
        let mut s = ModeScores::default();
        k.score_au(&enc, &mut s);
        assert_eq!(s.decide(), Some(HeaderMode::H265Clear));
        assert_eq!(
            start_codes(&enc).len(),
            start_codes(&plain).len(),
            "fixture has no fake start code"
        );
        let mut d = VideoDecryptor::new(key(), None);
        let mut x = enc.clone();
        d.video(&mut x);
        assert_eq!(d.mode(), Some(HeaderMode::H265Clear));
        assert_eq!(x, plain);
    }

    #[test]
    fn h264_encrypted_header_roundtrip_and_detection() {
        let k = key();
        let plain = h264_au();
        let mut enc = plain.clone();
        k.encrypt_video_au(&mut enc, HeaderMode::Encrypted);
        assert_ne!(enc[4], plain[4], "header byte is encrypted");
        let mut s = ModeScores::default();
        k.score_au(&enc, &mut s);
        assert_eq!(s.decide(), Some(HeaderMode::Encrypted));
        let mut x = enc.clone();
        k.decrypt_video_au(&mut x, HeaderMode::Encrypted);
        assert_eq!(x, plain);
    }

    #[test]
    fn h264_clear_header_roundtrip() {
        let k = key();
        let plain = h264_au();
        let mut enc = plain.clone();
        k.encrypt_video_au(&mut enc, HeaderMode::H264Clear);
        let mut s = ModeScores::default();
        k.score_au(&enc, &mut s);
        assert_eq!(s.decide(), Some(HeaderMode::H264Clear));
        let mut x = enc;
        k.decrypt_video_au(&mut x, HeaderMode::H264Clear);
        assert_eq!(x, plain);
    }

    #[test]
    fn fake_start_code_in_clear_tail_is_not_a_boundary() {
        let k = key();
        let mut plain = hevc_au();
        // Plant `00 00 01 7e` (HEVC type 63) in the clear tail of the IDR, past the prefix.
        let n = plain.len();
        plain[n - 50..n - 46].copy_from_slice(&[0, 0, 1, 0x7e]);
        let mut enc = plain.clone();
        let real: Vec<_> = start_codes(&plain)
            .into_iter()
            .filter(|&(p, _)| p < n - 50)
            .collect();
        for (i, &(p, l)) in real.iter().enumerate() {
            let end = real.get(i + 1).map_or(n, |b| b.0);
            k.encrypt_prefix(&mut enc[p + l + 2..end], DEFAULT_PREFIX);
        }
        let mut x = enc;
        k.decrypt_video_au(&mut x, HeaderMode::H265Clear);
        assert_eq!(x, plain);
    }

    #[test]
    fn aac_skips_adts_header() {
        let k = key();
        let plain: Vec<u8> = (0..60u8).collect();
        let mut enc = plain.clone();
        k.encrypt_prefix(&mut enc[7..], DEFAULT_PREFIX);
        assert_eq!(enc[..7], plain[..7]);
        k.decrypt_aac_au(&mut enc);
        assert_eq!(enc, plain);
    }

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }
}
