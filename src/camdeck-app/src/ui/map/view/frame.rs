//! The framed canvas of the 2D map, built or empty: the ground with its dot grid, and the footer
//! under it with the legend and the caption. The zoom stack and the scale bar are drawn by the map
//! itself, which knows the view.

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Vec2};

use crate::i18n::map::map2d_canvas as say;
use crate::ui::theme::{self, text};

/// The height of one legend row and of the caption line, pixels.
pub(crate) const ROW_H: f32 = 18.0;
/// Space between the map and the footer, pixels.
const FOOT_GAP: f32 = 8.0;
/// The width kept free at the right of the footer for the scale bar, pixels.
pub(crate) const SCALE_W: f32 = 170.0;
/// The side of a legend swatch, pixels.
const SWATCH_PX: f32 = 12.0;
/// Space between a swatch and its words, and between two entries, pixels.
const SWATCH_GAP: f32 = 6.0;
const ENTRY_GAP: f32 = 14.0;
/// Rounding of the ground, pixels.
pub(crate) const GROUND_ROUND: u8 = 8;
/// Spacing and radius of the dots of the ground, pixels.
const DOT_STEP: f32 = 24.0;
const DOT_R: f32 = 0.8;

/// What a legend swatch looks like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Swatch {
    /// A wedge of a cone drawn whole, in this colour.
    Cone(Color32),
    /// A cone whose reach is not sure: a dashed outline.
    Dashed(Color32),
    /// How far a camera can turn: a hatched wedge with a dashed edge.
    Sweep(Color32),
    /// A camera chip: square for inside, round otherwise.
    Chip { colour: Color32, square: bool },
    /// A blind spot the owner drew: a tinted square.
    Spot(Color32),
}

/// One entry of the legend: a swatch and what it means.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Entry {
    pub swatch: Swatch,
    pub words: &'static str,
}

/// Cuts `rect` into the map on top and the footer under it, tall enough for the legend rows
/// that `entries` need beside the scale bar, and the caption. It always keeps room for two rows,
/// so the map does not move when the legend changes between none, one and two rows. A legend of
/// three rows or more makes the footer taller and the map shorter.
pub(crate) fn split(ui: &egui::Ui, rect: Rect, entries: &[Entry]) -> (Rect, Rect) {
    let rows = rows(ui, rect.width() - SCALE_W, entries).len().max(2);
    let foot_h = (rows as f32 + 1.0) * ROW_H;
    let mut map = rect;
    map.max.y = (rect.max.y - foot_h - FOOT_GAP).max(rect.min.y);
    let mut foot = rect;
    foot.min.y = rect.max.y - foot_h;
    (map, foot)
}

/// The legend entries laid out in rows no wider than `width`, in reading order.
fn rows(ui: &egui::Ui, width: f32, entries: &[Entry]) -> Vec<Vec<(Entry, f32)>> {
    let mut rows: Vec<Vec<(Entry, f32)>> = Vec::new();
    let mut used = 0.0;
    for entry in entries {
        let w = SWATCH_PX + SWATCH_GAP + words_width(ui, entry.words);
        let fits = !rows.is_empty() && used + ENTRY_GAP + w <= width;
        if !fits {
            rows.push(Vec::new());
            used = -ENTRY_GAP;
        }
        used += ENTRY_GAP + w;
        if let Some(row) = rows.last_mut() {
            row.push((*entry, w));
        }
    }
    rows
}

fn words_width(ui: &egui::Ui, words: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(words.to_owned(), theme::font(text::CAPTION), Color32::WHITE)
        .size()
        .x
}

/// Paints the ground of the map over `rect`: a dark fill with a dot grid and no edge, since a
/// line round it would read as a wall. The grid goes through `origin`, so it moves with the map.
pub(crate) fn ground(painter: &egui::Painter, rect: Rect, origin: Pos2) {
    let p = theme::palette();
    painter.rect_filled(rect, GROUND_ROUND, p.bg_app);
    let first = |edge: f32, at: f32| edge + (at - edge).rem_euclid(DOT_STEP);
    let mut y = first(rect.top(), origin.y);
    while y < rect.bottom() {
        let mut x = first(rect.left(), origin.x);
        while x < rect.right() {
            painter.circle_filled(Pos2::new(x, y), DOT_R, p.border);
            x += DOT_STEP;
        }
        y += DOT_STEP;
    }
}

