//! The ground plane of the site map: the transform from metres to pixels and the painting of the
//! blind spots, the camera cones and the live stories. Nothing here is interactive; the cameras
//! and the blind spots you can touch are in `markers`.

use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke};

use camdeck_geo::ConfidenceLabel;
use camdeck_geo::grid::CELL_M;
use camdeck_sitemap::model::{BlindSpotEntry, SiteFile};
use camdeck_sitemap::pose::CameraPose;

use super::badge;
use super::markers::zoom;
use super::turn_range::TurnRange;
use crate::sitemap::reach_m;
use crate::story::site::Site;
use crate::ui::map::view::frame as framed;
use crate::ui::story_card::text;
use crate::ui::theme;

/// The fitted map is never closer than this many metres a side, so one camera (or several at the
/// same spot) stands in the middle with a usual cone, about 8 m far, in view.
const MIN_SPAN_M: f32 = 16.0;
/// Free pixels above the topmost camera, for its glyph and the name of its area, and under the
/// lowest one, for its name and pill. The sides are kept free by the zoom stack's margin.
const TOP_PX: f32 = 40.0;
const BOTTOM_PX: f32 = 64.0;
/// Corners on the arc of a camera cone.
const CONE_STEPS: usize = 12;
/// A cone never opens wider than this, degrees (a wider one is no longer convex).
const MAX_CONE_DEG: f32 = 170.0;
/// Opacity of the cones.
pub const CONE_ALPHA: f32 = 0.18;
/// Opacity of a cone's outline, and of the far part of a cone whose reach is not sure.
pub(super) const EDGE_ALPHA: f32 = 0.8;
const FAR_ALPHA: f32 = 0.07;
/// Dash and gap of the outline of a cone whose reach is not sure, pixels.
const DASH_PX: f32 = 4.0;
/// Opacity of the tint of a blind spot the owner named, and of one only the build found.
pub(super) const BLIND_ALPHA: f32 = 0.35;
pub(super) const FOUND_ALPHA: f32 = 0.10;
/// Radius of the ring that marks a live story, pixels.
const STORY_RING_PX: f32 = 14.0;

/// Maps site metres to screen pixels and back. Site +y is up on the screen.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    centre_px: Pos2,
    centre_m: [f32; 2],
    px_per_m: f32,
}

impl Frame {
    /// The transform that shows the box `min..max` (metres) whole inside `rect`, with room for the
    /// marker of a camera on its edge.
    pub fn fit(rect: Rect, min: [f32; 2], max: [f32; 2]) -> Self {
        // On a very low canvas the map keeps at least half of the height.
        let most = rect.height() * 0.25;
        let rect = Rect::from_min_max(
            rect.min + egui::vec2(0.0, TOP_PX.min(most)),
            rect.max - egui::vec2(0.0, BOTTOM_PX.min(most)),
        );
        let w = (max[0] - min[0]).max(1.0);
        let h = (max[1] - min[1]).max(1.0);
        let scale = (rect.width() / w).min(rect.height() / h);
        Frame {
            centre_px: rect.center(),
            centre_m: [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5],
            px_per_m: if scale.is_finite() && scale > 0.0 {
                scale
            } else {
                1.0
            },
        }
    }

    /// Where site point `p` (metres) is on the screen.
    pub fn to_screen(self, p: [f32; 2]) -> Pos2 {
        Pos2::new(
            self.centre_px.x + (p[0] - self.centre_m[0]) * self.px_per_m,
            self.centre_px.y - (p[1] - self.centre_m[1]) * self.px_per_m,
        )
    }

    /// The site point (metres) under screen point `p`.
    pub fn to_site(self, p: Pos2) -> [f32; 2] {
        [
            self.centre_m[0] + (p.x - self.centre_px.x) / self.px_per_m,
            self.centre_m[1] - (p.y - self.centre_px.y) / self.px_per_m,
        ]
    }

    /// `metres` as pixels.
    pub fn px(&self, metres: f32) -> f32 {
        metres * self.px_per_m
    }

    /// The same screen centre showing site point `centre_m` (metres) at `px_per_m` pixels a metre.
    pub fn at(self, centre_m: [f32; 2], px_per_m: f32) -> Self {
        Frame {
            centre_m,
            px_per_m,
            ..self
        }
    }

    /// The same scale, moved so site point `site` (metres) is at screen point `at`.
    pub fn pinned(self, site: [f32; 2], at: Pos2) -> Self {
        Frame {
            centre_m: [
                site[0] - (at.x - self.centre_px.x) / self.px_per_m,
                site[1] + (at.y - self.centre_px.y) / self.px_per_m,
            ],
            ..self
        }
    }

