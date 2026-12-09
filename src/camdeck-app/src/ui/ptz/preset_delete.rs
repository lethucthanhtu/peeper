//! Deleting a position that a preset schedule still uses (audit UX-05).
//!
//! The Presets popup closes on a click, so the question is a small card on the tile, not a popup:
//! it names the schedule times that go to the position, and Cancel is focused so Enter keeps it.
//! A position no schedule uses is deleted at once, as before. The delete itself keeps the name and
//! area for an undo ([`crate::preset_undo`]).

use std::collections::BTreeMap;

use eframe::egui::{self, Align2, Rect, RichText, Stroke};

use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::traits::Preset;

use super::{PtzMemory, preset_schedule_summary, resolve_preset_name};
use crate::i18n::{self, Key};
use crate::preset_thumbs::PresetThumbCache;
use crate::state::{AppState, Msg};
use crate::ui::theme::{self, radius, size, space, text};
use crate::ui::toast::{Notice, ToastKind};
use crate::ui::toast_action::ToastAction;

/// Widest the card grows, in points.
const CARD_W: f32 = 320.0;

/// The question about one position, open on a tile.
#[derive(Clone, Debug)]
pub(super) struct Confirm {
    preset: PresetId,
    question: String,
    /// The schedule times that go to the position, like `07:00 (Mo, Tu)`.
    schedules: Vec<String>,
    /// Cancel takes the focus on the frame the card opens.
    focus_cancel: bool,
}

/// What the user decided.
pub(super) enum Answer {
    Delete(PresetId),
    Keep,
}

/// The question for deleting `preset`, or `None` when no schedule uses it and it can go at once.
pub(super) fn ask(
    state: &AppState,
    device: &DeviceId,
    list: &[Preset],
    user_names: Option<&BTreeMap<String, String>>,
    preset: &PresetId,
) -> Option<Confirm> {
    let schedules = schedules_using(state, device, preset);
    if schedules.is_empty() {
        return None;
    }
    let name = list.iter().position(|p| &p.id == preset).map_or_else(
        || preset.as_str().to_owned(),
        |i| resolve_preset_name(i, &list[i], user_names),
    );
    Some(Confirm {
        preset: preset.clone(),
        question: i18n::t(Key::PtzPresetDeleteAsk).replace("{preset}", &name),
        schedules,
        focus_cancel: true,
    })
}

/// One line for each schedule entry that goes to `preset` on the camera (or its twins).
fn schedules_using(state: &AppState, device: &DeviceId, preset: &PresetId) -> Vec<String> {
    let probe = Preset {
        id: preset.clone(),
        name: String::new(),
        position: None,
    };
    preset_schedule_summary(state, device, &probe)
        .tooltip
        .map(|lines| lines.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Forgets what the tile remembers about `preset` and asks the state to delete it.
pub(super) fn delete(
    mem: &mut PtzMemory,
    thumbs: &mut PresetThumbCache,
    device: &DeviceId,
    preset: PresetId,
) -> Msg {
    if mem.last_preset.as_ref() == Some(&preset) {
        mem.last_preset = None;
    }
    thumbs.remove(device, &preset);
    Msg::DeletePreset {
        device: device.clone(),
        preset,
    }
}

/// Raises the Undo toast once the camera confirmed a delete that left a name or area to put back.
pub(super) fn announce_undo(
    ctx: &egui::Context,
    state: &AppState,
    device: &DeviceId,
) -> Option<Msg> {
    let name = state.preset_undo.due(device)?;
    Notice::new(
        ToastKind::Success,
        i18n::t(Key::PtzPresetDeletedUndoable).replace("{preset}", name),
    )
    .with_action(
        i18n::t(Key::PtzPresetUndo),
        ToastAction::UndoDeletePreset {
            device: device.clone(),
        },
    )
    .send(ctx);
    Some(Msg::PresetUndoAnnounced(device.clone()))
}

/// Draws the open question in the bottom-left corner of the tile, above the Presets button.
/// Returns the answer once given, and closes the card.
pub(super) fn show(
    ui: &mut egui::Ui,
    tile: Rect,
    device: &DeviceId,
    open: &mut Option<Confirm>,
) -> Option<Answer> {
    let confirm = open.as_mut()?;
    let p = theme::palette();
    let pos = egui::pos2(
        tile.min.x + space::SM,
        tile.max.y - size::BUTTON_H_SM - 2.0 * space::SM,
    );
    let width = CARD_W.min(tile.width() - 2.0 * space::SM);
    let mut yes = None;
    egui::Area::new(egui::Id::unique(("camdeck.ptz.delete", device)))
        .fixed_pos(pos)
        .pivot(Align2::LEFT_BOTTOM)
        .order(egui::Order::Foreground)
        .interactable(true)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(p.bg_panel)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(radius::LG)
                .inner_margin(egui::Margin::symmetric(space::MD as i8, space::SM as i8))
                .show(ui, |ui| {
                    ui.set_width(width);
                    let Confirm {
                        question,
                        schedules,
                        focus_cancel,
                        ..
                    } = confirm;
                    yes = confirm_card(
                        ui,
                        focus_cancel,
                        question,
                        i18n::t(Key::PtzPresetDeleteYes),
                        i18n::t(Key::PtzPresetDeleteKeep),
                        |ui| {
                            for line in schedules.iter() {
                                ui.label(
                                    RichText::new(line)
                                        .font(theme::font(text::BODY_SM))
                                        .color(p.text),
                                );
                            }
                            ui.add_space(space::SM);
                        },
                    );
                });
        });
    let keep_key = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let answer = match yes {
        Some(true) => Answer::Delete(confirm.preset.clone()),
        Some(false) => Answer::Keep,
        None if keep_key => Answer::Keep,
        None => return None,
    };
    *open = None;
    Some(answer)
}

