//! Camera audio playback (ADR-0015).
//!
//! Every tile owns one [`AudioTap`]. The demux (RTSP or bridge pipe) hands each audio
//! packet to the tap, which only records the codec while the tile is muted: no decoder,
//! no thread and no WASAPI client exist until [`AudioTap::set_enabled`] turns it on.
//! Enabled, the tap feeds an [`AudioPlayer`]: one `camdeck-audio` thread that decodes with
//! FFmpeg, maps channels, resamples to the output mix format and writes to an
//! [`AudioSink`] (WASAPI shared mode in production, [`FakeSink`] in tests).
//!
//! Sync: packets carry the stream PTS on the video clock. The decoder thread publishes the
//! PTS of each delivered video frame; [`schedule`] plays a packet when it is due, waits up
//! to [`MAX_LATE`] when it is early and drops it when it is more than [`MAX_LATE`] late.
//! Nothing in the audio path ever blocks the demux or the video decoder.

#[cfg(feature = "preview")]
pub mod analyzer;
pub mod decode;
pub mod resample;
pub mod sink;
#[cfg(feature = "preview")]
pub mod vad;
#[cfg(feature = "preview")]
pub use self::analyzer::{
    AlertCounters, AnalyzerSettings, AnalyzerSnapshot, AnalyzerStatus, AudioAnalyzer,
};
#[cfg(feature = "preview")]
pub use self::vad::Sensitivity;

use std::collections::VecDeque;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use self::decode::AudioDecoder;
use self::resample::{Resampler, map_channels};
pub use self::sink::{AudioSink, FakeSink, SinkFactory};
pub use crate::audio_types::{AudioCodec, AudioPacket};

use camdeck_core::sync::lock;

/// Audio later than this behind the video clock is dropped; early audio waits at most this.
pub const MAX_LATE: Duration = Duration::from_millis(300);
/// Clocks further apart than this are treated as unrelated: play at once (resync).
const RESYNC: Duration = Duration::from_secs(5);
/// Packets the player may lag behind (about 2.5 s of AAC at 16 kHz, 1.3 s of G.711).
const QUEUE_DEPTH: usize = 40;
/// Decoded audio held for the sink at most; older samples are dropped.
const MAX_PENDING: Duration = Duration::from_millis(500);
/// How often the player tops up the sink when no packet arrives.
const POLL: Duration = Duration::from_millis(5);

/// What to do with an audio packet now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sync {
    Play,
    Drop,
    Wait(Duration),
}

/// Schedules a packet with PTS `pts_us` against the video clock `anchor` (the PTS of the
/// last shown frame and when it was shown). `latency` is what is already queued in the
/// output, so the packet is heard at `now + latency`.
pub fn schedule(
    pts_us: Option<i64>,
    anchor: Option<(i64, Instant)>,
    now: Instant,
    latency: Duration,
) -> Sync {
    let (Some(pts), Some((video_pts, at))) = (pts_us, anchor) else {
        return Sync::Play;
    };
    let shown = i64::try_from(now.saturating_duration_since(at).as_micros()).unwrap_or(i64::MAX);
    let heard = i64::try_from(latency.as_micros()).unwrap_or(i64::MAX);
    let video_now = video_pts.saturating_add(shown).saturating_add(heard);
    let late = video_now.saturating_sub(pts);
    let max = MAX_LATE.as_micros() as i64;
    let resync = RESYNC.as_micros() as i64;
    if late.abs() > resync {
        Sync::Play
    } else if late > max {
        Sync::Drop
    } else if late < 0 {
        Sync::Wait(Duration::from_micros(late.unsigned_abs()).min(MAX_LATE))
    } else {
        Sync::Play
    }
}

/// State the tap shares with its player thread.
struct TapShared {
    anchor: Mutex<Option<(i64, Instant)>>,
    /// `f32` bits, 0.0..=1.0.
    volume: AtomicU32,
    /// The output could not be opened or failed; cleared by the next enable.
    failed: AtomicBool,
    /// Live decoders and sinks; 0 whenever the tile is muted.
    live: AtomicUsize,
}

/// A tile's audio entry point. Cheap while muted.
pub struct AudioTap {
    shared: Arc<TapShared>,
    /// The codec of the current stream (`AudioCodec as u8`, 0 = none seen).
    codec: AtomicU8,
    enabled: AtomicBool,
    player: Mutex<Option<AudioPlayer>>,
    factory: SinkFactory,
}

