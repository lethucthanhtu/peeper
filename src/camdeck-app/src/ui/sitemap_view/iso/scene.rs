//! The painted 3D scene and its cache: the ground, the blind cells, the structures and the
//! cameras, worked out once and kept until the map, the canvas size, the theme or the language
//! changes. A frame that changes none of these only copies the shapes, so an idle 3D map costs
//! no rebuilding and asks for no new frame.

use std::collections::BTreeMap;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Shape, Stroke};

use camdeck_geo::grid::PackedGrid;
use camdeck_sitemap::model::{SiteFile, Structure, StructureKind, geometry};
use camdeck_sitemap::mount::{self, SketchCue};
use camdeck_sitemap::{CameraKey, ViewKey};

use super::eye::{self, Eye};
use super::project::{Iso, depth};
use super::question;
use super::solid::{self, Item};
use crate::i18n::Lang;
use crate::i18n::map::iso as say;
use crate::ui::sitemap_view::canvas::{CellRun, Cone, cell_corner, cell_fill, cell_runs};
use crate::ui::theme::Palette;

/// Opacity of the blind-cell tint, and of its hatch line. The hatch is opaque so it stands out
/// at least 3:1 from the tint in both themes (WCAG 1.4.11); the flat map's cone tint is not
/// used here.
const BLIND_ALPHA: f32 = 0.25;
const HATCH_ALPHA: f32 = 1.0;
/// Size of the words painted in the scene, points.
const CAPTION_PT: f32 = 11.0;
/// Rough width of one character and height of one line of a caption, in points per point of
/// font size; used to keep captions apart before any text is laid out.
const CHAR_W: f32 = 0.55;
const LINE_H: f32 = 1.3;
/// How many times a caption moves up one line to get clear of another before it is left out
/// (its words stay in the screen-reader name).
const NUDGES: usize = 3;
/// The least room kept between two captions, points.
const CAPTION_GAP: f32 = 2.0;

/// Shapes and words drawn into the scene, in painting order.
#[derive(Debug)]
pub struct Out {
    /// The shapes, far ones first.
    pub shapes: Vec<Shape>,
    texts: Vec<(Pos2, Align2, String, Color32)>,
    /// Where the captions so far roughly lie.
    taken: Vec<Rect>,
    /// The canvas; a caption is shifted sideways to stay inside it.
    bounds: Rect,
}

impl Out {
    pub(super) fn new(bounds: Rect) -> Self {
        Self {
            shapes: Vec::new(),
            texts: Vec::new(),
            taken: Vec::new(),
            bounds,
        }
    }

    /// Adds a caption at `at`, anchored by `align`, moved up clear of the earlier ones; left out
    /// when it cannot be.
    pub fn text(&mut self, at: Pos2, align: Align2, text: &str, colour: Color32) {
        let lines = text.lines().count().max(1) as f32;
        let chars = text.lines().map(|l| l.chars().count()).max().unwrap_or(0) as f32;
        let line = CAPTION_PT * LINE_H;
        let size = egui::vec2(chars * CAPTION_PT * CHAR_W, lines * line);
        let inside = align.anchor_size(at, size);
        let shift = (self.bounds.left() - inside.left()).max(0.0)
            + (self.bounds.right() - inside.right()).min(0.0);
        let at = at + egui::vec2(shift, 0.0);
        let free = (0..=NUDGES)
            .map(|i| at - egui::vec2(0.0, i as f32 * line))
            .find(|at| {
                let rect = align.anchor_size(*at, size);
                !self
                    .taken
                    .iter()
                    .any(|t| t.intersects(rect.expand(CAPTION_GAP)))
            });
        if let Some(at) = free {
            self.taken.push(align.anchor_size(at, size));
            self.texts.push((at, align, text.to_owned(), colour));
        }
    }
}

/// One camera view as the scene draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct Sight {
    /// The camera view.
    pub view: ViewKey,
    /// Which way it looks.
    pub cone: Cone,
    /// Its display name.
    pub name: String,
}

