//! Local recording of a live tile (ADR-0013).
//!
//! The demux hands every access unit to [`Recorder::push`] before the decoder's keyframe
//! gate, so decoder drops never show in the file. `push` copies the unit into a bounded
//! queue and never blocks; when the queue is full, units are dropped up to the next
//! keyframe. A writer thread remuxes the Annex B units, without re-encoding, into
//! fragmented MP4 through libavformat's mov muxer (`empty_moov` + `frag_keyframe`), so a
//! crash leaves every finished fragment playable.
//!
//! AAC audio (ADTS records of the EZVIZ pipe or RTSP AAC) is muxed as a second track when
//! the stream carried AAC before the file was opened; its timestamps map onto the video
//! clock through the latest video sample. G.711 is not muxed: the mp4 muxer rejects
//! `pcm_mulaw`/`pcm_alaw` (ADR-0015).
//!
//! Timestamps follow the stream's PTS (RTP / PS) rebased to 0, falling back to the arrival
//! clock when absent or discontinuous. A keyframe with a new codec or new parameter sets
//! (resolution change, reconnect to a different stream) starts a new file. File paths are
//! never logged.
//!
//! A clip export ([`Recorder::start_clip`]) writes one file as `<name>.part`, stops on its
//! own once `limit` of media time is written or the parameter sets change, and renames the
//! file to its final name only on success; cancel and errors delete the `.part` file.

use std::ffi::{CString, c_int};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use camdeck_core::caps::Codec;
use camdeck_core::sync::lock;
use ffmpeg_sys_next as ff;

use crate::adts;
use crate::audio::decode::adts_frames;
use crate::audio::{AudioCodec, AudioPacket};
use crate::demux::{AccessUnit, nal_units};
use crate::pipe_common::sps_dims;
use crate::pipeline::decode_cpu;
use crate::snapshot::{now_parts, safe_name, unique_path};

/// Access units the writer may lag behind (about 5 s at 25 fps).
pub const QUEUE_DEPTH: usize = 128;

/// MP4 stream time base.
const TIME_BASE: ff::AVRational = ff::AVRational {
    num: 1,
    den: 90_000,
};

/// Duration of the very last sample when nothing follows it.
const LAST_SAMPLE: Duration = Duration::from_millis(40);

/// Samples per AAC-LC frame.
const AAC_FRAME: c_int = 1024;

/// Audio that lands this close to where the previous frame ended is written gaplessly.
const AUDIO_SLACK_US: i64 = 100_000;

/// Largest forward step in stream PTS trusted before falling back to the arrival clock.
const MAX_PTS_STEP_US: i64 = 10_000_000;

/// Why a recording stopped early.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordError {
    /// The disk is full.
    DiskFull,
    /// Any other create or write failure.
    Io,
}

/// Where a recording is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordState {
    Recording,
    /// Finished cleanly. The last file written; `None` when no keyframe ever arrived.
    Done(Option<PathBuf>),
    Failed(RecordError),
}

/// `<sanitised camera>_YYYY-MM-DD_HH-MM-SS.mp4` for `at = (year, month, day, hour, min, sec)`.
pub fn recording_file_name(camera: &str, at: (u16, u8, u8, u8, u8, u8)) -> String {
    let base = safe_name(camera);
    let (y, mo, d, h, mi, s) = at;
    format!("{base}_{y:04}-{mo:02}-{d:02}_{h:02}-{mi:02}-{s:02}.mp4")
}

/// What the writer thread receives.
enum Item {
    Video(Packet),
    /// One or more ADTS frames.
    Aac {
        data: Vec<u8>,
        pts_us: Option<i64>,
    },
}

/// AAC stream parameters read from an ADTS header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AacConfig {
    /// The 2-byte AudioSpecificConfig.
    asc: [u8; 2],
    rate: u32,
    channels: u8,
}

impl AacConfig {
    /// The parameters of an ADTS frame; `None` for a broken header or a channel layout
    /// given by a program config element.
    fn from_adts(h: &[u8]) -> Option<AacConfig> {
        if h.len() < adts::HEADER_LEN
            || h[0] != adts::SYNC_0
            || h[1] & adts::SYNC_1_MASK != adts::SYNC_1_MASK
        {
            return None;
        }
        let profile = (h[2] >> 6) & 0x03;
        let sr = (h[2] >> 2) & 0x0F;
        let channels = ((h[2] & 0x01) << 2) | (h[3] >> 6);
        let rate = *adts::RATES.get(usize::from(sr))?;
        if channels == 0 {
            return None;
        }
        let asc =
            (u16::from(profile + 1) << 11) | (u16::from(sr) << 7) | (u16::from(channels) << 3);
        Some(AacConfig {
            asc: asc.to_be_bytes(),
            rate,
            channels,
        })
    }
}

/// The raw AAC payload of an ADTS frame (without its 7- or 9-byte header).
fn adts_payload(frame: &[u8]) -> &[u8] {
    let header = if frame[1] & 0x01 == 1 {
        adts::HEADER_LEN
    } else {
        adts::HEADER_LEN + 2
    };
    frame.get(header..).unwrap_or(&[])
}

/// Fuzz and corpus-test entry: the header and payload readers on one candidate frame.
#[doc(hidden)]
pub fn exercise_adts_frame(frame: &[u8]) {
    let _ = AacConfig::from_adts(frame);
    if frame.len() >= 2 {
        let _ = adts_payload(frame);
    }
}

struct Packet {
    codec: Codec,
    data: Vec<u8>,
    is_key: bool,
    w: u32,
    h: u32,
    /// Stream PTS in microseconds when present (RTP / PS).
    pts_us: Option<i64>,
    /// Arrival time since the recorder's epoch.
    at: Duration,
}

impl Packet {
    fn new(codec: Codec, au: &AccessUnit, at: Duration) -> Packet {
        Packet {
            codec,
            data: au.data.clone(),
            is_key: au.is_key,
            w: au.w,
            h: au.h,
            pts_us: au.pts_us,
            at,
        }
    }
}

/// One recording. Dropping the last reference stops it.
pub struct Recorder {
    tx: Mutex<Option<SyncSender<Item>>>,
    /// The queue overflowed; drop until the next keyframe.
    skipping: AtomicBool,
    state: Arc<Mutex<RecordState>>,
    epoch: Instant,
    thread: Mutex<Option<JoinHandle<()>>>,
    /// Clip export only: set by [`Recorder::cancel`]; the writer deletes the `.part` file.
    cancelled: Arc<AtomicBool>,
    /// Media time written so far, in microseconds.
    written_us: Arc<AtomicI64>,
}

impl std::fmt::Debug for Recorder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recorder")
            .field("state", &self.state())
            .finish_non_exhaustive()
    }
}

impl Recorder {
    /// Creates `dir` if needed and starts the writer thread. The first file is opened at
    /// the first keyframe.
    pub fn start(dir: &Path, camera: &str) -> Result<Arc<Recorder>, RecordError> {
        Self::spawn(dir, camera, None)
    }

    /// Starts a clip export into `dir`: one file written as `<name>.part`, renamed to
    /// `name` (or `name_2`, ... when taken) once `limit` of media time is written or the
    /// recorder is stopped. [`Recorder::cancel`] and errors delete the `.part` file, so a
    /// partial file never carries the final name.
    pub fn start_clip(
        dir: &Path,
        name: &str,
        limit: Duration,
    ) -> Result<Arc<Recorder>, RecordError> {
        let clip = ClipTarget {
            name: name.to_owned(),
            part: dir.join(format!("{name}.part")),
            limit_us: i64::try_from(limit.as_micros()).unwrap_or(i64::MAX),
        };
        Self::spawn(dir, name, Some(clip))
    }

