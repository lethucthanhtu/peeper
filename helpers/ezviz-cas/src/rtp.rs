//! RTP (RFC 3550) video depacketiser for VTM media, where each VTM media body is one RTP
//! packet. Ported from pyEzvizApi `streaming/media/rtp.py` (Apache-2.0, commit `d6b15d06`):
//! H.264 single NAL / STAP-A / FU-A (RFC 6184) and H.265 single / AP / FU (RFC 7798), including
//! the EZVIZ "headerless" H.265 FU continuation. Output is Annex B access units, one per RTP
//! timestamp, as [`Unit`]s so the PS and RTP paths share decryption and the sink.
//!
//! Video and G.711 audio (static payload types 0 and 8, RFC 3551) are routed; other audio and
//! metadata payload types are counted and dropped.

use std::collections::VecDeque;

use crate::imkh::{AudioCodec, VideoCodec};
use crate::ps::{Unit, UnitKind};

/// Dynamic payload types carrying video (pyEzvizApi `KNOWN_VIDEO_PAYLOAD_TYPES` minus the
/// static MPEG/JPEG ones, which are not H.264/H.265).
const VIDEO_PTS: [u8; 2] = [96, 99];

/// Largest audio timestamp step, and largest distance to a moving video clock, before audio is
/// re-anchored: the camera restarted its audio timestamps, or does not count them at 8 kHz.
const MAX_SKEW_US: u64 = 3_000_000;

/// The codec of a static G.711 payload type (RFC 3551 table 4).
fn g711(payload_type: u8) -> Option<AudioCodec> {
    match payload_type {
        0 => Some(AudioCodec::Mulaw),
        8 => Some(AudioCodec::Alaw),
        _ => None,
    }
}

/// Largest NAL unit reassembled from fragments before it is dropped.
const MAX_NAL: usize = 8 << 20;

/// Largest access unit collected before the same-timestamp NAL units are dropped.
const MAX_AU: usize = 16 << 20;

#[derive(Debug, PartialEq, Eq)]
pub struct Packet<'a> {
    pub payload_type: u8,
    pub marker: bool,
    pub sequence: u16,
    pub timestamp: u32,
    pub payload: &'a [u8],
}

/// Parses one RTP v2 packet; `None` for anything else (VTM control bodies included).
pub fn parse(d: &[u8]) -> Option<Packet<'_>> {
    if d.len() < 12 || d[0] >> 6 != 2 {
        return None;
    }
    let mut off = 12 + usize::from(d[0] & 0x0f) * 4;
    if d[0] & 0x10 != 0 {
        let ext = d.get(off + 2..off + 4)?;
        off += 4 + usize::from(u16::from_be_bytes([ext[0], ext[1]])) * 4;
    }
    let mut payload = d.get(off..)?;
    if d[0] & 0x20 != 0 {
        let pad = usize::from(*payload.last()?);
        if pad == 0 || pad > payload.len() {
            return None;
        }
        payload = &payload[..payload.len() - pad];
    }
    Some(Packet {
        payload_type: d[1] & 0x7f,
        marker: d[1] & 0x80 != 0,
        sequence: u16::from_be_bytes([d[2], d[3]]),
        timestamp: u32::from_be_bytes([d[4], d[5], d[6], d[7]]),
        payload,
    })
}

/// Guesses the codec of a video payload: an H.265 NAL/AP/FU header has forbidden bit 0, a
/// zero layer id and `tid = 1` in its second byte, which random H.264 data rarely has.
pub fn sniff(payload: &[u8]) -> Option<VideoCodec> {
    let (&b0, &b1) = (payload.first()?, payload.get(1)?);
    let t = (b0 >> 1) & 0x3f;
    if b0 & 0x81 == 0 && b1 == 1 && (t <= 21 || (32..=34).contains(&t) || t == 48 || t == 49) {
        return Some(VideoCodec::H265);
    }
    (b0 & 0x80 == 0 && matches!(b0 & 0x1f, 1..=24 | 28)).then_some(VideoCodec::H264)
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub packets: u64,
    /// Packets of a payload type that is neither video nor G.711.
    pub non_video: u64,
    pub invalid: u64,
    pub gaps: u64,
    pub discarded_fragments: u64,
    /// Access units dropped for passing `MAX_AU`.
    pub discarded_aus: u64,
}

