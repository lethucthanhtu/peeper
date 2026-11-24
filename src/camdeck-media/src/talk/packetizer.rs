//! Cuts 8 kHz mono audio into 20 ms G.711 RTP payloads.
//!
//! Retina writes the RTP header: it picks a random SSRC and starting sequence number,
//! numbers the packets, adds a random timestamp offset and uses the payload type the camera
//! offered. This type supplies what retina cannot know: the timestamp on the 8 kHz sample
//! clock, the marker bit on the first packet of a talk spurt (RFC 3551 section 4.1) and the
//! encoded payload.

use bytes::Bytes;

use super::TalkCodec;
use super::g711::to_i16;

/// Samples per packet: 20 ms at 8 kHz.
pub const FRAME_SAMPLES: usize = 160;

/// One RTP payload ready for [`retina::rtp::SendingPacket`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// In 8 kHz samples from the start of the talk spurt; wraps like an RTP timestamp.
    pub timestamp: u32,
    pub marker: bool,
    pub payload: Bytes,
}

#[derive(Debug)]
pub struct Packetizer {
    codec: TalkCodec,
    pending: Vec<f32>,
    timestamp: u32,
    first: bool,
}

impl Packetizer {
    pub fn new(codec: TalkCodec) -> Packetizer {
        Packetizer {
            codec,
            pending: Vec::with_capacity(FRAME_SAMPLES * 2),
            timestamp: 0,
            first: true,
        }
    }

    /// Adds 8 kHz mono samples and returns every full frame. A partial frame waits for the
    /// next call.
    pub fn push(&mut self, samples: &[f32]) -> Vec<Frame> {
        self.pending.extend_from_slice(samples);
        let full = self.pending.len() / FRAME_SAMPLES;
        let mut out = Vec::with_capacity(full);
        for chunk in self.pending.as_chunks::<FRAME_SAMPLES>().0 {
            let payload: Vec<u8> = chunk
                .iter()
                .map(|&s| self.codec.encode(to_i16(s)))
                .collect();
            out.push(Frame {
                timestamp: self.timestamp,
                marker: self.first,
                payload: Bytes::from(payload),
            });
            self.first = false;
            self.timestamp = self.timestamp.wrapping_add(FRAME_SAMPLES as u32);
        }
        self.pending.drain(..full * FRAME_SAMPLES);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_a_full_frame() {
        let mut p = Packetizer::new(TalkCodec::Mulaw);
        assert!(p.push(&[0.0; 159]).is_empty());
        let f = p.push(&[0.0; 1]);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].payload.len(), FRAME_SAMPLES);
        assert!(f[0].payload.iter().all(|&b| b == 0xFF));
    }

    #[test]
    fn marker_only_on_the_first_packet_and_timestamps_advance_by_160() {
        let mut p = Packetizer::new(TalkCodec::Alaw);
        let f = p.push(&[0.0; 400]);
        assert_eq!(f.len(), 2);
        assert_eq!((f[0].timestamp, f[0].marker), (0, true));
        assert_eq!((f[1].timestamp, f[1].marker), (160, false));
        assert!(f[0].payload.iter().all(|&b| b == 0xD5));
        let f = p.push(&[0.0; 80]);
        assert_eq!((f[0].timestamp, f[0].marker), (320, false));
    }

    #[test]
    fn timestamp_wraps() {
        let mut p = Packetizer::new(TalkCodec::Mulaw);
        p.timestamp = u32::MAX - 100;
        let f = p.push(&[0.0; 320]);
        assert_eq!(f[0].timestamp, u32::MAX - 100);
        assert_eq!(f[1].timestamp, 59);
    }

    #[test]
    fn samples_are_encoded_in_order() {
        let mut p = Packetizer::new(TalkCodec::Mulaw);
        let mut input = vec![0.0; FRAME_SAMPLES];
        input[0] = 1.0;
        input[1] = -1.0;
        let f = p.push(&input);
        assert_eq!(&f[0].payload[..3], &[0x80, 0x00, 0xFF]);
    }
}
