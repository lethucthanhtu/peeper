//! RTSP demux with retina.
//!
//! DESCRIBE, SETUP (TCP interleaved only) and PLAY of the first video stream, then Annex B
//! access units into a bounded `sync_channel` towards the decoder thread. When the decoder
//! falls behind and the queue is full, everything up to the next random access point is
//! dropped (skip-to-IDR), so the decoder never sees a broken reference chain.
//!
//! The first receiving audio stream in G.711 (PCMU/PCMA) or AAC (`mpeg4-generic`) is set up
//! too, best effort: its frames go to [`Tap::tap_audio`] as [`AudioPacket`]s, AAC
//! wrapped in ADTS, timed on the video clock (ADR-0015).

use std::sync::mpsc::{SyncSender, TrySendError};

use camdeck_core::caps::Codec;
use camdeck_core::error::MediaError;
use futures::StreamExt;
use retina::client::{
    Credentials, Demuxed, InitialSequenceNumberPolicy, InitialTimestampPolicy, PlayOptions,
    Session, SessionIdPolicy, SessionOptions, SetupOptions, StreamDirection, TcpTransportOptions,
    Transport, UnassignedChannelDataPolicy, UnknownRtcpSsrcPolicy,
};
use retina::codec::{CodecItem, FrameFormat, ParametersRef};
use secrecy::{ExposeSecret, SecretString};
use url::Url;

use crate::adts;
use crate::audio_types::{AudioCodec, AudioPacket};
use crate::path::Profile;

/// Depth of the demux → decoder queue.
pub const QUEUE_DEPTH: usize = 32;

/// Where a demuxed stream reports itself: whether it should stop, its access units (for
/// recording) and its audio, and the skip/drop counters. The Windows pipeline's `Shared`
/// implements this with a `FrameSlot` hand-off and a recorder; `live` (mobile, ADR-0042) with
/// plain atomics and no recorder.
pub trait Tap: Send + Sync {
    /// The consumer is gone; stop pumping.
    fn is_closed(&self) -> bool {
        false
    }
    /// Every access unit, including ones the decoder gate later drops.
    fn tap(&self, _codec: Codec, _au: &AccessUnit) {}
    fn tap_audio(&self, _pkt: AudioPacket) {}
    /// An access unit was skipped while waiting for the next random access point.
    fn on_skip(&self) {}
    /// An access unit was dropped because the decoder queue was full.
    fn on_drop(&self) {}
}

/// The stream counts as ended after this long without any item.
const STALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);

/// Largest RTSP message (head and body) accepted from a camera. A DESCRIBE reply with a full
/// SDP is a few KiB; 256 KiB leaves ample room for cameras with many tracks while a hostile
/// peer cannot grow memory without bound with an endless header block or a huge
/// `Content-Length`.
pub(crate) const MAX_RTSP_MESSAGE: usize = 256 << 10;

/// Largest access unit handed to the decoder and recorder. A 4K keyframe is well under
/// 2 MiB; an oversize unit is a hostile or corrupt stream and is dropped.
pub(crate) const MAX_AU_BYTES: usize = 16 << 20;

/// Whether an access unit of `len` bytes is within [`MAX_AU_BYTES`].
fn au_fits(len: usize) -> bool {
    len <= MAX_AU_BYTES
}

const USER_AGENT: &str = concat!("camdeck/", env!("CARGO_PKG_VERSION"));

/// One Annex B access unit (`FrameFormat::SIMPLE` carries parameter sets in-band).
#[derive(Debug)]
pub struct AccessUnit {
    pub data: Vec<u8>,
    pub is_key: bool,
    /// Picture size from the SDP / in-band SPS, `0` when unknown.
    pub w: u32,
    pub h: u32,
    /// Presentation timestamp from the stream (RTP / PS), in microseconds, when present.
    pub pts_us: Option<i64>,
}

