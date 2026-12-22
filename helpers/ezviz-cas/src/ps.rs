//! Streaming MPEG-2 program stream (ISO/IEC 13818-1 §2.5) demuxer: bytes in, access units out.
//!
//! Handles pack headers, system headers, the program stream map, and PES packets for video
//! (0xE0..=0xEF), audio (0xC0..=0xDF) and private stream 1 (0xBD, only counted). A video access unit
//! ends when a PES with a different PTS starts, so output lags input by one frame. Audio PES
//! packets are emitted at once, one unit each, on the same µs clock as the video.

use std::collections::VecDeque;

use crate::imkh::{AudioCodec, VideoCodec};
use crate::nal;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitKind {
    Video(VideoCodec),
    Audio(AudioCodec),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Unit {
    pub kind: UnitKind,
    /// Microseconds since the first PTS of the stream (33-bit wrap removed).
    pub pts_us: u64,
    pub data: Vec<u8>,
    /// What the container calls an audio unit: its PSM stream type (PS) or payload type (RTP).
    /// `None` for video and for audio that the PSM does not list.
    pub wire_type: Option<u8>,
}

/// Turns 33-bit 90 kHz timestamps into a monotonic µs clock starting at 0.
#[derive(Default)]
struct Clock {
    first: Option<u64>,
    last: u64,
    ext: i64,
}

impl Clock {
    fn us(&mut self, pts90: u64) -> u64 {
        const WRAP: i64 = 1 << 33;
        match self.first {
            None => {
                self.first = Some(pts90);
                self.last = pts90;
                self.ext = 0;
            }
            Some(_) => {
                let mut d = pts90 as i64 - self.last as i64;
                if d > WRAP / 2 {
                    d -= WRAP;
                } else if d < -WRAP / 2 {
                    d += WRAP;
                }
                self.ext += d;
                self.last = pts90;
            }
        }
        (self.ext.max(0) as u64) * 100 / 9
    }
}

pub struct PsDemux {
    buf: Vec<u8>,
    stream_type: [u8; 256],
    video_hint: Option<VideoCodec>,
    audio_hint: Option<AudioCodec>,
    cur: Option<(Option<u64>, Vec<u8>)>,
    /// The pending AU passed `MAX_AU`: its remaining PES packets are dropped with it.
    au_overflow: bool,
    clock: Clock,
    last_us: u64,
    out: VecDeque<Unit>,
    /// Bytes skipped while resynchronising (diagnostics only).
    pub skipped: u64,
    /// Private stream 1 packets, which are not read.
    pub private: u64,
}

const MAX_BUF: usize = 8 << 20;

/// Largest video access unit built from PES packets sharing one PTS (or carrying none).
const MAX_AU: usize = 16 << 20;

impl PsDemux {
    /// `video`/`audio` come from the IMKH header when there is one; the PSM overrides them.
    pub fn new(video: Option<VideoCodec>, audio: Option<AudioCodec>) -> Self {
        Self {
            buf: Vec::new(),
            stream_type: [0; 256],
            video_hint: video,
            audio_hint: audio,
            cur: None,
            au_overflow: false,
            clock: Clock::default(),
            last_us: 0,
            out: VecDeque::new(),
            skipped: 0,
            private: 0,
        }
    }

    pub fn push(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
        self.parse(false);
        if self.buf.len() > MAX_BUF {
            // Unparsable garbage: drop it rather than grow without bound.
            self.skipped += self.buf.len() as u64;
            self.buf.clear();
        }
    }

    /// Emits the pending access unit; call at end of stream.
    pub fn flush(&mut self) {
        self.parse(true);
        self.finish_video();
    }

    pub fn pop(&mut self) -> Option<Unit> {
        self.out.pop_front()
    }

    fn video_codec(&self, id: u8, data: &[u8]) -> VideoCodec {
        match self.stream_type[id as usize] {
            0x1b => VideoCodec::H264,
            0x24 => VideoCodec::H265,
            _ => self
                .video_hint
                .or_else(|| nal::sniff(data))
                .unwrap_or(VideoCodec::H264),
        }
    }

    fn audio_codec(&self, id: u8) -> AudioCodec {
        match self.stream_type[id as usize] {
            0x0f => AudioCodec::Aac,
            // G.711: the IMKH header says which law; a header without audio must not drop it.
            0x90 => match self.audio_hint {
                Some(c @ (AudioCodec::Mulaw | AudioCodec::Alaw)) => c,
                _ => AudioCodec::Alaw,
            },
            0x91 => AudioCodec::Mulaw,
            _ => self.audio_hint.unwrap_or(AudioCodec::Other(0)),
        }
    }

    fn finish_video(&mut self) {
        if let Some((pts, data)) = self.cur.take() {
            if std::mem::take(&mut self.au_overflow) || data.is_empty() {
                return;
            }
            let pts_us = pts.map_or(self.last_us, |p| self.clock.us(p));
            self.last_us = pts_us;
            let codec = self.video_codec(0xe0, &data);
            self.out.push_back(Unit {
                kind: UnitKind::Video(codec),
                pts_us,
                data,
                wire_type: None,
            });
        }
    }

    fn parse(&mut self, eof: bool) {
        let mut buf = std::mem::take(&mut self.buf);
        let mut p = 0;
        loop {
            let b = &buf[p..];
            let Some(sc) = find_start(b) else {
                let keep = b.len().min(3);
                self.skipped += (b.len() - keep) as u64;
                p += b.len() - keep;
                break;
            };
            if sc > 0 {
                self.skipped += sc as u64;
                p += sc;
                continue;
            }
            if b.len() < 4 {
                break;
            }
            let id = b[3];
            let used = match id {
                0xba => pack_len(b),
                0xb9 => Some(4),
                0xbb..=0xff => self.pes_like(b, eof),
                // Slice/other start codes inside a stray elementary stream: skip the start code.
                _ => {
                    self.skipped += 3;
                    Some(3)
                }
            };
            match used {
                Some(n) => p += n,
                None => break,
            }
        }
        buf.drain(..p);
        self.buf = buf;
    }

    /// Handles a length-prefixed unit; `None` when it is not complete yet.
    fn pes_like(&mut self, b: &[u8], eof: bool) -> Option<usize> {
        if b.len() < 6 {
            return None;
        }
        let id = b[3];
        let len = u16::from_be_bytes([b[4], b[5]]) as usize;
        let total = if len == 0 && (0xe0..=0xef).contains(&id) {
            // Unbounded video PES: runs to the next pack header.
            match find_pack(&b[6..]) {
                Some(i) => 6 + i,
                None if eof => b.len(),
                None => return None,
            }
        } else {
            6 + len
        };
        if b.len() < total {
            return None;
        }
        let unit = &b[..total];
        match id {
            0xbc => self.parse_psm(unit),
            0xbd => self.private += 1,
            0xe0..=0xef => self.video_pes(unit),
            0xc0..=0xdf => self.audio_pes(unit),
            _ => {}
        }
        Some(total)
    }

    fn parse_psm(&mut self, u: &[u8]) {
        if u.len() < 12 {
            return;
        }
        let info = u16::from_be_bytes([u[8], u[9]]) as usize;
        let mut i = 10 + info;
        if u.len() < i + 2 {
            return;
        }
        let map_len = u16::from_be_bytes([u[i], u[i + 1]]) as usize;
        i += 2;
        let end = (i + map_len).min(u.len());
        while i + 4 <= end {
            let (st, es, es_info) = (
                u[i],
                u[i + 1],
                u16::from_be_bytes([u[i + 2], u[i + 3]]) as usize,
            );
            self.stream_type[es as usize] = st;
            i += 4 + es_info;
        }
    }

    fn video_pes(&mut self, u: &[u8]) {
        let Some((pts, payload)) = pes_payload(u) else {
            return;
        };
        match (&mut self.cur, pts) {
            (Some((cur_pts, data)), Some(p)) if *cur_pts == Some(p) => {
                append_au(data, payload, &mut self.au_overflow, &mut self.skipped)
            }
            (Some((_, data)), None) => {
                append_au(data, payload, &mut self.au_overflow, &mut self.skipped)
            }
            _ => {
                self.finish_video();
                // A video AU is emitted one frame late, but audio is emitted at once: read the
                // video PTS now so the clock starts at the first video frame, not the first audio.
                if let Some(p) = pts {
                    self.clock.us(p);
                }
                self.cur = Some((pts, payload.to_vec()));
            }
        }
    }

    fn audio_pes(&mut self, u: &[u8]) {
        let Some((pts, payload)) = pes_payload(u) else {
            return;
        };
        if payload.is_empty() {
            return;
        }
        let pts_us = pts.map_or(self.last_us, |p| self.clock.us(p));
        let kind = UnitKind::Audio(self.audio_codec(u[3]));
        self.out.push_back(Unit {
            kind,
            pts_us,
            data: payload.to_vec(),
            wire_type: Some(self.stream_type[usize::from(u[3])]).filter(|t| *t != 0),
        });
    }
}

/// Appends to the pending AU; past `MAX_AU` the AU is dropped (the rest of it with it).
fn append_au(data: &mut Vec<u8>, payload: &[u8], overflow: &mut bool, skipped: &mut u64) {
    if *overflow {
        *skipped += payload.len() as u64;
    } else if data.len() + payload.len() > MAX_AU {
        *skipped += (data.len() + payload.len()) as u64;
        *data = Vec::new();
        *overflow = true;
    } else {
        data.extend_from_slice(payload);
    }
}

fn find_start(b: &[u8]) -> Option<usize> {
    b.windows(3).position(|w| w == [0, 0, 1])
}

fn find_pack(b: &[u8]) -> Option<usize> {
    b.windows(4).position(|w| w == [0, 0, 1, 0xba])
}

fn pack_len(b: &[u8]) -> Option<usize> {
    if b.len() < 5 {
        return None;
    }
    let n = if b[4] & 0xc0 == 0x40 {
        if b.len() < 14 {
            return None;
        }
        14 + (b[13] & 7) as usize
    } else {
        12 // MPEG-1 pack header
    };
    (b.len() >= n).then_some(n)
}

fn read_ts(b: &[u8]) -> u64 {
    ((b[0] as u64 >> 1) & 0x07) << 30
        | (b[1] as u64) << 22
        | ((b[2] as u64) >> 1) << 15
        | (b[3] as u64) << 7
        | (b[4] as u64) >> 1
}

/// Returns (PTS, payload) of an MPEG-2 PES packet.
fn pes_payload(u: &[u8]) -> Option<(Option<u64>, &[u8])> {
    if u.len() < 9 || u[6] & 0xc0 != 0x80 {
        return None;
    }
    let flags = u[7];
    let start = 9 + u[8] as usize;
    if start > u.len() {
        return None;
    }
    let pts = (flags & 0x80 != 0 && u.len() >= 14).then(|| read_ts(&u[9..14]));
    Some((pts, &u[start..]))
}

#[cfg(test)]
pub(crate) mod synth {
    //! Builders for synthetic program streams used by the tests.

    pub fn pack() -> Vec<u8> {
        // MPEG-2 pack header with SCR 0, mux rate 1, 2 stuffing bytes.
        vec![
            0, 0, 1, 0xba, 0x44, 0, 4, 0, 4, 1, 0, 0, 3, 0xfa, 0xff, 0xff,
        ]
    }

    pub fn psm(entries: &[(u8, u8)]) -> Vec<u8> {
        let mut map = Vec::new();
        for &(st, es) in entries {
            map.extend_from_slice(&[st, es, 0, 0]);
        }
        let mut body = vec![0xe0, 0xff, 0, 0];
        body.extend_from_slice(&(map.len() as u16).to_be_bytes());
        body.extend_from_slice(&map);
        body.extend_from_slice(&[0, 0, 0, 0]); // CRC (not checked)
        let mut out = vec![0, 0, 1, 0xbc];
        out.extend_from_slice(&(body.len() as u16).to_be_bytes());
        out.extend_from_slice(&body);
        out
    }

    pub fn pes(id: u8, pts: Option<u64>, payload: &[u8]) -> Vec<u8> {
        let mut hdr = vec![0x80, 0, 0];
        if let Some(p) = pts {
            hdr[1] = 0x80;
            hdr[2] = 5;
            hdr.extend_from_slice(&[
                0x21 | (((p >> 30) & 7) as u8) << 1,
                (p >> 22) as u8,
                (((p >> 15) & 0x7f) as u8) << 1 | 1,
                (p >> 7) as u8,
                ((p & 0x7f) as u8) << 1 | 1,
            ]);
        }
        let len = hdr.len() + payload.len();
        let mut out = vec![0, 0, 1, id];
        out.extend_from_slice(&(len as u16).to_be_bytes());
        out.extend_from_slice(&hdr);
        out.extend_from_slice(payload);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::synth::*;
    use super::*;

    const IDR: &[u8] = &[
        0, 0, 0, 1, 0x67, 1, 0, 0, 0, 1, 0x68, 2, 0, 0, 0, 1, 0x65, 0xaa, 0xbb,
    ];
    const P: &[u8] = &[0, 0, 0, 1, 0x41, 0xcc];

    fn stream() -> Vec<u8> {
        let mut s = pack();
        s.extend(psm(&[(0x1b, 0xe0), (0x90, 0xc0)]));
        // Frame 1 split over two PES packets; only the first carries a PTS.
        s.extend(pes(0xe0, Some(90_000), &IDR[..8]));
        s.extend(pes(0xe0, None, &IDR[8..]));
        s.extend(pes(0xc0, Some(90_000), &[0xd5; 160]));
        s.extend(pack());
        s.extend(pes(0xe0, Some(93_600), P));
        s
    }

    fn drain(d: &mut PsDemux) -> Vec<Unit> {
        std::iter::from_fn(|| d.pop()).collect()
    }

    #[test]
    fn demuxes_video_aus_and_audio() {
        let mut d = PsDemux::new(None, None);
        d.push(&stream());
        d.flush();
        let u = drain(&mut d);
        assert_eq!(u.len(), 3);
        assert_eq!(u[0].kind, UnitKind::Audio(AudioCodec::Alaw));
        assert_eq!(
            u[1],
            Unit {
                kind: UnitKind::Video(VideoCodec::H264),
                pts_us: 0,
                data: IDR.to_vec(),
                wire_type: None,
            }
        );
        assert_eq!(u[2].pts_us, 40_000, "3600 ticks at 90 kHz");
        assert_eq!(u[2].data, P);
        assert_eq!(d.skipped, 0);
    }

    /// ADTS header for a 16 kHz mono AAC-LC frame, followed by a dummy body.
    const AAC_FRAME: &[u8] = &[0xff, 0xf1, 0x60, 0x40, 0x03, 0x1f, 0xfc, 1, 2, 3, 4];

    fn audio_units(
        psm_entries: &[(u8, u8)],
        hint: Option<AudioCodec>,
        payload: &[u8],
    ) -> Vec<Unit> {
        let mut s = pack();
        s.extend(psm(psm_entries));
        s.extend(pes(0xe0, Some(90_000), IDR));
        s.extend(pes(0xc0, Some(91_800), payload));
        s.extend(pack());
        s.extend(pes(0xe0, Some(93_600), P));
        let mut d = PsDemux::new(None, hint);
        d.push(&s);
        d.flush();
        drain(&mut d)
            .into_iter()
            .filter(|u| matches!(u.kind, UnitKind::Audio(_)))
            .collect()
    }

    #[test]
    fn ps_demux_keeps_audio() {
        // G.711 µ-law: stream type 0x90 with the IMKH header naming the law, or 0x91.
        for (entries, hint) in [
            (&[(0x1b, 0xe0), (0x90, 0xc0)], Some(AudioCodec::Mulaw)),
            (&[(0x1b, 0xe0), (0x91, 0xc0)], None),
        ] {
            let a = audio_units(entries, hint, &[0xff; 160]);
            assert_eq!(a.len(), 1);
            assert_eq!(a[0].kind, UnitKind::Audio(AudioCodec::Mulaw));
            assert_eq!(a[0].data, vec![0xff; 160]);
            // 1800 ticks at 90 kHz after the first video PTS: the same clock as video.
            assert_eq!(a[0].pts_us, 20_000);
        }
        // G.711 A-law: 0x90 with no hint, or a header that reports no audio.
        for hint in [None, Some(AudioCodec::None)] {
            let a = audio_units(&[(0x1b, 0xe0), (0x90, 0xc0)], hint, &[0xd5; 160]);
            assert_eq!(a.len(), 1);
            assert_eq!(a[0].kind, UnitKind::Audio(AudioCodec::Alaw));
        }
        // AAC (ADTS): stream type 0x0f, payload untouched.
        let a = audio_units(&[(0x1b, 0xe0), (0x0f, 0xc0)], None, AAC_FRAME);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].kind, UnitKind::Audio(AudioCodec::Aac));
        assert_eq!(a[0].data, AAC_FRAME);
        assert_eq!(a[0].pts_us, 20_000);
    }

    #[test]
    fn byte_by_byte_feed_gives_same_result() {
        let mut d = PsDemux::new(None, None);
        for b in stream() {
            d.push(&[b]);
        }
        d.flush();
        let u = drain(&mut d);
        assert_eq!(u.len(), 3);
        assert_eq!(u[1].data, IDR);
    }

    #[test]
    fn resyncs_after_garbage() {
        let mut s = vec![0x12, 0x34, 0x56, 0x00];
        s.extend(stream());
        let mut d = PsDemux::new(None, None);
        d.push(&s);
        d.flush();
        assert_eq!(drain(&mut d).len(), 3);
        assert_eq!(d.skipped, 4);
    }

    #[test]
    fn h265_from_psm_or_hint() {
        let h265 = [0, 0, 0, 1, 0x26, 1, 0xaf];
        let mut s = pack();
        s.extend(psm(&[(0x24, 0xe0)]));
        s.extend(pes(0xe0, Some(0), &h265));
        let mut d = PsDemux::new(None, None);
        d.push(&s);
        d.flush();
        assert_eq!(d.pop().unwrap().kind, UnitKind::Video(VideoCodec::H265));

        let mut s = pack();
        s.extend(pes(0xe0, Some(0), &h265));
        let mut d = PsDemux::new(Some(VideoCodec::H265), None);
        d.push(&s);
        d.flush();
        assert_eq!(d.pop().unwrap().kind, UnitKind::Video(VideoCodec::H265));
    }

    #[test]
    fn pts_wrap_stays_monotonic() {
        let mut c = Clock::default();
        assert_eq!(c.us((1 << 33) - 900), 0);
        assert_eq!(c.us(2700), 40_000);
    }

    /// Feeds ~20 MiB into one access unit; the pending AU must never pass 16 MiB.
    fn assert_au_stays_bounded(first_pts: Option<u64>, follow_pts: Option<u64>) {
        let mut d = PsDemux::new(Some(VideoCodec::H264), None);
        let chunk = vec![0xaa; 60_000];
        d.push(&pack());
        d.push(&pes(0xe0, first_pts, &chunk));
        for _ in 0..340 {
            d.push(&pes(0xe0, follow_pts, &chunk));
            let pending = d.cur.as_ref().map_or(0, |(_, data)| data.len());
            assert!(pending <= 16 << 20, "pending AU grew to {pending} bytes");
        }
        d.flush();
        let emitted = drain(&mut d);
        assert!(
            emitted.iter().all(|u| u.data.len() <= 16 << 20),
            "an oversized AU was emitted"
        );
        assert!(d.skipped > 0, "the dropped bytes must be counted");
    }

    #[test]
    fn same_pts_pes_cannot_grow_an_au_without_bound() {
        assert_au_stays_bounded(Some(90_000), Some(90_000));
    }

    #[test]
    fn pes_without_pts_cannot_grow_an_au_without_bound() {
        assert_au_stays_bounded(Some(90_000), None);
    }
}
