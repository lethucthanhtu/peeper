//! Settings section "Shortcuts": every action of the registry grouped by category, its keys as
//! keycaps, press-to-bind with an inline reserved or conflict note, reset one and reset all.
//! Every change is a [`Msg::SetShortcuts`], which saves the config.
//!
//! Keyboard and screen reader contract: Tab visits Reset, then Change, left to right. While an
//! action waits for a key the keycaps give way to a dashed "Press a key..." cell. Esc cancels the
//! capture (or a pending conflict or reset-all question) without closing the dialog, Tab and
//! Shift+Tab cancel it and move on, and focus goes back to the action's Change button.

use eframe::egui::{self, Event, Modifiers, accesskit::Live};

use super::icons::{self, Icon};
use super::theme::{self, ButtonKind, radius, size, space, text};
use crate::actions::{ActionId, Category, Chord, Keymap, Trigger};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};

/// What the section remembers between frames.
#[derive(Debug, Default)]
pub struct ShortcutPanel {
    /// The action waiting for its next key.
    capturing: Option<ActionId>,
    note: Option<Note>,
    /// Move the keyboard focus to the conflict's first button on the next frame.
    focus_note: bool,
    /// Give this action's Change button the focus again (after Replace, Cancel or Esc).
    focus_change: Option<ActionId>,
    /// "Reset all shortcuts?" is asked and waits for Confirm or Cancel.
    confirm_reset_all: bool,
    /// Move the focus to the question's Cancel button on the next frame.
    focus_confirm: bool,
    /// Give the Reset all button the focus again after the question.
    focus_reset_all: bool,
}

impl ShortcutPanel {
    /// Forgets a half-finished capture, conflict or question: the page was left or the dialog
    /// closed, so it must not wait for a key behind the user's back.
    pub fn clear(&mut self) {
        *self = ShortcutPanel::default();
    }

    /// A conflict or the reset-all question is open. Esc answers it with Cancel.
    fn asks(&self) -> bool {
        matches!(self.note, Some(Note::Conflict { .. })) || self.confirm_reset_all
    }

    /// A panel that waits for `a`'s key (for layout tests).
    #[cfg(test)]
    pub(crate) fn waiting_for(a: ActionId) -> ShortcutPanel {
        ShortcutPanel {
            capturing: Some(a),
            ..ShortcutPanel::default()
        }
    }

    /// A panel that waits for `a`'s key and shows why `c` is reserved (for layout tests).
    #[cfg(test)]
    pub(crate) fn reserved(a: ActionId, c: Chord) -> ShortcutPanel {
        ShortcutPanel {
            note: Some(Note::Reserved(c)),
            ..ShortcutPanel::waiting_for(a)
        }
    }

    /// A panel that shows `c` taken by `other` while `a` asks for it (for layout tests).
    #[cfg(test)]
    pub(crate) fn conflicting(a: ActionId, c: Chord, other: ActionId) -> ShortcutPanel {
        ShortcutPanel {
            note: Some(Note::Conflict {
                action: a,
                chord: c,
                other,
            }),
            ..ShortcutPanel::default()
        }
    }

    /// The reset-all question is open (for layout tests).
    #[cfg(test)]
    pub(crate) fn asking_reset_all() -> ShortcutPanel {
        ShortcutPanel {
            confirm_reset_all: true,
            ..ShortcutPanel::default()
        }
    }

