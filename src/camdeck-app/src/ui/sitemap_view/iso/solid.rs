//! The structures of the 3D view: each building or standalone wall drawn up from its outline.
//! The height the evidence is sure of is solid; the height it only allows is a ghost outline; a
//! structure with no height at all stays a flat dashed outline labelled "height unknown".
//!
//! The colour says where it came from (found by the cameras or set by the owner) and a structure
//! the build is unsure of is drawn fainter and says so in words.

use eframe::egui::{Align2, Color32, Pos2, Rect, Shape, Stroke, Vec2};

use camdeck_geo::ConfidenceLabel;
use camdeck_sitemap::model::{Provenance, Structure, StructureKind};

use super::project::{Iso, depth};
use super::scene::Out;
use crate::i18n::map::iso::{self as say, Word};
use crate::ui::sitemap_view::words;
use crate::ui::theme;

/// Below this confidence a found structure is drawn faint and its label says "rough".
pub const LOW_CONFIDENCE: f32 = 0.5;
/// Above this confidence a found structure's label says "good".
const HIGH_CONFIDENCE: f32 = 0.8;
/// Opacity of the solid side faces, and of the roof.
const SIDE_ALPHA: f32 = 0.35;
const ROOF_ALPHA: f32 = 0.55;
/// Opacity of the ghost (could be taller) outline.
const GHOST_ALPHA: f32 = 0.55;
/// Dash and gap of the ghost and unknown-height outlines, pixels.
const DASH_PX: f32 = 4.0;
/// The smallest box a structure can be focused in, pixels.
const MIN_HIT_PX: f32 = 24.0;

/// A structure a screen reader and the keyboard can reach: where it is and what it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// The [`Structure::id`].
    pub id: u32,
    /// The screen box around the drawn structure.
    pub rect: Rect,
    /// "Building 1, 2.5 to 4 m high, found by the cameras, rough".
    pub label: String,
}

/// The colour of a structure: blue when found by the cameras, grey when set by the owner,
/// fainter when the build is unsure of it.
fn colour(s: &Structure) -> Color32 {
    let p = theme::palette();
    let base = match s.source {
        Provenance::Detected => p.info,
        Provenance::Owner => p.text_muted,
    };
    if low(s) {
        base.gamma_multiply(0.6)
    } else {
        base
    }
}

/// Paints `s` into `out` and returns its reachable item; `ordinal` numbers it among its kind.
pub fn paint(out: &mut Out, iso: &Iso, s: &Structure, ordinal: usize) -> Option<Item> {
    if s.points.is_empty() {
        return None;
    }
    let colour = colour(s);
    let closed = s.is_closed() && s.points.len() >= 3;
    let solid = s.height.min_m.filter(|h| *h > 0.0);
    let ghost = s.height.max_m.filter(|h| *h > solid.unwrap_or(0.0));
    let ground = lift(iso, &s.points, 0.0);
    footprint(
        out,
        &ground,
        closed,
        colour,
        solid.is_none() && ghost.is_none(),
    );
    if let Some(h) = solid {
        faces(out, iso, s, closed, h, colour);
    }
    if let Some(top) = ghost {
        ghost_outline(out, iso, s, closed, solid.unwrap_or(0.0), top, colour);
    }
    let top = lift(iso, &s.points, ghost.or(solid).unwrap_or(0.0));
    let rect = Rect::from_points(&[ground, top].concat());
    caption(out, s, rect.center_top(), colour);
    let grow = Vec2::splat((MIN_HIT_PX - rect.width().min(rect.height())).max(0.0) * 0.5);
    Some(Item {
        id: s.id,
        rect: rect.expand2(grow),
        label: label(s, ordinal),
    })
}

/// "Building 1, 2.5 to 4 m high, found by the cameras, rough".
fn label(s: &Structure, ordinal: usize) -> String {
    let kind = say::t(match s.kind {
        StructureKind::Building => Word::Building,
        StructureKind::Wall => Word::Wall,
    });
    // A floor of 0 m says nothing: "at least 0 m" reads as unknown.
    let min = s.height.min_m.filter(|h| *h > 0.0).map(words::num);
    let max = s.height.max_m.map(words::num);
    let height = say::height(min.as_deref(), max.as_deref());
    format!("{kind} {ordinal}, {height}, {}", source(s))
}

/// "found by the cameras, rough" or "set by you".
fn source(s: &Structure) -> String {
    match s.source {
        Provenance::Owner => say::t(Word::Owner).to_owned(),
        Provenance::Detected => {
            let sure = if low(s) {
                ConfidenceLabel::Rough
            } else if s.confidence < HIGH_CONFIDENCE {
                ConfidenceLabel::Fair
            } else {
                ConfidenceLabel::Good
            };
            format!(
                "{}, {}",
                say::t(Word::Detected),
                words::word(sure).to_lowercase()
            )
        }
    }
}

fn low(s: &Structure) -> bool {
    s.source == Provenance::Detected && s.confidence < LOW_CONFIDENCE
}