impl std::fmt::Debug for AudioTap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioTap")
            .field("codec", &self.codec())
            .field("enabled", &self.enabled())
            .finish_non_exhaustive()
    }
}

impl AudioTap {
    /// A tap whose player writes to sinks from `factory` (called on the player thread).
    pub fn new(factory: SinkFactory) -> Arc<AudioTap> {
        Arc::new(AudioTap {
            shared: Arc::new(TapShared {
                anchor: Mutex::new(None),
                volume: AtomicU32::new(1.0f32.to_bits()),
                failed: AtomicBool::new(false),
                live: AtomicUsize::new(0),
            }),
            codec: AtomicU8::new(0),
            enabled: AtomicBool::new(false),
            player: Mutex::new(None),
            factory,
        })
    }

    /// A tap playing to the default Windows output device.
    pub fn wasapi() -> Arc<AudioTap> {
        AudioTap::new(sink::wasapi_factory())
    }

    /// The codec of the current stream; `None` while no audio has been seen.
    pub fn codec(&self) -> Option<AudioCodec> {
        AudioCodec::from_u8(self.codec.load(Relaxed))
    }

    pub fn enabled(&self) -> bool {
        self.enabled.load(Relaxed)
    }

    /// The output failed since the last enable.
    pub fn failed(&self) -> bool {
        self.shared.failed.load(Relaxed)
    }

    /// Live decoders and output clients of this tap (0 while muted).
    pub fn live_objects(&self) -> usize {
        self.shared.live.load(Relaxed)
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.shared.volume.load(Relaxed))
    }

    pub fn set_volume(&self, v: f32) {
        let v = if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.shared.volume.store(v.to_bits(), Relaxed);
    }

    /// Unmutes (starts a player) or mutes (stops it and frees the decoder and output).
    pub fn set_enabled(&self, on: bool) {
        let mut player = lock(&self.player);
        self.enabled.store(on, Relaxed);
        if on {
            if player.is_none() {
                self.shared.failed.store(false, Relaxed);
                *player = AudioPlayer::start(Arc::clone(&self.shared), Arc::clone(&self.factory));
                if player.is_none() {
                    self.shared.failed.store(true, Relaxed);
                }
            }
        } else {
            // The player thread drops the decoder and the output client as it ends. It is
            // joined off the calling (UI) thread, which a talk can toggle on every press.
            if let Some(p) = player.take() {
                p.stop_in_background();
            }
            *lock(&self.shared.anchor) = None;
        }
    }

    /// A new stream became current: forget its predecessor's codec and clock.
    pub fn reset_stream(&self) {
        self.codec.store(0, Relaxed);
        *lock(&self.shared.anchor) = None;
    }

    /// Remembers the codec of the current stream and logs it once per stream (again if it
    /// changes). Returns whether it was new.
    fn note_codec(&self, codec: AudioCodec) -> bool {
        let new = self.codec.swap(codec as u8, Relaxed) != codec as u8;
        if new {
            tracing::info!(target: "camdeck::audio", ?codec, "audio stream received");
        }
        new
    }

    /// Takes a packet from the demux. Never blocks; drops when the player lags.
    pub fn push(&self, pkt: AudioPacket) {
        self.note_codec(pkt.codec);
        if !self.enabled() {
            return;
        }
        let player = lock(&self.player);
        if let Some(p) = player.as_ref() {
            p.send(pkt);
        }
    }

    /// The decoder showed a video frame with PTS `pts_us`.
    pub fn video_shown(&self, pts_us: Option<i64>) {
        if !self.enabled() {
            return;
        }
        if let Some(pts) = pts_us {
            *lock(&self.shared.anchor) = Some((pts, Instant::now()));
        }
    }
}

/// The running decoder/output thread of an unmuted tap. Dropping it stops and joins it.
struct AudioPlayer {
    tx: Option<SyncSender<AudioPacket>>,
    thread: Option<JoinHandle<()>>,
}

