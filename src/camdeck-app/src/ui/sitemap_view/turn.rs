//! The heading arrow on the map. While Build map asks which way a camera looks, an arrow stands
//! on that camera and the owner turns it: drag the head, or focus it and press Left and Right
//! (5 degrees a press, 15 with Shift). A screen reader finds it as a slider named
//! "Heading of {camera}: {deg} degrees, {compass}" that its Increment and Decrement actions turn.

use eframe::egui::{self, Key, Pos2, Rect, Sense, Shape, Stroke, Vec2, accesskit};

use super::bearing::{self, Draft};
use super::canvas::Frame;
use super::facing;
use super::markers::Ctx;
use crate::i18n::{self, Key as Text};
use crate::ui::story_card::text::fill;
use crate::ui::theme::{self, radius};

/// Length of the arrow from the camera to its head, pixels.
const ARROW_PX: f32 = 48.0;
/// The side of the box the head can be grabbed in, pixels (a finger).
const HANDLE_PX: f32 = 32.0;
/// Length of the arrow head, pixels.
const HEAD_PX: f32 = 12.0;
/// Width of the arrow shaft, pixels.
const SHAFT_PX: f32 = 3.0;

/// Draws the arrow of `draft` on its camera, turns the draft by drag, keys or a screen reader,
/// and describes the arrow for a screen reader. Draws nothing when the camera is not on the map.
pub fn arrow(ui: &mut egui::Ui, cx: &Ctx, frame: &Frame, draft: &mut Draft) {
    let Some(at) = crate::sitemap::zones::position(cx.site, draft.cam()) else {
        return;
    };
    let centre = frame.to_screen(at);
    let head = bearing::tip(centre, draft.deg, ARROW_PX);
    let id = ui.scope_id().with("sitemap.heading.arrow");
    let resp = ui.interact(
        Rect::from_center_size(head, Vec2::splat(HANDLE_PX)),
        id,
        Sense::click_and_drag(),
    );
    if resp.dragged() {
        if let Some(to) = resp
            .interact_pointer_pos()
            .and_then(|p| bearing::bearing_deg(centre, p))
        {
            draft.deg = to;
        }
        ui.ctx().request_repaint();
    }
    let steps = key_steps(ui, &resp) + action_steps(ui, &resp);
    if steps != 0 {
        let shift = ui.input(|i| i.modifiers.shift);
        draft.deg = bearing::turned(draft.deg, steps, shift);
    }
    describe(ui, cx, &resp, draft);
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    paint(ui, centre, draft.deg, resp.hovered() || resp.dragged());
    theme::paint_focus_ring(ui, &resp, radius::MD);
}

/// Right-arrow presses minus Left-arrow presses while the arrow has focus. The arrow keys stay
/// with the arrow, so they do not move focus to another widget.
fn key_steps(ui: &egui::Ui, resp: &egui::Response) -> i32 {
    if !resp.has_focus() {
        return 0;
    }
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            resp.id,
            egui::EventFilter {
                horizontal_arrows: true,
                ..Default::default()
            },
        );
    });
    let presses = |key: Key| ui.input(|i| i.num_presses(key)) as i32;
    presses(Key::ArrowRight) - presses(Key::ArrowLeft)
}

/// Increments minus decrements a screen reader asked for on the arrow.
fn action_steps(ui: &egui::Ui, resp: &egui::Response) -> i32 {
    let asked = |action| ui.input(|i| i.num_accesskit_action_requests(resp.id, action)) as i32;
    asked(accesskit::Action::Increment) - asked(accesskit::Action::Decrement)
}

/// The slider a screen reader sees: its name carries the heading in degrees and in words.
fn describe(ui: &egui::Ui, cx: &Ctx, resp: &egui::Response, draft: &Draft) {
    let label = fill(
        Text::SmHeadingArrowA11y,
        &[
            ("camera", &cx.name(draft.cam())),
            ("deg", &bearing::shown_deg(draft.deg).to_string()),
            (
                "compass",
                facing::compass_word(bearing::Compass::of(draft.deg)),
            ),
        ],
    );
    resp.widget_info(|| {
        egui::WidgetInfo::slider(true, f64::from(bearing::shown_deg(draft.deg)), &label)
    });
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_min_numeric_value(0.0);
        node.set_max_numeric_value(359.0);
        node.set_numeric_value_step(f64::from(bearing::STEP_DEG));
        node.set_description(i18n::t(Text::SmHeadingArrowHint).to_owned());
        node.add_action(accesskit::Action::Increment);
        node.add_action(accesskit::Action::Decrement);
    });
}

/// The ring the head moves on, the shaft, the head and a soft halo that shows it can be grabbed.
fn paint(ui: &egui::Ui, centre: Pos2, deg: f32, active: bool) {
    let colour = theme::palette().accent;
    let painter = ui.painter();
    let head = bearing::tip(centre, deg, ARROW_PX);
    let base = bearing::tip(centre, deg, ARROW_PX - HEAD_PX);
    let side = bearing::tip(Pos2::ZERO, deg + 90.0, HEAD_PX * 0.5).to_vec2();
    painter.circle_stroke(
        centre,
        ARROW_PX,
        Stroke::new(1.0, colour.gamma_multiply(0.35)),
    );
    let halo = if active { 0.35 } else { 0.18 };
    painter.circle_filled(head, HANDLE_PX * 0.5, colour.gamma_multiply(halo));
    painter.line_segment([centre, base], Stroke::new(SHAFT_PX, colour));
    painter.add(Shape::convex_polygon(
        vec![head, base + side, base - side],
        colour,
        Stroke::NONE,
    ));
}
