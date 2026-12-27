//! Drawing for the ephemeral prediction layer on the 2D Map (ADR-0078 S2).

use eframe::egui::{self, Color32, FontId, Pos2, Rect, Shape, Stroke, Vec2};

use camdeck_sitemap::model::SiteFile;

use crate::i18n::map::{predict, predict_view};
use crate::story::{
    Assessment, Chip, Geometry, Prediction, PredictionState, StoryPrediction, Target,
};
use crate::ui::map::view::cards::card;
use crate::ui::theme;

use super::canvas::Frame;

/// The space kept free around the point of a camera.
const CAMERA_BOX: f32 = 26.0;
/// From the point a chip belongs to to the chip: just clear of a camera at that same point.
const CHIP_GAP: f32 = CAMERA_BOX / 2.0 + 1.0;
const CHIP_PAD: f32 = 6.0;

/// Names one chip from frame to frame.
pub(crate) type ChipKey = (camdeck_sitemap::story::StoryId, Target);

fn chip_key(story: &StoryPrediction, chip: &crate::story::Chip) -> ChipKey {
    (story.id, chip.target.clone())
}

/// Whether the saved map actually draws this camera. Prediction placement deliberately follows
/// the map marker, rather than the live pose state.
pub(crate) fn drawn_at(
    site: &camdeck_sitemap::model::SiteFile,
    camera: &camdeck_sitemap::CameraKey,
) -> Option<[f32; 2]> {
    super::badge::drawn_at(site, camera)
}

/// Draws within-view arrows and cross-camera corridors behind camera markers.
pub(super) fn paint(painter: &egui::Painter, frame: &Frame, state: &PredictionState) {
    let PredictionState::On(model) = state else {
        return;
    };
    for path in &model.paths {
        let points: Vec<_> = std::iter::once(path.start)
            .chain(path.points)
            .map(|p| frame.to_screen(p))
            .collect();
        for (i, pair) in points.windows(2).enumerate() {
            let alpha = (190.0 * (1.0 - i as f32 / points.len().max(2) as f32)).round() as u8;
            let colour = theme::palette()
                .info
                .gamma_multiply(f32::from(alpha) / 255.0);
            painter.line_segment([pair[0], pair[1]], Stroke::new(2.0, colour));
        }
        if let Some(pair) = points.windows(2).last() {
            arrow_head(
                painter,
                pair[0],
                pair[1],
                theme::palette().info.gamma_multiply(0.25),
            );
        }
    }
    for story in &model.stories {
        for chip in &story.chips {
            let Geometry::Chord(chord) = &chip.geometry else {
                continue;
            };
            let a = frame.to_screen(chord.from);
            let b = frame.to_screen(chord.to);
            let colour = match chip.band {
                Some(camdeck_sitemap::Likelihood::Likely) => theme::palette().success,
                Some(camdeck_sitemap::Likelihood::Possible) => theme::palette().warning,
                None => theme::palette().text_muted,
            };
            if chord.learning {
                painter.extend(Shape::dashed_line(
                    &[a, b],
                    Stroke::new(2.0, colour),
                    5.0,
                    4.0,
                ));
            } else if let Some((start, end)) = chord.widths_m {
                let prominence = if chip.band == Some(camdeck_sitemap::Likelihood::Likely) {
                    3.5
                } else {
                    2.0
                };
                corridor(painter, frame, chord, (start, end), colour, prominence);
            }
        }
    }
}

fn corridor(
    painter: &egui::Painter,
    frame: &Frame,
    chord: &crate::story::Chord,
    widths: (f32, f32),
    colour: Color32,
    prominence: f32,
) {
    let (start, end) = widths;
    let from = chord.from;
    let to = chord.to;
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let len = dx.hypot(dy).max(0.001);
    let normal = [-dy / len, dx / len];
    let points = [
        [from[0] + normal[0] * start, from[1] + normal[1] * start],
        [to[0] + normal[0] * end, to[1] + normal[1] * end],
        [to[0] - normal[0] * end, to[1] - normal[1] * end],
        [from[0] - normal[0] * start, from[1] - normal[1] * start],
    ];
    painter.add(Shape::convex_polygon(
        points.into_iter().map(|p| frame.to_screen(p)).collect(),
        colour.gamma_multiply(0.18),
        Stroke::new(prominence, colour.gamma_multiply(0.8)),
    ));
}

