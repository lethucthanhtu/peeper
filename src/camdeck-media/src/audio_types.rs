//! Camera audio types shared by the demux, the pipe format and the Windows audio stack.
//!
//! They live outside `audio` so that the platform-neutral demux compiles on mobile, where the
//! Windows audio stack (FFmpeg decode, WASAPI) does not exist.

/// A camera audio codec.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum AudioCodec {
    /// AAC in ADTS frames.
    Aac = 1,
    /// G.711 µ-law, 8 kHz mono.
    Mulaw = 2,
    /// G.711 A-law, 8 kHz mono.
    Alaw = 3,
}

impl AudioCodec {
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn from_u8(v: u8) -> Option<AudioCodec> {
        match v {
            1 => Some(AudioCodec::Aac),
            2 => Some(AudioCodec::Mulaw),
            3 => Some(AudioCodec::Alaw),
            _ => None,
        }
    }
}

/// One compressed audio frame (an ADTS frame or a run of G.711 bytes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioPacket {
    pub codec: AudioCodec,
    pub data: Vec<u8>,
    /// Stream PTS in microseconds on the video clock, when known.
    pub pts_us: Option<i64>,
}
