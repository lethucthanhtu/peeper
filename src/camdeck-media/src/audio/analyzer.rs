//! Preview-only speech analyzer subscriber for compressed camera audio.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;

use camdeck_core::sync::lock;

use super::decode::AudioDecoder;
use super::resample::{Resampler, map_channels};
use super::vad::{EnergyVad, Quality};
use super::{AudioCodec, AudioPacket};

/// States reachable by the S2 analyzer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnalyzerStatus {
    Off,
    NotStreaming,
    Listening,
    Speech,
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
}

impl Default for AnalyzerSnapshot {
    fn default() -> Self {
        Self {
            status: AnalyzerStatus::Listening,
            speech_share: 0,
            snr_margin_db: None,
            dropped_packets: 0,
        }
    }
}

/// Compressed packets waiting for the worker; when full, the oldest is dropped and counted.
const QUEUE_DEPTH: usize = 8;

#[derive(Default)]
struct QueueState {
    packets: VecDeque<AudioPacket>,
    dropped: u64,
    closed: bool,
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

    /// Waits for the next packet and the drop count at the moment it was taken. `None` once
    /// the queue is closed.
    fn next(&self) -> Option<(AudioPacket, u64)> {
        let mut state = self.state();
        loop {
            if state.closed {
                return None;
            }
            if let Some(packet) = state.packets.pop_front() {
                return Some((packet, state.dropped));
            }
            state = self.wake.wait(state).unwrap_or_else(|e| e.into_inner());
        }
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
    pub fn new(
        on_snapshot: impl Fn(AnalyzerSnapshot) + Send + Sync + 'static,
    ) -> Result<Arc<Self>, String> {
        let queue = Arc::new(Queue::default());
        let worker_queue = Arc::clone(&queue);
        thread::Builder::new()
            .name("peeper-audio-analyzer".into())
            .spawn(move || run(&worker_queue, &on_snapshot))
            .map_err(|error| format!("audio analyzer thread: {error}"))?;
        Ok(Arc::new(Self { queue }))
    }

    pub fn push(&self, packet: AudioPacket) {
        let mut state = self.queue.state();
        if state.packets.len() == QUEUE_DEPTH {
            state.packets.pop_front();
            state.dropped += 1;
        }
        state.packets.push_back(packet);
        self.queue.wake.notify_one();
    }

    pub fn dropped_packets(&self) -> u64 {
        self.queue.state().dropped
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

fn run(queue: &Queue, callback: &dyn Fn(AnalyzerSnapshot)) {
    let publish = |snapshot| {
        if !queue.state().closed {
            callback(snapshot);
        }
    };
    let mut worker = Worker::new();
    while let Some((packet, dropped)) = queue.next() {
        worker.process(&packet, dropped, &publish);
    }
}

/// Decode and VAD state, owned by the worker thread.
struct Worker {
    decoder: Option<(AudioCodec, AudioDecoder)>,
    resampler: Resampler,
    vad: EnergyVad,
    seen_dropped: u64,
}

impl Worker {
    fn new() -> Self {
        Self {
            decoder: None,
            resampler: Resampler::new(1),
            vad: EnergyVad::default(),
            seen_dropped: 0,
        }
    }

    /// Analyzes one packet. `dropped` is the queue's drop count when the packet was taken: a
    /// change means audio is missing right before this packet.
    fn process(&mut self, packet: &AudioPacket, dropped: u64, publish: &dyn Fn(AnalyzerSnapshot)) {
        let unmeasured = |status| AnalyzerSnapshot {
            status,
            dropped_packets: dropped,
            ..AnalyzerSnapshot::default()
        };
        if dropped != self.seen_dropped {
            self.seen_dropped = dropped;
            self.reset_after_gap();
            publish(unmeasured(AnalyzerStatus::Degraded));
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
            publish(unmeasured(AnalyzerStatus::UnsupportedCodec));
            return;
        };
        let Ok(pcm) = decoder.decode(&packet.data) else {
            self.vad.gap();
            publish(unmeasured(AnalyzerStatus::Degraded));
            return;
        };
        let mono = map_channels(&pcm.samples, pcm.channels, 1);
        let mut samples = Vec::new();
        self.resampler
            .process(&mono, pcm.rate, 16_000, &mut samples);
        for frame in self.vad.push(&samples) {
            let status = match frame.quality {
                Quality::Low => AnalyzerStatus::LowQuality,
                Quality::Unknown => AnalyzerStatus::Listening,
                Quality::Good if frame.evidence => AnalyzerStatus::Speech,
                Quality::Good => AnalyzerStatus::Listening,
            };
            publish(AnalyzerSnapshot {
                status,
                speech_share: u8::from(frame.speech) * 100,
                snr_margin_db: frame.snr_db,
                dropped_packets: dropped,
            });
        }
    }

    /// Lost audio is unknown, never quiet. No decoder, resampler or partial VAD frame may join
    /// samples from both sides of the gap, or the join would train the noise floor.
    fn reset_after_gap(&mut self) {
        self.decoder = None;
        self.resampler = Resampler::new(1);
        self.vad.gap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
    use std::time::Duration;

    const TIMEOUT: Duration = Duration::from_secs(10);
    /// Mu-law codes: near-silent, and two loud unclipped levels 12 dB apart.
    const QUIET: u8 = 0xFE;
    const LOUD: u8 = 0x90;
    const LESS_LOUD: u8 = 0xB0;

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
        analyzer.push(mulaw(QUIET, 160));
        rx.recv_timeout(TIMEOUT).expect("first snapshot");
        (analyzer, gate, rx)
    }

    fn process(worker: &mut Worker, packet: &AudioPacket, dropped: u64) -> Vec<AnalyzerSnapshot> {
        let out = RefCell::new(Vec::new());
        worker.process(packet, dropped, &|snapshot| out.borrow_mut().push(snapshot));
        out.into_inner()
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
        // Each queued packet holds about two 10 ms frames, so eight snapshots are certain.
        let after: Vec<AnalyzerSnapshot> = (0..8)
            .map(|_| rx.recv_timeout(TIMEOUT).expect("snapshot after the gap"))
            .collect();
        assert_eq!(after[0].status, AnalyzerStatus::Degraded);
        assert_eq!(after[0].snr_margin_db, None);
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
        let mut joined = Worker::new();
        assert!(process(&mut joined, &mulaw(QUIET, 50), 0).is_empty());
        assert_eq!(process(&mut joined, &mulaw(QUIET, 50), 0).len(), 1);

        let mut split = Worker::new();
        assert!(process(&mut split, &mulaw(QUIET, 50), 0).is_empty());
        let out = process(&mut split, &mulaw(QUIET, 50), 1);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].status, AnalyzerStatus::Degraded);
    }

    #[test]
    fn gap_clears_speech_evidence_but_keeps_the_noise_floor() {
        let mut worker = Worker::new();
        process(&mut worker, &mulaw(QUIET, 80 * 110), 0);
        // Speech changes level all the time; a steady tone would count as noise.
        let mut before = Vec::new();
        for n in 0..200 {
            let code = if n % 2 == 0 { LOUD } else { LESS_LOUD };
            before.extend(process(&mut worker, &mulaw(code, 80), 0));
        }
        let last = before.last().expect("frames before the gap");
        assert_eq!(last.status, AnalyzerStatus::Speech);

        let after = process(&mut worker, &mulaw(LOUD, 80 * 2), 3);
        assert_eq!(after[0].status, AnalyzerStatus::Degraded);
        assert_eq!(after[0].dropped_packets, 3);
        let next = &after[1];
        assert_eq!(next.status, AnalyzerStatus::Listening);
        assert_eq!(next.speech_share, 100);
        assert!(next.snr_margin_db.is_some(), "the floor was relearned");
    }
}
