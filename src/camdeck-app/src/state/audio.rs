//! Live audio and two-way talk.

use std::collections::HashMap;

use camdeck_core::ids::DeviceId;

use super::effect::Effect;
use super::msg::Msg;
use super::shell::{Banner, BannerKind};
use super::{AppState, unrouted};

/// Tile audio (ADR-0015): at most one tile plays, every tile starts muted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioState {
    /// The one unmuted tile: the user's choice, kept while a talk overrides it (ADR-0054).
    pub on: Option<DeviceId>,
    /// Volume per tile in `0.0..=1.0`, for this session only.
    pub(super) volumes: HashMap<DeviceId, f32>,
    /// The talking tile the user muted during the current talk; cleared when a talk starts.
    pub(super) talk_muted: Option<DeviceId>,
}

impl AudioState {
    pub fn plays(&self, id: &DeviceId) -> bool {
        self.on.as_ref() == Some(id)
    }

    pub fn volume(&self, id: &DeviceId) -> f32 {
        self.volumes.get(id).copied().unwrap_or(1.0)
    }
}

impl AppState {
    /// The talk that overrides the user's audio choice now, and whether it is full duplex
    /// (ADR-0054). A full-duplex talk takes over only once it is talking, so a talk that
    /// fails while connecting does not blip the audio; a half-duplex talk mutes its tile
    /// from the start, as in ADR-0017.
    fn talk_override(&self) -> Option<(&DeviceId, bool)> {
        let t = self.talk.active()?;
        if self.settings.mute_live_while_talking {
            Some((t, false))
        } else if self.talk.phase(t) == Some(crate::talk::TalkPhase::Talking) {
            Some((t, true))
        } else {
            None
        }
    }

    /// Whether `id`'s live audio plays now. Derived every frame from the user's choice and
    /// the talk, so the end of a talk brings the choice back as it was (ADR-0054):
    /// - full duplex (default): the talking tile plays, unless muted for this talk, and is
    ///   the only output;
    /// - half duplex (`mute_live_while_talking`): the talking tile is muted (ADR-0017).
    pub fn live_audio_plays(&self, id: &DeviceId) -> bool {
        match self.talk_override() {
            Some((t, true)) => t == id && self.audio.talk_muted.as_ref() != Some(id),
            Some((t, false)) if t == id => false,
            _ => self.audio.plays(id),
        }
    }
}

/// Turns live audio and talk on and off.
pub(super) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::ToggleAudio(id) => {
            // Every speaker click (tile button, fullscreen, shortcut) lands here, so this is
            // where a talk's override is honoured (ADR-0054). A click changes only what the
            // button shows now; the saved choice never flips out of sight.
            if state.camera(&id).is_none() {
                return Vec::new();
            }
            match state.talk_override() {
                // Full duplex: the talker's button mutes this talk only.
                Some((t, true)) if *t == id => {
                    state.audio.talk_muted = match state.audio.talk_muted {
                        Some(_) => None,
                        None => Some(id),
                    };
                }
                // Full duplex: every other tile is silenced by the talk; ignore the click.
                // Half duplex: the talker is muted by the talk; ignore the click.
                Some((_, true)) => {}
                Some((t, false)) if *t == id => {}
                _ => {
                    state.audio.on = if state.audio.plays(&id) {
                        None
                    } else {
                        Some(id)
                    };
                }
            }
            Vec::new()
        }
        Msg::SetVolume(id, v) => {
            if state.camera(&id).is_some() && v.is_finite() {
                state.audio.volumes.insert(id, v.clamp(0.0, 1.0));
            }
            Vec::new()
        }
        Msg::StopAudio(id) => {
            if state.audio.plays(&id) {
                state.audio.on = None;
            }
            Vec::new()
        }
        Msg::TalkHold(held) => {
            let held = held.filter(|id| state.camera(id).is_some() && state.playback.is_none());
            state
                .talk
                .hold(held)
                .into_iter()
                .map(|cmd| match cmd {
                    crate::talk::TalkCmd::Start(id, seq) => {
                        state.audio.talk_muted = None;
                        Effect::StartTalk(id, seq)
                    }
                    crate::talk::TalkCmd::Stop(id) => Effect::StopTalk(id),
                })
                .collect()
        }
        Msg::TalkUpdate(id, seq, up) => {
            if let Some(why) = state.talk.update(&id, seq, up) {
                let b = Banner {
                    kind: BannerKind::Error,
                    text: crate::i18n::talk_failed(why).to_owned(),
                };
                if !state.banners.contains(&b) {
                    state.banners.push(b);
                }
            }
            Vec::new()
        }
        other => unrouted(other),
    }
}