    fn spawn(
        dir: &Path,
        camera: &str,
        clip: Option<ClipTarget>,
    ) -> Result<Arc<Recorder>, RecordError> {
        std::fs::create_dir_all(dir).map_err(|e| io_error(&e))?;
        decode_cpu::init();
        let (tx, rx) = sync_channel(QUEUE_DEPTH);
        let state = Arc::new(Mutex::new(RecordState::Recording));
        let cancelled = Arc::new(AtomicBool::new(false));
        let written_us = Arc::new(AtomicI64::new(0));
        let writer = Writer {
            dir: dir.to_owned(),
            camera: camera.to_owned(),
            first_name_at: Some(now_parts()),
            state: Arc::clone(&state),
            aac: None,
            clip,
            full: false,
            cancelled: Arc::clone(&cancelled),
            written_us: Arc::clone(&written_us),
        };
        let thread = std::thread::Builder::new()
            .name("camdeck-record".into())
            .spawn(move || writer.run(&rx))
            .map_err(|_| RecordError::Io)?;
        Ok(Arc::new(Recorder {
            tx: Mutex::new(Some(tx)),
            skipping: AtomicBool::new(false),
            state,
            epoch: Instant::now(),
            thread: Mutex::new(Some(thread)),
            cancelled,
            written_us,
        }))
    }

    /// Media time written so far.
    pub fn written(&self) -> Duration {
        Duration::from_micros(u64::try_from(self.written_us.load(Relaxed)).unwrap_or(0))
    }

    /// Stops and, for a clip export, deletes the unfinished file. Idempotent.
    pub fn cancel(&self) {
        self.cancelled.store(true, Relaxed);
        self.stop();
    }

    /// When recording started.
    pub fn since(&self) -> Instant {
        self.epoch
    }

    pub fn state(&self) -> RecordState {
        lock(&self.state).clone()
    }

    /// Recording and not yet stopped.
    pub fn is_active(&self) -> bool {
        self.state() == RecordState::Recording && self.sender().is_some()
    }

    /// Queues an access unit; never blocks.
    pub(crate) fn push(&self, codec: Codec, au: &AccessUnit) {
        self.push_at(codec, au, self.epoch.elapsed());
    }

    pub(crate) fn push_at(&self, codec: Codec, au: &AccessUnit, at: Duration) {
        if self.skipping.load(Relaxed) && !au.is_key {
            return;
        }
        let Some(tx) = self.sender() else {
            return;
        };
        match tx.try_send(Item::Video(Packet::new(codec, au, at))) {
            Ok(()) => self.skipping.store(false, Relaxed),
            Err(TrySendError::Full(_)) => self.skipping.store(true, Relaxed),
            Err(TrySendError::Disconnected(_)) => {}
        }
    }

    /// Queues an audio packet; never blocks. Only AAC is recorded. Audio is dropped while
    /// video is skipping to the next keyframe or when the queue is full.
    pub(crate) fn push_audio(&self, pkt: &AudioPacket) {
        if pkt.codec != AudioCodec::Aac || self.skipping.load(Relaxed) {
            return;
        }
        if let Some(tx) = self.sender() {
            let _ = tx.try_send(Item::Aac {
                data: pkt.data.clone(),
                pts_us: pkt.pts_us,
            });
        }
    }

    /// Test only: queues a unit and, when the queue is full, waits for the writer to make
    /// room instead of dropping it, so a test that feeds a whole stream is lossless whatever
    /// the machine load.
    #[cfg(test)]
    fn push_blocking_at(&self, codec: Codec, au: &AccessUnit, at: Duration) {
        if let Some(tx) = self.sender() {
            let _ = tx.send(Item::Video(Packet::new(codec, au, at)));
        }
    }

    /// Test only: [`Recorder::push_audio`] without dropping on a full queue.
    #[cfg(test)]
    fn push_audio_blocking(&self, pkt: &AudioPacket) {
        if let Some(tx) = self.sender() {
            let _ = tx.send(Item::Aac {
                data: pkt.data.clone(),
                pts_us: pkt.pts_us,
            });
        }
    }

    /// Test only: stops, then joins the writer thread. Returning means the writer has
    /// closed the file and published the final state; there is no timeout to outrun.
    #[cfg(test)]
    fn stop_and_join(&self) -> RecordState {
        self.stop();
        let handle = lock(&self.thread).take();
        if let Some(t) = handle {
            t.join().expect("writer thread panicked");
        }
        self.state()
    }

    /// Stops accepting units; the writer drains the queue and closes the file. Idempotent.
    pub fn stop(&self) {
        lock(&self.tx).take();
    }