/// The last audio packet.
struct AudioClock {
    timestamp: u32,
    /// Its time on the video clock.
    us: u64,
    /// The time of the video when it arrived.
    video_us: u64,
}

pub struct Depacketizer {
    codec: Option<VideoCodec>,
    last_seq: Option<u16>,
    frag: Option<Vec<u8>>,
    au: Vec<u8>,
    /// The pending AU passed `MAX_AU`: its remaining NAL units are dropped with it.
    au_overflow: bool,
    au_ts: Option<u32>,
    clock: (Option<u32>, u64),
    audio_clock: Option<AudioClock>,
    out: VecDeque<Unit>,
    pub stats: Stats,
}

impl Depacketizer {
    /// `codec` comes from the IMKH header; `None` sniffs it from the first video payload.
    pub fn new(codec: Option<VideoCodec>) -> Self {
        Self {
            codec: codec.filter(|c| matches!(c, VideoCodec::H264 | VideoCodec::H265)),
            last_seq: None,
            frag: None,
            au: Vec::new(),
            au_overflow: false,
            au_ts: None,
            clock: (None, 0),
            audio_clock: None,
            out: VecDeque::new(),
            stats: Stats::default(),
        }
    }

    /// Returns the payload type of a packet dropped as neither video nor G.711.
    pub fn push(&mut self, body: &[u8]) -> Option<u8> {
        let Some(p) = parse(body) else {
            self.stats.invalid += 1;
            return None;
        };
        self.stats.packets += 1;
        if !VIDEO_PTS.contains(&p.payload_type) {
            let Some(codec) = g711(p.payload_type) else {
                self.stats.non_video += 1;
                return Some(p.payload_type);
            };
            self.audio(codec, &p);
            return None;
        }
        if let Some(prev) = self.last_seq {
            let d = p.sequence.wrapping_sub(prev);
            if d == 0 || d >= 0x8000 {
                return None; // duplicate or reordered
            }
            if d > 1 {
                self.stats.gaps += 1;
                self.discard_fragment();
            }
        }
        self.last_seq = Some(p.sequence);
        if self.au_ts.is_some_and(|t| t != p.timestamp) {
            self.discard_fragment();
            self.flush();
        }
        self.au_ts = Some(p.timestamp);
        if self.codec.is_none() {
            self.codec = sniff(p.payload);
        }
        match self.codec {
            Some(VideoCodec::H265) => self.h265(&p),
            Some(_) => self.h264(&p),
            None => return None,
        }
        if p.marker {
            self.flush();
        }
        None
    }

    /// Emits the pending access unit, if any.
    pub fn flush(&mut self) {
        let overflowed = std::mem::take(&mut self.au_overflow);
        let (Some(ts), Some(codec)) = (self.au_ts.take(), self.codec) else {
            self.au.clear();
            return;
        };
        if overflowed || self.au.is_empty() {
            return;
        }
        let pts_us = self.clock_us(ts);
        self.out.push_back(Unit {
            kind: UnitKind::Video(codec),
            pts_us,
            data: std::mem::take(&mut self.au),
            wire_type: None,
        });
    }

    pub fn pop(&mut self) -> Option<Unit> {
        self.out.pop_front()
    }

    fn audio(&mut self, codec: AudioCodec, p: &Packet<'_>) {
        if p.payload.is_empty() {
            return;
        }
        let pts_us = self.audio_us(p.timestamp);
        self.out.push_back(Unit {
            kind: UnitKind::Audio(codec),
            pts_us,
            data: p.payload.to_vec(),
            wire_type: Some(p.payload_type),
        });
    }

