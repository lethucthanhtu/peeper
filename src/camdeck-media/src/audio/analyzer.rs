//! Preview-only speech analyzer subscriber for compressed camera audio.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use camdeck_core::sync::lock;

use super::decode::AudioDecoder;
use super::resample::{Resampler, map_channels};
use super::vad::{EnergyVad, Frame, Quality, Sensitivity};
use super::{AudioCodec, AudioPacket};

mod policy;

pub use self::policy::AlertCounters;
use self::policy::AlertPolicy;

/// States reachable by the S2 analyzer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnalyzerStatus {
    Off,
    NotStreaming,
    Listening,
    Speech,
    /// No speech now, and new speech would not alert yet.
    Cooldown,
    LowQuality,
    Degraded,
    Reconnecting,
    NoAudio,
    UnsupportedCodec,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnalyzerSnapshot {
    pub status: AnalyzerStatus,
    pub speech_share: u8,
    pub snr_margin_db: Option<f32>,
    pub dropped_packets: u64,
    /// This snapshot raises a speech alert. It is true once per alert.
    pub alert: bool,
}

impl Default for AnalyzerSnapshot {
    fn default() -> Self {
        Self {
            status: AnalyzerStatus::Listening,
            speech_share: 0,
            snr_margin_db: None,
            dropped_packets: 0,
            alert: false,
        }
    }
}

/// Per-camera alert settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnalyzerSettings {
    pub sensitivity: Sensitivity,
    /// Least time between two alerts; never shorter than the 10 s merge gap.
    pub cooldown: Duration,
}

impl Default for AnalyzerSettings {
    fn default() -> Self {
        Self {
            sensitivity: Sensitivity::default(),
            cooldown: Duration::from_secs(60),
        }
    }
}

/// Hypothesis: the numbers are published at 4 Hz. Status changes and alerts never wait.
const PUBLISH_INTERVAL: Duration = Duration::from_millis(250);
/// Hypothesis: a camera that stays open for this long without audio reports why it cannot hear.
const NO_AUDIO_TIMEOUT: Duration = Duration::from_secs(10);
/// Hypothesis: keep the learned room floor across only short reconnect outages.
const FLOOR_SURVIVAL_GAP: Duration = Duration::from_secs(60);

/// Compressed packets waiting for the worker; when full, the oldest is dropped and counted.
const QUEUE_DEPTH: usize = 8;

#[derive(Default)]
struct QueueState {
    packets: VecDeque<AudioPacket>,
    gap_at: Option<Instant>,
    no_audio_at: Option<Instant>,
    attached: bool,
    dropped: u64,
    counters: AlertCounters,
    closed: bool,
}

enum Next {
    Packet(AudioPacket, u64),
    Gap(Instant, u64),
    TimedOut,
    Closed,
}

/// Every wait condition lives under `state`, so a wakeup cannot be lost.
#[derive(Default)]
struct Queue {
    state: Mutex<QueueState>,
    wake: Condvar,
}