    fn stop_capture(&mut self) {
        self.capturing = None;
        self.note = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Note {
    /// The pressed chord can't be bound; the capture goes on.
    Reserved(Chord),
    /// The pressed chord belongs to `other`; Use it here or Cancel.
    Conflict {
        action: ActionId,
        chord: Chord,
        other: ActionId,
    },
}

/// What a key pressed during a capture does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Capture {
    /// Esc: stop waiting.
    Cancel,
    /// Tab or Shift+Tab: stop waiting; the key still moves the focus.
    Leave,
    Reserved(Chord),
    Conflict(Chord, ActionId),
    Bind(Chord),
}

fn judge(map: &Keymap, a: ActionId, key: egui::Key, mods: Modifiers) -> Capture {
    if key == egui::Key::Escape && mods.is_none() {
        return Capture::Cancel;
    }
    if moves_focus(key, mods) {
        return Capture::Leave;
    }
    let c = Chord::from_event(key, mods);
    if crate::actions::is_reserved_for(c, a) {
        Capture::Reserved(c)
    } else if let Some(other) = map.conflict(c, a) {
        Capture::Conflict(c, other)
    } else {
        Capture::Bind(c)
    }
}

/// Tab and Shift+Tab move the keyboard focus (egui does it from the raw event).
fn moves_focus(key: egui::Key, mods: Modifiers) -> bool {
    key == egui::Key::Tab && !mods.ctrl && !mods.command && !mods.alt
}

/// Takes every key press out of this frame's input while a capture runs, so neither the dialog
/// (Esc closes it) nor a focused button (Enter, Space) sees it. Tab and Shift+Tab stay in, so
/// the focus moves on as the user expects. Returns the first new press.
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
                moves_focus(*key, *modifiers)
            }
            _ => true,
        });
        hit
    })
}

/// Takes a plain Esc press out of this frame's input, so the dialog stays open.
fn take_escape(ctx: &egui::Context) -> bool {
    ctx.input_mut(|i| i.consume_key(Modifiers::NONE, egui::Key::Escape))
}

fn category_actions(c: Category) -> impl Iterator<Item = ActionId> {
    ActionId::ALL.into_iter().filter(move |a| a.category() == c)
}

/// A caption-size line. Returns its response so a caller can mark it a live region.
fn muted(ui: &mut egui::Ui, s: &str, color: egui::Color32) -> egui::Response {
    ui.label(
        egui::RichText::new(s)
            .font(theme::font(text::CAPTION))
            .color(color),
    )
}

/// Marks a label as a live region: a screen reader reads it out when it appears or changes.
fn live(ui: &egui::Ui, resp: &egui::Response, mode: Live) {
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_live(mode);
    });
}

pub fn show(ui: &mut egui::Ui, state: &AppState, panel: &mut ShortcutPanel) -> Vec<Msg> {
    let p = theme::palette();
    let saved = Keymap::from_config(&state.settings.shortcuts);
    let mut map = saved.clone();

    // Esc answers a conflict or the reset-all question with Cancel and must not close the dialog.
    if panel.asks() && take_escape(ui.ctx()) {
        if let Some(Note::Conflict { action, .. }) = panel.note {
            panel.focus_change = Some(action);
        }
        if panel.confirm_reset_all {
            panel.focus_reset_all = true;
        }
        panel.note = None;
        panel.confirm_reset_all = false;
    }

    if let Some(a) = panel.capturing
        && let Some((key, mods)) = take_press(ui.ctx())
    {
        match judge(&map, a, key, mods) {
            Capture::Cancel => {
                panel.stop_capture();
                // Esc also dropped the keyboard focus.
                panel.focus_change = Some(a);
            }
            Capture::Leave => panel.stop_capture(),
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
                panel.stop_capture();
            }
        }
    }

    muted(ui, i18n::t(Key::ShortcutsIntro), p.text_muted);
    single_keys_switch(ui, &mut map);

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
                // A stable id per action keeps the focus on its buttons while a Reset appears.
                ui.push_id(a.id(), |ui| {
                    row(ui, a, &mut map, panel);
                    notes(ui, a, &mut map, panel);
                });
            }
        });
    }

    ui.add_space(space::MD);
    reset_all(ui, &mut map, panel);

    if map != saved {
        vec![Msg::SetShortcuts(map.to_config(&state.settings.shortcuts))]
    } else {
        Vec::new()
    }
}

/// The switch for the single-key shortcuts (owner D8). On by default. It sits above the lists so
/// the one control that silences many rows is found first.
fn single_keys_switch(ui: &mut egui::Ui, map: &mut Keymap) {
    ui.add_space(space::MD);
    let mut on = !map.single_keys_off();
    theme::settings_group(ui, |ui| {
        theme::toggle_row(
            ui,
            i18n::t(Key::ShortcutSingleKeys),
            Some(i18n::t(Key::ShortcutSingleKeysHint)),
            &mut on,
        );
    });
    map.set_single_keys_off(!on);
}