/// Converts a retina RTP timestamp in `ts.clock_rate()` units to the nearest microsecond.
pub(crate) fn rtp_pts_us(ts: retina::Timestamp) -> Option<i64> {
    let rate = i128::from(ts.clock_rate().get());
    let num = i128::from(ts.timestamp()) * 1_000_000;
    // Nearest-µs rounding preserves 90 kHz ticks losslessly when rescaled back in the muxer.
    let rounded = if num >= 0 {
        (num + rate / 2) / rate
    } else {
        (num - rate / 2) / rate
    };
    i64::try_from(rounded).ok()
}

/// After the queue overflows, drop everything until the next random access point.
#[derive(Debug, Default)]
pub(crate) struct IdrGate {
    skipping: bool,
}

impl IdrGate {
    pub fn on_queue_full(&mut self) {
        self.skipping = true;
    }

    pub fn admit(&mut self, is_key: bool) -> bool {
        if self.skipping && is_key {
            self.skipping = false;
        }
        !self.skipping
    }
}

/// Why the session could not be opened.
#[derive(Debug)]
pub(crate) enum ConnectError {
    /// The server answered with this RTSP status (401, 403, 404, ...).
    Status(u16),
    Media(MediaError),
}

/// A short, address-free description of a retina failure. retina's own Display carries the
/// peer's IP and port (and the OS error text), which must not reach logs or the UI.
pub(crate) fn rtsp_failure(e: &retina::Error) -> String {
    rtsp_failure_text(e.is_framing_error(), e.io_error_kind())
}

fn rtsp_failure_text(framing: bool, io: Option<std::io::ErrorKind>) -> String {
    match (framing, io) {
        (true, _) => "rtsp: unexpected or malformed reply".to_owned(),
        (false, Some(kind)) => format!("rtsp: i/o error ({kind})"),
        (false, None) => "rtsp: failed".to_owned(),
    }
}

impl ConnectError {
    fn from_retina(e: &retina::Error) -> ConnectError {
        match e.status_code() {
            Some(code) => ConnectError::Status(code),
            None => ConnectError::Media(MediaError::Decoder(rtsp_failure(e))),
        }
    }
}

/// The audio stream set up next to the video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AudioStream {
    pub index: usize,
    pub codec: AudioCodec,
}

/// Picks the first receiving audio stream CamDeck can decode from
/// `(media, encoding name, receiving)` per stream.
fn pick_audio<'a>(streams: impl Iterator<Item = (&'a str, &'a str, bool)>) -> Option<AudioStream> {
    streams
        .enumerate()
        .find_map(|(index, (media, encoding, receiving))| {
            if media != "audio" || !receiving {
                return None;
            }
            let codec = match encoding {
                "pcmu" => AudioCodec::Mulaw,
                "pcma" => AudioCodec::Alaw,
                "mpeg4-generic" => AudioCodec::Aac,
                _ => return None,
            };
            Some(AudioStream { index, codec })
        })
}

/// The 7-byte ADTS header (no CRC) for one raw AAC frame of `len` bytes, from the stream's
/// AudioSpecificConfig; `None` when the config does not fit ADTS.
pub(crate) fn adts_header(asc: &[u8], len: usize) -> Option<[u8; adts::HEADER_LEN]> {
    let [a, b, ..] = *asc else { return None };
    let object = a >> 3;
    let sr_idx = ((a & 0x07) << 1) | (b >> 7);
    let chan = (b >> 3) & 0x0F;
    // ADTS carries object types 1..=4 only, an indexed rate and a channel configuration.
    if !(1..=4).contains(&object)
        || usize::from(sr_idx) >= adts::RATES.len()
        || chan == 0
        || chan > 7
    {
        return None;
    }
    let full = len + adts::HEADER_LEN;
    if full > 0x1FFF {
        return None;
    }
    let profile = object - 1;
    Some([
        adts::SYNC_0,
        adts::BYTE_1,
        (profile << 6) | (sr_idx << 2) | (chan >> 2),
        ((chan & 0x03) << 6) | (full >> 11) as u8,
        (full >> 3) as u8,
        (((full & 0x07) << 5) as u8) | 0x1F,
        0xFC,
    ])
}

