//! VTM media chunks → §7.3 records: container detection, PS demux, per-AU decryption and the
//! [`AuSink`]. Shared by live view, SD playback and the owner test.
//!
//! Whether a stream is encrypted is decided from the stream itself, since the out-of-band
//! "IsEncrypt" session flag (docs §Crypto) is not part of the pure-protocol path: a parameter
//! set whose body is valid in clear (H.264 SPS `profile_idc`, H.265 VPS reserved `0xffff`)
//! means clear; one that becomes valid after decrypting in some header mode means encrypted
//! in that mode. Until one of those is seen video AUs are dropped (they precede the first
//! keyframe anyway).

use std::io::{self, Write};

use crate::audio_log::{AudioLog, DropReason};
use crate::crypto::{HeaderMode, StreamKey, start_codes};
use crate::imkh::{self, AudioCodec, IMKH_LEN, MediaHeader};
use crate::ps::{PsDemux, Unit, UnitKind};
use crate::rtp::Depacketizer;
use crate::sink::AuSink;

/// Container of the VTM media payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    Unknown,
    Ps,
    /// RTP, one packet per VTM media body ([`crate::rtp`]).
    Rtp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crypt {
    Pending,
    Clear,
    Encrypted(HeaderMode),
    /// Parameter sets seen, but valid neither in clear nor after decryption (wrong key?).
    Undecidable,
}

/// AUs inspected before giving up on the encryption decision.
const MAX_PENDING: u32 = 64;

const H264_PROFILES: [u8; 16] = [
    66, 77, 88, 100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135,
];

/// `Some(true)` if `au` holds an H.264 SPS or H.265 VPS whose body is valid in clear,
/// `Some(false)` if it holds one that is not, `None` if it holds none.
pub fn clear_param_set(au: &[u8]) -> Option<bool> {
    let mut seen = None;
    for (p, l) in start_codes(au) {
        let h = p + l;
        let b = &au[h..];
        if b.len() >= 4 && b[0] & 0x9f == 0x07 && b[0] & 0x60 != 0 {
            // H.264 SPS: profile_idc, then constraint flags with reserved_zero_2bits.
            if H264_PROFILES.contains(&b[1]) && b[2] & 0x03 == 0 {
                return Some(true);
            }
            seen = Some(false);
        } else if b.len() >= 6 && b[0] == 0x40 && b[1] == 0x01 {
            // H.265 VPS (type 32, layer 0, tid 1): vps_reserved_0xffff_16bits.
            if b[4] == 0xff && b[5] == 0xff {
                return Some(true);
            }
            seen = Some(false);
        }
    }
    seen
}

pub struct Pipeline<W: Write> {
    demux: PsDemux,
    rtp: Option<Depacketizer>,
    key: Option<StreamKey>,
    pub crypt: Crypt,
    pending: u32,
    /// A parameter set that is not valid in clear was seen. A camera that also encrypts the
    /// NAL headers shows none, so such a stream without the right key ends `Undecidable`.
    encrypted_seen: bool,
    pub container: Container,
    head: Vec<u8>,
    pub header: Option<MediaHeader>,
    pub raw_bytes: u64,
    pub dropped_pending: u64,
    pub sink: AuSink<W>,
    pub audio: AudioLog,
}

impl<W: Write> Pipeline<W> {
    /// `streamhead` is the decoded IMKH header from `STREAMINFO_RSP`, if any.
    pub fn new(out: W, streamhead: Option<&[u8]>, key: Option<StreamKey>) -> Self {
        let header = streamhead.and_then(imkh::parse);
        Self {
            demux: PsDemux::new(header.map(|h| h.video), header.map(|h| h.audio)),
            rtp: None,
            key,
            crypt: Crypt::Pending,
            pending: 0,
            encrypted_seen: false,
            container: Container::Unknown,
            head: Vec::new(),
            header,
            raw_bytes: 0,
            dropped_pending: 0,
            sink: AuSink::new(out),
            audio: AudioLog::stderr(),
        }
    }

