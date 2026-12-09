//! Push-to-talk controls (ADR-0017): the mic button of a tile and the talk key hold (Space unless
//! the user rebound it in Settings > Shortcuts).
//!
//! The UI collects each frame which tile the user holds talk on and reports changes as
//! [`Msg::TalkHold`]; [`crate::talk::TalkState`] decides what starts and stops. The mic button
//! also toggles: a tap keeps talking until the next click ([`latch`]).

use camdeck_core::caps::Capabilities;
use camdeck_core::ids::DeviceId;
use eframe::egui;

mod latch;

use latch::{Frame, Latch, Mode};

use super::grid::OverlayCtx;
use super::icons::{self, Icon};
use super::tile;
use crate::actions::{ActionId, Keymap};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};

/// The tile's camera offers a backchannel CamDeck can send to.
pub fn can_talk(caps: Option<&Capabilities>) -> bool {
    caps.and_then(|c| c.audio).is_some_and(|a| a.talk)
}

/// The mic button on a dark overlay; returns whether it asks for talk this frame: held down, or
/// kept on by a tap until the next click. Its label and AccessKit name tell which.
pub fn button(ui: &mut egui::Ui, state: &AppState, id: &DeviceId, side: f32) -> bool {
    let on = state.talk.is_on(id);
    let tip = tip(latch_of(ui.ctx()).mode(id));
    let resp = icons::button_on_dark(ui, Icon::Mic, tip, true, on, side);
    demand(ui.ctx(), state, id, &resp)
}

/// What a mic control of `id` asks for this frame, from its response: a press is push-to-talk,
/// a tap keeps talking until the next click (also for an assistive technology's click). Pins the
/// tile's actions while the talk is latched, so the stop control stays in sight.
pub fn demand(ctx: &egui::Context, state: &AppState, id: &DeviceId, resp: &egui::Response) -> bool {
    let (now, focused) = ctx.input(|i| (i.time, i.viewport().focused.unwrap_or(true)));
    // The talk that was asked for ended, failed or went to another tile.
    let lost = state
        .talk
        .held
        .as_ref()
        .is_some_and(|h| h != id || !state.talk.is_on(id));
    let mut latch = latch_of(ctx);
    let talk = latch.step(
        id,
        Frame {
            down: resp.is_pointer_button_down_on(),
            clicked: resp.clicked(),
            now,
            focused,
            lost,
        },
    );
    if latch.mode(id) == Mode::Latched {
        tile::set_actions_pinned(ctx, id, true);
        // A frame now and then, so a hidden window or a lost talk is noticed.
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
    ctx.data_mut(|d| d.insert_temp(latch_key(), latch));
    talk
}

/// The mic label for the way the control is used now.
fn tip(mode: Mode) -> &'static str {
    i18n::t(match mode {
        Mode::Idle => Key::TalkToggleIdle,
        Mode::Held => Key::TalkToggleHeld,
        Mode::Latched => Key::TalkToggleOn,
    })
}

fn latch_key() -> egui::Id {
    egui::Id::unique("camdeck.talk.latch")
}

fn latch_of(ctx: &egui::Context) -> Latch {
    ctx.data(|d| d.get_temp::<Latch>(latch_key()))
        .unwrap_or_default()
}