impl Queue {
    fn state(&self) -> MutexGuard<'_, QueueState> {
        lock(&self.state)
    }

    /// Waits for a packet, a known stream gap, or an armed no-audio timeout.
    fn next(&self) -> Next {
        let mut state = self.state();
        loop {
            if state.closed {
                return Next::Closed;
            }
            if let Some(at) = state.gap_at.take() {
                return Next::Gap(at, state.dropped);
            }
            if let Some(packet) = state.packets.pop_front() {
                return Next::Packet(packet, state.dropped);
            }
            match state.no_audio_at {
                Some(deadline) => {
                    let now = Instant::now();
                    if now >= deadline {
                        state.no_audio_at = None;
                        return Next::TimedOut;
                    }
                    let (next, _) = self
                        .wake
                        .wait_timeout(state, deadline.saturating_duration_since(now))
                        .unwrap_or_else(|e| e.into_inner());
                    state = next;
                }
                None => {
                    state = self.wake.wait(state).unwrap_or_else(|e| e.into_inner());
                }
            }
        }
    }

    fn attach(&self, timeout: Duration) {
        let mut state = self.state();
        if !state.closed {
            state.attached = true;
            state.no_audio_at = Some(Instant::now() + timeout);
            self.wake.notify_one();
        }
    }

    fn detach(&self) {
        let mut state = self.state();
        state.attached = false;
        state.no_audio_at = None;
        self.wake.notify_one();
    }

    fn push(&self, packet: AudioPacket, timeout: Duration) {
        let mut state = self.state();
        if !state.attached {
            return;
        }
        if state.packets.len() == QUEUE_DEPTH {
            state.packets.pop_front();
            state.dropped += 1;
        }
        state.packets.push_back(packet);
        state.no_audio_at = Some(Instant::now() + timeout);
        self.wake.notify_one();
    }

    fn gap(&self) {
        let mut state = self.state();
        if state.closed {
            return;
        }
        state.packets.clear();
        state.gap_at = Some(Instant::now());
        self.wake.notify_one();
    }
}

/// A bounded, drop-oldest compressed packet subscriber. `push` never waits for the worker.
///
/// Dropping it closes the queue and returns at once: the worker thread is detached and exits
/// by itself, so a slow decode or callback never blocks the caller (often the UI thread). A
/// callback that is already running may still finish after the drop.
pub struct AudioAnalyzer {
    queue: Arc<Queue>,
}

impl AudioAnalyzer {
    /// An analyzer with the default settings.
    pub fn new(
        on_snapshot: impl Fn(AnalyzerSnapshot) + Send + Sync + 'static,
    ) -> Result<Arc<Self>, String> {
        Self::with_settings(AnalyzerSettings::default(), on_snapshot)
    }

    pub fn with_settings(
        settings: AnalyzerSettings,
        on_snapshot: impl Fn(AnalyzerSnapshot) + Send + Sync + 'static,
    ) -> Result<Arc<Self>, String> {
        let queue = Arc::new(Queue::default());
        let worker_queue = Arc::clone(&queue);
        thread::Builder::new()
            .name("peeper-audio-analyzer".into())
            .spawn(move || run(&worker_queue, settings, &on_snapshot))
            .map_err(|error| format!("audio analyzer thread: {error}"))?;
        Ok(Arc::new(Self { queue }))
    }

    pub fn push(&self, packet: AudioPacket) {
        self.queue.push(packet, NO_AUDIO_TIMEOUT);
    }

    /// Starts the no-audio timer when this analyzer is attached to an open pipeline.
    pub fn attach(&self) {
        self.queue.attach(NO_AUDIO_TIMEOUT);
    }

    /// Stops the no-audio timer after the pipeline releases this analyzer.
    pub fn detach(&self) {
        self.queue.detach();
    }

    /// Marks a closed or replaced stream as unknown before another session can feed this analyzer.
    pub fn gap(&self) {
        self.queue.gap();
    }

    pub fn dropped_packets(&self) -> u64 {
        self.queue.state().dropped
    }

    /// Counts up to the last fully processed packet.
    pub fn counters(&self) -> AlertCounters {
        self.queue.state().counters
    }
}

impl Drop for AudioAnalyzer {
    fn drop(&mut self) {
        let mut state = self.queue.state();
        state.closed = true;
        state.packets.clear();
        self.queue.wake.notify_one();
    }
}

fn run(queue: &Queue, settings: AnalyzerSettings, callback: &dyn Fn(AnalyzerSnapshot)) {
    let publish = |snapshot| {
        if !queue.state().closed {
            callback(snapshot);
        }
    };
    let mut worker = Worker::new(settings);
    loop {
        match queue.next() {
            Next::Packet(packet, dropped) => {
                worker.process(&packet, dropped, Instant::now(), &publish);
            }
            Next::Gap(at, dropped) => worker.gap(at, dropped, &publish),
            Next::TimedOut => worker.no_audio(Instant::now(), &publish),
            Next::Closed => break,
        }
        queue.state().counters = worker.policy.counters();
    }
}

