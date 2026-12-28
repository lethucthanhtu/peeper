//! One live stream: RTSP demux task, decoder thread and `FrameSlot` hand-off.
//!
//! `Pipeline::start` spawns a tokio task that connects and demuxes (see [`crate::demux`]) or serves
//! a named pipe a bridge helper writes into (see [`crate::pipe`]) and,
//! once the codec is known, a decoder `std::thread` fed through a bounded queue. The decoder picks
//! the decode path at the first keyframe (`path::select_path`), opens D3D11VA or FFmpeg CPU
//! decode, scales every frame to the tile size and puts it in the current slot. Events go
//! out through a tokio channel with `try_send`, so the pipeline never blocks on the UI.

pub mod decode_cpu;
pub mod decode_hw;
pub(crate) mod sharp;

use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use camdeck_core::caps::{Codec, DecodeMode};
use camdeck_core::error::{Error, MediaError};
use camdeck_core::frame::{BufPool, CropRect, DecodedFrame, FrameSlot, RepaintFn, TileSize};
use camdeck_core::source::SourceDescriptor;
use camdeck_core::sync::lock;
use secrecy::SecretString;
use tokio::sync::{mpsc, oneshot};

use self::decode_cpu::CpuDecoder;
use self::decode_hw::{DeviceProbe, HwDecoder};
use crate::audio::{AudioAnalyzer, AudioPacket, AudioTap};
use crate::demux::{AccessUnit, ConnectError, QUEUE_DEPTH, RtspStream, Tap, sps_profile};
use crate::device_manager::DeviceManager;
use crate::path::{
    CpuReason, DecodePath, DecoderInfo, GpuProbe, HwFallbackLog, PathChoice, Profile, open_hw,
    select_decode,
};
use crate::pipe_common::Timing;
use crate::recorder::Recorder;

/// How long the decoder thread waits for an access unit before checking controls.
const DECODER_POLL: Duration = Duration::from_millis(100);

/// One WARN per (adapter, codec, profile) per run, shared by every pipeline.
static HW_FALLBACK_LOG: LazyLock<HwFallbackLog> = LazyLock::new(HwFallbackLog::new);

/// What a pipeline reports to its owner.
#[derive(Debug)]
pub enum PipelineEvent {
    /// The first decoded frame; `w`/`h` are the source dimensions.
    FirstFrame {
        /// What decodes the stream: the GPU adapter, or the CPU and why.
        decoder: DecoderInfo,
        codec: Codec,
        w: u32,
        h: u32,
    },
    Error(MediaError),
    /// The RTSP server refused the session with this status (401, 404, ...).
    RtspStatus(u16),
    /// The stream ended (publisher gone, server closed, or no data for a while).
    Ended,
    /// Hardware decode failed to open or produce a frame; this stream now decodes on the CPU.
    HwFallback(CpuReason),
}

/// Demux counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DemuxStats {
    /// Access units dropped because the decoder queue was full.
    pub dropped_aus: u64,
    /// Access units skipped while waiting for the next random access point.
    pub skips: u64,
}

/// State shared by the handle, the demux task and the decoder thread.
pub(crate) struct Shared {
    frames: AtomicU64,
    pub(crate) skips: AtomicU64,
    pub(crate) dropped: AtomicU64,
    visible: AtomicBool,
    /// `w << 32 | h`.
    target: AtomicU64,
    /// The zoom crop of the source, packed by [`pack_crop`]; full frame by default.
    crop: AtomicU64,
    /// Scale with Lanczos instead of bilinear (CPU path, focused zoomed tile).
    sharp: AtomicBool,
    pub(crate) closed: AtomicBool,
    /// A fatal error was reported; no `Ended` follows.
    failed: AtomicBool,
    slot: Mutex<Option<Arc<FrameSlot>>>,
    /// The active recording of this stream, fed by the demux before the decoder gate.
    record: Mutex<Option<Arc<Recorder>>>,
    /// The tile's audio tap; fed only while this pipeline has a frame slot (is current).
    audio: Mutex<Option<Arc<AudioTap>>>,
    analyzer: Mutex<Option<Arc<AudioAnalyzer>>>,
    #[cfg(feature = "fault-injection")]
    slow_ns: AtomicU64,
}

fn pack(t: TileSize) -> u64 {
    u64::from(t.w) << 32 | u64::from(t.h)
}

fn pack_crop(c: CropRect) -> u64 {
    u64::from(c.left) << 48
        | u64::from(c.top) << 32
        | u64::from(c.right) << 16
        | u64::from(c.bottom)
}

fn unpack_crop(v: u64) -> CropRect {
    CropRect {
        left: (v >> 48) as u16,
        top: (v >> 32) as u16,
        right: (v >> 16) as u16,
        bottom: v as u16,
    }
}

/// A source rectangle in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CropPx {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) w: u32,
    pub(crate) h: u32,
}

impl CropPx {
    pub(crate) fn full(src: (u32, u32)) -> CropPx {
        CropPx {
            x: 0,
            y: 0,
            w: src.0,
            h: src.1,
        }
    }

    pub(crate) fn is_full(self, src: (u32, u32)) -> bool {
        self == CropPx::full(src)
    }
}

