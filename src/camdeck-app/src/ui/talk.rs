//! Push-to-talk controls (ADR-0017): the mic button of a tile and the talk key hold (Space unless
//! the user rebound it in Settings > Shortcuts).
//!
//! The UI collects each frame which tile the user holds talk on and reports changes as
//! [`Msg::TalkHold`]; [`crate::talk::TalkState`] decides what starts and stops.

use camdeck_core::caps::Capabilities;
use camdeck_core::ids::DeviceId;
use eframe::egui;

use super::grid::OverlayCtx;
use super::icons::{self, Icon};
use crate::actions::{ActionId, Keymap};
use crate::i18n;
use crate::state::{AppState, Msg};

/// The tile's camera offers a backchannel CamDeck can send to.
pub fn can_talk(caps: Option<&Capabilities>) -> bool {
    caps.and_then(|c| c.audio).is_some_and(|a| a.talk)
}

/// The mic button on a dark overlay; returns whether it is held down this frame.
pub fn button(ui: &mut egui::Ui, state: &AppState, id: &DeviceId, side: f32) -> bool {
    let on = state.talk.is_on(id);
    icons::button_on_dark(ui, Icon::Mic, i18n::talk_hold(), true, on, side)
        .is_pointer_button_down_on()
}

/// A talk key from the keymap is held on the tile the keyboard drives, outside text fields.
pub fn key_held(ctx: &egui::Context, tile: &OverlayCtx, keymap: &Keymap) -> bool {
    tile.keyboard
        && !ctx.egui_wants_keyboard_input()
        && ctx.input(|i| keymap.is_held(ActionId::Talk, i.modifiers, |k| i.key_down(k)))
}

/// The hold to report: none while the window is unfocused or playback is open.
pub fn effective(held: Option<DeviceId>, focused: bool, playback: bool) -> Option<DeviceId> {
    held.filter(|_| focused && !playback)
}

/// The message for a changed hold.
pub fn hold_msg(state: &AppState, held: Option<DeviceId>) -> Option<Msg> {
    (state.talk.held != held).then_some(Msg::TalkHold(held))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use camdeck_config::model::{Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::caps::AudioCaps;

    use super::*;

    #[test]
    fn talk_needs_the_probed_capability() {
        assert!(!can_talk(None));
        let mut caps = Capabilities::default();
        assert!(!can_talk(Some(&caps)));
        caps.audio = Some(AudioCaps {
            listen: true,
            talk: false,
        });
        assert!(!can_talk(Some(&caps)));
        caps.audio = Some(AudioCaps {
            listen: false,
            talk: true,
        });
        assert!(can_talk(Some(&caps)));
    }

    #[test]
    fn focus_loss_and_playback_release_the_hold() {
        let a = DeviceId::lan("a");
        assert_eq!(effective(Some(a.clone()), true, false), Some(a.clone()));
        assert_eq!(effective(Some(a.clone()), false, false), None);
        assert_eq!(effective(Some(a), true, true), None);
    }

    #[test]
    fn only_changes_are_reported() {
        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let mut state = AppState::new(&dir, &Config::default(), Layout::default());
        let a = DeviceId::lan("a");
        assert!(hold_msg(&state, None).is_none());
        assert!(matches!(
            hold_msg(&state, Some(a.clone())),
            Some(Msg::TalkHold(Some(id))) if id == a
        ));
        state.talk.held = Some(a.clone());
        assert!(hold_msg(&state, Some(a)).is_none());
        assert!(matches!(hold_msg(&state, None), Some(Msg::TalkHold(None))));
    }
}
