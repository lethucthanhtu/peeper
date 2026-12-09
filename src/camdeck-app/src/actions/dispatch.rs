//! Runs actions. [`run`] maps an action to messages and is pure, so the keyboard now and the
//! palette, hover actions and gamepad later share it. [`frame`] reads the keyboard each frame.
//!
//! Held actions keep their older home and only take their keys from the keymap: PTZ is driven by
//! `ui::ptz` and talk by `ui::talk` (both read [`Keymap::is_held`]). Every press action, Search and
//! Eco included, fires here.

use eframe::egui;

use camdeck_config::model::{Grid, ShortcutsConfig};
use camdeck_core::ids::DeviceId;

use super::{ActionId, Chord, Keymap, Trigger, single_key};
use crate::gamepad::mapping::Action as PadAction;
use crate::state::{AppState, Msg};
use crate::ui::audio::MoreMenu;
use crate::ui::pad;

/// What [`run`] reads.
pub struct View<'a> {
    pub state: &'a AppState,
    /// The selected tile.
    pub selected: Option<&'a DeviceId>,
    /// The More menu of the camera the actions go to, with its id. A camera action (quick
    /// control, preset schedule, device sheet) only reaches a camera whose menu offers it.
    pub menu: Option<&'a (DeviceId, MoreMenu)>,
}

/// What an action does.
#[derive(Debug, Default)]
pub struct Out {
    pub msgs: Vec<Msg>,
    /// The new selected tile.
    pub select: Option<DeviceId>,
    /// Open the camera list with the cursor in its search.
    pub search: bool,
    /// Open the keyboard shortcut sheet.
    pub sheet: bool,
}

/// The messages and UI changes of one action. An action whose target is missing does nothing.
/// Held actions (talk, PTZ) do nothing here: [`frame`] reports a held talk key and `ui::ptz`
/// reads the held PTZ keys.
pub fn run(a: ActionId, v: &View<'_>) -> Out {
    let state = v.state;
    let target = pad::current(state, v.selected);
    let mut out = Out::default();
    let pad_action = |p: PadAction, out: &mut Out| {
        let view = pad::View {
            state,
            selected: v.selected,
            menu: None,
            presets: false,
            modal: false,
            dt: 0.0,
            saved: &state.settings.gamepad,
        };
        let mut po = pad::Out::default();
        pad::action(p, &view, target.as_ref(), &mut po);
        out.msgs.extend(po.msgs);
        out.select = po.select;
    };
    match a {
        ActionId::Fullscreen => pad_action(PadAction::Fullscreen, &mut out),
        ActionId::Snapshot => pad_action(PadAction::Snapshot, &mut out),
        ActionId::Mute => pad_action(PadAction::Audio, &mut out),
        ActionId::FocusNext | ActionId::FocusPrev => {
            let slots = state.page_slots();
            match &target {
                Some((from, _)) => {
                    if let Some(to) = pad::cycle(slots, *from, a == ActionId::FocusNext) {
                        out.select = slots[to].clone();
                        if state.fullscreen.is_some() {
                            out.msgs.push(Msg::ToggleFullscreen(to));
                        }
                    }
                }
                None => out.select = pad::first(slots).map(|(_, id)| id),
            }
        }
        ActionId::Search => out.search = true,
        ActionId::Notifications => out.msgs.push(Msg::ToggleNotificationCenter),
        ActionId::Layout1 => out.msgs.push(Msg::SetGrid(Grid::G1)),
        ActionId::Layout4 => out.msgs.push(Msg::SetGrid(Grid::G4)),
        ActionId::Layout9 => out.msgs.push(Msg::SetGrid(Grid::G9)),
        ActionId::Layout16 => out.msgs.push(Msg::SetGrid(Grid::G16)),
        ActionId::Record => {
            if let Some((_, id)) = target {
                out.msgs.push(Msg::ToggleRecord(id));
            }
        }
        ActionId::Talk
        | ActionId::PtzUp
        | ActionId::PtzDown
        | ActionId::PtzLeft
        | ActionId::PtzRight
        | ActionId::PtzZoomIn
        | ActionId::PtzZoomOut => {}
        ActionId::Eco => out.msgs.push(Msg::SetEco(!state.settings.eco)),
        ActionId::Settings => out.msgs.push(Msg::OpenSettings),
        ActionId::ShowShortcuts => out.sheet = true,
        ActionId::QuickPrivacy
        | ActionId::QuickTracking
        | ActionId::QuickAlarmLight
        | ActionId::QuickImageFlip
        | ActionId::QuickStatusLed
        | ActionId::QuickSiren
        | ActionId::PresetSchedule
        | ActionId::DeviceSheet => {
            if let (Some((_, id)), Some((of, menu))) = (target, v.menu)
                && id == *of
            {
                out.msgs.extend(on_camera(a, state, &id, menu));
            }
        }
    }
    out
}

