//! The ground plane of the site map: the transform from metres to pixels and the painting of the
//! grid, the camera cones and the live stories. Nothing here is interactive; the cameras and the
//! blind spots you can touch are in `markers`.

use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke};

use camdeck_geo::ConfidenceLabel;
use camdeck_geo::grid::CELL_M;
use camdeck_geo::grid::PackedGrid;
use camdeck_sitemap::model::SiteFile;
use camdeck_sitemap::pose::CameraPose;

use super::badge;
use crate::sitemap::reach_m;
use crate::story::site::Site;
use crate::ui::map::view::frame as framed;
use crate::ui::story_card::text;
use crate::ui::theme;

/// Cells smaller than this many pixels are not outlined.
const MIN_OUTLINE_PX: f32 = 8.0;
/// Margin around the cameras and the grid, metres.
const MARGIN_M: f32 = 2.0;
/// The side of the map when nothing is on it, metres.
const EMPTY_HALF_M: f32 = 5.0;
/// Corners on the arc of a camera cone.
pub const CONE_STEPS: usize = 12;
/// A cone never opens wider than this, degrees (a wider one is no longer convex).
const MAX_CONE_DEG: f32 = 170.0;
/// Opacity of the cones and of the blind-spot tint.
pub const CONE_ALPHA: f32 = 0.18;
/// Opacity of a cone's outline, and of the far part of a cone whose reach is not sure.
const EDGE_ALPHA: f32 = 0.8;
const FAR_ALPHA: f32 = 0.07;
/// Dash and gap of the outline of a cone whose reach is not sure, pixels.
const DASH_PX: f32 = 4.0;
const BLIND_ALPHA: f32 = 0.35;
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
    /// The transform that shows the box `min..max` (metres) whole inside `rect`.
    pub fn fit(rect: Rect, min: [f32; 2], max: [f32; 2]) -> Self {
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

/// How to draw one camera's cone: along which heading, and whether that heading is known (an
/// unknown one is drawn greyed).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cone {
    /// Degrees clockwise from map up.
    pub yaw_deg: f32,
    /// The camera looks this way; `false` greys the cone.
    pub known: bool,
}