fn arrow_head(painter: &egui::Painter, from: Pos2, to: Pos2, colour: Color32) {
    let delta = to - from;
    let len = delta.length();
    if len < 1.0 {
        return;
    }
    let dir = delta / len;
    let side = Vec2::new(-dir.y, dir.x);
    painter.line_segment([to, to - dir * 8.0 + side * 4.0], Stroke::new(2.0, colour));
    painter.line_segment([to, to - dir * 8.0 - side * 4.0], Stroke::new(2.0, colour));
}

/// Paints a compact, non-interactive chip at its map anchor. Returns the chips that belong on the
/// canvas and found no free room there.
pub(super) fn chips(
    painter: &egui::Painter,
    frame: &Frame,
    state: &PredictionState,
    cx: &super::markers::Ctx<'_>,
    names: impl Fn(&camdeck_sitemap::CameraKey) -> String,
) -> Vec<ChipKey> {
    let PredictionState::On(model) = state else {
        return Vec::new();
    };
    let mut no_room = Vec::new();
    let clip = painter.clip_rect();
    let mut occupied: Vec<Rect> = cx
        .site
        .cameras
        .keys()
        .filter_map(|view| {
            super::badge::drawn_at(cx.site, &view.camera).map(|point| {
                Rect::from_center_size(frame.to_screen(point), Vec2::splat(CAMERA_BOX))
            })
        })
        .filter(|rect| rect.intersects(clip))
        .collect();
    for story in &model.stories {
        for chip in &story.chips {
            if matches!(chip.geometry, Geometry::Tray { .. } | Geometry::None) {
                continue;
            }
            let Some(anchor) = anchor(&chip.geometry, frame, cx.site) else {
                no_room.push(chip_key(story, chip));
                continue;
            };
            let text = chip_text(chip, &names);
            if let Some(rect) = paint_chip(painter, clip, anchor, &text, &occupied) {
                occupied.push(rect);
            } else {
                no_room.push(chip_key(story, chip));
            }
        }
    }
    no_room
}

fn paint_chip(
    painter: &egui::Painter,
    clip: Rect,
    anchor: Pos2,
    text: &str,
    occupied: &[Rect],
) -> Option<Rect> {
    let galley = painter.layout(
        text.to_owned(),
        FontId::proportional(11.0),
        theme::palette().text,
        (clip.width() - 24.0).clamp(1.0, 220.0),
    );
    let size = galley.size() + Vec2::splat(2.0 * CHIP_PAD);
    let candidates = [
        anchor + Vec2::new(CHIP_GAP, -size.y - CHIP_GAP),
        anchor + Vec2::new(-size.x - CHIP_GAP, -size.y - CHIP_GAP),
        anchor + Vec2::new(CHIP_GAP, CHIP_GAP),
        anchor + Vec2::new(-size.x - CHIP_GAP, CHIP_GAP),
    ];
    let rect = candidates.into_iter().find_map(|min| {
        let rect = Rect::from_min_size(min, size);
        let delta = Vec2::new(
            (clip.left() - rect.left()).max(0.0) - (rect.right() - clip.right()).max(0.0),
            (clip.top() - rect.top()).max(0.0) - (rect.bottom() - clip.bottom()).max(0.0),
        );
        let rect = rect.translate(delta);
        (clip.contains_rect(rect) && occupied.iter().all(|other| !rect.intersects(*other)))
            .then_some(rect)
    })?;
    painter.rect_filled(rect, 6.0, theme::palette().bg_card);
    painter.rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0, theme::palette().border_strong),
        egui::StrokeKind::Inside,
    );
    painter.galley(
        rect.min + Vec2::splat(CHIP_PAD),
        galley,
        theme::palette().text,
    );
    Some(rect)
}

fn anchor(
    geometry: &Geometry,
    frame: &Frame,
    site: &camdeck_sitemap::model::SiteFile,
) -> Option<Pos2> {
    match geometry {
        Geometry::Chord(chord) => Some(frame.to_screen(chord.to)),
        Geometry::AtDestination { camera, .. } => {
            super::badge::drawn_at(site, camera).map(|point| frame.to_screen(point))
        }
        Geometry::Tray { .. } | Geometry::None => None,
    }
}

