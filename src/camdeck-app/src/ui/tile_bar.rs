//! UI: the action bar on a tile, at the top right (ADR-0033).
//!
//! Snapshot, record, playback, push-to-talk, the pinned actions, More, fullscreen and
//! remove-from-grid sit left to right on a backing pill that fades in with the pointer. The bar
//! is laid out in an exact rect, so its width is known before it is drawn and Tab follows what
//! you see. On a tile too narrow for all of them, the buttons that are not held or a menu of
//! their own (snapshot, record, playback, fullscreen) fold into a "More actions" menu (UX-32).
//!
//! Each button is 26 points drawn, on a 32 point pitch (`size::MIN_HIT`), so the area that
//! answers a click is at least 32 points wide even though the icon keeps its size (UX-31).

use eframe::egui::{self, Align, Layout};

use camdeck_core::ids::DeviceId;

use super::grid;
use super::icons::{self, Icon};
use super::record::{self, RecordButton};
use super::theme::{self, size};
use super::{audio, menu, pins, playback, snapshot, talk, tile, tile_undo};
use crate::actions::ActionId;
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};

/// The drawn side of a bar button.
pub(super) const TILE_ACTION: f32 = 26.0;
/// Gap between the buttons of a tile's action bar. With the button it makes the 32 point pitch
/// that is each button's click area, so neighbours' areas meet and do not overlap.
pub(super) const TILE_ACTION_GAP: f32 = size::MIN_HIT - TILE_ACTION;
/// Padding inside the action bar's backing pill.
pub(super) const TILE_ACTION_PAD: f32 = 3.0;

/// A bar button that folds into the overflow menu when the tile is too narrow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Folds {
    Snapshot,
    Record,
    Playback,
    Fullscreen,
}

/// The buttons that can fold into the overflow menu, in bar order. Fullscreen is the last
/// one on the bar and the first to fold.
const FOLDABLE: [Folds; 4] = [
    Folds::Snapshot,
    Folds::Record,
    Folds::Playback,
    Folds::Fullscreen,
];

/// What a tile's action bar holds, so its width is known before it is drawn (it is laid out
/// left to right inside an exact rect, which keeps Tab in the visual order).
pub(super) struct TileBar {
    /// Every button on the bar, the overflow button included.
    pub n: usize,
    /// The pinned actions shown, in pin order; pins that do not fit stay in More.
    pub pins: Vec<ActionId>,
    /// How many of [`FOLDABLE`] stay on the bar; the rest are in the overflow menu.
    pub inline: usize,
}

impl TileBar {
    /// Whether some buttons are in the overflow menu.
    fn overflows(&self) -> bool {
        self.inline < FOLDABLE.len()
    }
}

/// How many of the [`FOLDABLE`] buttons stay on a bar of `slots` buttons that also holds
/// `always` buttons that never fold. All of them while everything fits. Otherwise the overflow
/// button takes a slot and the last ones fold first, so the bar keeps what fits from the left.
pub(super) fn inline_count(slots: usize, always: usize) -> usize {
    let all = FOLDABLE.len();
    if always + all <= slots {
        return all;
    }
    slots.saturating_sub(always + 1).min(all - 1)
}

/// The buttons of a tile's action bar on a tile `tile_w` points wide.
pub(super) fn tile_bar(
    state: &AppState,
    menu: &audio::MoreMenu,
    can_talk: bool,
    tile_w: f32,
) -> TileBar {
    // Remove-from-grid stays, so do the mic (held, so it cannot sit in a menu) and More (it is
    // a menu of its own).
    let always = 1 + usize::from(can_talk) + usize::from(menu.shown());
    let slots = pins::slots(tile_w, TILE_ACTION, TILE_ACTION_GAP, TILE_ACTION_PAD);
    let inline = inline_count(slots, always);
    let mut pins = pins::on_bar(state, menu);
    // The focus view's tool bar has its own speaker and preset schedule (`fullscreen.rs`), like
    // its talk button: one of each per view.
    if state.fullscreen.is_some() {
        pins.retain(|a| !matches!(a, ActionId::Mute | ActionId::PresetSchedule));
    }
    // A bar with an overflow menu has no room for pins; they stay in More.
    let fit = if inline < FOLDABLE.len() {
        0
    } else {
        pins::fit(
            always + FOLDABLE.len(),
            pins.len(),
            tile_w,
            TILE_ACTION,
            TILE_ACTION_GAP,
            TILE_ACTION_PAD,
        )
    };
    pins.truncate(fit);
    let overflow = usize::from(inline < FOLDABLE.len());
    TileBar {
        n: inline + always + pins.len() + overflow,
        pins,
        inline,
    }
}

