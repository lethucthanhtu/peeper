//! Platform-neutral pipe/record format (bridge protocol §7.3).
//!
//! Records are `[u32 len LE][u8 type][u64 pts_us LE][payload]` where `len` counts the type,
//! the timestamp and the payload. Video records carry one Annex B access unit and become the
//! same [`AccessUnit`] the RTSP demux produces. Codec config records carry parameter sets;
//! they are put in front of a keyframe that arrives without its own. Audio records (AAC in
//! ADTS, G.711 µ-law and A-law) go to the tile's audio tap and the recorder (ADR-0015).

use std::io;
use std::sync::mpsc::{SyncSender, TrySendError};
use std::time::Duration;

use camdeck_core::caps::Codec;
use camdeck_core::error::MediaError;
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::audio_types::{AudioCodec, AudioPacket};
use crate::demux::{AccessUnit, IdrGate, Tap, nal_units};

/// The largest `len` a record may announce. A bigger value is a corrupt stream.
pub(crate) const MAX_RECORD: usize = 8 * 1024 * 1024;

/// Type (1) + timestamp (8).
pub(crate) const RECORD_HEADER: usize = 9;

pub(crate) const T_H264: u8 = 1;
pub(crate) const T_H265: u8 = 2;
pub(crate) const T_CONFIG: u8 = 3;
pub(crate) const T_AAC: u8 = 4;
pub(crate) const T_MULAW: u8 = 5;
pub(crate) const T_ALAW: u8 = 6;
pub(crate) const T_END: u8 = 255;

/// One parsed record.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Record {
    Video {
        codec: Codec,
        pts_us: u64,
        data: Vec<u8>,
    },
    Config(Vec<u8>),
    Audio(AudioPacket),
    /// Record types this version does not know.
    Skipped,
    End,
}

// Only the Windows pipe reader inspects the payloads.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug)]
pub(crate) enum ReadError {
    /// The stream ended inside a record.
    Truncated,
    /// `len` is smaller than the type and timestamp.
    TooShort(usize),
    /// `len` is above [`MAX_RECORD`].
    Oversize(usize),
    Io(io::Error),
}

/// Reads the next record; `None` is a clean EOF on a record boundary.
pub(crate) async fn read_record<R: AsyncRead + Unpin>(
    r: &mut R,
) -> Result<Option<Record>, ReadError> {
    let mut len = [0u8; 4];
    let mut got = 0;
    while got < len.len() {
        let n = r.read(&mut len[got..]).await.map_err(ReadError::Io)?;
        if n == 0 {
            return if got == 0 {
                Ok(None)
            } else {
                Err(ReadError::Truncated)
            };
        }
        got += n;
    }
    let len = u32::from_le_bytes(len) as usize;
    if len < RECORD_HEADER {
        return Err(ReadError::TooShort(len));
    }
    if len > MAX_RECORD {
        return Err(ReadError::Oversize(len));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).await.map_err(|e| {
        if e.kind() == io::ErrorKind::UnexpectedEof {
            ReadError::Truncated
        } else {
            ReadError::Io(e)
        }
    })?;
    let ty = body[0];
    let mut pts = [0u8; 8];
    pts.copy_from_slice(&body[1..RECORD_HEADER]);
    let pts_us = u64::from_le_bytes(pts);
    body.drain(..RECORD_HEADER);
    Ok(Some(match ty {
        T_H264 => Record::Video {
            codec: Codec::H264,
            pts_us,
            data: body,
        },
        T_H265 => Record::Video {
            codec: Codec::H265,
            pts_us,
            data: body,
        },
        T_CONFIG => Record::Config(body),
        T_AAC | T_MULAW | T_ALAW => Record::Audio(AudioPacket {
            codec: match ty {
                T_AAC => AudioCodec::Aac,
                T_MULAW => AudioCodec::Mulaw,
                _ => AudioCodec::Alaw,
            },
            data: body,
            pts_us: i64::try_from(pts_us).ok(),
        }),
        T_END => Record::End,
        _ => Record::Skipped,
    }))
}

