//! The facing mark on a placed camera whose direction is not sure: a short dashed, faded arrow the
//! way a guessed heading looks, or a small "?" on a camera that moved with nothing saying where it
//! looks now, and its cone greys. A sure heading has no mark; the cone shows it. The words a
//! screen reader and the tooltip give are here too, so the picture and the label agree.
//!
//! Which way a camera looks is worked out in [`crate::sitemap::facings`]; this only draws it.

use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke};

use camdeck_sitemap::ViewKey;
use camdeck_sitemap::facing::Facing;
use camdeck_sitemap::model::Placement;
use camdeck_sitemap::pose::CameraPose;

use super::badge::{self, Badge};
use super::bearing::{self, Compass};
use super::canvas::{self, Cone};
use super::facing::compass_word;
use super::markers::Ctx;
use super::words;
use crate::i18n::map::badge::{self as badge_say, Word};
use crate::i18n::map::facing as say;
use crate::ui::theme;

/// Where the shaft starts, pixels outside the glyph and its rings.
const START_PX: f32 = 3.0;
/// Where the shaft ends and the head begins, pixels outside the glyph.
const SHAFT_END_PX: f32 = 12.0;
/// Length of the arrow head, pixels.
const HEAD_PX: f32 = 8.0;
/// Width of the shaft, pixels.
const SHAFT_PX: f32 = 2.5;
/// Dash and gap of a guessed heading's shaft, pixels.
const DASH_PX: f32 = 3.0;
/// A guessed heading is drawn at this opacity.
pub(super) const GUESS_ALPHA: f32 = 0.6;
/// How far outside the glyph the "?" of an unknown direction sits, pixels, and on which side,
/// degrees clockwise from up.
const QUESTION_PX: f32 = 16.0;
const QUESTION_DEG: f32 = 45.0;

/// The facing of `view`, when it is the view of its camera that carries the facing mark.
pub fn of(cx: &Ctx, view: &ViewKey) -> Option<Facing> {
    cx.facings.get(view).copied()
}

/// Whether `view` is drawn in the camera colour: its direction is known (a facing mark), or, for
/// a view without one, its pose still applies.
pub fn shown_known(cx: &Ctx, view: &ViewKey) -> bool {
    match of(cx, view) {
        Some(facing) => facing.heading().is_some(),
        None => cx.known(view),
    }
}

/// The cone of `view`: along the current heading, greyed when the direction is unknown. A view
/// without a facing mark keeps its stored heading and is drawn only while its pose applies.
pub fn cone(cx: &Ctx, view: &ViewKey, pose: &CameraPose) -> Option<Cone> {
    let indoor = cx.place(&view.camera).side == Placement::Inside;
    match of(cx, view) {
        Some(Facing::Known(h)) => Some(Cone {
            yaw_deg: h.yaw_deg,
            known: true,
            indoor,
        }),
        Some(Facing::Unknown) => Some(Cone {
            yaw_deg: pose.yaw_deg.value,
            known: false,
            indoor,
        }),
        None => cx.known(view).then_some(Cone {
            yaw_deg: pose.yaw_deg.value,
            known: true,
            indoor,
        }),
    }
}

/// The name of a camera for a screen reader and its tooltip: "Camera Gate, facing north-east,
/// 40 degrees", with ", guessed" for a guess, or "Gate moved, direction unknown".
pub fn label(name: &str, known: bool, facing: Option<Facing>) -> String {
    match facing {
        None => words::camera_label(name, known),
        Some(Facing::Unknown) => say::unknown(name),
        Some(Facing::Known(h)) => {
            let mut out = format!(
                "{}, {}",
                words::camera_label(name, known),
                phrase(h.yaw_deg)
            );
            if h.guessed {
                out.push_str(", ");
                out.push_str(say::guessed());
            }
            out
        }
    }
}

/// The screen-reader name of a camera marker: its `label` and how sure its position is, in the
/// words of the side pane. "Camera Gate, facing north. Position: Fair", or "Position: 100%" for a
/// place the owner set.
pub fn a11y_name(label: &str, position: &Badge) -> String {
    let sure = badge::sureness(position.level, Some(position.source));
    format!("{label}. {}: {sure}", badge_say::t(Word::Position))
}

/// "facing north-east, 40 degrees" for a heading of `yaw_deg` clockwise from map up.
fn phrase(yaw_deg: f32) -> String {
    say::facing(
        compass_word(Compass::of(yaw_deg)),
        bearing::shown_deg(yaw_deg),
    )
}

