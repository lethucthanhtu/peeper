//! Settings section "Tay cầm / Gamepad" (ADR-0022): enable, detected pads, deadzone and PTZ
//! speed, invert Y, background input, press-to-bind, a live test view and reset. Every change
//! is a [`Msg::SetGamepadConfig`], which saves the config. Reset asks first, and a remap that
//! swapped two buttons says so under the button list.

use eframe::egui;

use camdeck_config::model::GamepadConfig;

use super::theme::{self, space, text};
use crate::gamepad::controller::Live;
use crate::gamepad::mapping::{Action, Bindings};
use crate::gamepad::{PadAxis, PadButton, PadKind};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};

/// What the section shows and asks for, copied to and from [`super::pad::PadUi`] each frame.
#[derive(Debug, Default)]
pub struct PadPanel {
    pub live: Live,
    pub capturing: Option<Action>,
    /// A press-to-bind to start (`Some(Some(a))`) or cancel (`Some(None)`).
    pub request: Option<Option<Action>>,
    /// "Reset?" is asked and waits for an answer.
    confirm_reset: bool,
    /// Put the keyboard focus on the question's Cancel button (it just opened).
    focus_cancel: bool,
    /// Put the keyboard focus back on the Reset button (the question was cancelled).
    focus_reset: bool,
    /// The saved bindings of the previous frame, to see what a remap changed.
    seen: Option<Bindings>,
    /// The two actions the last remap swapped, until the next remap, capture or reset.
    swap_note: Option<(Action, Action)>,
}

/// The two actions whose buttons differ between `before` and `after`: a remap onto a button that
/// another action held makes the two trade. One changed action (a free button) is no swap, and
/// neither is a wholesale change.
fn swapped(before: &Bindings, after: &Bindings) -> Option<(Action, Action)> {
    let changed: Vec<Action> = Action::ALL
        .into_iter()
        .filter(|a| before.button(*a) != after.button(*a))
        .collect();
    match changed[..] {
        [a, b] => Some((a, b)),
        _ => None,
    }
}

impl PadPanel {
    /// Notes what the saved bindings changed since the last frame; a capture clears the note.
    fn track(&mut self, now: &Bindings) {
        if let Some(before) = &self.seen
            && before != now
        {
            self.swap_note = swapped(before, now);
        }
        if self.capturing.is_some() {
            self.swap_note = None;
        }
        if self.seen.as_ref() != Some(now) {
            self.seen = Some(now.clone());
        }
    }
}

pub fn action_label(a: Action) -> &'static str {
    i18n::t(match a {
        Action::Fullscreen => Key::PadActFullscreen,
        Action::Back => Key::PadActBack,
        Action::Snapshot => Key::PadActSnapshot,
        Action::Audio => Key::PadActAudio,
        Action::More => Key::PadActMore,
        Action::Layout => Key::PadActLayout,
        Action::Prev => Key::PadActPrev,
        Action::Next => Key::PadActNext,
        Action::Up => Key::PadActUp,
        Action::Down => Key::PadActDown,
        Action::Left => Key::PadActLeft,
        Action::Right => Key::PadActRight,
    })
}

fn kind_label(k: PadKind) -> &'static str {
    i18n::t(match k {
        PadKind::Xbox => Key::PadKindXbox,
        PadKind::PlayStation => Key::PadKindPlayStation,
        PadKind::Generic => Key::PadKindGeneric,
    })
}