/// The pixels of a `src` picture that `crop` covers. Edges snap to even pixels so 4:2:0
/// chroma stays aligned; at least 2×2 pixels, always inside the picture.
pub(crate) fn crop_px(crop: CropRect, src: (u32, u32)) -> CropPx {
    if crop.is_full() || src.0 < 4 || src.1 < 4 {
        return CropPx::full(src);
    }
    let (l, t, r, b) = crop.edges();
    let axis = |lo: f32, hi: f32, size: u32| {
        let even = |v: f32| ((v * size as f32 / 2.0).round() as u32 * 2).min(size);
        let a = even(lo).min(size - 2);
        let z = even(hi).clamp(a + 2, size);
        (a, z - a)
    };
    let (x, w) = axis(l, r, src.0);
    let (y, h) = axis(t, b, src.1);
    CropPx { x, y, w, h }
}

/// How the decoder scales one frame: into `tile` pixels, from the `crop` pixels of the
/// source, with Lanczos when `sharp`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Scale {
    pub(crate) tile: TileSize,
    pub(crate) crop: CropPx,
    pub(crate) sharp: bool,
}

impl Shared {
    pub(crate) fn new(slot: Option<Arc<FrameSlot>>, target: TileSize) -> Shared {
        Shared {
            frames: AtomicU64::new(0),
            skips: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            visible: AtomicBool::new(true),
            target: AtomicU64::new(pack(target)),
            crop: AtomicU64::new(pack_crop(CropRect::FULL)),
            sharp: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            slot: Mutex::new(slot),
            record: Mutex::new(None),
            audio: Mutex::new(None),
            analyzer: Mutex::new(None),
            #[cfg(feature = "fault-injection")]
            slow_ns: AtomicU64::new(0),
        }
    }

    pub(crate) fn frames(&self) -> u64 {
        self.frames.load(Relaxed)
    }

    pub(crate) fn skips(&self) -> u64 {
        self.skips.load(Relaxed)
    }

    pub(crate) fn target(&self) -> TileSize {
        let v = self.target.load(Relaxed);
        TileSize {
            w: (v >> 32) as u32,
            h: v as u32,
        }
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.closed.load(Relaxed)
    }

    pub(crate) fn crop(&self) -> CropRect {
        unpack_crop(self.crop.load(Relaxed))
    }

    pub(crate) fn sharp(&self) -> bool {
        self.sharp.load(Relaxed)
    }

    fn slot(&self) -> Option<Arc<FrameSlot>> {
        lock(&self.slot).clone()
    }

    fn set_slot(&self, slot: Option<Arc<FrameSlot>>) {
        *lock(&self.slot) = slot;
    }

    /// Hands an access unit to the active recording, if any. Never blocks.
    pub(crate) fn tap(&self, codec: Codec, au: &AccessUnit) {
        let rec = lock(&self.record).clone();
        if let Some(rec) = rec {
            rec.push(codec, au);
        }
    }

    fn set_recorder(&self, rec: Option<Arc<Recorder>>) {
        *lock(&self.record) = rec;
    }

    fn audio(&self) -> Option<Arc<AudioTap>> {
        lock(&self.audio).clone()
    }

    fn set_audio(&self, tap: Option<Arc<AudioTap>>) {
        *lock(&self.audio) = tap;
    }

    fn analyzer(&self) -> Option<Arc<AudioAnalyzer>> {
        lock(&self.analyzer).clone()
    }

    fn set_analyzer(&self, analyzer: Option<Arc<AudioAnalyzer>>) {
        *lock(&self.analyzer) = analyzer;
    }

    /// Hands an audio packet to the recording (AAC only) and, while this pipeline is the
    /// shown one, to the tile's audio tap. Never blocks.
    pub(crate) fn tap_audio(&self, pkt: AudioPacket) {
        let rec = lock(&self.record).clone();
        if let Some(rec) = rec {
            rec.push_audio(&pkt);
        }
        if let Some(analyzer) = self.analyzer() {
            analyzer.push(pkt.clone());
        }
        if self.slot().is_some()
            && let Some(tap) = self.audio()
        {
            tap.push(pkt);
        }
    }

    /// A frame with stream time `pts_us` was decoded for display: the audio clock anchor.
    fn video_shown(&self, pts_us: Option<i64>) {
        if pts_us.is_some()
            && self.slot().is_some()
            && self.visible.load(Relaxed)
            && let Some(tap) = self.audio()
        {
            tap.video_shown(pts_us);
        }
    }
}

impl Tap for Shared {
    fn is_closed(&self) -> bool {
        Shared::is_closed(self)
    }

    fn tap(&self, codec: Codec, au: &AccessUnit) {
        Shared::tap(self, codec, au);
    }

    fn tap_audio(&self, pkt: AudioPacket) {
        Shared::tap_audio(self, pkt);
    }

    fn on_skip(&self) {
        self.skips.fetch_add(1, Relaxed);
    }

    fn on_drop(&self) {
        self.dropped.fetch_add(1, Relaxed);
    }
}

/// Decoder-side frame sink: counts frames and hands tile-sized BGRA to the slot.
pub(crate) struct Output<'a> {
    shared: &'a Shared,
    pool: &'a BufPool,
    repaint: &'a RepaintFn,
    seq: &'a mut u64,
    first_src: &'a mut Option<(u32, u32)>,
}