/// The rect of a tile's action bar: inset in the top right corner, `n` buttons wide.
pub(super) fn tile_actions_rect(tile: &grid::OverlayCtx, n: usize) -> egui::Rect {
    let w = n as f32 * TILE_ACTION
        + n.saturating_sub(1) as f32 * TILE_ACTION_GAP
        + 2.0 * TILE_ACTION_PAD;
    let h = TILE_ACTION + 2.0 * TILE_ACTION_PAD;
    tile::actions_rect(tile.rect, egui::vec2(w, h))
}

/// The popup id of a tile's "More actions" menu.
fn overflow_popup_id(id: &DeviceId) -> egui::Id {
    egui::Id::unique(("camdeck.tile.overflow", id))
}

/// Snapshot, record, playback, push-to-talk, the pinned actions (the speaker by default),
/// More, fullscreen and remove-from-grid, at the right of a tile's header on a backing pill.
/// They fade in over 120 ms while the pointer is on the tile, the tile or one of the buttons
/// has the keyboard focus, or a menu of the bar is open (`tile.reveal` carries that fade), and
/// they are left to right, so Tab follows what you see. A pin shows only where the More menu
/// offers its action, More when the menu has anything, the mic only when the camera has a
/// backchannel. On a narrow tile the last buttons fold into a "More actions" menu. While the
/// siren waits for its confirm the More menu opens, since the confirm lives there. Returns the
/// messages, whether a menu of the bar (More, the overflow or a pin's) stays open and whether
/// the mic is held.
pub(super) fn tile_actions(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    tile: &grid::OverlayCtx,
    menu: &audio::MoreMenu,
    more_was_open: bool,
    can_talk: bool,
) -> (Vec<Msg>, bool, bool) {
    let mut out = Vec::new();
    let mut more_open = false;
    let mut mic = false;
    let ctx = ui.ctx().clone();
    let layout = tile_bar(state, menu, can_talk, tile.rect.width());
    let bar = tile_actions_rect(tile, layout.n);
    // `more_was_open` says a menu of the bar was open; More's own open edge needs its own state.
    let more_id = audio::more_popup_id(id);
    let siren_waits = state.quick.confirm_siren.as_ref() == Some(id) && menu.shown();
    if siren_waits && !egui::Popup::is_id_open(&ctx, more_id) {
        egui::Popup::open_id(&ctx, more_id);
    }
    let more_was = more_was_open && egui::Popup::is_id_open(&ctx, more_id);
    let more_was_open = more_was_open || siren_waits;
    // The focus is on one of the buttons, as of the last frame: keep the bar so Tab can go on.
    let focus_in_bar = ctx
        .memory(|m| m.focused())
        .and_then(|f| ctx.read_response(f))
        .is_some_and(|r| bar.contains_rect(r.rect));
    // The grid fades `tile.reveal` toward 1 while this is set, so the bar stays while Tab walks it.
    tile::set_actions_pinned(&ctx, id, focus_in_bar || more_was_open);
    let shown = if more_was_open { 1.0 } else { tile.reveal };
    if shown <= 0.0 {
        tile::set_volume_rect(&ctx, id, None);
        return (out, false, false);
    }
    // The pinned speaker records its rect again when it is drawn.
    tile::set_volume_rect(&ctx, id, None);
    // A pinned quick control shows its state: read it when the bar shows and it is not known,
    // and again while it stays unknown.
    let unknown = layout
        .pins
        .iter()
        .filter_map(|a| a.quick_control())
        .any(|c| state.quick.get(id, c).is_none());
    if unknown && tile::read_due(&ctx, id, state.quick.epoch(id)) {
        out.push(Msg::Quick(crate::quick::QuickMsg::Open(id.clone())));
    }
    let mut pin_open = false;
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(bar.shrink(TILE_ACTION_PAD))
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.set_opacity(shown);
            ui.painter().rect_filled(
                bar,
                egui::CornerRadius::same(tile::ACTIONS_RADIUS),
                theme::dark().scrim,
            );
            ui.spacing_mut().item_spacing.x = TILE_ACTION_GAP;
            // Snapshot, record and playback come first, as many as fit.
            for f in &FOLDABLE[..layout.inline.min(3)] {
                out.extend(foldable_button(ui, state, id, tile.slot, *f));
            }
            if can_talk {
                mic = talk::button(ui, state, id, TILE_ACTION);
            }
            for &a in &layout.pins {
                let (msgs, open) = pins::button(ui, state, id, a, menu, TILE_ACTION);
                out.extend(msgs);
                pin_open |= open;
            }
            let (audio_msgs, is_open) =
                audio::show_sized(ui, state, id, menu, TILE_ACTION, more_was);
            out.extend(audio_msgs);
            more_open = is_open;
            if layout.overflows() {
                let hidden = &FOLDABLE[layout.inline..];
                let (msgs, open) = overflow_menu(ui, state, id, tile.slot, hidden);
                out.extend(msgs);
                pin_open |= open;
            } else {
                out.extend(foldable_button(ui, state, id, tile.slot, Folds::Fullscreen));
            }
            remove_button(ui, state, id, tile, &mut out);
        },
    );
    (out, more_open || pin_open, mic)
}

