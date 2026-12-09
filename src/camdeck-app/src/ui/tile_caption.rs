//! The caption row of a tile: a soft scrim behind the name and chips, and the name's halo (UX-70).
//!
//! The scrim is a fade, not a strip: dark at the top edge of the tile, nothing at the bottom of
//! the caption row, clipped to the tile's rounded corners. At rest it is half as strong as
//! while the pointer is on the tile, so the caption reads on a bright picture without a flat
//! black bar over it. The halo stays as a second line of defence for thin strokes.

use eframe::egui::{self, Color32, Rect};

use super::theme;
use super::tile::picture_outline;

/// Where the name's halo copies sit, relative to the name: a 1 px dark outline on all four sides
/// and the four diagonals, so thin strokes stay closed on a bright picture.
pub const NAME_HALO: [egui::Vec2; 8] = [
    egui::vec2(0.0, 1.0),
    egui::vec2(1.0, 0.0),
    egui::vec2(-1.0, 0.0),
    egui::vec2(0.0, -1.0),
    egui::vec2(1.0, 1.0),
    egui::vec2(1.0, -1.0),
    egui::vec2(-1.0, 1.0),
    egui::vec2(-1.0, -1.0),
];

/// How strong the scrim is at rest, against 1.0 while the pointer is on the tile.
pub const REST_STRENGTH: f32 = 0.5;

/// The scrim colour at the top edge of the tile: the theme's soft scrim, weaker at rest.
pub fn scrim_color(hovered: bool) -> Color32 {
    let soft = theme::dark().scrim_soft;
    if hovered {
        soft
    } else {
        soft.gamma_multiply(REST_STRENGTH)
    }
}

/// The fade over the top of the picture, under the action bar: `scrim` at the tile's top edge
/// fading to nothing at the bottom of `bar`, clipped to the tile's rounded corners (radius
/// `r`) so it never pokes out.
pub fn caption_fade(painter: &egui::Painter, tile: Rect, bar: Rect, r: f32, scrim: Color32) {
    let outline = picture_outline(tile, bar, r);
    if outline.len() < 3 {
        return;
    }
    let alpha = |p: egui::Pos2| 1.0 - ((p.y - bar.min.y) / bar.height()).clamp(0.0, 1.0);
    let mut mesh = egui::Mesh::default();
    for &p in &outline {
        mesh.colored_vertex(p, scrim.gamma_multiply(alpha(p)));
    }
    // The outline is convex: a fan from its first point fills it.
    for i in 1..outline.len() as u32 - 1 {
        mesh.add_triangle(0, i, i + 1);
    }
    painter.add(egui::Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scrim_is_the_theme_token_and_half_as_strong_at_rest() {
        let soft = theme::dark().scrim_soft;
        assert_eq!(scrim_color(true), soft);
        let rest = scrim_color(false);
        assert!(rest.a() > 0, "there is a scrim at rest");
        assert!(rest.a() < soft.a(), "weaker than on hover");
        assert!(rest.a() >= soft.a() / 3, "still strong enough to help");
    }

    #[test]
    fn the_fade_ends_in_nothing_at_the_bottom_of_the_caption() {
        let tile = Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(220.0, 130.0));
        let bar = Rect::from_min_size(tile.min, egui::vec2(tile.width(), 30.0));
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            caption_fade(ui.painter(), tile, bar, 8.0, scrim_color(false));
        });
        out.textures_delta.clear();
        let mesh = out
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Mesh(m) => Some(m.clone()),
                _ => None,
            })
            .expect("a mesh");
        let top = mesh.vertices.iter().map(|v| v.color.a()).max().unwrap_or(0);
        assert_eq!(top, scrim_color(false).a());
        for v in &mesh.vertices {
            if v.pos.y >= bar.max.y - 0.01 {
                assert_eq!(v.color.a(), 0, "nothing at the bottom edge");
            }
        }
    }
}