pub fn show(ui: &mut egui::Ui, state: &AppState, panel: &mut PadPanel) -> Vec<Msg> {
    let p = theme::palette();
    let saved = &state.settings.gamepad;
    let mut cfg = saved.clone();
    panel.track(&Bindings::from_config(&saved.bindings));

    theme::settings_group(ui, |ui| {
        theme::toggle_row(ui, i18n::t(Key::PadEnable), None, &mut cfg.enabled);
        theme::settings_divider(ui);
        ui.add_space(space::SM);
        if panel.live.pads.is_empty() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::SM;
                let (dot, _) = ui.allocate_exact_size(egui::vec2(8.0, 16.0), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.0, p.offline);
                ui.label(
                    egui::RichText::new(i18n::t(Key::PadNone))
                        .font(theme::font(text::BODY_SM))
                        .color(p.text_muted),
                );
            });
        } else {
            for pad in &panel.live.pads {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = space::SM;
                    let (dot, _) =
                        ui.allocate_exact_size(egui::vec2(8.0, 16.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot.center(), 4.0, p.online);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(
                            egui::RichText::new(&pad.name)
                                .font(theme::font(text::BODY))
                                .color(p.text)
                                .strong(),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "{} · {}",
                                i18n::t(Key::SettingsGamepadConnected),
                                kind_label(pad.kind)
                            ))
                            .font(theme::font(text::CAPTION))
                            .color(p.text_muted),
                        );
                    });
                });
            }
        }
        ui.add_space(space::SM);
        theme::settings_divider(ui);

        // 2-column Hearth keycap reference grid (`.map`)
        let bindings = Bindings::from_config(&saved.bindings);
        let map_entries = [
            (
                i18n::t(Key::SettingsGamepadMapLeftStick),
                i18n::t(Key::SettingsGamepadMapPanTilt),
            ),
            (
                i18n::t(Key::SettingsGamepadMapTriggers),
                i18n::t(Key::SettingsGamepadMapZoom),
            ),
            (
                bindings.button(Action::Snapshot).glyph(),
                i18n::t(Key::PadActSnapshot),
            ),
            (
                bindings.button(Action::Fullscreen).glyph(),
                i18n::t(Key::PadActFullscreen),
            ),
            (
                bindings.button(Action::Audio).glyph(),
                i18n::t(Key::PadActAudio),
            ),
            (
                i18n::t(Key::SettingsGamepadMapDpad),
                i18n::t(Key::SettingsGamepadMapSelectCam),
            ),
        ];
        ui.add_space(space::SM);
        let two_cols = ui.available_width() >= 360.0;
        let cols = if two_cols { 2 } else { 1 };
        egui::Grid::new("camdeck.settings.pad.keymap")
            .num_columns(cols)
            .spacing([space::LG, space::SM])
            .show(ui, |ui| {
                for (i, (key, desc)) in map_entries.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = space::SM;
                        theme::kbd_cap(ui, key, 68.0);
                        ui.label(
                            egui::RichText::new(*desc)
                                .font(theme::font(text::BODY_SM))
                                .color(p.text_muted),
                        );
                    });
                    if !two_cols || i % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
        ui.add_space(space::SM);
        theme::settings_divider(ui);
        theme::toggle_row(ui, i18n::t(Key::PadInvertY), None, &mut cfg.invert_y);
        theme::settings_divider(ui);
        theme::toggle_row(ui, i18n::t(Key::PadBackground), None, &mut cfg.background);
    });

    ui.add_space(space::MD);
    theme::settings_group(ui, |ui| {
        let name = i18n::t(Key::PadDeadzone);
        theme::settings_row(ui, name, None, |ui| {
            named_slider(ui, name, &mut cfg.deadzone, 0.05..=0.5);
        });
        theme::settings_divider(ui);
        let name = i18n::t(Key::PadSpeed);
        theme::settings_row(ui, name, None, |ui| {
            named_slider(ui, name, &mut cfg.ptz_speed, 0.1..=1.0);
        });
    });

    ui.add_space(space::SM);
    let bindings = Bindings::from_config(&saved.bindings);
    let muted = |ui: &mut egui::Ui, s: &str| {
        ui.label(
            egui::RichText::new(s)
                .font(theme::font(text::CAPTION))
                .color(p.text_muted),
        )
    };
    muted(ui, i18n::t(Key::PadSticks));
    muted(
        ui,
        &i18n::pad_preset_hint(bindings.button(Action::Audio).glyph()),
    );

    ui.add_space(space::MD);
    theme::settings_group(ui, |ui| {
        ui.add_space(space::XS);
        egui::CollapsingHeader::new(i18n::t(Key::PadButtons))
            .id_salt("camdeck.settings.pad.buttons")
            .default_open(false)
            .show(ui, |ui| {
                muted(ui, i18n::t(Key::PadBindTip));
                ui.add_space(space::XS);
                egui::Grid::new("camdeck.settings.pad.binds")
                    .num_columns(2)
                    .spacing([space::LG, space::XS])
                    .show(ui, |ui| {
                        for a in Action::ALL {
                            ui.label(action_label(a));
                            let waiting = panel.capturing == Some(a);
                            let text = if waiting {
                                i18n::t(Key::PadPressButton)
                            } else {
                                bindings.button(a).glyph()
                            };
                            let r = ui.selectable_label(waiting, text);
                            theme::paint_focus_ring(ui, &r, theme::radius::MD);
                            if r.clicked() {
                                panel.request = Some((!waiting).then_some(a));
                            }
                            ui.end_row();
                        }
                    });
            });
        if let Some((a, b)) = panel.swap_note {
            let note = i18n::pad_swap_note(action_label(a), action_label(b));
            let resp = muted(ui, &note);
            ui.ctx().accesskit_node_builder(resp.id, |node| {
                node.set_role(egui::accesskit::Role::Status);
                node.set_label(note.clone());
                node.set_live(egui::accesskit::Live::Polite);
            });
        }
        ui.add_space(space::XS);
        theme::settings_divider(ui);
        ui.add_space(space::XS);
        egui::CollapsingHeader::new(i18n::t(Key::PadTest))
            .id_salt("camdeck.settings.pad.test")
            .default_open(false)
            .show(ui, |ui| live_view(ui, &panel.live));
        ui.add_space(space::XS);
    });

    ui.add_space(space::MD);
    if reset_asked(ui, panel) {
        cfg = GamepadConfig {
            enabled: cfg.enabled,
            ..GamepadConfig::default()
        };
        // A reset is no swap: take the reset bindings as seen, so the next frame notes nothing.
        panel.seen = Some(Bindings::from_config(&cfg.bindings));
        panel.swap_note = None;
        if panel.capturing.is_some() {
            panel.request = Some(None);
        }
    }
    if cfg != *saved {
        vec![Msg::SetGamepadConfig(cfg)]
    } else {
        Vec::new()
    }
}

