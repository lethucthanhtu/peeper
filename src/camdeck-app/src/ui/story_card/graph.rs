//! The schematic camera graph: cameras on a circle, a solid line between linked cameras and a
//! dashed one while a pair is still learning. Not a map; the lines below it say the same in
//! words, so the drawing is decoration for screen readers.

use std::f32::consts::TAU;

use eframe::egui::{self, Align2, FontId, Pos2, Stroke};

use camdeck_sitemap::CameraKey;

use super::text;
use crate::i18n::{self, Key};
use crate::story::site::{Learned, Site};
use crate::ui::theme::{self, space};

/// Height of the drawing.
const HEIGHT: f32 = 160.0;
/// Radius of a camera dot.
const DOT: f32 = 5.0;

/// The graph and its lines, as one labelled group.
pub fn show(ui: &mut egui::Ui, site: &Site) {
    let title = i18n::t(Key::StoryCameras);
    ui.scope_builder(
        egui::UiBuilder::new()
            .accessibility_role(egui::Role::Group)
            .accessibility_label(title),
        |ui| {
            ui.label(egui::RichText::new(title).font(theme::font_semibold(theme::text::BODY_SM)));
            if !site.cameras.is_empty() {
                draw(ui, site);
            }
            let p = theme::palette();
            for line in text::graph_lines(site) {
                ui.label(
                    egui::RichText::new(line)
                        .size(theme::text::CAPTION)
                        .color(p.text_muted),
                );
            }
        },
    );
}

fn draw(ui: &mut egui::Ui, site: &Site) {
    let p = theme::palette();
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, HEIGHT), egui::Sense::hover());
    let center = rect.center();
    let radius = (rect.height() / 2.0 - space::LG).max(space::SM);
    let n = site.cameras.len();
    let pos = |i: usize| -> Pos2 {
        if n == 1 {
            return center;
        }
        let a = TAU * small(i) / small(n) - TAU / 4.0;
        center + radius * egui::vec2(a.cos(), a.sin())
    };
    let at = |key: &CameraKey| site.cameras.iter().position(|c| c.key == *key).map(pos);
    let painter = ui.painter_at(rect);
    for link in &site.links {
        let (Some(a), Some(b)) = (at(&link.a), at(&link.b)) else {
            continue;
        };
        match link.learned {
            Learned::Linked => {
                painter.line_segment([a, b], Stroke::new(2.0, p.accent));
            }
            Learned::Learning { .. } => {
                painter.extend(egui::Shape::dashed_line(
                    &[a, b],
                    Stroke::new(1.0, p.text_faint),
                    4.0,
                    4.0,
                ));
            }
        }
    }
    for (i, cam) in site.cameras.iter().enumerate() {
        let c = pos(i);
        let fill = if cam.hold.is_some() {
            p.warning
        } else {
            p.text_muted
        };
        painter.circle_filled(c, DOT, fill);
        painter.text(
            c + egui::vec2(0.0, DOT + space::XXS),
            Align2::CENTER_TOP,
            &cam.name,
            FontId::proportional(theme::text::CAPTION),
            p.text,
        );
    }
}

/// A camera count or index as `f32`; there are never 65 536 cameras.
fn small(i: usize) -> f32 {
    f32::from(u16::try_from(i).unwrap_or(u16::MAX))
}
