//! The facing mark on each placed camera: a short arrow from the dot the way the camera looks,
//! in the camera's colour. A guessed heading is drawn dashed and faded; a camera that moved with
//! nothing saying where it looks now gets a small "?" instead, and its cone greys. The words a
//! screen reader and the tooltip give are here too, so the picture and the label agree.
//!
//! Which way a camera looks is worked out in [`crate::sitemap::facings`]; this only draws it.

use eframe::egui::{self, Color32, Pos2, Shape, Stroke, Vec2};

use camdeck_sitemap::ViewKey;
use camdeck_sitemap::facing::Facing;
use camdeck_sitemap::pose::CameraPose;

use super::bearing::{self, Compass};
use super::canvas::{self, Cone};
use super::facing::compass_word;
use super::markers::Ctx;
use super::words;
use crate::i18n::map::facing as say;
use crate::ui::theme;

/// Where the shaft starts, pixels from the camera's centre (just outside the dot).
const START_PX: f32 = 9.0;
/// Where the shaft ends and the head begins, pixels from the centre.
const SHAFT_END_PX: f32 = 20.0;
/// Length of the arrow head, pixels.
const HEAD_PX: f32 = 8.0;
/// Width of the shaft, pixels.
const SHAFT_PX: f32 = 2.5;
/// Dash and gap of a guessed heading's shaft, pixels.
const DASH_PX: f32 = 3.0;
/// A guessed heading is drawn at this opacity.
const GUESS_ALPHA: f32 = 0.6;
/// Where the "?" of an unknown direction sits from the centre, pixels.
const QUESTION_OFFSET: Vec2 = Vec2::new(0.0, -15.0);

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
    match of(cx, view) {
        Some(Facing::Known(h)) => Some(Cone {
            yaw_deg: h.yaw_deg,
            known: true,
        }),
        Some(Facing::Unknown) => Some(Cone {
            yaw_deg: pose.yaw_deg.value,
            known: false,
        }),
        None => cx.known(view).then_some(Cone {
            yaw_deg: pose.yaw_deg.value,
            known: true,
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

/// "facing north-east, 40 degrees" for a heading of `yaw_deg` clockwise from map up.
fn phrase(yaw_deg: f32) -> String {
    say::facing(
        compass_word(Compass::of(yaw_deg)),
        bearing::shown_deg(yaw_deg),
    )
}

/// Paints the facing mark of a camera at `centre`: an arrow, dashed and faded when guessed, or a
/// "?" when the direction is unknown.
pub fn paint(painter: &egui::Painter, centre: Pos2, facing: Facing) {
    let p = theme::palette();
    let Facing::Known(h) = facing else {
        painter.text(
            centre + QUESTION_OFFSET,
            egui::Align2::CENTER_CENTER,
            "?",
            theme::font(theme::text::CAPTION),
            canvas::camera_colour(false),
        );
        return;
    };
    let colour = if h.guessed {
        p.accent.gamma_multiply(GUESS_ALPHA)
    } else {
        p.accent
    };
    let start = bearing::tip(centre, h.yaw_deg, START_PX);
    let end = bearing::tip(centre, h.yaw_deg, SHAFT_END_PX);
    let shaft = Stroke::new(SHAFT_PX, colour);
    if h.guessed {
        painter.extend(Shape::dashed_line(&[start, end], shaft, DASH_PX, DASH_PX));
    } else {
        painter.line_segment([start, end], shaft);
    }
    let head = head(centre, h.yaw_deg);
    // The outline in the panel colour keeps the head readable on light and dark ground alike.
    let outline = Stroke::new(1.0, p.bg_panel);
    let shape = if h.guessed {
        Shape::convex_polygon(
            head.to_vec(),
            Color32::TRANSPARENT,
            Stroke::new(1.5, colour),
        )
    } else {
        Shape::convex_polygon(head.to_vec(), colour, outline)
    };
    painter.add(shape);
}

/// The three corners of the arrow head pointing along `deg`.
fn head(centre: Pos2, deg: f32) -> [Pos2; 3] {
    let tip = bearing::tip(centre, deg, SHAFT_END_PX + HEAD_PX);
    let base = bearing::tip(centre, deg, SHAFT_END_PX);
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
    fn the_head_points_the_way_the_camera_looks() {
        let c = Pos2::new(100.0, 100.0);
        let [tip, a, b] = head(c, 90.0);
        assert!(tip.x > c.x + SHAFT_END_PX && (tip.y - c.y).abs() < 0.01);
        assert!((a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() > HEAD_PX * 0.9);
    }
}
