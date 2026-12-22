//! Zoom and pan of the flat map (audit D-map-03). The view starts fitted to the whole map; the
//! wheel, a pinch, a drag on the background, the `+`, `-` and Fit buttons and, with the map
//! surface focused, the `+`, `-`, `0` and arrow keys move it. The view lives in egui's temp
//! memory, so it is not saved, and starts fitted again on a rebuilt or another map.

use eframe::egui::{self, Key, Pos2, Rect, Role, Sense, Stroke, StrokeKind, UiBuilder, Vec2};

use camdeck_sitemap::model::SiteFile;

use super::set_a11y;
use crate::i18n::map::map2d_canvas;
use crate::i18n::map::scale as say;
use crate::ui::icons::{self, Icon};
use crate::ui::sitemap_view::canvas::Frame;
use crate::ui::theme;

/// The view never zooms out or in further than this, times the fitted view.
const MIN_ZOOM: f32 = 0.5;
const MAX_ZOOM: f32 = 16.0;
/// One press of `+` or `-` zooms by this factor.
const STEP: f32 = 1.25;
/// One arrow key press pans by this share of the canvas.
const PAN_SHARE: f32 = 0.1;
/// Zoom factor per pixel of wheel scroll, as a power of e.
const WHEEL_PER_PX: f32 = 0.002;
/// The side of the zoom buttons, pixels.
const BUTTON_PX: f32 = 32.0;
/// The side of the glyph on a zoom button, pixels.
const GLYPH_PX: f32 = 16.0;

/// What the canvas shows: the whole map, or a fixed place and scale the owner zoomed or panned
/// to. A fixed view stays put when a camera moves and the fitted box changes with it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum View {
    /// Fitted to the whole map.
    #[default]
    Fit,
    /// Site point `centre_m` (metres) at the centre of the canvas, `px_per_m` pixels a metre.
    At { centre_m: [f32; 2], px_per_m: f32 },
}

impl View {
    fn apply(self, fit: Frame) -> Frame {
        match self {
            View::Fit => fit,
            View::At { centre_m, px_per_m } => fit.at(centre_m, px_per_m),
        }
    }

    /// Zoomed by `factor`, the site point under screen point `at` kept in place.
    fn zoom_at(self, fit: Frame, factor: f32, at: Pos2) -> Self {
        let now = self.apply(fit);
        let site = now.to_site(at);
        let base = fit.px(1.0);
        let px_per_m = (now.px(1.0) * factor).clamp(base * MIN_ZOOM, base * MAX_ZOOM);
        let centre_m = now.at(now.centre_m(), px_per_m).pinned(site, at).centre_m();
        View::At { centre_m, px_per_m }
    }

    /// Moved with the map dragged `delta` pixels.
    fn dragged(self, fit: Frame, delta: Vec2) -> Self {
        if delta == Vec2::ZERO {
            return self;
        }
        let now = self.apply(fit);
        let px_per_m = now.px(1.0);
        let c = now.centre_m();
        View::At {
            centre_m: [c[0] - delta.x / px_per_m, c[1] + delta.y / px_per_m],
            px_per_m,
        }
    }

    /// The same places at the same spots after the canvas grew by `by` pixels at its right and
    /// bottom edge: a legend that gains or loses a row must not nudge the map.
    fn grown(self, by: Vec2) -> Self {
        match self {
            View::Fit => View::Fit,
            View::At { centre_m, px_per_m } => {
                let half = by * 0.5 / px_per_m;
                View::At {
                    centre_m: [centre_m[0] + half.x, centre_m[1] - half.y],
                    px_per_m,
                }
            }
        }
    }
}

/// Which map a stored view belongs to: a rebuilt or another map starts fitted again, while the
/// owner moving a camera keeps the view.
pub fn site_key(site: &SiteFile) -> egui::Id {
    egui::Id::NULL.with((&site.origin.camera.0, site.built_at))
}

fn view_id(ui: &egui::Ui) -> egui::Id {
    ui.scope_id().with("sitemap.view")
}

/// The stored view of map `site`, for a canvas of `size`.
fn load(ui: &egui::Ui, site: egui::Id, size: Vec2) -> View {
    let stored: Option<(egui::Id, View, Vec2)> = ui.data(|d| d.get_temp(view_id(ui)));
    stored
        .filter(|(key, ..)| *key == site)
        .map(|(_, view, before)| view.grown(size - before))
        .unwrap_or_default()
}

fn store(ui: &egui::Ui, site: egui::Id, size: Vec2, view: View) {
    ui.data_mut(|d| d.insert_temp(view_id(ui), (site, view, size)));
}