/// A talk key from the keymap is held on the tile the keyboard drives, outside text fields. The
/// key takes over from a latched talk: releasing it stops, like it always did.
pub fn key_held(ctx: &egui::Context, tile: &OverlayCtx, keymap: &Keymap) -> bool {
    let held = tile.keyboard
        && !ctx.egui_wants_keyboard_input()
        && ctx.input(|i| keymap.is_held(ActionId::Talk, i.modifiers, |k| i.key_down(k)));
    if held {
        let mut latch = latch_of(ctx);
        latch.clear();
        ctx.data_mut(|d| d.insert_temp(latch_key(), latch));
    }
    held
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

    /// Whether `key_held` reports a hold while `key` is down with `mods`, under `keymap`.
    fn held_with(keymap: &Keymap, key: egui::Key, mods: egui::Modifiers) -> bool {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
        let tile = OverlayCtx {
            rect,
            slot: 0,
            hovered: false,
            selected: true,
            focused: false,
            reveal: 0.0,
            keyboard: true,
            video_rect: None,
            zoom: crate::ui::zoom::TileZoom::default(),
            video_click: None,
        };
        let ctx = egui::Context::default();
        let mut held = false;
        crate::ui::theme::run_headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(rect),
                events: vec![
                    egui::Event::ModifiersChanged(mods),
                    egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: mods,
                    },
                ],
                ..egui::RawInput::default()
            },
            |ui| held = key_held(ui.ctx(), &tile, keymap),
        );
        held
    }

    #[test]
    fn space_stops_talking_once_talk_is_rebound_away_from_it() {
        use crate::actions::Chord;
        use egui::{Key, Modifiers};

        let mut keymap = Keymap::default();
        assert!(held_with(&keymap, Key::Space, Modifiers::NONE));

        assert!(keymap.bind(ActionId::Talk, Chord::key(Key::T)));
        assert!(
            !held_with(&keymap, Key::Space, Modifiers::NONE),
            "Space alone must not talk"
        );
        assert!(held_with(&keymap, Key::T, Modifiers::NONE));

        assert!(keymap.bind(ActionId::Talk, Chord::ctrl(Key::T)));
        assert!(
            !held_with(&keymap, Key::T, Modifiers::NONE),
            "bare T must not talk"
        );
        assert!(held_with(&keymap, Key::T, Modifiers::COMMAND));
    }

    use eframe::egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use crate::talk::{TalkCmd, TalkFailure, TalkUpdate};

    /// The mic button of tile "a" as the grid draws it, with the talk state it drives.
    struct Rig {
        state: AppState,
        asked: Vec<bool>,
        cmds: Vec<TalkCmd>,
    }

    fn rig() -> Harness<'static, Rig> {
        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let state = AppState::new(&dir, &Config::default(), Layout::default());
        let mut h = Harness::builder()
            .with_size(egui::vec2(120.0, 80.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                crate::ui::theme::install(ctx);
            })
            .build_ui_state(
                |ui, rig: &mut Rig| {
                    let a = DeviceId::lan("a");
                    let asks = button(ui, &rig.state, &a, 32.0);
                    rig.asked.push(asks);
                    rig.cmds
                        .extend(rig.state.talk.hold(asks.then(|| a.clone())));
                },
                Rig {
                    state,
                    asked: Vec::new(),
                    cmds: Vec::new(),
                },
            );
        h.step();
        h
    }

    fn is_asking(h: &Harness<'static, Rig>) -> bool {
        h.state().asked.last().copied().unwrap_or(false)
    }

    #[test]
    fn a_screen_reader_click_starts_talk_and_the_next_click_stops_it() {
        let mut h = rig();
        assert!(!is_asking(&h));
        h.get_by_role_and_label(Role::Button, i18n::t(Key::TalkToggleIdle))
            .click();
        h.step();
        assert!(is_asking(&h), "one click starts talking");
        assert_eq!(h.state().cmds.len(), 1);
        h.step();
        h.step();
        assert!(is_asking(&h), "and keeps talking");
        // The label now says what a click does.
        h.get_by_role_and_label(Role::Button, i18n::t(Key::TalkToggleOn))
            .click();
        h.step();
        assert!(!is_asking(&h), "the next click stops it");
        assert_eq!(
            h.state().cmds.last(),
            Some(&TalkCmd::Stop(DeviceId::lan("a")))
        );
        assert!(
            h.query_by_role_and_label(Role::Button, i18n::t(Key::TalkToggleIdle))
                .is_some()
        );
    }

    #[test]
    fn a_talk_that_failed_drops_the_latch_instead_of_retrying() {
        let mut h = rig();
        h.get_by_role_and_label(Role::Button, i18n::t(Key::TalkToggleIdle))
            .click();
        h.step();
        h.step();
        let a = DeviceId::lan("a");
        let seq = match h.state().cmds.first() {
            Some(TalkCmd::Start(_, seq)) => *seq,
            other => panic!("expected a start, got {other:?}"),
        };
        h.state_mut()
            .state
            .talk
            .update(&a, seq, TalkUpdate::Failed(TalkFailure::MicMissing));
        h.step();
        h.step();
        assert!(!is_asking(&h), "the mic is closed again");
        h.get_by_role_and_label(Role::Button, i18n::t(Key::TalkToggleIdle));
    }
}