    /// 8 kHz audio timestamps on the video clock. The two RTP clocks start at unrelated values
    /// and no RTCP report links them here, so the first audio packet gets the time of the
    /// video that arrived just before it.
    fn audio_us(&mut self, ts: u32) -> u64 {
        let video_us = self.video_us();
        if self.clock.0.is_none() {
            return video_us; // no video yet: anchor to the first frame, not to its start
        }
        let mut us = video_us;
        if let Some(last) = &self.audio_clock {
            // Signed: a reordered packet steps back a little instead of nearly 2^32 ahead.
            let step = i64::from(ts.wrapping_sub(last.timestamp) as i32) * 125;
            let next = last.us.saturating_add_signed(step);
            // While video stalls its clock says nothing about the audio.
            let stalled = video_us == last.video_us;
            let drifted = !stalled && next.abs_diff(video_us) > MAX_SKEW_US;
            if step.unsigned_abs() <= MAX_SKEW_US && !drifted {
                us = next;
            } else if stalled {
                us = last.us;
            }
        }
        self.audio_clock = Some(AudioClock {
            timestamp: ts,
            us,
            video_us,
        });
        us
    }

    /// 90 kHz 32-bit timestamps to a µs clock starting at 0 (wrap removed).
    fn clock_us(&mut self, ts: u32) -> u64 {
        let (first, ext) = &mut self.clock;
        match *first {
            None => *first = Some(ts),
            Some(prev) => {
                *ext = ext.wrapping_add(u64::from(ts.wrapping_sub(prev)) & 0xffff_ffff);
                *first = Some(ts);
            }
        }
        self.video_us()
    }

    fn video_us(&self) -> u64 {
        self.clock.1 * 100 / 9
    }

    fn nal(&mut self, n: &[u8]) {
        if n.is_empty() || self.au_overflow {
            return;
        }
        if self.au.len() + 4 + n.len() > MAX_AU {
            self.au = Vec::new();
            self.au_overflow = true;
            self.stats.discarded_aus += 1;
            return;
        }
        self.au.extend_from_slice(&[0, 0, 0, 1]);
        self.au.extend_from_slice(n);
    }

    fn aggregate(&mut self, p: &[u8], header: usize) {
        let mut units = Vec::new();
        let mut o = header;
        while o < p.len() {
            let Some(l) = p.get(o..o + 2) else { return };
            let l = usize::from(u16::from_be_bytes([l[0], l[1]]));
            o += 2;
            match p.get(o..o + l) {
                Some(u) if l > 0 => units.push(u),
                _ => return,
            }
            o += l;
        }
        for u in units {
            self.nal(u);
        }
    }

    fn discard_fragment(&mut self) {
        if self.frag.take().is_some() {
            self.stats.discarded_fragments += 1;
        }
    }

    fn extend_fragment(&mut self, data: &[u8], end: bool) {
        let Some(f) = self.frag.as_mut() else {
            self.stats.discarded_fragments += 1;
            return;
        };
        if f.len() + data.len() > MAX_NAL {
            self.discard_fragment();
            return;
        }
        f.extend_from_slice(data);
        if end && let Some(f) = self.frag.take() {
            self.nal(&f);
        }
    }

    fn h264(&mut self, p: &Packet) {
        let d = p.payload;
        let Some(&b0) = d.first() else { return };
        match b0 & 0x1f {
            1..=23 => {
                self.discard_fragment();
                self.nal(d);
            }
            24 => {
                self.discard_fragment();
                self.aggregate(d, 1);
            }
            28 if d.len() >= 2 => {
                let (start, end) = (d[1] & 0x80 != 0, d[1] & 0x40 != 0);
                let header = (b0 & 0xe0) | (d[1] & 0x1f);
                if start {
                    self.discard_fragment();
                    if end {
                        return;
                    }
                    self.frag = Some(vec![header]);
                } else if self.frag.as_ref().and_then(|f| f.first()) != Some(&header) {
                    // Orphan or mismatched continuation: drop it and any active fragment.
                    self.frag = None;
                    self.stats.discarded_fragments += 1;
                    return;
                }
                self.extend_fragment(&d[2..], end);
            }
            _ => self.discard_fragment(),
        }
    }

