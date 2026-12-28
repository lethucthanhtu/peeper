//! Preview-only audio analyzer controls for a tile runner.

use std::sync::Arc;

use crate::audio::AudioAnalyzer;

use super::{Ctrl, Runner, TileHandle};

impl TileHandle {
    /// Installs an analyzer for the tile's camera audio, replacing the previous one; `None`
    /// removes it. The tile keeps it across reconnects and stream switches, fed by the playing
    /// stream only, and releases it when it closes.
    pub fn set_analyzer(&self, analyzer: Option<Arc<AudioAnalyzer>>) {
        let _ = self.ctrl.send(Ctrl::Analyzer(analyzer));
    }

    /// The analyzer the runner retains, observed through a weak reference so that reading it
    /// never keeps one alive.
    #[cfg(all(feature = "preview", feature = "test-support"))]
    pub fn analyzer(&self) -> Option<Arc<AudioAnalyzer>> {
        camdeck_core::sync::lock(&self.analyzer_state).upgrade()
    }
}

impl Runner {
    pub(super) fn set_analyzer(&mut self, analyzer: Option<Arc<AudioAnalyzer>>) {
        #[cfg(all(feature = "preview", feature = "test-support"))]
        {
            *camdeck_core::sync::lock(&self.analyzer_state) =
                analyzer.as_ref().map(Arc::downgrade).unwrap_or_default();
        }
        self.analyzer = analyzer;
        self.attach_analyzer();
    }

    /// Puts the retained analyzer on the playing pipeline. A pending one gets it only when it
    /// swaps in, so two streams never feed it at once; closing a pipeline detaches it.
    pub(super) fn attach_analyzer(&self) {
        if let Some(s) = &self.cur {
            s.pipe.set_analyzer(self.analyzer.clone());
        }
    }
}