    /// The site point (metres) at the centre of the view.
    pub fn centre_m(self) -> [f32; 2] {
        self.centre_m
    }
}

/// The colour of a camera: a camera that moved and is not located again is drawn greyed.
pub fn camera_colour(known: bool) -> Color32 {
    let p = theme::palette();
    if known { p.accent } else { p.text_faint }
}

/// How to draw one camera's cone: along which heading, whether that heading is known (an unknown
/// one is drawn greyed) and whether the camera is inside.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cone {
    /// Degrees clockwise from map up.
    pub yaw_deg: f32,
    /// The camera looks this way; `false` greys the cone.
    pub known: bool,
    /// The camera is inside: the cone has the colour of an inside camera.
    pub indoor: bool,
}

impl Cone {
    /// Green inside, the camera colour outside and on a side nobody knows, where the glyph greys: a
    /// grey cone already means that the direction is unknown.
    fn colour(self) -> Color32 {
        if self.known && self.indoor {
            theme::palette().success
        } else {
            camera_colour(self.known)
        }
    }
}

/// The box (metres) the fitted view holds: every camera on the map and every blind spot the owner
/// named, at least [`MIN_SPAN_M`] a side. Cones, the seen ground and the blind spots only the
/// build found do not count: they may run past the edge, and the map does not move when a camera
/// turns. A camera in the tray ([`badge::linked`] is false) is not drawn, so it does not count.
pub fn bounds(site: &SiteFile) -> ([f32; 2], [f32; 2]) {
    let cameras = site
        .cameras
        .iter()
        .filter(|(view, pose)| badge::linked(site, &view.camera, pose))
        .map(|(_, pose)| pose.xy.value);
    let named = site
        .blind_spots
        .iter()
        .filter(|spot| spot_name(spot).is_some())
        .flat_map(|spot| &spot.spot.cells)
        .flat_map(|&(cx, cy)| [cell_corner(cx, cy), cell_corner(cx + 1, cy + 1)]);
    let (lo, hi) = cameras
        .chain(named)
        .map(|p| (p, p))
        .reduce(|(lo, hi), (p, _)| {
            (
                [lo[0].min(p[0]), lo[1].min(p[1])],
                [hi[0].max(p[0]), hi[1].max(p[1])],
            )
        })
        .unwrap_or_default();
    let [x, y] = [0, 1].map(|i| (MIN_SPAN_M - (hi[i] - lo[i])).max(0.0) * 0.5);
    ([lo[0] - x, lo[1] - y], [hi[0] + x, hi[1] + y])
}

/// The fitted view of `site` on a map of `rect`: its [`bounds`], clear of the zoom stack.
pub fn fitted(rect: Rect, site: &SiteFile) -> Frame {
    let (min, max) = bounds(site);
    let room = rect.shrink2(egui::vec2(zoom::CLEAR_X, theme::space::SM));
    Frame::fit(room, min, max)
}

/// The corner of cell `(cx, cy)` with the smallest coordinates, metres.
pub fn cell_corner(cx: i32, cy: i32) -> [f32; 2] {
    [cx as f32 * CELL_M, cy as f32 * CELL_M]
}

/// The screen rectangle of the cells `x0..x1` by `y0..y1` (cell coordinates).
fn cell_rect(frame: &Frame, x0: i32, y0: i32, x1: i32, y1: i32) -> Rect {
    Rect::from_two_pos(
        frame.to_screen(cell_corner(x0, y0)),
        frame.to_screen(cell_corner(x1, y1)),
    )
}

/// Paints the whole ground plane: the ground, blind spots, turning ranges, cones and stories. What
/// the cameras see is shown by their cones alone; the seen cells of the grid are not painted
/// under them.
pub fn paint(
    painter: &egui::Painter,
    frame: &Frame,
    site: &SiteFile,
    ranges: &[TurnRange],
    cone_of: impl Fn(&camdeck_sitemap::ViewKey, &CameraPose) -> Option<Cone>,
    stories: &Site,
) {
    super::place::remember(painter, frame);
    let p = theme::palette();
    framed::ground(painter, painter.clip_rect(), frame.to_screen([0.0; 2]));
    for spot in &site.blind_spots {
        let alpha = spot_name(spot).map_or(FOUND_ALPHA, |_| BLIND_ALPHA);
        let tint = p.warning.gamma_multiply(alpha);
        for &(cx, cy) in &spot.spot.cells {
            painter.rect_filled(cell_rect(frame, cx, cy, cx + 1, cy + 1), 0.0, tint);
        }
    }
    for range in ranges {
        range.paint(painter, frame);
    }
    for (view, pose) in &site.cameras {
        if let Some(c) = cone_of(view, pose) {
            cone(painter, frame, pose, c, unsure(site, pose));
        }
    }
    paint_stories(painter, frame, site, stories);
}