/// The reset-all button, or its inline question with Confirm and Cancel.
fn reset_all(ui: &mut egui::Ui, map: &mut Keymap, panel: &mut ShortcutPanel) {
    let p = theme::palette();
    if !panel.confirm_reset_all {
        let ask = theme::add_button(
            ui,
            ButtonKind::Secondary,
            i18n::t(Key::ShortcutResetAll),
            *map != Keymap::default(),
        );
        if std::mem::take(&mut panel.focus_reset_all) {
            ask.request_focus();
        }
        if ask.clicked() {
            panel.stop_capture();
            panel.confirm_reset_all = true;
            panel.focus_confirm = true;
        }
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        let q = ui.label(
            egui::RichText::new(i18n::t(Key::ShortcutResetAllAsk))
                .font(theme::font(text::BODY_SM))
                .color(p.text),
        );
        live(ui, &q, Live::Polite);
        // Cancel is first in the focus order and holds the focus: Enter is the safe answer.
        let cancel = theme::add_button(ui, ButtonKind::Secondary, i18n::t(Key::Cancel), true);
        if std::mem::take(&mut panel.focus_confirm) {
            cancel.request_focus();
        }
        if cancel.clicked() {
            panel.confirm_reset_all = false;
            panel.focus_reset_all = true;
        }
        let confirm = theme::add_button(ui, ButtonKind::DangerSolid, i18n::t(Key::Confirm), true);
        if confirm.clicked() {
            map.reset_all();
            panel.confirm_reset_all = false;
            // Reset all is dimmed once nothing differs, so the focus goes to the first row.
            panel.focus_change = Category::ALL.into_iter().flat_map(category_actions).next();
        }
    });
}

/// A warning line: the warning glyph first, so colour is not the only cue, then what `content` draws.
fn warning_row(
    ui: &mut egui::Ui,
    content: impl FnOnce(&mut egui::Ui) -> egui::Response,
) -> egui::Response {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        icons::glyph(ui, Icon::Warning, 16.0, theme::palette().warning);
        content(ui)
    })
    .inner
}

/// What sits under an action's row: the capture prompt and a reserved note, or a conflict.
fn notes(ui: &mut egui::Ui, a: ActionId, map: &mut Keymap, panel: &mut ShortcutPanel) {
    let p = theme::palette();
    let name = i18n::t(a.label());
    if panel.capturing == Some(a) {
        let prompt = muted(ui, &i18n::shortcut_press(name), p.text_muted);
        live(ui, &prompt, Live::Polite);
        if let Some(Note::Reserved(c)) = panel.note {
            warning_row(ui, |ui| {
                let why = muted(ui, &i18n::shortcut_reserved(&c.label()), p.warning);
                live(ui, &why, Live::Polite);
                why
            });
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
        conflict(ui, a, chord, other, map, panel);
        ui.add_space(space::SM);
    }
}

/// The chord belongs to `other`: a warning (glyph, colour and word) that says what happens, and
/// the choice. The text is one assertive live region, so a screen reader reads the consequence
/// together with the conflict.
fn conflict(
    ui: &mut egui::Ui,
    a: ActionId,
    chord: Chord,
    other: ActionId,
    map: &mut Keymap,
    panel: &mut ShortcutPanel,
) {
    let p = theme::palette();
    let key = chord.label();
    let other_name = i18n::t(other.label());
    let used_by = i18n::shortcut_used_by(&key, other_name);
    let only_key = map.chords(other).len() <= 1;
    let hint = i18n::shortcut_conflict_hint(other_name, &key, only_key);

    let mut job = egui::text::LayoutJob::default();
    let format = |color| egui::TextFormat {
        font_id: theme::font(text::CAPTION),
        color,
        ..Default::default()
    };
    job.append(&format!("{used_by}\n"), 0.0, format(p.warning));
    job.append(&hint, 0.0, format(p.text_muted));
    warning_row(ui, |ui| {
        let note = ui.label(job);
        live(ui, &note, Live::Assertive);
        note
    });
    ui.add_space(space::XS);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        let use_here = theme::add_button(
            ui,
            ButtonKind::Primary,
            &i18n::shortcut_use_here(&key),
            true,
        );
        if std::mem::take(&mut panel.focus_note) {
            use_here.request_focus();
        }
        if use_here.clicked() {
            map.bind(a, chord);
            panel.note = None;
            panel.focus_change = Some(a);
        }
        let cancel = theme::add_button(ui, ButtonKind::Secondary, i18n::t(Key::Cancel), true);
        if cancel.clicked() {
            panel.note = None;
            panel.focus_change = Some(a);
        }
    });
}