/// The box (metres) that holds the grid, every camera on the map and the far edge of each cone
/// drawn by `cone_of`, with a margin. A camera in the tray ([`badge::linked`] is false) is not
/// drawn, so its made-up place does not stretch the map.
pub fn bounds(
    site: &SiteFile,
    cone_of: impl Fn(&camdeck_sitemap::ViewKey, &CameraPose) -> Option<Cone>,
) -> ([f32; 2], [f32; 2]) {
    let mut lo = [f32::INFINITY; 2];
    let mut hi = [f32::NEG_INFINITY; 2];
    let mut take = |p: [f32; 2]| {
        for i in 0..2 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    };
    let g = &site.grid;
    if g.w > 0 && g.h > 0 {
        take(cell_corner(g.origin[0], g.origin[1]));
        take(cell_corner(
            g.origin[0] + g.w as i32,
            g.origin[1] + g.h as i32,
        ));
    }
    let on_map = site
        .cameras
        .iter()
        .filter(|(view, pose)| badge::linked(site, &view.camera, pose));
    for (view, pose) in on_map {
        take(pose.xy.value);
        if let Some(c) = cone_of(view, pose) {
            arc(pose, c, reach_m(pose), CONE_STEPS)
                .into_iter()
                .for_each(&mut take);
        }
    }
    if !lo[0].is_finite() {
        return ([-EMPTY_HALF_M; 2], [EMPTY_HALF_M; 2]);
    }
    (
        [lo[0] - MARGIN_M, lo[1] - MARGIN_M],
        [hi[0] + MARGIN_M, hi[1] + MARGIN_M],
    )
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

/// Paints the whole ground plane: the site box, cells, blind spots, cones and stories. The cones
/// are clipped to `site_box`, the screen box of the fitted [`bounds`].
pub fn paint(
    painter: &egui::Painter,
    frame: &Frame,
    site: &SiteFile,
    cone_of: impl Fn(&camdeck_sitemap::ViewKey, &CameraPose) -> Option<Cone>,
    stories: &Site,
    site_box: Rect,
) {
    let p = theme::palette();
    framed::site_box(painter, site_box);
    paint_cells(painter, frame, &site.grid);
    let tint = p.warning.gamma_multiply(BLIND_ALPHA);
    for spot in &site.blind_spots {
        for &(cx, cy) in &spot.spot.cells {
            painter.rect_filled(cell_rect(frame, cx, cy, cx + 1, cy + 1), 0.0, tint);
        }
    }
    let inside = painter.with_clip_rect(site_box.intersect(painter.clip_rect()));
    for (view, pose) in &site.cameras {
        if let Some(c) = cone_of(view, pose) {
            cone(&inside, frame, pose, c, unsure(site, pose));
        }
    }
    paint_stories(painter, frame, site, stories);
}

/// Whether the reach of the cone of a camera at `pose` is not sure: the map's scale or the
/// camera's height is rough. Its far part is then dashed.
pub fn unsure(site: &SiteFile, pose: &CameraPose) -> bool {
    site.scale.label() == ConfidenceLabel::Low || pose.height_m.label() == ConfidenceLabel::Low
}

fn paint_cells(painter: &egui::Painter, frame: &Frame, g: &PackedGrid) {
    let p = theme::palette();
    let (w, h) = (g.w as usize, g.h as usize);
    for run in cell_runs(g) {
        let rect = cell_rect(frame, run.x0, run.y, run.x1, run.y + 1);
        painter.rect_filled(rect, 0.0, cell_fill(run.kind, p));
    }
    if frame.px(CELL_M) >= MIN_OUTLINE_PX && w > 0 && h > 0 {
        let stroke = Stroke::new(1.0, p.border.gamma_multiply(0.4));
        let (x0, y0, x1, y1) = (
            g.origin[0],
            g.origin[1],
            g.origin[0] + w as i32,
            g.origin[1] + h as i32,
        );
        for x in x0..=x1 {
            painter.line_segment(
                [
                    frame.to_screen(cell_corner(x, y0)),
                    frame.to_screen(cell_corner(x, y1)),
                ],
                stroke,
            );
        }
        for y in y0..=y1 {
            painter.line_segment(
                [
                    frame.to_screen(cell_corner(x0, y)),
                    frame.to_screen(cell_corner(x1, y)),
                ],
                stroke,
            );
        }
    }
}

/// The wedge a camera sees: its apex and an arc at its reach along `c`, translucent. When the
/// reach is `unsure` the whole wedge is faint with a dashed edge, and only the near half is
/// filled.
fn cone(painter: &egui::Painter, frame: &Frame, pose: &CameraPose, c: Cone, unsure: bool) {
    let colour = camera_colour(c.known);
    let edge = Stroke::new(1.5, colour.gamma_multiply(EDGE_ALPHA));
    let wedge = |reach: f32| {
        let mut pts = vec![frame.to_screen(pose.xy.value)];
        pts.extend(
            arc(pose, c, reach, CONE_STEPS)
                .into_iter()
                .map(|m| frame.to_screen(m)),
        );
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

/// The far edge of what a camera sees along `c`: `steps + 1` points, metres, on an arc of
/// radius `reach` round the camera, the cone's width capped so the wedge stays convex.
pub fn arc(pose: &CameraPose, c: Cone, reach: f32, steps: usize) -> Vec<[f32; 2]> {
    let apex = pose.xy.value;
    let half = (pose.hfov_deg.value * 0.5).clamp(1.0, MAX_CONE_DEG * 0.5);
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            let a = (c.yaw_deg + (2.0 * t - 1.0) * half).to_radians();
            [apex[0] + a.sin() * reach, apex[1] + a.cos() * reach]
        })
        .collect()
}

/// A row of equal non-empty grid cells, from cell `x0` up to (not including) `x1` in row `y`,
/// all in site cell coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellRun {
    /// The first cell.
    pub x0: i32,
    /// One past the last cell.
    pub x1: i32,
    /// The row.
    pub y: i32,
    /// The cell kind (1 open, 2 obstacle).
    pub kind: u8,
}

/// The runs of equal non-empty cells of `g`, row by row from the south.
pub fn cell_runs(g: &PackedGrid) -> impl Iterator<Item = CellRun> + '_ {
    let (w, h) = (g.w as usize, g.h as usize);
    let kind = move |x: usize, y: usize| g.kinds.get(y * w + x).copied().unwrap_or(0);
    (0..h).flat_map(move |y| {
        let mut runs = Vec::new();
        let mut x = 0;
        while x < w {
            let k = kind(x, y);
            let start = x;
            while x < w && kind(x, y) == k {
                x += 1;
            }
            if k != 0 {
                runs.push(CellRun {
                    x0: g.origin[0] + start as i32,
                    x1: g.origin[0] + x as i32,
                    y: g.origin[1] + y as i32,
                    kind: k,
                });
            }
        }
        runs
    })
}

/// The fill of a run of cells of `kind`.
pub fn cell_fill(kind: u8, p: &theme::Palette) -> Color32 {
    if kind == 2 {
        p.border_strong
    } else {
        p.bg_card
    }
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
