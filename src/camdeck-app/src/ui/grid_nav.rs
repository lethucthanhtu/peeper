//! Keyboard and screen-reader support for the tile grid (UX-02, UX-36).
//!
//! The grid is one named group. Each tile is a button named "<camera>, <state>", and an empty
//! tile is named "Empty slot <n>". With a tile focused, the arrow keys move to the neighbouring
//! tile and Home and End jump to the first and last one ([`drive`]). Tab still walks through
//! every control as before, so nothing becomes harder to reach.
//!
//! [`next_focusable`] is the pure rule (testable without egui); [`drive`] is the small glue
//! that reads the keys and moves the focus.

use eframe::egui;

use super::tile::TileState;
use crate::i18n;

/// A key that moves the focus between tiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavKey {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
}

/// Where the focus goes when `key` is pressed on slot `from`, or `None` when it stays.
///
/// `focusable[i]` says whether slot `i` can take the focus (a hidden or inert slot is skipped).
/// Slots run row by row in `cols` columns. Left and right stay in their row and up and down in
/// their column, each skipping slots that cannot take the focus; nothing wraps around. Home and
/// End go to the first and last focusable slot of the whole grid.
pub fn next_focusable(cols: usize, focusable: &[bool], from: usize, key: NavKey) -> Option<usize> {
    let n = focusable.len();
    let cols = cols.max(1);
    let ok = |i: &usize| focusable.get(*i).copied().unwrap_or(false);
    let row_start = from / cols * cols;
    let row_end = (row_start + cols).min(n);
    let found = match key {
        NavKey::Home => (0..n).find(ok),
        NavKey::End => (0..n).rev().find(ok),
        NavKey::Left => (row_start..from.min(n)).rev().find(ok),
        NavKey::Right => (from + 1..row_end).find(ok),
        NavKey::Up => (0..from / cols)
            .rev()
            .map(|r| r * cols + from % cols)
            .find(ok),
        NavKey::Down => (from / cols + 1..n.div_ceil(cols))
            .map(|r| r * cols + from % cols)
            .find(ok),
    };
    found.filter(|to| *to != from)
}

/// One tile as the navigation sees it.
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    /// The id the tile's widget is interacted with.
    pub id: egui::Id,
    /// Whether the tile can take the keyboard focus.
    pub focusable: bool,
}

/// The widget id of the tile in `slot`, inside the grid's scope `scope`.
pub fn tile_id(scope: egui::Id, slot: usize) -> egui::Id {
    scope.with(("camdeck.tile", slot))
}

/// The key that was pressed this frame, if any, consumed so nothing else acts on it.
fn pressed(ctx: &egui::Context) -> Option<NavKey> {
    const KEYS: [(egui::Key, NavKey); 6] = [
        (egui::Key::ArrowLeft, NavKey::Left),
        (egui::Key::ArrowRight, NavKey::Right),
        (egui::Key::ArrowUp, NavKey::Up),
        (egui::Key::ArrowDown, NavKey::Down),
        (egui::Key::Home, NavKey::Home),
        (egui::Key::End, NavKey::End),
    ];
    ctx.input_mut(|i| {
        KEYS.iter()
            .find(|(k, _)| i.consume_key(egui::Modifiers::NONE, *k))
            .map(|(_, nav)| *nav)
    })
}

/// Moves the keyboard focus between tiles. Call once per frame, before the tiles are drawn.
///
/// Does nothing unless a tile itself holds the focus (a button inside a tile or a text field
/// keeps its own arrow keys). While a tile holds it, the arrows are kept from egui's own
/// "nearest widget" jump, which would land on a button inside a neighbouring tile.
pub fn drive(ctx: &egui::Context, cols: usize, cells: &[Cell]) {
    let Some(from) = cells.iter().position(|c| ctx.memory(|m| m.has_focus(c.id))) else {
        return;
    };
    let id = cells[from].id;
    if !ctx.memory(|m| m.had_focus_last_frame(id)) {
        // The lock below only takes hold from the second frame of the focus; draw it.
        ctx.request_repaint();
    }
    ctx.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            },
        );
    });
    let Some(key) = pressed(ctx) else { return };
    let focusable: Vec<bool> = cells.iter().map(|c| c.focusable).collect();
    if let Some(to) = next_focusable(cols, &focusable, from, key) {
        ctx.memory_mut(|m| m.request_focus(cells[to].id));
        ctx.request_repaint();
    }
}

/// The accessible name of a camera tile: "Front door, Live".
pub fn tile_name(camera: &str, state: TileState) -> String {
    format!("{camera}, {}", state.label())
}

/// Names a camera tile for a screen reader: a button "<camera>, <state>".
pub fn name_tile(resp: &egui::Response, camera: &str, state: TileState) {
    let name = tile_name(camera, state);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
}