    fn h265(&mut self, p: &Packet) {
        let d = p.payload;
        if d.len() < 2 {
            self.discard_fragment();
            return;
        }
        match (d[0] >> 1) & 0x3f {
            48 => {
                self.discard_fragment();
                self.aggregate(d, 2);
            }
            49 if d.len() >= 3 => {
                let fu = d[2];
                let (start, end) = (fu & 0x80 != 0, fu & 0x40 != 0);
                if start {
                    self.discard_fragment();
                    if end {
                        return;
                    }
                    self.frag = Some(vec![(d[0] & 0x81) | ((fu & 0x3f) << 1), d[1]]);
                    self.extend_fragment(&d[3..], false);
                    return;
                }
                let Some(&[h0, h1]) = self.frag.as_ref().and_then(|f| f.get(..2)) else {
                    self.stats.discarded_fragments += 1;
                    return;
                };
                if d[0] & 0x81 != h0 & 0x81 || d[1] != h1 {
                    self.discard_fragment();
                    return;
                }
                // EZVIZ continuation packets may omit the FU header (or repeat the NAL header
                // byte in its place); those end on the RTP marker bit.
                let has_fu = (fu & 0x3f) == (h0 >> 1) & 0x3f || fu == h0 || fu == h0 | 0x40;
                if has_fu {
                    self.extend_fragment(&d[3..], end);
                } else {
                    self.extend_fragment(&d[2..], p.marker);
                }
            }
            49 => self.discard_fragment(),
            _ => {
                self.discard_fragment();
                self.nal(d);
            }
        }
    }
}

#[cfg(test)]
pub mod synth {
    /// One RTP v2 packet with the IDMX source marker as SSRC.
    pub fn packet(pt: u8, marker: bool, seq: u16, ts: u32, payload: &[u8]) -> Vec<u8> {
        let mut p = vec![0x80, pt | if marker { 0x80 } else { 0 }];
        p.extend(seq.to_be_bytes());
        p.extend(ts.to_be_bytes());
        p.extend(0x5566_7788u32.to_be_bytes());
        p.extend_from_slice(payload);
        p
    }

