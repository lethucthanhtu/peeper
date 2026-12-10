//! Snapshots and recordings, and the folders they go to.

use std::path::PathBuf;
use std::time::Instant;

use camdeck_media::recorder::RecordError;
use camdeck_media::session::StateKind;

use super::effect::Effect;
use super::msg::Msg;
use super::shell::{Banner, BannerKind};
use super::{AppState, unrouted};

/// What the composition root reports about a tile's recording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordEvent {
    Started(Instant),
    /// Finished; the last file written, `None` when nothing was written.
    Saved(Option<PathBuf>),
    Failed(RecordError),
}

impl AppState {
    pub fn snapshot_dir(&self) -> PathBuf {
        self.settings
            .snapshot_dir
            .clone()
            .unwrap_or_else(|| self.settings.snapshots_default.clone())
    }

    /// The recording folder: the setting, else `<data folder>\recordings`.
    pub fn record_dir(&self) -> PathBuf {
        self.settings
            .record_dir
            .clone()
            .unwrap_or_else(|| self.settings.recordings_default.clone())
    }

    /// The folder offered for a new clip: the last one, else Videos, else the recording
    /// folder.
    pub fn clip_dir(&self) -> PathBuf {
        crate::clip::default_dir(
            self.settings.clip_dir.as_deref(),
            self.settings.videos_dir.as_deref(),
            &self.record_dir(),
        )
    }
}

/// Takes snapshots and starts or stops recordings.
pub(super) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::Snapshot(id) => vec![Effect::Snapshot(id, state.snapshot_dir())],
        Msg::SnapshotBatch(ids) => vec![Effect::SnapshotBatch(ids, state.snapshot_dir())],
        Msg::ToggleRecord(id) => {
            if state.recordings.remove(&id).is_some() {
                return vec![Effect::StopRecording(id)];
            }
            let live = state
                .tiles
                .get(&id)
                .is_some_and(|v| matches!(v.state, StateKind::Live | StateKind::Refreshing));
            if live && state.camera(&id).is_some() {
                let name = state.display_name(&id);
                vec![Effect::StartRecording(id, name, state.record_dir())]
            } else {
                Vec::new()
            }
        }
        Msg::Recording(id, event) => {
            let fx = match &event {
                RecordEvent::Started(_) => super::scan::on_recording(state, &id),
                RecordEvent::Saved(_) | RecordEvent::Failed(_) => Vec::new(),
            };
            let banner = match event {
                RecordEvent::Started(at) => {
                    if state.camera(&id).is_some() {
                        state.recordings.insert(id, at);
                    }
                    None
                }
                RecordEvent::Saved(path) => {
                    state.recordings.remove(&id);
                    path.map(|p| {
                        let text = crate::i18n::recording_saved(&p);
                        state.saved_paths.remember(text.clone(), p);
                        (BannerKind::Success, text)
                    })
                }
                RecordEvent::Failed(e) => {
                    state.recordings.remove(&id);
                    Some((BannerKind::Error, crate::i18n::recording_failed(e)))
                }
            };
            if let Some((kind, text)) = banner {
                let b = Banner { kind, text };
                if !state.banners.contains(&b) {
                    state.banners.push(b);
                }
            }
            fx
        }
        other => unrouted(other),
    }
}
