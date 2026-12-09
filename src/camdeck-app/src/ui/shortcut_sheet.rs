//! The keyboard shortcut sheet: `?` opens a list of every action with the keys it has now,
//! grouped like the Settings page (UX-35).
//!
//! The sheet is one modal overlay. It holds no application state: whether it is open lives in an
//! egui temp flag, set by [`open`] (the `ShowShortcuts` action calls it) and cleared by Esc, the
//! Close button or a click on the backdrop. While it is open the shortcut dispatcher stays quiet
//! ([`is_open`]).
//!
//! Keyboard and screen reader contract: the overlay is a modal dialog named by its title. The
//! Close button has the focus when it opens; Esc closes. Up and Down arrows, Page Up, Page Down,
//! Home and End scroll the list, whichever widget has the focus. Each row is read as
//! "Action: Ctrl plus S" while the keycaps show the same keys.

use eframe::egui::{self, Align, Layout, Modifiers};

use super::shortcut_settings::keys_text;
use super::theme::{self, ButtonKind, radius, space, text};
use crate::actions::{ActionId, Category, Keymap};
use crate::i18n::{self, Key};
use crate::state::AppState;

/// The sheet is open.
const OPEN: &str = "camdeck.shortcut_sheet.open";
/// The Close button has already been given the keyboard focus for this opening.
const FOCUSED: &str = "camdeck.shortcut_sheet.focused";
/// The widest the sheet gets, in points.
const MAX_W: f32 = 460.0;
/// Space above and below the list (title, hint, button, frame) that the list may not use.
const CHROME_H: f32 = 190.0;
/// How far an arrow key scrolls the list, in points.
const LINE: f32 = 40.0;
/// How far Page Up and Page Down scroll the list, in points.
const PAGE: f32 = 220.0;
/// The furthest the list can scroll, as measured on the last frame.
const MAX_OFFSET: &str = "camdeck.shortcut_sheet.max_offset";

fn flag(name: &'static str) -> egui::Id {
    egui::Id::unique(name)
}

/// Opens the sheet (the Close button takes the keyboard focus on the next frame).
pub fn open(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.insert_temp(flag(OPEN), true);
        d.remove::<bool>(flag(FOCUSED));
    });
    ctx.request_repaint();
}

/// Whether the sheet is open now.
pub fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(flag(OPEN)).unwrap_or(false))
}

fn close(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.remove::<bool>(flag(OPEN));
        d.remove::<bool>(flag(FOCUSED));
    });
    ctx.request_repaint();
}

/// One action of the sheet.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub action: ActionId,
    pub name: &'static str,
    /// The keycap texts, in the order the keys are tried. Empty when the action is not bound.
    pub caps: Vec<String>,
    /// The keys as a screen reader says them: "S, Control plus S" or "Not set".
    pub spoken: String,
}

/// Every action of the registry under its category, with the keys `map` gives it now.
pub(crate) fn groups(map: &Keymap) -> Vec<(Category, Vec<Entry>)> {
    Category::ALL
        .into_iter()
        .map(|cat| {
            let entries = ActionId::ALL
                .into_iter()
                .filter(|a| a.category() == cat)
                .map(|a| Entry {
                    action: a,
                    name: i18n::t(a.label()),
                    caps: map.chords(a).iter().map(|c| c.label()).collect(),
                    spoken: keys_text(map.chords(a)),
                })
                .collect();
            (cat, entries)
        })
        .collect()
}

