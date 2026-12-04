//! The access-unit seam for mobile (ADR-0042).
//!
//! A [`LiveSource`] is a pull-style live stream over the RTSP demux: [`LiveSource::next`]
//! yields [`LiveEvent`]s. A [`LiveEvent::Format`] always comes before the first access unit
//! and again whenever the parameter sets change; each [`LiveEvent::Unit`] is one Annex B access
//! unit with the parameter sets repeated in front of every keyframe. The mobile engine maps
//! these onto the UniFFI `VideoSink` callbacks; the desktop pipeline never uses this module.
//!
//! Parameter sets are taken from the stream itself: access units before the first keyframe that
//! carries a complete set are dropped, because a platform decoder cannot start without them.

use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::time::Duration;

use camdeck_core::caps::Codec;
use camdeck_core::error::MediaError;
use secrecy::SecretString;
use url::Url;

use crate::demux::{AccessUnit, ConnectError, QUEUE_DEPTH, RtspStream, Tap, nal_units};
use crate::pipe_common::sps_dims;

/// Annex B start code written in front of every NAL unit handed to the decoder.
const START_CODE: [u8; 4] = [0, 0, 0, 1];

/// Stream parameters, announced before the first access unit and whenever they change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoFormat {
    /// `Codec::H264` or `Codec::H265`; the only codecs the demux accepts.
    pub codec: Codec,
    pub width: u32,
    pub height: u32,
    /// Raw NAL units, no start codes. H.264: `[SPS, PPS]`; H.265: `[VPS, SPS, PPS]`.
    pub parameter_sets: Vec<Vec<u8>>,
}

/// One Annex B access unit for the platform decoder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveUnit {
    /// Annex B (`00 00 00 01` start codes), parameter sets repeated before each keyframe.
    pub data: Vec<u8>,
    /// Presentation time in microseconds: monotonic, zero at the first unit.
    pub pts_us: i64,
    pub keyframe: bool,
}

/// Why a live source ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveEnd {
    /// The publisher or the server closed the stream.
    Ended,
    /// The server refused the session with this RTSP status (401, 403, 404, ...).
    Status(u16),
    /// A codec or media the demux cannot handle.
    Unsupported,
    /// A transport or protocol failure.
    Error(String),
}

/// What [`LiveSource::next`] returns.
#[derive(Debug, PartialEq, Eq)]
pub enum LiveEvent {
    Format(VideoFormat),
    Unit(LiveUnit),
    /// Nothing arrived within the timeout; the stream is still open.
    Timeout,
    /// The stream is over; every later call returns the same reason.
    End(LiveEnd),
}

/// A live stream pulled one event at a time.
pub struct LiveSource {
    rx: Receiver<AccessUnit>,
    /// Gets the end reason once the pump task finishes; closed without one if it panicked.
    end: Receiver<LiveEnd>,
    conv: Converter,
    pending: Option<LiveUnit>,
    ended: Option<LiveEnd>,
}

impl LiveSource {
    fn new(codec: Codec, rx: Receiver<AccessUnit>, end: Receiver<LiveEnd>) -> LiveSource {
        LiveSource {
            rx,
            end,
            conv: Converter::new(codec),
            pending: None,
            ended: None,
        }
    }