/// Microseconds of `elapsed` ticks at `rate` Hz.
fn ticks_us(elapsed: i64, rate: u32) -> i64 {
    let rate = i128::from(rate.max(1));
    i64::try_from(i128::from(elapsed) * 1_000_000 / rate).unwrap_or(i64::MAX)
}

/// Puts audio on the video clock: both RTP clocks start together at PLAY (RTP-Info), so an
/// audio frame `elapsed` after its start sits at the video start plus that time.
#[derive(Debug, Default)]
struct AudioClock {
    /// The video PTS (µs) of the stream start, known from the first video frame.
    video_start_us: Option<i64>,
}

impl AudioClock {
    fn on_video(&mut self, ts: retina::Timestamp) {
        if self.video_start_us.is_none()
            && let Some(pts) = rtp_pts_us(ts)
        {
            self.video_start_us = Some(pts - ticks_us(ts.elapsed(), ts.clock_rate().get()));
        }
    }

    /// `None` before the first video frame.
    fn audio_pts(&self, ts: retina::Timestamp) -> Option<i64> {
        Some(self.video_start_us? + ticks_us(ts.elapsed(), ts.clock_rate().get()))
    }
}

/// A playing session of the first video stream (and its audio, when there is one).
pub(crate) struct RtspStream {
    demuxed: Demuxed,
    stream_i: usize,
    audio: Option<AudioStream>,
    pub codec: Codec,
    pub w: u32,
    pub h: u32,
}

fn dims(params: Option<ParametersRef<'_>>) -> (u32, u32) {
    match params {
        Some(ParametersRef::Video(v)) => v.pixel_dimensions(),
        _ => (0, 0),
    }
}

/// `lenient_sdp` (cameras with broken SDP/RTCP/session handling) relaxes every retina
/// policy that can reject a stream; otherwise retina's defaults apply.
pub(crate) fn options(creds: Option<Credentials>, lenient: bool) -> (SessionOptions, PlayOptions) {
    let mut session = SessionOptions::default()
        .creds(creds)
        .user_agent(USER_AGENT.to_owned())
        .max_message_size(MAX_RTSP_MESSAGE);
    // Some cameras (EZVIZ H8c sub stream) send first packets older than the RTP-Info `seq` of
    // the PLAY reply, and retina then fails the whole session. Over TCP no stale packet of an
    // earlier session can arrive, so the first packet seen is the right start.
    let mut play = PlayOptions::default().initial_seq(InitialSequenceNumberPolicy::Ignore);
    if lenient {
        session = session
            .session_id(SessionIdPolicy::UseFirst)
            .unassigned_channel_data(UnassignedChannelDataPolicy::Ignore);
        play = play
            .initial_timestamp(InitialTimestampPolicy::Permissive)
            .unknown_rtcp_ssrc(UnknownRtcpSsrcPolicy::DropPackets);
    }
    (session, play)
}

