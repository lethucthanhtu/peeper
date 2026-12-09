//! The "Alerts" button at the foot of the camera list: switches the defence mode (off, home,
//! away, sleep) of the first camera that offers it.
//!
//! The visible label says only whether alerts are on or off; the tooltip and the accessible
//! description name the camera and the mode, because the button acts on one camera, not all.

use camdeck_core::caps::{CameraSettingKey, CameraSettingValue, DefenceMode};
use camdeck_core::ids::DeviceId;
use eframe::egui;

use super::TileSource;
use super::icons::Icon;
use super::shell;
use crate::cam_settings::CamSettingsMsg;
use crate::i18n;
use crate::state::{AppState, Msg};

/// The camera the button acts on and the mode it is in now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// The camera whose defence mode the button switches.
    pub camera: DeviceId,
    /// Its mode now.
    pub mode: DefenceMode,
}

/// The first camera that offers a defence mode, or `None` when no camera does (then the list
/// shows no button).
pub fn target(state: &AppState, tiles: &dyn TileSource) -> Option<Target> {
    let camera = state
        .cameras
        .iter()
        .find(|c| {
            tiles
                .capabilities(&c.id)
                .is_some_and(|caps| caps.controls.defence_mode)
        })?
        .id
        .clone();
    let mode = state
        .cam_settings
        .defence_mode(&camera)
        .unwrap_or(DefenceMode::Off);
    Some(Target { camera, mode })
}

/// off -> home -> away -> sleep -> off.
pub fn next_defence_mode(mode: DefenceMode) -> DefenceMode {
    let modes = DefenceMode::ALL;
    let at = modes.iter().position(|&m| m == mode).unwrap_or(0);
    modes[(at + 1) % modes.len()]
}

/// The message a click sends: the next mode for the target camera.
fn click_msg(t: &Target) -> Msg {
    Msg::CamSettings(CamSettingsMsg::Set(
        t.camera.clone(),
        CameraSettingKey::DefenceMode,
        CameraSettingValue::DefenceMode(next_defence_mode(t.mode)),
    ))
}

/// The tooltip: which camera, which mode, and what a click switches to.
fn tooltip(state: &AppState, t: &Target) -> String {
    i18n::shell_alerts_tip(
        &state.display_name(&t.camera),
        i18n::defence_mode_label(t.mode),
        i18n::defence_mode_label(next_defence_mode(t.mode)),
    )
}

/// Draws the button for `t`. Returns the message to send when it was clicked.
pub fn show(ui: &mut egui::Ui, state: &AppState, t: &Target) -> Option<Msg> {
    let label = i18n::shell_alerts_label(t.mode != DefenceMode::Off);
    let resp = shell::side_action(ui, Icon::Shield, label);
    let tip = tooltip(state, t);
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_description(tip.as_str());
    });
    resp.clone().on_hover_text(tip);
    resp.clicked().then(|| click_msg(t))
}

#[cfg(test)]
mod tests {
    use camdeck_core::caps::{Capabilities, ControlCaps};
    use camdeck_core::frame::{DecodedFrame, TileSize};
    use camdeck_media::path::TileView;

    use super::*;
    use crate::ui::shell::tests::state_with;
    use crate::ui::theme;

    /// A tile source where only `with_defence` offers the defence mode.
    struct Defence {
        with_defence: DeviceId,
    }

    impl TileSource for Defence {
        fn view(&self, _id: &DeviceId) -> Option<TileView> {
            None
        }
        fn take_frame(&self, _id: &DeviceId) -> Option<DecodedFrame> {
            None
        }
        fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
        fn set_target(&self, _id: &DeviceId, _size: TileSize) {}
        fn capabilities(&self, id: &DeviceId) -> Option<Capabilities> {
            Some(Capabilities {
                controls: ControlCaps {
                    defence_mode: *id == self.with_defence,
                    ..ControlCaps::default()
                },
                ..Capabilities::default()
            })
        }
    }

    fn cams() -> (DeviceId, DeviceId) {
        (DeviceId::lan("cam-1"), DeviceId::lan("cam-2"))
    }

    #[test]
    fn the_defence_button_cycles_off_home_away_sleep() {
        let mut mode = DefenceMode::Off;
        let mut seen = Vec::new();
        for _ in 0..4 {
            mode = next_defence_mode(mode);
            seen.push(mode);
        }
        assert_eq!(
            seen,
            [
                DefenceMode::Home,
                DefenceMode::Away,
                DefenceMode::Sleep,
                DefenceMode::Off
            ]
        );
    }