    /// Feeds one VTM media body. For RTP each body must be exactly one packet, which is how
    /// the VTM client delivers them.
    pub fn push(&mut self, chunk: &[u8]) -> io::Result<()> {
        self.raw_bytes += chunk.len() as u64;
        match self.container {
            Container::Ps => self.demux.push(chunk),
            Container::Rtp => {
                if let Some(pt) = self.rtp.as_mut().and_then(|r| r.push(chunk)) {
                    self.audio.dropped(DropReason::RtpPayload(pt), 1);
                }
            }
            Container::Unknown => {
                self.head.extend_from_slice(chunk);
                if self.head.starts_with(&imkh::IMKH_MAGIC) {
                    if self.head.len() < IMKH_LEN {
                        return Ok(());
                    }
                    if let Some(h) = imkh::parse(&self.head) {
                        self.header = Some(h);
                        self.demux = PsDemux::new(Some(h.video), Some(h.audio));
                    }
                    self.head.drain(..IMKH_LEN);
                }
                if self.head.len() < 4 {
                    return Ok(());
                }
                let head = std::mem::take(&mut self.head);
                if crate::rtp::parse(&head).is_some() && !head.starts_with(&[0, 0, 1]) {
                    self.container = Container::Rtp;
                    self.audio.container("rtp", self.header.as_ref());
                    let mut r = Depacketizer::new(self.header.map(|h| h.video));
                    if let Some(pt) = r.push(&head) {
                        self.audio.dropped(DropReason::RtpPayload(pt), 1);
                    }
                    self.rtp = Some(r);
                    return self.drain();
                }
                self.container = Container::Ps;
                self.audio.container("ps", self.header.as_ref());
                self.demux.push(&head);
            }
        }
        self.drain()
    }

    fn next_unit(&mut self) -> Option<Unit> {
        match self.rtp.as_mut() {
            Some(r) => r.pop(),
            None => self.demux.pop(),
        }
    }

    pub fn rtp_stats(&self) -> Option<crate::rtp::Stats> {
        self.rtp.as_ref().map(|r| r.stats)
    }

    fn drain(&mut self) -> io::Result<()> {
        while let Some(mut u) = self.next_unit() {
            match u.kind {
                UnitKind::Video(_) => {
                    if !self.video(&mut u) {
                        self.dropped_pending += 1;
                        continue;
                    }
                }
                UnitKind::Audio(codec) => {
                    self.audio.seen(codec, u.wire_type);
                    if let Some(reason) = self.audio_drop(codec, u.wire_type) {
                        self.audio.dropped(reason, 1);
                        continue;
                    }
                    if let (AudioCodec::Aac, Crypt::Encrypted(_), Some(k)) =
                        (codec, self.crypt, &self.key)
                    {
                        k.decrypt_aac_au(&mut u.data);
                    }
                    self.audio.sent();
                }
            }
            self.sink.push(&u)?;
        }
        let private = std::mem::take(&mut self.demux.private);
        self.audio.dropped(DropReason::PrivateStream, private);
        Ok(())
    }

    /// Why an audio unit cannot be sent; `None` when it can.
    fn audio_drop(&self, codec: AudioCodec, wire_type: Option<u8>) -> Option<DropReason> {
        let reason = match codec {
            AudioCodec::None | AudioCodec::Other(_) => match (codec.imkh_id(), wire_type) {
                (0, Some(t)) => Some(DropReason::StreamType(t)),
                (id, _) => Some(DropReason::UnknownCodec(id)),
            },
            AudioCodec::Aac => match (self.crypt, &self.key) {
                (Crypt::Clear, _) | (Crypt::Encrypted(_), Some(_)) => None,
                (Crypt::Pending, _) if !self.encrypted_seen => Some(DropReason::AacUndecided),
                (_, None) => Some(DropReason::AacNoKey),
                (_, Some(_)) => Some(DropReason::AacWrongKey),
            },
            AudioCodec::Mulaw | AudioCodec::Alaw => None,
        };
        reason.or_else(|| (!self.sink.started()).then_some(DropReason::BeforeKeyframe))
    }

    /// Decrypts `u` in place if needed; false when it must be dropped.
    fn video(&mut self, u: &mut Unit) -> bool {
        if self.crypt == Crypt::Pending {
            self.decide(&u.data);
        }
        match (self.crypt, &self.key) {
            (Crypt::Clear, _) => true,
            (Crypt::Encrypted(m), Some(k)) => {
                k.decrypt_video_au(&mut u.data, m);
                true
            }
            _ => false,
        }
    }