    /// The next event. `timeout` bounds the wait for one access unit; `None` waits until the
    /// stream ends. Access units skipped while waiting for parameter sets restart the wait.
    pub fn next(&mut self, timeout: Option<Duration>) -> LiveEvent {
        if let Some(unit) = self.pending.take() {
            return LiveEvent::Unit(unit);
        }
        if let Some(end) = &self.ended {
            return LiveEvent::End(end.clone());
        }
        loop {
            let got = match timeout {
                Some(d) => self.rx.recv_timeout(d),
                None => self.rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match got {
                Ok(au) => {
                    let Some((format, unit)) = self.conv.convert(au) else {
                        continue;
                    };
                    return match format {
                        Some(format) => {
                            self.pending = Some(unit);
                            LiveEvent::Format(format)
                        }
                        None => LiveEvent::Unit(unit),
                    };
                }
                Err(RecvTimeoutError::Timeout) => return LiveEvent::Timeout,
                Err(RecvTimeoutError::Disconnected) => {
                    // The task sends the reason right after its last access unit.
                    let end = self.end.recv().unwrap_or(LiveEnd::Ended);
                    self.ended = Some(end.clone());
                    return LiveEvent::End(end);
                }
            }
        }
    }
}

/// Opens an RTSP session and pumps its access units into a [`LiveSource`].
///
/// The pump runs on the current tokio runtime. Dropping the source stops it at the next access
/// unit. A decoder that falls behind makes the demux skip to the next keyframe, as on desktop.
pub async fn open_rtsp(
    url: Url,
    username: Option<&str>,
    secret: Option<&SecretString>,
    lenient: bool,
) -> Result<LiveSource, LiveEnd> {
    let stream = RtspStream::connect(url, username, secret, lenient)
        .await
        .map_err(end_of)?;
    let (tx, rx) = sync_channel(QUEUE_DEPTH);
    let (end_tx, end_rx) = sync_channel(1);
    let source = LiveSource::new(stream.codec, rx, end_rx);
    tokio::spawn(async move {
        let end = match stream.pump(tx, &NoTap).await {
            Ok(()) => LiveEnd::Ended,
            Err(MediaError::Unsupported) => LiveEnd::Unsupported,
            Err(e) => LiveEnd::Error(e.to_string()),
        };
        // The consumer may be gone already.
        let _ = end_tx.send(end);
    });
    Ok(source)
}

/// The mobile path has no recorder, audio sink or counters.
struct NoTap;

impl Tap for NoTap {}

fn end_of(e: ConnectError) -> LiveEnd {
    match e {
        ConnectError::Status(code) => LiveEnd::Status(code),
        ConnectError::Media(MediaError::Unsupported) => LiveEnd::Unsupported,
        ConnectError::Media(m) => LiveEnd::Error(m.to_string()),
    }
}

/// Turns demuxed access units into [`LiveUnit`]s and announces format changes.
struct Converter {
    codec: Codec,
    /// The complete parameter set of the last keyframe that carried one, raw NAL units.
    params: Vec<Vec<u8>>,
    format: Option<VideoFormat>,
    /// RTP time of the first unit; `None` until a unit carries one.
    base: Option<i64>,
    last_pts: i64,
}

impl Converter {
    fn new(codec: Codec) -> Converter {
        Converter {
            codec,
            params: Vec::new(),
            format: None,
            base: None,
            last_pts: 0,
        }
    }

    /// The unit to hand out and, when the stream parameters changed, the new format to announce
    /// first. `None` while no parameter set has been seen.
    fn convert(&mut self, au: AccessUnit) -> Option<(Option<VideoFormat>, LiveUnit)> {
        let mut announce = None;
        if au.is_key
            && let Some(params) = parameter_sets(self.codec, &au.data)
            && params != self.params
        {
            self.params = params;
            let (w, h) = self.dims(&au);
            let format = VideoFormat {
                codec: self.codec,
                width: w,
                height: h,
                parameter_sets: self.params.clone(),
            };
            if self.format.as_ref() != Some(&format) {
                self.format = Some(format.clone());
                announce = Some(format);
            }
        }
        self.format.as_ref()?;
        let data = if au.is_key {
            self.with_parameter_sets(&au.data)
        } else {
            au.data
        };
        let pts_us = match au.pts_us {
            Some(p) => (p - *self.base.get_or_insert(p)).max(self.last_pts),
            None => self.last_pts,
        };
        self.last_pts = pts_us;
        let unit = LiveUnit {
            data,
            pts_us,
            keyframe: au.is_key,
        };
        Some((announce, unit))
    }