/// Paints the legend and the caption at the left of the footer `rect`, and names the legend for
/// a screen reader: "Legend: Defined field of view, Inside, Outside."
pub(crate) fn legend(ui: &mut egui::Ui, rect: Rect, entries: &[Entry]) {
    let p = theme::palette();
    let painter = ui.painter_at(rect);
    let rows = rows(ui, rect.width() - SCALE_W, entries);
    let mut y = rect.top();
    for row in &rows {
        let mut x = rect.left();
        for (entry, w) in row {
            let swatch = Rect::from_min_size(
                Pos2::new(x, y + (ROW_H - SWATCH_PX) * 0.5),
                Vec2::splat(SWATCH_PX),
            );
            paint_swatch(&painter, swatch, entry.swatch);
            let at = Pos2::new(swatch.right() + SWATCH_GAP, y + ROW_H * 0.5);
            painter.text(
                at,
                egui::Align2::LEFT_CENTER,
                entry.words,
                theme::font(text::CAPTION),
                p.text_muted,
            );
            x += w + ENTRY_GAP;
        }
        y += ROW_H;
    }
    painter.text(
        Pos2::new(rect.left(), y + ROW_H * 0.5),
        egui::Align2::LEFT_CENTER,
        say::caption(),
        theme::font(text::CAPTION),
        p.text_faint,
    );
    let block = Rect::from_min_max(rect.min, Pos2::new(rect.right() - SCALE_W, y));
    let names: Vec<&str> = entries.iter().map(|e| e.words).collect();
    let name = format!("{}: {}.", say::legend(), names.join(", "));
    let resp = ui.interact(
        block,
        ui.scope_id().with(("map2d", "legend")),
        Sense::hover(),
    );
    // Read like a plain label: AccessKit keeps a label's text in its value.
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &name));
}

fn paint_swatch(painter: &egui::Painter, rect: Rect, swatch: Swatch) {
    match swatch {
        Swatch::Cone(colour) => {
            let pts = vec![rect.left_bottom(), rect.right_top(), rect.right_bottom()];
            painter.add(Shape::convex_polygon(
                pts,
                colour.gamma_multiply(0.3),
                Stroke::new(1.5, colour),
            ));
        }
        Swatch::Dashed(colour) => {
            let pts = [
                rect.left_bottom(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
            ];
            painter.extend(Shape::dashed_line(&pts, Stroke::new(1.5, colour), 3.0, 2.0));
        }
        Swatch::Sweep(colour) => {
            painter.rect_filled(rect, 0.0, colour.gamma_multiply(0.1));
            let hatch = Stroke::new(1.0, colour.gamma_multiply(0.7));
            painter.line_segment([rect.left_center(), rect.center_bottom()], hatch);
            painter.line_segment([rect.left_top(), rect.right_bottom()], hatch);
            painter.line_segment([rect.center_top(), rect.right_center()], hatch);
            let edge = [
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
                rect.left_top(),
            ];
            let line = Stroke::new(1.0, colour);
            painter.extend(Shape::dashed_line(&edge, line, 3.0, 2.0));
        }
        Swatch::Chip { colour, square } => {
            if square {
                painter.rect_filled(rect, 3, colour);
            } else {
                painter.circle_filled(rect.center(), SWATCH_PX * 0.5, colour);
            }
        }
        Swatch::Spot(colour) => {
            painter.rect(
                rect,
                2,
                colour.gamma_multiply(0.35),
                Stroke::new(1.0, colour),
                StrokeKind::Inside,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;

    use super::*;

    const ENTRY: Entry = Entry {
        swatch: Swatch::Spot(Color32::WHITE),
        words: "Blind spot",
    };

    /// The rows of a legend of `n` entries in a footer with room for two entries a row, and the
    /// map and footer it is split into.
    fn split_for(n: usize) -> (usize, Rect, Rect) {
        let mut got = None;
        let mut harness = Harness::builder()
            .with_context_setup(|ctx| {
                crate::i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui(|ui| {
                let entry = SWATCH_PX + SWATCH_GAP + words_width(ui, ENTRY.words);
                let width = SCALE_W + 2.5 * entry + ENTRY_GAP;
                let rect = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(width, 400.0));
                let entries = vec![ENTRY; n];
                let (map, foot) = split(ui, rect, &entries);
                got = Some((rows(ui, width - SCALE_W, &entries).len(), map, foot));
            });
        harness.run();
        drop(harness);
        got.expect("one frame")
    }

    #[test]
    fn the_map_stays_put_for_a_legend_of_up_to_two_rows() {
        let (one_row, one_map, one_foot) = split_for(2);
        let (two_rows, two_map, two_foot) = split_for(4);
        assert_eq!((one_row, two_rows), (1, 2));
        assert_eq!(one_map, two_map);
        assert_eq!(one_foot, two_foot);
        assert_eq!(split_for(0).1, two_map);
    }

    #[test]
    fn a_legend_of_three_rows_makes_the_map_shorter() {
        let (rows, map, _) = split_for(6);
        assert_eq!(rows, 3);
        assert_eq!(map.height(), split_for(4).1.height() - ROW_H);
    }
}