    /// Packetises an Annex B H.264 AU: small NALs single, large ones as FU-A of `mtu` bytes.
    pub fn h264_au(au: &[u8], seq: &mut u16, ts: u32, mtu: usize) -> Vec<Vec<u8>> {
        let nals = crate::nal::split(au);
        let mut out = Vec::new();
        for (i, n) in nals.iter().enumerate() {
            let last = i + 1 == nals.len();
            if n.len() <= mtu {
                out.push(packet(96, last, *seq, ts, n));
                *seq = seq.wrapping_add(1);
                continue;
            }
            let chunks: Vec<_> = n[1..].chunks(mtu).collect();
            for (k, c) in chunks.iter().enumerate() {
                let mut fu = vec![(n[0] & 0xe0) | 28, n[0] & 0x1f];
                if k == 0 {
                    fu[1] |= 0x80;
                }
                let end = k + 1 == chunks.len();
                if end {
                    fu[1] |= 0x40;
                }
                fu.extend_from_slice(c);
                out.push(packet(96, last && end, *seq, ts, &fu));
                *seq = seq.wrapping_add(1);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::synth::packet;
    use super::*;

    fn units(d: &mut Depacketizer) -> Vec<Vec<u8>> {
        std::iter::from_fn(|| d.pop()).map(|u| u.data).collect()
    }

    #[test]
    fn parse_handles_csrc_extension_padding() {
        let mut p = vec![0xb1, 0xe0, 0, 7, 0, 0, 0, 9, 1, 2, 3, 4]; // pad, ext, 1 CSRC, marker
        p.extend([9, 9, 9, 9]); // CSRC
        p.extend([0xbe, 0xde, 0, 1, 1, 2, 3, 4]); // extension, 1 word
        p.extend([0x65, 0xaa, 0, 0, 2]); // payload + 2 padding bytes
        let r = parse(&p).unwrap();
        assert_eq!(
            (r.payload_type, r.marker, r.sequence, r.timestamp),
            (96, true, 7, 9)
        );
        assert_eq!(r.payload, &[0x65, 0xaa, 0]);
        assert!(parse(&[0x40; 20]).is_none());
        assert!(parse(&[0x90, 96, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).is_none());
        let mut bad_pad = packet(96, false, 0, 0, &[1, 9]);
        bad_pad[0] |= 0x20;
        assert!(parse(&bad_pad).is_none());
    }

    #[test]
    fn sniffs_codec() {
        assert_eq!(sniff(&[0x40, 0x01, 0x0c]), Some(VideoCodec::H265));
        assert_eq!(sniff(&[0x62, 0x01, 0x93]), Some(VideoCodec::H265)); // FU
        assert_eq!(sniff(&[0x67, 0x64, 0x00]), Some(VideoCodec::H264));
        assert_eq!(sniff(&[0x7c, 0x85]), Some(VideoCodec::H264)); // FU-A
        assert_eq!(sniff(&[0x80, 0x01]), None);
    }

    #[test]
    fn h264_single_stap_and_fu() {
        let mut d = Depacketizer::new(Some(VideoCodec::H264));
        // STAP-A with SPS + PPS, then an IDR in three FU-A pieces, marker on the last.
        let mut stap = vec![0x18, 0, 3, 0x67, 1, 2, 0, 2, 0x68, 3];
        d.push(&packet(96, false, 10, 3000, &stap));
        d.push(&packet(96, false, 11, 3000, &[0x7c, 0x85, 0xa, 0xb]));
        d.push(&packet(96, false, 12, 3000, &[0x7c, 0x05, 0xc]));
        d.push(&packet(96, true, 13, 3000, &[0x7c, 0x45, 0xd]));
        d.push(&packet(96, true, 14, 6000, &[0x41, 0xee]));
        d.push(&packet(104, true, 15, 6000, &[0xff, 0xf1])); // audio: dropped
        let u = units(&mut d);
        assert_eq!(
            u,
            vec![
                vec![
                    0, 0, 0, 1, 0x67, 1, 2, 0, 0, 0, 1, 0x68, 3, 0, 0, 0, 1, 0x65, 0xa, 0xb, 0xc,
                    0xd
                ],
                vec![0, 0, 0, 1, 0x41, 0xee],
            ]
        );
        assert_eq!(d.stats.non_video, 1);
        // Truncated STAP is ignored entirely.
        stap.truncate(8);
        d.push(&packet(96, true, 16, 9000, &stap));
        assert!(units(&mut d).is_empty());
    }

    #[test]
    fn gap_drops_the_broken_fragment_and_timestamps_become_us() {
        let mut d = Depacketizer::new(None);
        d.push(&packet(96, false, 1, 90_000, &[0x7c, 0x85, 1]));
        d.push(&packet(96, true, 3, 90_000, &[0x7c, 0x45, 2])); // seq 2 lost
        d.push(&packet(96, true, 4, 93_600, &[0x41, 7]));
        d.push(&packet(96, true, 4, 93_600, &[0x41, 7])); // duplicate
        let u: Vec<_> = std::iter::from_fn(|| d.pop()).collect();
        assert_eq!(u.len(), 1);
        assert_eq!((u[0].pts_us, &u[0].data[4..]), (0, &[0x41, 7][..]));
        assert_eq!((d.stats.gaps, d.stats.discarded_fragments), (1, 2));
        d.push(&packet(96, true, 5, 97_200, &[0x41, 8]));
        assert_eq!(d.pop().map(|u| u.pts_us), Some(40_000));
    }

    #[test]
    fn timestamp_wrap_is_monotonic() {
        let mut d = Depacketizer::new(Some(VideoCodec::H264));
        d.push(&packet(96, true, 1, u32::MAX - 899, &[0x41, 1]));
        d.push(&packet(96, true, 2, 900, &[0x41, 2]));
        let ts: Vec<_> = std::iter::from_fn(|| d.pop()).map(|u| u.pts_us).collect();
        assert_eq!(ts, vec![0, 20_000]);
    }

    #[test]
    fn h265_fu_ap_and_headerless_continuation() {
        let mut d = Depacketizer::new(None);
        // AP with VPS + SPS.
        d.push(&packet(
            96,
            false,
            1,
            0,
            &[0x60, 0x01, 0, 3, 0x40, 0x01, 0xaa, 0, 3, 0x42, 0x01, 0xbb],
        ));
        // Standard FU for an IDR_W_RADL (type 19).
        d.push(&packet(96, false, 2, 0, &[0x62, 0x01, 0x80 | 19, 1, 2]));
        d.push(&packet(96, true, 3, 0, &[0x62, 0x01, 0x40 | 19, 3]));
        // EZVIZ headerless continuation: FU start, then a body without FU header, marker ends.
        d.push(&packet(96, false, 4, 3600, &[0x62, 0x01, 0x80 | 1, 9]));
        d.push(&packet(96, true, 5, 3600, &[0x62, 0x01, 0x10, 0x11]));
        let u = units(&mut d);
        assert_eq!(
            u[0],
            vec![
                0, 0, 0, 1, 0x40, 0x01, 0xaa, 0, 0, 0, 1, 0x42, 0x01, 0xbb, 0, 0, 0, 1, 0x26, 0x01,
                1, 2, 3
            ]
        );
        assert_eq!(u[1], vec![0, 0, 0, 1, 0x02, 0x01, 9, 0x10, 0x11]);
    }

    #[test]
    fn constant_timestamp_without_marker_cannot_grow_an_au_without_bound() {
        let mut d = Depacketizer::new(Some(VideoCodec::H264));
        let mut nal = vec![0x41];
        nal.extend(vec![0xcc; 1_000]);
        // 20 MiB of slices, one timestamp, no marker bit.
        for seq in 0..21_000u16 {
            d.push(&packet(96, false, seq, 5_000, &nal));
            assert!(
                d.au.len() <= 16 << 20,
                "pending AU grew to {} bytes",
                d.au.len()
            );
        }
        d.flush();
        assert!(
            std::iter::from_fn(|| d.pop()).all(|u| u.data.len() <= 16 << 20),
            "an oversized AU was emitted"
        );
        assert!(d.stats.discarded_aus > 0, "the dropped AU must be counted");
    }

    fn audio_pts(d: &mut Depacketizer) -> Vec<u64> {
        std::iter::from_fn(|| d.pop())
            .filter(|u| matches!(u.kind, UnitKind::Audio(_)))
            .map(|u| u.pts_us)
            .collect()
    }

    #[test]
    fn g711_follows_the_video_clock() {
        let mut d = Depacketizer::new(Some(VideoCodec::H264));
        let video = |d: &mut Depacketizer, seq, ts| d.push(&packet(96, true, seq, ts, &[0x41, 1]));
        // Before any video there is nothing to anchor to.
        d.push(&packet(8, false, 1, 70_000, &[0xd5; 160]));
        video(&mut d, 1, 500);
        video(&mut d, 2, 500 + 90_000);
        // Anchored to the last frame (1 s), then 20 ms per 160 samples, across the 32-bit wrap.
        let start = u32::MAX - 100;
        for i in 0..3 {
            let ts = start.wrapping_add(160 * i);
            d.push(&packet(8, false, 2, ts, &[0xd5; 160]));
        }
        assert_eq!(audio_pts(&mut d), [0, 1_000_000, 1_020_000, 1_040_000]);
        // A late packet steps back; then the camera restarts its audio timestamps: carries on.
        d.push(&packet(8, false, 5, 12, &[0xd5; 160]));
        d.push(&packet(8, false, 6, 7_000_000, &[0xd5; 160]));
        d.push(&packet(8, false, 7, 7_000_160, &[0xd5; 160]));
        assert_eq!(audio_pts(&mut d), [1_014_125, 1_014_125, 1_034_125]);
        assert_eq!(d.stats.non_video, 0);
    }

    #[test]
    fn g711_keeps_counting_while_video_stalls() {
        let mut d = Depacketizer::new(Some(VideoCodec::H264));
        let video = |d: &mut Depacketizer, seq, ts| d.push(&packet(96, true, seq, ts, &[0x41, 1]));
        video(&mut d, 1, 0);
        // 5 s of audio, one packet per second, with no video.
        for i in 0..=5 {
            d.push(&packet(8, false, 1, i * 8000, &[0xd5; 160]));
        }
        assert_eq!(audio_pts(&mut d)[4..], [4_000_000, 5_000_000]);
        // A 4 s gap in the audio does not take it back to the stalled video.
        d.push(&packet(8, false, 1, 9 * 8000, &[0xd5; 160]));
        d.push(&packet(8, false, 1, 10 * 8000, &[0xd5; 160]));
        assert_eq!(audio_pts(&mut d), [5_000_000, 6_000_000]);
        // Video is back but far from the audio: anchored again.
        video(&mut d, 2, 90_000);
        d.push(&packet(8, false, 1, 11 * 8000, &[0xd5; 160]));
        assert_eq!(audio_pts(&mut d), [1_000_000]);
    }
}