/// Decode, VAD and alert state, owned by the worker thread.
struct Worker {
    decoder: Option<(AudioCodec, AudioDecoder)>,
    resampler: Resampler,
    vad: EnergyVad,
    policy: AlertPolicy,
    seen_dropped: u64,
    last_packet: Option<Instant>,
    awaiting_packet_after_gap: bool,
    /// Status and time of the last published snapshot.
    published: Option<(AnalyzerStatus, Instant)>,
}

impl Worker {
    fn new(settings: AnalyzerSettings) -> Self {
        Self {
            decoder: None,
            resampler: Resampler::new(1),
            vad: EnergyVad::new(settings.sensitivity),
            policy: AlertPolicy::new(settings.cooldown),
            seen_dropped: 0,
            last_packet: None,
            awaiting_packet_after_gap: false,
            published: None,
        }
    }

    /// Analyzes one packet. `dropped` is the queue's drop count when the packet was taken: a
    /// change means audio is missing right before this packet.
    fn process(
        &mut self,
        packet: &AudioPacket,
        dropped: u64,
        now: Instant,
        publish: &dyn Fn(AnalyzerSnapshot),
    ) {
        let unmeasured = |status| AnalyzerSnapshot {
            status,
            dropped_packets: dropped,
            ..AnalyzerSnapshot::default()
        };
        if self.awaiting_packet_after_gap {
            if self
                .last_packet
                .is_some_and(|last| now.saturating_duration_since(last) >= FLOOR_SURVIVAL_GAP)
            {
                self.vad.reset_floor();
            }
            self.awaiting_packet_after_gap = false;
        }
        if dropped != self.seen_dropped {
            self.seen_dropped = dropped;
            self.reset_after_gap(false);
            self.publish(unmeasured(AnalyzerStatus::Degraded), now, publish);
        }
        if self
            .decoder
            .as_ref()
            .is_none_or(|(codec, _)| *codec != packet.codec)
        {
            self.decoder = AudioDecoder::open(packet.codec)
                .ok()
                .map(|d| (packet.codec, d));
            self.vad.gap();
        }
        let Some((_, decoder)) = self.decoder.as_mut() else {
            self.publish(unmeasured(AnalyzerStatus::UnsupportedCodec), now, publish);
            return;
        };
        let Ok(pcm) = decoder.decode(&packet.data) else {
            self.vad.gap();
            self.publish(unmeasured(AnalyzerStatus::Degraded), now, publish);
            return;
        };
        let mono = map_channels(&pcm.samples, pcm.channels, 1);
        let mut samples = Vec::new();
        self.resampler
            .process(&mono, pcm.rate, 16_000, &mut samples);
        for frame in self.vad.push(&samples) {
            let alert = self.policy.observe(&frame, now);
            let snapshot = AnalyzerSnapshot {
                status: self.status(&frame, now),
                speech_share: frame.speech_share,
                snr_margin_db: frame.snr_db,
                dropped_packets: dropped,
                alert,
            };
            self.publish(snapshot, now, publish);
        }
        self.last_packet = Some(now);
    }

    fn gap(&mut self, now: Instant, dropped: u64, publish: &dyn Fn(AnalyzerSnapshot)) {
        self.seen_dropped = dropped;
        self.awaiting_packet_after_gap = true;
        self.reset_after_gap(false);
        self.publish(
            AnalyzerSnapshot {
                status: AnalyzerStatus::Degraded,
                dropped_packets: dropped,
                ..AnalyzerSnapshot::default()
            },
            now,
            publish,
        );
    }