/// The frame the map is drawn in: `fit` zoomed and panned by the owner. Makes the background of
/// `rect` a focusable surface that takes the wheel, pinch, drag and keys.
pub fn frame(ui: &mut egui::Ui, rect: Rect, fit: Frame, site: egui::Id) -> Frame {
    let mut view = load(ui, site, rect.size());
    let resp = ui.interact(rect, view_id(ui), Sense::click_and_drag());
    set_a11y(ui, &resp, Role::Pane, say::surface(), None);
    if resp.clicked() {
        resp.request_focus();
    }
    if resp.dragged() {
        view = view.dragged(fit, resp.drag_delta());
    }
    if resp.contains_pointer() {
        let (pinch, wheel, pointer) = ui.input(|i| {
            (
                i.zoom_delta(),
                i.smooth_scroll_delta.y,
                i.pointer.hover_pos(),
            )
        });
        let factor = pinch * (wheel * WHEEL_PER_PX).exp();
        if let Some(at) = pointer.filter(|_| factor != 1.0) {
            view = view.zoom_at(fit, factor, at);
            // The wheel zoomed the map: a scroll area round it must not scroll as well.
            ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
        }
    }
    if resp.has_focus() {
        view = keys(ui, &resp, fit, rect, view);
    }
    theme::paint_focus_ring(ui, &resp, theme::radius::MD);
    store(ui, site, rect.size(), view);
    view.apply(fit)
}

/// Centres the view on site point `point` (metres), at the scale of `frame`, when it is drawn
/// outside `rect`: a camera reached with Tab is never focused off screen.
pub fn reveal(ui: &egui::Ui, rect: Rect, frame: &Frame, site: egui::Id, point: [f32; 2]) {
    if rect.contains(frame.to_screen(point)) {
        return;
    }
    let view = View::At {
        centre_m: point,
        px_per_m: frame.px(1.0),
    };
    store(ui, site, rect.size(), view);
    ui.ctx().request_repaint();
}

/// `+` and `-` zoom about the centre, `0` fits, the arrows pan a tenth of the canvas.
fn keys(ui: &egui::Ui, resp: &egui::Response, fit: Frame, rect: Rect, view: View) -> View {
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            resp.id,
            egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            },
        );
    });
    // Ctrl/Cmd or Alt with + - 0 belong to the app's own zoom, not the map.
    if ui.input(|i| i.modifiers.command || i.modifiers.alt) {
        return view;
    }
    let pressed = |key: Key| ui.input(|i| i.key_pressed(key));
    let mut view = view;
    if pressed(Key::Plus) || pressed(Key::Equals) {
        view = view.zoom_at(fit, STEP, rect.center());
    }
    if pressed(Key::Minus) {
        view = view.zoom_at(fit, 1.0 / STEP, rect.center());
    }
    if pressed(Key::Num0) {
        view = View::default();
    }
    let dx = f32::from(pressed(Key::ArrowRight)) - f32::from(pressed(Key::ArrowLeft));
    let dy = f32::from(pressed(Key::ArrowUp)) - f32::from(pressed(Key::ArrowDown));
    let step = rect.size() * PAN_SHARE;
    view.dragged(fit, Vec2::new(-dx * step.x, dy * step.y))
}

/// The margin kept free at each side of the fitted site, so the zoom stack never covers it.
pub const CLEAR_X: f32 = BUTTON_PX + 2.0 * theme::space::SM;

/// Where the zoom buttons sit on a map drawn in `rect`.
pub fn stack(rect: Rect) -> Rect {
    let pad = theme::space::SM;
    Rect::from_min_size(
        Pos2::new(rect.right() - pad - BUTTON_PX, rect.top() + pad),
        Vec2::new(BUTTON_PX, 3.0 * BUTTON_PX),
    )
}

/// The Zoom in, Zoom out and Fit buttons, stacked in that order at the top right of `rect`.
pub fn controls(ui: &mut egui::Ui, rect: Rect, fit: Frame, site: egui::Id) {
    let stack = stack(rect);
    let p = theme::palette();
    ui.painter().rect(
        stack,
        theme::radius::LG,
        p.bg_card,
        Stroke::new(1.0, p.border),
        StrokeKind::Outside,
    );
    for k in 1..3 {
        let y = stack.top() + k as f32 * BUTTON_PX;
        let line = [Pos2::new(stack.left(), y), Pos2::new(stack.right(), y)];
        ui.painter().line_segment(line, Stroke::new(1.0, p.border));
    }
    let mut view = load(ui, site, rect.size());
    let before = view;
    let group = UiBuilder::new()
        .max_rect(stack)
        .accessibility_role(Role::Group)
        .accessibility_label(map2d_canvas::zoom_group());
    ui.scope_builder(group, |ui| {
        let slot = |k: f32| {
            Rect::from_min_size(
                stack.min + Vec2::new(0.0, k * BUTTON_PX),
                Vec2::splat(BUTTON_PX),
            )
        };
        if button(ui, slot(0.0), "in", Icon::Plus, say::zoom_in()) {
            view = view.zoom_at(fit, STEP, rect.center());
        }
        if button(ui, slot(1.0), "out", Icon::Minus, say::zoom_out()) {
            view = view.zoom_at(fit, 1.0 / STEP, rect.center());
        }
        if button(ui, slot(2.0), "fit", Icon::Fullscreen, say::fit()) {
            view = View::default();
        }
    });
    if view != before {
        store(ui, site, rect.size(), view);
        ui.ctx().request_repaint();
    }
}

