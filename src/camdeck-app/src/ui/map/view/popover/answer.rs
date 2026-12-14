//! The two answers of the popover, drawn as a radio group: a dot, the words and arrow keys.

use camdeck_sitemap::model::Mount;
use eframe::egui::{self, Id, Key, Sense, Vec2, accesskit::Role};

use super::Open;
use crate::ui::theme::{self, radius, space, text};

/// Height of an answer, pixels (mockup `.ropt`).
const ANSWER_H: f32 = 36.0;
/// Radius of an answer's dot, pixels.
const DOT_R: f32 = 7.0;

/// One answer: a 36 px row with a dot, checked when it is the picked one.
pub(super) fn answer(
    ui: &mut egui::Ui,
    open: &mut Open,
    mount: Mount,
    words: &str,
    w: f32,
) -> egui::Response {
    let p = theme::palette();
    let checked = open.choice == mount;
    let (_, rect) = ui.allocate_space(Vec2::new(w, ANSWER_H));
    let id = Id::unique(("map2d", "correct-answer", mount == Mount::Indoor));
    let resp = ui.interact(rect, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(Role::RadioButton, true, checked, words));
    if resp.clicked() {
        open.choice = mount;
    }
    if checked && open.focus {
        resp.request_focus();
        open.focus = !resp.has_focus();
    }
    let (fill, edge, ink) = if checked {
        (p.accent_soft, p.accent, p.accent)
    } else {
        (egui::Color32::TRANSPARENT, p.border, p.text_muted)
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        radius::CONTROL,
        fill,
        egui::Stroke::new(1.0, edge),
        egui::StrokeKind::Inside,
    );
    let dot = egui::pos2(rect.left() + space::S10 + DOT_R, rect.center().y);
    painter.circle_stroke(
        dot,
        DOT_R,
        egui::Stroke::new(1.5, if checked { p.accent } else { p.border_strong }),
    );
    if checked {
        painter.circle_filled(dot, DOT_R / 2.0, p.accent);
    }
    let at = egui::pos2(dot.x + DOT_R + space::SM, rect.center().y);
    painter.text(
        at,
        egui::Align2::LEFT_CENTER,
        words,
        theme::font_semibold(text::BODY_SM),
        ink,
    );
    theme::paint_focus_ring(ui, &resp, radius::CONTROL);
    resp
}

/// With an answer focused, an arrow key picks and focuses the other one, as in a radio group.
pub(super) fn arrows(ui: &egui::Ui, open: &mut Open, answers: &[egui::Response; 2]) {
    let Some(at) = answers.iter().position(egui::Response::has_focus) else {
        return;
    };
    let filter = egui::EventFilter {
        horizontal_arrows: true,
        vertical_arrows: true,
        ..Default::default()
    };
    ui.memory_mut(|m| m.set_focus_lock_filter(answers[at].id, filter));
    let keys = [
        Key::ArrowLeft,
        Key::ArrowRight,
        Key::ArrowUp,
        Key::ArrowDown,
    ];
    if ui.input(|i| keys.iter().any(|k| i.key_pressed(*k))) {
        let other = 1 - at;
        open.choice = if other == 0 {
            Mount::Indoor
        } else {
            Mount::Outdoor
        };
        answers[other].request_focus();
        ui.ctx().request_repaint();
    }
}