/// The width a themed button with this caption takes, as [`theme::add_button`] lays it out.
fn button_w(ui: &egui::Ui, label: &str) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        theme::font_semibold(text::BODY),
        theme::palette().text,
    );
    galley.size().x + ui.spacing().button_padding.x * 2.0 + 2.0
}

/// One action: its name, keycaps (or the capture cell), Reset when changed and Change (Cancel
/// while capturing).
fn row(ui: &mut egui::Ui, a: ActionId, map: &mut Keymap, panel: &mut ShortcutPanel) {
    let p = theme::palette();
    let name = i18n::t(a.label());
    let hint = (a.trigger() == Trigger::Hold).then(|| i18n::t(Key::ShortcutHoldHint));
    theme::settings_row(ui, name, hint, |ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        let waiting = panel.capturing == Some(a);
        let change_text = i18n::t(if waiting {
            Key::Cancel
        } else {
            Key::ShortcutChange
        });
        let reset_text = i18n::t(Key::ResetDefault);
        let reset_w = button_w(ui, reset_text);
        let group_w = reset_w + space::SM + button_w(ui, change_text);

        // The row is laid out right to left, but the buttons are made left to right, so Tab
        // reads Reset, then Change, as they stand. Reset keeps its slot when it is not shown.
        ui.allocate_ui_with_layout(
            egui::vec2(group_w, size::DIALOG_BUTTON_H),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = space::SM;
                if map.is_default(a) {
                    ui.add_space(reset_w + space::SM);
                } else {
                    let reset = ui
                        .push_id("reset", |ui| {
                            theme::add_button(ui, ButtonKind::Ghost, reset_text, true)
                        })
                        .inner;
                    reset.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            true,
                            format!("{reset_text}: {name}"),
                        )
                    });
                    if reset.clicked() {
                        map.reset(a);
                        panel.note = None;
                    }
                }
                let change = ui
                    .push_id("change", |ui| {
                        theme::add_button(ui, ButtonKind::Secondary, change_text, true)
                    })
                    .inner;
                let keys = keys_text(map.chords(a));
                change.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Button,
                        true,
                        format!("{change_text}: {name} ({keys})"),
                    )
                });
                if panel.focus_change == Some(a) {
                    panel.focus_change = None;
                    change.request_focus();
                }
                if change.clicked() {
                    panel.capturing = (!waiting).then_some(a);
                    panel.note = None;
                    panel.confirm_reset_all = false;
                }
            },
        );
        if waiting {
            capture_cell(ui);
            return;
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

/// Stands where the keycaps were while the action waits for its key: an accent wash inside a
/// dashed accent outline, so the state shows in the row itself and not by colour alone.
fn capture_cell(ui: &mut egui::Ui) {
    let p = theme::palette();
    let cell = egui::Frame::new()
        .fill(p.accent_soft)
        .corner_radius(radius::MD)
        .inner_margin(egui::Margin::symmetric(space::SM as i8, 3))
        .show(ui, |ui| {
            ui.set_min_height(22.0 - 6.0);
            ui.label(
                egui::RichText::new(i18n::t(Key::ShortcutPressKey))
                    .font(theme::font(text::BODY_SM))
                    .color(p.text),
            );
        });
    let r = cell.response.rect.shrink(0.75);
    let outline = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
        r.left_top(),
    ];
    ui.painter().extend(egui::Shape::dashed_line(
        &outline,
        egui::Stroke::new(1.5, p.accent),
        4.0,
        3.0,
    ));
}