/// The name the owner gave a blind spot; `None` for one only the build found.
pub fn spot_name(spot: &BlindSpotEntry) -> Option<&str> {
    spot.name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
}

/// Whether the reach of the cone of a camera at `pose` is not sure: the map's scale or the
/// camera's height is rough. Its far part is then dashed.
pub fn unsure(site: &SiteFile, pose: &CameraPose) -> bool {
    site.scale.label() == ConfidenceLabel::Low || pose.height_m.label() == ConfidenceLabel::Low
}

/// The wedge a camera sees: its apex and an arc at its reach along `c`, translucent. When the
/// reach is `unsure` the whole wedge is faint with a dashed edge, and only the near half is
/// filled.
fn cone(painter: &egui::Painter, frame: &Frame, pose: &CameraPose, c: Cone, unsure: bool) {
    let colour = c.colour();
    let edge = Stroke::new(1.5, colour.gamma_multiply(EDGE_ALPHA));
    let wedge = |reach: f32| {
        let mut pts = vec![frame.to_screen(pose.xy.value)];
        pts.extend(arc(pose, c, reach).into_iter().map(|m| frame.to_screen(m)));
        pts
    };
    let reach = reach_m(pose);
    if !unsure {
        let fill = colour.gamma_multiply(CONE_ALPHA);
        painter.add(Shape::convex_polygon(wedge(reach), fill, edge));
        return;
    }
    let mut far = wedge(reach);
    let fill = colour.gamma_multiply(FAR_ALPHA);
    painter.add(Shape::convex_polygon(far.clone(), fill, Stroke::NONE));
    far.push(far[0]);
    painter.extend(Shape::dashed_line(&far, edge, DASH_PX, DASH_PX));
    let fill = colour.gamma_multiply(CONE_ALPHA);
    painter.add(Shape::convex_polygon(wedge(reach * 0.5), fill, edge));
}

/// The far edge of what a camera sees along `c`: [`CONE_STEPS`] + 1 points, metres, on an arc of
/// radius `reach` round the camera, the cone's width capped so the wedge stays convex.
fn arc(pose: &CameraPose, c: Cone, reach: f32) -> Vec<[f32; 2]> {
    let apex = pose.xy.value;
    let half = (pose.hfov_deg.value * 0.5).clamp(1.0, MAX_CONE_DEG * 0.5);
    (0..=CONE_STEPS)
        .map(|i| {
            let t = i as f32 / CONE_STEPS as f32;
            let a = (c.yaw_deg + (2.0 * t - 1.0) * half).to_radians();
            [apex[0] + a.sin() * reach, apex[1] + a.cos() * reach]
        })
        .collect()
}

/// A ring at the camera a person left through and a line to where they are expected. Overdue is
/// only a colour; nothing here raises a notification.
fn paint_stories(painter: &egui::Painter, frame: &Frame, site: &SiteFile, stories: &Site) {
    let p = theme::palette();
    for story in &stories.stories {
        let Some((from, toward)) = story_ends(site, story) else {
            continue;
        };
        let from = frame.to_screen(from);
        let colour = if text::card(story, stories).overdue {
            p.warning
        } else {
            p.info
        };
        let stroke = Stroke::new(2.0, colour);
        painter.circle_stroke(from, STORY_RING_PX, stroke);
        if let Some(to) = toward {
            painter.line_segment([from, frame.to_screen(to)], stroke);
        }
    }
}

/// Where a story's ring and line go, in site metres: the camera the person left through and the
/// one they are expected at. Only cameras drawn on the map count: a camera in the tray has no real
/// place, so nothing is drawn for it.
pub(super) fn story_ends(
    site: &SiteFile,
    story: &camdeck_sitemap::Story,
) -> Option<([f32; 2], Option<[f32; 2]>)> {
    let from = badge::drawn_at(site, &story.from)?;
    let toward = story.toward.as_ref().and_then(|k| badge::drawn_at(site, k));
    Some((from, toward))
}

#[cfg(test)]
mod tests;