    fn no_audio(&mut self, now: Instant, publish: &dyn Fn(AnalyzerSnapshot)) {
        self.awaiting_packet_after_gap = true;
        self.reset_after_gap(false);
        self.publish(
            AnalyzerSnapshot {
                status: AnalyzerStatus::NoAudio,
                dropped_packets: self.seen_dropped,
                ..AnalyzerSnapshot::default()
            },
            now,
            publish,
        );
    }

    fn status(&self, frame: &Frame, now: Instant) -> AnalyzerStatus {
        if frame.quality == Quality::Low {
            AnalyzerStatus::LowQuality
        } else if frame.evidence {
            AnalyzerStatus::Speech
        } else if self.policy.cooling_down(now) {
            AnalyzerStatus::Cooldown
        } else {
            AnalyzerStatus::Listening
        }
    }

    /// Passes on alerts and status changes at once, and anything else at 4 Hz.
    fn publish(
        &mut self,
        snapshot: AnalyzerSnapshot,
        now: Instant,
        publish: &dyn Fn(AnalyzerSnapshot),
    ) {
        let waits = self.published.is_some_and(|(status, at)| {
            status == snapshot.status && now.saturating_duration_since(at) < PUBLISH_INTERVAL
        });
        if waits && !snapshot.alert {
            return;
        }
        self.published = Some((snapshot.status, now));
        publish(snapshot);
    }