    /// Stops and waits up to `timeout` for the writer to finish. `true` when it did.
    pub fn stop_and_wait(&self, timeout: Duration) -> bool {
        self.stop();
        let deadline = Instant::now() + timeout;
        loop {
            let mut guard = lock(&self.thread);
            match guard.as_ref() {
                None => return true,
                Some(t) if t.is_finished() => {
                    if let Some(t) = guard.take() {
                        let _ = t.join();
                    }
                    return true;
                }
                Some(_) if Instant::now() >= deadline => return false,
                Some(_) => {}
            }
            drop(guard);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn sender(&self) -> Option<SyncSender<Item>> {
        lock(&self.tx).clone()
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        // The writer finishes on its own once the sender is gone.
        self.stop();
    }
}

fn io_error(e: &std::io::Error) -> RecordError {
    if e.kind() == std::io::ErrorKind::StorageFull || e.raw_os_error() == Some(112) {
        RecordError::DiskFull
    } else {
        RecordError::Io
    }
}

/// An FFmpeg error code as a [`RecordError`].
fn ff_error(code: c_int) -> RecordError {
    if code == -ff::ENOSPC {
        RecordError::DiskFull
    } else {
        RecordError::Io
    }
}

/// The parameter-set NAL units of an access unit, each with a 4-byte start code.
/// H.264: SPS and PPS. H.265: VPS, SPS and PPS.
fn param_sets(codec: Codec, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for nal in nal_units(data) {
        let ps = match codec {
            Codec::H264 => matches!(nal[0] & 0x1F, 7 | 8),
            Codec::H265 => matches!((nal[0] >> 1) & 0x3F, 32..=34),
        };
        if ps {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(nal);
        }
    }
    out
}

struct Writer {
    dir: PathBuf,
    camera: String,
    /// The name time of the first file (when recording was started).
    first_name_at: Option<(u16, u8, u8, u8, u8, u8)>,
    state: Arc<Mutex<RecordState>>,
    /// The AAC parameters of the stream, once an AAC frame was seen.
    aac: Option<AacConfig>,
    /// Set for a clip export.
    clip: Option<ClipTarget>,
    /// The clip is complete; the writer stops reading.
    full: bool,
    cancelled: Arc<AtomicBool>,
    written_us: Arc<AtomicI64>,
}

/// Where a clip export goes and how long it may get.
struct ClipTarget {
    /// Final file name, used once the clip is complete.
    name: String,
    /// The file being written.
    part: PathBuf,
    limit_us: i64,
}

impl Writer {
    fn run(mut self, rx: &Receiver<Item>) {
        let mut out: Option<Mp4> = None;
        let mut last: Option<PathBuf> = None;
        let mut result = Ok(());
        while !self.full
            && let Ok(item) = rx.recv()
        {
            let done = match &item {
                Item::Video(p) => self.write(&mut out, &mut last, p),
                Item::Aac { data, pts_us } => self.write_aac(out.as_mut(), data, *pts_us),
            };
            if let Err(e) = done {
                result = Err(e);
                break;
            }
        }
        if let Some(o) = out.take() {
            let finished = o.finish();
            if result.is_ok() {
                result = finished;
            }
        }
        if let Some(clip) = self.clip.take() {
            let end = self.finish_clip(&clip, result, last.is_some());
            *lock(&self.state) = end;
            return;
        }
        let end = match result {
            Ok(()) => RecordState::Done(last),
            Err(e) => {
                tracing::warn!(target: "camdeck::record", error = ?e, "recording failed");
                RecordState::Failed(e)
            }
        };
        *lock(&self.state) = end;
    }

    fn write(
        &mut self,
        out: &mut Option<Mp4>,
        last: &mut Option<PathBuf>,
        p: &Packet,
    ) -> Result<(), RecordError> {
        if self.clip.is_some() {
            return self.write_clip(out, last, p);
        }
        if p.is_key {
            let params = param_sets(p.codec, &p.data);
            let fresh = out
                .as_ref()
                .is_none_or(|o| o.codec != p.codec || (!params.is_empty() && o.params != params));
            if fresh && !params.is_empty() {
                if let Some(o) = out.take() {
                    o.finish()?;
                }
                let at = self.first_name_at.take().unwrap_or_else(now_parts);
                let path = unique_path(&self.dir, &recording_file_name(&self.camera, at));
                let (w, h) = if p.w > 0 && p.h > 0 {
                    (p.w, p.h)
                } else {
                    sps_dims(p.codec, &p.data).unwrap_or((0, 0))
                };
                *out = Some(Mp4::create(&path, p.codec, w, h, params, self.aac)?);
                *last = Some(path);
            }
        }
        match out {
            Some(o) => o.write(p),
            // Nothing is written before the first keyframe with parameter sets.
            None => Ok(()),
        }
    }

    /// Renames a complete clip to its final name; deletes it when cancelled, failed or empty.
    fn finish_clip(
        &self,
        clip: &ClipTarget,
        result: Result<(), RecordError>,
        written: bool,
    ) -> RecordState {
        let cancelled = self.cancelled.load(Relaxed);
        if !written || cancelled || result.is_err() {
            // Best effort: nothing may have been written yet.
            let _ = std::fs::remove_file(&clip.part);
            return match result {
                Err(e) if !cancelled => {
                    tracing::warn!(target: "camdeck::record", error = ?e, "clip export failed");
                    RecordState::Failed(e)
                }
                _ => RecordState::Done(None),
            };
        }
        let path = unique_path(&self.dir, &clip.name);
        match std::fs::rename(&clip.part, &path) {
            Ok(()) => RecordState::Done(Some(path)),
            Err(e) => {
                let _ = std::fs::remove_file(&clip.part);
                tracing::warn!(target: "camdeck::record", "clip export rename failed");
                RecordState::Failed(io_error(&e))
            }
        }
    }

    /// One file only: the first keyframe with parameter sets opens it; a change of codec or
    /// parameter sets ends the clip, and so does reaching the limit.
    fn write_clip(
        &mut self,
        out: &mut Option<Mp4>,
        last: &mut Option<PathBuf>,
        p: &Packet,
    ) -> Result<(), RecordError> {
        let Some(clip) = self.clip.as_ref() else {
            return Ok(());
        };
        if p.is_key {
            let params = param_sets(p.codec, &p.data);
            match out.as_ref() {
                Some(o) if o.codec != p.codec || (!params.is_empty() && o.params != params) => {
                    self.full = true;
                    return Ok(());
                }
                Some(_) => {}
                None if params.is_empty() => {}
                None => {
                    let (w, h) = if p.w > 0 && p.h > 0 {
                        (p.w, p.h)
                    } else {
                        sps_dims(p.codec, &p.data).unwrap_or((0, 0))
                    };
                    *out = Some(Mp4::create(&clip.part, p.codec, w, h, params, self.aac)?);
                    *last = Some(clip.part.clone());
                }
            }
        }
        let Some(o) = out.as_mut() else {
            return Ok(());
        };
        o.write(p)?;
        let written = o.clock.last_out_us.unwrap_or(0);
        self.written_us.store(written, Relaxed);
        if written >= clip.limit_us {
            self.full = true;
        }
        Ok(())
    }

    /// Learns the AAC parameters (for the next file) and writes the frames into the open
    /// file when its audio track has the same parameters.
    fn write_aac(
        &mut self,
        out: Option<&mut Mp4>,
        data: &[u8],
        pts_us: Option<i64>,
    ) -> Result<(), RecordError> {
        let frames = adts_frames(data);
        let Some(cfg) = frames.first().and_then(|f| AacConfig::from_adts(f)) else {
            return Ok(());
        };
        self.aac = Some(cfg);
        match out {
            Some(o) if o.audio.as_ref().is_some_and(|a| a.cfg == cfg) => {
                o.write_aac(&frames, pts_us)
            }
            _ => Ok(()),
        }
    }
}

/// Falls back to the arrival clock when stream PTS is absent, non-increasing, or jumps past 10 s, so camera clock resets and missing PES timestamps cannot produce negative or multi-hour MP4 sample durations.
#[derive(Default)]
struct TimestampClock {
    last_out_us: Option<i64>,
    last_stream_us: Option<i64>,
    last_arrival_us: i64,
}

impl TimestampClock {
    fn next_us(&mut self, stream_pts_us: Option<i64>, arrival: Duration) -> i64 {
        let arrival_us = i64::try_from(arrival.as_micros()).unwrap_or(i64::MAX);
        let out_us = match self.last_out_us {
            None => 0,
            Some(prev_out) => {
                let stream_step = stream_pts_us
                    .zip(self.last_stream_us)
                    .and_then(|(cur, prev)| cur.checked_sub(prev))
                    .filter(|&d| d > 0 && d <= MAX_PTS_STEP_US);
                let step =
                    stream_step.unwrap_or_else(|| arrival_us.saturating_sub(self.last_arrival_us));
                prev_out.saturating_add(step)
            }
        };
        self.last_out_us = Some(out_us);
        self.last_stream_us = stream_pts_us;
        self.last_arrival_us = arrival_us;
        out_us
    }
}

/// A sample held back until the next one gives its duration.
struct Held {
    data: Vec<u8>,
    is_key: bool,
    pts: i64,
}

/// The audio track of an open file.
struct AudioTrack {
    cfg: AacConfig,
    tb: ff::AVRational,
    /// The time of the next frame if the audio runs on without a gap, in `tb`.
    next: Option<i64>,
}

/// An open fragmented MP4 file.
struct Mp4 {
    ctx: *mut ff::AVFormatContext,
    pkt: *mut ff::AVPacket,
    /// The stream time base after the header was written.
    tb: ff::AVRational,
    codec: Codec,
    params: Vec<u8>,
    clock: TimestampClock,
    held: Option<Held>,
    last_dur: i64,
    audio: Option<AudioTrack>,
}

/// `file:` URL of an absolute local path. libavformat is used for muxing only (ADR-0013): the
/// `file:` protocol pins the output to the local disk, so no path can turn into a network URL.
fn file_url(path: &Path) -> Result<CString, RecordError> {
    if !path.is_absolute() {
        return Err(RecordError::Io);
    }
    let s = path.to_str().ok_or(RecordError::Io)?;
    CString::new(format!("file:{s}")).map_err(|_| RecordError::Io)
}

impl Mp4 {
    fn create(
        path: &Path,
        codec: Codec,
        w: u32,
        h: u32,
        params: Vec<u8>,
        aac: Option<AacConfig>,
    ) -> Result<Mp4, RecordError> {
        let file_url = file_url(path)?;
        let mut mp4 = Mp4 {
            ctx: ptr::null_mut(),
            pkt: ptr::null_mut(),
            tb: TIME_BASE,
            codec,
            params,
            clock: TimestampClock::default(),
            held: None,
            last_dur: 0,
            audio: None,
        };
        // SAFETY: every pointer passed is either null where FFmpeg allows it, a valid
        // NUL-terminated string that outlives the call, or owned by `mp4`, whose Drop
        // releases them on every error path below.
        unsafe {
            let ret = ff::avformat_alloc_output_context2(
                &mut mp4.ctx,
                ptr::null(),
                c"mp4".as_ptr(),
                file_url.as_ptr(),
            );
            if ret < 0 || mp4.ctx.is_null() {
                return Err(ff_error(ret));
            }
            let st = ff::avformat_new_stream(mp4.ctx, ptr::null());
            if st.is_null() {
                return Err(RecordError::Io);
            }
            (*st).time_base = TIME_BASE;
            let par = (*st).codecpar;
            (*par).codec_type = ff::AVMediaType::AVMEDIA_TYPE_VIDEO;
            (*par).codec_id = match codec {
                Codec::H264 => ff::AVCodecID::AV_CODEC_ID_H264,
                Codec::H265 => ff::AVCodecID::AV_CODEC_ID_HEVC,
            };
            if codec == Codec::H265 {
                // `hvc1` plays in the Windows and Apple players; `hev1` often does not.
                (*par).codec_tag = u32::from_le_bytes(*b"hvc1");
            }
            (*par).width = c_int::try_from(w).unwrap_or(0);
            (*par).height = c_int::try_from(h).unwrap_or(0);
            let pad = ff::AV_INPUT_BUFFER_PADDING_SIZE as usize;
            let extra = ff::av_mallocz(mp4.params.len() + pad).cast::<u8>();
            if extra.is_null() {
                return Err(RecordError::Io);
            }
            ptr::copy_nonoverlapping(mp4.params.as_ptr(), extra, mp4.params.len());
            (*par).extradata = extra;
            (*par).extradata_size =
                c_int::try_from(mp4.params.len()).map_err(|_| RecordError::Io)?;

            let audio = match aac {
                Some(cfg) => {
                    let ast = ff::avformat_new_stream(mp4.ctx, ptr::null());
                    if ast.is_null() {
                        return Err(RecordError::Io);
                    }
                    let rate = c_int::try_from(cfg.rate).map_err(|_| RecordError::Io)?;
                    (*ast).time_base = ff::AVRational { num: 1, den: rate };
                    let apar = (*ast).codecpar;
                    (*apar).codec_type = ff::AVMediaType::AVMEDIA_TYPE_AUDIO;
                    (*apar).codec_id = ff::AVCodecID::AV_CODEC_ID_AAC;
                    (*apar).sample_rate = rate;
                    (*apar).frame_size = AAC_FRAME;
                    ff::av_channel_layout_default(
                        &mut (*apar).ch_layout,
                        c_int::from(cfg.channels),
                    );
                    let aextra = ff::av_mallocz(cfg.asc.len() + pad).cast::<u8>();
                    if aextra.is_null() {
                        return Err(RecordError::Io);
                    }
                    ptr::copy_nonoverlapping(cfg.asc.as_ptr(), aextra, cfg.asc.len());
                    (*apar).extradata = aextra;
                    (*apar).extradata_size = 2;
                    Some((cfg, ast))
                }
                None => None,
            };

            let ret = ff::avio_open(&mut (*mp4.ctx).pb, file_url.as_ptr(), ff::AVIO_FLAG_WRITE);
            if ret < 0 {
                return Err(ff_error(ret));
            }
            (*mp4.ctx).flags |= ff::AVFMT_FLAG_FLUSH_PACKETS;
            let mut opts: *mut ff::AVDictionary = ptr::null_mut();
            ff::av_dict_set(
                &mut opts,
                c"movflags".as_ptr(),
                c"frag_keyframe+empty_moov+default_base_moof".as_ptr(),
                0,
            );
            // Bounds the muxer's buffered fragment (and the loss on a crash) to 2 s.
            ff::av_dict_set(&mut opts, c"frag_duration".as_ptr(), c"2000000".as_ptr(), 0);
            let ret = ff::avformat_write_header(mp4.ctx, &mut opts);
            ff::av_dict_free(&mut opts);
            if ret < 0 {
                return Err(ff_error(ret));
            }
            mp4.tb = (*st).time_base;
            mp4.audio = audio.map(|(cfg, ast)| AudioTrack {
                cfg,
                tb: (*ast).time_base,
                next: None,
            });
            mp4.pkt = ff::av_packet_alloc();
            if mp4.pkt.is_null() {
                return Err(RecordError::Io);
            }
        }
        Ok(mp4)
    }

    fn write(&mut self, p: &Packet) -> Result<(), RecordError> {
        let us = self.clock.next_us(p.pts_us, p.at);
        let micro = ff::AVRational {
            num: 1,
            den: 1_000_000,
        };
        // SAFETY: plain arithmetic.
        let mut pts = unsafe { ff::av_rescale_q(us, micro, self.tb) };
        if let Some(prev) = self.held.take() {
            // Timestamps must strictly increase.
            pts = pts.max(prev.pts + 1);
            let dur = pts - prev.pts;
            self.emit(&prev, dur)?;
            self.last_dur = dur;
        }
        self.held = Some(Held {
            data: p.data.clone(),
            is_key: p.is_key,
            pts,
        });
        Ok(())
    }

    /// Writes ADTS frames to the audio track. A frame's time is its stream PTS mapped
    /// through the latest video sample; audio that runs on within [`AUDIO_SLACK_US`] of the
    /// previous frame stays gapless, and audio from before the first video sample is dropped.
    fn write_aac(&mut self, frames: &[&[u8]], pts_us: Option<i64>) -> Result<(), RecordError> {
        let Some(track) = self.audio.as_ref() else {
            return Ok(());
        };
        let (tb, rate, next) = (track.tb, track.cfg.rate, track.next);
        let Some(video_out) = self.clock.last_out_us else {
            return Ok(());
        };
        let out_us = match (pts_us, self.clock.last_stream_us) {
            (Some(a), Some(v)) => video_out.saturating_add(a.saturating_sub(v)),
            _ => video_out,
        };
        let micro = ff::AVRational {
            num: 1,
            den: 1_000_000,
        };
        let per_sample = ff::AVRational {
            num: 1,
            den: c_int::try_from(rate).unwrap_or(1),
        };
        // SAFETY: plain arithmetic.
        let (mut t, slack, dur) = unsafe {
            (
                ff::av_rescale_q(out_us, micro, tb),
                ff::av_rescale_q(AUDIO_SLACK_US, micro, tb),
                ff::av_rescale_q(i64::from(AAC_FRAME), per_sample, tb),
            )
        };
        match next {
            Some(next) if t < next || (t - next).abs() <= slack => t = next,
            Some(_) => {}
            None if t < 0 => return Ok(()),
            None => {}
        }
        for f in frames {
            let payload = adts_payload(f);
            if payload.is_empty() {
                continue;
            }
            self.emit_raw(payload, t, dur, 1, true)?;
            t += dur;
        }
        if let Some(track) = self.audio.as_mut() {
            track.next = Some(t);
        }
        Ok(())
    }

    fn emit(&mut self, s: &Held, duration: i64) -> Result<(), RecordError> {
        self.emit_raw(&s.data, s.pts, duration, 0, s.is_key)
    }

    fn emit_raw(
        &mut self,
        data: &[u8],
        pts: i64,
        duration: i64,
        stream: c_int,
        is_key: bool,
    ) -> Result<(), RecordError> {
        let size = c_int::try_from(data.len()).map_err(|_| RecordError::Io)?;
        // SAFETY: `pkt` and `ctx` are valid while `self` lives; av_new_packet allocates
        // `size` writable bytes that the copy fills.
        unsafe {
            let ret = ff::av_new_packet(self.pkt, size);
            if ret < 0 {
                return Err(ff_error(ret));
            }
            ptr::copy_nonoverlapping(data.as_ptr(), (*self.pkt).data, data.len());
            (*self.pkt).pts = pts;
            (*self.pkt).dts = pts;
            (*self.pkt).duration = duration;
            (*self.pkt).stream_index = stream;
            if is_key {
                (*self.pkt).flags |= ff::AV_PKT_FLAG_KEY;
            }
            let ret = ff::av_write_frame(self.ctx, self.pkt);
            ff::av_packet_unref(self.pkt);
            if ret < 0 {
                return Err(ff_error(ret));
            }
            self.io_status()
        }
    }

    /// The sticky error of the output file, if any.
    fn io_status(&self) -> Result<(), RecordError> {
        // SAFETY: ctx is valid; pb is either null or the open AVIOContext.
        let err = unsafe {
            let pb = (*self.ctx).pb;
            if pb.is_null() { 0 } else { (*pb).error }
        };
        if err < 0 { Err(ff_error(err)) } else { Ok(()) }
    }

    /// Writes the held sample and the trailer, then closes the file.
    fn finish(mut self) -> Result<(), RecordError> {
        if let Some(s) = self.held.take() {
            let dur = if self.last_dur > 0 {
                self.last_dur
            } else {
                let ms = i64::try_from(LAST_SAMPLE.as_micros()).unwrap_or(0);
                // SAFETY: plain arithmetic.
                unsafe {
                    ff::av_rescale_q(
                        ms,
                        ff::AVRational {
                            num: 1,
                            den: 1_000_000,
                        },
                        self.tb,
                    )
                }
            };
            self.emit(&s, dur)?;
        }
        // SAFETY: the header was written in `create`, so the trailer may follow.
        let ret = unsafe { ff::av_write_trailer(self.ctx) };
        if ret < 0 {
            return Err(ff_error(ret));
        }
        self.io_status()?;
        // SAFETY: pb is the context avio_open created; avio_closep flushes and nulls it.
        let ret = unsafe { ff::avio_closep(&mut (*self.ctx).pb) };
        if ret < 0 { Err(ff_error(ret)) } else { Ok(()) }
    }
}

impl Drop for Mp4 {
    fn drop(&mut self) {
        // SAFETY: each pointer is null or owned by this struct; the free functions accept
        // null (av_packet_free, avio_closep) or are guarded.
        unsafe {
            ff::av_packet_free(&mut self.pkt);
            if !self.ctx.is_null() {
                if !(*self.ctx).pb.is_null() {
                    ff::avio_closep(&mut (*self.ctx).pb);
                }
                ff::avformat_free_context(self.ctx);
                self.ctx = ptr::null_mut();
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/media/");

    #[test]
    fn output_is_always_a_local_file_url() {
        let url = file_url(Path::new(r"E:\Videos\a.mp4")).unwrap();
        assert_eq!(url.to_str().unwrap(), r"file:E:\Videos\a.mp4");
        assert!(file_url(Path::new("rtsp://host/x.mp4")).is_err());
        assert!(file_url(Path::new("a.mp4")).is_err());
    }

    #[test]
    fn file_name_is_dated_and_safe() {
        assert_eq!(
            recording_file_name("Cổng trước", (2026, 3, 7, 9, 5, 1)),
            "Cổng trước_2026-03-07_09-05-01.mp4"
        );
        assert_eq!(
            recording_file_name("a/b:c*?\"<>|\\d\u{7}", (2026, 12, 31, 23, 59, 59)),
            "abcd_2026-12-31_23-59-59.mp4"
        );
        assert_eq!(
            recording_file_name("  ...", (2026, 1, 1, 0, 0, 0)),
            "camera_2026-01-01_00-00-00.mp4"
        );
        assert_eq!(
            recording_file_name("COM1", (2026, 1, 1, 0, 0, 0)),
            "COM1__2026-01-01_00-00-00.mp4"
        );
        // An RTSP URL pasted as a name leaves no separators or credentials markers behind.
        let n = recording_file_name("rtsp://u:p@10.0.0.1/x", (2026, 1, 1, 0, 0, 0));
        assert!(!n.contains(['/', ':', '\\']));
    }

    #[test]
    fn enospc_is_disk_full() {
        assert_eq!(ff_error(-ff::ENOSPC), RecordError::DiskFull);
        assert_eq!(ff_error(-ff::EACCES), RecordError::Io);
        let full = std::io::Error::from_raw_os_error(112);
        assert_eq!(io_error(&full), RecordError::DiskFull);
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert_eq!(io_error(&denied), RecordError::Io);
    }

    #[test]
    fn param_sets_keep_only_sps_pps() {
        let au = [
            0, 0, 0, 1, 0x67, 100, 0, 0, 0, 1, 0x68, 0xce, 0, 0, 1, 0x65, 0x88,
        ];
        assert_eq!(
            param_sets(Codec::H264, &au),
            [0, 0, 0, 1, 0x67, 100, 0, 0, 0, 1, 0x68, 0xce]
        );
        assert!(param_sets(Codec::H264, &[0, 0, 1, 0x41, 0x9a]).is_empty());
    }

    #[test]
    fn nothing_is_written_without_a_keyframe() {
        let dir = tempfile::tempdir().unwrap();
        let rec = Recorder::start(dir.path(), "cam").unwrap();
        for i in 0..10u64 {
            let au = AccessUnit {
                data: vec![0, 0, 1, 0x41, 0x9a],
                is_key: false,
                w: 64,
                h: 64,
                pts_us: None,
            };
            rec.push_at(Codec::H264, &au, Duration::from_millis(i * 40));
        }
        assert!(rec.stop_and_wait(Duration::from_secs(5)));
        assert_eq!(rec.state(), RecordState::Done(None));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn stopped_recorder_ignores_pushes() {
        let dir = tempfile::tempdir().unwrap();
        let rec = Recorder::start(dir.path(), "cam").unwrap();
        assert!(rec.is_active());
        rec.stop();
        assert!(!rec.is_active());
        let au = AccessUnit {
            data: vec![0, 0, 1, 0x65, 0x88],
            is_key: true,
            w: 64,
            h: 64,
            pts_us: None,
        };
        rec.push(Codec::H264, &au);
        assert!(rec.stop_and_wait(Duration::from_secs(5)));
        assert_eq!(rec.state(), RecordState::Done(None));
    }

    fn dir_names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn clip_stops_at_its_limit_and_gets_its_final_name() {
        let (codec, aus) = fixture_units("h264-720p.mp4");
        let dir = tempfile::tempdir().unwrap();
        let rec = Recorder::start_clip(dir.path(), "clip.mp4", Duration::from_secs(3)).unwrap();
        for (i, au) in aus.iter().enumerate() {
            rec.push_blocking_at(codec, au, Duration::from_millis(40 * i as u64));
        }
        let state = rec.stop_and_join();
        let RecordState::Done(Some(path)) = state else {
            panic!("unexpected state {state:?}");
        };
        assert_eq!(path, dir.path().join("clip.mp4"));
        assert_eq!(dir_names(dir.path()), ["clip.mp4"], "no .part left");
        let secs = probe(&path).duration_us as f64 / 1e6;
        assert!((2.9..=3.2).contains(&secs), "duration {secs} s");
        assert!(rec.written() >= Duration::from_secs(3));
    }

    #[test]
    fn clip_is_written_as_part_until_done() {
        let (codec, aus) = fixture_units("h264-720p.mp4");
        let dir = tempfile::tempdir().unwrap();
        let rec = Recorder::start_clip(dir.path(), "clip.mp4", Duration::from_secs(60)).unwrap();
        for (i, au) in aus.iter().take(50).enumerate() {
            rec.push_blocking_at(codec, au, Duration::from_millis(40 * i as u64));
        }
        // Wait until the writer has caught up with the queue.
        camdeck_core::test_support::wait_until(
            "recorder caught up with queue",
            Duration::from_secs(10),
            Duration::from_millis(5),
            || rec.written() >= Duration::from_millis(1800),
        );
        assert_eq!(dir_names(dir.path()), ["clip.mp4.part"]);
        let state = rec.stop_and_join();
        assert!(matches!(state, RecordState::Done(Some(_))), "{state:?}");
        assert_eq!(dir_names(dir.path()), ["clip.mp4"]);
    }

    #[test]
    fn cancelled_clip_leaves_no_file() {
        let (codec, aus) = fixture_units("h264-720p.mp4");
        let dir = tempfile::tempdir().unwrap();
        let rec = Recorder::start_clip(dir.path(), "clip.mp4", Duration::from_secs(60)).unwrap();
        for (i, au) in aus.iter().take(50).enumerate() {
            rec.push_blocking_at(codec, au, Duration::from_millis(40 * i as u64));
        }
        rec.cancel();
        let handle = rec.thread.lock().unwrap().take().unwrap();
        handle.join().unwrap();
        assert_eq!(rec.state(), RecordState::Done(None));
        assert!(dir_names(dir.path()).is_empty());
    }

    #[test]
    fn clip_without_a_keyframe_leaves_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let rec = Recorder::start_clip(dir.path(), "clip.mp4", Duration::from_secs(5)).unwrap();
        let au = AccessUnit {
            data: vec![0, 0, 1, 0x41, 0x9a],
            is_key: false,
            w: 64,
            h: 64,
            pts_us: None,
        };
        rec.push_blocking_at(Codec::H264, &au, Duration::ZERO);
        assert_eq!(rec.stop_and_join(), RecordState::Done(None));
        assert!(dir_names(dir.path()).is_empty());
    }

    #[test]
    fn clip_ends_when_the_parameter_sets_change() {
        let (codec, aus) = fixture_units("h264-720p.mp4");
        let (codec2, aus2) = fixture_units("hevc-1440p.mp4");
        let dir = tempfile::tempdir().unwrap();
        let rec = Recorder::start_clip(dir.path(), "clip.mp4", Duration::from_secs(60)).unwrap();
        for (i, au) in aus.iter().take(50).enumerate() {
            rec.push_blocking_at(codec, au, Duration::from_millis(40 * i as u64));
        }
        for (i, au) in aus2.iter().take(50).enumerate() {
            rec.push_blocking_at(codec2, au, Duration::from_millis(2000 + 40 * i as u64));
        }
        let state = rec.stop_and_join();
        let RecordState::Done(Some(path)) = state else {
            panic!("unexpected state {state:?}");
        };
        assert_eq!(dir_names(dir.path()), ["clip.mp4"]);
        assert_eq!(probe(&path).codec, ff::AVCodecID::AV_CODEC_ID_H264);
    }

    #[test]
    fn h264_synthetic_stream_becomes_playable_mp4() {
        remux_fixture("h264-720p.mp4", Codec::H264, (1280, 720));
    }

    #[test]
    fn hevc_synthetic_stream_becomes_playable_mp4() {
        remux_fixture("hevc-1440p.mp4", Codec::H265, (2560, 1440));
    }

    #[test]
    fn unfinished_file_is_still_playable() {
        // A crash skips the trailer; the fragments written so far must still open.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("crash.mp4");
        let (codec, aus) = fixture_units("h264-720p.mp4");
        let params = param_sets(codec, &aus[0].data);
        let mut mp4 = Mp4::create(&path, codec, 1280, 720, params, None).unwrap();
        for (i, au) in aus.iter().take(100).enumerate() {
            let p = Packet {
                codec,
                data: au.data.clone(),
                is_key: au.is_key,
                w: 1280,
                h: 720,
                pts_us: au.pts_us,
                at: Duration::from_millis(40 * i as u64),
            };
            mp4.write(&p).unwrap();
        }
        drop(mp4); // closes the file without the trailer
        let info = probe(&path);
        assert_eq!(info.codec, ff::AVCodecID::AV_CODEC_ID_H264);
        assert!(info.packets >= 50, "only {} packets survived", info.packets);
    }

    fn remux_fixture(name: &str, want: Codec, dims: (u32, u32)) {
        let (codec, aus) = fixture_units(name);
        assert_eq!(codec, want);
        let dir = tempfile::tempdir().unwrap();
        let rec = Recorder::start(&dir.path().join("sub"), "Cam/1").unwrap();
        for (i, au) in aus.iter().enumerate() {
            // Lossless: the production queue drops on overflow, which a loaded machine
            // reaches when the writer thread is starved.
            rec.push_blocking_at(codec, au, Duration::from_millis(40 * i as u64));
        }
        let state = rec.stop_and_join();
        let RecordState::Done(Some(path)) = state else {
            panic!("unexpected state {state:?}");
        };
        let file = path.file_name().unwrap().to_str().unwrap();
        assert!(
            file.starts_with("Cam1_") && file.ends_with(".mp4"),
            "{file}"
        );
        let info = probe(&path);
        assert_eq!(
            info.codec,
            match want {
                Codec::H264 => ff::AVCodecID::AV_CODEC_ID_H264,
                Codec::H265 => ff::AVCodecID::AV_CODEC_ID_HEVC,
            }
        );
        assert_eq!((info.w, info.h), dims);
        assert_eq!(info.packets, aus.len());
        let secs = info.duration_us as f64 / 1e6;
        assert!((9.5..=10.5).contains(&secs), "duration {secs} s");
    }

    #[test]
    fn jittered_arrival_follows_regular_stream_pts() {
        let (codec, mut aus) = fixture_units("h264-720p.mp4");
        aus.truncate(60);
        // Arbitrary non-zero stream epoch, regular 40 ms (25 fps) PTS.
        let pts_base: i64 = 500_000_000;
        let pts_step: i64 = 40_000;
        for (i, au) in aus.iter_mut().enumerate() {
            au.pts_us = Some(pts_base + pts_step * i as i64);
        }
        // Heavily jittered arrival pattern (bursts of 1 ms alternating with 150 ms stalls).
        let jitter_ms = [0u64, 2, 150, 3, 1, 120, 4, 80, 2, 100];
        let dir = tempfile::tempdir().unwrap();
        let rec = Recorder::start(dir.path(), "jitter").unwrap();
        let mut arrival_ms = 0u64;
        for (i, au) in aus.iter().enumerate() {
            arrival_ms += jitter_ms[i % jitter_ms.len()];
            rec.push_blocking_at(codec, au, Duration::from_millis(arrival_ms));
        }
        let state = rec.stop_and_join();
        let RecordState::Done(Some(path)) = state else {
            panic!("unexpected state {state:?}");
        };
        let info = probe(&path);
        assert_eq!(info.packets, aus.len());
        assert_eq!(info.first_pts, Some(0), "rebased to start at 0");
        assert_eq!(
            info.durations_us.len(),
            aus.len(),
            "every sample has a duration"
        );
        assert!(
            info.durations_us.iter().all(|&d| d == pts_step),
            "sample durations must follow PTS, not jittered arrival: {:?}",
            &info.durations_us[..info.durations_us.len().min(10)]
        );
    }

    #[test]
    fn adts_written_by_the_demuxer_reads_back_to_the_same_config() {
        // Every writable AAC-LC/Main object, indexed rate and channel layout.
        for object in 1u8..=4 {
            for (idx, rate) in adts::RATES.iter().enumerate() {
                for chan in 1u8..=7 {
                    let idx = idx as u8;
                    let asc =
                        (u16::from(object) << 11) | (u16::from(idx) << 7) | (u16::from(chan) << 3);
                    let h = crate::demux::adts_header(&asc.to_be_bytes(), 100).unwrap();
                    let cfg = AacConfig::from_adts(&h).unwrap();
                    assert_eq!(cfg.asc, asc.to_be_bytes());
                    assert_eq!((cfg.rate, cfg.channels), (*rate, chan));
                    assert_eq!(adts_frames(&[&h[..], &[0u8; 100][..]].concat()).len(), 1);
                }
            }
        }
    }

    #[test]
    fn adts_header_gives_the_audio_specific_config() {
        // AAC-LC (profile 1), 16 kHz (index 8), mono, protection absent.
        let h = [0xFF, 0xF1, 0x60, 0x40, 0x00, 0x1F, 0xFC];
        let cfg = AacConfig::from_adts(&h).unwrap();
        assert_eq!(cfg.asc, [0x14, 0x08]);
        assert_eq!((cfg.rate, cfg.channels), (16_000, 1));
        assert_eq!(
            adts_payload(&[0xFF, 0xF1, 0x60, 0x40, 0x01, 0x1F, 0xFC, 9]),
            [9]
        );
        // Channel config 0 (a PCE) and a reserved rate index are refused.
        assert!(AacConfig::from_adts(&[0xFF, 0xF1, 0x60, 0x00, 0, 0x1F, 0xFC]).is_none());
        assert!(AacConfig::from_adts(&[0xFF, 0xF1, 0x7C, 0x40, 0, 0x1F, 0xFC]).is_none());
    }

    #[test]
    fn recorder_muxes_an_aac_track() {
        let (codec, mut aus) = fixture_units("h264-720p.mp4");
        aus.truncate(50); // 2 s at 25 fps
        let aac = std::fs::read(format!("{FIXTURES}tone-16k-mono.aac")).unwrap();
        let frames: Vec<Vec<u8>> = adts_frames(&aac).iter().map(|f| f.to_vec()).collect();
        assert!(frames.len() > 10);
        let dir = tempfile::tempdir().unwrap();
        let rec = Recorder::start(dir.path(), "audio").unwrap();
        // 64 ms per 1024-sample frame at 16 kHz, interleaved with 40 ms video in PTS order;
        // the first audio frame (before the keyframe) only announces the track.
        let base = 7_000_000i64;
        let (mut v, mut a) = (0usize, 0usize);
        while v < aus.len() {
            let vt = base + 40_000 * v as i64;
            let at = base - 10_000 + 64_000 * a as i64;
            if a < frames.len() && at <= vt {
                rec.push_audio_blocking(&AudioPacket {
                    codec: AudioCodec::Aac,
                    data: frames[a].clone(),
                    pts_us: Some(at),
                });
                a += 1;
            } else {
                aus[v].pts_us = Some(vt);
                rec.push_blocking_at(codec, &aus[v], Duration::from_millis(40 * v as u64));
                v += 1;
            }
        }
        let RecordState::Done(Some(path)) = rec.stop_and_join() else {
            panic!("no file");
        };
        let streams = stream_packets(&path);
        assert_eq!(streams.len(), 2, "{streams:?}");
        assert_eq!(streams[0].0, ff::AVCodecID::AV_CODEC_ID_H264);
        assert_eq!(streams[0].1, aus.len());
        assert_eq!(streams[1].0, ff::AVCodecID::AV_CODEC_ID_AAC);
        assert_eq!(
            streams[1].1,
            frames.len() - 1,
            "every frame after the keyframe"
        );
        // G.711 is never queued.
        let rec = Recorder::start(dir.path(), "g711").unwrap();
        rec.push_audio(&AudioPacket {
            codec: AudioCodec::Mulaw,
            data: vec![0xFF; 160],
            pts_us: None,
        });
        assert_eq!(rec.stop_and_join(), RecordState::Done(None));
    }

    /// The codec and packet count of every stream of `path`.
    fn stream_packets(path: &Path) -> Vec<(ff::AVCodecID, usize)> {
        let c = CString::new(path.to_str().unwrap()).unwrap();
        // SAFETY: test-only FFmpeg demux of a local file; all pointers come from FFmpeg.
        unsafe {
            let mut ctx: *mut ff::AVFormatContext = ptr::null_mut();
            let ret = ff::avformat_open_input(&mut ctx, c.as_ptr(), ptr::null(), ptr::null_mut());
            assert!(ret >= 0, "open: {}", decode_cpu::err_str(ret));
            assert!(ff::avformat_find_stream_info(ctx, ptr::null_mut()) >= 0);
            let n = (*ctx).nb_streams as usize;
            let mut out: Vec<(ff::AVCodecID, usize)> = (0..n)
                .map(|i| ((*(*(*(*ctx).streams.add(i))).codecpar).codec_id, 0))
                .collect();
            let mut pkt = ff::av_packet_alloc();
            while ff::av_read_frame(ctx, pkt) >= 0 {
                out[usize::try_from((*pkt).stream_index).unwrap()].1 += 1;
                ff::av_packet_unref(pkt);
            }
            ff::av_packet_free(&mut pkt);
            ff::avformat_close_input(&mut ctx);
            out
        }
    }

    #[test]
    fn timestamp_clock_falls_back_on_missing_stuck_backwards_or_huge_jump() {
        let ms = Duration::from_millis;

        // Absent PTS: arrival clock.
        let mut c = TimestampClock::default();
        assert_eq!(c.next_us(None, ms(100)), 0);
        assert_eq!(c.next_us(None, ms(145)), 45_000);
        assert_eq!(c.next_us(None, ms(200)), 100_000);

        // Stuck all-zero PTS (pipe without PES timestamps): arrival clock.
        let mut c = TimestampClock::default();
        assert_eq!(c.next_us(Some(0), ms(10)), 0);
        assert_eq!(c.next_us(Some(0), ms(50)), 40_000);
        assert_eq!(c.next_us(Some(0), ms(90)), 80_000);

        // Backwards jump (e.g. respawned helper restarting at 0) falls back for the step, then resumes PTS.
        let mut c = TimestampClock::default();
        assert_eq!(c.next_us(Some(1_000_000), ms(0)), 0);
        assert_eq!(c.next_us(Some(1_040_000), ms(5)), 40_000);
        assert_eq!(c.next_us(Some(0), ms(65)), 100_000);
        assert_eq!(c.next_us(Some(40_000), ms(70)), 140_000);

        // Forward jump past MAX_PTS_STEP_US (10 s) falls back for the jump, then resumes PTS.
        let mut c = TimestampClock::default();
        assert_eq!(c.next_us(Some(0), ms(0)), 0);
        assert_eq!(c.next_us(Some(40_000), ms(40)), 40_000);
        assert_eq!(c.next_us(Some(3_600_000_000), ms(80)), 80_000);
        assert_eq!(c.next_us(Some(3_600_040_000), ms(90)), 120_000);
    }

    struct Probe {
        codec: ff::AVCodecID,
        w: u32,
        h: u32,
        packets: usize,
        duration_us: i64,
        first_pts: Option<i64>,
        durations_us: Vec<i64>,
    }

    /// Opens `path` with libavformat and counts its packets.
    fn probe(path: &Path) -> Probe {
        let c = CString::new(path.to_str().unwrap()).unwrap();
        // SAFETY: test-only FFmpeg demux of a local file; all pointers come from FFmpeg.
        unsafe {
            let mut ctx: *mut ff::AVFormatContext = ptr::null_mut();
            let ret = ff::avformat_open_input(&mut ctx, c.as_ptr(), ptr::null(), ptr::null_mut());
            assert!(ret >= 0, "open: {}", decode_cpu::err_str(ret));
            assert!(ff::avformat_find_stream_info(ctx, ptr::null_mut()) >= 0);
            assert_eq!((*ctx).nb_streams, 1);
            let st = *(*ctx).streams;
            let par = (*st).codecpar;
            let micro = ff::AVRational {
                num: 1,
                den: 1_000_000,
            };
            let mut pkt = ff::av_packet_alloc();
            let mut packets = 0;
            let mut first = None;
            let mut end = 0;
            let mut durations_us = Vec::new();
            while ff::av_read_frame(ctx, pkt) >= 0 {
                packets += 1;
                first.get_or_insert((*pkt).pts);
                end = end.max((*pkt).pts + (*pkt).duration);
                durations_us.push(ff::av_rescale_q((*pkt).duration, (*st).time_base, micro));
                ff::av_packet_unref(pkt);
            }
            let span = end - first.unwrap_or(0);
            let duration_us = ff::av_rescale_q(span, (*st).time_base, micro);
            let out = Probe {
                codec: (*par).codec_id,
                w: u32::try_from((*par).width).unwrap(),
                h: u32::try_from((*par).height).unwrap(),
                packets,
                duration_us,
                first_pts: first,
                durations_us,
            };
            ff::av_packet_free(&mut pkt);
            ff::avformat_close_input(&mut ctx);
            out
        }
    }

    /// The fixture's video as the Annex B access units the demux would produce, with
    /// parameter sets in-band on keyframes (as `FrameFormat::SIMPLE` delivers them).
    pub(crate) fn fixture_units(name: &str) -> (Codec, Vec<AccessUnit>) {
        decode_cpu::init();
        let c = CString::new(format!("{FIXTURES}{name}")).unwrap();
        // SAFETY: test-only FFmpeg demux of a local file; all pointers come from FFmpeg.
        unsafe {
            let mut ctx: *mut ff::AVFormatContext = ptr::null_mut();
            let ret = ff::avformat_open_input(&mut ctx, c.as_ptr(), ptr::null(), ptr::null_mut());
            assert!(ret >= 0, "open fixture: {}", decode_cpu::err_str(ret));
            let st = *(*ctx).streams;
            let par = (*st).codecpar;
            let codec = match (*par).codec_id {
                ff::AVCodecID::AV_CODEC_ID_H264 => Codec::H264,
                ff::AVCodecID::AV_CODEC_ID_HEVC => Codec::H265,
                other => panic!("fixture codec {other:?}"),
            };
            let extra = std::slice::from_raw_parts(
                (*par).extradata,
                usize::try_from((*par).extradata_size).unwrap(),
            );
            let (len_size, params) = match codec {
                Codec::H264 => avcc_to_annexb(extra),
                Codec::H265 => hvcc_to_annexb(extra),
            };
            let mut pkt = ff::av_packet_alloc();
            let mut aus = Vec::new();
            while ff::av_read_frame(ctx, pkt) >= 0 {
                if (*pkt).stream_index == 0 {
                    let data = std::slice::from_raw_parts(
                        (*pkt).data,
                        usize::try_from((*pkt).size).unwrap(),
                    );
                    let is_key = (*pkt).flags & ff::AV_PKT_FLAG_KEY != 0;
                    let mut au = if is_key { params.clone() } else { Vec::new() };
                    au.extend(length_prefixed_to_annexb(data, len_size));
                    aus.push(AccessUnit {
                        data: au,
                        is_key,
                        w: 0,
                        h: 0,
                        pts_us: None,
                    });
                }
                ff::av_packet_unref(pkt);
            }
            ff::av_packet_free(&mut pkt);
            ff::avformat_close_input(&mut ctx);
            (codec, aus)
        }
    }

    fn start_code(out: &mut Vec<u8>, nal: &[u8]) {
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(nal);
    }

    fn u16_at(b: &[u8], i: usize) -> usize {
        usize::from(u16::from_be_bytes([b[i], b[i + 1]]))
    }

    /// avcC: length size, then SPS and PPS lists.
    fn avcc_to_annexb(b: &[u8]) -> (usize, Vec<u8>) {
        let len_size = usize::from(b[4] & 3) + 1;
        let mut out = Vec::new();
        let mut i = 5;
        for mask in [0x1F, 0xFF] {
            let n = usize::from(b[i] & mask);
            i += 1;
            for _ in 0..n {
                let l = u16_at(b, i);
                start_code(&mut out, &b[i + 2..i + 2 + l]);
                i += 2 + l;
            }
        }
        (len_size, out)
    }

    /// hvcC: length size at byte 21, then arrays of VPS/SPS/PPS/SEI.
    fn hvcc_to_annexb(b: &[u8]) -> (usize, Vec<u8>) {
        let len_size = usize::from(b[21] & 3) + 1;
        let mut out = Vec::new();
        let arrays = usize::from(b[22]);
        let mut i = 23;
        for _ in 0..arrays {
            let n = u16_at(b, i + 1);
            i += 3;
            for _ in 0..n {
                let l = u16_at(b, i);
                start_code(&mut out, &b[i + 2..i + 2 + l]);
                i += 2 + l;
            }
        }
        (len_size, out)
    }

    fn length_prefixed_to_annexb(data: &[u8], len_size: usize) -> Vec<u8> {
        let mut out = Vec::new();
        let mut i = 0;
        while i + len_size <= data.len() {
            let l = data[i..i + len_size]
                .iter()
                .fold(0usize, |acc, &x| acc << 8 | usize::from(x));
            i += len_size;
            start_code(&mut out, &data[i..i + l]);
            i += l;
        }
        out
    }
}