/// The remove-from-grid button, the last one on the bar: it empties the tile's slot and offers
/// to undo it. The camera stays configured.
fn remove_button(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    tile: &grid::OverlayCtx,
    out: &mut Vec<Msg>,
) {
    let ctx = ui.ctx().clone();
    let remove = i18n::remove_from_grid();
    if icons::button_on_dark(ui, Icon::Close, remove, true, false, TILE_ACTION).clicked() {
        out.push(tile_undo::remove(&ctx, state.page, tile.slot, id));
    }
}

/// How a foldable button looks, on the bar and as a row of the overflow menu.
struct Look {
    icon: Icon,
    label: &'static str,
    enabled: bool,
}

/// The icon, label and enabled state of `f` for the camera `id` on tile `slot`.
fn look(state: &AppState, id: &DeviceId, slot: usize, f: Folds) -> Look {
    match f {
        Folds::Snapshot => {
            let enabled = snapshot::snapshot_enabled(state.tiles.get(id));
            let label = if enabled {
                i18n::snapshot()
            } else {
                i18n::snapshot_needs_live()
            };
            Look {
                icon: Icon::Camera,
                label,
                enabled,
            }
        }
        Folds::Record => {
            let (label, enabled) = match record::record_button(state, id) {
                RecordButton::Stop => (i18n::record_stop(), true),
                RecordButton::Start => (i18n::record(), true),
                RecordButton::Disabled => (i18n::record_needs_live(), false),
            };
            Look {
                icon: Icon::Record,
                label,
                enabled,
            }
        }
        Folds::Playback => Look {
            icon: Icon::Playback,
            label: i18n::playback(),
            enabled: true,
        },
        Folds::Fullscreen => {
            let (icon, label) = if state.fullscreen == Some(slot) {
                (Icon::ExitFullscreen, i18n::exit_fullscreen())
            } else {
                (Icon::Fullscreen, i18n::fullscreen())
            };
            Look {
                icon,
                label,
                enabled: true,
            }
        }
    }
}

/// The message `f` sends when it is used.
fn message(id: &DeviceId, slot: usize, f: Folds) -> Msg {
    match f {
        Folds::Snapshot => Msg::Snapshot(id.clone()),
        Folds::Record => Msg::ToggleRecord(id.clone()),
        Folds::Playback => {
            let (day, day_start_unix) = playback::today_local();
            Msg::OpenPlayback {
                device: id.clone(),
                day,
                day_start_unix,
            }
        }
        Folds::Fullscreen => Msg::ToggleFullscreen(slot),
    }
}