impl RtspStream {
    /// DESCRIBE, SETUP (interleaved TCP) and PLAY of the first video stream.
    pub async fn connect(
        url: Url,
        username: Option<&str>,
        secret: Option<&SecretString>,
        lenient: bool,
    ) -> Result<RtspStream, ConnectError> {
        let creds = secret.map(|p| Credentials {
            username: username.unwrap_or_default().to_owned(),
            password: p.expose_secret().to_owned(),
        });
        let (sopts, popts) = options(creds, lenient);
        let mut session = Session::describe(url, sopts)
            .await
            .map_err(|e| ConnectError::from_retina(&e))?;
        let Some(stream_i) = session.streams().iter().position(|s| s.media() == "video") else {
            return Err(ConnectError::Media(MediaError::Unsupported));
        };
        let codec = match session.streams()[stream_i].encoding_name() {
            "h264" => Codec::H264,
            "h265" => Codec::H265,
            _ => return Err(ConnectError::Media(MediaError::Unsupported)),
        };
        session
            .setup(
                stream_i,
                SetupOptions::default()
                    .transport(Transport::Tcp(TcpTransportOptions::default()))
                    .frame_format(FrameFormat::SIMPLE),
            )
            .await
            .map_err(|e| ConnectError::from_retina(&e))?;
        let (w, h) = dims(session.streams()[stream_i].parameters());
        let mut audio = pick_audio(session.streams().iter().map(|s| {
            (
                s.media(),
                s.encoding_name(),
                s.direction() == StreamDirection::Receiving,
            )
        }));
        if let Some(a) = audio {
            // Audio is best effort: a camera that refuses its SETUP still plays video.
            let setup = session
                .setup(
                    a.index,
                    SetupOptions::default()
                        .transport(Transport::Tcp(TcpTransportOptions::default())),
                )
                .await;
            if let Err(e) = setup {
                tracing::debug!(reason = %rtsp_failure(&e), "rtsp audio setup failed; video only");
                audio = None;
            }
        }
        let demuxed = session
            .play(popts)
            .await
            .map_err(|e| ConnectError::from_retina(&e))?
            .demuxed()
            .map_err(|e| ConnectError::from_retina(&e))?;
        Ok(RtspStream {
            demuxed,
            stream_i,
            audio,
            codec,
            w,
            h,
        })
    }

    /// Forwards video access units until an error, the end of the stream, or the decoder
    /// hanging up (`Ok`). Counts skips and drops through `tap`.
    pub async fn pump(self, tx: SyncSender<AccessUnit>, tap: &dyn Tap) -> Result<(), MediaError> {
        let RtspStream {
            demuxed,
            stream_i,
            audio,
            codec,
            mut w,
            mut h,
        } = self;
        let mut s = std::pin::pin!(demuxed);
        let mut gate = IdrGate::default();
        let mut clock = AudioClock::default();
        // No item for this long: the publisher is gone but the server kept the session.
        while let Ok(Some(item)) = tokio::time::timeout(STALL_TIMEOUT, s.next()).await {
            if tap.is_closed() {
                return Ok(());
            }
            let item = item.map_err(|e| MediaError::Decoder(rtsp_failure(&e)))?;
            let frame = match item {
                CodecItem::VideoFrame(f) => f,
                CodecItem::AudioFrame(f) => {
                    if let Some(a) = audio
                        && f.stream_id() == a.index
                        && let Some(pts_us) = clock.audio_pts(f.timestamp())
                    {
                        let data = match a.codec {
                            AudioCodec::Aac => {
                                let asc = match s.streams()[a.index].parameters() {
                                    Some(ParametersRef::Audio(p)) => p.extra_data(),
                                    _ => &[],
                                };
                                let Some(h) = adts_header(asc, f.data().len()) else {
                                    continue;
                                };
                                [&h[..], f.data()].concat()
                            }
                            _ => f.data().to_vec(),
                        };
                        tap.tap_audio(AudioPacket {
                            codec: a.codec,
                            data,
                            pts_us: Some(pts_us),
                        });
                    }
                    continue;
                }
                _ => continue,
            };
            if frame.stream_id() != stream_i {
                continue;
            }
            if !au_fits(frame.data().len()) {
                // A hostile or corrupt unit never reaches the decoder or the recorder; the
                // reference chain is broken, so wait for the next random access point.
                tracing::warn!(len = frame.data().len(), "oversize access unit dropped");
                gate.on_queue_full();
                tap.on_drop();
                continue;
            }
            clock.on_video(frame.timestamp());
            let is_key = frame.is_random_access_point();
            let pts_us = rtp_pts_us(frame.timestamp());
            if frame.has_new_parameters() {
                (w, h) = dims(s.streams()[stream_i].parameters());
            }
            let au = AccessUnit {
                data: frame.into_data(),
                is_key,
                w,
                h,
                pts_us,
            };
            // The recorder sees every unit, including those the decoder gate drops.
            tap.tap(codec, &au);
            if !gate.admit(is_key) {
                tap.on_skip();
                continue;
            }
            match tx.try_send(au) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) => {
                    gate.on_queue_full();
                    tap.on_drop();
                }
                Err(TrySendError::Disconnected(_)) => return Ok(()),
            }
        }
        Ok(())
    }
}