/// A slider whose screen-reader name is the row's label (egui leaves a slider unnamed).
fn named_slider(
    ui: &mut egui::Ui,
    name: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
) {
    let r = ui.add(egui::Slider::new(value, range).fixed_decimals(2));
    ui.ctx().accesskit_node_builder(r.id, |node| {
        node.set_label(name.to_owned());
    });
    theme::paint_focus_ring(ui, &r, theme::radius::MD);
}

/// The Reset button, which asks "Reset ...?" first. True in the frame the question is confirmed.
fn reset_asked(ui: &mut egui::Ui, panel: &mut PadPanel) -> bool {
    if !panel.confirm_reset {
        let button = theme::add_button(
            ui,
            theme::ButtonKind::Secondary,
            i18n::t(Key::PadReset),
            true,
        );
        if std::mem::take(&mut panel.focus_reset) {
            button.request_focus();
        }
        if button.clicked() {
            panel.confirm_reset = true;
            panel.focus_cancel = true;
        }
        return false;
    }
    let question = i18n::t(Key::PadResetConfirm);
    let polite = |ui: &egui::Ui, resp: &egui::Response, words: Option<&str>| {
        ui.ctx().accesskit_node_builder(resp.id, |node| {
            match words {
                Some(words) => node.set_description(words.to_owned()),
                None => node.set_live(egui::accesskit::Live::Polite),
            };
        });
    };
    let q = ui.add(
        egui::Label::new(
            egui::RichText::new(question)
                .font(theme::font(text::BODY_SM))
                .color(theme::palette().text),
        )
        .wrap(),
    );
    polite(ui, &q, None);
    ui.add_space(space::SM);
    let mut confirmed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        // Cancel comes first in Tab order and holds the focus: Enter is the safe answer.
        let cancel =
            theme::add_button(ui, theme::ButtonKind::Secondary, i18n::t(Key::Cancel), true);
        polite(ui, &cancel, Some(question));
        if std::mem::take(&mut panel.focus_cancel) {
            cancel.request_focus();
        }
        if cancel.clicked() {
            panel.confirm_reset = false;
            panel.focus_reset = true;
        }
        let yes = theme::add_button(
            ui,
            theme::ButtonKind::DangerSolid,
            i18n::t(Key::PadResetYes),
            true,
        );
        polite(ui, &yes, Some(question));
        if yes.clicked() {
            panel.confirm_reset = false;
            confirmed = true;
        }
    });
    confirmed
}