/// The messages of a pinnable action on camera `id`, whose More menu is `menu`: what a pinned
/// hover-bar button and a shortcut both send. An action the menu does not offer (a siren on a
/// camera without one) sends nothing. A quick control flips from its last known state (off when not
/// read yet; the bar keeps re-reading it while unknown). Turning the siren on only asks for
/// confirmation, as in the More menu.
pub fn on_camera(a: ActionId, state: &AppState, id: &DeviceId, menu: &MoreMenu) -> Vec<Msg> {
    use crate::maintenance::MaintMsg;
    use crate::quick::QuickMsg;
    if !crate::ui::pins::offered(a, menu) {
        return Vec::new();
    }
    if let Some(c) = a.quick_control() {
        let on = state.quick.get(id, c).unwrap_or(false);
        return vec![Msg::Quick(QuickMsg::Set(id.clone(), c, !on))];
    }
    match a {
        ActionId::Mute => vec![Msg::ToggleAudio(id.clone())],
        ActionId::PresetSchedule => vec![Msg::OpenPresetSchedule(id.clone())],
        ActionId::DeviceSheet => vec![Msg::Maint(MaintMsg::Open(id.clone()))],
        _ => Vec::new(),
    }
}

/// The keyboard side, kept in `UiState`.
#[derive(Default)]
pub struct KeyState {
    /// The keymap and the config it was built from.
    keymap: Option<(ShortcutsConfig, Keymap)>,
    /// The camera a held talk key talks to this frame. `ui::talk` merges it with the mic
    /// buttons and sends the `TalkHold` change.
    pub talk: Option<DeviceId>,
    /// Search fired this frame: the shell opens the camera list and focuses its search.
    pub search: bool,
    /// A key went down this frame, whether or not a shortcut took it. Fullscreen wakes on it.
    pub activity: bool,
    /// The More menu of the camera shortcuts act on, set by the grid each frame.
    pub menu: Option<(DeviceId, MoreMenu)>,
}

impl KeyState {
    /// The keymap of `saved`, rebuilt only when the config changes.
    pub fn keymap(&mut self, saved: &ShortcutsConfig) -> &Keymap {
        if self.keymap.as_ref().map(|(s, _)| s) != Some(saved) {
            self.keymap = None;
        }
        &self
            .keymap
            .get_or_insert_with(|| (saved.clone(), Keymap::from_config_logged(saved)))
            .1
    }
}

/// Whether no dialog, playback or picture covers the main window.
fn main_window_free(state: &AppState) -> bool {
    state.dialogs.open.is_none()
        && state.playback.is_none()
        && state.notifications.viewing_picture.is_none()
}

/// Whether held shortcuts (talk, PTZ) may act now: no widget has the keyboard, no popup is open,
/// and no dialog, playback or picture covers the main window.
pub fn gate_open(ctx: &egui::Context, state: &AppState) -> bool {
    !ctx.egui_wants_keyboard_input()
        && !egui::Popup::is_any_open(ctx)
        && main_window_free(state)
        && !crate::ui::shortcut_sheet::is_open(ctx)
}

/// Whether press shortcuts may act now. As [`gate_open`], except that an open menu popup (the
/// camera picker of an empty tile, a tile's More menu) does not block them: the menu holds no
/// text field, and it keeps its own keys ([`MENU_KEYS`]). A text field still wins, in a popup too.
fn press_gate_open(ctx: &egui::Context, state: &AppState, popup: bool) -> bool {
    main_window_free(state)
        && !crate::ui::shortcut_sheet::is_open(ctx)
        && !ctx.text_edit_focused()
        && (popup || !ctx.egui_wants_keyboard_input())
}

