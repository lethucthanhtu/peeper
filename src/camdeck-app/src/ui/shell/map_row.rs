//! The Map row at the top of the sidebar camera list.

use eframe::egui::{self, Sense};

use super::GROUP_H;
use crate::i18n::{self, Key};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, radius, space, text};

/// The height the line of placed cameras adds.
const PLACED_H: f32 = 16.0;

/// Compact button at the top of the sidebar list that opens/toggles the Map screen
/// (ADR-0070). Always shown, so users can reach the map before creating areas.
/// `placed` ("2/3 cameras placed") is a second, muted line, left out when there is no map.
/// `focus` moves keyboard focus to it; returns whether it was clicked.
pub(super) fn show(ui: &mut egui::Ui, active: bool, placed: Option<&str>, focus: bool) -> bool {
    let title = i18n::t(Key::MapTitle);
    let extra = placed.map_or(0.0, |_| PLACED_H);
    let height = GROUP_H + extra;
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, title));
    if let Some(placed) = placed {
        ui.ctx()
            .accesskit_node_builder(resp.id, |node| node.set_description(placed));
    }
    if ui.is_rect_visible(rect) {
        let pal = theme::palette();
        let p = ui.painter();
        let r = egui::CornerRadius::same(radius::MD);
        if active {
            p.rect_filled(rect, r, pal.accent_soft);
        } else if resp.hovered() {
            p.rect_filled(rect, r, pal.bg_hover);
        }
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + space::MD + 6.0, rect.center().y),
            egui::vec2(14.0, 14.0),
        );
        let fg = if active {
            pal.accent
        } else if resp.hovered() {
            pal.text
        } else {
            pal.text_muted
        };
        icons::paint(p, icon_rect, Icon::Areas, fg);
        let left = icon_rect.right() + space::SM;
        // With a second line, the two are centred together.
        p.text(
            egui::pos2(left, rect.center().y - extra / 2.0),
            egui::Align2::LEFT_CENTER,
            title,
            theme::font_semibold(text::BODY_SM),
            if active { pal.accent } else { pal.text },
        );
        if let Some(placed) = placed {
            p.text(
                egui::pos2(left, rect.center().y + extra / 2.0),
                egui::Align2::LEFT_CENTER,
                placed,
                theme::font(text::CAPTION),
                pal.text_muted,
            );
        }
        theme::paint_focus_ring(ui, &resp, radius::MD);
    }
    if focus {
        resp.request_focus();
    }
    resp.clicked()
}

#[cfg(test)]
mod tests {
    use eframe::egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT as _, Queryable};

    use super::*;
    use crate::i18n::Lang;
    use crate::i18n::map::map2d_cards;
    use crate::ui::theme::size;

    fn row(placed: Option<&'static str>) -> Harness<'static> {
        row_at(placed.map(str::to_owned), f32::INFINITY)
    }

    /// The row in a list no wider than `width`.
    fn row_at(placed: Option<String>, width: f32) -> Harness<'static> {
        let ui = move |ui: &mut egui::Ui| {
            ui.set_max_width(width.min(ui.available_width()));
            show(ui, false, placed.as_deref(), false);
        };
        let mut harness = Harness::builder()
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui(ui);
        harness.run();
        harness
    }

    #[test]
    fn the_row_says_how_many_cameras_are_placed() {
        let harness = row(Some("2/3 cameras placed"));
        let title = i18n::t(Key::MapTitle);
        // The count is a description: the name stays the title whatever the count is.
        let row = harness.get_by_role_and_label(Role::Button, title);
        let said = row.accesskit_node().data().description();
        assert_eq!(said, Some("2/3 cameras placed"));
        let tall = row.rect();
        assert!(tall.height() > GROUP_H, "{tall:?}");
    }

    #[test]
    fn the_row_with_no_map_is_one_line() {
        let harness = row(None);
        let title = i18n::t(Key::MapTitle);
        let rect = harness.get_by_role_and_label(Role::Button, title).rect();
        assert_eq!(rect.height(), GROUP_H);
    }

    /// The widths the row has in the sidebar: the panel has one fixed width, less its margin and
    /// border and the 1 px line egui draws at its edge, and a list too long for the window gives
    /// up the scroll bar's gutter. A closed sidebar draws no row at all.
    fn sidebar_widths() -> [f32; 2] {
        let bar = theme::scroll_style();
        let gutter = bar.bar_inner_margin + bar.bar_width + bar.bar_outer_margin;
        let whole = size::LIST_W - 2.0 * (space::MD + 1.0) - 1.0;
        [whole, whole - gutter]
    }

    /// Where the text `words` is painted.
    fn painted(harness: &Harness<'_>, words: &str) -> egui::Rect {
        let shapes = &harness.output().shapes;
        let texts = shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == words => {
                assert!(!t.galley.elided, "{words:?} is cut");
                Some(t.galley.rect.translate(t.pos.to_vec2()))
            }
            _ => None,
        });
        let found: Vec<_> = texts.collect();
        assert_eq!(found.len(), 1, "{words:?} is painted once");
        found[0]
    }

    #[test]
    fn both_lines_fit_the_row_at_every_sidebar_width() {
        for lang in [Lang::En, Lang::Vi] {
            i18n::set_lang(lang);
            for width in sidebar_widths() {
                let count = map2d_cards::placed(12, 34);
                let harness = row_at(Some(count.clone()), width);
                let name = i18n::t(Key::MapTitle);
                let row = harness.get_by_role_and_label(Role::Button, name).rect();
                assert_eq!(row.width(), width);
                let title = painted(&harness, name);
                let line = painted(&harness, &count);
                let inside = row.shrink2(egui::vec2(space::SM, 0.0));
                let icon_right = row.left() + space::MD + 6.0 + 7.0;
                for text in [title, line] {
                    assert!(inside.contains_rect(text), "{lang:?} {text:?} {row:?}");
                    assert!(text.left() >= icon_right, "{lang:?} {text:?} {row:?}");
                }
                assert!(title.bottom() <= line.top(), "{title:?} {line:?}");
            }
        }
        i18n::set_lang(Lang::En);
    }
}