/// Everything besides the map the scene is drawn from; the cache is reused while this and the
/// map stay equal.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// The canvas.
    pub rect: Rect,
    /// The colours in use.
    pub palette: Palette,
    /// The language of the captions and labels.
    pub lang: Lang,
    /// The camera views drawn, in map order.
    pub sights: Vec<Sight>,
    /// The names of all cameras on the map, sorted, for the screen-reader name.
    pub cameras: Vec<String>,
}

/// The map the 3D view last saw, what it asks about, and its scene once drawn.
#[derive(Debug)]
pub struct Cache {
    site: SiteFile,
    /// The sketch placements `shown` was worked out with.
    sketch: BTreeMap<CameraKey, SketchCue>,
    /// The map with the sketch added to its mount estimates: what the view reads, never saved.
    shown: SiteFile,
    /// The cameras the inside-or-outside question may ask about, least sure first.
    pub asks: Vec<CameraKey>,
    scene: Option<Scene>,
}

/// One built scene: what to paint and what can be focused.
#[derive(Debug)]
pub struct Scene {
    look: Look,
    out: Out,
    /// "3D map. Buildings: 1. Walls: 1. Cameras: Gate, Yard."
    pub label: String,
    /// The structures, nearest last.
    pub items: Vec<Item>,
    /// The cameras.
    pub eyes: Vec<Eye>,
}

impl Scene {
    /// Paints the cached shapes and captions.
    pub fn paint(&self, painter: &egui::Painter) {
        painter.extend(self.out.shapes.iter().cloned());
        for (at, align, text, colour) in &self.out.texts {
            painter.text(*at, *align, text, FontId::proportional(CAPTION_PT), *colour);
        }
    }
}

/// The cache for `site` seen with the owner's `sketch`: `cache` when neither changed, else a new
/// one with no scene yet. The map is only copied when it changed. The key is the map itself, not
/// a revision number: the map is changed in several places across the app, and a missed bump
/// would show a stale scene. Comparing is a walk over plain data with no allocation, once a
/// frame.
pub fn sync(
    cache: Option<Cache>,
    site: &SiteFile,
    sketch: &BTreeMap<CameraKey, SketchCue>,
) -> Cache {
    match cache {
        Some(cache) if cache.site == *site && cache.sketch == *sketch => cache,
        _ => {
            let mut shown = site.clone();
            mount::apply_sketch(&mut shown, sketch);
            Cache {
                asks: question::candidates(&shown),
                site: site.clone(),
                sketch: sketch.clone(),
                shown,
                scene: None,
            }
        }
    }
}

impl Cache {
    /// The map as the view shows it: the mount estimates include the sketch.
    pub fn shown(&self) -> &SiteFile {
        &self.shown
    }

    /// The scene seen as `look`: the drawn one when the look did not change, else a new one.
    pub fn scene(&mut self, look: Look) -> &Scene {
        let scene = match self.scene.take() {
            Some(scene) if scene.look == look => scene,
            _ => build(&self.shown, look),
        };
        self.scene.insert(scene)
    }
}

/// Builds the scene: fits the projection, then paints far to near.
fn build(site: &SiteFile, look: Look) -> Scene {
    let structures: Vec<_> = site
        .spatial
        .iter()
        .flat_map(|s| s.structures_in_effect())
        .collect();
    let iso = Iso::fit(look.rect, points(site, &structures, &look.sights));
    let mut out = Out::new(look.rect);
    ground(&mut out, &iso, &site.grid, &look.palette);
    blind(&mut out, &iso, site, &look.palette);
    let mut order: Vec<_> = structures
        .iter()
        .map(|s| {
            let ordinal = structures
                .iter()
                .filter(|o| o.kind == s.kind && o.id <= s.id)
                .count();
            (centre_depth(s), ordinal, *s)
        })
        .collect();
    order.sort_by(|a, b| b.0.total_cmp(&a.0));
    let items = order
        .into_iter()
        .filter_map(|(_, ordinal, s)| solid::paint(&mut out, &iso, s, ordinal))
        .collect();
    let eyes = look
        .sights
        .iter()
        .filter_map(|sight| {
            let pose = site.cameras.get(&sight.view)?;
            Some(eye::paint(&mut out, &iso, site, sight, pose))
        })
        .collect();
    let count = |kind| structures.iter().filter(|s| s.kind == kind).count();
    let label = say::canvas(
        count(StructureKind::Building),
        count(StructureKind::Wall),
        &look.cameras.join(", "),
    );
    Scene {
        look,
        out,
        label,
        items,
        eyes,
    }
}