impl Output<'_> {
    /// Access units dropped so far because the decoder queue was full.
    pub(crate) fn dropped(&self) -> u64 {
        self.shared.dropped.load(Relaxed)
    }

    /// An access unit skipped by the decoder (waiting for a keyframe).
    pub(crate) fn skipped(&mut self) {
        self.shared.skips.fetch_add(1, Relaxed);
    }

    /// One decoded frame of source size `src` with sample aspect ratio `sar` (num, den;
    /// 0 when unknown). When the tile is visible and has a slot, `fill` writes packed BGRA
    /// (`stride = tile.w * 4`) into a pooled buffer, which then replaces the slot's frame.
    /// `tile` is the picture fitted inside the tile target, so the aspect ratio is kept.
    /// With a zoom crop set, `fill` scales only the crop's pixels into the tile and the frame
    /// carries the crop it shows (snapped to the pixels actually used).
    pub(crate) fn deliver(
        &mut self,
        src: (u32, u32),
        sar: (i32, i32),
        fill: impl FnOnce(&mut [u8], Scale) -> Result<(), String>,
    ) -> Result<(), String> {
        self.first_src.get_or_insert(src);
        let tile = fit_target(src, sar, self.shared.target());
        let slot = if self.shared.visible.load(Relaxed) && tile.w > 0 && tile.h > 0 {
            self.shared.slot()
        } else {
            None
        };
        if let Some(slot) = slot {
            let stride = tile.w * 4;
            let mut data = self.pool.get(stride as usize * tile.h as usize);
            let crop = crop_px(self.shared.crop(), src);
            let stamped = if crop.is_full(src) {
                CropRect::FULL
            } else {
                let (sw, sh) = (src.0 as f32, src.1 as f32);
                CropRect::from_edges(
                    crop.x as f32 / sw,
                    crop.y as f32 / sh,
                    (crop.x + crop.w) as f32 / sw,
                    (crop.y + crop.h) as f32 / sh,
                )
            };
            let scale = Scale {
                tile,
                crop,
                sharp: self.shared.sharp(),
            };
            fill(&mut data, scale)?;
            *self.seq += 1;
            slot.put(DecodedFrame {
                seq: *self.seq,
                width: tile.w,
                height: tile.h,
                stride,
                crop: stamped,
                data,
            });
            (self.repaint)();
        }
        self.shared.frames.fetch_add(1, Relaxed);
        Ok(())
    }
}

/// The largest size inside `target` with the display aspect ratio of a `src` picture
/// whose pixels are `sar` (num, den) wide; a zero or unknown ratio means square pixels.
pub(crate) fn fit_target(src: (u32, u32), sar: (i32, i32), target: TileSize) -> TileSize {
    if src.0 == 0 || src.1 == 0 || target.w == 0 || target.h == 0 {
        return target;
    }
    let pixel = if sar.0 > 0 && sar.1 > 0 {
        f64::from(sar.0) / f64::from(sar.1)
    } else {
        1.0
    };
    let (dw, dh) = (f64::from(src.0) * pixel, f64::from(src.1));
    let scale = (f64::from(target.w) / dw).min(f64::from(target.h) / dh);
    let px = |v: f64, max: u32| (v * scale).round().clamp(1.0, f64::from(max)) as u32;
    TileSize {
        w: px(dw, target.w),
        h: px(dh, target.h),
    }
}

/// The decoder-owned parts of an [`Output`].
pub(crate) struct OutParts {
    pool: BufPool,
    repaint: RepaintFn,
    seq: u64,
    first_src: Option<(u32, u32)>,
}

impl OutParts {
    fn new(repaint: RepaintFn) -> OutParts {
        OutParts {
            pool: BufPool::new(2),
            repaint,
            seq: 0,
            first_src: None,
        }
    }

    pub(crate) fn output<'a>(&'a mut self, shared: &'a Shared) -> Output<'a> {
        Output {
            shared,
            pool: &self.pool,
            repaint: &self.repaint,
            seq: &mut self.seq,
            first_src: &mut self.first_src,
        }
    }
}

