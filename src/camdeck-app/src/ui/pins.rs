//! UI: the More-menu actions pinned to a tile's hover bar ([`crate::actions::pins`]).
//!
//! The pin set is global: a pinned action shows on every tile whose More menu offers it, between
//! the push-to-talk button and More, in pin order. A small tile shows as many as fit; the rest
//! stay in More. A pinned button runs the same action as its shortcut
//! ([`dispatch::on_camera`]); right-click opens a menu with "Unpin from the bar". The speaker
//! (pinned by default) also sets the volume: scroll over it, or use the slider in its
//! right-click menu.

use eframe::egui;

use camdeck_core::ids::DeviceId;

use super::audio::{self, MoreMenu, SpeakerButton, TileAudio};
use super::icons::{self, Icon};
use super::menu;
use super::theme::{self, radius};
use crate::actions::{ActionId, dispatch, pins};
use crate::i18n;
use crate::state::{AppState, Msg};

/// How much one scroll notch over the speaker changes the volume.
pub const VOLUME_STEP: f32 = 0.05;

/// Whether the tile's More menu offers `a`, so a pin of it can show on this tile's bar.
pub fn offered(a: ActionId, menu: &MoreMenu) -> bool {
    if let Some(c) = a.quick_control() {
        return menu.quick.contains(&c);
    }
    match a {
        ActionId::Mute => menu.audio != TileAudio::None,
        ActionId::PresetSchedule => menu.preset_schedule,
        ActionId::DeviceSheet => menu.device,
        _ => false,
    }
}

/// Whether the tile's More menu offers any action to pin (and so shows the pin section).
pub fn any_offered(menu: &MoreMenu) -> bool {
    pins::PINNABLE.iter().any(|a| offered(*a, menu))
}

/// The pinned actions this tile shows, in pin order.
pub fn on_bar(state: &AppState, menu: &MoreMenu) -> Vec<ActionId> {
    pins::pinned(&state.settings.shortcuts)
        .into_iter()
        .filter(|a| offered(*a, menu))
        .collect()
}

/// How many buttons of side `button` with `gap` between them fit side by side on a bar with
/// `pad` inside its pill, on a tile `tile_w` points wide. The bar is inset on both sides of the
/// tile.
pub fn slots(tile_w: f32, button: f32, gap: f32, pad: f32) -> usize {
    let room = tile_w - 2.0 * super::tile::ACTIONS_INSET - 2.0 * pad + gap;
    (room / (button + gap)).floor().max(0.0) as usize
}

/// How many of `pins` pinned buttons fit on a bar that also holds `fixed` buttons, on a tile
/// `tile_w` points wide. Pins that do not fit stay in More; the bar drops its own buttons into
/// an overflow menu before it gets this tight (`tile_bar`).
pub fn fit(fixed: usize, pins: usize, tile_w: f32, button: f32, gap: f32, pad: f32) -> usize {
    pins.min(slots(tile_w, button, gap, pad).saturating_sub(fixed))
}

/// The label of `a` in the More menu's pin section and in the pinned button's tooltip.
pub fn label(a: ActionId) -> &'static str {
    if let Some(c) = a.quick_control() {
        return i18n::quick_control(c).0;
    }
    match a {
        ActionId::Mute => i18n::t(i18n::Key::PinSound),
        ActionId::PresetSchedule => i18n::t(i18n::Key::PresetScheduleTitle),
        ActionId::DeviceSheet => i18n::t(i18n::Key::DeviceSheet),
        _ => i18n::t(a.label()),
    }
}

/// The icon of `a` in the pin section.
fn menu_icon(a: ActionId) -> Icon {
    if let Some(c) = a.quick_control() {
        return super::quick::icon(c);
    }
    match a {
        ActionId::Mute => Icon::Speaker,
        ActionId::PresetSchedule => Icon::Calendar,
        _ => Icon::Camera,
    }
}