/// Turns video records into [`AccessUnit`]s and keeps the last codec config.
#[derive(Default)]
pub(crate) struct Assembler {
    codec: Option<Codec>,
    /// Annex B parameter sets from the last config record.
    config: Vec<u8>,
    /// Picture size of the current parameter sets, `0` when unknown.
    w: u32,
    h: u32,
}

impl Assembler {
    pub fn config(&mut self, data: Vec<u8>) {
        // Only an Annex B buffer with at least one NAL unit is usable.
        if nal_units(&data).next().is_some() {
            self.config = data;
            self.w = 0;
            self.h = 0;
        }
    }

    pub fn video(
        &mut self,
        codec: Codec,
        pts_us: u64,
        data: Vec<u8>,
    ) -> Result<AccessUnit, MediaError> {
        match self.codec {
            None => self.codec = Some(codec),
            Some(c) if c != codec => {
                return Err(MediaError::Decoder("pipe: codec changed mid-stream".into()));
            }
            Some(_) => {}
        }
        let (is_key, has_sps) = scan(codec, &data);
        let dims = if has_sps {
            sps_dims(codec, &data)
        } else if self.w == 0 {
            sps_dims(codec, &self.config)
        } else {
            None
        };
        if let Some((w, h)) = dims {
            (self.w, self.h) = (w, h);
        }
        let data = if is_key && !has_sps && !self.config.is_empty() {
            let mut merged = Vec::with_capacity(self.config.len() + data.len());
            merged.extend_from_slice(&self.config);
            merged.extend_from_slice(&data);
            merged
        } else {
            data
        };
        Ok(AccessUnit {
            data,
            is_key,
            w: self.w,
            h: self.h,
            pts_us: i64::try_from(pts_us).ok(),
        })
    }
}

/// How long each phase of a pipe source waits.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// For the first client.
    pub first_connect: Duration,
    /// For a respawned client after an EOF without an end record.
    pub reconnect: Duration,
    /// A connected client that sends nothing for this long is treated as gone for good.
    pub stall: Duration,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            first_connect: Duration::from_secs(15),
            reconnect: Duration::from_secs(10),
            stall: Duration::from_secs(30),
        }
    }
}

/// What to do after a record.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Continue,
    /// The stream is over (end record, or the consumer hung up).
    Done,
}

/// Feeds parsed records to the decoder queue: assembles access units, gates them on a
/// keyframe after a drop or a reconnect, and counts skips and drops through the [`Tap`].
pub(crate) struct Feed<F> {
    start: Option<F>,
    sender: Option<SyncSender<AccessUnit>>,
    asm: Assembler,
    gate: IdrGate,
}

impl<F> Feed<F>
where
    F: FnOnce(Codec) -> Result<SyncSender<AccessUnit>, MediaError>,
{
    /// `start` runs once, with the codec of the first video record, and returns the queue
    /// towards the decoder.
    pub fn new(start: F) -> Self {
        Feed {
            start: Some(start),
            sender: None,
            asm: Assembler::default(),
            gate: IdrGate::default(),
        }
    }

    /// A respawned helper restarts the stream; whatever it sends before its first keyframe
    /// cannot be decoded against the old references.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn reconnected(&mut self) {
        self.gate.on_queue_full();
    }

    pub fn record(&mut self, rec: Record, tap: &dyn Tap) -> Result<Step, MediaError> {
        match rec {
            Record::End => return Ok(Step::Done),
            Record::Skipped => {}
            Record::Config(data) => self.asm.config(data),
            Record::Audio(pkt) => tap.tap_audio(pkt),
            Record::Video {
                codec,
                pts_us,
                data,
            } => {
                if self.sender.is_none()
                    && let Some(f) = self.start.take()
                {
                    self.sender = Some(f(codec)?);
                }
                let Some(tx) = self.sender.as_ref() else {
                    return Ok(Step::Done);
                };
                let au = self.asm.video(codec, pts_us, data)?;
                tap.tap(codec, &au);
                if !self.gate.admit(au.is_key) {
                    tap.on_skip();
                    return Ok(Step::Continue);
                }
                match tx.try_send(au) {
                    Ok(()) => {}
                    Err(TrySendError::Full(_)) => {
                        self.gate.on_queue_full();
                        tap.on_drop();
                    }
                    Err(TrySendError::Disconnected(_)) => return Ok(Step::Done),
                }
            }
        }
        Ok(Step::Continue)
    }
}

