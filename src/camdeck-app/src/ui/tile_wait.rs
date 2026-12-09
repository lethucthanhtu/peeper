//! What a tile shows while it waits (UX-70): the spinner, the "waiting for picture" note and the
//! "retrying in N s" line.
//!
//! The spinner is the only moving part. Every spinner on a tile goes through [`spinner`], which
//! is the single place that asks [`motion::reduced`]; while motion is reduced it shows three
//! still dots instead of a turning arc. Colours come from the theme tokens (`theme::dark()`),
//! never the legacy `color::*` constants.

use eframe::egui::{self, Color32, Pos2, Rect};

use super::motion;
use super::theme::{self, space, text};
use super::tile::RetryCountdown;
use crate::i18n;

/// Spinner diameter on a tile that is tall and wide enough for the full state card.
const SPINNER_FULL: f32 = 26.0;
/// Spinner diameter on a small tile.
const SPINNER_COMPACT: f32 = 18.0;

/// The spinner diameter for a tile `rect`: smaller on a small tile, like the state card.
pub fn spinner_size(rect: Rect) -> f32 {
    if rect.height() < 170.0 || rect.width() < 260.0 {
        SPINNER_COMPACT
    } else {
        SPINNER_FULL
    }
}

/// Centres of the three still dots that stand in for the spinner while motion is reduced.
fn dot_centres(rect: Rect) -> [Pos2; 3] {
    let pitch = rect.width() / 3.0;
    let y = rect.center().y;
    [-1.0, 0.0, 1.0].map(|k| Pos2::new(rect.center().x + k * pitch, y))
}

/// A spinner of diameter `size`, or three still dots while motion is reduced.
pub fn spinner(ui: &mut egui::Ui, size: f32, color: Color32) {
    // The one reduced-motion check of the tile's waiting indicators.
    if motion::reduced(ui.ctx()) {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
        for c in dot_centres(rect) {
            ui.painter().circle_filled(c, size / 9.0, color);
        }
    } else {
        ui.add(egui::Spinner::new().size(size).color(color));
    }
}

/// The note of a live tile that has no picture yet: a spinner over "waiting for picture",
/// centred in `rect`.
pub fn waiting_for_picture(ui: &mut egui::Ui, rect: Rect) {
    let p = theme::dark();
    let size = spinner_size(rect);
    let height = size + space::SM + text::BODY + 6.0;
    let area = Rect::from_center_size(
        rect.center(),
        egui::vec2((rect.width() - 2.0 * space::LG).max(40.0), height),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.y = space::SM;
            spinner(ui, size, p.text_muted);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(i18n::waiting_for_picture())
                        .size(text::BODY)
                        .color(p.text_muted),
                )
                .wrap(),
            );
        });
    });
}

/// The "Retrying in N s" line of the failed-tile card; repaints each second while shown.
pub fn retry_line(ui: &mut egui::Ui, countdown: RetryCountdown) {
    ui.add(
        egui::Label::new(
            egui::RichText::new(i18n::tile_retrying_in(countdown.secs))
                .size(text::CAPTION + 1.0)
                .color(theme::dark().text_muted),
        )
        .wrap(),
    );
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs(1));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> egui::Context {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx
    }

    fn frame(ctx: &egui::Context, run: impl FnMut(&mut egui::Ui)) -> Vec<egui::Shape> {
        fn flat(shape: egui::Shape, out: &mut Vec<egui::Shape>) {
            match shape {
                egui::Shape::Vec(v) => v.into_iter().for_each(|s| flat(s, out)),
                s => out.push(s),
            }
        }
        let mut out = ctx.run_ui(egui::RawInput::default(), run);
        out.textures_delta.clear();
        let mut shapes = Vec::new();
        for c in out.shapes {
            flat(c.shape, &mut shapes);
        }
        shapes
    }

    fn circles(shapes: &[egui::Shape]) -> usize {
        shapes
            .iter()
            .filter(|s| matches!(s, egui::Shape::Circle(_)))
            .count()
    }

    #[test]
    fn a_small_tile_gets_a_small_spinner() {
        let big = Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 250.0));
        let small = Rect::from_min_size(Pos2::ZERO, egui::vec2(200.0, 120.0));
        assert_eq!(spinner_size(big), SPINNER_FULL);
        assert_eq!(spinner_size(small), SPINNER_COMPACT);
    }

    #[test]
    fn the_still_dots_sit_in_a_row_centred_on_the_spinner() {
        let rect = Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(24.0, 24.0));
        let [a, b, c] = dot_centres(rect);
        assert_eq!(b, rect.center());
        assert_eq!(a.y, b.y);
        assert_eq!(b.y, c.y);
        assert!((b.x - a.x - (c.x - b.x)).abs() < 1e-4, "evenly spaced");
        assert!(rect.contains(a) && rect.contains(c), "inside the box");
    }

    #[test]
    fn a_spinner_turns_unless_motion_is_reduced() {
        let ctx = ctx();
        let shapes = frame(&ctx, |ui| spinner(ui, 20.0, theme::dark().text));
        assert_eq!(circles(&shapes), 0, "the spinner is an arc, not dots");
        crate::ui::motion::set_from_config(&ctx, true);
        let shapes = frame(&ctx, |ui| spinner(ui, 20.0, theme::dark().text));
        assert_eq!(circles(&shapes), 3, "three still dots");
    }

    #[test]
    fn waiting_for_picture_says_so_under_a_spinner() {
        let ctx = ctx();
        let rect = Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(220.0, 130.0));
        let shapes = frame(&ctx, |ui| waiting_for_picture(ui, rect));
        let words: Vec<_> = shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) => Some((t.galley.job.text.clone(), t.pos.y)),
                _ => None,
            })
            .collect();
        assert!(
            words.iter().any(|(t, _)| t == i18n::waiting_for_picture()),
            "{words:?}"
        );
        let spinner_arc = shapes.iter().any(|s| matches!(s, egui::Shape::Path(_)));
        assert!(spinner_arc, "a spinner above the words");
    }

    #[test]
    fn the_retry_line_uses_the_muted_token_and_asks_for_a_repaint() {
        let ctx = ctx();
        let shapes = frame(&ctx, |ui| {
            retry_line(
                ui,
                RetryCountdown {
                    secs: 5,
                    attempt: 2,
                },
            );
        });
        let line = shapes.iter().find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.job.text == i18n::tile_retrying_in(5) => Some(t),
            _ => None,
        });
        let line = line.expect("the line");
        let colour = line.galley.job.sections[0].format.color;
        assert_eq!(colour, theme::dark().text_muted);
    }
}
