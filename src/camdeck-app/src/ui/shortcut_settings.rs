//! Settings section "Shortcuts": every action of the registry grouped by category, its keys as
//! keycaps, press-to-bind with an inline reserved or "used by" note, reset one and reset all.
//! Every change is a [`Msg::SetShortcuts`], which saves the config.

use eframe::egui::{self, Event, Modifiers};

use super::theme::{self, ButtonKind, space, text};
use crate::actions::{ActionId, Category, Chord, Keymap, Trigger};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};

/// What the section remembers between frames.
#[derive(Debug, Default)]
pub struct ShortcutPanel {
    /// The action waiting for its next key.
    capturing: Option<ActionId>,
    note: Option<Note>,
    /// Move the keyboard focus to the note's first button on the next frame.
    focus_note: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Note {
    /// The pressed chord can't be bound; the capture goes on.
    Reserved(Chord),
    /// The pressed chord belongs to `other`; Replace or Cancel.
    Conflict {
        action: ActionId,
        chord: Chord,
        other: ActionId,
    },
}

/// What a key pressed during a capture does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Capture {
    Cancel,
    Reserved(Chord),
    Conflict(Chord, ActionId),
    Bind(Chord),
}

fn judge(map: &Keymap, a: ActionId, key: egui::Key, mods: Modifiers) -> Capture {
    if key == egui::Key::Escape && mods.is_none() {
        return Capture::Cancel;
    }
    let c = Chord::from_event(key, mods);
    if crate::actions::is_reserved(c) {
        Capture::Reserved(c)
    } else if let Some(other) = map.conflict(c, a) {
        Capture::Conflict(c, other)
    } else {
        Capture::Bind(c)
    }
}

/// Takes every key press out of this frame's input while a capture runs, so neither the dialog
/// (Esc closes it) nor a focused button (Enter, Space) sees it. Returns the first new press.
fn take_press(ctx: &egui::Context) -> Option<(egui::Key, Modifiers)> {
    ctx.input_mut(|i| {
        let mut hit = None;
        i.events.retain(|e| match e {
            Event::Key {
                key,
                pressed: true,
                repeat,
                modifiers,
                ..
            } => {
                if hit.is_none() && !repeat {
                    hit = Some((*key, *modifiers));
                }
                false
            }
            _ => true,
        });
        hit
    })
}

fn category_actions(c: Category) -> impl Iterator<Item = ActionId> {
    ActionId::ALL.into_iter().filter(move |a| a.category() == c)
}

pub fn show(ui: &mut egui::Ui, state: &AppState, panel: &mut ShortcutPanel) -> Vec<Msg> {
    let p = theme::palette();
    let saved = Keymap::from_config(&state.settings.shortcuts);
    let mut map = saved.clone();

    if let Some(a) = panel.capturing
        && let Some((key, mods)) = take_press(ui.ctx())
    {
        match judge(&map, a, key, mods) {
            Capture::Cancel => {
                panel.capturing = None;
                panel.note = None;
            }
            Capture::Reserved(c) => panel.note = Some(Note::Reserved(c)),
            Capture::Conflict(chord, other) => {
                panel.capturing = None;
                panel.note = Some(Note::Conflict {
                    action: a,
                    chord,
                    other,
                });
                panel.focus_note = true;
            }
            Capture::Bind(c) => {
                map.bind(a, c);
                panel.capturing = None;
                panel.note = None;
            }
        }
    }

    let muted = |ui: &mut egui::Ui, s: &str, color: egui::Color32| {
        ui.label(
            egui::RichText::new(s)
                .font(theme::font(text::CAPTION))
                .color(color),
        );
    };
    muted(ui, i18n::t(Key::ShortcutsIntro), p.text_muted);

    for cat in Category::ALL {
        ui.add_space(space::MD);
        ui.label(
            egui::RichText::new(i18n::t(cat.label()))
                .font(theme::font(text::BODY_SM))
                .color(p.text_muted)
                .strong(),
        );
        ui.add_space(space::XS);
        theme::settings_group(ui, |ui| {
            for (n, a) in category_actions(cat).enumerate() {
                if n > 0 {
                    theme::settings_divider(ui);
                }
                row(ui, a, &mut map, panel);
                let name = i18n::t(a.label());
                if panel.capturing == Some(a) {
                    muted(ui, &i18n::shortcut_press(name), p.text_muted);
                    if let Some(Note::Reserved(c)) = panel.note {
                        muted(ui, &i18n::shortcut_reserved(&c.label()), p.warning);
                    }
                    ui.add_space(space::SM);
                }
                if let Some(Note::Conflict {
                    action,
                    chord,
                    other,
                }) = panel.note
                    && action == a
                {
                    muted(
                        ui,
                        &i18n::shortcut_used_by(&chord.label(), i18n::t(other.label())),
                        p.warning,
                    );
                    ui.add_space(space::XS);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = space::SM;
                        let replace = theme::add_button(
                            ui,
                            ButtonKind::Primary,
                            i18n::t(Key::ShortcutReplace),
                            true,
                        );
                        if std::mem::take(&mut panel.focus_note) {
                            replace.request_focus();
                        }
                        if replace.clicked() {
                            map.bind(a, chord);
                            panel.note = None;
                        }
                        let cancel = theme::add_button(
                            ui,
                            ButtonKind::Secondary,
                            i18n::t(Key::Cancel),
                            true,
                        );
                        if cancel.clicked() {
                            panel.note = None;
                        }
                    });
                    ui.add_space(space::SM);
                }
            }
        });
    }

    ui.add_space(space::MD);
    if theme::add_button(
        ui,
        ButtonKind::Secondary,
        i18n::t(Key::ShortcutResetAll),
        map != Keymap::default(),
    )
    .clicked()
    {
        map.reset_all();
        panel.capturing = None;
        panel.note = None;
    }

    if map != saved {
        vec![Msg::SetShortcuts(map.to_config())]
    } else {
        Vec::new()
    }
}