/// Reads records from one in-process connection until the stream ends (mobile, ADR-0042: the
/// bridge runs as a task and writes into a `tokio::io::duplex`, so there is no respawn
/// window). `Ok` means the stream ended: an end record, EOF, a silent writer (`stall`), the
/// decoder hanging up or `tap.is_closed()`. `Err` is a corrupt stream or a failure of `start`.
pub async fn pump_reader<R, F>(
    reader: &mut R,
    stall: Duration,
    tap: &dyn Tap,
    start: F,
) -> Result<(), MediaError>
where
    R: AsyncRead + Unpin,
    F: FnOnce(Codec) -> Result<SyncSender<AccessUnit>, MediaError>,
{
    let mut feed = Feed::new(start);
    loop {
        if tap.is_closed() {
            return Ok(());
        }
        let rec = match tokio::time::timeout(stall, read_record(reader)).await {
            Ok(r) => r,
            Err(_) => {
                tracing::warn!("pipe: writer went silent; ending the stream");
                return Ok(());
            }
        };
        match rec {
            Ok(Some(rec)) => {
                if feed.record(rec, tap)? == Step::Done {
                    return Ok(());
                }
            }
            Ok(None) | Err(ReadError::Truncated) => return Ok(()),
            Err(ReadError::Io(e)) => {
                tracing::debug!("pipe: read ended: {e}");
                return Ok(());
            }
            Err(ReadError::TooShort(_) | ReadError::Oversize(_)) => {
                return Err(MediaError::InvalidData);
            }
        }
    }
}

/// `(has a random access point NAL, has an SPS)` of an Annex B buffer.
fn scan(codec: Codec, data: &[u8]) -> (bool, bool) {
    let (mut key, mut sps) = (false, false);
    for nal in nal_units(data) {
        match codec {
            Codec::H264 => match nal[0] & 0x1F {
                5 => key = true,
                7 => sps = true,
                _ => {}
            },
            Codec::H265 => match (nal[0] >> 1) & 0x3F {
                16..=21 => key = true,
                33 => sps = true,
                _ => {}
            },
        }
    }
    (key, sps)
}

/// Picture size from the first SPS in an Annex B buffer.
pub(crate) fn sps_dims(codec: Codec, data: &[u8]) -> Option<(u32, u32)> {
    nal_units(data).find_map(|nal| match codec {
        Codec::H264 if nal[0] & 0x1F == 7 => h264_sps_dims(nal),
        Codec::H265 if (nal[0] >> 1) & 0x3F == 33 => h265_sps_dims(nal),
        _ => None,
    })
}

/// MSB-first bit reader over an RBSP.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<u32> {
        let byte = *self.data.get(self.pos / 8)?;
        let bit = (byte >> (7 - self.pos % 8)) & 1;
        self.pos += 1;
        Some(u32::from(bit))
    }

    fn u(&mut self, n: u32) -> Option<u32> {
        let mut v = 0u64;
        for _ in 0..n {
            v = v << 1 | u64::from(self.bit()?);
        }
        u32::try_from(v).ok()
    }

    fn skip(&mut self, n: usize) -> Option<()> {
        self.pos += n;
        (self.pos <= self.data.len() * 8).then_some(())
    }

    /// Unsigned Exp-Golomb.
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        let rest = self.u(zeros)?;
        u32::try_from((1u64 << zeros) - 1 + u64::from(rest)).ok()
    }

    /// Signed Exp-Golomb.
    fn se(&mut self) -> Option<i32> {
        let k = i64::from(self.ue()?);
        let v = if k % 2 == 1 { (k + 1) / 2 } else { -(k / 2) };
        i32::try_from(v).ok()
    }
}