/// Draws the sheet when it is open. Call once per frame, after the dialogs.
pub fn show(ctx: &egui::Context, state: &AppState) {
    if !is_open(ctx) {
        return;
    }
    let keys = scroll_keys(ctx);
    let map = Keymap::from_config(&state.settings.shortcuts);
    let p = theme::palette();
    let screen = ctx.content_rect();
    let width = (screen.width() - 2.0 * space::LG).clamp(280.0, MAX_W);
    let list_h = (screen.height() - CHROME_H).max(120.0);
    let frame = egui::Frame::new()
        .fill(p.bg_panel)
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(radius::MODAL)
        .inner_margin(egui::Margin::same(space::LG as i8));

    let modal = egui::Modal::new(egui::Id::unique("camdeck.shortcut_sheet"))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(width);
            let title = i18n::t(Key::ShortcutSheetTitle);
            ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                node.set_role(egui::accesskit::Role::Dialog);
                node.set_label(title.to_owned());
                node.set_modal();
            });
            heading(ui, title);
            ui.add_space(space::SM);
            if map.single_keys_off() {
                note(ui, i18n::t(Key::ShortcutSheetSingleOff), p.warning);
                ui.add_space(space::SM);
            }
            let mut area = egui::ScrollArea::vertical()
                .id_salt("camdeck.shortcut_sheet.list")
                .max_height(list_h)
                .auto_shrink([false, true]);
            let max_offset = ui.ctx().data(|d| d.get_temp::<f32>(flag(MAX_OFFSET)));
            match (keys.jump, max_offset) {
                (Some(Jump::Top), _) => area = area.vertical_scroll_offset(0.0),
                (Some(Jump::Bottom), Some(max)) => area = area.vertical_scroll_offset(max),
                _ => {}
            }
            let listed = area.show(ui, |ui| {
                ui.scroll_with_delta(egui::vec2(0.0, keys.delta));
                for (cat, entries) in groups(&map) {
                    category(ui, cat, &entries);
                }
            });
            let max = (listed.content_size.y - listed.inner_rect.height()).max(0.0);
            ui.ctx().data_mut(|d| d.insert_temp(flag(MAX_OFFSET), max));
            ui.add_space(space::MD);
            note(ui, i18n::t(Key::ShortcutSheetHint), p.text_muted);
            ui.add_space(space::SM);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                theme::add_button(
                    ui,
                    ButtonKind::Secondary,
                    i18n::t(Key::ShortcutSheetClose),
                    true,
                )
            })
            .inner
        });

    let backdrop_or_esc = modal.should_close();
    let close_button = modal.inner;
    let first = !ctx.data(|d| d.get_temp::<bool>(flag(FOCUSED)).unwrap_or(false));
    if first {
        close_button.request_focus();
        ctx.data_mut(|d| d.insert_temp(flag(FOCUSED), true));
    }
    if close_button.clicked() || backdrop_or_esc {
        close(ctx);
    }
}

/// What the scroll keys ask of the list in one frame.
#[derive(Default)]
struct ScrollKeys {
    /// A relative move in egui's sign: positive moves the content down, so a key that reads
    /// further down gives a negative one.
    delta: f32,
    /// Home or End: the list goes to its first or last rows.
    jump: Option<Jump>,
}

/// Where Home and End send the list.
#[derive(Clone, Copy)]
enum Jump {
    Top,
    Bottom,
}

/// Takes the list's scroll keys out of this frame's input.
fn scroll_keys(ctx: &egui::Context) -> ScrollKeys {
    use egui::Key as K;
    ctx.input_mut(|i| {
        let mut keys = ScrollKeys::default();
        for (key, step) in [
            (K::ArrowDown, -LINE),
            (K::ArrowUp, LINE),
            (K::PageDown, -PAGE),
            (K::PageUp, PAGE),
        ] {
            if i.consume_key(Modifiers::NONE, key) {
                keys.delta += step;
            }
        }
        if i.consume_key(Modifiers::NONE, K::End) {
            keys.jump = Some(Jump::Bottom);
        }
        if i.consume_key(Modifiers::NONE, K::Home) {
            keys.jump = Some(Jump::Top);
        }
        keys
    })
}

fn heading(ui: &mut egui::Ui, title: &str) {
    let resp = ui.label(
        egui::RichText::new(title)
            .font(theme::font_semibold(text::TITLE))
            .color(theme::palette().text),
    );
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_role(egui::accesskit::Role::Heading);
        node.set_level(1);
        node.set_label(title.to_owned());
    });
}

fn note(ui: &mut egui::Ui, s: &str, color: egui::Color32) {
    ui.label(
        egui::RichText::new(s)
            .font(theme::font(text::BODY_SM))
            .color(color),
    );
}

fn category(ui: &mut egui::Ui, cat: Category, entries: &[Entry]) {
    let p = theme::palette();
    ui.add_space(space::SM);
    ui.label(
        egui::RichText::new(i18n::t(cat.label()))
            .font(theme::font(text::BODY_SM))
            .color(p.text_muted)
            .strong(),
    );
    ui.add_space(space::XS);
    for entry in entries {
        row(ui, entry);
    }
}

