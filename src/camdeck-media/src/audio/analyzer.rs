//! Preview-only speech analyzer subscriber for compressed camera audio.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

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

struct Queue {
    packets: Mutex<VecDeque<AudioPacket>>,
    wake: Condvar,
    closed: AtomicBool,
    dropped: AtomicU64,
}

/// A bounded, drop-oldest compressed packet subscriber. `push` never waits for the worker.
pub struct AudioAnalyzer {
    queue: Arc<Queue>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl AudioAnalyzer {
    pub fn new(
        on_snapshot: impl Fn(AnalyzerSnapshot) + Send + Sync + 'static,
    ) -> Result<Arc<Self>, String> {
        let queue = Arc::new(Queue {
            packets: Mutex::new(VecDeque::with_capacity(8)),
            wake: Condvar::new(),
            closed: AtomicBool::new(false),
            dropped: AtomicU64::new(0),
        });
        let worker_queue = Arc::clone(&queue);
        let callback = Arc::new(on_snapshot);
        let worker = thread::Builder::new()
            .name("peeper-audio-analyzer".into())
            .spawn(move || run(worker_queue, callback))
            .map_err(|error| format!("audio analyzer thread: {error}"))?;
        Ok(Arc::new(Self {
            queue,
            worker: Mutex::new(Some(worker)),
        }))
    }

    pub fn push(&self, packet: AudioPacket) {
        if self.queue.closed.load(Ordering::Relaxed) {
            return;
        }
        let mut packets = self.queue.packets.lock().unwrap_or_else(|e| e.into_inner());
        if packets.len() == 8 {
            packets.pop_front();
            self.queue.dropped.fetch_add(1, Ordering::Relaxed);
        }
        packets.push_back(packet);
        self.queue.wake.notify_one();
    }

    pub fn dropped_packets(&self) -> u64 {
        self.queue.dropped.load(Ordering::Relaxed)
    }
}

impl Drop for AudioAnalyzer {
    fn drop(&mut self) {
        self.queue.closed.store(true, Ordering::Relaxed);
        self.queue.wake.notify_one();
        if let Some(worker) = self.worker.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = worker.join();
        }
    }
}

fn run(queue: Arc<Queue>, callback: Arc<dyn Fn(AnalyzerSnapshot) + Send + Sync>) {
    let mut decoder: Option<(AudioCodec, AudioDecoder)> = None;
    let mut resampler = Resampler::new(1);
    let mut vad = EnergyVad::default();
    while !queue.closed.load(Ordering::Relaxed) {
        let packet = {
            let mut packets = queue.packets.lock().unwrap_or_else(|e| e.into_inner());
            while packets.is_empty() && !queue.closed.load(Ordering::Relaxed) {
                packets = queue.wake.wait(packets).unwrap_or_else(|e| e.into_inner());
            }
            packets.pop_front()
        };
        let Some(packet) = packet else { continue };
        if decoder
            .as_ref()
            .is_none_or(|(codec, _)| *codec != packet.codec)
        {
            decoder = AudioDecoder::open(packet.codec)
                .ok()
                .map(|d| (packet.codec, d));
            vad.gap();
        }
        let Some((_, decoder)) = decoder.as_mut() else {
            callback(AnalyzerSnapshot {
                status: AnalyzerStatus::UnsupportedCodec,
                dropped_packets: queue.dropped.load(Ordering::Relaxed),
                ..AnalyzerSnapshot::default()
            });
            continue;
        };
        let Ok(pcm) = decoder.decode(&packet.data) else {
            vad.gap();
            callback(AnalyzerSnapshot {
                status: AnalyzerStatus::Degraded,
                dropped_packets: queue.dropped.load(Ordering::Relaxed),
                ..AnalyzerSnapshot::default()
            });
            continue;
        };
        let mono = map_channels(&pcm.samples, pcm.channels, 1);
        let mut samples = Vec::new();
        resampler.process(&mono, pcm.rate, 16_000, &mut samples);
        for frame in vad.push(&samples) {
            let status = match frame.quality {
                Quality::Low => AnalyzerStatus::LowQuality,
                Quality::Unknown => AnalyzerStatus::Listening,
                Quality::Good if frame.evidence => AnalyzerStatus::Speech,
                Quality::Good => AnalyzerStatus::Listening,
            };
            callback(AnalyzerSnapshot {
                status,
                speech_share: u8::from(frame.speech) * 100,
                snr_margin_db: frame.snr_db,
                dropped_packets: queue.dropped.load(Ordering::Relaxed),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn queue_is_bounded_and_drops_oldest() {
        let (tx, _rx) = mpsc::channel();
        let analyzer = AudioAnalyzer::new(move |snapshot| {
            let _ = tx.send(snapshot);
        })
        .expect("test analyzer");
        for n in 0..10 {
            analyzer.push(AudioPacket {
                codec: AudioCodec::Mulaw,
                data: vec![n],
                pts_us: None,
            });
        }
        assert_eq!(analyzer.dropped_packets(), 2);
        drop(analyzer);
        std::thread::sleep(Duration::from_millis(1));
    }
}
