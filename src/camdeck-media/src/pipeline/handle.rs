//! Controls for one running pipeline.

use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

use camdeck_core::error::Error;
use camdeck_core::frame::FrameSlot;
use tokio::sync::oneshot;

#[cfg(feature = "preview")]
use super::AudioAnalyzer;
use super::{AudioTap, Ctrl, DemuxStats, PipelineHandle, Recorder, pack, pack_crop};
use camdeck_core::frame::CropRect;

impl PipelineHandle {
    pub fn set_target(&self, target: camdeck_core::frame::TileSize) {
        self.shared.target.store(pack(target), Relaxed);
    }

    pub fn set_crop(&self, crop: CropRect, sharp: bool) {
        self.shared.crop.store(pack_crop(crop), Relaxed);
        self.shared.sharp.store(sharp, Relaxed);
    }

    pub fn set_visible(&self, visible: bool) {
        self.shared.visible.store(visible, Relaxed);
    }

    pub fn stop_decoder(&self) {
        let _ = self.ctrl.send(Ctrl::Stop);
    }

    pub fn resume_decoder(&self, generation: u64) {
        let _ = self.ctrl.send(Ctrl::Resume(generation));
    }

    pub fn snapshot_jpeg(&self, quality: u8) -> oneshot::Receiver<Result<Vec<u8>, Error>> {
        let (tx, rx) = oneshot::channel();
        let _ = self.ctrl.send(Ctrl::Snapshot(quality, tx));
        rx
    }

    pub fn set_slot(&self, slot: Option<Arc<FrameSlot>>) {
        self.shared.set_slot(slot);
    }

    pub fn set_recorder(&self, rec: Option<Arc<Recorder>>) {
        self.shared.set_recorder(rec);
    }

    pub fn set_audio(&self, tap: Option<Arc<AudioTap>>) {
        self.shared.set_audio(tap);
    }

    #[cfg(feature = "preview")]
    pub fn set_analyzer(&self, analyzer: Option<Arc<AudioAnalyzer>>) {
        self.shared.set_analyzer(analyzer);
    }

    pub fn close(&mut self) {
        self.shared.closed.store(true, Relaxed);
        self.shared.set_recorder(None);
        #[cfg(feature = "preview")]
        if let Some(analyzer) = self.shared.analyzer() {
            analyzer.gap();
            self.shared.set_analyzer(None);
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }

    pub fn frames(&self) -> u64 {
        self.shared.frames()
    }

    pub fn stats(&self) -> DemuxStats {
        DemuxStats {
            dropped_aus: self.shared.dropped.load(Relaxed),
            skips: self.shared.skips(),
        }
    }

    #[cfg(feature = "fault-injection")]
    pub fn debug_slow_decoder(&self, per_au: std::time::Duration) {
        let ns = u64::try_from(per_au.as_nanos()).unwrap_or(u64::MAX);
        self.shared.slow_ns.store(ns, Relaxed);
    }
}

impl Drop for PipelineHandle {
    fn drop(&mut self) {
        self.close();
    }
}