/// `f` as an icon button on the bar; the messages it sends.
fn foldable_button(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    slot: usize,
    f: Folds,
) -> Vec<Msg> {
    match f {
        // These two own their button, which also shows the recording state.
        Folds::Snapshot => snapshot::show_on_dark(ui, state, id, TILE_ACTION),
        Folds::Record => record::show_on_dark(ui, state, id, TILE_ACTION),
        Folds::Playback | Folds::Fullscreen => {
            let l = look(state, id, slot, f);
            let clicked =
                icons::button_on_dark(ui, l.icon, l.label, l.enabled, false, TILE_ACTION).clicked();
            if clicked {
                vec![message(id, slot, f)]
            } else {
                Vec::new()
            }
        }
    }
}

/// The "More actions" button and its menu, holding the `hidden` buttons as rows. Returns the
/// messages and whether the menu is open.
fn overflow_menu(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    slot: usize,
    hidden: &[Folds],
) -> (Vec<Msg>, bool) {
    let popup_id = overflow_popup_id(id);
    let was_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let button = icons::button_on_dark(
        ui,
        Icon::ChevronDown,
        i18n::t(Key::TileMoreActions),
        true,
        was_open,
        TILE_ACTION,
    );
    let mut out = Vec::new();
    menu::anchored(&button, popup_id, |ui| {
        for &f in hidden {
            let l = look(state, id, slot, f);
            let row = ui
                .add_enabled_ui(l.enabled, |ui| menu::action(ui, l.icon, l.label))
                .inner;
            if row.clicked() {
                out.push(message(id, slot, f));
                ui.close();
            }
        }
    });
    (out, egui::Popup::is_id_open(ui.ctx(), popup_id))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use camdeck_config::model::{CameraConfig, Config, Layout as GridLayout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::ids::{PresetKey, ProviderId};
    use eframe::egui::accesskit::Role;

    use super::*;
    use crate::ui::zoom;

    fn cam() -> DeviceId {
        DeviceId::lan("cam-1")
    }

    fn state() -> AppState {
        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            cam(),
            "Front",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        AppState::new(&dir, &cfg, GridLayout::default())
    }

    /// A hovered tile `w` points wide at (40, 60), as slot 3.
    fn tile_of(w: f32) -> grid::OverlayCtx {
        grid::OverlayCtx {
            rect: egui::Rect::from_min_size(egui::pos2(40.0, 60.0), egui::vec2(w, 300.0)),
            slot: 3,
            hovered: true,
            selected: false,
            focused: false,
            reveal: 1.0,
            keyboard: false,
            video_rect: None,
            zoom: zoom::TileZoom::default(),
            video_click: None,
        }
    }

    fn more_menu() -> audio::MoreMenu {
        audio::MoreMenu::audio(audio::TileAudio::Ready)
    }

    fn setup() -> egui::Context {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        theme::set_mode(theme::ThemeMode::Dark);
        ctx.enable_accesskit();
        ctx
    }

    /// What one frame of the bar gave back.
    struct Frame {
        msgs: Vec<Msg>,
        open: bool,
        out: egui::FullOutput,
    }

    /// One frame of the bar on `tile` with `input`; `was_open` is the last frame's `open`.
    fn frame(
        ctx: &egui::Context,
        st: &AppState,
        tile: &grid::OverlayCtx,
        was_open: bool,
        input: egui::RawInput,
    ) -> Frame {
        let mut got = (Vec::new(), false);
        let mut out = ctx.run_ui(input, |ui| {
            let (msgs, open, _) = tile_actions(ui, st, &cam(), tile, &more_menu(), was_open, false);
            got = (msgs, open);
        });
        out.textures_delta.clear();
        Frame {
            msgs: got.0,
            open: got.1,
            out,
        }
    }

    fn idle() -> egui::RawInput {
        grid::tests::click_frame(egui::pos2(5.0, 5.0), false)
    }

    /// The centre of the node with `role` and `label` in a frame's accessibility tree.
    fn centre(out: &egui::FullOutput, role: Role, label: &str) -> Option<egui::Pos2> {
        let update = out.platform_output.accesskit_update.as_ref()?;
        let (_, n) = update
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label) && n.role() == role)?;
        let b = n.bounds()?;
        Some(egui::pos2(
            ((b.x0 + b.x1) / 2.0) as f32,
            ((b.y0 + b.y1) / 2.0) as f32,
        ))
    }

    fn labels(out: &egui::FullOutput, role: Role) -> Vec<String> {
        let Some(update) = out.platform_output.accesskit_update.as_ref() else {
            return Vec::new();
        };
        update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == role)
            .filter_map(|(_, n)| n.label().map(str::to_owned))
            .collect()
    }

    /// Clicks at `at` over two frames and returns the messages and the last frame.
    fn click(
        ctx: &egui::Context,
        st: &AppState,
        tile: &grid::OverlayCtx,
        was_open: bool,
        at: egui::Pos2,
    ) -> (Vec<Msg>, Frame) {
        let down = frame(ctx, st, tile, was_open, grid::tests::click_frame(at, true));
        let mut msgs = down.msgs;
        let mut up = frame(
            ctx,
            st,
            tile,
            down.open,
            grid::tests::click_frame(at, false),
        );
        msgs.append(&mut up.msgs);
        (msgs, up)
    }

    /// Two frames so egui knows where the widgets are before the first click.
    fn settled(ctx: &egui::Context, st: &AppState, tile: &grid::OverlayCtx) -> Frame {
        frame(ctx, st, tile, false, idle());
        frame(ctx, st, tile, false, idle())
    }

    #[test]
    fn nothing_folds_while_everything_fits() {
        // The four foldable buttons and what stays.
        assert_eq!(inline_count(6, 2), 4);
        assert_eq!(inline_count(12, 3), 4);
    }

    #[test]
    fn the_last_buttons_fold_first_and_the_overflow_button_takes_a_slot() {
        // Two stay, so the room is for the overflow button and `slots - 3` of the others.
        assert_eq!(inline_count(5, 2), 2);
        assert_eq!(inline_count(4, 2), 1);
        assert_eq!(inline_count(3, 2), 0);
        assert_eq!(
            inline_count(0, 2),
            0,
            "no room at all still never underflows"
        );
    }

    #[test]
    fn a_narrow_bar_holds_the_overflow_button_and_no_pins() {
        use crate::actions::pins as pinned;

        let mut st = state();
        st.settings.shortcuts = pinned::toggled(&st.settings.shortcuts, ActionId::DeviceSheet);
        let mut menu = more_menu();
        menu.device = true;
        let narrow = tile_bar(&st, &menu, false, 160.0);
        assert!(narrow.overflows());
        assert!(narrow.pins.is_empty(), "pins stay in More");
        assert_eq!(narrow.n, narrow.inline + 2 + 1);
        let wide = tile_bar(&st, &menu, false, 600.0);
        assert!(!wide.overflows());
        assert_eq!(wide.n, 4 + 2 + wide.pins.len());
    }

    #[test]
    fn the_bar_fits_its_tile_down_to_the_narrowest_one() {
        let st = state();
        let menu = more_menu();
        // The mic, More, the overflow button and remove-from-grid are the least a bar holds.
        for w in 160..700 {
            let w = w as f32;
            for talk in [false, true] {
                let layout = tile_bar(&st, &menu, talk, w);
                let bar = tile_actions_rect(&tile_of(w), layout.n);
                assert!(
                    bar.width() <= w - 2.0 * tile::ACTIONS_INSET + 0.01,
                    "{} buttons overflow a {w} wide tile (talk {talk})",
                    layout.n
                );
            }
        }
    }

    #[test]
    fn a_narrow_tile_shows_a_more_actions_button_and_folds_the_rest_into_it() {
        let ctx = setup();
        let st = state();
        let tile = tile_of(160.0);
        let f = settled(&ctx, &st, &tile);
        let buttons = labels(&f.out, Role::Button);
        assert!(
            buttons.iter().any(|l| l == i18n::t(Key::TileMoreActions)),
            "{buttons:?}"
        );
        assert!(
            !buttons.iter().any(|l| l == i18n::fullscreen()),
            "fullscreen is in the menu, not on the bar: {buttons:?}"
        );
        // A wide tile has no overflow button.
        let wide = tile_of(420.0);
        let ctx = setup();
        let f = settled(&ctx, &st, &wide);
        let buttons = labels(&f.out, Role::Button);
        assert!(!buttons.iter().any(|l| l == i18n::t(Key::TileMoreActions)));
        assert!(buttons.iter().any(|l| l == i18n::fullscreen()));
    }

    #[test]
    fn the_more_actions_menu_lists_what_folded_and_a_row_sends_its_message() {
        let ctx = setup();
        let st = state();
        let tile = tile_of(160.0);
        let f = settled(&ctx, &st, &tile);
        let at = centre(&f.out, Role::Button, i18n::t(Key::TileMoreActions)).expect("button");
        let (msgs, f) = click(&ctx, &st, &tile, false, at);
        assert!(msgs.is_empty(), "opening the menu sends nothing: {msgs:?}");
        assert!(f.open, "the menu is open, so the bar stays");
        // The popup lays out over a frame or two.
        let mut f = f;
        for _ in 0..2 {
            f = frame(&ctx, &st, &tile, true, idle());
        }
        let rows = labels(&f.out, Role::MenuItem);
        for want in [i18n::playback(), i18n::fullscreen()] {
            assert!(rows.iter().any(|r| r == want), "{want} in {rows:?}");
        }
        let at = centre(&f.out, Role::MenuItem, i18n::fullscreen()).expect("row");
        let (msgs, _) = click(&ctx, &st, &tile, true, at);
        assert!(
            matches!(msgs.as_slice(), [Msg::ToggleFullscreen(3)]),
            "got {msgs:?}"
        );
    }

    #[test]
    fn the_more_actions_button_is_reached_with_tab_and_opens_with_enter() {
        let ctx = setup();
        let st = state();
        let tile = tile_of(160.0);
        settled(&ctx, &st, &tile);
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let press = |key_: egui::Key| egui::RawInput {
            events: vec![key(key_, true), key(key_, false)],
            ..idle()
        };
        let mut open = false;
        let mut reached = false;
        for _ in 0..8 {
            let f = frame(&ctx, &st, &tile, open, press(egui::Key::Tab));
            open = f.open;
            let update = f.out.platform_output.accesskit_update.as_ref();
            let focused = update.and_then(|u| u.nodes.iter().find(|(id, _)| *id == u.focus));
            if focused.is_some_and(|(_, n)| n.label() == Some(i18n::t(Key::TileMoreActions))) {
                reached = true;
                break;
            }
        }
        assert!(reached, "Tab walks onto the More actions button");
        let f = frame(&ctx, &st, &tile, open, press(egui::Key::Enter));
        assert!(f.open, "Enter opens the menu");
    }

    #[test]
    fn a_click_just_outside_a_button_still_hits_it() {
        // The drawn button is 26 points; the area that answers is at least 32.
        let ctx = setup();
        let st = state();
        let tile = tile_of(420.0);
        let f = settled(&ctx, &st, &tile);
        let c = centre(&f.out, Role::Button, i18n::fullscreen()).expect("fullscreen button");
        for d in [
            egui::vec2(15.0, 0.0),
            egui::vec2(-15.0, 0.0),
            egui::vec2(0.0, 15.0),
        ] {
            let (msgs, _) = click(&ctx, &st, &tile, false, c + d);
            assert!(
                matches!(msgs.as_slice(), [Msg::ToggleFullscreen(3)]),
                "{d:?} from the centre gave {msgs:?}"
            );
        }
    }

    #[test]
    fn remove_from_grid_empties_the_slot_and_is_the_last_button() {
        let ctx = setup();
        let st = state();
        let tile = tile_of(420.0);
        let f = settled(&ctx, &st, &tile);
        let at = centre(&f.out, Role::Button, i18n::remove_from_grid()).expect("remove button");
        let (msgs, _) = click(&ctx, &st, &tile, false, at);
        assert!(
            matches!(
                msgs.as_slice(),
                [Msg::AssignTile {
                    page: 0,
                    slot: 3,
                    device: None
                }]
            ),
            "got {msgs:?}"
        );
    }
}