/// Adds "Empty slot <n>" as the description of an empty tile that offers "Assign camera", so a
/// screen reader says which slot it is. An empty tile that cannot be assigned has no button
/// name from the tile itself: it is named here.
pub fn name_empty(resp: &egui::Response, slot: usize, can_assign: bool) {
    let name = i18n::grid_slot_empty_n(slot);
    if can_assign {
        resp.ctx.accesskit_node_builder(resp.id, |node| {
            node.set_description(name);
        });
    } else {
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &name));
        // A label role keeps its text in the value; also set it as the name so it can be found.
        resp.ctx
            .accesskit_node_builder(resp.id, |node| node.set_label(name.clone()));
    }
}

/// The builder of the named group that holds the tiles, covering `area`.
pub fn group(area: egui::Rect) -> egui::UiBuilder {
    egui::UiBuilder::new()
        .max_rect(area)
        .accessibility_role(egui::Role::Group)
        .accessibility_label(i18n::rail_grid())
}

#[cfg(test)]
mod tests {
    use eframe::egui::accesskit::Role;

    use super::*;
    use crate::ui::theme;

    // ---- the pure rule ----

    #[test]
    fn arrows_move_one_tile_inside_the_grid() {
        let all = [true; 9];
        assert_eq!(next_focusable(3, &all, 4, NavKey::Left), Some(3));
        assert_eq!(next_focusable(3, &all, 4, NavKey::Right), Some(5));
        assert_eq!(next_focusable(3, &all, 4, NavKey::Up), Some(1));
        assert_eq!(next_focusable(3, &all, 4, NavKey::Down), Some(7));
    }

    #[test]
    fn arrows_stop_at_the_edges_and_never_wrap() {
        let all = [true; 9];
        assert_eq!(next_focusable(3, &all, 3, NavKey::Left), None, "row start");
        assert_eq!(next_focusable(3, &all, 5, NavKey::Right), None, "row end");
        assert_eq!(next_focusable(3, &all, 1, NavKey::Up), None, "top row");
        assert_eq!(next_focusable(3, &all, 7, NavKey::Down), None, "bottom row");
    }

    #[test]
    fn home_and_end_go_to_the_first_and_last_tile() {
        let all = [true; 4];
        assert_eq!(next_focusable(2, &all, 3, NavKey::Home), Some(0));
        assert_eq!(next_focusable(2, &all, 0, NavKey::End), Some(3));
        assert_eq!(next_focusable(2, &all, 0, NavKey::Home), None);
        assert_eq!(next_focusable(2, &all, 3, NavKey::End), None);
    }

    #[test]
    fn slots_that_cannot_take_focus_are_skipped() {
        let f = [true, false, true, true, false, true, true, false, true];
        assert_eq!(next_focusable(3, &f, 0, NavKey::Right), Some(2), "skips 1");
        assert_eq!(next_focusable(3, &f, 2, NavKey::Left), Some(0));
        assert_eq!(next_focusable(3, &f, 0, NavKey::Down), Some(3));
        assert_eq!(
            next_focusable(3, &f, 1, NavKey::Down),
            None,
            "column 1 is dead"
        );
        assert_eq!(
            next_focusable(3, &f, 2, NavKey::Down),
            Some(5),
            "skips nothing here"
        );
        let first_dead = [false, true, true, true];
        assert_eq!(next_focusable(2, &first_dead, 3, NavKey::Home), Some(1));
    }

    #[test]
    fn a_short_last_row_and_odd_inputs_are_safe() {
        let f = [true; 5]; // 3 columns: a row of 3, then a row of 2
        assert_eq!(next_focusable(3, &f, 4, NavKey::Right), None);
        assert_eq!(
            next_focusable(3, &f, 2, NavKey::Down),
            None,
            "no slot below 2"
        );
        assert_eq!(next_focusable(3, &f, 1, NavKey::Down), Some(4));
        assert_eq!(
            next_focusable(0, &f, 2, NavKey::Up),
            Some(1),
            "0 columns act as 1"
        );
        assert_eq!(next_focusable(3, &[], 0, NavKey::End), None);
        assert_eq!(
            next_focusable(3, &f, 99, NavKey::Left),
            None,
            "out of range"
        );
    }

    #[test]
    fn tile_names_say_the_camera_and_its_state() {
        assert_eq!(
            tile_name("Front door", TileState::Live),
            format!("Front door, {}", TileState::Live.label())
        );
        assert_ne!(
            tile_name("Front door", TileState::Offline),
            tile_name("Front door", TileState::Live)
        );
    }

    // ---- egui side ----

    const SCREEN: egui::Vec2 = egui::vec2(400.0, 400.0);