/// An action's name on the left, its keycaps on the right. The name's accessible label carries
/// the keys too, because the keycaps are drawings.
fn row(ui: &mut egui::Ui, e: &Entry) {
    let p = theme::palette();
    ui.horizontal(|ui| {
        ui.set_min_height(26.0);
        let name = ui.label(
            egui::RichText::new(e.name)
                .font(theme::font(text::BODY))
                .color(p.text),
        );
        let spoken = format!("{}: {}", e.name, e.spoken);
        ui.ctx()
            .accesskit_node_builder(name.id, |node| node.set_label(spoken));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            if e.caps.is_empty() {
                ui.label(
                    egui::RichText::new(i18n::t(Key::ShortcutUnbound))
                        .font(theme::font(text::BODY_SM))
                        .color(p.text_faint),
                );
            }
            for cap in e.caps.iter().rev() {
                theme::kbd_cap(ui, cap, 28.0);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Event, Key as K, accesskit};

    use super::*;
    use crate::actions::Chord;
    use crate::actions::dispatch::{self, KeyState};
    use crate::state::Msg;
    use crate::ui::shell::tests::state_with;

    fn press(key: K, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn release(key: K) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    struct Rig {
        ctx: egui::Context,
        state: AppState,
        keys: KeyState,
        selected: Option<camdeck_core::ids::DeviceId>,
        time: f64,
    }

    impl Rig {
        fn new() -> Rig {
            let ctx = egui::Context::default();
            i18n::install_fonts(&ctx);
            theme::install(&ctx);
            theme::set_mode(theme::ThemeMode::Dark);
            ctx.enable_accesskit();
            Rig {
                ctx,
                state: state_with(&[], false),
                keys: KeyState::default(),
                selected: None,
                time: 0.0,
            }
        }

        /// One frame as the shell runs it: the shortcut dispatcher, then the sheet.
        fn frame(&mut self, events: Vec<Event>) -> (Vec<Msg>, egui::FullOutput) {
            self.time += 0.1;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 560.0),
                )),
                time: Some(self.time),
                events,
                ..egui::RawInput::default()
            };
            let mut msgs = Vec::new();
            let (state, keys, selected) = (&self.state, &mut self.keys, &mut self.selected);
            let mut out = self.ctx.run_ui(input, |ui| {
                let ctx = ui.ctx().clone();
                msgs = dispatch::frame(&ctx, state, keys, selected);
                show(&ctx, state);
            });
            out.textures_delta.clear();
            (msgs, out)
        }

        /// Opens the sheet with the real `?` key and lets it size itself.
        fn open_with_question_mark(&mut self) -> egui::FullOutput {
            self.frame(vec![]);
            self.frame(vec![press(K::Questionmark, Modifiers::SHIFT)]);
            self.frame(vec![release(K::Questionmark)]);
            self.frame(vec![]).1
        }
    }

    fn node<'a>(
        out: &'a egui::FullOutput,
        role: accesskit::Role,
        label: &str,
    ) -> Option<&'a accesskit::Node> {
        let update = out.platform_output.accesskit_update.as_ref()?;
        update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == role && n.label() == Some(label))
            .map(|(_, n)| n)
    }

    fn center(n: &accesskit::Node) -> egui::Pos2 {
        let b = n.bounds().unwrap_or_default();
        egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
    }

    fn click(at: egui::Pos2) -> [Vec<Event>; 3] {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        [
            vec![Event::PointerMoved(at)],
            vec![button(true)],
            vec![button(false)],
        ]
    }

    // ---- the list ----

    #[test]
    fn every_action_is_listed_once_under_its_category() {
        let map = Keymap::default();
        let groups = groups(&map);
        let listed: Vec<ActionId> = groups
            .iter()
            .flat_map(|(_, es)| es.iter().map(|e| e.action))
            .collect();
        assert_eq!(listed.len(), ActionId::ALL.len());
        for a in ActionId::ALL {
            assert_eq!(listed.iter().filter(|x| **x == a).count(), 1, "{a:?}");
        }
        for (cat, entries) in &groups {
            assert!(entries.iter().all(|e| e.action.category() == *cat));
        }
    }

    #[test]
    fn the_sheet_shows_the_keys_as_bound_now() {
        let mut map = Keymap::default();
        map.bind(ActionId::Snapshot, Chord::ctrl(K::J));
        map.unbind(ActionId::Eco);
        let groups = groups(&map);
        let entry = |a: ActionId| {
            groups
                .iter()
                .flat_map(|(_, es)| es)
                .find(|e| e.action == a)
                .expect("listed")
        };
        assert_eq!(entry(ActionId::Snapshot).caps, [Chord::ctrl(K::J).label()]);
        assert!(entry(ActionId::Eco).caps.is_empty());
        assert_eq!(
            entry(ActionId::Eco).spoken,
            i18n::t(Key::ShortcutUnbound),
            "an unbound action says so"
        );
        assert_eq!(
            entry(ActionId::ShowShortcuts).caps,
            [Chord::key(K::Questionmark).label()]
        );
    }

    // ---- the overlay ----

    #[test]
    fn question_mark_opens_a_dialog_named_by_its_title() {
        let mut rig = Rig::new();
        assert!(!is_open(&rig.ctx));
        let out = rig.open_with_question_mark();
        assert!(is_open(&rig.ctx));
        let title = i18n::t(Key::ShortcutSheetTitle);
        assert!(
            node(&out, accesskit::Role::Dialog, title).is_some(),
            "a modal dialog named {title:?}"
        );
        assert!(
            node(&out, accesskit::Role::Heading, title).is_some(),
            "and a heading with the same name"
        );
    }

    #[test]
    fn a_closed_sheet_draws_nothing() {
        let mut rig = Rig::new();
        rig.frame(vec![]);
        let out = rig.frame(vec![]).1;
        assert!(
            node(
                &out,
                accesskit::Role::Dialog,
                i18n::t(Key::ShortcutSheetTitle)
            )
            .is_none()
        );
    }

    #[test]
    fn rows_are_read_with_their_keys() {
        let mut rig = Rig::new();
        let out = rig.open_with_question_mark();
        let a = ActionId::ShowShortcuts;
        let spoken = format!(
            "{}: {}",
            i18n::t(a.label()),
            keys_text(Keymap::default().chords(a))
        );
        assert!(
            node(&out, accesskit::Role::Label, &spoken).is_some(),
            "a row named {spoken:?}"
        );
    }

    #[test]
    fn esc_closes_the_sheet() {
        let mut rig = Rig::new();
        rig.open_with_question_mark();
        rig.frame(vec![press(K::Escape, Modifiers::NONE)]);
        rig.frame(vec![release(K::Escape)]);
        assert!(!is_open(&rig.ctx));
    }

    #[test]
    fn the_close_button_is_at_least_32_px_tall_and_closes_the_sheet() {
        let mut rig = Rig::new();
        let out = rig.open_with_question_mark();
        let close_text = i18n::t(Key::ShortcutSheetClose);
        let button = node(&out, accesskit::Role::Button, close_text).expect("a Close button");
        let b = button.bounds().unwrap_or_default();
        assert!(b.y1 - b.y0 >= 32.0, "height {}", b.y1 - b.y0);
        let at = center(button);
        for events in click(at) {
            rig.frame(events);
        }
        assert!(!is_open(&rig.ctx));
    }

    #[test]
    fn the_close_button_has_the_focus_so_enter_closes_the_sheet() {
        let mut rig = Rig::new();
        rig.open_with_question_mark();
        rig.frame(vec![press(K::Enter, Modifiers::NONE)]);
        rig.frame(vec![release(K::Enter)]);
        rig.frame(vec![]);
        assert!(!is_open(&rig.ctx));
    }

    #[test]
    fn other_shortcuts_stay_quiet_while_the_sheet_is_open() {
        let mut rig = Rig::new();
        rig.open_with_question_mark();
        let (msgs, _) = rig.frame(vec![press(K::Comma, Modifiers::COMMAND)]);
        assert!(msgs.is_empty(), "{msgs:?}");
        rig.frame(vec![release(K::Comma)]);
        rig.frame(vec![press(K::Escape, Modifiers::NONE)]);
        rig.frame(vec![release(K::Escape)]);
        let (msgs, _) = rig.frame(vec![press(K::Comma, Modifiers::COMMAND)]);
        assert!(
            matches!(msgs.as_slice(), [Msg::OpenSettings]),
            "closed again: {msgs:?}"
        );
    }

    #[test]
    fn the_scroll_keys_move_the_list() {
        let mut rig = Rig::new();
        let out = rig.open_with_question_mark();
        let last = ActionId::ALL
            .into_iter()
            .rfind(|a| a.category() == Category::App)
            .expect("an app action");
        let spoken = |out: &egui::FullOutput| {
            let label = format!(
                "{}: {}",
                i18n::t(last.label()),
                keys_text(Keymap::default().chords(last))
            );
            node(out, accesskit::Role::Label, &label)
                .map(|n| n.bounds().unwrap_or_default().y0)
                .expect("the row")
        };
        let before = spoken(&out);
        rig.frame(vec![press(K::End, Modifiers::NONE)]);
        rig.frame(vec![release(K::End)]);
        let after_end = spoken(&rig.frame(vec![]).1);
        assert!(
            after_end < before,
            "End shows the last rows: {after_end} < {before}"
        );
        rig.frame(vec![press(K::Home, Modifiers::NONE)]);
        rig.frame(vec![release(K::Home)]);
        let after_home = spoken(&rig.frame(vec![]).1);
        assert!(
            (after_home - before).abs() < 1.0,
            "Home goes back to the top: {after_home} vs {before}"
        );
    }

    #[test]
    fn with_single_keys_off_the_sheet_says_so_but_still_opens_on_question_mark() {
        let mut rig = Rig::new();
        rig.state.settings.shortcuts.single_keys_off = true;
        let out = rig.open_with_question_mark();
        assert!(is_open(&rig.ctx), "the help key is exempt");
        let off = i18n::t(Key::ShortcutSheetSingleOff);
        let update = out.platform_output.accesskit_update.as_ref().expect("tree");
        assert!(
            update
                .nodes
                .iter()
                .any(|(_, n)| n.label() == Some(off) || n.value() == Some(off)),
            "the note about single keys being off"
        );
    }
}
