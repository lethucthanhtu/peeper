//! Owner: T16. RTSP demux with retina.
//!
//! DESCRIBE, SETUP (TCP interleaved only) and PLAY of the first video stream, then Annex B
//! access units into a bounded `sync_channel` towards the decoder thread. When the decoder
//! falls behind and the queue is full, everything up to the next random access point is
//! dropped (skip-to-IDR), so the decoder never sees a broken reference chain.

use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{SyncSender, TrySendError};

use camdeck_core::caps::Codec;
use camdeck_core::error::MediaError;
use futures::StreamExt;
use retina::client::{
    Credentials, Demuxed, InitialSequenceNumberPolicy, InitialTimestampPolicy, PlayOptions,
    Session, SessionIdPolicy, SessionOptions, SetupOptions, TcpTransportOptions, Transport,
    UnassignedChannelDataPolicy, UnknownRtcpSsrcPolicy,
};
use retina::codec::{CodecItem, FrameFormat, ParametersRef};
use secrecy::{ExposeSecret, SecretString};
use url::Url;

use super::Shared;
use crate::path::Profile;

/// Depth of the demux → decoder queue.
pub const QUEUE_DEPTH: usize = 32;

/// The stream counts as ended after this long without any item.
const STALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);

const USER_AGENT: &str = concat!("camdeck/", env!("CARGO_PKG_VERSION"));

/// One Annex B access unit (`FrameFormat::SIMPLE` carries parameter sets in-band).
#[derive(Debug)]
pub(crate) struct AccessUnit {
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

impl ConnectError {
    fn from_retina(e: &retina::Error) -> ConnectError {
        match e.status_code() {
            Some(code) => ConnectError::Status(code),
            None => ConnectError::Media(MediaError::Decoder(format!("rtsp: {e}"))),
        }
    }
}

/// A playing session of the first video stream.
pub(crate) struct RtspStream {
    demuxed: Demuxed,
    stream_i: usize,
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
fn options(creds: Option<Credentials>, lenient: bool) -> (SessionOptions, PlayOptions) {
    let mut session = SessionOptions::default()
        .creds(creds)
        .user_agent(USER_AGENT.to_owned());
    let mut play = PlayOptions::default();
    if lenient {
        session = session
            .session_id(SessionIdPolicy::UseFirst)
            .unassigned_channel_data(UnassignedChannelDataPolicy::Ignore);
        play = play
            .initial_timestamp(InitialTimestampPolicy::Permissive)
            .unknown_rtcp_ssrc(UnknownRtcpSsrcPolicy::DropPackets)
            // The non-deprecated spelling of `ignore_zero_seq(true)`.
            .initial_seq(InitialSequenceNumberPolicy::IgnoreSuspiciousValues);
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
        let demuxed = session
            .play(popts)
            .await
            .map_err(|e| ConnectError::from_retina(&e))?
            .demuxed()
            .map_err(|e| ConnectError::from_retina(&e))?;
        Ok(RtspStream {
            demuxed,
            stream_i,
            codec,
            w,
            h,
        })
    }

    /// Forwards video access units until an error, the end of the stream, or the decoder
    /// hanging up (`Ok`). Counts skips and drops in `shared`.
    pub async fn pump(self, tx: SyncSender<AccessUnit>, shared: &Shared) -> Result<(), MediaError> {
        let RtspStream {
            demuxed,
            stream_i,
            codec,
            mut w,
            mut h,
        } = self;
        let mut s = std::pin::pin!(demuxed);
        let mut gate = IdrGate::default();
        // No item for this long: the publisher is gone but the server kept the session.
        while let Ok(Some(item)) = tokio::time::timeout(STALL_TIMEOUT, s.next()).await {
            if shared.is_closed() {
                return Ok(());
            }
            let item = item.map_err(|e| MediaError::Decoder(format!("rtsp: {e}")))?;
            let CodecItem::VideoFrame(frame) = item else {
                continue;
            };
            if frame.stream_id() != stream_i {
                continue;
            }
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
            shared.tap(codec, &au);
            if !gate.admit(is_key) {
                shared.skips.fetch_add(1, Relaxed);
                continue;
            }
            match tx.try_send(au) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) => {
                    gate.on_queue_full();
                    shared.dropped.fetch_add(1, Relaxed);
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
}