impl AudioPlayer {
    fn start(shared: Arc<TapShared>, factory: SinkFactory) -> Option<AudioPlayer> {
        let (tx, rx) = sync_channel(QUEUE_DEPTH);
        let thread = std::thread::Builder::new()
            .name("camdeck-audio".into())
            .spawn(move || run(&rx, &shared, &factory))
            .ok()?;
        Some(AudioPlayer {
            tx: Some(tx),
            thread: Some(thread),
        })
    }

    /// Tells the thread to end and joins it on a short-lived thread, so the caller never
    /// waits for a sleeping or busy player. If that thread cannot start, the player still ends
    /// by itself once its channel closes.
    fn stop_in_background(mut self) {
        self.tx.take();
        let Some(t) = self.thread.take() else { return };
        let joiner = std::thread::Builder::new()
            .name("camdeck-audio-stop".into())
            .spawn(move || {
                let _ = t.join();
            });
        if let Err(e) = joiner {
            tracing::debug!(target: "camdeck::audio", error = %e, "audio stop thread unavailable; player left to end on its own");
        }
    }

    fn send(&self, pkt: AudioPacket) {
        if let Some(tx) = &self.tx {
            match tx.try_send(pkt) {
                Ok(()) | Err(TrySendError::Disconnected(_)) => {}
                Err(TrySendError::Full(_)) => {
                    tracing::trace!(target: "camdeck::audio", "audio queue full; packet dropped");
                }
            }
        }
    }
}

impl Drop for AudioPlayer {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Counts one live audio object for as long as it is held.
struct Live<'a>(&'a AtomicUsize);

impl<'a> Live<'a> {
    fn new(n: &'a AtomicUsize) -> Live<'a> {
        n.fetch_add(1, Relaxed);
        Live(n)
    }
}

impl Drop for Live<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Relaxed);
    }
}

/// The open output and its format.
struct Out<'a> {
    sink: Box<dyn AudioSink>,
    rate: u32,
    channels: u16,
    _live: Live<'a>,
}

/// The decoder of the current codec and its resampler.
struct Dec<'a> {
    codec: AudioCodec,
    dec: AudioDecoder,
    resampler: Resampler,
    _live: Live<'a>,
}