/// An inline "are you sure" with Cancel first in Tab order and focused when it opens, so Enter is
/// the safe answer (UI DNA 3.7). `extra` draws what belongs to the question between the words and
/// the buttons. `Some(true)` confirms, `Some(false)` cancels. A copy of the one in
/// `ui::sync_settings`, which is private there, with the button words passed in.
fn confirm_card(
    ui: &mut egui::Ui,
    focus_cancel: &mut bool,
    question: &str,
    yes: &str,
    keep: &str,
    extra: impl FnOnce(&mut egui::Ui),
) -> Option<bool> {
    let p = theme::palette();
    let mut answer = None;
    let q = ui.add(
        egui::Label::new(
            RichText::new(question)
                .font(theme::font(text::BODY_SM))
                .color(p.text),
        )
        .wrap(),
    );
    polite(ui, &q);
    ui.add_space(space::SM);
    extra(ui);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        let cancel = theme::add_button(ui, theme::ButtonKind::Secondary, keep, true);
        describe(ui, &cancel, question);
        if std::mem::take(focus_cancel) {
            cancel.request_focus();
        }
        if cancel.clicked() {
            answer = Some(false);
        }
        let ok = theme::add_button(ui, theme::ButtonKind::DangerSolid, yes, true);
        describe(ui, &ok, question);
        if ok.clicked() {
            answer = Some(true);
        }
    });
    answer
}

fn polite(ui: &egui::Ui, resp: &egui::Response) {
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_live(egui::accesskit::Live::Polite);
    });
}

fn describe(ui: &egui::Ui, resp: &egui::Response, words: &str) {
    let words = words.to_owned();
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_description(words);
    });
}

#[cfg(test)]
mod tests {
    use camdeck_config::model::{
        CameraConfig, CameraPresetSchedule, Config, Layout, PresetScheduleEntry, ScheduleTime,
        Weekday,
    };
    use camdeck_config::paths::DataDir;
    use camdeck_core::caps::{Capabilities, PtzCaps};
    use camdeck_core::ids::{PresetKey, ProviderId};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::super::{PtzState, show as show_ptz};
    use super::*;
    use crate::actions::Keymap;
    use crate::ui::grid::OverlayCtx;
    use crate::ui::zoom::TileZoom;

    fn cam() -> DeviceId {
        DeviceId::lan("cam-1")
    }

    fn preset(id: &str, name: &str) -> Preset {
        Preset {
            id: PresetId::new(id),
            name: name.into(),
            position: None,
        }
    }

    /// One camera with positions Gate (1) and Yard (2); a schedule goes to position `target` twice.
    fn state(target: u16) -> AppState {
        let home = tempfile::tempdir().expect("tempdir");
        let dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            cam(),
            "Porch",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        let entry = |hour, preset, days: Vec<Weekday>| PresetScheduleEntry {
            time: ScheduleTime::new(hour, 0).expect("time"),
            days,
            preset,
            enabled: true,
        };
        cfg.preset_schedules.insert(
            cam().as_str().to_owned(),
            CameraPresetSchedule {
                enabled: true,
                entries: vec![
                    entry(7, target, vec![Weekday::Mon, Weekday::Tue]),
                    entry(18, target, vec![Weekday::Fri]),
                ],
            },
        );
        let mut st = AppState::new(&dir, &cfg, Layout::default());
        st.presets
            .insert(cam(), vec![preset("1", "Gate"), preset("2", "Yard")]);
        st
    }

    #[test]
    fn a_position_no_schedule_uses_is_deleted_at_once() {
        let st = state(1);
        let list = &st.presets[&cam()];
        assert!(ask(&st, &cam(), list, None, &PresetId::new("2")).is_none());
    }

    #[test]
    fn a_scheduled_position_asks_and_names_each_schedule_time() {
        let st = state(1);
        let list = &st.presets[&cam()];
        let c = ask(&st, &cam(), list, None, &PresetId::new("1")).expect("asks");
        assert!(c.question.contains("Gate"), "{}", c.question);
        assert_eq!(c.schedules.len(), 2, "{:?}", c.schedules);
        assert!(c.schedules[0].starts_with("07:00"), "{:?}", c.schedules);
        assert!(c.schedules[1].starts_with("18:00"), "{:?}", c.schedules);
        assert!(c.focus_cancel);
    }