    fn decide(&mut self, au: &[u8]) {
        let clear = clear_param_set(au);
        if clear == Some(true) {
            self.crypt = Crypt::Clear;
            return;
        }
        self.encrypted_seen |= clear == Some(false);
        if let Some(k) = &self.key {
            for m in [
                HeaderMode::Encrypted,
                HeaderMode::H265Clear,
                HeaderMode::H264Clear,
            ] {
                let mut c = au.to_vec();
                k.decrypt_video_au(&mut c, m);
                if clear_param_set(&c) == Some(true) {
                    self.crypt = Crypt::Encrypted(m);
                    return;
                }
            }
        }
        self.pending += 1;
        if self.pending >= MAX_PENDING {
            self.crypt = Crypt::Undecidable;
        }
    }

    /// Flushes the demuxer and writes the `End` record.
    pub fn finish(&mut self) -> io::Result<()> {
        match self.container {
            Container::Ps => self.demux.flush(),
            Container::Rtp => {
                if let Some(r) = self.rtp.as_mut() {
                    r.flush();
                }
            }
            Container::Unknown => {}
        }
        self.drain()?;
        self.sink.finish()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::framing::{RecordType, read_record};
    use crate::ps::synth::{pack, pes, psm};
    use crate::redact::Secret;

    const SPS: &[u8] = &[
        0, 0, 0, 1, 0x67, 100, 0, 31, 0xac, 0xd9, 0x40, 0x50, 0x05, 0xbb, 0x01, 0x10, 0, 0, 3, 0,
        0x10,
    ];
    const PPS: &[u8] = &[0, 0, 0, 1, 0x68, 0xeb, 0xe3, 0xcb, 0x22, 0xc0];

    pub(crate) fn idr() -> Vec<u8> {
        let mut au = SPS.to_vec();
        au.extend_from_slice(PPS);
        au.extend_from_slice(&[0, 0, 0, 1, 0x65]);
        au.extend((0..300u32).map(|i| (i * 7 % 251) as u8 | 1));
        au
    }

    pub(crate) fn p_frame() -> Vec<u8> {
        let mut au = vec![0, 0, 0, 1, 0x41];
        au.extend((0..200u32).map(|i| (i * 13 % 241) as u8 | 1));
        au
    }

    pub(crate) fn stream(aus: &[Vec<u8>]) -> Vec<u8> {
        let mut s = pack();
        s.extend(psm(&[(0x1b, 0xe0)]));
        for (i, au) in aus.iter().enumerate() {
            s.extend(pack());
            s.extend(pes(0xe0, Some(90_000 + 3600 * i as u64), au));
        }
        s
    }

    pub(crate) fn records(out: &[u8]) -> Vec<(RecordType, Vec<u8>)> {
        let mut r = out;
        let mut v = Vec::new();
        while let Some(rec) = read_record(&mut r, 1 << 24).unwrap() {
            v.push((RecordType::from_u8(rec.ty).unwrap(), rec.payload));
        }
        v
    }

    fn run(
        data: &[u8],
        key: Option<StreamKey>,
        chunk: usize,
    ) -> (Vec<(RecordType, Vec<u8>)>, Crypt, Container) {
        let mut p = Pipeline::new(Vec::new(), None, key);
        for c in data.chunks(chunk) {
            p.push(c).unwrap();
        }
        p.finish().unwrap();
        let (crypt, cont) = (p.crypt, p.container);
        (records(&p.sink.into_inner()), crypt, cont)
    }

    #[test]
    fn param_set_signature() {
        assert_eq!(clear_param_set(&idr()), Some(true));
        assert_eq!(clear_param_set(&p_frame()), None);
        assert_eq!(
            clear_param_set(&[0, 0, 1, 0x40, 0x01, 0x0c, 0x01, 0xff, 0xff, 0x01]),
            Some(true)
        );
        assert_eq!(
            clear_param_set(&[0, 0, 1, 0x67, 0x12, 0x34, 0x56]),
            Some(false)
        );
    }

    #[test]
    fn clear_stream_passes_through() {
        let aus = vec![idr(), p_frame(), p_frame()];
        let (recs, crypt, cont) = run(&stream(&aus), None, 97);
        assert_eq!((crypt, cont), (Crypt::Clear, Container::Ps));
        let video: Vec<_> = recs
            .iter()
            .filter(|r| r.0 == RecordType::H264)
            .map(|r| r.1.clone())
            .collect();
        assert_eq!(video, aus);
        assert_eq!(recs.first().map(|r| r.0), Some(RecordType::Config));
        assert_eq!(recs.last().map(|r| r.0), Some(RecordType::End));
    }

    #[test]
    fn encrypted_stream_is_detected_and_decrypted() {
        let key = || StreamKey::from_code(&Secret::new("ABCDEF"));
        for mode in [HeaderMode::Encrypted, HeaderMode::H264Clear] {
            let clear = vec![idr(), p_frame()];
            let enc: Vec<_> = clear
                .iter()
                .map(|a| {
                    let mut e = a.clone();
                    key().encrypt_video_au(&mut e, mode);
                    e
                })
                .collect();
            assert_ne!(clear_param_set(&enc[0]), Some(true));
            let mut data = b"IMKH".to_vec();
            data.extend([0u8; 36]);
            data.extend(stream(&enc));
            let (recs, crypt, _) = run(&data, Some(key()), 1000);
            assert_eq!(crypt, Crypt::Encrypted(mode));
            let video: Vec<_> = recs
                .iter()
                .filter(|r| r.0 == RecordType::H264)
                .map(|r| r.1.clone())
                .collect();
            assert_eq!(video, clear, "{mode:?}");
        }
        // Wrong or missing key: nothing is emitted but the End record.
        let mut e = idr();
        key().encrypt_video_au(&mut e, HeaderMode::Encrypted);
        let (recs, crypt, _) = run(&stream(&[e]), None, 1000);
        assert_eq!(crypt, Crypt::Pending);
        assert_eq!(recs.len(), 1);
    }

    #[test]
    fn ps_audio_becomes_record_types_4_5_6() {
        let cases = [
            (0x0f, RecordType::Aac, &[0xff, 0xf1, 0x60, 0x40, 0x03][..]),
            (0x91, RecordType::Mulaw, &[0xff; 160][..]),
            (0x90, RecordType::Alaw, &[0xd5; 160][..]),
        ];
        for (stream_type, ty, payload) in cases {
            let mut s = pack();
            s.extend(psm(&[(0x1b, 0xe0), (stream_type, 0xc0)]));
            s.extend(pes(0xe0, Some(90_000), &idr()));
            s.extend(pack());
            s.extend(pes(0xe0, Some(93_600), &p_frame()));
            s.extend(pes(0xc0, Some(95_400), payload));
            s.extend(pack());
            s.extend(pes(0xe0, Some(97_200), &p_frame()));
            let (recs, _, _) = run(&s, None, 61);
            let audio: Vec<_> = recs.iter().filter(|r| r.0 == ty).collect();
            assert_eq!(audio.len(), 1, "{ty:?}");
            assert_eq!(audio[0].1, payload, "{ty:?}");
        }
    }

    #[test]
    fn rtp_stream_is_depacketised_and_decrypted() {
        use crate::rtp::synth::{h264_au, packet};
        let key = || StreamKey::from_code(&Secret::new("ABCDEF"));
        let clear = vec![idr(), p_frame(), p_frame()];
        for k in [None, Some(HeaderMode::H264Clear)] {
            let mut seq = 65_530;
            let mut bodies = vec![packet(104, false, 1, 0, &[0xff, 0xf1])];
            for (i, au) in clear.iter().enumerate() {
                let mut a = au.clone();
                if let Some(m) = k {
                    key().encrypt_video_au(&mut a, m);
                }
                bodies.extend(h264_au(&a, &mut seq, 3600 * i as u32, 100));
            }
            let mut p = Pipeline::new(Vec::new(), None, k.map(|_| key()));
            for b in &bodies {
                p.push(b).unwrap();
            }
            p.finish().unwrap();
            assert_eq!(p.container, Container::Rtp);
            assert_eq!(p.crypt, k.map_or(Crypt::Clear, Crypt::Encrypted));
            let st = p.rtp_stats().unwrap();
            assert_eq!((st.non_video, st.gaps, st.discarded_fragments), (1, 0, 0));
            let recs = records(&p.sink.into_inner());
            let video: Vec<_> = recs
                .iter()
                .filter(|r| r.0 == RecordType::H264)
                .map(|r| r.1.clone())
                .collect();
            assert_eq!(video, clear, "{k:?}");
        }
    }
}