fn run(rx: &Receiver<AudioPacket>, shared: &TapShared, factory: &SinkFactory) {
    let mut out: Option<Out<'_>> = None;
    let mut dec: Option<Dec<'_>> = None;
    let mut pending: VecDeque<f32> = VecDeque::new();
    loop {
        match rx.recv_timeout(POLL) {
            Ok(pkt) => {
                if out.is_none() {
                    match factory() {
                        Ok(sink) => {
                            let (rate, channels) = sink.format();
                            out = Some(Out {
                                sink,
                                rate,
                                channels: channels.max(1),
                                _live: Live::new(&shared.live),
                            });
                        }
                        Err(e) => {
                            tracing::warn!(target: "camdeck::audio", error = %e, "audio output unavailable");
                            shared.failed.store(true, Relaxed);
                            return;
                        }
                    }
                }
                let Some(o) = out.as_mut() else { return };
                let latency = o.sink.latency() + frames_time(pending.len(), o.rate, o.channels);
                let anchor = *lock(&shared.anchor);
                match schedule(pkt.pts_us, anchor, Instant::now(), latency) {
                    Sync::Drop => continue,
                    Sync::Wait(d) => {
                        flush(o, &mut pending, shared);
                        std::thread::sleep(d);
                    }
                    Sync::Play => {}
                }
                if dec.as_ref().is_none_or(|d| d.codec != pkt.codec) {
                    // Free the old decoder before opening the next.
                    drop(dec.take());
                    match AudioDecoder::open(pkt.codec) {
                        Ok(d) => {
                            dec = Some(Dec {
                                codec: pkt.codec,
                                dec: d,
                                resampler: Resampler::new(o.channels),
                                _live: Live::new(&shared.live),
                            });
                        }
                        Err(e) => {
                            tracing::warn!(target: "camdeck::audio", error = %e, "audio decoder unavailable");
                            shared.failed.store(true, Relaxed);
                            return;
                        }
                    }
                }
                let Some(d) = dec.as_mut() else { continue };
                match d.dec.decode(&pkt.data) {
                    Ok(pcm) => {
                        if pcm.samples.is_empty() {
                            continue;
                        }
                        let mapped = map_channels(&pcm.samples, pcm.channels, o.channels);
                        let mut res = Vec::new();
                        d.resampler.process(&mapped, pcm.rate, o.rate, &mut res);
                        pending.extend(res);
                        let max = (MAX_PENDING.as_millis() as usize)
                            * o.rate as usize
                            * usize::from(o.channels)
                            / 1000;
                        while pending.len() > max {
                            for _ in 0..o.channels {
                                pending.pop_front();
                            }
                        }
                    }
                    Err(e) => {
                        tracing::debug!(target: "camdeck::audio", error = %e, "audio packet not decoded");
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if let Some(o) = out.as_mut()
            && !flush(o, &mut pending, shared)
        {
            return;
        }
    }
}

/// Writes as much pending audio as the output takes, at the current volume. `false` when
/// the output failed.
fn flush(o: &mut Out<'_>, pending: &mut VecDeque<f32>, shared: &TapShared) -> bool {
    if pending.is_empty() {
        return true;
    }
    let vol = f32::from_bits(shared.volume.load(Relaxed));
    let (a, b) = pending.as_slices();
    let mut buf: Vec<f32> = Vec::with_capacity(pending.len());
    buf.extend(a.iter().chain(b).map(|s| s * vol));
    match o.sink.write(&buf) {
        Ok(frames) => {
            let n = (frames * usize::from(o.channels)).min(pending.len());
            pending.drain(..n);
            true
        }
        Err(e) => {
            tracing::warn!(target: "camdeck::audio", error = %e, "audio output failed");
            shared.failed.store(true, Relaxed);
            false
        }
    }
}

fn frames_time(samples: usize, rate: u32, channels: u16) -> Duration {
    if rate == 0 {
        return Duration::ZERO;
    }
    let frames = samples / usize::from(channels.max(1));
    Duration::from_micros((frames as u64).saturating_mul(1_000_000) / u64::from(rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64) -> Instant {
        // A fixed base keeps the arithmetic exact.
        static BASE: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
        *BASE + Duration::from_millis(ms)
    }

    #[test]
    fn schedule_plays_drops_and_waits_by_the_video_clock() {
        let anchor = Some((10_000_000, at(1000)));
        let z = Duration::ZERO;
        // On time.
        assert_eq!(schedule(Some(10_100_000), anchor, at(1100), z), Sync::Play);
        // 200 ms late: still played.
        assert_eq!(schedule(Some(10_000_000), anchor, at(1200), z), Sync::Play);
        // 400 ms late: dropped. Output latency counts toward lateness.
        assert_eq!(schedule(Some(10_000_000), anchor, at(1400), z), Sync::Drop);
        assert_eq!(
            schedule(
                Some(10_000_000),
                anchor,
                at(1200),
                Duration::from_millis(150)
            ),
            Sync::Drop
        );
        // Early: waits, capped at 300 ms.
        assert_eq!(
            schedule(Some(10_100_000), anchor, at(1000), z),
            Sync::Wait(Duration::from_millis(100))
        );
        assert_eq!(
            schedule(Some(12_000_000), anchor, at(1000), z),
            Sync::Wait(MAX_LATE)
        );
        // Unrelated clocks (camera reset, separate RTP bases): resync and play.
        assert_eq!(schedule(Some(0), anchor, at(1000), z), Sync::Play);
        assert_eq!(schedule(Some(99_000_000), anchor, at(1000), z), Sync::Play);
        // No PTS or no video yet: play at once.
        assert_eq!(schedule(None, anchor, at(1000), z), Sync::Play);
        assert_eq!(schedule(Some(1), None, at(1000), z), Sync::Play);
    }

    fn mulaw(pts_us: i64) -> AudioPacket {
        // 20 ms of µ-law silence (0xFF).
        AudioPacket {
            codec: AudioCodec::Mulaw,
            data: vec![0xFF; 160],
            pts_us: Some(pts_us),
        }
    }

    fn wait_for(cond: impl FnMut() -> bool) -> bool {
        camdeck_core::test_support::poll_until(
            Duration::from_secs(10),
            Duration::from_millis(2),
            cond,
        )
    }

    #[test]
    fn no_audio_objects_exist_while_muted() {
        let (factory, made, written) = FakeSink::factory(48_000, 2);
        let tap = AudioTap::new(factory);
        for i in 0..50 {
            tap.push(mulaw(i * 20_000));
            tap.video_shown(Some(i * 20_000));
        }
        assert_eq!(tap.codec(), Some(AudioCodec::Mulaw));
        assert_eq!(tap.live_objects(), 0);
        assert_eq!(made.load(Relaxed), 0);
        assert!(tap.player.lock().unwrap().is_none());

        tap.set_enabled(true);
        for i in 0..5 {
            tap.push(mulaw(i * 20_000));
        }
        assert!(wait_for(|| tap.live_objects() == 2));
        assert!(wait_for(|| !written.lock().unwrap().is_empty()));
        assert_eq!(made.load(Relaxed), 1);

        tap.set_enabled(false);
        assert!(tap.player.lock().unwrap().is_none());
        assert!(wait_for(|| tap.live_objects() == 0));
        let before = written.lock().unwrap().len();
        tap.push(mulaw(0));
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(written.lock().unwrap().len(), before);
    }

    #[test]
    fn muting_does_not_wait_for_a_sleeping_player() {
        let (factory, _, _) = FakeSink::factory(48_000, 2);
        let tap = AudioTap::new(factory);
        tap.set_enabled(true);
        // A packet 290 ms ahead of the video makes the player sleep before playing it.
        tap.video_shown(Some(0));
        tap.push(mulaw(290_000));
        assert!(wait_for(|| tap.live_objects() == 1));
        std::thread::sleep(Duration::from_millis(20));
        let start = Instant::now();
        tap.set_enabled(false);
        assert!(
            start.elapsed() < Duration::from_millis(150),
            "mute waited {:?}",
            start.elapsed()
        );
        assert!(wait_for(|| tap.live_objects() == 0));
    }

    #[test]
    fn plays_resampled_stereo_at_the_volume() {
        let (factory, _, written) = FakeSink::factory(16_000, 2);
        let tap = AudioTap::new(factory);
        tap.set_volume(0.5);
        tap.set_enabled(true);
        // µ-law 0x80 decodes to +32124: almost full scale.
        tap.push(AudioPacket {
            codec: AudioCodec::Mulaw,
            data: vec![0x80; 800],
            pts_us: None,
        });
        // 100 ms at 8 kHz -> 16 kHz stereo is 3200 samples.
        assert!(wait_for(|| written.lock().unwrap().len() >= 3100));
        let w = written.lock().unwrap();
        let tail = &w[100..3000];
        assert!(
            tail.iter().all(|s| (s - 0.49).abs() < 0.02),
            "{:?}",
            &tail[..4]
        );
    }

    #[test]
    fn a_failing_output_marks_the_tap_failed() {
        let factory: SinkFactory = Arc::new(|| Err("no device".to_owned()));
        let tap = AudioTap::new(factory);
        tap.set_enabled(true);
        tap.push(mulaw(0));
        assert!(wait_for(|| tap.failed()));
        assert_eq!(tap.live_objects(), 0);
        tap.set_enabled(false);
        tap.set_enabled(true);
        assert!(!tap.failed());
    }

    #[test]
    fn a_codec_is_noted_once_per_stream() {
        let (factory, _, _) = FakeSink::factory(48_000, 2);
        let tap = AudioTap::new(factory);
        assert!(tap.note_codec(AudioCodec::Alaw));
        assert!(!tap.note_codec(AudioCodec::Alaw));
        assert!(tap.note_codec(AudioCodec::Aac));
        tap.reset_stream();
        assert!(tap.note_codec(AudioCodec::Aac));
    }

    #[test]
    fn reset_stream_forgets_the_codec() {
        let (factory, _, _) = FakeSink::factory(48_000, 2);
        let tap = AudioTap::new(factory);
        assert_eq!(tap.codec(), None);
        tap.push(mulaw(0));
        assert_eq!(tap.codec(), Some(AudioCodec::Mulaw));
        tap.reset_stream();
        assert_eq!(tap.codec(), None);
    }

    #[test]
    fn volume_is_clamped() {
        let (factory, _, _) = FakeSink::factory(48_000, 2);
        let tap = AudioTap::new(factory);
        tap.set_volume(2.0);
        assert_eq!(tap.volume(), 1.0);
        tap.set_volume(-1.0);
        assert_eq!(tap.volume(), 0.0);
        tap.set_volume(f32::NAN);
        assert_eq!(tap.volume(), 1.0);
    }
}