/// The keys an open menu uses to move, pick and close; a shortcut bound to one waits until the
/// menu is closed.
const MENU_KEYS: [egui::Key; 10] = [
    egui::Key::ArrowUp,
    egui::Key::ArrowDown,
    egui::Key::ArrowLeft,
    egui::Key::ArrowRight,
    egui::Key::Enter,
    egui::Key::Space,
    egui::Key::Tab,
    egui::Key::Escape,
    egui::Key::Home,
    egui::Key::End,
];

/// Actions [`frame`] fires on a key press. Held ones have their own handler.
fn fired_here(a: ActionId) -> bool {
    a.trigger() == Trigger::Press
}

/// Takes the key presses bound to an action out of `events`, in order. Repeats are left alone.
pub fn take_presses(events: &mut Vec<egui::Event>, keymap: &Keymap) -> Vec<ActionId> {
    take_presses_except(events, keymap, &[])
}

/// As [`take_presses`], but presses of the `kept` keys stay in `events` for the widgets.
fn take_presses_except(
    events: &mut Vec<egui::Event>,
    keymap: &Keymap,
    kept: &[egui::Key],
) -> Vec<ActionId> {
    let mut fired = Vec::new();
    events.retain(|ev| {
        let egui::Event::Key {
            key,
            pressed: true,
            repeat,
            modifiers,
            ..
        } = ev
        else {
            return true;
        };
        if kept.contains(key) {
            return true;
        }
        let chord = Chord::from_event(*key, *modifiers);
        match keymap.action_for(chord) {
            // A single-key shortcut that is switched off leaves the key to the widgets.
            Some(a)
                if fired_here(a)
                    && single_key::fires(chord, a, false, keymap.single_keys_off()) =>
            {
                if !repeat {
                    fired.push(a);
                }
                false
            }
            _ => true,
        }
    });
    fired
}