/// The icon, tooltip (the accessible name) and selected look of `a`'s pinned button.
fn look(state: &AppState, id: &DeviceId, a: ActionId, menu: &MoreMenu) -> (Icon, String, bool) {
    if let Some(c) = a.quick_control() {
        let tip = i18n::quick_control(c).1.to_string();
        return (
            super::quick::icon(c),
            tip,
            state.quick.get(id, c) == Some(true),
        );
    }
    match a {
        ActionId::Mute => {
            let (icon, tip, on) = match audio::speaker_button(state, id, menu.audio) {
                SpeakerButton::Mute => (Icon::Speaker, i18n::audio_mute(), true),
                SpeakerButton::Failed => (Icon::Warning, i18n::audio_failed(), true),
                _ => (Icon::SpeakerMuted, i18n::audio_unmute(), false),
            };
            (icon, tip.to_string(), on)
        }
        _ => (menu_icon(a), label(a).to_string(), false),
    }
}

/// Draws the pinned button of `a`. Returns its messages and whether its right-click menu is
/// open (the bar stays while it is).
pub fn button(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    a: ActionId,
    menu: &MoreMenu,
    side: f32,
) -> (Vec<Msg>, bool) {
    let mut out = Vec::new();
    let (icon, tip, on) = look(state, id, a, menu);
    let resp = icons::button_on_dark(ui, icon, &tip, true, on, side);
    if a.quick_control().is_some() {
        // The fill shows on or off; a screen reader hears it as a toggle button's state.
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &tip));
    }
    if resp.clicked() {
        out.extend(dispatch::on_camera(a, state, id, menu));
    }
    if a == ActionId::Mute {
        super::tile::set_volume_rect(ui.ctx(), id, Some(resp.rect));
    }
    if a == ActionId::Mute && resp.hovered() {
        // Up is louder. The grid skips its scroll zoom over this button (`tile::over_volume`).
        let points = ui.input(|i| i.smooth_scroll_delta.y);
        if points.abs() > 0.1 {
            // One wheel notch is one line of egui's scroll.
            let notch = ui
                .ctx()
                .options(|o| o.input_options.line_scroll_speed)
                .max(1.0);
            let step = VOLUME_STEP * points / notch;
            let v = (state.audio.volume(id) + step).clamp(0.0, 1.0);
            out.push(Msg::SetVolume(id.clone(), v));
            // The level shows while scrolling, so a muted speaker still answers the wheel.
            resp.show_tooltip_text(i18n::audio_volume_at((v * 100.0).round() as u32));
        }
    }
    let popup = egui::Popup::context_menu(&resp)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let popup_id = egui::Popup::default_response_id(&resp);
    menu::list(popup, ui.ctx(), ("camdeck.tile.pin", id, a.id()), |ui| {
        if a == ActionId::Mute {
            out.extend(menu::inset(ui, |ui| volume(ui, state, id, menu.audio)));
            menu::separator(ui);
        }
        if menu::action(ui, Icon::Pin, i18n::t(i18n::Key::UnpinFromBar)).clicked() {
            out.push(Msg::SetShortcuts(pins::toggled(
                &state.settings.shortcuts,
                a,
            )));
            ui.close();
        }
    });
    (out, egui::Popup::is_id_open(ui.ctx(), popup_id))
}

/// The volume heading ("Volume 60%"), the slider and the mute switch, for the More menu and the
/// speaker's right-click menu.
pub fn volume(ui: &mut egui::Ui, state: &AppState, id: &DeviceId, audio: TileAudio) -> Vec<Msg> {
    let mut out = Vec::new();
    let mut pct = (state.audio.volume(id) * 100.0).round();
    ui.horizontal(|ui| {
        menu::heading(ui, &i18n::audio_volume_at(pct as u32));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (icon, tip, on) = match audio::speaker_button(state, id, audio) {
                SpeakerButton::Mute => (Icon::Speaker, i18n::audio_mute(), true),
                SpeakerButton::Failed => (Icon::Warning, i18n::audio_failed(), true),
                _ => (Icon::SpeakerMuted, i18n::audio_unmute(), false),
            };
            if icons::button(ui, icon, tip, true, on).clicked() {
                out.push(Msg::ToggleAudio(id.clone()));
            }
        });
    });
    // The slider fills the row; the "%" value sits in its own box on the right.
    ui.spacing_mut().slider_width = (ui.available_width() - 56.0).max(48.0);
    let slider = ui
        .add(egui::Slider::new(&mut pct, 0.0..=100.0).suffix("%"))
        .on_hover_text(i18n::audio_volume());
    theme::paint_focus_ring(ui, &slider, radius::MD);
    if slider.changed() {
        out.push(Msg::SetVolume(id.clone(), pct / 100.0));
    }
    out
}

