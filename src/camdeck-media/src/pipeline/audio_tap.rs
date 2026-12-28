//! Audio and recording taps owned by a live pipeline.

use camdeck_core::caps::Codec;
use camdeck_core::sync::lock;

#[cfg(feature = "preview")]
use super::AudioAnalyzer;
use super::{AccessUnit, AudioPacket, AudioTap, Recorder, Shared, Tap};

impl Shared {
    pub(crate) fn tap(&self, codec: Codec, au: &AccessUnit) {
        if let Some(rec) = lock(&self.record).clone() {
            rec.push(codec, au);
        }
    }

    pub(super) fn set_recorder(&self, rec: Option<std::sync::Arc<Recorder>>) {
        *lock(&self.record) = rec;
    }

    fn audio(&self) -> Option<std::sync::Arc<AudioTap>> {
        lock(&self.audio).clone()
    }

    pub(super) fn set_audio(&self, tap: Option<std::sync::Arc<AudioTap>>) {
        *lock(&self.audio) = tap;
    }

    #[cfg(feature = "preview")]
    pub(super) fn take_analyzer(&self) -> Option<std::sync::Arc<AudioAnalyzer>> {
        lock(&self.analyzer).take()
    }

    #[cfg(feature = "preview")]
    pub(super) fn set_analyzer(&self, analyzer: Option<std::sync::Arc<AudioAnalyzer>>) {
        if let Some(analyzer) = &analyzer {
            analyzer.attach();
        }
        let old = {
            let mut current = lock(&self.analyzer);
            std::mem::replace(&mut *current, analyzer.clone())
        };
        if let Some(old) = old
            && analyzer
                .as_ref()
                .is_none_or(|analyzer| !std::sync::Arc::ptr_eq(&old, analyzer))
        {
            old.detach();
        }
    }

    pub(crate) fn tap_audio(&self, pkt: AudioPacket) {
        if let Some(rec) = lock(&self.record).clone() {
            rec.push_audio(&pkt);
        }
        #[cfg(feature = "preview")]
        if let Some(analyzer) = lock(&self.analyzer).as_ref() {
            analyzer.push(pkt.clone());
        }
        if self.slot().is_some()
            && let Some(tap) = self.audio()
        {
            tap.push(pkt);
        }
    }

    pub(super) fn video_shown(&self, pts_us: Option<i64>) {
        if pts_us.is_some()
            && self.slot().is_some()
            && self.visible.load(std::sync::atomic::Ordering::Relaxed)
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
        self.skips
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    fn on_drop(&self) {
        self.dropped
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}