/// A decode path behind the decoder thread.
pub(crate) trait TileDecoder: Send {
    fn path(&self) -> DecodePath;
    /// At least one frame has been decoded.
    fn produced_frame(&self) -> bool;
    /// `Err` is fatal for this decoder.
    fn decode(&mut self, au: &AccessUnit, out: &mut Output<'_>) -> Result<(), String>;
    /// The latest frame as a full-resolution JPEG; `None` before the first frame.
    fn snapshot_jpeg(&mut self, quality: u8) -> Option<Result<Vec<u8>, String>>;
}

type SnapshotTx = oneshot::Sender<Result<Vec<u8>, Error>>;

enum Ctrl {
    Snapshot(u8, SnapshotTx),
    Stop,
    Resume(u64),
}

/// Starts live pipelines.
pub struct Pipeline;

impl Pipeline {
    /// Starts demuxing and decoding `desc` into `slot`. Must be called inside a tokio
    /// runtime. Failures arrive as events; RTSP and named-pipe sources are supported, an
    /// HTTP source reports `Error(MediaError::Unsupported)`.
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        desc: SourceDescriptor,
        secret: Option<SecretString>,
        slot: Arc<FrameSlot>,
        repaint: RepaintFn,
        target: TileSize,
        decode_mode: DecodeMode,
        env_cpu: bool,
        gpu: Option<Arc<DeviceManager>>,
        events: mpsc::Sender<PipelineEvent>,
    ) -> PipelineHandle {
        let shared = Arc::new(Shared::new(Some(slot), target));
        let (ctrl_tx, ctrl_rx) = std::sync::mpsc::channel();
        let task = match desc {
            SourceDescriptor::Rtsp {
                url, auth, quirks, ..
            } => {
                let cfg = DecoderCfg {
                    shared: shared.clone(),
                    events: events.clone(),
                    ctrl: ctrl_rx,
                    repaint,
                    decode_mode,
                    env_cpu,
                    gpu,
                };
                let username = auth.and_then(|a| a.username);
                let shared = shared.clone();
                Some(tokio::spawn(async move {
                    let url = url.as_url().clone();
                    run_demux(
                        url,
                        username,
                        secret,
                        quirks.lenient_sdp,
                        shared,
                        events,
                        cfg,
                    )
                    .await;
                }))
            }
            SourceDescriptor::Pipe { name } => {
                let cfg = DecoderCfg {
                    shared: shared.clone(),
                    events: events.clone(),
                    ctrl: ctrl_rx,
                    repaint,
                    decode_mode,
                    env_cpu,
                    gpu,
                };
                let shared = shared.clone();
                Some(tokio::spawn(async move {
                    run_pipe(name, Timing::default(), shared, events, cfg).await;
                }))
            }
            SourceDescriptor::Http { .. } => {
                tracing::info!(
                    "{}",
                    Error::NotSupported {
                        capability: camdeck_core::caps::CapabilityKind::Live
                    }
                );
                shared.failed.store(true, Relaxed);
                let _ = events.try_send(PipelineEvent::Error(MediaError::Unsupported));
                None
            }
        };
        PipelineHandle {
            shared,
            ctrl: ctrl_tx,
            task,
        }
    }
}