    #[test]
    fn a_confirmed_delete_raises_the_undo_toast_once() {
        let mut st = state(1);
        st.settings
            .preset_names
            .entry(cam().as_str().to_owned())
            .or_default()
            .insert("2".to_owned(), "Yard".to_owned());
        let ctx = egui::Context::default();
        assert!(announce_undo(&ctx, &st, &cam()).is_none());
        crate::state::update(
            &mut st,
            Msg::PresetDeleted {
                device: cam(),
                preset: PresetId::new("2"),
                list: None,
            },
        );
        let msg = announce_undo(&ctx, &st, &cam()).expect("toast raised");
        assert!(matches!(&msg, Msg::PresetUndoAnnounced(d) if *d == cam()));
        crate::state::update(&mut st, msg);
        assert!(announce_undo(&ctx, &st, &cam()).is_none());
    }

    #[test]
    fn deleting_forgets_the_tile_memory_and_asks_the_state() {
        let mut mem = PtzMemory {
            last_preset: Some(PresetId::new("1")),
            ..PtzMemory::default()
        };
        let mut thumbs = PresetThumbCache::default();
        let msg = delete(&mut mem, &mut thumbs, &cam(), PresetId::new("1"));
        assert!(mem.last_preset.is_none());
        assert!(
            matches!(msg, Msg::DeletePreset { device, preset } if device == cam() && preset.as_str() == "1")
        );
    }

    struct Hs {
        state: AppState,
        ptz: PtzState,
        msgs: Vec<Msg>,
    }

    /// The whole tile overlay, so the test goes through the Presets popup like a user.
    fn harness(target: u16) -> Harness<'static, Hs> {
        let caps = Capabilities {
            ptz: Some(PtzCaps {
                continuous: true,
                presets: true,
                ..PtzCaps::default()
            }),
            ..Capabilities::default()
        };
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(560.0, 420.0));
        let tile = OverlayCtx {
            rect,
            slot: 0,
            hovered: true,
            selected: true,
            focused: false,
            reveal: 1.0,
            keyboard: true,
            video_rect: Some(rect),
            zoom: TileZoom::default(),
            video_click: None,
        };
        let hs = Hs {
            state: state(target),
            ptz: PtzState::default(),
            msgs: Vec::new(),
        };
        let mut h = Harness::builder()
            .with_size(egui::vec2(560.0, 420.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui_state(
                move |ui, hs: &mut Hs| {
                    let out = show_ptz(
                        ui,
                        &hs.state,
                        &cam(),
                        Some(&caps),
                        &tile,
                        &mut hs.ptz,
                        &Keymap::default(),
                    );
                    hs.msgs.extend(out);
                },
                hs,
            );
        h.run();
        h
    }

    fn press_delete(h: &mut Harness<'static, Hs>, name: &str) {
        h.get_by_role_and_label(egui::Role::ComboBox, i18n::ptz_preset())
            .click();
        h.run();
        let label = i18n::ptz_preset_action_for(i18n::t(Key::PtzPresetDelete), name);
        h.get_by_role_and_label(egui::Role::Button, &label).click();
        h.run();
    }

    fn deleted(h: &Harness<'static, Hs>) -> Vec<String> {
        h.state()
            .msgs
            .iter()
            .filter_map(|m| match m {
                Msg::DeletePreset { preset, .. } => Some(preset.as_str().to_owned()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn delete_on_an_unscheduled_position_sends_the_delete_without_asking() {
        let mut h = harness(2);
        press_delete(&mut h, "Gate");
        assert_eq!(deleted(&h), ["1"]);
        assert!(
            h.query_by_role_and_label(egui::Role::Button, i18n::t(Key::PtzPresetDeleteKeep))
                .is_none()
        );
    }

    #[test]
    fn delete_on_a_scheduled_position_asks_first_and_names_the_schedule() {
        let mut h = harness(1);
        press_delete(&mut h, "Gate");
        assert!(
            deleted(&h).is_empty(),
            "nothing is deleted before the answer"
        );
        h.get_by_role_and_label(egui::Role::Button, i18n::t(Key::PtzPresetDeleteYes));
        h.get_by_role_and_label(egui::Role::Button, i18n::t(Key::PtzPresetDeleteKeep));
        h.get_by_label_contains("07:00");
        h.get_by_label_contains("18:00");
    }

    #[test]
    fn keeping_sends_nothing_and_closes_the_question() {
        let mut h = harness(1);
        press_delete(&mut h, "Gate");
        h.get_by_role_and_label(egui::Role::Button, i18n::t(Key::PtzPresetDeleteKeep))
            .click();
        h.run();
        assert!(deleted(&h).is_empty());
        assert!(
            h.query_by_role_and_label(egui::Role::Button, i18n::t(Key::PtzPresetDeleteYes))
                .is_none()
        );
    }

    #[test]
    fn confirming_sends_the_delete_once() {
        let mut h = harness(1);
        press_delete(&mut h, "Gate");
        h.get_by_role_and_label(egui::Role::Button, i18n::t(Key::PtzPresetDeleteYes))
            .click();
        h.run();
        assert_eq!(deleted(&h), ["1"]);
        assert!(
            h.query_by_role_and_label(egui::Role::Button, i18n::t(Key::PtzPresetDeleteYes))
                .is_none()
        );
    }
}
