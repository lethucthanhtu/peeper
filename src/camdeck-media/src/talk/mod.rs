//! Two-way talk over the ONVIF RTSP backchannel (ADR-0017).
//!
//! [`session::probe`] asks the camera for a backchannel; [`session::start`] opens the
//! microphone, sets up the `a=sendonly` audio track over the RTSP TCP connection and sends
//! 20 ms G.711 packets until the handle is dropped. Talk is half-duplex: the caller mutes
//! the tile's own audio while talking, and there is no echo cancellation.

pub mod capture;
pub mod g711;
pub mod packetizer;
pub mod sdp;
pub mod session;

/// The backchannel encodings CamDeck can produce: G.711 at 8 kHz mono.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalkCodec {
    /// PCMU.
    Mulaw,
    /// PCMA.
    Alaw,
}

impl TalkCodec {
    /// The codec for an `a=rtpmap` encoding, clock rate and channel count.
    pub fn from_rtpmap(encoding: &str, clock_rate: u32, channels: u16) -> Option<TalkCodec> {
        if clock_rate != capture::RATE || channels != 1 {
            return None;
        }
        if encoding.eq_ignore_ascii_case("PCMU") {
            Some(TalkCodec::Mulaw)
        } else if encoding.eq_ignore_ascii_case("PCMA") {
            Some(TalkCodec::Alaw)
        } else {
            None
        }
    }

    /// Encodes one 16-bit sample.
    pub fn encode(self, sample: i16) -> u8 {
        match self {
            TalkCodec::Mulaw => g711::mulaw(sample),
            TalkCodec::Alaw => g711::alaw(sample),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            TalkCodec::Mulaw => "PCMU",
            TalkCodec::Alaw => "PCMA",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtpmap_needs_g711_at_8khz_mono() {
        assert_eq!(
            TalkCodec::from_rtpmap("pcmu", 8000, 1),
            Some(TalkCodec::Mulaw)
        );
        assert_eq!(
            TalkCodec::from_rtpmap("PCMA", 8000, 1),
            Some(TalkCodec::Alaw)
        );
        assert_eq!(TalkCodec::from_rtpmap("PCMA", 8000, 2), None);
        assert_eq!(TalkCodec::from_rtpmap("PCMU", 16000, 1), None);
        assert_eq!(TalkCodec::from_rtpmap("G726-32", 8000, 1), None);
    }
}