async fn run_demux(
    url: url::Url,
    username: Option<String>,
    secret: Option<SecretString>,
    lenient: bool,
    shared: Arc<Shared>,
    events: mpsc::Sender<PipelineEvent>,
    cfg: DecoderCfg,
) {
    let stream = match RtspStream::connect(url, username.as_deref(), secret.as_ref(), lenient).await
    {
        Ok(s) => s,
        Err(e) => {
            shared.failed.store(true, Relaxed);
            let ev = match e {
                ConnectError::Status(code) => PipelineEvent::RtspStatus(code),
                ConnectError::Media(m) => PipelineEvent::Error(m),
            };
            let _ = events.try_send(ev);
            return;
        }
    };
    if shared.is_closed() {
        return;
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(QUEUE_DEPTH);
    let codec = stream.codec;
    let spawned = std::thread::Builder::new()
        .name("camdeck-decode".into())
        .spawn(move || DecoderThread::new(cfg, codec, rx).run());
    if let Err(e) = spawned {
        shared.failed.store(true, Relaxed);
        let _ = events.try_send(PipelineEvent::Error(MediaError::Decoder(format!(
            "spawn decoder thread: {e}"
        ))));
        return;
    }
    let res = stream.pump(tx, &*shared).await;
    if shared.is_closed() || shared.failed.load(Relaxed) {
        return;
    }
    let _ = events.try_send(match res {
        Ok(()) => PipelineEvent::Ended,
        Err(e) => PipelineEvent::Error(e),
    });
}

/// Serves a named pipe and feeds the decoder thread, which starts with the first video record.
async fn run_pipe(
    name: String,
    timing: Timing,
    shared: Arc<Shared>,
    events: mpsc::Sender<PipelineEvent>,
    cfg: DecoderCfg,
) {
    let start = |codec: Codec| {
        let (tx, rx) = std::sync::mpsc::sync_channel(QUEUE_DEPTH);
        std::thread::Builder::new()
            .name("camdeck-decode".into())
            .spawn(move || DecoderThread::new(cfg, codec, rx).run())
            .map(|_| tx)
            .map_err(|e| MediaError::Decoder(format!("spawn decoder thread: {e}")))
    };
    let res = crate::pipe::pump(&name, timing, &*shared, start).await;
    if shared.is_closed() || shared.failed.load(Relaxed) {
        return;
    }
    if res.is_err() {
        shared.failed.store(true, Relaxed);
    }
    let _ = events.try_send(match res {
        Ok(()) => PipelineEvent::Ended,
        Err(e) => PipelineEvent::Error(e),
    });
}

struct DecoderCfg {
    shared: Arc<Shared>,
    events: mpsc::Sender<PipelineEvent>,
    ctrl: Receiver<Ctrl>,
    repaint: RepaintFn,
    decode_mode: DecodeMode,
    env_cpu: bool,
    gpu: Option<Arc<DeviceManager>>,
}

/// Hardware decoder context kept for the fallback WARN and device-loss reports.
struct HwInfo {
    adapter: String,
    profile: Profile,
    generation: u64,
}

struct DecoderThread {
    cfg: DecoderCfg,
    codec: Codec,
    rx: Receiver<AccessUnit>,
    out: OutParts,
    dec: Option<Box<dyn TileDecoder>>,
    hw: Option<HwInfo>,
    /// What the current decoder is, reported with the first frame.
    info: Option<DecoderInfo>,
    /// (profile, w, h) the current decoder was opened for.
    opened_for: Option<(Profile, u32, u32)>,
    /// Waiting for `resume_decoder` (device loss or `stop_decoder`).
    stopped: bool,
    first_sent: bool,
    pending_snapshots: Vec<(u8, SnapshotTx)>,
}

enum Flow {
    Continue,
    Exit,
}

impl DecoderThread {
    fn new(cfg: DecoderCfg, codec: Codec, rx: Receiver<AccessUnit>) -> DecoderThread {
        let out = OutParts::new(cfg.repaint.clone());
        DecoderThread {
            cfg,
            codec,
            rx,
            out,
            dec: None,
            hw: None,
            info: None,
            opened_for: None,
            stopped: false,
            first_sent: false,
            pending_snapshots: Vec::new(),
        }
    }

    fn run(mut self) {
        loop {
            if self.cfg.shared.is_closed() {
                return;
            }
            loop {
                match self.cfg.ctrl.try_recv() {
                    Ok(c) => self.control(c),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
            match self.rx.recv_timeout(DECODER_POLL) {
                Ok(au) => {
                    if let Flow::Exit = self.access_unit(au) {
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.serve_snapshots();
        }
    }

    fn control(&mut self, c: Ctrl) {
        match c {
            Ctrl::Snapshot(q, tx) => self.pending_snapshots.push((q, tx)),
            Ctrl::Stop => {
                self.dec = None;
                self.hw = None;
                self.stopped = true;
            }
            Ctrl::Resume(generation) => {
                tracing::debug!(generation, "decoder resumed");
                self.dec = None;
                self.hw = None;
                self.stopped = false;
            }
        }
    }

    fn serve_snapshots(&mut self) {
        if self.pending_snapshots.is_empty() {
            return;
        }
        let Some(dec) = self.dec.as_mut() else {
            return;
        };
        let mut still = Vec::new();
        for (q, tx) in self.pending_snapshots.drain(..) {
            match dec.snapshot_jpeg(q) {
                Some(r) => {
                    let _ = tx.send(r.map_err(|e| Error::Media(MediaError::Decoder(e))));
                }
                None => still.push((q, tx)),
            }
        }
        self.pending_snapshots = still;
    }

    fn fatal(&mut self, e: MediaError) -> Flow {
        self.cfg.shared.failed.store(true, Relaxed);
        let _ = self.cfg.events.try_send(PipelineEvent::Error(e));
        Flow::Exit
    }

    fn access_unit(&mut self, au: AccessUnit) -> Flow {
        #[cfg(feature = "fault-injection")]
        {
            let ns = self.cfg.shared.slow_ns.load(Relaxed);
            if ns > 0 {
                std::thread::sleep(Duration::from_nanos(ns));
            }
        }
        if self.stopped {
            self.cfg.shared.skips.fetch_add(1, Relaxed);
            return Flow::Continue;
        }
        if au.is_key {
            let key = (sps_profile(self.codec, &au.data), au.w, au.h);
            // New parameter sets: reopen only the decoder, the session stays.
            if self.dec.is_some() && self.opened_for.is_some_and(|o| o != key) {
                tracing::debug!(?key, "stream parameters changed; reopening the decoder");
                self.dec = None;
                self.hw = None;
            }
        }
        if self.dec.is_none() {
            if !au.is_key {
                self.cfg.shared.skips.fetch_add(1, Relaxed);
                return Flow::Continue;
            }
            if let Err(e) = self.open(&au) {
                let m = match e {
                    Error::Media(m) => m,
                    other => MediaError::Decoder(other.to_string()),
                };
                return self.fatal(m);
            }
        }
        let flow = self.decode(&au);
        if let Flow::Exit = flow {
            return flow;
        }
        if !self.first_sent
            && let (Some(dec), Some((w, h))) = (self.dec.as_ref(), self.out.first_src)
        {
            self.first_sent = true;
            let decoder = self.info.clone().unwrap_or(match dec.path() {
                DecodePath::Hw => DecoderInfo::Gpu {
                    adapter: String::new(),
                    adapter_fallback: false,
                },
                DecodePath::Cpu => DecoderInfo::Cpu(CpuReason::NoHardwareGpu),
            });
            let _ = self.cfg.events.try_send(PipelineEvent::FirstFrame {
                decoder,
                codec: self.codec,
                w,
                h,
            });
        }
        Flow::Continue
    }

    fn decode(&mut self, au: &AccessUnit) -> Flow {
        let Some(dec) = self.dec.as_mut() else {
            return Flow::Continue;
        };
        let mut out = self.out.output(&self.cfg.shared);
        let Err(e) = dec.decode(au, &mut out) else {
            self.cfg.shared.video_shown(au.pts_us);
            return Flow::Continue;
        };
        if dec.path() == DecodePath::Cpu {
            return self.fatal(MediaError::Decoder(e));
        }
        if !dec.produced_frame() {
            // Step 4 of path selection: the GPU could not decode this stream.
            self.fall_back_to_cpu(&e, CpuReason::NoFirstFrame);
            return match CpuDecoder::open(self.codec) {
                Ok(cpu) => {
                    self.dec = Some(Box::new(cpu));
                    Flow::Continue
                }
                Err(e) => self.fatal(MediaError::Decoder(e)),
            };
        }
        let removed = self
            .cfg
            .gpu
            .as_ref()
            .and_then(|g| g.device())
            .is_some_and(|(d, _)| d.removed_reason().is_some());
        if removed {
            let generation = self.hw.as_ref().map_or(0, |h| h.generation);
            tracing::info!(generation, error = %e, "GPU device lost; waiting for recovery");
            if let Some(g) = &self.cfg.gpu {
                g.report_lost(generation);
            }
            self.dec = None;
            self.hw = None;
            self.stopped = true;
            return Flow::Continue;
        }
        self.fatal(MediaError::Decoder(e))
    }

    /// One fallback per stream open (no retry loop). GPU mode warns (once per adapter, codec
    /// and profile); Auto falls back quietly.
    fn fall_back_to_cpu(&mut self, why: &str, reason: CpuReason) {
        let (adapter, profile) = self
            .hw
            .take()
            .map_or((String::new(), Profile::Other), |h| (h.adapter, h.profile));
        tracing::debug!(error = why, "hardware decode failed; using the CPU path");
        if reason.is_warning(self.cfg.decode_mode) {
            HW_FALLBACK_LOG.warn_once(&adapter, self.codec, profile);
        } else {
            tracing::info!(%reason, adapter, "hardware decode failed; using the CPU path");
        }
        self.info = Some(DecoderInfo::Cpu(reason.clone()));
        let _ = self.cfg.events.try_send(PipelineEvent::HwFallback(reason));
    }

    fn open(&mut self, au: &AccessUnit) -> Result<(), Error> {
        let profile = sps_profile(self.codec, &au.data);
        self.opened_for = Some((profile, au.w, au.h));
        let cpu_forced = self.cfg.env_cpu || self.cfg.decode_mode == DecodeMode::Cpu;
        let device = if cpu_forced {
            None
        } else {
            self.cfg.gpu.as_ref().and_then(|g| g.device())
        };
        let generation = device.as_ref().map_or(0, |(_, g)| *g);
        let device_fallback = device
            .as_ref()
            .is_some_and(|(d, _)| d.preferred_adapter_missing());
        let d3d = device.and_then(|(d, _)| d.d3d11_device());
        let probe = DeviceProbe(d3d.clone());
        let choice = select_decode(
            self.cfg.decode_mode,
            self.cfg.env_cpu,
            &probe,
            Some(self.codec),
            profile,
            au.w,
            au.h,
        )?;
        let adapter = probe.adapter().map(|a| a.name).unwrap_or_default();
        if choice == PathChoice::Hw {
            self.hw = Some(HwInfo {
                adapter: adapter.clone(),
                profile,
                generation,
            });
        }
        let codec = self.codec;
        let (info, hw) = open_hw(choice, &adapter, device_fallback, || {
            let d3d = d3d.as_ref().ok_or_else(|| "no D3D11 device".to_owned())?;
            HwDecoder::open(d3d, codec)
        });
        if let Some(hw) = hw {
            self.info = Some(info);
            self.dec = Some(Box::new(hw));
            return Ok(());
        }
        match info {
            DecoderInfo::Cpu(reason @ CpuReason::OpenFailed(_)) => {
                self.fall_back_to_cpu(&reason.to_string(), reason);
            }
            other => {
                self.hw = None;
                self.info = Some(other);
            }
        }
        let cpu = CpuDecoder::open(self.codec).map_err(|e| Error::Media(MediaError::Decoder(e)))?;
        self.dec = Some(Box::new(cpu));
        Ok(())
    }
}

/// Controls one running pipeline. Dropping it closes the pipeline.
pub struct PipelineHandle {
    shared: Arc<Shared>,
    ctrl: Sender<Ctrl>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl PipelineHandle {
    /// The tile size frames are scaled to; `0` in either dimension skips the hand-off.
    pub fn set_target(&self, target: TileSize) {
        self.shared.target.store(pack(target), Relaxed);
    }

    /// The part of the source to decode into the tile (digital zoom); [`CropRect::FULL`] for
    /// the whole picture. `sharp` asks for Lanczos scaling where the decode path has it.
    /// Takes effect with the next frame.
    pub fn set_crop(&self, crop: CropRect, sharp: bool) {
        self.shared.crop.store(pack_crop(crop), Relaxed);
        self.shared.sharp.store(sharp, Relaxed);
    }

    /// `false` keeps decoding (references stay valid) but skips scale, readback and hand-off.
    pub fn set_visible(&self, visible: bool) {
        self.shared.visible.store(visible, Relaxed);
    }

    /// Drops the decoder (device loss or paused recording tile); access units are discarded
    /// until `resume_decoder`.
    pub fn stop_decoder(&self) {
        let _ = self.ctrl.send(Ctrl::Stop);
    }

    /// Reopens decoding at the next keyframe on device generation `generation`.
    pub fn resume_decoder(&self, generation: u64) {
        let _ = self.ctrl.send(Ctrl::Resume(generation));
    }

    /// A full-resolution JPEG of the latest frame (or of the first one, if none yet).
    /// The receiver errors if the pipeline ends first.
    pub fn snapshot_jpeg(&self, quality: u8) -> oneshot::Receiver<Result<Vec<u8>, Error>> {
        let (tx, rx) = oneshot::channel();
        let _ = self.ctrl.send(Ctrl::Snapshot(quality, tx));
        rx
    }

    /// Where frames go; `None` keeps decoding without a hand-off.
    pub fn set_slot(&self, slot: Option<Arc<FrameSlot>>) {
        self.shared.set_slot(slot);
    }

    /// Where the demuxed stream is also recorded; `None` detaches it (without stopping it).
    pub fn set_recorder(&self, rec: Option<Arc<Recorder>>) {
        self.shared.set_recorder(rec);
    }

    /// The tile's audio tap; audio reaches it only while this pipeline has a frame slot.
    pub fn set_audio(&self, tap: Option<Arc<AudioTap>>) {
        self.shared.set_audio(tap);
    }

    /// Attaches an independent preview speech analyzer to compressed audio packets.
    pub fn set_analyzer(&self, analyzer: Option<Arc<AudioAnalyzer>>) {
        self.shared.set_analyzer(analyzer);
    }

    /// Stops the demux task and the decoder thread. Idempotent.
    pub fn close(&mut self) {
        self.shared.closed.store(true, Relaxed);
        self.shared.set_recorder(None);
        self.shared.set_analyzer(None);
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }

    /// Decoded frames so far (visible or not).
    pub fn frames(&self) -> u64 {
        self.shared.frames()
    }

    pub fn stats(&self) -> DemuxStats {
        DemuxStats {
            dropped_aus: self.shared.dropped.load(Relaxed),
            skips: self.shared.skips(),
        }
    }

    /// Test hook: sleeps this long per access unit in the decoder thread.
    #[cfg(feature = "fault-injection")]
    pub fn debug_slow_decoder(&self, per_au: Duration) {
        let ns = u64::try_from(per_au.as_nanos()).unwrap_or(u64::MAX);
        self.shared.slow_ns.store(ns, Relaxed);
    }
}

impl Drop for PipelineHandle {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn test_output() -> (Shared, OutParts) {
        let shared = Shared::new(
            Some(Arc::new(FrameSlot::default())),
            TileSize { w: 4, h: 2 },
        );
        (shared, OutParts::new(Arc::new(|| {})))
    }

    #[test]
    fn deliver_fills_the_slot_and_counts() {
        let slot = Arc::new(FrameSlot::default());
        let (shared, mut parts) = test_output();
        shared.set_slot(Some(slot.clone()));
        let mut out = parts.output(&shared);
        out.deliver((1280, 720), (0, 0), |dst, scale| {
            let tile = scale.tile;
            assert_eq!(scale.crop, CropPx::full((1280, 720)));
            assert!(!scale.sharp);
            assert_eq!(dst.len(), (tile.w * tile.h * 4) as usize);
            dst.fill(7);
            Ok(())
        })
        .unwrap();
        let f = slot.take().expect("frame in slot");
        assert_eq!((f.width, f.height, f.stride, f.seq), (4, 2, 16, 1));
        assert!(f.crop.is_full());
        assert!(f.data.iter().all(|&b| b == 7));
        assert_eq!(shared.frames(), 1);
        assert_eq!(parts.first_src, Some((1280, 720)));
    }

    #[test]
    fn fitted_target_keeps_the_picture_aspect_at_any_window_size() {
        // Whole pixels round the short side by up to 0.5 px, so 0.5% holds from about 100 px.
        let tiles = [
            (960, 540),
            (1920, 1080),
            (2400, 200),
            (360, 2400),
            (500, 500),
            (3840, 1000),
        ];
        for src in [(1920, 1080), (2560, 1440), (640, 480), (1280, 960)] {
            let want = src.0 as f64 / src.1 as f64;
            for (w, h) in tiles {
                let t = fit_target(src, (1, 1), TileSize { w, h });
                assert!(
                    t.w <= w && t.h <= h && (t.w == w || t.h == h),
                    "{src:?} in {w}x{h}: {t:?}"
                );
                let got = f64::from(t.w) / f64::from(t.h);
                assert!(
                    (got / want - 1.0).abs() < 0.005,
                    "{src:?} in {w}x{h}: {t:?}"
                );
            }
        }
    }

    #[test]
    fn fitted_target_uses_the_sample_aspect_ratio() {
        // 704x576 PAL with 12:11 pixels is shown as 768x576, i.e. 4:3.
        let t = fit_target((704, 576), (12, 11), TileSize { w: 1600, h: 600 });
        assert_eq!(t, TileSize { w: 800, h: 600 });
        // An unknown ratio (0/1) means square pixels.
        let t = fit_target((1280, 720), (0, 1), TileSize { w: 1000, h: 1000 });
        assert_eq!(t, TileSize { w: 1000, h: 563 });
    }

    #[test]
    fn deliver_letterboxes_into_a_tile_of_another_shape() {
        let slot = Arc::new(FrameSlot::default());
        let (shared, mut parts) = test_output();
        shared.set_slot(Some(slot.clone()));
        shared
            .target
            .store(pack(TileSize { w: 960, h: 960 }), Relaxed);
        let mut out = parts.output(&shared);
        out.deliver((1280, 720), (1, 1), |dst, scale| {
            assert_eq!(scale.tile, TileSize { w: 960, h: 540 });
            assert_eq!(dst.len(), 960 * 540 * 4);
            Ok(())
        })
        .unwrap();
        let f = slot.take().expect("frame in slot");
        assert_eq!((f.width, f.height, f.stride), (960, 540, 3840));
    }

    #[test]
    fn invisible_or_slotless_still_counts_without_filling() {
        let (shared, mut parts) = test_output();
        shared.visible.store(false, Relaxed);
        parts
            .output(&shared)
            .deliver((8, 8), (1, 1), |_, _| panic!("filled while invisible"))
            .unwrap();
        shared.visible.store(true, Relaxed);
        shared.set_slot(None);
        parts
            .output(&shared)
            .deliver((8, 8), (1, 1), |_, _| panic!("filled without a slot"))
            .unwrap();
        assert_eq!(shared.frames(), 2);
    }

    #[test]
    fn crop_px_snaps_to_even_pixels_inside_the_picture() {
        assert_eq!(
            crop_px(CropRect::FULL, (1920, 1080)),
            CropPx::full((1920, 1080))
        );
        let c = crop_px(CropRect::from_edges(0.25, 0.25, 0.75, 0.75), (1920, 1080));
        assert_eq!(
            c,
            CropPx {
                x: 480,
                y: 270,
                w: 960,
                h: 540
            }
        );
        // Odd edges snap to even pixels.
        let c = crop_px(CropRect::from_edges(0.1, 0.1, 0.3, 0.3), (101, 51));
        assert!(
            c.x.is_multiple_of(2)
                && c.y.is_multiple_of(2)
                && c.w.is_multiple_of(2)
                && c.h.is_multiple_of(2),
            "{c:?}"
        );
        // A sliver still covers 2×2 pixels inside the picture.
        let c = crop_px(CropRect::from_edges(1.0, 1.0, 1.0, 1.0), (640, 360));
        assert_eq!(
            c,
            CropPx {
                x: 638,
                y: 358,
                w: 2,
                h: 2
            }
        );
        assert_eq!(
            crop_px(CropRect::from_edges(0.5, 0.5, 0.6, 0.6), (2, 2)),
            CropPx::full((2, 2))
        );
    }

    #[test]
    fn deliver_scales_the_crop_and_stamps_the_pixels_used() {
        let slot = Arc::new(FrameSlot::default());
        let (shared, mut parts) = test_output();
        shared.set_slot(Some(slot.clone()));
        shared
            .target
            .store(pack(TileSize { w: 960, h: 540 }), Relaxed);
        shared.crop.store(
            pack_crop(CropRect::from_edges(0.25, 0.25, 0.75, 0.75)),
            Relaxed,
        );
        shared.sharp.store(true, Relaxed);
        let mut out = parts.output(&shared);
        out.deliver((1920, 1080), (1, 1), |_, scale| {
            assert_eq!(scale.tile, TileSize { w: 960, h: 540 });
            assert_eq!(
                scale.crop,
                CropPx {
                    x: 480,
                    y: 270,
                    w: 960,
                    h: 540
                }
            );
            assert!(scale.sharp);
            Ok(())
        })
        .unwrap();
        let f = slot.take().expect("frame in slot");
        let (l, t, r, b) = f.crop.edges();
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert!(near(l, 0.25) && near(t, 0.25) && near(r, 0.75) && near(b, 0.75));
    }

    #[test]
    fn crop_round_trips() {
        let c = CropRect::from_edges(0.1, 0.2, 0.7, 0.9);
        assert_eq!(unpack_crop(pack_crop(c)), c);
        assert_eq!(unpack_crop(pack_crop(CropRect::FULL)), CropRect::FULL);
    }

    #[test]
    fn target_round_trips() {
        let (shared, _) = test_output();
        shared
            .target
            .store(pack(TileSize { w: 960, h: 540 }), Relaxed);
        assert_eq!(shared.target(), TileSize { w: 960, h: 540 });
    }

    #[tokio::test]
    async fn non_rtsp_source_reports_unsupported() {
        let (tx, mut rx) = mpsc::channel(4);
        let _h = Pipeline::start(
            SourceDescriptor::Http {
                kind: camdeck_core::caps::HttpKind::Mjpeg,
                url: url::Url::parse("http://127.0.0.1/fake").unwrap(),
                expires_at: None,
            },
            None,
            Arc::new(FrameSlot::default()),
            Arc::new(|| {}),
            TileSize { w: 4, h: 2 },
            DecodeMode::Cpu,
            true,
            None,
            tx,
        );
        assert!(matches!(
            rx.recv().await,
            Some(PipelineEvent::Error(MediaError::Unsupported))
        ));
    }
}