/// Paints the facing mark of a camera whose glyph fills `glyph`: a dashed, faded arrow when its heading is
/// guessed, a "?" when it is unknown. A sure heading needs no mark, its cone shows it. Gives back
/// the box of what it painted.
pub fn paint(painter: &egui::Painter, glyph: Rect, facing: Facing) -> Option<Rect> {
    let centre = glyph.center();
    let radius = glyph.width() * 0.5;
    let Facing::Known(h) = facing else {
        return Some(painter.text(
            bearing::tip(centre, QUESTION_DEG, radius + QUESTION_PX),
            egui::Align2::CENTER_CENTER,
            "?",
            theme::font(theme::text::CAPTION),
            canvas::camera_colour(false),
        ));
    };
    if !h.guessed {
        return None;
    }
    let colour = canvas::camera_colour(true).gamma_multiply(GUESS_ALPHA);
    let start = bearing::tip(centre, h.yaw_deg, radius + START_PX);
    let end = bearing::tip(centre, h.yaw_deg, radius + SHAFT_END_PX);
    let shaft = Stroke::new(SHAFT_PX, colour);
    painter.extend(Shape::dashed_line(&[start, end], shaft, DASH_PX, DASH_PX));
    let head = head(centre, h.yaw_deg, radius + SHAFT_END_PX);
    painter.add(Shape::convex_polygon(
        head.to_vec(),
        Color32::TRANSPARENT,
        Stroke::new(1.5, colour),
    ));
    let [tip, left, right] = head;
    Some(Rect::from_points(&[start, tip, left, right]).expand(SHAFT_PX * 0.5))
}

/// The three corners of the arrow head pointing along `deg`, its base `from` pixels off `centre`.
fn head(centre: Pos2, deg: f32, from: f32) -> [Pos2; 3] {
    let tip = bearing::tip(centre, deg, from + HEAD_PX);
    let base = bearing::tip(centre, deg, from);
    let side = (bearing::tip(centre, deg + 90.0, 1.0) - centre) * (HEAD_PX * 0.5);
    [tip, base + side, base - side]
}

#[cfg(test)]
mod tests {
    use camdeck_sitemap::facing::{FacingSource, Heading};

    use super::*;
    use crate::i18n;

    fn heading(yaw_deg: f32, guessed: bool) -> Facing {
        Facing::Known(Heading {
            yaw_deg,
            source: FacingSource::Stored,
            guessed,
        })
    }

    #[test]
    fn the_label_says_the_compass_point_and_degrees() {
        i18n::set_lang(i18n::Lang::En);
        assert_eq!(
            label("Gate", true, Some(heading(40.0, false))),
            "Camera Gate, facing north-east, 40 degrees"
        );
        assert_eq!(
            label("Gate", true, Some(heading(40.0, true))),
            "Camera Gate, facing north-east, 40 degrees, guessed"
        );
        assert_eq!(
            label("Gate", true, Some(Facing::Unknown)),
            "Gate moved, direction unknown"
        );
        assert_eq!(label("Gate", true, None), "Camera Gate");
    }

    #[test]
    fn only_a_mark_that_is_painted_gives_back_its_box() {
        let chip = Rect::from_center_size(Pos2::new(100.0, 100.0), egui::Vec2::splat(24.0));
        egui_kittest::Harness::new_ui(|ui| {
            theme::install(ui.ctx());
            let paint = |facing| paint(ui.painter(), chip, facing);
            assert_eq!(paint(heading(90.0, false)), None);
            let arrow = paint(heading(90.0, true)).expect("an arrow");
            let tip = chip.right() + SHAFT_END_PX + HEAD_PX;
            assert!(arrow.left() > chip.right() && arrow.right() >= tip);
            let question = paint(Facing::Unknown).expect("a question mark");
            let at = bearing::tip(chip.center(), QUESTION_DEG, 12.0 + QUESTION_PX);
            assert!(question.contains(at) && !question.intersects(chip));
        });
    }

    #[test]
    fn the_head_points_the_way_the_camera_looks() {
        let c = Pos2::new(100.0, 100.0);
        let [tip, a, b] = head(c, 90.0, 24.0);
        assert!(tip.x > c.x + 24.0 && (tip.y - c.y).abs() < 0.01);
        assert!((a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() > HEAD_PX * 0.9);
    }
}