/// Drops the emulation prevention bytes (`00 00 03`) of a NAL payload.
fn unescape(nal: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(nal.len());
    let mut zeros = 0;
    for &b in nal {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        out.push(b);
    }
    out
}

/// Plausible picture sizes only; a bad parse must not reach the decoder as a huge texture.
fn plausible(w: u64, h: u64) -> Option<(u32, u32)> {
    ((1..=16384).contains(&w) && (1..=16384).contains(&h)).then_some((w as u32, h as u32))
}

/// `(SubWidthC, SubHeightC)` for a chroma array type.
fn chroma_units(chroma_array_type: u32) -> (u64, u64) {
    match chroma_array_type {
        1 => (2, 2),
        2 => (2, 1),
        _ => (1, 1),
    }
}

fn skip_scaling_list(b: &mut Bits<'_>, size: usize) -> Option<()> {
    let (mut last, mut next) = (8i32, 8i32);
    for _ in 0..size {
        if next != 0 {
            next = (last + b.se()? + 256).rem_euclid(256);
        }
        if next != 0 {
            last = next;
        }
    }
    Some(())
}

/// Coded size minus the cropping window, from an H.264 SPS NAL unit (header byte included).
fn h264_sps_dims(nal: &[u8]) -> Option<(u32, u32)> {
    let rbsp = unescape(nal.get(1..)?);
    let mut b = Bits {
        data: &rbsp,
        pos: 0,
    };
    let profile = b.u(8)?;
    b.skip(16)?; // constraint flags, level_idc
    b.ue()?; // seq_parameter_set_id
    let (mut chroma, mut separate) = (1, false);
    if [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135].contains(&profile) {
        chroma = b.ue()?;
        if chroma == 3 {
            separate = b.bit()? == 1;
        }
        b.ue()?; // bit_depth_luma_minus8
        b.ue()?; // bit_depth_chroma_minus8
        b.bit()?; // qpprime_y_zero_transform_bypass_flag
        if b.bit()? == 1 {
            for i in 0..if chroma == 3 { 12 } else { 8 } {
                if b.bit()? == 1 {
                    skip_scaling_list(&mut b, if i < 6 { 16 } else { 64 })?;
                }
            }
        }
    }
    b.ue()?; // log2_max_frame_num_minus4
    match b.ue()? {
        0 => {
            b.ue()?; // log2_max_pic_order_cnt_lsb_minus4
        }
        1 => {
            b.bit()?;
            b.se()?;
            b.se()?;
            for _ in 0..b.ue()?.min(255) {
                b.se()?;
            }
        }
        _ => {}
    }
    b.ue()?; // max_num_ref_frames
    b.bit()?; // gaps_in_frame_num_value_allowed_flag
    let width_mbs = u64::from(b.ue()?) + 1;
    let height_map_units = u64::from(b.ue()?) + 1;
    let frame_mbs_only = u64::from(b.bit()?);
    if frame_mbs_only == 0 {
        b.bit()?; // mb_adaptive_frame_field_flag
    }
    b.bit()?; // direct_8x8_inference_flag
    let mut crop = [0u64; 4]; // left, right, top, bottom
    if b.bit()? == 1 {
        for c in &mut crop {
            *c = u64::from(b.ue()?);
        }
    }
    let (sub_w, sub_h) = chroma_units(if separate { 0 } else { chroma });
    let unit_y = sub_h * (2 - frame_mbs_only);
    let w = (width_mbs * 16).checked_sub(sub_w * (crop[0] + crop[1]))?;
    let h =
        (height_map_units * 16 * (2 - frame_mbs_only)).checked_sub(unit_y * (crop[2] + crop[3]))?;
    plausible(w, h)
}

