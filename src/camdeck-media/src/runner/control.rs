//! Commands sent to a tile runner.

use std::sync::Arc;

use camdeck_core::caps::StreamId;
use camdeck_core::error::Error;
use camdeck_core::traits::SourceOpener;
use tokio::sync::oneshot;

#[cfg(feature = "preview")]
use crate::audio::AudioAnalyzer;
use crate::recorder::Recorder;

use super::{Event, JpegRx, Runner, snapshot};

pub(super) enum Ctrl {
    Switch(Arc<dyn SourceOpener>, Option<StreamId>),
    Retry,
    Resume,
    Close,
    Snapshot(oneshot::Sender<Result<JpegRx, Error>>),
    /// Start (`Some`) or stop (`None`) recording the live stream.
    Record(Option<Arc<Recorder>>),
    /// Install (`Some`) or remove (`None`) the tile's audio analyzer.
    #[cfg(feature = "preview")]
    Analyzer(Option<Arc<AudioAnalyzer>>),
}

impl Runner {
    /// Applies controls that do not need to wait for a stream switch.
    pub(super) fn apply_ctrl(&mut self, control: Ctrl) {
        match control {
            Ctrl::Switch(opener, stream) => self.deferred.push_back((opener, stream)),
            Ctrl::Retry => self.queue.push_back(Event::UserRetry),
            Ctrl::Resume => {
                if let Some(gpu) = &self.gpu {
                    gpu.housekeeping();
                }
                self.queue.push_back(Event::Resume);
            }
            Ctrl::Snapshot(reply) => {
                let result = match &self.cur {
                    Some(session) => Ok(session.pipe.snapshot_jpeg(snapshot::FALLBACK_QUALITY)),
                    None => Err(Error::Offline { device: None }),
                };
                let _ = reply.send(result);
            }
            Ctrl::Close => self.queue.push_back(Event::Close),
            Ctrl::Record(recorder) => {
                if let Some(old) = std::mem::replace(&mut self.rec, recorder) {
                    old.stop();
                }
                self.sync_record();
            }
            #[cfg(feature = "preview")]
            Ctrl::Analyzer(analyzer) => self.set_analyzer(analyzer),
        }
    }
}
