//! The 40-byte `IMKH` media header that Hikvision/EZVIZ devices send before the stream.
//!
//! Layout follows the `HIK_MEDIAINFO` struct of Hikvision's public player SDK headers
//! (field names ours). Offsets are checked by tests; values are cross-checked against the
//! decompiled NetStream/PlayCtrl code in docs/recon/ezviz-netstream-re.md.

pub const IMKH_LEN: usize = 40;
pub const IMKH_MAGIC: [u8; 4] = *b"IMKH";

/// Container that follows the header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Hik,
    Ps,
    Ts,
    Rtp,
    RtpHik,
    Other(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoCodec {
    H264,
    H265,
    Other(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioCodec {
    None,
    Mulaw,
    Alaw,
    Aac,
    Other(u16),
}

impl AudioCodec {
    fn from_imkh_id(id: u16) -> Self {
        match id {
            0x0000 => Self::None,
            0x7110 => Self::Mulaw,
            0x7111 => Self::Alaw,
            0x2001 => Self::Aac,
            v => Self::Other(v),
        }
    }

    /// The codec number of the IMKH header.
    pub fn imkh_id(self) -> u16 {
        match self {
            Self::None => 0x0000,
            Self::Mulaw => 0x7110,
            Self::Alaw => 0x7111,
            Self::Aac => 0x2001,
            Self::Other(v) => v,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MediaHeader {
    pub version: u16,
    pub device_id: u16,
    pub system: System,
    pub video: VideoCodec,
    pub audio: AudioCodec,
    pub audio_channels: u8,
    pub audio_bits: u8,
    pub audio_rate: u32,
    pub audio_bitrate: u32,
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// Parses the header if `b` starts with one; `None` otherwise.
pub fn parse(b: &[u8]) -> Option<MediaHeader> {
    if b.len() < IMKH_LEN || b[..4] != IMKH_MAGIC {
        return None;
    }
    let system = match u16_at(b, 8) {
        0x0001 => System::Hik,
        0x0002 => System::Ps,
        0x0003 => System::Ts,
        0x0004 => System::Rtp,
        0x0401 => System::RtpHik,
        v => System::Other(v),
    };
    let video = match u16_at(b, 10) {
        0x0001 | 0x0100 => VideoCodec::H264,
        0x0005 => VideoCodec::H265,
        v => VideoCodec::Other(v),
    };
    Some(MediaHeader {
        version: u16_at(b, 4),
        device_id: u16_at(b, 6),
        system,
        video,
        audio: AudioCodec::from_imkh_id(u16_at(b, 12)),
        audio_channels: b[14],
        audio_bits: b[15],
        audio_rate: u32_at(b, 16),
        audio_bitrate: u32_at(b, 20),
    })
}

#[cfg(test)]
pub(crate) fn synth(system: u16, video: u16, audio: u16) -> [u8; IMKH_LEN] {
    let mut h = [0u8; IMKH_LEN];
    h[..4].copy_from_slice(&IMKH_MAGIC);
    h[4..6].copy_from_slice(&0x0102u16.to_le_bytes());
    h[8..10].copy_from_slice(&system.to_le_bytes());
    h[10..12].copy_from_slice(&video.to_le_bytes());
    h[12..14].copy_from_slice(&audio.to_le_bytes());
    h[14] = 1;
    h[15] = 16;
    h[16..20].copy_from_slice(&8000u32.to_le_bytes());
    h[20..24].copy_from_slice(&64000u32.to_le_bytes());
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ps_h265_alaw() {
        let h = parse(&synth(2, 5, 0x7111)).unwrap();
        assert_eq!(h.system, System::Ps);
        assert_eq!(h.video, VideoCodec::H265);
        assert_eq!(h.audio, AudioCodec::Alaw);
        assert_eq!(
            (
                h.audio_channels,
                h.audio_bits,
                h.audio_rate,
                h.audio_bitrate
            ),
            (1, 16, 8000, 64000)
        );
        assert_eq!(h.version, 0x0102);
    }

    #[test]
    fn rejects_wrong_magic_or_short() {
        let mut h = synth(2, 0x100, 0);
        assert!(parse(&h[..39]).is_none());
        h[0] = b'X';
        assert!(parse(&h).is_none());
    }

    #[test]
    fn unknown_values_are_kept() {
        let h = parse(&synth(9, 0x77, 0x1234)).unwrap();
        assert_eq!(h.system, System::Other(9));
        assert_eq!(h.video, VideoCodec::Other(0x77));
        assert_eq!(h.audio, AudioCodec::Other(0x1234));
    }
}
