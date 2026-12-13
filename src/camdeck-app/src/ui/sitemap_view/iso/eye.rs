//! The cameras of the 3D view: each one up at its estimated height on a dashed post, tilted down,
//! with the part of the ground it sees as a fan and two lines from the lens to the fan's edges.

use eframe::egui::{Align2, Pos2, Shape, Stroke, Vec2};

use camdeck_geo::Source;
use camdeck_sitemap::model::{Placement, SiteFile};
use camdeck_sitemap::pose::CameraPose;
use camdeck_sitemap::{View, ViewKey};

use super::project::Iso;
use super::scene::{Out, Sight};
use super::solid::LOW_CONFIDENCE;
use crate::i18n::map::iso::{self as say, Word};
use crate::sitemap::reach_m;
use crate::ui::sitemap_view::canvas::{CONE_ALPHA, Cone, arc, camera_colour};
use crate::ui::sitemap_view::words;
use crate::ui::theme;

/// Corners on the far edge of a view fan.
const FAN_STEPS: usize = 10;
/// The fan is cut at this distance, metres, so a camera that sees far does not drown the house.
const MAX_FAN_M: f32 = 8.0;
/// Opacity of the sight lines.
const SIGHT_ALPHA: f32 = 0.5;
/// Radius of the lens dot, pixels.
const LENS_PX: f32 = 6.0;
/// Dash and gap of the post, pixels.
const DASH_PX: f32 = 3.0;

/// A camera view as drawn: where its lens is and what a screen reader says about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Eye {
    /// The camera view.
    pub view: ViewKey,
    /// The lens on the screen.
    pub at: Pos2,
    /// "Gate, 3 m above ground, tilted 30° down, outside (found by the cameras)".
    pub label: String,
}

/// The pose with the height of the spatial section, and its tilt for the home view (the mount
/// estimate's tilt is taken at home), when it has them for this camera. A height or tilt the owner
/// set on the pose wins over the mount estimate.
fn mounted(site: &SiteFile, view: &ViewKey, pose: &CameraPose) -> CameraPose {
    let mut pose = pose.clone();
    if let Some(m) = site
        .spatial
        .as_ref()
        .and_then(|s| s.mounts.get(&view.camera))
    {
        if pose.height_m.source != Source::OwnerSet {
            pose.height_m.value = m.height_m.value;
        }
        if view.view == View::Home && pose.tilt_deg.source != Source::OwnerSet {
            pose.tilt_deg.value = m.tilt_deg.value;
        }
    }
    pose
}

/// Where the lens of a mounted pose is, metres.
fn lens(pose: &CameraPose) -> [f32; 3] {
    let [x, y] = pose.xy.value;
    [x, y, pose.height_m.value.max(0.0)]
}

/// The far edge of the ground the camera sees: an arc at the distance its tilt reaches, cut at
/// [`MAX_FAN_M`].
fn fan(pose: &CameraPose, cone: Cone) -> Vec<[f32; 2]> {
    arc(pose, cone, reach_m(pose).min(MAX_FAN_M), FAN_STEPS)
}

/// The points the camera of `sight` takes up in the scene, metres: its lens and its fan's edge.
pub fn extent(site: &SiteFile, sight: &Sight, pose: &CameraPose) -> Vec<[f32; 3]> {
    let pose = mounted(site, &sight.view, pose);
    let mut out = vec![lens(&pose)];
    out.extend(fan(&pose, sight.cone).iter().map(|p| [p[0], p[1], 0.0]));
    out
}

/// Paints the camera of `sight` and returns what can be focused.
pub fn paint(out: &mut Out, iso: &Iso, site: &SiteFile, sight: &Sight, pose: &CameraPose) -> Eye {
    let Sight { view, cone, name } = sight;
    let pose = mounted(site, view, pose);
    let colour = camera_colour(cone.known);
    let at = lens(&pose);
    let lens = iso.at(at);
    let foot = iso.ground([at[0], at[1]]);
    out.shapes.extend(Shape::dashed_line(
        &[foot, lens],
        Stroke::new(1.0, colour),
        DASH_PX,
        DASH_PX,
    ));
    let rim: Vec<Pos2> = fan(&pose, *cone)
        .into_iter()
        .map(|p| iso.ground(p))
        .collect();
    let mut wedge = vec![foot];
    wedge.extend_from_slice(&rim);
    out.shapes.push(Shape::convex_polygon(
        wedge,
        colour.gamma_multiply(CONE_ALPHA),
        Stroke::new(1.0, colour.gamma_multiply(CONE_ALPHA * 2.0)),
    ));
    let sight_line = Stroke::new(1.0, colour.gamma_multiply(SIGHT_ALPHA));
    for end in [rim.first(), rim.last()].into_iter().flatten() {
        out.shapes
            .push(Shape::line_segment([lens, *end], sight_line));
    }
    out.shapes.push(Shape::circle_filled(lens, LENS_PX, colour));
    out.shapes.push(Shape::circle_stroke(
        lens,
        LENS_PX,
        Stroke::new(1.5, theme::palette().bg_panel),
    ));
    out.text(
        lens + Vec2::new(LENS_PX + 4.0, 0.0),
        Align2::LEFT_CENTER,
        name,
        theme::palette().text,
    );
    Eye {
        view: view.clone(),
        at: lens,
        label: label(site, view, &pose, name),
    }
}

/// "Gate, 3 m above ground, tilted 30° down, outside (set by you)": the source is of the place
/// only, since the owner answers inside or outside and never the height or the tilt.
fn label(site: &SiteFile, view: &ViewKey, pose: &CameraPose, name: &str) -> String {
    let place = say::t(match site.placement(&view.camera) {
        Placement::Inside => Word::Inside,
        Placement::Outside => Word::Outside,
        Placement::Unknown => Word::PlaceUnknown,
    });
    // A weak estimate says nothing about the source: the question card asks about it instead.
    let source = match site.spatial.as_ref() {
        Some(s) if s.mount_facts.contains_key(&view.camera) => Some(Word::Owner),
        Some(s) => match s.mounts.get(&view.camera) {
            Some(m) if m.confidence >= LOW_CONFIDENCE => Some(Word::Estimated),
            Some(_) => None,
            None => Some(Word::Detected),
        },
        None => Some(Word::Detected),
    }
    .map(|word| format!(" ({})", say::t(word)))
    .unwrap_or_default();
    let height = words::num(pose.height_m.value);
    let tilt = words::num(pose.tilt_deg.value);
    format!(
        "{}, {}{source}",
        say::camera(name, &height, &tilt),
        place.to_lowercase()
    )
}