/// Iterates the NAL unit payloads (after the start code) of an Annex B buffer.
pub(crate) fn nal_units(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends: Vec<usize> = starts
        .iter()
        .skip(1)
        .map(|&s| {
            // Trim the start code (and a leading zero of a 4-byte one) of the next unit.
            let e = s - 3;
            if e > 0 && data[e - 1] == 0 { e - 1 } else { e }
        })
        .chain(std::iter::once(data.len()))
        .collect();
    starts
        .into_iter()
        .zip(ends)
        .filter(|(s, e)| s < e)
        .map(move |(s, e)| &data[s..e])
}

/// The codec profile from the first SPS in an access unit; `Other` when there is none.
// Only the Windows decode pipeline calls this.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn sps_profile(codec: Codec, data: &[u8]) -> Profile {
    for nal in nal_units(data) {
        match codec {
            // H.264: nal_unit_type 7 (SPS); profile_idc is the next byte.
            Codec::H264 if nal.len() >= 2 && nal[0] & 0x1F == 7 => {
                return match nal[1] {
                    100 => Profile::H264High,
                    _ => Profile::Other,
                };
            }
            // H.265: nal_unit_type 33 (SPS) in bits 1..7 of the 2-byte header; then one
            // byte (vps id, max sub layers, temporal nesting), then general_profile_space,
            // tier and general_profile_idc (low 5 bits).
            Codec::H265 if nal.len() >= 4 && (nal[0] >> 1) & 0x3F == 33 => {
                return match nal[3] & 0x1F {
                    1 => Profile::HevcMain,
                    2 => Profile::HevcMain10,
                    _ => Profile::Other,
                };
            }
            _ => {}
        }
    }
    Profile::Other
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idr_gate_passes_until_full() {
        let mut g = IdrGate::default();
        assert!(g.admit(false));
        assert!(g.admit(true));
        assert!(g.admit(false));
    }

    #[test]
    fn idr_gate_drops_until_key_after_full() {
        let mut g = IdrGate::default();
        g.on_queue_full();
        assert!(!g.admit(false));
        assert!(!g.admit(false));
        assert!(g.admit(true));
        assert!(g.admit(false));
    }

    #[test]
    fn h264_profile_from_sps() {
        // 4-byte start code SPS (profile_idc 100) then a 3-byte start code PPS.
        let au = [0, 0, 0, 1, 0x67, 100, 0, 0x1f, 0, 0, 1, 0x68, 0xce];
        assert_eq!(sps_profile(Codec::H264, &au), Profile::H264High);
        let main = [0, 0, 0, 1, 0x67, 77, 0, 0x1f];
        assert_eq!(sps_profile(Codec::H264, &main), Profile::Other);
        let no_sps = [0, 0, 0, 1, 0x65, 0x88];
        assert_eq!(sps_profile(Codec::H264, &no_sps), Profile::Other);
    }

    #[test]
    fn hevc_profile_from_sps() {
        // VPS (type 32), then SPS (type 33: header 0x42 0x01), byte 0x01, profile byte.
        let main = [
            0, 0, 0, 1, 0x40, 0x01, 0x0c, 0, 0, 0, 1, 0x42, 0x01, 0x01, 0x01, 0x60,
        ];
        assert_eq!(sps_profile(Codec::H265, &main), Profile::HevcMain);
        let main10 = [0, 0, 1, 0x42, 0x01, 0x01, 0x02, 0x60];
        assert_eq!(sps_profile(Codec::H265, &main10), Profile::HevcMain10);
        let rext = [0, 0, 1, 0x42, 0x01, 0x01, 0x04];
        assert_eq!(sps_profile(Codec::H265, &rext), Profile::Other);
    }

    #[test]
    fn lenient_options_build() {
        // Both variants construct; retina has no getters, so this guards the builder calls.
        let _ = options(None, false);
        let _ = options(
            Some(Credentials {
                username: "fake-user".into(),
                password: "FAKE-PASS".into(),
            }),
            true,
        );
    }

    #[test]
    fn audio_stream_is_the_first_receiving_known_codec() {
        let pick = |v: &[(&'static str, &'static str, bool)]| pick_audio(v.iter().copied());
        assert_eq!(pick(&[("video", "h264", true)]), None);
        assert_eq!(
            pick(&[("video", "h264", true), ("audio", "pcmu", true)]),
            Some(AudioStream {
                index: 1,
                codec: AudioCodec::Mulaw
            })
        );
        // A backchannel (sending) stream and unknown codecs are skipped.
        assert_eq!(
            pick(&[
                ("video", "h265", true),
                ("audio", "pcma", false),
                ("audio", "opus", true),
                ("audio", "mpeg4-generic", true),
            ]),
            Some(AudioStream {
                index: 3,
                codec: AudioCodec::Aac
            })
        );
        assert_eq!(
            pick(&[("audio", "pcma", true)]).map(|a| a.codec),
            Some(AudioCodec::Alaw)
        );
    }

    // The frame parser is the Windows audio stack's; mobile has no AAC decode here.
    #[cfg(windows)]
    #[test]
    fn adts_header_round_trips_through_the_frame_parser() {
        // AAC-LC, 16 kHz (index 8), mono: ASC 0x14 0x08.
        let asc = [0x14, 0x08];
        let h = adts_header(&asc, 100).unwrap();
        assert_eq!(&h[..2], &[0xFF, 0xF1]);
        let frame = [&h[..], &[0u8; 100][..]].concat();
        let two = [frame.clone(), frame].concat();
        let frames = crate::audio::decode::adts_frames(&two);
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].len(), 107);
        // Profile (LC = 1), rate index 8 and one channel are in the header.
        assert_eq!(h[2] >> 6, 1);
        assert_eq!((h[2] >> 2) & 0x0F, 8);
        assert_eq!(((h[2] & 1) << 2) | (h[3] >> 6), 1);
        assert_eq!(adts_header(&[0x14], 10), None);
        assert_eq!(adts_header(&[0x14, 0x00], 10), None, "channel 0");
        assert_eq!(adts_header(&asc, 0x2000), None, "too long");
    }

    #[test]
    fn audio_is_timed_on_the_video_clock() {
        let hz90 = std::num::NonZeroU32::new(90_000).unwrap();
        let hz8 = std::num::NonZeroU32::new(8_000).unwrap();
        let mut c = AudioClock::default();
        let audio = retina::Timestamp::new(5_000 + 800, hz8, 5_000).unwrap();
        assert_eq!(c.audio_pts(audio), None, "no video yet");
        // Video starts at 900_000 ticks (10 s); its first frame is 40 ms in.
        c.on_video(retina::Timestamp::new(903_600, hz90, 900_000).unwrap());
        c.on_video(retina::Timestamp::new(990_000, hz90, 900_000).unwrap());
        // 800 audio ticks = 100 ms after the start.
        assert_eq!(c.audio_pts(audio), Some(10_100_000));
    }

    #[test]
    fn rtp_timestamp_converts_to_nearest_microsecond() {
        let hz90 = std::num::NonZeroU32::new(90_000).unwrap();
        let ts = |v: i64| retina::Timestamp::new(v, hz90, 0).unwrap();
        assert_eq!(rtp_pts_us(ts(0)), Some(0));
        assert_eq!(rtp_pts_us(ts(3_600)), Some(40_000));
        assert_eq!(rtp_pts_us(ts(3_000)), Some(33_333));
        assert_eq!(rtp_pts_us(ts(6_000)), Some(66_667));
        assert_eq!(rtp_pts_us(ts(-3_600)), Some(-40_000));
        assert_eq!(rtp_pts_us(ts(i64::MAX)), None);
    }

    /// The loopback camera of the RTP-Info tests: one H.264 stream, a PLAY reply that
    /// announces `seq=play_seq`, then SPS, PPS and an IDR slice (one access unit) whose RTP
    /// sequence numbers start at `first_seq`. Holds the connection open afterwards.
    async fn camera_with_rtp_info(play_seq: u16, first_seq: u16) -> Url {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        const SDP: &str = "v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=Media\r\nt=0 0\r\n\
                           m=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\n\
                           a=control:trackID=1\r\n";
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!(
            "rtsp://{}/Streaming/Channels/102",
            listener.local_addr().unwrap()
        );
        let url = Url::parse(&base).unwrap();
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            loop {
                let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
                    let mut chunk = [0u8; 4096];
                    match s.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                    continue;
                };
                let head = String::from_utf8_lossy(&buf[..end]).into_owned();
                buf.drain(..end + 4);
                let method = head.split(' ').next().unwrap_or_default().to_owned();
                let cseq = head
                    .lines()
                    .find_map(|l| l.strip_prefix("CSeq: "))
                    .unwrap_or("1")
                    .to_owned();
                let reply = match method.as_str() {
                    "DESCRIBE" => format!(
                        "RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\nContent-Base: {base}/\r\n\
                         Content-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{SDP}",
                        SDP.len()
                    ),
                    "SETUP" => format!(
                        "RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\n\
                         Transport: RTP/AVP/TCP;unicast;interleaved=0-1;ssrc=1234ABCD\r\n\
                         Session: 12345678;timeout=60\r\n\r\n"
                    ),
                    "PLAY" => format!(
                        "RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\nSession: 12345678\r\n\
                         RTP-Info: url={base}/trackID=1;seq={play_seq};rtptime=0\r\n\r\n"
                    ),
                    _ => format!("RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\nSession: 12345678\r\n\r\n"),
                };
                s.write_all(reply.as_bytes()).await.unwrap();
                if method == "PLAY" {
                    break;
                }
            }
            // A complete SPS/PPS pair (retina parses the SPS fully).
            let sps = [
                0x67, 0x64, 0x00, 0x33, 0xAC, 0x15, 0x14, 0xA0, 0xA0, 0x2F, 0xF9, 0x50,
            ];
            let pps = [0x68, 0xEE, 0x3C, 0xB0];
            let idr = [0x65, 0x88, 0x84];
            let nals: [&[u8]; 3] = [&sps, &pps, &idr];
            for (i, nal) in nals.iter().enumerate() {
                let last = i + 1 == nals.len();
                let seq = first_seq.wrapping_add(i as u16);
                let mut rtp = vec![0x80, 96 | if last { 0x80 } else { 0 }];
                rtp.extend_from_slice(&seq.to_be_bytes());
                rtp.extend_from_slice(&0u32.to_be_bytes());
                rtp.extend_from_slice(&0x1234_ABCDu32.to_be_bytes());
                rtp.extend_from_slice(nal);
                let mut frame = vec![b'$', 0];
                frame.extend_from_slice(&(rtp.len() as u16).to_be_bytes());
                frame.extend_from_slice(&rtp);
                s.write_all(&frame).await.unwrap();
            }
            // Keep the session up; the test ends it by dropping the client.
            let mut sink = [0u8; 1024];
            while matches!(s.read(&mut sink).await, Ok(n) if n > 0) {}
        });
        url
    }

    /// Runs `pump` until the first access unit arrives, or reports how it ended.
    async fn first_frame(url: Url, lenient: bool) -> Result<AccessUnit, String> {
        struct NoTap;
        impl Tap for NoTap {}
        let stream = RtspStream::connect(url, None, None, lenient)
            .await
            .map_err(|e| format!("connect: {e:?}"))?;
        let (tx, rx) = std::sync::mpsc::sync_channel(QUEUE_DEPTH);
        let pump = tokio::spawn(async move { stream.pump(tx, &NoTap).await });
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Ok(au) = rx.try_recv() {
                pump.abort();
                return Ok(au);
            }
            if pump.is_finished() {
                return Err(format!("pump ended: {:?}", pump.await.unwrap()));
            }
            if tokio::time::Instant::now() > deadline {
                pump.abort();
                return Err("no frame in 5 s".into());
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn a_first_packet_behind_the_play_seq_still_plays() {
        // Seen on an EZVIZ H8c sub stream: PLAY says seq=10796, the first packet is older.
        for lenient in [false, true] {
            let url = camera_with_rtp_info(10_796, 10_790).await;
            let au = first_frame(url, lenient).await;
            assert!(
                matches!(&au, Ok(au) if au.is_key),
                "lenient={lenient}: {au:?}"
            );
        }
    }

    /// A loopback "camera" that answers the DESCRIBE with `reply` and then holds the
    /// connection open, like a hostile peer that never finishes its message.
    async fn hostile_describe(reply: Vec<u8>) -> Url {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("rtsp://{}/x", listener.local_addr().unwrap())).unwrap();
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf).await;
            let _ = s.write_all(&reply).await;
            while matches!(s.read(&mut buf).await, Ok(n) if n > 0) {}
        });
        url
    }

    async fn connect_within_2s(url: Url) -> Result<RtspStream, ConnectError> {
        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            RtspStream::connect(url, None, None, false),
        )
        .await
        .expect("connect must fail fast, not buffer the hostile message")
    }

    #[tokio::test]
    async fn a_huge_content_length_is_refused_up_front() {
        let reply = b"RTSP/1.0 200 OK\r\nCSeq: 1\r\nContent-Length: 1000000000\r\n\r\n".to_vec();
        let url = hostile_describe(reply).await;
        assert!(connect_within_2s(url).await.is_err());
    }

    #[tokio::test]
    async fn an_endless_header_block_is_refused() {
        let mut reply = b"RTSP/1.0 200 OK\r\nCSeq: 1\r\n".to_vec();
        let mut i = 0;
        while reply.len() < 2 * MAX_RTSP_MESSAGE {
            reply.extend_from_slice(format!("X-Junk-{i}: {:0>64}\r\n", 0).as_bytes());
            i += 1;
        }
        let url = hostile_describe(reply).await;
        assert!(connect_within_2s(url).await.is_err());
    }

    #[tokio::test]
    async fn a_failed_connect_names_no_peer_address() {
        let reply = b"RTSP/1.0 200 OK\r\nCSeq: 1\r\nContent-Length: 1000000000\r\n\r\n".to_vec();
        let url = hostile_describe(reply).await;
        let Err(ConnectError::Media(MediaError::Decoder(text))) = connect_within_2s(url).await
        else {
            panic!("a framing failure is a media error");
        };
        assert!(text.starts_with("rtsp:"), "{text}");
        assert!(!text.contains("127.0.0.1"), "peer address in: {text}");
        assert!(!text.contains("conn:"), "connection context in: {text}");
    }

    #[test]
    fn failure_text_is_a_short_kind_with_no_address() {
        use std::io::ErrorKind as K;
        assert_eq!(
            rtsp_failure_text(true, None),
            "rtsp: unexpected or malformed reply"
        );
        assert_eq!(
            rtsp_failure_text(false, Some(K::ConnectionRefused)),
            "rtsp: i/o error (connection refused)"
        );
        assert_eq!(rtsp_failure_text(false, None), "rtsp: failed");
        for text in [
            rtsp_failure_text(true, Some(K::TimedOut)),
            rtsp_failure_text(false, Some(K::TimedOut)),
            rtsp_failure_text(false, None),
        ] {
            assert!(!text.contains("192.0.2."), "{text}");
        }
    }

    #[test]
    fn access_unit_size_is_capped() {
        assert!(au_fits(0));
        assert!(au_fits(MAX_AU_BYTES));
        assert!(!au_fits(MAX_AU_BYTES + 1));
        assert!(!au_fits(usize::MAX));
    }
}