/// One zoom button in `rect` showing `icon`, named `name` for a screen reader and told apart
/// by `key`; whether it was clicked.
fn button(ui: &mut egui::Ui, rect: Rect, key: &str, icon: Icon, name: &str) -> bool {
    let resp = ui.interact(
        rect,
        ui.scope_id().with(("map2d", "zoom", key)),
        Sense::click(),
    );
    set_a11y(ui, &resp, Role::Button, name, None);
    let p = theme::palette();
    let ink = if resp.hovered() { p.text } else { p.text_muted };
    let glyph = Rect::from_center_size(rect.center(), Vec2::splat(GLYPH_PX));
    icons::paint(ui.painter(), glyph, icon, ink);
    theme::paint_focus_ring(ui, &resp, theme::radius::MD);
    resp.on_hover_text(name).clicked()
}

#[cfg(test)]
mod tests {
    use eframe::egui::{pos2, vec2};

    use super::*;

    fn fit() -> Frame {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0));
        Frame::fit(rect, [-10.0, -10.0], [10.0, 10.0])
    }

    /// How many times closer than the fitted view `view` is.
    fn zoom(view: View) -> f32 {
        view.apply(fit()).px(1.0) / fit().px(1.0)
    }

    #[test]
    fn a_canvas_that_grows_keeps_the_map_in_place() {
        let by = vec2(40.0, 18.0);
        let before = fit();
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0) + by);
        let after = Frame::fit(rect, [-10.0, -10.0], [10.0, 10.0]);
        let view = View::default().zoom_at(before, 2.0, pos2(300.0, 80.0));
        let at = view.apply(before).to_screen([3.0, 4.0]);
        let moved = view.grown(by).apply(after).to_screen([3.0, 4.0]);
        assert!((moved - at).length() < 1e-3, "{moved:?} vs {at:?}");
        assert_eq!(View::Fit.grown(by), View::Fit);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let at = pos2(300.0, 80.0);
        let site = fit().to_site(at);
        let view = View::default().zoom_at(fit(), 2.0, at);
        let moved = view.apply(fit()).to_screen(site);
        assert!((moved - at).length() < 1e-3, "{moved:?} vs {at:?}");
        assert!((zoom(view) - 2.0).abs() < 1e-5);
    }

    #[test]
    fn the_zoom_stays_within_its_limits() {
        let mut view = View::default();
        for _ in 0..40 {
            view = view.zoom_at(fit(), STEP, pos2(200.0, 150.0));
        }
        assert!((zoom(view) - MAX_ZOOM).abs() < 1e-3);
        for _ in 0..80 {
            view = view.zoom_at(fit(), 1.0 / STEP, pos2(200.0, 150.0));
        }
        assert!((zoom(view) - MIN_ZOOM).abs() < 1e-5);
    }

    #[test]
    fn dragging_moves_the_map_with_the_pointer() {
        let site = [1.0, 2.0];
        let before = fit().to_screen(site);
        let view = View::default().dragged(fit(), vec2(30.0, -20.0));
        let after = view.apply(fit()).to_screen(site);
        assert!((after - before - vec2(30.0, -20.0)).length() < 1e-3);
    }

    #[test]
    fn a_fixed_view_ignores_a_new_fit() {
        let view = View::default().zoom_at(fit(), 2.0, pos2(100.0, 100.0));
        let other = Frame::fit(
            Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0)),
            [-50.0, -50.0],
            [50.0, 50.0],
        );
        let (a, b) = (view.apply(fit()), view.apply(other));
        assert_eq!(a.centre_m(), b.centre_m());
        assert_eq!(a.px(1.0), b.px(1.0));
    }

    #[test]
    fn an_idle_frame_keeps_the_view_fitted() {
        assert_eq!(View::Fit.dragged(fit(), Vec2::ZERO), View::Fit);
    }

    #[test]
    fn a_stored_view_is_moved_by_the_change_of_the_canvas() {
        let view = View::default().zoom_at(fit(), 2.0, pos2(300.0, 80.0));
        let size = vec2(400.0, 300.0);
        let mut loaded = Vec::new();
        let steps = [vec2(40.0, 18.0), vec2(-40.0, -18.0)];
        egui_kittest::Harness::new_ui(|ui| {
            let site = egui::Id::unique("site");
            store(ui, site, size, view);
            loaded = steps.map(|by| load(ui, site, size + by)).to_vec();
        });
        assert_eq!(loaded, steps.map(|by| view.grown(by)));
        assert_ne!(loaded[0], view, "a fixed view follows the edge");
    }
}