/// The key of a chord as a screen reader should say it: "Control plus Shift plus Up arrow".
pub(crate) fn spoken(c: Chord) -> String {
    use egui::Key as K;
    let key = match c.key {
        K::ArrowUp => Some(Key::ShortcutKeyUp),
        K::ArrowDown => Some(Key::ShortcutKeyDown),
        K::ArrowLeft => Some(Key::ShortcutKeyLeft),
        K::ArrowRight => Some(Key::ShortcutKeyRight),
        K::Comma => Some(Key::ShortcutKeyComma),
        K::Period => Some(Key::ShortcutKeyPeriod),
        K::Minus => Some(Key::ShortcutKeyMinus),
        K::Plus => Some(Key::ShortcutKeyPlus),
        K::Equals => Some(Key::ShortcutKeyEquals),
        K::Space => Some(Key::ShortcutKeySpace),
        _ => None,
    };
    let mut parts: Vec<&str> = Vec::new();
    for (on, name) in [
        (c.ctrl, Key::ShortcutKeyCtrl),
        (c.shift, Key::ShortcutKeyShift),
        (c.alt, Key::ShortcutKeyAlt),
    ] {
        if on {
            parts.push(i18n::t(name));
        }
    }
    parts.push(key.map_or_else(|| c.key.symbol_or_name(), i18n::t));
    parts.join(i18n::t(Key::ShortcutKeyJoin))
}