    /// Lost audio is unknown, never quiet. No decoder, resampler or partial VAD frame may join
    /// samples from both sides of the gap, or the join would train the noise floor.
    fn reset_after_gap(&mut self, reset_floor: bool) {
        self.decoder = None;
        self.resampler = Resampler::new(1);
        if reset_floor {
            self.vad.reset_floor();
        } else {
            self.vad.gap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};

    const TIMEOUT: Duration = Duration::from_secs(10);
    /// Mu-law codes: near-silent, and two loud unclipped levels 12 dB apart.
    const QUIET: u8 = 0xFE;
    const LOUD: u8 = 0x90;
    const LESS_LOUD: u8 = 0xB0;
    /// Speech changes level all the time; a steady tone would count as noise.
    const SPEECH: &[u8] = &[LOUD, LESS_LOUD];
    const MULAW_MAX: u8 = 0x80;

    fn mulaw(code: u8, samples: usize) -> AudioPacket {
        AudioPacket {
            codec: AudioCodec::Mulaw,
            data: vec![code; samples],
            pts_us: None,
        }
    }

    /// An analyzer whose worker is stuck in its first callback until the returned sender is
    /// dropped. The receiver disconnects when the worker thread ends.
    fn stalled() -> (Arc<AudioAnalyzer>, Sender<()>, Receiver<AnalyzerSnapshot>) {
        let (tx, rx) = mpsc::channel();
        let (gate, gate_rx) = mpsc::channel::<()>();
        let gate_rx = Mutex::new(gate_rx);
        let analyzer = AudioAnalyzer::new(move |snapshot| {
            let _ = tx.send(snapshot);
            let _ = lock(&gate_rx).recv();
        })
        .expect("test analyzer");
        analyzer.attach();
        analyzer.push(mulaw(QUIET, 160));
        rx.recv_timeout(TIMEOUT).expect("first snapshot");
        (analyzer, gate, rx)
    }

    /// A worker on a fake clock that only moves when told to.
    struct Bench {
        worker: Worker,
        now: Instant,
    }

    impl Bench {
        fn new(settings: AnalyzerSettings) -> Self {
            Self {
                worker: Worker::new(settings),
                now: Instant::now(),
            }
        }

        fn process(&mut self, packet: &AudioPacket, dropped: u64) -> Vec<AnalyzerSnapshot> {
            let out = RefCell::new(Vec::new());
            self.worker.process(packet, dropped, self.now, &|snapshot| {
                out.borrow_mut().push(snapshot);
            });
            out.into_inner()
        }

        /// Plays `frames` 10 ms packets that cycle through `codes`, in real time.
        fn play(&mut self, codes: &[u8], frames: usize) -> Vec<AnalyzerSnapshot> {
            let mut out = Vec::new();
            for code in codes.iter().cycle().take(frames) {
                out.extend(self.process(&mulaw(*code, 80), 0));
                self.now += Duration::from_millis(10);
            }
            out
        }

        fn gap(&mut self, dropped: u64) -> Vec<AnalyzerSnapshot> {
            let out = RefCell::new(Vec::new());
            self.worker.gap(self.now, dropped, &|snapshot| {
                out.borrow_mut().push(snapshot);
            });
            out.into_inner()
        }
    }

    #[test]
    fn queue_is_bounded_and_drops_oldest() {
        let (analyzer, _gate, _rx) = stalled();
        for n in 0..10 {
            analyzer.push(mulaw(n, 1));
        }
        assert_eq!(analyzer.dropped_packets(), 2);
        let state = analyzer.queue.state();
        let queued: Vec<u8> = state.packets.iter().map(|p| p.data[0]).collect();
        assert_eq!(queued, (2..10).collect::<Vec<u8>>());
    }

    #[test]
    fn queue_drop_is_published_as_one_degraded_gap() {
        let (analyzer, gate, rx) = stalled();
        for _ in 0..QUEUE_DEPTH + 2 {
            analyzer.push(mulaw(QUIET, 160));
        }
        drop(gate);
        // The gap and the return to listening are status changes, so both are certain.
        let mut after: Vec<AnalyzerSnapshot> = (0..2)
            .map(|_| rx.recv_timeout(TIMEOUT).expect("snapshot after the gap"))
            .collect();
        let deadline = Instant::now() + TIMEOUT;
        while analyzer.counters().analysed_frames < 2 * QUEUE_DEPTH as u64 {
            assert!(Instant::now() < deadline, "the queue was not processed");
            thread::sleep(Duration::from_millis(1));
        }
        after.extend(rx.try_iter());
        assert_eq!(after[0].status, AnalyzerStatus::Degraded);
        assert_eq!(after[0].snr_margin_db, None);
        assert_eq!(after[1].status, AnalyzerStatus::Listening);
        assert!(after.iter().all(|s| s.dropped_packets == 2));
        let degraded = after
            .iter()
            .filter(|s| s.status == AnalyzerStatus::Degraded)
            .count();
        assert_eq!(degraded, 1);
    }

    #[test]
    fn dropping_an_idle_analyzer_always_ends_the_worker() {
        for _ in 0..200 {
            let (tx, rx) = mpsc::channel();
            let analyzer = AudioAnalyzer::new(move |snapshot| {
                let _ = tx.send(snapshot);
            })
            .expect("test analyzer");
            drop(analyzer);
            assert_eq!(
                rx.recv_timeout(TIMEOUT),
                Err(RecvTimeoutError::Disconnected)
            );
        }
    }

    #[test]
    fn drop_does_not_wait_for_a_busy_worker_or_publish_afterwards() {
        let (analyzer, gate, rx) = stalled();
        analyzer.push(mulaw(QUIET, 160));
        let (done_tx, done_rx) = mpsc::channel();
        thread::spawn(move || {
            drop(analyzer);
            let _ = done_tx.send(());
        });
        done_rx
            .recv_timeout(TIMEOUT)
            .expect("drop returned while the callback was still blocked");
        drop(gate);
        assert_eq!(
            rx.recv_timeout(TIMEOUT),
            Err(RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn samples_are_not_joined_across_a_gap() {
        // Neither packet fills a 10 ms frame alone; together they do.
        let mut joined = Bench::new(AnalyzerSettings::default());
        assert!(joined.process(&mulaw(QUIET, 50), 0).is_empty());
        assert_eq!(joined.process(&mulaw(QUIET, 50), 0).len(), 1);

        let mut split = Bench::new(AnalyzerSettings::default());
        assert!(split.process(&mulaw(QUIET, 50), 0).is_empty());
        let out = split.process(&mulaw(QUIET, 50), 1);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].status, AnalyzerStatus::Degraded);
    }

    #[test]
    fn no_audio_is_reported_after_the_timeout_and_a_packet_recovers() {
        let queue = Queue::default();
        queue.attach(Duration::from_millis(1));
        thread::sleep(Duration::from_millis(2));
        assert!(matches!(queue.next(), Next::TimedOut));
        queue.push(mulaw(QUIET, 160), Duration::from_millis(1));
        assert!(matches!(queue.next(), Next::Packet(_, 0)));
    }

    #[test]
    fn detaching_disarms_the_no_audio_timer() {
        let queue = Arc::new(Queue::default());
        queue.attach(Duration::from_millis(1));
        queue.detach();
        let waiting = Arc::clone(&queue);
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(waiting.next());
        });
        assert!(
            matches!(
                rx.recv_timeout(Duration::from_millis(10)),
                Err(RecvTimeoutError::Timeout)
            ),
            "a detached analyzer must not report no audio"
        );
        {
            let mut state = queue.state();
            state.closed = true;
            queue.wake.notify_one();
        }
        assert!(matches!(rx.recv_timeout(TIMEOUT), Ok(Next::Closed)));
    }