    #[test]
    fn the_target_is_the_first_camera_that_offers_a_defence_mode() {
        let (a, b) = cams();
        let st = state_with(&[(&a, "Front"), (&b, "Back")], false);
        let t = target(
            &st,
            &Defence {
                with_defence: b.clone(),
            },
        )
        .expect("a target");
        assert_eq!(t.camera, b);
        assert_eq!(t.mode, DefenceMode::Off);
        let none = Defence {
            with_defence: DeviceId::lan("elsewhere"),
        };
        assert_eq!(target(&st, &none), None);
    }

    #[test]
    fn a_click_sends_the_next_mode_for_the_target_camera() {
        let (a, _) = cams();
        let t = Target {
            camera: a.clone(),
            mode: DefenceMode::Home,
        };
        match click_msg(&t) {
            Msg::CamSettings(CamSettingsMsg::Set(
                id,
                CameraSettingKey::DefenceMode,
                CameraSettingValue::DefenceMode(DefenceMode::Away),
            )) => assert_eq!(id, a),
            other => panic!("unexpected message {:?}", std::mem::discriminant(&other)),
        }
    }

    #[test]
    fn the_tooltip_names_the_camera_the_mode_and_the_next_mode() {
        let (a, _) = cams();
        let st = state_with(&[(&a, "Front door")], false);
        let t = Target {
            camera: a,
            mode: DefenceMode::Home,
        };
        let tip = tooltip(&st, &t);
        assert!(tip.contains("Front door"), "{tip}");
        assert!(
            tip.contains(i18n::defence_mode_label(DefenceMode::Home)),
            "{tip}"
        );
        assert!(
            tip.contains(i18n::defence_mode_label(DefenceMode::Away)),
            "{tip}"
        );
    }

    // -----------------------------------------------------------------------------------------
    // egui and AccessKit
    // -----------------------------------------------------------------------------------------

    /// Runs `show` for `mode` and returns the AccessKit button named `label`, its description
    /// and the message a click on its centre sent.
    fn run(mode: DefenceMode, label: &str) -> (Option<String>, Vec<Msg>) {
        let (a, _) = cams();
        let st = state_with(&[(&a, "Front door")], false);
        let t = Target { camera: a, mode };
        let ctx = egui::Context::default();
        crate::i18n::install_fonts(&ctx);
        theme::install(&ctx);
        theme::set_mode(theme::ThemeMode::Dark);
        ctx.enable_accesskit();
        let mut msgs = Vec::new();
        let mut time = 0.0;
        let mut frame = |events: Vec<egui::Event>, msgs: &mut Vec<Msg>| {
            time += 0.1;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(260.0, 120.0),
                )),
                time: Some(time),
                events,
                ..egui::RawInput::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                msgs.extend(show(ui, &st, &t));
            });
            out.textures_delta.clear();
            out.platform_output.accesskit_update.and_then(|u| {
                u.nodes
                    .into_iter()
                    .map(|(_, n)| n)
                    .find(|n| n.label() == Some(label))
            })
        };
        frame(vec![], &mut msgs);
        let node = frame(vec![], &mut msgs).expect("the Alerts button");
        let description = node.description().map(str::to_owned);
        let b = node.bounds().expect("bounds");
        let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(at)], &mut msgs);
        frame(vec![press(true)], &mut msgs);
        frame(vec![press(false)], &mut msgs);
        (description, msgs)
    }

    #[test]
    fn the_label_says_alerts_on_or_off_and_the_description_names_the_scope() {
        let (desc, msgs) = run(DefenceMode::Off, i18n::shell_alerts_label(false));
        let desc = desc.expect("a description");
        assert!(desc.contains("Front door"), "{desc}");
        assert_eq!(msgs.len(), 1, "one click, one message");
        // With a mode other than Off the same button says "On" (run finds it by that label).
        let (desc, _) = run(DefenceMode::Away, i18n::shell_alerts_label(true));
        let desc = desc.expect("a description");
        assert!(desc.contains("Front door"), "{desc}");
    }

    #[test]
    fn a_click_on_the_button_switches_to_the_next_mode() {
        let (_, msgs) = run(DefenceMode::Off, i18n::shell_alerts_label(false));
        assert!(matches!(
            msgs.as_slice(),
            [Msg::CamSettings(CamSettingsMsg::Set(
                _,
                CameraSettingKey::DefenceMode,
                CameraSettingValue::DefenceMode(DefenceMode::Home)
            ))]
        ));
    }
}