/// The keys of an action for a screen reader: "S, Control plus S" or "Not set".
pub(crate) fn keys_text(chords: &[Chord]) -> String {
    if chords.is_empty() {
        i18n::t(Key::ShortcutUnbound).to_owned()
    } else {
        chords
            .iter()
            .map(|c| spoken(*c))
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
            judge(&map, a, K::Enter, Modifiers::NONE),
            Capture::Reserved(Chord::key(K::Enter))
        );
        assert_eq!(
            judge(&map, a, K::Escape, Modifiers::CTRL),
            Capture::Reserved(Chord::ctrl(K::Escape))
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
    fn tab_and_shift_tab_leave_the_capture_instead_of_being_refused() {
        let map = Keymap::default();
        let a = ActionId::Record;
        assert_eq!(judge(&map, a, K::Tab, Modifiers::NONE), Capture::Leave);
        assert_eq!(judge(&map, a, K::Tab, Modifiers::SHIFT), Capture::Leave);
        assert_eq!(
            judge(&map, a, K::Tab, Modifiers::ALT),
            Capture::Reserved(Chord::alt(K::Tab)),
            "Alt+Tab belongs to Windows"
        );
    }

    #[test]
    fn space_is_taken_only_for_talk() {
        let map = Keymap::default();
        assert_eq!(
            judge(&map, ActionId::Record, K::Space, Modifiers::NONE),
            Capture::Reserved(Chord::key(K::Space))
        );
        assert!(!matches!(
            judge(&map, ActionId::Talk, K::Space, Modifiers::NONE),
            Capture::Reserved(_)
        ));
    }

    #[test]
    fn a_capture_keeps_tab_in_the_input_and_takes_the_other_keys() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let press = |key, modifiers| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let raw = egui::RawInput {
            events: vec![
                press(K::Tab, Modifiers::SHIFT),
                press(K::Enter, Modifiers::NONE),
            ],
            ..Default::default()
        };
        let mut got = None;
        let mut left = Vec::new();
        let mut out = ctx.run_ui(raw, |ui| {
            got = take_press(ui.ctx());
            left = ui.ctx().input(|i| i.events.clone());
        });
        out.textures_delta.clear();
        assert_eq!(got, Some((K::Tab, Modifiers::SHIFT)));
        assert_eq!(left.len(), 1, "only Shift+Tab is left: {left:?}");
        assert!(matches!(left[0], Event::Key { key: K::Tab, .. }));
    }

    #[test]
    fn keys_are_spoken_in_full_words() {
        i18n::set_lang(i18n::Lang::En);
        assert_eq!(spoken(Chord::key(K::S)), "S");
        assert_eq!(spoken(Chord::ctrl(K::S)), "Control plus S");
        assert_eq!(spoken(Chord::shift(K::Tab)), "Shift plus Tab");
        assert_eq!(spoken(Chord::key(K::ArrowUp)), "Up arrow");
        assert_eq!(spoken(Chord::ctrl(K::Comma)), "Control plus Comma");
        assert_eq!(spoken(Chord::key(K::Minus)), "Minus");
        assert_eq!(
            spoken(Chord {
                ctrl: true,
                shift: true,
                alt: true,
                key: K::F5
            }),
            "Control plus Shift plus Alt plus F5"
        );
        assert_eq!(
            keys_text(&[Chord::key(K::Plus), Chord::key(K::Equals)]),
            "Plus, Equals"
        );
        assert_eq!(keys_text(&[]), "Not set");
        i18n::set_lang(i18n::Lang::Vi);
        assert_eq!(
            spoken(Chord::ctrl(K::ArrowLeft)),
            "Control cộng Mũi tên trái"
        );
    }

    #[test]
    fn the_conflict_hint_says_what_the_other_action_keeps() {
        i18n::set_lang(i18n::Lang::En);
        assert_eq!(
            i18n::shortcut_conflict_hint("Snapshot", "S", true),
            "“Snapshot” will become Not set."
        );
        assert_eq!(
            i18n::shortcut_conflict_hint("Zoom in", "+", false),
            "“Zoom in” will lose +."
        );
    }

    #[test]
    fn button_w_matches_the_width_of_a_real_button() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut checked = false;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            for label in ["Change", "Cancel", "Reset", "Mặc định"] {
                let real = theme::add_button(ui, ButtonKind::Secondary, label, true)
                    .rect
                    .width();
                let mine = button_w(ui, label);
                assert!(
                    (mine - real).abs() <= 2.5,
                    "{label}: measured {mine}, laid out {real}"
                );
                checked = true;
            }
        });
        out.textures_delta.clear();
        assert!(checked);
    }

    /// One frame of the shortcut page; returns what it asked for and the accessibility tree.
    fn page_frame(
        ctx: &egui::Context,
        state: &AppState,
        panel: &mut ShortcutPanel,
        time: f64,
        events: Vec<Event>,
    ) -> (Vec<Msg>, egui::FullOutput) {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(700.0, 900.0),
            )),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut msgs = Vec::new();
        let mut out = ctx.run_ui(raw, |ui| msgs = show(ui, state, panel));
        out.textures_delta.clear();
        (msgs, out)
    }

    #[test]
    fn the_single_key_switch_is_named_and_turns_the_shortcuts_off_and_on() {
        i18n::set_lang(i18n::Lang::En);
        let ctx = egui::Context::default();
        i18n::install_fonts(&ctx);
        theme::install(&ctx);
        ctx.enable_accesskit();
        let mut panel = ShortcutPanel::default();
        let mut state = crate::ui::shell::tests::state_with(&[], false);
        let name = i18n::t(Key::ShortcutSingleKeys);
        let switch = |out: &egui::FullOutput| {
            out.platform_output
                .accesskit_update
                .as_ref()
                .and_then(|u| {
                    u.nodes.iter().find(|(_, n)| {
                        n.role() == egui::accesskit::Role::Switch && n.label() == Some(name)
                    })
                })
                .map(|(_, n)| (n.toggled(), n.bounds().unwrap_or_default()))
        };
        page_frame(&ctx, &state, &mut panel, 0.0, vec![]);
        let out = page_frame(&ctx, &state, &mut panel, 0.1, vec![]).1;
        let (toggled, b) = switch(&out).expect("a switch named for the setting");
        assert_eq!(
            toggled,
            Some(egui::accesskit::Toggled::True),
            "on by default"
        );
        let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut sent = Vec::new();
        for (n, events) in [
            vec![Event::PointerMoved(at)],
            vec![button(true)],
            vec![button(false)],
        ]
        .into_iter()
        .enumerate()
        {
            sent.extend(page_frame(&ctx, &state, &mut panel, 0.2 + 0.1 * n as f64, events).0);
        }
        let [Msg::SetShortcuts(cfg)] = sent.as_slice() else {
            panic!("one save expected: {sent:?}");
        };
        assert!(cfg.single_keys_off, "the click turns them off");
        assert!(
            Keymap::from_config(cfg) == {
                let mut m = Keymap::default();
                m.set_single_keys_off(true);
                m
            },
            "and changes no binding"
        );

        state.settings.shortcuts = cfg.clone();
        page_frame(&ctx, &state, &mut panel, 1.0, vec![]);
        let out = page_frame(&ctx, &state, &mut panel, 1.1, vec![]).1;
        let (toggled, _) = switch(&out).expect("the switch");
        assert_eq!(toggled, Some(egui::accesskit::Toggled::False), "shows off");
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

    #[test]
    fn clear_forgets_every_pending_state() {
        let mut panel = ShortcutPanel {
            capturing: Some(ActionId::Record),
            note: Some(Note::Reserved(Chord::key(K::Enter))),
            focus_note: true,
            focus_change: Some(ActionId::Record),
            confirm_reset_all: true,
            focus_confirm: true,
            focus_reset_all: true,
        };
        assert!(panel.asks());
        panel.clear();
        assert!(!panel.asks());
        assert_eq!(panel.capturing, None);
        assert_eq!(panel.note, None);
        assert_eq!(panel.focus_change, None);
        assert!(!panel.focus_note && !panel.focus_confirm && !panel.focus_reset_all);
    }

    #[test]
    fn the_reset_all_confirm_is_the_solid_danger_button() {
        let ctx = crate::ui::mcp_connect::test_support::app_ctx();
        let mut map = Keymap::default();
        let mut panel = ShortcutPanel::asking_reset_all();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            reset_all(ui, &mut map, &mut panel);
        });
        out.textures_delta.clear();
        let danger = theme::palette().danger_fill;
        let solid = crate::ui::mcp_connect::test_support::filled_rects(&out)
            .into_iter()
            .filter(|(fill, _)| *fill == danger)
            .count();
        assert_eq!(solid, 1, "only Confirm is solid danger; Cancel is not");
    }

    #[test]
    fn the_reset_all_question_offers_cancel_and_confirm_by_name() {
        use egui_kittest::kittest::Queryable;
        let mut map = Keymap::default();
        let mut panel = ShortcutPanel::asking_reset_all();
        let mut harness = crate::ui::mcp_connect::test_support::app_harness(|ui| {
            reset_all(ui, &mut map, &mut panel);
        });
        harness.run();
        assert!(harness.query_by_label(i18n::t(Key::Cancel)).is_some());
        assert!(harness.query_by_label(i18n::t(Key::Confirm)).is_some());
    }

    #[test]
    fn the_reserved_key_note_starts_with_an_icon() {
        use egui_kittest::kittest::Queryable;
        let a = ActionId::Record;
        let chord = Chord::key(K::Enter);
        let mut map = Keymap::default();
        let mut panel = ShortcutPanel::reserved(a, chord);
        let mut harness = crate::ui::mcp_connect::test_support::app_harness(|ui| {
            notes(ui, a, &mut map, &mut panel);
        });
        harness.run();
        let prompt = harness
            .get_by_label(&i18n::shortcut_press(i18n::t(a.label())))
            .rect();
        let why = harness
            .get_by_label(&i18n::shortcut_reserved(&chord.label()))
            .rect();
        assert!(
            why.left() >= prompt.left() + 16.0,
            "the note sits after a 16 pt icon: prompt at {}, note at {}",
            prompt.left(),
            why.left()
        );
    }
}