/// Coded size minus the conformance window, from an H.265 SPS NAL unit (2-byte header).
fn h265_sps_dims(nal: &[u8]) -> Option<(u32, u32)> {
    let rbsp = unescape(nal.get(2..)?);
    let mut b = Bits {
        data: &rbsp,
        pos: 0,
    };
    b.skip(4)?; // sps_video_parameter_set_id
    let max_sub_layers_minus1 = b.u(3)? as usize;
    b.skip(1)?; // sps_temporal_id_nesting_flag
    b.skip(96)?; // general profile_tier_level
    let mut sub = [(false, false); 8];
    for s in sub.iter_mut().take(max_sub_layers_minus1) {
        *s = (b.bit()? == 1, b.bit()? == 1);
    }
    if max_sub_layers_minus1 > 0 {
        b.skip(2 * (8 - max_sub_layers_minus1))?;
    }
    for &(profile_present, level_present) in sub.iter().take(max_sub_layers_minus1) {
        if profile_present {
            b.skip(88)?;
        }
        if level_present {
            b.skip(8)?;
        }
    }
    b.ue()?; // sps_seq_parameter_set_id
    let chroma = b.ue()?;
    let separate = chroma == 3 && b.bit()? == 1;
    let width = u64::from(b.ue()?);
    let height = u64::from(b.ue()?);
    let mut crop = [0u64; 4];
    if b.bit()? == 1 {
        for c in &mut crop {
            *c = u64::from(b.ue()?);
        }
    }
    let (sub_w, sub_h) = chroma_units(if separate { 0 } else { chroma });
    let w = width.checked_sub(sub_w * (crop[0] + crop[1]))?;
    let h = height.checked_sub(sub_h * (crop[2] + crop[3]))?;
    plausible(w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    fn rec(ty: u8, pts: u64, payload: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&((RECORD_HEADER + payload.len()) as u32).to_le_bytes());
        v.push(ty);
        v.extend_from_slice(&pts.to_le_bytes());
        v.extend_from_slice(payload);
        v
    }

    // 1280x720 High profile SPS and a PPS, from a fixture encode.
    const H264_SPS: &str = "67640c1fac18d00a00b760203c2211a8";
    const H264_PPS: &str = "68ee3c80";
    const H265_VPS: &str = "40010c01ffff016000000300900000030000030096970240";
    const H265_SPS: &str = "420101016000000300900000030000030096a001402005a165974a4211917f430101000003000100000300196005de510000b71b00003d0901";
    const H265_PPS: &str = "4401c1adf03324";

    fn annex_b(nals: &[&str]) -> Vec<u8> {
        let mut v = Vec::new();
        for n in nals {
            v.extend_from_slice(&[0, 0, 0, 1]);
            v.extend_from_slice(&hex(n));
        }
        v
    }

    fn h264_config() -> Vec<u8> {
        annex_b(&[H264_SPS, H264_PPS])
    }

    fn h264_idr() -> Vec<u8> {
        annex_b(&["65888400"])
    }

    fn h264_p(n: u8) -> Vec<u8> {
        annex_b(&[&format!("419a{n:02x}")])
    }

    // ---- record parser ----

    async fn parse(bytes: &[u8]) -> Result<Option<Record>, ReadError> {
        let mut r = bytes;
        read_record(&mut r).await
    }

    #[tokio::test]
    async fn parses_a_video_record() {
        let au = h264_idr();
        let got = parse(&rec(1, 42, &au)).await.unwrap().unwrap();
        assert_eq!(
            got,
            Record::Video {
                codec: Codec::H264,
                pts_us: 42,
                data: au
            }
        );
    }

    #[tokio::test]
    async fn parses_h265_config_audio_and_end() {
        let au = annex_b(&["2601af"]);
        assert_eq!(
            parse(&rec(2, 0, &au)).await.unwrap().unwrap(),
            Record::Video {
                codec: Codec::H265,
                pts_us: 0,
                data: au
            }
        );
        assert_eq!(
            parse(&rec(3, 0, &[1, 2])).await.unwrap().unwrap(),
            Record::Config(vec![1, 2])
        );
        for (ty, codec) in [
            (4, AudioCodec::Aac),
            (5, AudioCodec::Mulaw),
            (6, AudioCodec::Alaw),
        ] {
            assert_eq!(
                parse(&rec(ty, 41_000, &[9; 5])).await.unwrap().unwrap(),
                Record::Audio(AudioPacket {
                    codec,
                    data: vec![9; 5],
                    pts_us: Some(41_000),
                })
            );
        }
        assert_eq!(
            parse(&rec(77, 0, &[9; 5])).await.unwrap().unwrap(),
            Record::Skipped
        );
        assert_eq!(
            parse(&rec(255, 0, &[])).await.unwrap().unwrap(),
            Record::End
        );
    }

    #[tokio::test]
    async fn reads_consecutive_records_then_clean_eof() {
        let mut bytes = rec(3, 0, &[1]);
        bytes.extend(rec(255, 1, &[]));
        let mut r = &bytes[..];
        assert_eq!(
            read_record(&mut r).await.unwrap().unwrap(),
            Record::Config(vec![1])
        );
        assert_eq!(read_record(&mut r).await.unwrap().unwrap(), Record::End);
        assert!(read_record(&mut r).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn truncated_records_are_reported() {
        let full = rec(1, 0, &h264_idr());
        // Inside the length prefix, inside the header, inside the payload.
        for cut in [2, 6, full.len() - 1] {
            assert!(
                matches!(parse(&full[..cut]).await, Err(ReadError::Truncated)),
                "cut at {cut}"
            );
        }
    }

    #[tokio::test]
    async fn oversize_and_too_short_lengths_are_rejected() {
        let over = ((MAX_RECORD + 1) as u32).to_le_bytes();
        assert!(matches!(parse(&over).await, Err(ReadError::Oversize(_))));
        let max = (MAX_RECORD as u32).to_le_bytes();
        // Exactly the limit is accepted by the length check (the body is then truncated).
        assert!(matches!(parse(&max).await, Err(ReadError::Truncated)));
        let short = 8u32.to_le_bytes();
        assert!(matches!(parse(&short).await, Err(ReadError::TooShort(8))));
    }

    // ---- assembler and SPS ----

    #[test]
    fn config_is_prepended_to_a_bare_keyframe() {
        let mut a = Assembler::default();
        a.config(h264_config());
        let au = a.video(Codec::H264, 1_000, h264_idr()).unwrap();
        assert!(au.is_key);
        assert_eq!((au.w, au.h), (1280, 720));
        assert_eq!(au.pts_us, Some(1_000));
        let mut want = h264_config();
        want.extend(h264_idr());
        assert_eq!(au.data, want);
        // A delta frame is passed through untouched.
        let p = a.video(Codec::H264, 41_000, h264_p(1)).unwrap();
        assert!(!p.is_key);
        assert_eq!(p.data, h264_p(1));
        assert_eq!((p.w, p.h), (1280, 720));
        assert_eq!(p.pts_us, Some(41_000));
    }

    #[test]
    fn keyframe_with_its_own_sps_is_not_merged() {
        let mut a = Assembler::default();
        a.config(annex_b(&["6742c01e", "68ce"]));
        let mut own = h264_config();
        own.extend(h264_idr());
        let au = a.video(Codec::H264, 0, own.clone()).unwrap();
        assert_eq!(au.data, own);
        assert_eq!((au.w, au.h), (1280, 720));
    }

    #[test]
    fn keyframe_without_any_config_is_passed_on() {
        let mut a = Assembler::default();
        let au = a.video(Codec::H264, 0, h264_idr()).unwrap();
        assert!(au.is_key);
        assert_eq!((au.w, au.h), (0, 0));
        assert_eq!(au.data, h264_idr());
    }

    #[test]
    fn h265_keyframe_merges_config_and_reads_dimensions() {
        let mut a = Assembler::default();
        a.config(annex_b(&[H265_VPS, H265_SPS, H265_PPS]));
        let idr = annex_b(&["2601af08"]); // IDR_W_RADL
        let au = a.video(Codec::H265, 0, idr.clone()).unwrap();
        assert!(au.is_key);
        assert_eq!((au.w, au.h), (2560, 1440));
        assert!(au.data.len() > idr.len());
        assert!(au.data.ends_with(&idr));
        let trail = a.video(Codec::H265, 40_000, annex_b(&["0201d0"])).unwrap(); // TRAIL_R
        assert!(!trail.is_key);
    }

    #[test]
    fn a_codec_change_is_an_error() {
        let mut a = Assembler::default();
        a.video(Codec::H264, 0, h264_idr()).unwrap();
        assert!(a.video(Codec::H265, 40_000, annex_b(&["2601af"])).is_err());
    }

    #[test]
    fn sps_dimensions() {
        assert_eq!(
            sps_dims(Codec::H264, &annex_b(&[H264_SPS])),
            Some((1280, 720))
        );
        assert_eq!(
            sps_dims(Codec::H265, &annex_b(&[H265_VPS, H265_SPS])),
            Some((2560, 1440))
        );
        // Garbage and truncated SPS give nothing rather than a wrong size.
        assert_eq!(sps_dims(Codec::H264, &annex_b(&["67640c"])), None);
        assert_eq!(sps_dims(Codec::H265, &annex_b(&["420101"])), None);
        assert_eq!(sps_dims(Codec::H264, &annex_b(&["65888400"])), None);
    }

    // ---- in-process pump ----

    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
    use std::sync::mpsc::{Receiver, sync_channel};

    use tokio::io::{AsyncWriteExt, duplex};

    #[derive(Default)]
    struct Count {
        closed: AtomicBool,
        skips: AtomicU32,
        drops: AtomicU32,
        taps: AtomicU32,
        audio: AtomicU32,
    }

    impl Tap for Count {
        fn is_closed(&self) -> bool {
            self.closed.load(Relaxed)
        }
        fn tap(&self, _: Codec, _: &AccessUnit) {
            self.taps.fetch_add(1, Relaxed);
        }
        fn tap_audio(&self, _: AudioPacket) {
            self.audio.fetch_add(1, Relaxed);
        }
        fn on_skip(&self) {
            self.skips.fetch_add(1, Relaxed);
        }
        fn on_drop(&self) {
            self.drops.fetch_add(1, Relaxed);
        }
    }

    fn queue(depth: usize) -> (SyncSender<AccessUnit>, Receiver<AccessUnit>) {
        sync_channel(depth)
    }

    /// Runs the pump over `bytes`, closing the writer afterwards (a clean EOF).
    async fn run(
        bytes: Vec<u8>,
        depth: usize,
        tap: &Count,
    ) -> (Result<(), MediaError>, Receiver<AccessUnit>) {
        let (tx, rx) = queue(depth);
        let (mut w, mut r) = duplex(64 * 1024);
        w.write_all(&bytes).await.unwrap();
        drop(w);
        let res = pump_reader(&mut r, Duration::from_secs(5), tap, move |_| Ok(tx)).await;
        (res, rx)
    }

    #[tokio::test]
    async fn pump_reader_delivers_access_units_with_config_and_pts() {
        let mut bytes = rec(T_CONFIG, 0, &h264_config());
        bytes.extend(rec(T_H264, 1_000, &h264_idr()));
        bytes.extend(rec(T_H264, 41_000, &h264_p(1)));
        bytes.extend(rec(T_AAC, 5, &[1, 2, 3]));
        bytes.extend(rec(T_END, 0, &[]));
        let tap = Count::default();
        let (res, rx) = run(bytes, 8, &tap).await;
        res.unwrap();
        let key = rx.try_recv().unwrap();
        assert!(key.is_key);
        assert_eq!((key.w, key.h), (1280, 720));
        assert_eq!(key.pts_us, Some(1_000));
        // The keyframe arrived without parameter sets; the config went in front of it.
        assert!(key.data.starts_with(&h264_config()));
        let p = rx.try_recv().unwrap();
        assert!(!p.is_key);
        assert_eq!(p.pts_us, Some(41_000));
        assert!(rx.try_recv().is_err());
        assert_eq!(tap.taps.load(Relaxed), 2);
        assert_eq!(tap.audio.load(Relaxed), 1);
    }

    #[tokio::test]
    async fn pump_reader_ends_at_eof_and_at_a_truncated_record() {
        let tap = Count::default();
        let (res, rx) = run(rec(T_H264, 0, &h264_idr()), 4, &tap).await;
        res.unwrap();
        assert!(rx.try_recv().is_ok());

        let mut cut = rec(T_H264, 0, &h264_idr());
        cut.truncate(cut.len() - 2);
        let (res, rx) = run(cut, 4, &tap).await;
        res.unwrap();
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn pump_reader_skips_to_a_keyframe_after_the_queue_fills() {
        let mut bytes = rec(T_H264, 0, &h264_idr());
        bytes.extend(rec(T_H264, 1, &h264_p(1))); // fills the queue (depth 1 holds the IDR)
        bytes.extend(rec(T_H264, 2, &h264_p(2))); // skipped: waiting for a keyframe
        let tap = Count::default();
        let (res, rx) = run(bytes, 1, &tap).await;
        res.unwrap();
        assert_eq!(tap.drops.load(Relaxed), 1);
        assert_eq!(tap.skips.load(Relaxed), 1);
        assert!(rx.try_recv().unwrap().is_key);
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn pump_reader_rejects_a_corrupt_record() {
        let tap = Count::default();
        let (res, _rx) = run(3u32.to_le_bytes().to_vec(), 1, &tap).await;
        assert!(matches!(res, Err(MediaError::InvalidData)));
        let (res, _rx) = run(u32::MAX.to_le_bytes().to_vec(), 1, &tap).await;
        assert!(matches!(res, Err(MediaError::InvalidData)));
    }

    #[tokio::test]
    async fn pump_reader_stops_when_the_consumer_is_gone() {
        let tap = Count::default();
        tap.closed.store(true, Relaxed);
        let (res, rx) = run(rec(T_H264, 0, &h264_idr()), 4, &tap).await;
        res.unwrap();
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn pump_reader_ends_when_the_decoder_hangs_up() {
        let tap = Count::default();
        let (tx, rx) = queue(1);
        drop(rx);
        let (mut w, mut r) = duplex(1024);
        w.write_all(&rec(T_H264, 0, &h264_idr())).await.unwrap();
        // The writer stays open: only the hung-up decoder can end the stream.
        pump_reader(&mut r, Duration::from_secs(5), &tap, move |_| Ok(tx))
            .await
            .unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn pump_reader_ends_when_the_writer_goes_silent() {
        let tap = Count::default();
        let (tx, _rx) = queue(1);
        let (_w, mut r) = duplex(64);
        let res = pump_reader(&mut r, Duration::from_secs(30), &tap, move |_| Ok(tx)).await;
        res.unwrap();
    }

    #[tokio::test]
    async fn pump_reader_surfaces_a_failing_start() {
        let tap = Count::default();
        let (mut w, mut r) = duplex(1024);
        w.write_all(&rec(T_H264, 0, &h264_idr())).await.unwrap();
        let res = pump_reader(&mut r, Duration::from_secs(5), &tap, |_| {
            Err(MediaError::Decoder("no decoder".into()))
        })
        .await;
        assert!(matches!(res, Err(MediaError::Decoder(_))));
    }
}
