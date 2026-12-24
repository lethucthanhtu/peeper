//! How placing by hand looks: the dashed outline of the camera, the arrow of its heading and the
//! line over the map.

use eframe::egui::{self, Pos2, Rect, Role, Sense, Shape, Stroke, Vec2};

use super::super::markers::{set_a11y, zoom};
use super::super::{bearing, mark, panels};
use super::RADIUS_PX;
use crate::ui::confirm::polite;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, ButtonKind, radius, size, space, text};

/// The dashed outline of a camera at `at`, with its name under it.
pub(super) fn paint(ui: &egui::Ui, rect: Rect, at: Pos2, name: &str, focused: bool) {
    let p = theme::palette();
    let painter = ui.painter_at(rect);
    painter.circle_filled(at, RADIUS_PX, p.bg_card);
    let ring: Vec<Pos2> = (0..=48u8)
        .map(|i| at + RADIUS_PX * Vec2::angled(f32::from(i) * std::f32::consts::TAU / 48.0))
        .collect();
    painter.extend(Shape::dashed_line(
        &ring,
        Stroke::new(1.5, p.accent),
        4.0,
        3.0,
    ));
    if focused {
        painter.circle_stroke(at, RADIUS_PX + 3.0, Stroke::new(2.0, p.accent));
    }
    let glyph = Rect::from_center_size(at, Vec2::splat(RADIUS_PX));
    icons::paint(&painter, glyph, Icon::Camera, p.accent);
    let name = painter.layout_no_wrap(name.to_owned(), theme::font_semibold(text::BODY_SM), p.text);
    let top = at + Vec2::new(-name.size().x / 2.0, RADIUS_PX + space::SM);
    let tag = Rect::from_min_size(top, name.size()).expand2(Vec2::new(space::XS, space::XXS));
    painter.rect_filled(tag, radius::MD, p.bg_card);
    painter.galley(top, name, p.text);
}

/// The dashed arrow of a heading from the camera at `centre` to `tip`, with `words` ("left · 270°")
/// beyond it. A screen reader hears the words again each time they change.
pub(super) fn arrow(
    ui: &egui::Ui,
    rect: Rect,
    centre: Pos2,
    yaw: f32,
    len: f32,
    words: &str,
    focused: bool,
) {
    let p = theme::palette();
    let painter = ui.painter_at(rect);
    let shaft = [
        bearing::tip(centre, yaw, RADIUS_PX),
        bearing::tip(centre, yaw, len),
    ];
    let stroke = Stroke::new(2.0, p.accent);
    painter.extend(Shape::dashed_line(&shaft, stroke, 4.0, 3.0));
    let head = mark::head(centre, yaw, len);
    painter.add(Shape::convex_polygon(head.to_vec(), p.accent, Stroke::NONE));
    if focused {
        painter.circle_stroke(shaft[1], RADIUS_PX, Stroke::new(2.0, p.accent));
    }
    let font = theme::font_semibold(text::BODY_SM);
    let galley = painter.layout_no_wrap(words.to_owned(), font, p.text);
    let pad = Vec2::new(space::XS, space::XXS);
    let far = len + RADIUS_PX + galley.size().x / 2.0;
    let room = Rect::from_min_max(
        rect.min + galley.size() / 2.0 + pad,
        rect.max - galley.size() / 2.0 - pad,
    );
    let middle = room.clamp(bearing::tip(centre, yaw, far));
    let tag = Rect::from_center_size(middle, galley.size());
    painter.rect_filled(tag.expand2(pad), radius::MD, p.bg_card);
    painter.galley(tag.min, galley, p.text);
    let id = egui::Id::unique(("map2d", "place", "heading"));
    let resp = ui.interact(tag, id, Sense::hover());
    set_a11y(ui, &resp, Role::Status, words, None);
    polite(ui, &resp);
}

/// The line at the top of the map, left of the zoom buttons, with a button when `button` names
/// one. Returns its box and the button.
pub(super) fn bar(
    ui: &mut egui::Ui,
    rect: Rect,
    line: &str,
    button: Option<&str>,
) -> (Rect, Option<egui::Response>) {
    let p = theme::palette();
    let painter = ui.painter_at(rect);
    let font = theme::font_semibold(text::BODY);
    let button_w = if let Some(word) = button {
        let word = painter.layout_no_wrap(word.to_owned(), font, p.accent);
        word.size().x + 2.0 * space::MD
    } else {
        0.0
    };
    let left_top = rect.min + Vec2::splat(space::SM);
    let width = zoom::stack(rect).left() - space::SM - left_top.x;
    let room = (width - button_w - 3.0 * space::SM).max(1.0);
    let line_galley = painter.layout(line.to_owned(), theme::font(text::BODY_SM), p.text, room);
    let height = line_galley.size().y.max(size::MIN_HIT) + 2.0 * space::XS;
    let whole = Rect::from_min_size(left_top, Vec2::new(width, height));
    // A click on the line itself picks no place.
    let id = egui::Id::unique(("map2d", "place", "hint"));
    let resp = ui.interact(whole, id, Sense::CLICK | Sense::DRAG);
    set_a11y(ui, &resp, Role::Status, line, None);
    polite(ui, &resp);
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        // egui gives bounds only to what takes the keyboard focus.
        node.set_bounds(egui::accesskit::Rect {
            x0: whole.min.x.into(),
            y0: whole.min.y.into(),
            x1: whole.max.x.into(),
            y1: whole.max.y.into(),
        });
    });
    painter.rect(
        whole,
        radius::CONTROL,
        p.bg_raised,
        Stroke::new(1.0, p.border_strong),
        egui::StrokeKind::Inside,
    );
    let text_y = whole.center().y - line_galley.size().y / 2.0;
    painter.galley(
        egui::pos2(whole.left() + space::SM, text_y),
        line_galley,
        p.text,
    );
    let Some(word) = button else {
        return (whole, None);
    };
    let spot = Rect::from_center_size(
        egui::pos2(whole.right() - space::XS - button_w / 2.0, whole.center().y),
        Vec2::new(button_w, size::MIN_HIT),
    );
    let shown = ui.scope_builder(egui::UiBuilder::new().max_rect(spot), |ui| {
        panels::button(ui, ButtonKind::Ghost, word)
    });
    (whole, Some(shown.inner))
}
