//! The turning range of a PTZ camera on the map (ADR-0078 M2D-15): a light hatched wedge under
//! the cones, over everything a scan saw the camera cover.
//!
//! The range is kept relative to the home position, from the left edge of the leftmost picture to
//! the right edge of the rightmost one, so no field of view is added here. It hangs on the stored
//! heading of the home view: a camera that turns moves its cone, never this wedge.

use eframe::egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, Vec2};

use camdeck_geo::ConfidenceLabel;
use camdeck_sitemap::model::{PanReach, SiteFile};
use camdeck_sitemap::{CameraKey, View};

use super::canvas::{self, EDGE_ALPHA, FOUND_ALPHA, Frame};
use super::markers::Ctx;
use crate::sitemap::reach_m;
use crate::ui::theme;

/// A full turn, degrees.
const TURN_DEG: f32 = 360.0;
/// Widest step between two points of the arc, degrees.
const STEP_DEG: f32 = 5.0;
/// Space between two hatch lines, pixels.
const HATCH_PX: f32 = 8.0;
/// Opacity of the hatch lines.
const HATCH_ALPHA: f32 = 0.7;
const LINE_PX: f32 = 1.5;
/// Dash and gap of the edge, pixels.
const DASH_PX: [f32; 2] = [5.0, 4.0];

/// The scanned range of `camera` when it is good enough to show. A rough one counts as unknown
/// (ADR-0078, section 5a), and so does one a damaged file holds.
pub(super) fn known<'a>(site: &'a SiteFile, camera: &CameraKey) -> Option<&'a PanReach> {
    site.reach.get(camera).filter(|r| {
        let span = r.to_deg - r.from_deg;
        r.from_deg.is_finite()
            && span > 0.0
            && span <= TURN_DEG
            && r.label() != ConfidenceLabel::Low
    })
}

/// One wedge of the map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TurnRange {
    /// Where the camera is, metres.
    apex: [f32; 2],
    /// The left end, degrees clockwise from map up.
    from_deg: f32,
    /// How far it goes to the right of `from_deg`, degrees.
    span_deg: f32,
    /// How far the camera sees, metres.
    reach: f32,
    /// Neither the reach in metres is rough nor the home heading a guess
    /// (`SiteFile::heading_guessed`). Otherwise only the edge and a faint fill are drawn.
    sure: bool,
}

/// The wedges to draw: one per PTZ camera on the map with a [`known`] range.
pub(super) fn ranges(cx: &Ctx) -> Vec<TurnRange> {
    let home = cx.site.cameras.iter().filter(|(view, pose)| {
        view.view == View::Home && cx.turns(&view.camera) && cx.on_map(view, pose)
    });
    home.filter_map(|(view, pose)| {
        let range = known(cx.site, &view.camera)?;
        let guessed = cx.site.heading_guessed(&view.camera, pose.yaw_deg.source);
        let rough = canvas::unsure(cx.site, pose) || guessed;
        Some(TurnRange {
            apex: pose.xy.value,
            from_deg: pose.yaw_deg.value + range.from_deg,
            span_deg: range.to_deg - range.from_deg,
            reach: reach_m(pose),
            sure: !rough,
        })
    })
    .collect()
}

impl TurnRange {
    /// Paints the wedge: a faint fill, the hatch when it is sure, and a dashed edge.
    pub(super) fn paint(&self, painter: &Painter, frame: &Frame) {
        let colour = theme::palette().warning;
        let arc = self.arc(frame);
        let apex = frame.to_screen(self.apex);
        painter.add(fan(apex, &arc, colour.gamma_multiply(FOUND_ALPHA)));
        if self.sure {
            let stroke = Stroke::new(LINE_PX, colour.gamma_multiply(HATCH_ALPHA));
            let lines = self.hatch(apex, frame.px(self.reach), painter.clip_rect());
            painter.extend(lines.into_iter().map(|l| Shape::line_segment(l, stroke)));
        }
        let edge = Stroke::new(LINE_PX, colour.gamma_multiply(EDGE_ALPHA));
        let mut outline = arc;
        if !self.is_full() {
            outline.insert(0, apex);
            outline.push(apex);
        }
        painter.extend(Shape::dashed_line(&outline, edge, DASH_PX[0], DASH_PX[1]));
    }

    /// The camera turns all the way round: its wedge is a disc with no straight edges.
    fn is_full(&self) -> bool {
        self.span_deg >= TURN_DEG
    }

    /// The far edge from left to right, on the screen.
    fn arc(&self, frame: &Frame) -> Vec<Pos2> {
        let steps = (self.span_deg / STEP_DEG).ceil().max(1.0);
        (0..=steps as usize)
            .map(|i| {
                let a = (self.from_deg + self.span_deg * i as f32 / steps).to_radians();
                let [x, y] = self.apex;
                frame.to_screen([x + a.sin() * self.reach, y + a.cos() * self.reach])
            })
            .collect()
    }

    /// Whether the wedge covers the direction `v` on the screen, seen from the camera.
    fn covers(&self, v: Vec2) -> bool {
        let heading = v.x.atan2(-v.y).to_degrees();
        (heading - self.from_deg).rem_euclid(TURN_DEG) <= self.span_deg
    }

    /// The hatch of the wedge round `apex` with radius `r`: slanted lines, each cut where it leaves
    /// the wedge, only as many as `clip` can show.
    fn hatch(&self, apex: Pos2, r: f32, clip: Rect) -> Vec<[Pos2; 2]> {
        let along = Vec2::splat(std::f32::consts::FRAC_1_SQRT_2);
        let across = along.rot90();
        let seen = [
            clip.left_top(),
            clip.right_top(),
            clip.left_bottom(),
            clip.right_bottom(),
        ]
        .map(|p| (p - apex).dot(across));
        let first = seen.into_iter().fold(f32::INFINITY, f32::min).max(-r);
        let last = seen.into_iter().fold(f32::NEG_INFINITY, f32::max).min(r);
        let ends = [self.from_deg, self.from_deg + self.span_deg].map(|deg| {
            let (sin, cos) = deg.to_radians().sin_cos();
            Vec2::new(sin, -cos)
        });
        let mut out = Vec::new();
        for i in (first / HATCH_PX).ceil() as i32..=(last / HATCH_PX).floor() as i32 {
            let off = i as f32 * HATCH_PX;
            let half = (r * r - off * off).max(0.0).sqrt();
            let at = |t: f32| across * off + along * t;
            // Where the line meets the straight edges (it may also meet their far side, a cut
            // that does no harm).
            let mut cuts = vec![-half, half];
            let met = ends.map(|e| off * e.dot(along) / e.dot(across));
            if !self.is_full() {
                cuts.extend(met.into_iter().filter(|t| t.abs() < half));
            }
            cuts.sort_by(f32::total_cmp);
            let inside = cuts
                .windows(2)
                .filter(|w| w[1] > w[0] && self.covers(at((w[0] + w[1]) * 0.5)));
            out.extend(inside.map(|w| [apex + at(w[0]), apex + at(w[1])]));
        }
        out
    }
}

/// The area between `apex` and `arc` as triangles: a wedge wider than a half turn is not convex,
/// so it cannot be one polygon.
fn fan(apex: Pos2, arc: &[Pos2], fill: Color32) -> Mesh {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(apex, fill);
    for p in arc {
        mesh.colored_vertex(*p, fill);
    }
    for i in 1..arc.len() as u32 {
        mesh.add_triangle(0, i, i + 1);
    }
    mesh
}

#[cfg(test)]
mod tests;