    /// Picture size: the in-band SPS wins, then what the demux read from the SDP.
    fn dims(&self, au: &AccessUnit) -> (u32, u32) {
        sps_dims(self.codec, &au.data).unwrap_or((au.w, au.h))
    }

    /// `data` with the stored parameter sets in front of it, minus any it carries already.
    fn with_parameter_sets(&self, data: &[u8]) -> Vec<u8> {
        let present: Vec<u8> = nal_units(data).map(|n| nal_type(self.codec, n)).collect();
        let mut out = Vec::with_capacity(data.len() + 64);
        for ps in &self.params {
            if !present.contains(&nal_type(self.codec, ps)) {
                out.extend_from_slice(&START_CODE);
                out.extend_from_slice(ps);
            }
        }
        out.extend_from_slice(data);
        out
    }
}

fn nal_type(codec: Codec, nal: &[u8]) -> u8 {
    match codec {
        Codec::H264 => nal[0] & 0x1F,
        Codec::H265 => (nal[0] >> 1) & 0x3F,
    }
}

/// The complete parameter set in `data` as raw NAL units, in decoder order: `[SPS, PPS]` for
/// H.264, `[VPS, SPS, PPS]` for H.265. `None` when one of them is missing. The last NAL of a
/// type wins.
fn parameter_sets(codec: Codec, data: &[u8]) -> Option<Vec<Vec<u8>>> {
    let wanted: &[u8] = match codec {
        Codec::H264 => &[7, 8],
        Codec::H265 => &[32, 33, 34],
    };
    let mut found: Vec<Option<&[u8]>> = vec![None; wanted.len()];
    for nal in nal_units(data) {
        let t = nal_type(codec, nal);
        if let Some(i) = wanted.iter().position(|&w| w == t) {
            found[i] = Some(nal);
        }
    }
    found.into_iter().map(|n| n.map(<[u8]>::to_vec)).collect()
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::SyncSender;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    // Minimal NAL units: only the header byte and the SPS dimensions matter.
    const H264_SPS: [u8; 9] = [0x67, 0x42, 0x00, 0x1E, 0xAB, 0x40, 0x50, 0x1E, 0xD0];
    const H264_PPS: [u8; 4] = [0x68, 0xCE, 0x3C, 0x80];
    const H264_IDR: [u8; 3] = [0x65, 0x88, 0x84];
    const H264_P: [u8; 3] = [0x41, 0x9A, 0x24];

    fn annex_b(nals: &[&[u8]]) -> Vec<u8> {
        nals.iter()
            .flat_map(|n| START_CODE.iter().chain(n.iter()).copied())
            .collect()
    }

    fn au(data: Vec<u8>, is_key: bool, pts_us: Option<i64>) -> AccessUnit {
        AccessUnit {
            data,
            is_key,
            w: 0,
            h: 0,
            pts_us,
        }
    }

    fn key(pts_us: i64) -> AccessUnit {
        au(
            annex_b(&[&H264_SPS, &H264_PPS, &H264_IDR]),
            true,
            Some(pts_us),
        )
    }

    fn delta(pts_us: i64) -> AccessUnit {
        au(annex_b(&[&H264_P]), false, Some(pts_us))
    }

    /// A source fed from the test: send access units, then the end reason.
    fn source(codec: Codec) -> (LiveSource, SyncSender<AccessUnit>, SyncSender<LiveEnd>) {
        let (tx, rx) = sync_channel(QUEUE_DEPTH);
        let (end_tx, end_rx) = sync_channel(1);
        (LiveSource::new(codec, rx, end_rx), tx, end_tx)
    }

    #[test]
    fn announces_the_format_then_delivers_units_with_parameter_sets_in_front_of_keyframes() {
        let (mut live, tx, _end) = source(Codec::H264);
        tx.send(key(1_000_000)).unwrap();
        tx.send(delta(1_040_000)).unwrap();
        let LiveEvent::Format(f) = live.next(None) else {
            panic!("format first");
        };
        assert_eq!(f.codec, Codec::H264);
        assert_eq!(f.parameter_sets, vec![H264_SPS.to_vec(), H264_PPS.to_vec()]);
        let LiveEvent::Unit(k) = live.next(None) else {
            panic!("keyframe");
        };
        assert!(k.keyframe);
        assert_eq!(k.pts_us, 0);
        assert_eq!(k.data, annex_b(&[&H264_SPS, &H264_PPS, &H264_IDR]));
        let LiveEvent::Unit(p) = live.next(None) else {
            panic!("delta");
        };
        assert!(!p.keyframe);
        assert_eq!(p.pts_us, 40_000);
        assert_eq!(p.data, annex_b(&[&H264_P]));
    }

    #[test]
    fn a_keyframe_without_in_band_parameter_sets_gets_them_prepended() {
        let (mut live, tx, _end) = source(Codec::H264);
        tx.send(key(0)).unwrap();
        tx.send(au(annex_b(&[&H264_IDR]), true, Some(2_000_000)))
            .unwrap();
        assert!(matches!(live.next(None), LiveEvent::Format(_)));
        assert!(matches!(live.next(None), LiveEvent::Unit(_)));
        let LiveEvent::Unit(k) = live.next(None) else {
            panic!("second keyframe");
        };
        assert_eq!(k.data, annex_b(&[&H264_SPS, &H264_PPS, &H264_IDR]));
    }

    #[test]
    fn a_keyframe_with_only_the_sps_in_band_gets_the_pps_prepended_once() {
        let (mut live, tx, _end) = source(Codec::H264);
        tx.send(key(0)).unwrap();
        tx.send(au(annex_b(&[&H264_SPS, &H264_IDR]), true, Some(1)))
            .unwrap();
        assert!(matches!(live.next(None), LiveEvent::Format(_)));
        assert!(matches!(live.next(None), LiveEvent::Unit(_)));
        let LiveEvent::Unit(k) = live.next(None) else {
            panic!("second keyframe");
        };
        assert_eq!(k.data, annex_b(&[&H264_PPS, &H264_SPS, &H264_IDR]));
    }

    #[test]
    fn units_before_the_first_parameter_sets_are_dropped() {
        let (mut live, tx, _end) = source(Codec::H264);
        tx.send(delta(0)).unwrap();
        tx.send(au(annex_b(&[&H264_IDR]), true, Some(10))).unwrap();
        tx.send(key(20)).unwrap();
        assert!(matches!(live.next(None), LiveEvent::Format(_)));
        let LiveEvent::Unit(k) = live.next(None) else {
            panic!("first delivered unit");
        };
        assert!(k.keyframe);
        assert_eq!(k.pts_us, 0);
    }

    #[test]
    fn a_new_parameter_set_announces_a_new_format() {
        let (mut live, tx, _end) = source(Codec::H264);
        let other_pps = [0x68, 0xEE, 0x3C, 0x80];
        tx.send(key(0)).unwrap();
        tx.send(au(
            annex_b(&[&H264_SPS, &other_pps, &H264_IDR]),
            true,
            Some(5),
        ))
        .unwrap();
        assert!(matches!(live.next(None), LiveEvent::Format(_)));
        assert!(matches!(live.next(None), LiveEvent::Unit(_)));
        let LiveEvent::Format(f) = live.next(None) else {
            panic!("second format");
        };
        assert_eq!(f.parameter_sets[1], other_pps.to_vec());
        assert!(matches!(live.next(None), LiveEvent::Unit(_)));
    }

    #[test]
    fn identical_keyframe_parameters_do_not_repeat_the_format() {
        let (mut live, tx, _end) = source(Codec::H264);
        tx.send(key(0)).unwrap();
        tx.send(key(1)).unwrap();
        assert!(matches!(live.next(None), LiveEvent::Format(_)));
        assert!(matches!(live.next(None), LiveEvent::Unit(_)));
        assert!(matches!(live.next(None), LiveEvent::Unit(_)));
    }

    #[test]
    fn h265_keyframes_carry_vps_sps_pps_in_that_order() {
        let (mut live, tx, _end) = source(Codec::H265);
        let vps = [0x40, 0x01, 0x0C];
        let sps = [0x42, 0x01, 0x01];
        let pps = [0x44, 0x01, 0xC1];
        let idr = [0x26, 0x01, 0xAF];
        // The PPS comes first in the stream: the format still lists VPS, SPS, PPS.
        tx.send(au(annex_b(&[&pps, &vps, &sps, &idr]), true, Some(0)))
            .unwrap();
        let LiveEvent::Format(f) = live.next(None) else {
            panic!("format");
        };
        assert_eq!(
            f.parameter_sets,
            vec![vps.to_vec(), sps.to_vec(), pps.to_vec()]
        );
    }

    #[test]
    fn pts_is_monotonic_and_a_missing_pts_repeats_the_last() {
        let (mut live, tx, _end) = source(Codec::H264);
        tx.send(key(500)).unwrap();
        tx.send(au(annex_b(&[&H264_P]), false, None)).unwrap();
        tx.send(delta(400)).unwrap();
        tx.send(delta(600)).unwrap();
        assert!(matches!(live.next(None), LiveEvent::Format(_)));
        let mut pts = Vec::new();
        for _ in 0..4 {
            let LiveEvent::Unit(u) = live.next(None) else {
                panic!("unit");
            };
            pts.push(u.pts_us);
        }
        assert_eq!(pts, vec![0, 0, 0, 100]);
    }

    #[test]
    fn the_end_reason_follows_the_last_unit_and_sticks() {
        let (mut live, tx, end) = source(Codec::H264);
        tx.send(key(0)).unwrap();
        end.send(LiveEnd::Error("boom".into())).unwrap();
        drop(tx);
        assert!(matches!(live.next(None), LiveEvent::Format(_)));
        assert!(matches!(live.next(None), LiveEvent::Unit(_)));
        let again = LiveEvent::End(LiveEnd::Error("boom".into()));
        assert_eq!(live.next(None), again);
        assert_eq!(live.next(None), again);
    }

    #[test]
    fn a_pump_that_vanishes_without_a_reason_counts_as_ended() {
        let (mut live, tx, end) = source(Codec::H264);
        drop(tx);
        drop(end);
        assert_eq!(live.next(None), LiveEvent::End(LiveEnd::Ended));
    }

    #[test]
    fn next_times_out_while_the_stream_is_quiet() {
        let (mut live, _tx, _end) = source(Codec::H264);
        assert_eq!(
            live.next(Some(Duration::from_millis(20))),
            LiveEvent::Timeout
        );
    }

    /// Answers the first request on a loopback port with `status`, then closes.
    async fn refuse_with(status: &str) -> Url {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("rtsp://{}/live", listener.local_addr().unwrap())).unwrap();
        let reply = format!("RTSP/1.0 {status}\r\nCSeq: 1\r\n\r\n");
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf).await;
            s.write_all(reply.as_bytes()).await.unwrap();
        });
        url
    }

    #[tokio::test]
    async fn open_rtsp_reports_the_server_status() {
        let url = refuse_with("404 Not Found").await;
        let err = open_rtsp(url, None, None, false).await.err();
        assert_eq!(err, Some(LiveEnd::Status(404)));
    }

    #[tokio::test]
    async fn open_rtsp_reports_an_unreachable_server_as_an_error() {
        // Bind then drop: nothing listens on the port any more.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("rtsp://{}/live", listener.local_addr().unwrap())).unwrap();
        drop(listener);
        let err = open_rtsp(url, None, None, false).await.err();
        assert!(matches!(err, Some(LiveEnd::Error(_))), "{err:?}");
    }
}