    fn setup() -> egui::Context {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        theme::set_mode(theme::ThemeMode::Dark);
        ctx.enable_accesskit();
        ctx
    }

    /// Four tiles in two columns (slot 3 cannot take focus), named like the real grid does.
    fn grid_frame(
        ctx: &egui::Context,
        events: Vec<egui::Event>,
        focus: Option<usize>,
    ) -> (Vec<bool>, egui::FullOutput) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN)),
            events,
            ..egui::RawInput::default()
        };
        let mut held = Vec::new();
        let mut out = ctx.run_ui(input, |ui| {
            let area = ui.available_rect_before_wrap();
            let mut grid = ui.new_child(group(area));
            let ui = &mut grid;
            let ids: Vec<egui::Id> = (0..4).map(|s| tile_id(ui.scope_id(), s)).collect();
            let cells: Vec<Cell> = ids
                .iter()
                .enumerate()
                .map(|(i, id)| Cell {
                    id: *id,
                    focusable: i != 3,
                })
                .collect();
            if let Some(f) = focus {
                ui.ctx().memory_mut(|m| m.request_focus(ids[f]));
            }
            drive(ui.ctx(), 2, &cells);
            for (slot, id) in ids.iter().enumerate() {
                let rect = egui::Rect::from_min_size(
                    egui::pos2(
                        10.0 + 150.0 * (slot % 2) as f32,
                        10.0 + 100.0 * (slot / 2) as f32,
                    ),
                    egui::vec2(140.0, 90.0),
                );
                let sense = if slot == 3 {
                    egui::Sense::hover()
                } else {
                    egui::Sense::click()
                };
                let resp = ui.interact(rect, *id, sense);
                if slot == 3 {
                    name_empty(&resp, slot, false);
                } else {
                    name_tile(&resp, &format!("Cam {slot}"), TileState::Live);
                }
            }
            held = ids
                .iter()
                .map(|id| ui.ctx().memory(|m| m.has_focus(*id)))
                .collect();
        });
        out.textures_delta.clear();
        (held, out)
    }

    fn key(key: egui::Key) -> Vec<egui::Event> {
        [true, false]
            .into_iter()
            .map(|pressed| egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .collect()
    }

    /// Runs the grid until the focus settles, with `events` on the first frame.
    fn settle(ctx: &egui::Context, events: Vec<egui::Event>) -> Vec<bool> {
        let mut held = grid_frame(ctx, events, None).0;
        for _ in 0..3 {
            held = grid_frame(ctx, vec![], None).0;
        }
        held
    }

    fn focused(held: &[bool]) -> Option<usize> {
        held.iter().position(|h| *h)
    }

    #[test]
    fn arrow_keys_move_the_focus_between_tiles_and_skip_the_inert_one() {
        let ctx = setup();
        grid_frame(&ctx, vec![], Some(0));
        grid_frame(&ctx, vec![], None);
        assert_eq!(focused(&grid_frame(&ctx, vec![], None).0), Some(0));

        assert_eq!(focused(&settle(&ctx, key(egui::Key::ArrowRight))), Some(1));
        assert_eq!(
            focused(&settle(&ctx, key(egui::Key::ArrowDown))),
            Some(1),
            "slot 3 is inert"
        );
    }

    #[test]
    fn home_and_end_jump_to_the_ends() {
        let ctx = setup();
        grid_frame(&ctx, vec![], Some(1));
        grid_frame(&ctx, vec![], None);
        assert_eq!(focused(&settle(&ctx, key(egui::Key::End))), Some(2));
        assert_eq!(focused(&settle(&ctx, key(egui::Key::Home))), Some(0));
    }

    #[test]
    fn the_grid_is_a_named_group_and_tiles_are_named_buttons() {
        let ctx = setup();
        let out = grid_frame(&ctx, vec![], None).1;
        let nodes = &out
            .platform_output
            .accesskit_update
            .as_ref()
            .expect("an accessibility update")
            .nodes;
        let group_id = nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Group && n.label() == Some(i18n::rail_grid()))
            .map(|(id, _)| *id)
            .expect("a Group named like the grid");
        let live = TileState::Live.label();
        let button = nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some(&format!("Cam 1, {live}")))
            .expect("a tile button named camera and state");
        let _ = button;
        let in_group = |label: &str| {
            let (id, _) = nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label))
                .expect("the named node");
            let parent = nodes
                .iter()
                .find(|(_, n)| n.children().contains(id))
                .map(|(p, _)| *p);
            parent == Some(group_id)
        };
        assert!(
            in_group(&format!("Cam 0, {live}")),
            "tiles sit inside the group"
        );
        assert!(
            in_group(&i18n::grid_slot_empty_n(3)),
            "so does an empty one"
        );
    }
}