/// Every point the projection has to show: the structures and the cameras with their fans.
/// The whole grid is shown only when there is nothing else; it can be much larger than the house,
/// and the canvas clips what falls outside.
fn points(site: &SiteFile, structures: &[&Structure], sights: &[Sight]) -> Vec<[f32; 3]> {
    let mut out = Vec::new();
    for s in structures {
        let top = s.height.max_m.or(s.height.min_m).unwrap_or(0.0);
        out.extend(
            s.points
                .iter()
                .flat_map(|p| [[p[0], p[1], 0.0], [p[0], p[1], top]]),
        );
    }
    for sight in sights {
        if let Some(pose) = site.cameras.get(&sight.view) {
            out.extend(eye::extent(site, sight, pose));
        }
    }
    let g = &site.grid;
    if out.is_empty() && g.w > 0 && g.h > 0 {
        let (x0, y0) = (g.origin[0], g.origin[1]);
        let (x1, y1) = (x0 + g.w as i32, y0 + g.h as i32);
        for (cx, cy) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
            let [x, y] = cell_corner(cx, cy);
            out.push([x, y, 0.0]);
        }
    }
    out
}

fn centre_depth(s: &Structure) -> f32 {
    let walls_first = if s.kind == StructureKind::Wall {
        0.0
    } else {
        -0.01
    };
    depth(geometry::centroid(&s.points).unwrap_or_default()) + walls_first
}

/// The ground and the obstacle cells, one flat parallelogram per run of equal cells, far rows
/// first.
fn ground(out: &mut Out, iso: &Iso, g: &PackedGrid, p: &Palette) {
    let runs: Vec<CellRun> = cell_runs(g).collect();
    for run in runs.into_iter().rev() {
        let (a, b) = ((run.x0, run.y), (run.x1, run.y + 1));
        out.shapes
            .push(cell_quad(iso, a, b, cell_fill(run.kind, p)));
    }
}

/// The cells no camera sees: tinted, with one hatch line across each so they read as uncertain
/// even without colour.
fn blind(out: &mut Out, iso: &Iso, site: &SiteFile, p: &Palette) {
    let tint = p.warning.gamma_multiply(BLIND_ALPHA);
    let hatch = Stroke::new(1.0, p.warning.gamma_multiply(HATCH_ALPHA));
    for spot in &site.blind_spots {
        for &(cx, cy) in &spot.spot.cells {
            out.shapes
                .push(cell_quad(iso, (cx, cy), (cx + 1, cy + 1), tint));
            out.shapes.push(Shape::line_segment(
                [
                    iso.ground(cell_corner(cx, cy)),
                    iso.ground(cell_corner(cx + 1, cy + 1)),
                ],
                hatch,
            ));
        }
    }
}

/// The flat quad of the cells from corner `a` to corner `b` (cell coordinates).
fn cell_quad(iso: &Iso, a: (i32, i32), b: (i32, i32), fill: Color32) -> Shape {
    let corners = [(a.0, a.1), (b.0, a.1), (b.0, b.1), (a.0, b.1)];
    let pts = corners
        .iter()
        .map(|&(x, y)| iso.ground(cell_corner(x, y)))
        .collect();
    Shape::convex_polygon(pts, fill, Stroke::NONE)
}

#[cfg(test)]
mod tests;
