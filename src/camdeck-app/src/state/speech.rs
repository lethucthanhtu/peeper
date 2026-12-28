//! What the speech analyzer says about each camera (ADR-0079), for Settings and the tiles.
//!
//! The analyzer's own types exist only in preview builds, so the state keeps [`SpeechStatus`],
//! which every build has. The UI asks [`AppState::speech_status`] and never reads the map alone: a
//! kept entry says nothing about a camera that has stopped streaming since.

use camdeck_core::ids::DeviceId;
use camdeck_media::path::TileView;
use camdeck_media::session::StateKind;

use super::AppState;

/// Whether a camera's sound is analysed for speech now, and if not, why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeechStatus {
    /// Speech alerts are off for the camera, or the build has no preview features.
    Off,
    /// The camera is hidden, paused or offline.
    NotStreaming,
    /// The stream opens, or runs and the analyzer has not reported yet.
    Starting,
    Reconnecting,
    Listening,
    Speech,
    /// Listening, but new speech would not alert yet.
    Cooldown,
    LowQuality,
    Degraded,
    NoAudio,
    UnsupportedCodec,
}

#[cfg(feature = "preview")]
impl From<camdeck_media::audio::AnalyzerStatus> for SpeechStatus {
    fn from(status: camdeck_media::audio::AnalyzerStatus) -> Self {
        use camdeck_media::audio::AnalyzerStatus as A;
        match status {
            A::Off => Self::Off,
            A::NotStreaming => Self::NotStreaming,
            A::Listening => Self::Listening,
            A::Speech => Self::Speech,
            A::Cooldown => Self::Cooldown,
            A::LowQuality => Self::LowQuality,
            A::Degraded => Self::Degraded,
            A::Reconnecting => Self::Reconnecting,
            A::NoAudio => Self::NoAudio,
            A::UnsupportedCodec => Self::UnsupportedCodec,
        }
    }
}

/// Whether the session delivers a stream, so there can be sound to analyse.
fn streams(view: &TileView) -> bool {
    matches!(view.state, StateKind::Live | StateKind::Refreshing)
}

impl AppState {
    /// The speech status to show for `id`, whose session is at `view` now. The session wins over
    /// the analyzer's last report, so a camera that does not stream never looks armed.
    pub fn speech_status(&self, id: &DeviceId, view: Option<&TileView>) -> SpeechStatus {
        if !self.preview || !self.settings.audio.camera(id).speech {
            return SpeechStatus::Off;
        }
        match view {
            Some(v) if streams(v) => self
                .analyzer_status
                .get(id)
                .copied()
                .unwrap_or(SpeechStatus::Starting),
            Some(v) => match v.state {
                StateKind::Opening => SpeechStatus::Starting,
                StateKind::Reconnecting | StateKind::DeviceLost => SpeechStatus::Reconnecting,
                _ => SpeechStatus::NotStreaming,
            },
            None => SpeechStatus::NotStreaming,
        }
    }
}

/// Keeps the analyzer's report. Dropped without preview features, for an unknown camera and for
/// one whose speech alerts are off: a report may arrive after the switch.
#[cfg(any(test, feature = "preview"))]
pub(super) fn store(state: &mut AppState, id: DeviceId, status: SpeechStatus) {
    if state.preview && state.camera(&id).is_some() && state.settings.audio.camera(&id).speech {
        state.analyzer_status.insert(id, status);
    }
}

/// Forgets the report of a stream that ended, so the next stream does not start with it.
pub(super) fn stream_changed(state: &mut AppState, id: &DeviceId, view: &TileView) {
    if !streams(view) {
        state.analyzer_status.remove(id);
    }
}