/// The outline on the ground: dashed when the height is unknown, filled when it is a convex
/// building.
fn footprint(out: &mut Out, ground: &[Pos2], closed: bool, colour: Color32, unknown: bool) {
    let stroke = Stroke::new(1.5, colour);
    let path = ring(ground.to_vec(), closed);
    if unknown {
        out.shapes
            .extend(Shape::dashed_line(&path, stroke, DASH_PX, DASH_PX));
    } else {
        out.shapes.push(Shape::line(path, stroke));
    }
    if closed && convex(ground) {
        out.shapes.push(Shape::convex_polygon(
            ground.to_vec(),
            colour.gamma_multiply(0.12),
            Stroke::NONE,
        ));
    }
}

/// The side faces from the ground up to `z1`, far ones first, then the roof (a closed building)
/// or the top edge (a wall).
fn faces(out: &mut Out, iso: &Iso, s: &Structure, closed: bool, z1: f32, colour: Color32) {
    let stroke = Stroke::new(1.0, colour);
    let mut edges = edges(&s.points, closed);
    edges.sort_by(|a, b| depth(mid(*b)).total_cmp(&depth(mid(*a))));
    for (i, (a, b)) in edges.into_iter().enumerate() {
        // Alternate the shade a little so neighbouring faces read as corners.
        let alpha = SIDE_ALPHA + if i % 2 == 0 { 0.0 } else { 0.1 };
        out.shapes.push(Shape::convex_polygon(
            vec![
                iso.ground(a),
                iso.ground(b),
                iso.at([b[0], b[1], z1]),
                iso.at([a[0], a[1], z1]),
            ],
            colour.gamma_multiply(alpha),
            stroke,
        ));
    }
    let roof = lift(iso, &s.points, z1);
    if closed && convex(&roof) {
        out.shapes.push(Shape::convex_polygon(
            roof,
            colour.gamma_multiply(ROOF_ALPHA),
            stroke,
        ));
    } else if closed {
        out.shapes.push(Shape::closed_line(roof, stroke));
    } else {
        out.shapes.push(Shape::line(roof, stroke));
    }
}

/// The height the structure could also have: dashed edges from `z0` up to `z1`.
fn ghost_outline(
    out: &mut Out,
    iso: &Iso,
    s: &Structure,
    closed: bool,
    z0: f32,
    z1: f32,
    colour: Color32,
) {
    let stroke = Stroke::new(1.0, colour.gamma_multiply(GHOST_ALPHA));
    for p in &s.points {
        let up = [iso.at([p[0], p[1], z0]), iso.at([p[0], p[1], z1])];
        out.shapes
            .extend(Shape::dashed_line(&up, stroke, DASH_PX, DASH_PX));
    }
    let top = ring(lift(iso, &s.points, z1), closed);
    out.shapes
        .extend(Shape::dashed_line(&top, stroke, DASH_PX, DASH_PX));
}

/// The words above a structure: its source, and "height unknown" when nothing bounds it.
fn caption(out: &mut Out, s: &Structure, at: Pos2, colour: Color32) {
    let mut text = source(s);
    if s.height.min_m.is_none() && s.height.max_m.is_none() {
        text = format!("{}\n{text}", say::t(Word::HeightUnknown));
    }
    out.text(
        at - Vec2::new(0.0, 4.0),
        Align2::CENTER_BOTTOM,
        &text,
        colour,
    );
}

/// The outline's points at height `z`, on the screen.
fn lift(iso: &Iso, points: &[[f32; 2]], z: f32) -> Vec<Pos2> {
    points.iter().map(|p| iso.at([p[0], p[1], z])).collect()
}

/// `path` with its first point repeated at the end when it is closed.
fn ring(mut path: Vec<Pos2>, closed: bool) -> Vec<Pos2> {
    if closed && let Some(&first) = path.first() {
        path.push(first);
    }
    path
}

/// The outline's edges, joining the last point to the first when it is closed.
fn edges(points: &[[f32; 2]], closed: bool) -> Vec<([f32; 2], [f32; 2])> {
    let mut out: Vec<_> = points.windows(2).map(|w| (w[0], w[1])).collect();
    if closed && let (Some(&a), Some(&b)) = (points.last(), points.first()) {
        out.push((a, b));
    }
    out
}

fn mid((a, b): ([f32; 2], [f32; 2])) -> [f32; 2] {
    [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5]
}

/// Whether the polygon turns the same way at every corner (egui fills only convex shapes).
fn convex(points: &[Pos2]) -> bool {
    let n = points.len();
    if n < 3 {
        return false;
    }
    let mut sign = 0.0_f32;
    for i in 0..n {
        let (a, b, c) = (points[i], points[(i + 1) % n], points[(i + 2) % n]);
        let cross = (b - a).x * (c - b).y - (b - a).y * (c - b).x;
        if cross.abs() < f32::EPSILON {
            continue;
        }
        if sign != 0.0 && cross.signum() != sign {
            return false;
        }
        sign = cross.signum();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_square_is_convex_and_an_l_is_not() {
        let p = |x, y| Pos2::new(x, y);
        assert!(convex(&[p(0., 0.), p(1., 0.), p(1., 1.), p(0., 1.)]));
        let l = [
            p(0., 0.),
            p(2., 0.),
            p(2., 1.),
            p(1., 1.),
            p(1., 2.),
            p(0., 2.),
        ];
        assert!(!convex(&l));
    }

    #[test]
    fn a_closed_outline_has_an_edge_back_to_the_start() {
        let pts = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]];
        assert_eq!(edges(&pts, true).len(), 3);
        assert_eq!(edges(&pts, false).len(), 2);
    }
}
