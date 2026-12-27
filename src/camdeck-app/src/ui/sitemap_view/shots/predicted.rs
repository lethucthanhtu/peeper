//! The prediction frames draw a prediction: a chip and a corridor for the learned way, a chip and
//! dashes for the one still being learned, and none of it with the switch off.

use eframe::egui;
use egui::epaint::{ClippedShape, Shape};

use super::demo::{CAMS, ROUTES, SIDE};
use super::drawn::{dashes, drawn, drawn_all, words};
use super::fixture;
use super::frames::Scene;
use crate::i18n::map::{predict, predict_view};
use crate::i18n::{self, Lang};
use crate::ui::theme;

const YARD: usize = ROUTES[0].0;

fn said(shapes: &[ClippedShape]) -> Vec<String> {
    words(shapes).into_iter().map(|(text, _)| text).collect()
}

/// The filled four-sided shapes with an edge in the colour of a likely way.
fn likely_corridors(shapes: &[ClippedShape]) -> usize {
    let edge = theme::palette().success.gamma_multiply(0.8);
    let corridors = shapes.iter().filter(|c| match &c.shape {
        Shape::Path(p) => {
            p.closed
                && p.points.len() == 4
                && p.stroke.color == egui::epaint::ColorMode::Solid(edge)
        }
        _ => false,
    });
    corridors.count()
}

fn side_is_learning() -> String {
    let learned = predict::learning(ROUTES[1].1, camdeck_sitemap::transit::LEARN_N);
    format!("{} · {learned}", CAMS[SIDE].en)
}

#[test]
fn the_predicted_map_draws_a_learned_way_and_one_still_being_learned() {
    let (_, shapes) = drawn(fixture::shot(Scene::Predict, Lang::En));
    let said = said(&shapes);
    let yard = format!("{} · {} · ", predict::likely(), CAMS[YARD].en);
    assert!(said.iter().any(|t| t.starts_with(&yard)), "{said:?}");
    assert!(said.contains(&side_is_learning()), "{said:?}");
    assert_eq!(likely_corridors(&shapes), 1);
    assert!(!dashes(&shapes, theme::palette().text_muted).is_empty());
}

/// The walks are those of the test above, which draw two chips and a corridor.
#[test]
fn the_map_with_prediction_or_tracking_off_draws_no_prediction() {
    for scene in [Scene::PredictOff, Scene::TrackingOff] {
        let (_, shapes) = drawn(fixture::shot(scene, Lang::En));
        let said = said(&shapes);
        let predicted = |t: &String| t.starts_with(predict::likely()) || *t == side_is_learning();
        assert!(!said.iter().any(predicted), "{scene:?}: {said:?}");
        assert_eq!(likely_corridors(&shapes), 0, "{scene:?}");
    }
}

/// `words` keeps only the text that lies inside the clip rectangle it is painted with, here that
/// of the scrolling side column.
#[test]
fn the_side_column_says_why_there_is_no_prediction_without_scrolling() {
    i18n::set_lang(Lang::En);
    for (scene, why, counts) in [
        (Scene::PredictOff, predict::off(), true),
        (Scene::TrackingOff, predict::tracking_off(), false),
    ] {
        let shot = fixture::shot(scene, Lang::En);
        assert!(shot.view.selected.is_some(), "the camera's facts are open");
        let (_, shapes) = drawn_all(shot);
        let said = said(&shapes);
        assert!(said.iter().any(|t| t == why), "{scene:?}: {said:?}");
        let continues = said.iter().any(|t| t == predict_view::counts_continue());
        assert_eq!(continues, counts, "{scene:?}: {said:?}");
    }
}

#[test]
fn a_shot_does_not_start_from_the_counts_of_the_one_before() {
    for _ in 0..2 {
        let (_, shapes) = drawn(fixture::shot(Scene::Predict, Lang::En));
        assert!(said(&shapes).contains(&side_is_learning()));
    }
}
