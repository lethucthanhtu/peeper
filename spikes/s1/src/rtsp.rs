//! RTSP over TCP with retina: Annex B access units into a bounded queue, skip-to-IDR on overflow.
use crate::metrics::TileStats;
use crate::source::SourceSpec;
use anyhow::{Result, anyhow, bail};
use futures_util::StreamExt;
use retina::client::{
    Credentials, Demuxed, PlayOptions, Session, SessionOptions, SetupOptions, TcpTransportOptions,
    Transport,
};
use retina::codec::{CodecItem, FrameFormat, ParametersRef};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{SyncSender, TrySendError};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    H264,
    H265,
}

impl Codec {
    pub fn as_str(self) -> &'static str {
        match self {
            Codec::H264 => "h264",
            Codec::H265 => "h265",
        }
    }
}

#[derive(Debug, Clone)]
pub struct StreamInfo {
    pub codec: Codec,
    pub width: u32,
    pub height: u32,
    /// Empty: `FrameFormat::SIMPLE` carries the parameter sets in-band (Annex B).
    pub extradata: Vec<u8>,
}

pub struct AccessUnit {
    pub data: Vec<u8>,
    pub is_key: bool,
    pub recv_at: Instant,
    pub new_params: Option<Arc<StreamInfo>>,
}

/// After the queue overflows, drop everything until the next random access point.
#[derive(Debug, Default)]
pub struct IdrGate {
    skipping: bool,
}

impl IdrGate {
    pub fn new() -> Self {
        Self::default()
    }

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

pub struct RtspStream {
    demuxed: Demuxed,
    stream_i: usize,
    info: Arc<StreamInfo>,
}

fn stream_info(codec: Codec, params: Option<ParametersRef<'_>>) -> StreamInfo {
    let (width, height) = match params {
        Some(ParametersRef::Video(v)) => v.pixel_dimensions(),
        _ => (0, 0),
    };
    StreamInfo {
        codec,
        width,
        height,
        extradata: Vec::new(),
    }
}

impl RtspStream {
    /// DESCRIBE, SETUP (interleaved TCP) and PLAY of the first video stream.
    pub async fn connect(spec: &SourceSpec) -> Result<RtspStream> {
        let scrub = |e: retina::Error| anyhow!("{}", spec.scrub(&e.to_string()));
        let creds = spec.password().map(|p| Credentials {
            username: spec.username.clone().unwrap_or_default(),
            password: p.to_owned(),
        });
        let opts = SessionOptions::default()
            .creds(creds)
            .user_agent("camdeck-s1".to_owned());
        let mut session = Session::describe(spec.url.clone(), opts)
            .await
            .map_err(scrub)?;
        let Some(stream_i) = session.streams().iter().position(|s| s.media() == "video") else {
            bail!("{}: no video stream", spec.redacted(0));
        };
        let codec = match session.streams()[stream_i].encoding_name() {
            "h264" => Codec::H264,
            "h265" => Codec::H265,
            other => bail!("unsupported video encoding {other:?}"),
        };
        session
            .setup(
                stream_i,
                SetupOptions::default()
                    .transport(Transport::Tcp(TcpTransportOptions::default()))
                    .frame_format(FrameFormat::SIMPLE),
            )
            .await
            .map_err(scrub)?;
        let info = Arc::new(stream_info(codec, session.streams()[stream_i].parameters()));
        let demuxed = session
            .play(PlayOptions::default())
            .await
            .map_err(scrub)?
            .demuxed()
            .map_err(scrub)?;
        Ok(RtspStream {
            demuxed,
            stream_i,
            info,
        })
    }

    pub fn info(&self) -> Arc<StreamInfo> {
        self.info.clone()
    }

    /// Forwards video access units until an error, end of stream, or the receiver hangs up.
    pub async fn pump(self, tx: SyncSender<AccessUnit>, stats: Arc<TileStats>) -> Result<()> {
        let RtspStream {
            demuxed,
            stream_i,
            info,
        } = self;
        let codec = info.codec;
        let mut s = std::pin::pin!(demuxed);
        let mut gate = IdrGate::new();
        while let Some(item) = s.next().await {
            let item = item.map_err(|e| anyhow!("rtsp: {e}"))?;
            let CodecItem::VideoFrame(frame) = item else {
                continue;
            };
            if frame.stream_id() != stream_i {
                continue;
            }
            let recv_at = Instant::now();
            stats.aus_received.fetch_add(1, Relaxed);
            let is_key = frame.is_random_access_point();
            let new_params = frame
                .has_new_parameters()
                .then(|| Arc::new(stream_info(codec, s.streams()[stream_i].parameters())));
            if !gate.admit(is_key) {
                stats.aus_skipped.fetch_add(1, Relaxed);
                continue;
            }
            let au = AccessUnit {
                data: frame.into_data(),
                is_key,
                recv_at,
                new_params,
            };
            match tx.try_send(au) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) => {
                    gate.on_queue_full();
                    stats.aus_skipped.fetch_add(1, Relaxed);
                }
                Err(TrySendError::Disconnected(_)) => return Ok(()),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idr_gate_passes_until_full() {
        let mut g = IdrGate::new();
        assert!(g.admit(false));
        assert!(g.admit(true));
        assert!(g.admit(false));
    }

    #[test]
    fn idr_gate_drops_until_key_after_full() {
        let mut g = IdrGate::new();
        g.on_queue_full();
        assert!(!g.admit(false));
        assert!(g.admit(true));
        assert!(g.admit(false));
    }
}