/// Two stick dots, two trigger bars and the held buttons.
fn live_view(ui: &mut egui::Ui, live: &Live) {
    let p = theme::palette();
    let kind = live.pads.first().map_or(PadKind::Generic, |pad| pad.kind);
    ui.horizontal(|ui| {
        for (x, y) in [
            (PadAxis::LeftX, PadAxis::LeftY),
            (PadAxis::RightX, PadAxis::RightY),
        ] {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(56.0, 56.0), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            let r = rect.width() / 2.0 - 4.0;
            painter.circle_stroke(rect.center(), r, egui::Stroke::new(1.0, p.border_strong));
            let at = rect.center() + egui::vec2(live.axes[x.index()], -live.axes[y.index()]) * r;
            painter.circle_filled(at, 4.0, p.accent);
        }
        for t in [PadAxis::LeftTrigger, PadAxis::RightTrigger] {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 56.0), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            painter.rect_stroke(
                rect,
                theme::radius::MD,
                egui::Stroke::new(1.0, p.border_strong),
                egui::StrokeKind::Inside,
            );
            let v = live.axes[t.index()].clamp(0.0, 1.0);
            let fill = egui::Rect::from_min_max(
                egui::pos2(rect.left(), rect.bottom() - rect.height() * v),
                rect.max,
            );
            painter.rect_filled(fill, theme::radius::MD, p.accent);
        }
    });
    let held: Vec<&str> = live
        .pressed
        .iter()
        .map(|b: &PadButton| b.glyph_for(kind))
        .collect();
    ui.label(if held.is_empty() {
        "–".to_owned()
    } else {
        held.join("  ")
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_has_its_own_label() {
        let labels: std::collections::BTreeSet<_> = Action::ALL.map(action_label).into();
        assert_eq!(labels.len(), Action::ALL.len());
    }

    use egui_kittest::kittest::{NodeT, Queryable};

    type Rig = (AppState, PadPanel, Vec<Msg>);

    fn harness() -> egui_kittest::Harness<'static, Rig> {
        use std::path::Path;

        use camdeck_config::model::{Config, Layout};
        use camdeck_config::paths::DataDir;

        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let state = AppState::new(&dir, &Config::default(), Layout::default());
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(460.0, 1400.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui_state(
                |ui, (st, panel, sent): &mut Rig| {
                    let msgs = show(ui, st, panel);
                    // Apply what the section sends, as the app would.
                    for m in msgs {
                        if let Msg::SetGamepadConfig(cfg) = &m {
                            st.settings.gamepad = cfg.clone();
                        }
                        sent.push(m);
                    }
                },
                (state, PadPanel::default(), Vec::new()),
            );
        h.run();
        h
    }

    fn bound(pairs: &[(Action, PadButton)]) -> Bindings {
        let mut b = Bindings::default();
        for (a, btn) in pairs {
            b.bind(*a, *btn);
        }
        b
    }

    #[test]
    fn a_remap_onto_a_taken_button_is_a_swap_of_two_actions() {
        let before = Bindings::default();
        let taken = bound(&[(Action::Snapshot, PadButton::South)]);
        assert_eq!(
            swapped(&before, &taken),
            Some((Action::Fullscreen, Action::Snapshot))
        );
        let free = bound(&[(Action::Snapshot, PadButton::LeftStick)]);
        assert_eq!(swapped(&before, &free), None, "a free button swaps nothing");
        assert_eq!(swapped(&before, &before), None);
    }

    #[test]
    fn the_sliders_have_the_names_of_their_rows() {
        let h = harness();
        for key in [Key::PadDeadzone, Key::PadSpeed] {
            let name = i18n::t(key);
            let named = h.query_all_by_label(name).any(|n| {
                matches!(
                    n.accesskit_node().role(),
                    egui::accesskit::Role::Slider | egui::accesskit::Role::SpinButton
                )
            });
            assert!(named, "no named slider for {name:?}");
        }
    }

    #[test]
    fn reset_asks_first_and_only_the_confirm_resets() {
        let mut h = harness();
        h.state_mut().0.settings.gamepad.deadzone = 0.4;
        h.run();
        let reset = i18n::t(Key::PadReset);
        let question = i18n::t(Key::PadResetConfirm);
        h.get_by_label(reset).click();
        h.run();
        assert!(h.query_by_label(question).is_some(), "the question shows");
        assert!(h.state().2.is_empty(), "asking changes nothing");
        assert_eq!(h.state().0.settings.gamepad.deadzone, 0.4);

        h.get_by_label(i18n::t(Key::Cancel)).click();
        h.run();
        assert!(h.query_by_label(question).is_none(), "cancel closes it");
        assert!(h.state().2.is_empty(), "cancel changes nothing");
        assert_eq!(h.state().0.settings.gamepad.deadzone, 0.4);

        h.get_by_label(reset).click();
        h.run();
        h.get_by_label(i18n::t(Key::PadResetYes)).click();
        h.run();
        assert!(matches!(h.state().2.as_slice(), [Msg::SetGamepadConfig(_)]));
        assert_eq!(
            h.state().0.settings.gamepad.deadzone,
            GamepadConfig::default().deadzone
        );
        assert!(h.query_by_label(question).is_none());
    }

    #[test]
    fn a_remap_that_swaps_two_buttons_says_so_and_a_reset_clears_it() {
        let mut h = harness();
        let note = i18n::pad_swap_note(
            action_label(Action::Fullscreen),
            action_label(Action::Snapshot),
        );
        assert!(h.query_by_label(&note).is_none(), "no note at the start");

        let swapped_cfg = bound(&[(Action::Snapshot, PadButton::South)]).to_config();
        h.state_mut().0.settings.gamepad.bindings = swapped_cfg;
        h.run();
        let found = h.query_by_label(&note).expect("the swap note");
        assert_eq!(found.accesskit_node().role(), egui::accesskit::Role::Status);

        h.get_by_label(i18n::t(Key::PadReset)).click();
        h.run();
        h.get_by_label(i18n::t(Key::PadResetYes)).click();
        h.run();
        h.run();
        assert!(h.query_by_label(&note).is_none(), "a reset is no swap");
    }

    #[test]
    fn a_remap_to_a_free_button_shows_no_note() {
        let mut h = harness();
        h.state_mut().0.settings.gamepad.bindings =
            bound(&[(Action::Snapshot, PadButton::LeftStick)]).to_config();
        h.run();
        assert!(h.state().1.swap_note.is_none());
    }
}
