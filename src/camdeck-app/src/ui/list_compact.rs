//! Folds the camera list away when the window gets narrow, so the grid keeps the room.
//!
//! The list closes once, when the window crosses [`COMPACT_BELOW`] on its way down. It is not
//! held shut: the rail's sidebar button still opens it, and widening the window past the line
//! brings it back if it was open before. A window that is already narrow when the app starts
//! counts as having crossed the line.

use eframe::egui;

/// Window widths (in points) under which the camera list folds away.
pub const COMPACT_BELOW: f32 = 900.0;

/// What is remembered between frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Memo {
    /// The window was narrow on the last frame.
    narrow: bool,
    /// The list was open when this narrow stretch began, so widening reopens it.
    reopen: bool,
}

/// The next memo and sidebar state for a window `width` points wide.
fn step(memo: Memo, width: f32, open: bool) -> (Memo, bool) {
    let narrow = width < COMPACT_BELOW;
    match (memo.narrow, narrow) {
        (false, true) => (
            Memo {
                narrow,
                reopen: open,
            },
            false,
        ),
        (true, false) => (
            Memo {
                narrow,
                reopen: false,
            },
            open || memo.reopen,
        ),
        _ => (Memo { narrow, ..memo }, open),
    }
}

/// Applies the fold to `sidebar_open` for the current window width. Call it once a frame, before
/// the panels are laid out.
pub fn sync(ctx: &egui::Context, sidebar_open: &mut bool) {
    let id = egui::Id::NULL.with("camdeck.list_compact");
    let width = ctx.content_rect().width();
    let memo = ctx.data(|d| d.get_temp::<Memo>(id)).unwrap_or_default();
    let (memo, open) = step(memo, width, *sidebar_open);
    *sidebar_open = open;
    ctx.data_mut(|d| d.insert_temp(id, memo));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme;

    fn new_ctx() -> egui::Context {
        let ctx = egui::Context::default();
        crate::i18n::install_fonts(&ctx);
        theme::install(&ctx);
        ctx
    }

    fn run(ctx: &egui::Context, width: f32, open: &mut bool) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 400.0),
            )),
            ..egui::RawInput::default()
        };
        let mut out = ctx.run_ui(input, |ui| sync(ui.ctx(), open));
        out.textures_delta.clear();
    }

    #[test]
    fn a_wide_window_keeps_the_list_as_it_is() {
        let ctx = new_ctx();
        let mut open = true;
        run(&ctx, 1280.0, &mut open);
        assert!(open);
        open = false;
        run(&ctx, 1280.0, &mut open);
        assert!(!open, "a list the user closed stays closed");
    }

    #[test]
    fn narrowing_below_the_line_closes_the_list_once() {
        let ctx = new_ctx();
        let mut open = true;
        run(&ctx, 1000.0, &mut open);
        run(&ctx, 640.0, &mut open);
        assert!(!open);
        // The user opens it again by hand: it stays open while the window stays narrow.
        open = true;
        run(&ctx, 640.0, &mut open);
        assert!(open);
    }

    #[test]
    fn widening_again_reopens_a_list_that_was_open() {
        let ctx = new_ctx();
        let mut open = true;
        run(&ctx, 1000.0, &mut open);
        run(&ctx, 640.0, &mut open);
        run(&ctx, 1000.0, &mut open);
        assert!(open);
    }

    #[test]
    fn widening_leaves_a_list_closed_that_was_closed_before() {
        let ctx = new_ctx();
        let mut open = false;
        run(&ctx, 1000.0, &mut open);
        run(&ctx, 640.0, &mut open);
        run(&ctx, 1000.0, &mut open);
        assert!(!open);
    }

    #[test]
    fn a_window_that_starts_narrow_starts_with_the_list_closed() {
        let ctx = new_ctx();
        let mut open = true;
        run(&ctx, 640.0, &mut open);
        assert!(!open);
    }

    #[test]
    fn the_line_is_exactly_the_threshold() {
        let (_, open) = step(Memo::default(), COMPACT_BELOW, true);
        assert!(open, "900 px is still wide");
        let (_, open) = step(Memo::default(), COMPACT_BELOW - 1.0, true);
        assert!(!open);
    }
}