    #[test]
    fn no_audio_marks_the_next_packet_as_an_unknown_gap() {
        let mut bench = Bench::new(AnalyzerSettings::default());
        bench.play(&[QUIET], 110);
        let out = RefCell::new(Vec::new());
        bench.now += NO_AUDIO_TIMEOUT;
        bench.worker.no_audio(bench.now, &|snapshot| {
            out.borrow_mut().push(snapshot);
        });
        assert_eq!(out.into_inner()[0].status, AnalyzerStatus::NoAudio);
        let recovered = bench.process(&mulaw(QUIET, 160), 0);
        assert_eq!(recovered[0].status, AnalyzerStatus::Listening);
        assert!(recovered[0].snr_margin_db.is_some());
    }

    #[test]
    fn reconnect_floor_reset_is_decided_by_the_first_packet_after_the_gap() {
        let mut short = Bench::new(AnalyzerSettings::default());
        short.play(&[QUIET], 110);
        assert_eq!(short.gap(0)[0].status, AnalyzerStatus::Degraded);
        short.now += FLOOR_SURVIVAL_GAP - Duration::from_secs(1);
        short.process(&mulaw(QUIET, 160), 0);
        assert_eq!(
            short.worker.vad.push(&vec![0.001; 160])[0].quality,
            Quality::Good,
            "a short reconnect keeps the floor"
        );

        let mut long = Bench::new(AnalyzerSettings::default());
        long.play(&[QUIET], 110);
        assert_eq!(long.gap(0)[0].status, AnalyzerStatus::Degraded);
        long.now += FLOOR_SURVIVAL_GAP;
        long.process(&mulaw(QUIET, 160), 0);
        assert_eq!(
            long.worker.vad.push(&vec![0.001; 160])[0].quality,
            Quality::Unknown,
            "a minute-long outage resets the floor"
        );
    }

    #[test]
    fn gap_clears_speech_evidence_but_keeps_the_noise_floor() {
        let mut bench = Bench::new(AnalyzerSettings::default());
        bench.play(&[QUIET], 110);
        let before = bench.play(SPEECH, 200);
        let last = before.last().expect("frames before the gap");
        assert_eq!(last.status, AnalyzerStatus::Speech);
        assert!(last.speech_share >= 50);

        let after = bench.process(&mulaw(LOUD, 80 * 2), 3);
        assert_eq!(after[0].status, AnalyzerStatus::Degraded);
        assert_eq!(after[0].dropped_packets, 3);
        let next = &after[1];
        assert_eq!(next.status, AnalyzerStatus::Cooldown);
        assert_eq!(next.speech_share, 0);
        assert!(next.snr_margin_db.is_some(), "the floor was relearned");
    }