fn chip_text(
    chip: &crate::story::Chip,
    names: &impl Fn(&camdeck_sitemap::CameraKey) -> String,
) -> String {
    let title = match &chip.target {
        Target::Camera { camera, .. } => names(camera),
        Target::BlindSpot { near, .. } => predict::blind_spot_near(&names(near)),
        Target::LeftSite => predict::left_site().to_owned(),
        Target::Indoors => predict::indoors().to_owned(),
        Target::StandingStill => predict::standing_still().to_owned(),
    };
    let detail = match chip.assessment {
        Assessment::Learning { k, n } => predict::learning(k, n),
        Assessment::Ready { percent, window_s } => {
            predict::share_and_window(percent, window_s.0, window_s.1)
        }
        Assessment::NoWindow => String::new(),
    };
    let text = if detail.is_empty() {
        title
    } else {
        format!("{title} · {detail}")
    };
    let text = match chip.band {
        Some(camdeck_sitemap::Likelihood::Likely) => format!("{} · {text}", predict::likely()),
        Some(camdeck_sitemap::Likelihood::Possible) => {
            format!("{} · {text}", predict::possible())
        }
        None => text,
    };
    match chip.geometry {
        Geometry::AtDestination { reason, .. } => {
            format!("{text} · {}", predict::geometry_reason(reason))
        }
        _ => text,
    }
}

/// The card that says why the layer draws nothing: the switch is off, while the counts go on, or
/// story tracking is off. No card while the layer is on. The toolbar's popover explains the rest.
pub(super) fn status(ui: &mut egui::Ui, state: &PredictionState) {
    match state {
        PredictionState::Off => card(ui, |ui| {
            super::panels::heading(ui, predict::off());
            ui.label(predict_view::counts_continue());
        }),
        PredictionState::TrackingOff => card(ui, |ui| {
            super::panels::heading(ui, predict::tracking_off());
        }),
        PredictionState::On(_) => {}
    }
}

/// Whether the chip shows in the tray, beside the row of its camera. A camera that is not in the
/// saved map has no row there, so its chip must be listed instead.
fn in_tray(site: Option<&SiteFile>, chip: &Chip) -> bool {
    match &chip.geometry {
        Geometry::Tray { camera } => site.is_some_and(|site| super::tray::has_row(site, camera)),
        _ => false,
    }
}

pub(super) fn has_panel_entries(state: &PredictionState, site: &SiteFile) -> bool {
    matches!(
        state,
        PredictionState::On(model)
            if model.stories.iter().any(|story| {
                story.chips.iter().any(|chip| !in_tray(Some(site), chip))
            })
    )
}

/// The side pane keeps a readable fallback for map chips and is the only home for sinks and
/// blind spots. This avoids silently losing a chip when a narrow map has no free drawing space.
pub(super) fn panel_entries(
    ui: &mut egui::Ui,
    state: &PredictionState,
    site: &SiteFile,
    names: impl Fn(&camdeck_sitemap::CameraKey) -> String,
) {
    let PredictionState::On(model) = state else {
        return;
    };
    super::panels::heading(ui, predict_view::panel_title());
    for story in &model.stories {
        for chip in &story.chips {
            if !in_tray(Some(site), chip) {
                ui.label(chip_text(chip, &names));
            }
        }
    }
}

/// The words of every chip the canvas does not show: those with no position on the map, and those
/// in `no_room`. A chip in the tray is not listed, as it shows there beside its camera.
pub(crate) fn off_canvas(
    model: &Prediction,
    site: Option<&SiteFile>,
    no_room: &[ChipKey],
    names: impl Fn(&camdeck_sitemap::CameraKey) -> String,
) -> Vec<String> {
    let mut out = Vec::new();
    for story in &model.stories {
        for chip in &story.chips {
            let nowhere = matches!(chip.geometry, Geometry::None | Geometry::Tray { .. })
                && !in_tray(site, chip);
            if nowhere || no_room.contains(&chip_key(story, chip)) {
                out.push(chip_text(chip, &names));
            }
        }
    }
    out
}

/// Text appended to the matching camera in the tray, never floated on a made-up map location.
pub(super) fn tray_labels(
    state: &PredictionState,
    camera: &camdeck_sitemap::CameraKey,
    names: impl Fn(&camdeck_sitemap::CameraKey) -> String,
) -> Vec<String> {
    let PredictionState::On(model) = state else {
        return Vec::new();
    };
    model
        .stories
        .iter()
        .flat_map(|story| &story.chips)
        .filter_map(|chip| match &chip.geometry {
            Geometry::Tray { camera: tray } if tray == camera => Some(chip_text(chip, &names)),
            _ => None,
        })
        .collect()
}

pub(crate) fn switch(
    ui: &mut egui::Ui,
    state: &crate::state::AppState,
) -> Option<crate::state::Msg> {
    let mut on = state.settings.map.prediction;
    let response = theme::toggle_switch(ui, &mut on, predict_view::switch());
    if response.changed() {
        let mut config = state.settings.map.clone();
        config.prediction = on;
        return Some(crate::state::Msg::SetMapConfig(config));
    }
    None
}