/// The More menu's "Pin to the hover bar" section: one row per action this tile offers, in menu
/// order. A click pins the action to the end of the bar, or unpins it.
pub fn menu_section(ui: &mut egui::Ui, state: &AppState, menu: &MoreMenu) -> Vec<Msg> {
    let mut out = Vec::new();
    let cfg = &state.settings.shortcuts;
    menu::inset(ui, |ui| {
        menu::heading(ui, i18n::t(i18n::Key::PinSection));
    });
    for a in pins::PINNABLE.into_iter().filter(|a| offered(*a, menu)) {
        let name = label(a);
        let pinned = pins::is_pinned(cfg, a);
        let a11y = i18n::pin_toggle(name);
        if menu::pin_row(ui, menu_icon(a), name, pinned, &a11y).clicked() {
            out.push(Msg::SetShortcuts(pins::toggled(cfg, a)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_core::caps::QuickControl;

    #[test]
    fn a_pin_shows_only_where_the_menu_offers_it() {
        let mut m = MoreMenu::audio(TileAudio::None);
        assert!(!offered(ActionId::Mute, &m));
        assert!(!offered(ActionId::QuickSiren, &m));
        m.audio = TileAudio::Ready;
        m.quick = vec![QuickControl::Siren];
        m.device = true;
        assert!(offered(ActionId::Mute, &m));
        assert!(offered(ActionId::QuickSiren, &m));
        assert!(!offered(ActionId::QuickPrivacy, &m));
        assert!(offered(ActionId::DeviceSheet, &m));
        assert!(!offered(ActionId::PresetSchedule, &m));
        assert!(!offered(ActionId::Fullscreen, &m));
    }

    #[test]
    fn pins_that_do_not_fit_stay_in_more() {
        let w = |n: usize| {
            n as f32 * 26.0
                + (n - 1) as f32 * 2.0
                + 2.0 * 3.0
                + 2.0 * super::super::tile::ACTIONS_INSET
        };
        // Room for exactly 9 buttons: 6 fixed and 3 pins.
        assert_eq!(fit(6, 5, w(9), 26.0, 2.0, 3.0), 3);
        assert_eq!(fit(6, 2, w(9), 26.0, 2.0, 3.0), 2);
        assert_eq!(fit(6, 5, w(9) - 1.0, 26.0, 2.0, 3.0), 2);
        // A tile too small for even the fixed buttons shows no pins.
        assert_eq!(fit(6, 5, 60.0, 26.0, 2.0, 3.0), 0);
    }

    use eframe::egui::accesskit::{Role, Toggled};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    /// What one harness frame draws and what it returned so far.
    struct Hs {
        state: AppState,
        menu: MoreMenu,
        msgs: Vec<Msg>,
    }

    fn cam() -> DeviceId {
        DeviceId::lan("cam-1")
    }

    fn hs(menu: MoreMenu) -> Hs {
        Hs {
            state: super::super::shell::tests::state_with(&[(&cam(), "Front door")], true),
            menu,
            msgs: Vec::new(),
        }
    }

    fn harness(hs: Hs, draw: fn(&mut egui::Ui, &mut Hs)) -> Harness<'static, Hs> {
        let mut h = Harness::builder()
            .with_size(egui::vec2(menu::WIDTH + 40.0, 360.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui_state(draw, hs);
        h.run();
        h
    }

    fn speaker(ui: &mut egui::Ui, hs: &mut Hs) {
        let (msgs, _) = button(ui, &hs.state, &cam(), ActionId::Mute, &hs.menu, 26.0);
        hs.msgs.extend(msgs);
    }

    #[test]
    fn the_pinned_speaker_mutes_on_click_and_sets_the_volume_on_scroll() {
        let mut h = harness(hs(MoreMenu::audio(TileAudio::Ready)), speaker);
        // Not playing yet: the button offers to unmute.
        let rect = {
            let b = h.get_by_role_and_label(Role::Button, i18n::audio_unmute());
            b.click();
            b.rect()
        };
        h.run();
        assert!(
            matches!(h.state().msgs.as_slice(), [Msg::ToggleAudio(d)] if *d == cam()),
            "{:?}",
            h.state().msgs
        );
        h.state_mut().msgs.clear();

        // One wheel notch up over the speaker: 5 % louder, spread over the smoothing frames.
        let before = h.state().state.audio.volume(&cam());
        h.hover_at(rect.center());
        h.run();
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 1.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        });
        let mut shown_level = false;
        for _ in 0..30 {
            h.step();
            // The level shows while the wheel turns, even though the speaker is muted.
            shown_level |= (0..=100).any(|p| h.query_by_label(&i18n::audio_volume_at(p)).is_some());
            let hs = h.state_mut();
            for m in std::mem::take(&mut hs.msgs) {
                let Msg::SetVolume(d, v) = m else {
                    panic!("only the volume changes: {m:?}");
                };
                assert_eq!(d, cam());
                let _ = crate::state::update(&mut hs.state, Msg::SetVolume(d, v));
            }
        }
        assert!(shown_level, "scrolling shows the volume level");
        let after = h.state().state.audio.volume(&cam());
        assert!(
            (after - (before + VOLUME_STEP).min(1.0)).abs() < 0.01,
            "{before} -> {after}"
        );
    }

    #[test]
    fn right_click_on_a_pin_shows_the_volume_and_unpins() {
        let mut h = harness(hs(MoreMenu::audio(TileAudio::Ready)), speaker);
        h.get_by_role_and_label(Role::Button, i18n::audio_unmute())
            .click_secondary();
        h.run();
        // The speaker's menu has the volume slider, its mute switch and "Unpin from the bar".
        h.get_by_role(Role::Slider);
        h.get_by_role_and_label(Role::MenuItem, i18n::t(i18n::Key::UnpinFromBar))
            .click();
        h.run();
        let pins: Vec<ActionId> = h
            .state()
            .msgs
            .iter()
            .filter_map(|m| match m {
                Msg::SetShortcuts(c) => Some(pins::pinned(c)),
                _ => None,
            })
            .next_back()
            .expect("the unpin saves the shortcuts");
        assert!(pins.is_empty(), "{pins:?}");
    }

    fn device_sheet(ui: &mut egui::Ui, hs: &mut Hs) {
        let (msgs, _) = button(ui, &hs.state, &cam(), ActionId::DeviceSheet, &hs.menu, 26.0);
        hs.msgs.extend(msgs);
    }

    fn siren(ui: &mut egui::Ui, hs: &mut Hs) {
        let (msgs, _) = button(ui, &hs.state, &cam(), ActionId::QuickSiren, &hs.menu, 26.0);
        hs.msgs.extend(msgs);
    }

    #[test]
    fn only_the_pinned_speaker_records_where_the_wheel_sets_the_volume() {
        let h = harness(hs(MoreMenu::audio(TileAudio::Ready)), speaker);
        let at = h
            .get_by_role_and_label(Role::Button, i18n::audio_unmute())
            .rect()
            .center();
        assert!(super::super::tile::over_volume(&h.ctx, &cam(), Some(at)));

        let mut m = MoreMenu::audio(TileAudio::Ready);
        m.device = true;
        let h = harness(hs(m), device_sheet);
        let at = h
            .get_by_role_and_label(Role::Button, label(ActionId::DeviceSheet))
            .rect()
            .center();
        assert!(
            !super::super::tile::over_volume(&h.ctx, &cam(), Some(at)),
            "a scroll over any other pin still zooms"
        );
    }

    #[test]
    fn a_pinned_quick_control_tells_a_screen_reader_whether_it_is_on() {
        let mut m = MoreMenu::audio(TileAudio::Ready);
        m.quick = vec![QuickControl::Siren];
        let name = i18n::quick_control(QuickControl::Siren).1;
        for (read, want) in [(false, Toggled::False), (true, Toggled::True)] {
            let mut s = hs(m.clone());
            let _ = crate::state::update(
                &mut s.state,
                Msg::Quick(crate::quick::QuickMsg::Read(
                    cam(),
                    QuickControl::Siren,
                    Some(read),
                )),
            );
            let h = harness(s, siren);
            assert_eq!(
                h.get_by_role_and_label(Role::Button, name)
                    .accesskit_node()
                    .toggled(),
                Some(want),
                "read {read}"
            );
        }
    }

    #[test]
    fn a_pin_runs_its_action_on_enter_and_space_after_tab() {
        let mut m = MoreMenu::audio(TileAudio::Ready);
        m.device = true;
        let mut h = harness(hs(m), device_sheet);
        h.key_press(egui::Key::Tab);
        h.run();
        assert!(
            h.get_by_role_and_label(Role::Button, label(ActionId::DeviceSheet))
                .is_focused(),
            "Tab reaches the pin"
        );
        for key in [egui::Key::Enter, egui::Key::Space] {
            h.state_mut().msgs.clear();
            h.key_press(key);
            h.run();
            let want = dispatch::on_camera(
                ActionId::DeviceSheet,
                &h.state().state,
                &cam(),
                &h.state().menu,
            );
            assert!(!want.is_empty());
            assert_eq!(
                format!("{:?}", h.state().msgs),
                format!("{want:?}"),
                "{key:?} runs the pin"
            );
        }
    }

    fn section(ui: &mut egui::Ui, hs: &mut Hs) {
        ui.set_width(menu::WIDTH);
        let msgs = menu_section(ui, &hs.state, &hs.menu);
        hs.msgs.extend(msgs);
    }

    #[test]
    fn the_pin_section_rows_are_named_check_boxes_in_both_themes() {
        let mut m = MoreMenu::audio(TileAudio::Ready);
        m.device = true;
        m.preset_schedule = true;
        for mode in [theme::ThemeMode::Light, theme::ThemeMode::Dark] {
            theme::set_mode(mode);
            let mut h = harness(hs(m.clone()), section);
            let sound = i18n::pin_toggle(label(ActionId::Mute));
            let device = i18n::pin_toggle(label(ActionId::DeviceSheet));
            let rows: Vec<String> = h
                .query_all_by_role(Role::MenuItemCheckBox)
                .filter_map(|n| n.accesskit_node().label())
                .collect();
            assert_eq!(
                rows,
                [
                    sound.clone(),
                    i18n::pin_toggle(label(ActionId::PresetSchedule)),
                    device.clone()
                ],
                "{mode:?}: menu order, only what this camera offers"
            );
            assert_eq!(
                h.get_by_role_and_label(Role::MenuItemCheckBox, &sound)
                    .accesskit_node()
                    .toggled(),
                Some(Toggled::True),
                "the speaker is pinned by default"
            );
            assert_eq!(
                h.get_by_role_and_label(Role::MenuItemCheckBox, &device)
                    .accesskit_node()
                    .toggled(),
                Some(Toggled::False)
            );
            h.get_by_role_and_label(Role::MenuItemCheckBox, &device)
                .click();
            h.run();
            let saved = match h.state().msgs.as_slice() {
                [Msg::SetShortcuts(c)] => pins::pinned(c),
                other => panic!("{other:?}"),
            };
            assert_eq!(saved, [ActionId::Mute, ActionId::DeviceSheet]);
        }
        theme::set_mode(theme::ThemeMode::Dark);
    }
}