    #[test]
    fn a_gap_records_drops_once_before_the_next_packet() {
        let mut bench = Bench::new(AnalyzerSettings::default());
        bench.play(&[QUIET], 110);
        assert_eq!(bench.gap(3)[0].dropped_packets, 3);
        bench.now += PUBLISH_INTERVAL;
        let after = bench.process(&mulaw(QUIET, 160), 3);
        assert!(
            after
                .iter()
                .all(|snapshot| snapshot.status != AnalyzerStatus::Degraded),
            "the packet after an already reported gap must not reset again"
        );
        let out = RefCell::new(Vec::new());
        bench.worker.no_audio(bench.now, &|snapshot| {
            out.borrow_mut().push(snapshot);
        });
        assert_eq!(out.into_inner()[0].dropped_packets, 3);
    }

    #[test]
    fn numbers_are_published_at_four_hertz() {
        let mut bench = Bench::new(AnalyzerSettings::default());
        // Ten seconds without a status change.
        assert_eq!(bench.play(&[QUIET], 1_000).len(), 40);
    }

    #[test]
    fn a_status_change_does_not_wait_for_the_interval() {
        let mut bench = Bench::new(AnalyzerSettings::default());
        assert_eq!(bench.play(&[QUIET], 3).len(), 1);
        let out = bench.process(&mulaw(MULAW_MAX, 160), 0);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].status, AnalyzerStatus::LowQuality);
    }

    #[test]
    fn long_speech_alerts_once_per_cooldown_then_waits() {
        let mut bench = Bench::new(AnalyzerSettings {
            cooldown: Duration::from_secs(20),
            ..AnalyzerSettings::default()
        });
        bench.play(&[QUIET], 110);
        let out = bench.play(SPEECH, 3_000);
        let alerts: Vec<_> = out.iter().filter(|s| s.alert).collect();
        assert_eq!(alerts.len(), 2);
        assert!(alerts.iter().all(|s| s.status == AnalyzerStatus::Speech));
        let counters = bench.worker.policy.counters();
        assert_eq!((counters.detections, counters.alerts), (1, 2));

        let quiet = bench.play(&[QUIET], 2_000);
        let mut statuses: Vec<_> = quiet.iter().map(|s| s.status).collect();
        statuses.dedup();
        assert_eq!(
            statuses,
            [
                AnalyzerStatus::Speech,
                AnalyzerStatus::Cooldown,
                AnalyzerStatus::Listening
            ]
        );
    }

    #[test]
    fn sensitivity_reaches_the_vad() {
        // Two mu-law levels 7.6 dB apart: over the high margin, under the normal one.
        let share = |sensitivity| {
            let mut bench = Bench::new(AnalyzerSettings {
                sensitivity,
                ..AnalyzerSettings::default()
            });
            bench.play(&[0xD0], 110);
            let out = bench.play(&[0xBE], 100);
            out.last().expect("snapshot").speech_share
        };
        assert!(share(Sensitivity::High) > 0);
        assert_eq!(share(Sensitivity::Normal), 0);
        assert_eq!(share(Sensitivity::Low), 0);
    }

    #[test]
    fn g711_full_scale_is_low_quality() {
        let status = |codec, code| {
            let packet = AudioPacket {
                codec,
                data: vec![code; 160],
                pts_us: None,
            };
            Bench::new(AnalyzerSettings::default()).process(&packet, 0)[0].status
        };
        // The loudest positive and negative codes, then the next one down.
        for (codec, clipped, loud) in [
            (AudioCodec::Mulaw, [MULAW_MAX, 0x00], 0x81),
            (AudioCodec::Alaw, [0xAA, 0x2A], 0xAB),
        ] {
            for code in clipped {
                assert_eq!(status(codec, code), AnalyzerStatus::LowQuality);
            }
            assert_eq!(status(codec, loud), AnalyzerStatus::Listening);
        }
    }
}
