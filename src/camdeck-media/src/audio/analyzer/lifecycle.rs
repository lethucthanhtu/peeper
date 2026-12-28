//! Public lifecycle controls for an attached speech analyzer.

use super::AudioAnalyzer;

impl AudioAnalyzer {
    /// Starts the no-audio timer when this analyzer is attached to an open pipeline.
    pub fn attach(&self) {
        self.queue.attach(super::NO_AUDIO_TIMEOUT);
    }

    /// Stops the no-audio timer after the pipeline releases this analyzer.
    pub fn detach(&self) {
        self.queue.detach();
    }

    /// Marks a closed or replaced stream as unknown before another session can feed this analyzer.
    pub fn gap(&self) {
        self.queue.gap();
    }

    /// Counts compressed packets dropped before the worker could analyze them.
    pub fn dropped_packets(&self) -> u64 {
        self.queue.state().dropped
    }

    /// Counts up to the last fully processed packet.
    pub fn counters(&self) -> super::AlertCounters {
        self.queue.state().counters
    }
}
