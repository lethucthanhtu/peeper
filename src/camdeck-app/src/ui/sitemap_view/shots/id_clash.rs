//! No two widgets of the Map screen share an id. Egui's clash check is on for these runs (a
//! debug build has it on, the shots turn it off so the warning does not draw over the frame),
//! and every state the fixture builds must draw without its warning.

use eframe::egui;
use egui::epaint::Shape;

use super::fixture::{self, Shot};
use super::frames::Scene;
use crate::i18n::{self, Lang};
use crate::ui::map::sketch::Map2dState;
use crate::ui::shell::tests::NoTiles;
use crate::ui::theme;

/// The clash warnings egui drew while the Map screen showed `scene`.
fn clashes(scene: Scene) -> Vec<String> {
    let Shot {
        state,
        mut view,
        mut grid,
    } = fixture::shot(scene, Lang::En);
    let mut sketch = Map2dState::default();
    let mut harness = egui_kittest::Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        // The warning starts with an emoji the app fonts do not have.
        .allow_missing_glyphs()
        .with_context_setup(|ctx| {
            ctx.options_mut(|o| o.warn_on_id_clash = true);
            i18n::install_fonts(ctx);
            theme::install(ctx);
            crate::ui::map::install(ctx);
        })
        .build_ui(move |ui| {
            crate::ui::map::show(ui, &state, &NoTiles, &mut sketch, &mut view, &mut grid);
        });
    harness.run_steps(3);
    harness
        .output()
        .shapes
        .iter()
        .filter_map(|c| match &c.shape {
            Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        })
        .filter(|t| t.contains(" use of ") && t.contains(" ID "))
        .collect()
}

fn assert_no_clash(scene: Scene) {
    let found = clashes(scene);
    assert!(found.is_empty(), "{scene:?}: {found:#?}");
}

#[test]
fn the_empty_map_has_no_id_clash() {
    assert_no_clash(Scene::Empty);
}

#[test]
fn a_running_scan_has_no_id_clash() {
    assert_no_clash(Scene::Scanning);
}

#[test]
fn a_turning_camera_has_no_id_clash() {
    assert_no_clash(Scene::ScanningPtz);
}

#[test]
fn a_failed_scan_has_no_id_clash() {
    assert_no_clash(Scene::ScanFailed);
}

#[test]
fn a_failed_first_scan_has_no_id_clash() {
    assert_no_clash(Scene::ScanFailedNoMap);
}

#[test]
fn the_placed_map_has_no_id_clash() {
    assert_no_clash(Scene::Placed);
}

#[test]
fn a_low_confidence_map_has_no_id_clash() {
    assert_no_clash(Scene::LowConfidence);
}

#[test]
fn a_low_confidence_map_with_a_tray_has_no_id_clash() {
    assert_no_clash(Scene::LowConfidenceTray);
}

#[test]
fn correcting_a_camera_has_no_id_clash() {
    assert_no_clash(Scene::Correct);
}

#[test]
fn a_corrected_camera_has_no_id_clash() {
    assert_no_clash(Scene::CorrectDone);
}

#[test]
fn the_map_with_blind_spots_has_no_id_clash() {
    assert_no_clash(Scene::Blind);
}

#[test]
fn the_predicted_map_has_no_id_clash() {
    assert_no_clash(Scene::Predict);
}

#[test]
fn the_map_with_prediction_off_has_no_id_clash() {
    assert_no_clash(Scene::PredictOff);
    assert_no_clash(Scene::TrackingOff);
}