/// One frame of keyboard shortcuts. Returns the messages; selection changes go to `selected`,
/// the held talk target to `keys.talk`, a fired Search to `keys.search`, and any key press to
/// `keys.activity`.
pub fn frame(
    ctx: &egui::Context,
    state: &AppState,
    keys: &mut KeyState,
    selected: &mut Option<DeviceId>,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    keys.talk = None;
    keys.search = false;
    keys.activity = ctx.input(|i| {
        i.events
            .iter()
            .any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
    });
    let popup = egui::Popup::is_any_open(ctx);
    if !press_gate_open(ctx, state, popup) {
        return msgs;
    }
    let keymap = keys.keymap(&state.settings.shortcuts).clone();
    let kept: &[egui::Key] = if popup { &MENU_KEYS } else { &[] };
    let fired = ctx.input_mut(|i| take_presses_except(&mut i.events, &keymap, kept));
    if popup && !fired.is_empty() {
        // The shortcut acted on the main window; the menu it was pressed over has done its job.
        egui::Popup::close_all(ctx);
    }
    for a in fired {
        let out = run(
            a,
            &View {
                state,
                selected: selected.as_ref(),
                menu: keys.menu.as_ref(),
            },
        );
        msgs.extend(out.msgs);
        keys.search |= out.search;
        if out.sheet {
            crate::ui::shortcut_sheet::open(ctx);
        }
        if let Some(id) = out.select {
            *selected = Some(id);
        }
    }
    if !gate_open(ctx, state) {
        return msgs;
    }
    let held = ctx.input(|i| keymap.is_held(ActionId::Talk, i.modifiers, |k| i.key_down(k)));
    if held {
        keys.talk = pad::current(state, selected.as_ref()).map(|(_, id)| id);
    }
    msgs
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use egui::{Key, Modifiers};

    use super::*;
    use crate::state::Dialog;
    use crate::ui::shell::tests::{Driver, state_with};

    fn press(key: Key, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn release(key: Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn two() -> (DeviceId, DeviceId, AppState) {
        let (a, b) = (DeviceId::lan("cam-1"), DeviceId::lan("cam-2"));
        let st = state_with(&[(&a, "Front"), (&b, "Back")], false);
        (a, b, st)
    }

    #[test]
    fn each_action_sends_its_message() {
        let (a, b, mut st) = two();
        let v = |st: &AppState, sel: Option<&DeviceId>, act| {
            run(
                act,
                &View {
                    state: st,
                    selected: sel,
                    menu: None,
                },
            )
        };
        let out = v(&st, Some(&b), ActionId::Snapshot);
        assert!(matches!(out.msgs.as_slice(), [Msg::Snapshot(id)] if *id == b));
        let out = v(&st, Some(&a), ActionId::Record);
        assert!(matches!(out.msgs.as_slice(), [Msg::ToggleRecord(id)] if *id == a));
        let out = v(&st, Some(&a), ActionId::Mute);
        assert!(matches!(out.msgs.as_slice(), [Msg::ToggleAudio(id)] if *id == a));
        let out = v(&st, Some(&b), ActionId::Fullscreen);
        assert!(matches!(out.msgs.as_slice(), [Msg::ToggleFullscreen(1)]));
        let out = v(&st, None, ActionId::Layout16);
        assert!(matches!(out.msgs.as_slice(), [Msg::SetGrid(Grid::G16)]));
        let out = v(&st, None, ActionId::Layout1);
        assert!(matches!(out.msgs.as_slice(), [Msg::SetGrid(Grid::G1)]));
        let out = v(&st, None, ActionId::Settings);
        assert!(matches!(out.msgs.as_slice(), [Msg::OpenSettings]));
        let out = v(&st, None, ActionId::Notifications);
        assert!(matches!(
            out.msgs.as_slice(),
            [Msg::ToggleNotificationCenter]
        ));
        st.settings.eco = true;
        let out = v(&st, None, ActionId::Eco);
        assert!(matches!(out.msgs.as_slice(), [Msg::SetEco(false)]));
        assert!(v(&st, None, ActionId::Search).search);
    }

    #[test]
    fn camera_actions_reach_the_selected_camera() {
        use camdeck_core::caps::QuickControl;

        use crate::maintenance::MaintMsg;
        use crate::quick::QuickMsg;
        let (a, b, mut st) = two();
        let menu = (b.clone(), every_camera_action());
        let v = |st: &AppState, act| {
            run(
                act,
                &View {
                    state: st,
                    selected: Some(&b),
                    menu: Some(&menu),
                },
            )
        };
        let out = v(&st, ActionId::QuickPrivacy);
        assert!(matches!(
            out.msgs.as_slice(),
            [Msg::Quick(QuickMsg::Set(id, QuickControl::Privacy, true))] if *id == b
        ));
        // A control known to be on turns off.
        st.quick
            .update(QuickMsg::Read(b.clone(), QuickControl::Privacy, Some(true)));
        let out = v(&st, ActionId::QuickPrivacy);
        assert!(matches!(
            out.msgs.as_slice(),
            [Msg::Quick(QuickMsg::Set(_, QuickControl::Privacy, false))]
        ));
        let out = v(&st, ActionId::QuickSiren);
        assert!(matches!(
            out.msgs.as_slice(),
            [Msg::Quick(QuickMsg::Set(_, QuickControl::Siren, true))]
        ));
        let out = v(&st, ActionId::PresetSchedule);
        assert!(matches!(out.msgs.as_slice(), [Msg::OpenPresetSchedule(id)] if *id == b));
        let out = v(&st, ActionId::DeviceSheet);
        assert!(matches!(out.msgs.as_slice(), [Msg::Maint(MaintMsg::Open(id))] if *id == b));
        // No camera: nothing happens.
        let empty = state_with(&[], false);
        let out = run(
            ActionId::DeviceSheet,
            &View {
                state: &empty,
                selected: None,
                menu: None,
            },
        );
        assert!(out.msgs.is_empty());
        assert!(matches!(
            on_camera(ActionId::Mute, &st, &a, &menu.1).as_slice(),
            [Msg::ToggleAudio(id)] if *id == a
        ));
    }

    /// A More menu that offers every pinnable action.
    fn every_camera_action() -> MoreMenu {
        MoreMenu {
            quick: camdeck_core::caps::QuickControl::ALL.to_vec(),
            device: true,
            preset_schedule: true,
            ..MoreMenu::audio(crate::ui::audio::TileAudio::Ready)
        }
    }

    #[test]
    fn camera_actions_skip_a_camera_whose_menu_does_not_offer_them() {
        use camdeck_core::caps::QuickControl;

        use crate::quick::QuickMsg;
        let (_, b, st) = two();
        // A camera with privacy only: no siren, preset schedule, device sheet or audio.
        let bare = (
            b.clone(),
            MoreMenu {
                quick: vec![QuickControl::Privacy],
                ..MoreMenu::default()
            },
        );
        let view = View {
            state: &st,
            selected: Some(&b),
            menu: Some(&bare),
        };
        for a in [
            ActionId::QuickSiren,
            ActionId::QuickTracking,
            ActionId::PresetSchedule,
            ActionId::DeviceSheet,
        ] {
            assert!(run(a, &view).msgs.is_empty(), "{a:?}");
            assert!(on_camera(a, &st, &b, &bare.1).is_empty(), "{a:?}");
        }
        assert!(on_camera(ActionId::Mute, &st, &b, &bare.1).is_empty());
        assert!(matches!(
            run(ActionId::QuickPrivacy, &view).msgs.as_slice(),
            [Msg::Quick(QuickMsg::Set(_, QuickControl::Privacy, true))]
        ));
        // A menu of another camera (selection moved this frame) offers nothing here.
        let other = (DeviceId::lan("cam-9"), every_camera_action());
        let view = View {
            menu: Some(&other),
            ..view
        };
        assert!(run(ActionId::QuickPrivacy, &view).msgs.is_empty());
        // No menu known: nothing.
        let view = View { menu: None, ..view };
        assert!(run(ActionId::DeviceSheet, &view).msgs.is_empty());
    }

    #[test]
    fn camera_actions_without_a_focused_camera_do_nothing() {
        let (_, _, st) = two();
        let view = View {
            state: &st,
            selected: None,
            menu: None,
        };
        for a in [
            ActionId::Snapshot,
            ActionId::Record,
            ActionId::Mute,
            ActionId::Talk,
        ] {
            assert!(run(a, &view).msgs.is_empty(), "{a:?}");
        }
    }

    #[test]
    fn focus_next_and_prev_wrap_and_move_the_fullscreen() {
        let (a, b, mut st) = two();
        fn view<'a>(st: &'a AppState, sel: Option<&'a DeviceId>) -> View<'a> {
            View {
                state: st,
                selected: sel,
                menu: None,
            }
        }
        let out = run(ActionId::FocusNext, &view(&st, None));
        assert_eq!(
            out.select.as_ref(),
            Some(&a),
            "nothing selected picks the first"
        );
        let out = run(ActionId::FocusNext, &view(&st, Some(&b)));
        assert_eq!(out.select.as_ref(), Some(&a), "wraps");
        assert!(out.msgs.is_empty());
        let out = run(ActionId::FocusPrev, &view(&st, Some(&a)));
        assert_eq!(out.select.as_ref(), Some(&b));
        st.fullscreen = Some(0);
        let out = run(ActionId::FocusNext, &view(&st, None));
        assert!(matches!(out.msgs.as_slice(), [Msg::ToggleFullscreen(1)]));
        assert_eq!(out.select.as_ref(), Some(&b));
    }

    #[test]
    fn presses_match_modifiers_exactly_and_skip_repeats_and_held_actions() {
        let map = Keymap::default();
        let mut events = vec![
            press(Key::S, Modifiers::NONE),
            press(Key::S, Modifiers::SHIFT),
            press(Key::Comma, Modifiers::COMMAND),
            press(Key::E, Modifiers::COMMAND),
            press(Key::ArrowUp, Modifiers::NONE),
            egui::Event::Key {
                key: Key::R,
                physical_key: None,
                pressed: true,
                repeat: true,
                modifiers: Modifiers::NONE,
            },
        ];
        let fired = take_presses(&mut events, &map);
        assert_eq!(
            fired,
            vec![ActionId::Snapshot, ActionId::Settings, ActionId::Eco]
        );
        // Shift+S and ArrowUp (PTZ) stay; the R repeat is swallowed.
        assert_eq!(events.len(), 2, "{events:?}");
    }

    /// Runs `frame` on the driver and collects the messages and the selection.
    struct Rig {
        d: Driver,
        keys: RefCell<KeyState>,
        sel: RefCell<Option<DeviceId>>,
        got: RefCell<Vec<Msg>>,
        /// Keeps a menu popup open each frame, as an open camera picker does.
        popup: std::cell::Cell<bool>,
    }

    impl Rig {
        fn new() -> Rig {
            Rig {
                d: Driver::default(),
                keys: RefCell::default(),
                sel: RefCell::default(),
                got: RefCell::default(),
                popup: std::cell::Cell::new(false),
            }
        }

        fn step(&self, st: &AppState, events: Vec<egui::Event>, text: Option<&RefCell<String>>) {
            let mut run = |ui: &mut egui::Ui| {
                if self.popup.get() {
                    egui::Popup::open_id(ui.ctx(), egui::Id::unique("rig menu"));
                }
                if let Some(t) = text {
                    let r = ui.text_edit_singleline(&mut *t.borrow_mut());
                    r.request_focus();
                }
                let msgs = frame(
                    ui.ctx(),
                    st,
                    &mut self.keys.borrow_mut(),
                    &mut self.sel.borrow_mut(),
                );
                self.got.borrow_mut().extend(msgs);
            };
            self.d.frame(events, &mut run);
        }
    }

    #[test]
    fn frame_fires_the_bound_action() {
        let (a, _, st) = two();
        let rig = Rig::new();
        *rig.sel.borrow_mut() = Some(a.clone());
        rig.step(&st, vec![], None);
        rig.step(&st, vec![press(Key::S, Modifiers::NONE)], None);
        assert!(
            matches!(rig.got.borrow().as_slice(), [Msg::Snapshot(id)] if *id == a),
            "{:?}",
            rig.got.borrow()
        );
    }

    #[test]
    fn frame_stays_quiet_while_a_text_field_has_focus_or_a_dialog_is_open() {
        let (a, _, mut st) = two();
        let rig = Rig::new();
        *rig.sel.borrow_mut() = Some(a.clone());
        let text = RefCell::new(String::new());
        rig.step(&st, vec![], Some(&text));
        rig.step(&st, vec![], Some(&text));
        rig.step(&st, vec![press(Key::S, Modifiers::NONE)], Some(&text));
        assert!(rig.got.borrow().is_empty(), "{:?}", rig.got.borrow());

        let rig = Rig::new();
        *rig.sel.borrow_mut() = Some(a);
        st.dialogs.open = Some(Dialog::About);
        rig.step(&st, vec![press(Key::S, Modifiers::NONE)], None);
        rig.step(&st, vec![press(Key::Num4, Modifiers::NONE)], None);
        assert!(rig.got.borrow().is_empty(), "{:?}", rig.got.borrow());
    }

    #[test]
    fn an_open_menu_lets_shortcuts_through_but_keeps_its_keys_and_yields_to_text() {
        let (a, _, st) = two();
        let rig = Rig::new();
        rig.popup.set(true);
        *rig.sel.borrow_mut() = Some(a.clone());
        rig.step(&st, vec![], None);
        rig.step(&st, vec![press(Key::S, Modifiers::NONE)], None);
        assert!(
            matches!(rig.got.borrow().as_slice(), [Msg::Snapshot(id)] if *id == a),
            "S snaps over an open menu: {:?}",
            rig.got.borrow()
        );

        // The menu keeps its own keys, even when the user bound a press action to one of them.
        let (a, _, mut st) = two();
        st.settings.shortcuts = {
            let mut map = Keymap::default();
            map.bind(ActionId::Snapshot, Chord::ctrl(Key::ArrowUp));
            map.bind(ActionId::Talk, Chord::key(Key::Space));
            map.to_config(&Default::default())
        };
        let rig = Rig::new();
        rig.popup.set(true);
        *rig.sel.borrow_mut() = Some(a.clone());
        rig.step(&st, vec![], None);
        rig.step(&st, vec![press(Key::ArrowUp, Modifiers::CTRL)], None);
        assert!(
            rig.got.borrow().is_empty(),
            "Ctrl+Up stays with the menu: {:?}",
            rig.got.borrow()
        );
        // Held actions stay off while a menu is open: Space picks, it does not talk.
        rig.step(&st, vec![press(Key::Space, Modifiers::NONE)], None);
        assert_eq!(
            rig.keys.borrow().talk,
            None,
            "Space over a menu does not talk"
        );

        // A text field inside the popup still owns the keys.
        let rig = Rig::new();
        rig.popup.set(true);
        *rig.sel.borrow_mut() = Some(a);
        let text = RefCell::new(String::new());
        rig.step(&st, vec![], Some(&text));
        rig.step(&st, vec![], Some(&text));
        rig.step(&st, vec![press(Key::S, Modifiers::NONE)], Some(&text));
        assert!(rig.got.borrow().is_empty(), "{:?}", rig.got.borrow());
    }

    #[test]
    fn take_presses_except_leaves_the_kept_keys() {
        let mut map = Keymap::default();
        map.bind(ActionId::Snapshot, Chord::ctrl(Key::Home));
        let events = || {
            vec![
                press(Key::Home, Modifiers::CTRL),
                press(Key::N, Modifiers::NONE),
            ]
        };
        let mut kept = events();
        let fired = take_presses_except(&mut kept, &map, &MENU_KEYS);
        assert_eq!(fired, vec![ActionId::Notifications]);
        assert_eq!(kept.len(), 1, "Ctrl+Home stays for the menu: {kept:?}");

        // Without kept keys the same chord fires, so the filter above is what kept it.
        let mut all = events();
        let fired = take_presses_except(&mut all, &map, &[]);
        assert_eq!(fired, vec![ActionId::Snapshot, ActionId::Notifications]);
        assert!(all.is_empty(), "{all:?}");
    }

    #[test]
    fn a_held_talk_key_talks_until_let_go_or_a_dialog_opens() {
        let (a, _, mut st) = two();
        st.settings.shortcuts = {
            let mut map = Keymap::default();
            map.bind(ActionId::Talk, Chord::key(Key::T));
            map.to_config(&Default::default())
        };
        let rig = Rig::new();
        *rig.sel.borrow_mut() = Some(a.clone());
        rig.step(&st, vec![press(Key::T, Modifiers::NONE)], None);
        assert_eq!(rig.keys.borrow().talk.as_ref(), Some(&a));
        rig.step(&st, vec![], None);
        assert_eq!(rig.keys.borrow().talk.as_ref(), Some(&a), "still held");
        rig.step(&st, vec![release(Key::T)], None);
        assert_eq!(rig.keys.borrow().talk, None);

        rig.step(&st, vec![press(Key::T, Modifiers::NONE)], None);
        st.dialogs.open = Some(Dialog::About);
        rig.step(&st, vec![], None);
        assert_eq!(rig.keys.borrow().talk, None);
        assert!(rig.got.borrow().is_empty(), "{:?}", rig.got.borrow());
    }

    fn eco_state(rebind: impl FnOnce(&mut Keymap)) -> AppState {
        let (_, _, mut st) = two();
        let mut map = Keymap::default();
        rebind(&mut map);
        st.settings.shortcuts = map.to_config(&Default::default());
        st
    }

    #[test]
    fn eco_and_search_follow_the_keymap_with_exact_modifiers() {
        let st = eco_state(|m| {
            m.bind(ActionId::Eco, Chord::key(Key::E));
            let ctrl_shift_e = Chord {
                ctrl: true,
                shift: true,
                ..Chord::key(Key::E)
            };
            m.bind(ActionId::Snapshot, ctrl_shift_e);
            m.bind(ActionId::Search, Chord::key(Key::F2));
        });
        let rig = Rig::new();
        rig.step(&st, vec![], None);
        // egui turns a press of a key that is already down into a repeat, so let go in between.
        rig.step(&st, vec![press(Key::E, Modifiers::SHIFT)], None);
        rig.step(&st, vec![release(Key::E)], None);
        rig.step(
            &st,
            vec![press(Key::E, Modifiers::COMMAND | Modifiers::SHIFT)],
            None,
        );
        rig.step(&st, vec![release(Key::E)], None);
        let eco = |rig: &Rig| {
            rig.got
                .borrow()
                .iter()
                .filter(|m| matches!(m, Msg::SetEco(_)))
                .count()
        };
        assert_eq!(eco(&rig), 0, "{:?}", rig.got.borrow());
        assert!(!rig.keys.borrow().search);
        rig.step(&st, vec![press(Key::E, Modifiers::NONE)], None);
        assert_eq!(eco(&rig), 1, "{:?}", rig.got.borrow());
        rig.step(&st, vec![release(Key::E)], None);
        rig.step(&st, vec![press(Key::F2, Modifiers::NONE)], None);
        assert!(rig.keys.borrow().search);
        rig.step(&st, vec![], None);
        assert!(!rig.keys.borrow().search, "search is per frame");
    }

    #[test]
    fn a_held_eco_chord_toggles_once() {
        let st = eco_state(|m| {
            m.bind(ActionId::Eco, Chord::key(Key::E));
        });
        let rig = Rig::new();
        let repeat = egui::Event::Key {
            key: Key::E,
            physical_key: None,
            pressed: true,
            repeat: true,
            modifiers: Modifiers::NONE,
        };
        rig.step(&st, vec![], None);
        rig.step(&st, vec![press(Key::E, Modifiers::NONE)], None);
        for _ in 0..3 {
            rig.step(&st, vec![repeat.clone()], None);
        }
        let n = rig
            .got
            .borrow()
            .iter()
            .filter(|m| matches!(m, Msg::SetEco(_)))
            .count();
        assert_eq!(n, 1, "{:?}", rig.got.borrow());
    }

    #[test]
    fn any_key_press_is_recorded_even_when_a_shortcut_or_the_gate_took_it() {
        let (a, _, mut st) = two();
        let rig = Rig::new();
        *rig.sel.borrow_mut() = Some(a);
        rig.step(&st, vec![], None);
        assert!(!rig.keys.borrow().activity);
        rig.step(&st, vec![press(Key::S, Modifiers::NONE)], None);
        assert!(rig.keys.borrow().activity, "a shortcut press");
        rig.step(&st, vec![release(Key::S)], None);
        assert!(!rig.keys.borrow().activity, "a release is not a press");
        rig.step(&st, vec![press(Key::Q, Modifiers::NONE)], None);
        assert!(rig.keys.borrow().activity, "an unbound press");
        st.dialogs.open = Some(Dialog::About);
        rig.step(&st, vec![press(Key::Q, Modifiers::NONE)], None);
        assert!(rig.keys.borrow().activity, "behind a dialog");
    }

    fn single_keys_off_state() -> (DeviceId, AppState) {
        let (a, _, mut st) = two();
        st.settings.shortcuts.single_keys_off = true;
        (a, st)
    }

    #[test]
    fn with_single_keys_off_letters_and_digits_are_left_alone_but_other_chords_fire() {
        let (a, st) = single_keys_off_state();
        let rig = Rig::new();
        *rig.sel.borrow_mut() = Some(a);
        rig.step(&st, vec![], None);
        rig.step(&st, vec![press(Key::S, Modifiers::NONE)], None);
        rig.step(&st, vec![release(Key::S)], None);
        rig.step(&st, vec![press(Key::Num4, Modifiers::NONE)], None);
        assert!(rig.got.borrow().is_empty(), "{:?}", rig.got.borrow());
        // Ctrl+, (Settings) has a modifier, so it still fires.
        rig.step(&st, vec![press(Key::Comma, Modifiers::COMMAND)], None);
        assert!(
            matches!(rig.got.borrow().as_slice(), [Msg::OpenSettings]),
            "{:?}",
            rig.got.borrow()
        );
    }

    #[test]
    fn with_single_keys_off_the_pressed_key_stays_in_the_event_list() {
        let keymap = Keymap::from_config(&single_keys_off_state().1.settings.shortcuts);
        let mut events = vec![press(Key::S, Modifiers::NONE)];
        assert!(take_presses(&mut events, &keymap).is_empty());
        assert_eq!(events.len(), 1, "a text field or button still gets the key");
    }

    #[test]
    fn with_single_keys_off_held_single_key_actions_do_not_fire_either() {
        let on = Keymap::default();
        let off = Keymap::from_config(&single_keys_off_state().1.settings.shortcuts);
        let minus_down = |k: Key| k == Key::Minus;
        let space_down = |k: Key| k == Key::Space;
        assert!(on.is_held(ActionId::PtzZoomOut, Modifiers::NONE, minus_down));
        assert!(!off.is_held(ActionId::PtzZoomOut, Modifiers::NONE, minus_down));
        // Space (talk) and the arrows are not single characters.
        assert!(off.is_held(ActionId::Talk, Modifiers::NONE, space_down));
    }

    #[test]
    fn the_shortcut_sheet_action_asks_for_the_sheet() {
        let (_, _, st) = two();
        let out = run(
            ActionId::ShowShortcuts,
            &View {
                state: &st,
                selected: None,
                menu: None,
            },
        );
        assert!(out.sheet && out.msgs.is_empty());
    }
}