/// One action: its name, keycaps, Change (Cancel while capturing) and Reset when changed.
fn row(ui: &mut egui::Ui, a: ActionId, map: &mut Keymap, panel: &mut ShortcutPanel) {
    let p = theme::palette();
    let name = i18n::t(a.label());
    let hint = (a.trigger() == Trigger::Hold).then(|| i18n::t(Key::ShortcutHoldHint));
    theme::settings_row(ui, name, hint, |ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        // Right to left: Change sits at the edge, the keycaps nearest the name.
        let waiting = panel.capturing == Some(a);
        let text = i18n::t(if waiting {
            Key::Cancel
        } else {
            Key::ShortcutChange
        });
        let change = theme::add_button(ui, ButtonKind::Secondary, text, true);
        let keys = keys_text(map.chords(a));
        change.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{text}: {name} ({keys})"))
        });
        if change.clicked() {
            panel.capturing = (!waiting).then_some(a);
            panel.note = None;
        }
        if !map.is_default(a) {
            let reset = theme::add_button(ui, ButtonKind::Ghost, i18n::t(Key::ResetDefault), true);
            reset.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    true,
                    format!("{}: {name}", i18n::t(Key::ResetDefault)),
                )
            });
            if reset.clicked() {
                map.reset(a);
                panel.note = None;
            }
        }
        let chords = map.chords(a);
        if chords.is_empty() {
            ui.label(
                egui::RichText::new(i18n::t(Key::ShortcutUnbound))
                    .font(theme::font(text::BODY_SM))
                    .color(p.text_faint),
            );
        }
        for c in chords.iter().rev() {
            theme::kbd_cap(ui, &c.label(), 28.0);
        }
    });
}

/// The keys of an action for a screen reader: `S, Ctrl+S` or "Not set".
fn keys_text(chords: &[Chord]) -> String {
    if chords.is_empty() {
        i18n::t(Key::ShortcutUnbound).to_owned()
    } else {
        chords
            .iter()
            .map(|c| c.label())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Key as K;

    #[test]
    fn a_captured_key_binds_cancels_or_reports_why_not() {
        let map = Keymap::default();
        let a = ActionId::Record;
        assert_eq!(judge(&map, a, K::Escape, Modifiers::NONE), Capture::Cancel);
        assert_eq!(
            judge(&map, a, K::Tab, Modifiers::NONE),
            Capture::Reserved(Chord::key(K::Tab))
        );
        assert_eq!(
            judge(&map, a, K::S, Modifiers::NONE),
            Capture::Conflict(Chord::key(K::S), ActionId::Snapshot)
        );
        assert_eq!(
            judge(&map, a, K::S, Modifiers::COMMAND),
            Capture::Bind(Chord::ctrl(K::S))
        );
        assert_eq!(
            judge(&map, a, K::R, Modifiers::NONE),
            Capture::Bind(Chord::key(K::R)),
            "its own key is no conflict"
        );
    }

    #[test]
    fn every_category_has_actions() {
        for c in Category::ALL {
            assert!(category_actions(c).next().is_some(), "{c:?}");
        }
        let n: usize = Category::ALL
            .map(|c| category_actions(c).count())
            .iter()
            .sum();
        assert_eq!(n, ActionId::ALL.len());
    }
}
