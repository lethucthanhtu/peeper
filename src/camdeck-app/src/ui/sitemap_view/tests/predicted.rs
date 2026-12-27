//! What the canvas, the tray and the "About prediction" list say for a prediction made by hand
//! (ADR-0078 section 6). Synthetic cameras only.

use std::cell::RefCell;
use std::rc::Rc;

use camdeck_sitemap::Likelihood;
use eframe::egui::{self, Color32, Rect};
use egui::epaint::{ClippedShape, ColorMode, Shape, TextShape};
use egui_kittest::kittest::Queryable;

use super::{dev, empty_site, key, state_with_map, state_with_unlinked_map};
use crate::i18n;
use crate::i18n::map::predict_view;
use crate::state::AppState;
use crate::story::{
    Assessment, Chip, Chord, Geometry, GeometryReason, Prediction, PredictionState,
    StoryPrediction, Target,
};
use crate::ui::sitemap_view::{ViewState, prediction, show_with_prediction};
use crate::ui::theme;
use camdeck_sitemap::{StoryId, StoryState};

/// Where the three cameras stand, far enough apart for a chip beside each.
const AT: [[f32; 2]; 3] = [[0.0, 0.0], [12.0, 0.0], [6.0, 9.0]];
const READY: Assessment = Assessment::Ready {
    percent: 65,
    window_s: (12, 25),
};
const LONG: &str =
    "Camera hành lang phía sau nhà kho số ba cạnh cổng phụ đường Nguyễn Thị Minh Khai";

fn placed() -> AppState {
    let mut state = state_with_map(3);
    let site = state.sitemap.site.as_mut().expect("a built map");
    for (n, at) in AT.iter().enumerate() {
        for (_, pose) in site.cameras.iter_mut().filter(|(v, _)| v.camera == key(n)) {
            pose.xy.value = *at;
            pose.xy.source = camdeck_geo::Source::OwnerSet;
        }
    }
    state
}

fn to_camera(n: usize) -> Target {
    Target::Camera {
        camera: key(n),
        view: camdeck_sitemap::View::Home,
    }
}

/// The way from camera 0 to camera `n` as `story::predict` makes it: it has a width only when its
/// chip has an arrival window.
fn way(n: usize, assessment: Assessment) -> Geometry {
    Geometry::Chord(Chord {
        from: AT[0],
        to: AT[n],
        learning: matches!(assessment, Assessment::Learning { .. }),
        widths_m: matches!(assessment, Assessment::Ready { .. }).then_some((0.5, 1.5)),
    })
}

fn chip(
    target: Target,
    band: Option<Likelihood>,
    assessment: Assessment,
    geometry: Geometry,
) -> Chip {
    Chip {
        target,
        band,
        assessment,
        geometry,
    }
}

fn story(id: u64, chips: Vec<Chip>) -> StoryPrediction {
    StoryPrediction {
        from: key(0),
        id: StoryId::new(id),
        state: StoryState::Overdue,
        chips,
    }
}

fn on(chips: Vec<Chip>) -> Prediction {
    Prediction {
        paths: Vec::new(),
        stories: vec![story(1, chips)],
    }
}

/// The map of `state` with `model` drawn over it.
struct Drawn {
    harness: egui_kittest::Harness<'static>,
    /// The entries of the "About prediction" list.
    listed: Vec<String>,
}

fn draw(state: AppState, model: Prediction) -> Drawn {
    let listed = Rc::new(RefCell::new(Vec::new()));
    let out = Rc::clone(&listed);
    let mut mem = ViewState::default();
    let prediction = PredictionState::On(model);
    let mut harness = egui_kittest::Harness::builder()
        .with_size(egui::vec2(1100.0, 820.0))
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui(move |ui| {
            show_with_prediction(ui, &state, &mut mem, &empty_site(), &prediction);
            let PredictionState::On(model) = &prediction else {
                return;
            };
            *out.borrow_mut() = prediction::off_canvas(
                model,
                state.sitemap.site.as_ref(),
                &mem.prediction_no_room,
                |camera| crate::story::site::camera_name(&state, camera),
            );
        });
    // A story on screen asks for a frame each second, so the harness never settles.
    harness.run_steps(4);
    let listed = listed.borrow().clone();
    Drawn { harness, listed }
}

impl Drawn {
    fn shapes(&self) -> &[ClippedShape] {
        &self.harness.output().shapes
    }

    /// The chips on the canvas: each text painted on a card of its own, with that card.
    fn chips(&self) -> Vec<(&TextShape, Rect)> {
        let shapes = self.shapes();
        let mut out = Vec::new();
        for three in shapes.windows(3) {
            if let [Shape::Rect(card), Shape::Rect(edge), Shape::Text(text)] =
                [&three[0].shape, &three[1].shape, &three[2].shape]
                && card.rect == edge.rect
                && card.fill == theme::palette().bg_card
                && edge.stroke.color == theme::palette().border_strong
            {
                out.push((text, card.rect));
            }
        }
        out
    }

    /// How many labels and headings of the side column say exactly `words`.
    fn side_labels(&self, words: &str) -> usize {
        self.harness.query_all_by_label(words).count()
    }

    fn chip_words(&self) -> Vec<String> {
        let words = self.chips().into_iter();
        words.map(|(t, _)| t.galley.text().to_owned()).collect()
    }

    /// The edge widths of the corridors in `colour`.
    fn corridors(&self, colour: Color32) -> Vec<f32> {
        let edge = ColorMode::Solid(colour.gamma_multiply(0.8));
        let paths = self.shapes().iter().filter_map(|s| match &s.shape {
            Shape::Path(p) if p.closed && p.points.len() == 4 && p.stroke.color == edge => {
                Some(p.stroke.width)
            }
            _ => None,
        });
        paths.collect()
    }

    /// How many dashes of a learning line there are.
    fn dashes(&self) -> usize {
        let muted = theme::palette().text_muted;
        let pieces = self.shapes().iter().filter(
            |s| matches!(&s.shape, Shape::LineSegment { stroke, .. } if stroke.color == muted && stroke.width == 2.0),
        );
        pieces.count()
    }
}

#[test]
fn a_long_vietnamese_name_wraps_inside_its_chip() {
    let mut state = placed();
    let camera = state.cameras.iter_mut().find(|c| c.id == dev(1));
    camera.expect("camera 1").name = LONG.to_owned();
    let likely = Some(Likelihood::Likely);
    let drawn = draw(
        state,
        on(vec![chip(to_camera(1), likely, READY, way(1, READY))]),
    );
    let chips = drawn.chips();
    let (text, card) = chips.first().expect("the chip is on the canvas");
    assert!(text.galley.text().contains(LONG));
    assert!(text.galley.rows.len() > 1, "the name needs several rows");
    assert!(text.galley.size().x <= 220.0);
    let ink = Rect::from_min_size(text.pos, text.galley.size());
    assert!(card.contains_rect(ink), "{ink:?} is outside {card:?}");
}

#[test]
fn a_learned_way_is_a_corridor_and_one_still_learned_is_dashes_without_a_number() {
    let learned = draw(
        placed(),
        on(vec![chip(
            to_camera(1),
            Some(Likelihood::Likely),
            READY,
            way(1, READY),
        )]),
    );
    assert_eq!(learned.corridors(theme::palette().success).len(), 1);
    assert_eq!(learned.dashes(), 0);
    assert_eq!(learned.chip_words(), ["Likely · Yard · 65% · 12-25 s"]);

    let k_of_n = Assessment::Learning { k: 6, n: 20 };
    let learning = draw(
        placed(),
        on(vec![chip(to_camera(1), None, k_of_n, way(1, k_of_n))]),
    );
    for colour in [
        theme::palette().success,
        theme::palette().warning,
        theme::palette().text_muted,
    ] {
        assert!(learning.corridors(colour).is_empty());
    }
    assert!(learning.dashes() > 1, "the line is broken into dashes");
    // The whole text, so neither a percent nor a time can be in it.
    assert_eq!(learning.chip_words(), ["Yard · Learning 6 of 20"]);
}

#[test]
fn a_likely_way_stands_out_from_a_possible_one() {
    let drawn = draw(
        placed(),
        on(vec![
            chip(to_camera(1), Some(Likelihood::Likely), READY, way(1, READY)),
            chip(
                to_camera(2),
                Some(Likelihood::Possible),
                READY,
                way(2, READY),
            ),
        ]),
    );
    let likely = drawn.corridors(theme::palette().success);
    let possible = drawn.corridors(theme::palette().warning);
    assert_eq!((likely.len(), possible.len()), (1, 1));
    assert!(likely[0] > possible[0], "the likely edge is the wider one");
    let words = drawn.chip_words();
    assert!(words.contains(&"Likely · Yard · 65% · 12-25 s".to_owned()));
    let possible = "Possible · Shed · 65% · 12-25 s".to_owned();
    assert!(words.contains(&possible), "{words:?}");
}

#[test]
fn a_way_without_an_arrival_window_is_only_a_chip() {
    let no_window = Assessment::NoWindow;
    let possible = Some(Likelihood::Possible);
    let drawn = draw(
        placed(),
        on(vec![chip(
            to_camera(2),
            possible,
            no_window,
            way(2, no_window),
        )]),
    );
    for colour in [
        theme::palette().success,
        theme::palette().warning,
        theme::palette().text_muted,
    ] {
        assert!(drawn.corridors(colour).is_empty());
    }
    assert_eq!(drawn.dashes(), 0);
    assert_eq!(drawn.chip_words(), ["Possible · Shed"]);
    assert!(drawn.listed.is_empty(), "{:?}", drawn.listed);
}

#[test]
fn a_chip_without_a_way_stands_beside_its_camera() {
    let at = Geometry::AtDestination {
        camera: key(1),
        reason: GeometryReason::Overdue,
        about: key(1),
    };
    let drawn = draw(
        placed(),
        on(vec![chip(to_camera(1), None, Assessment::NoWindow, at)]),
    );
    assert_eq!(
        drawn.chip_words(),
        ["Yard · The usual arrival time has passed"]
    );
    assert!(drawn.listed.is_empty(), "{:?}", drawn.listed);
}

#[test]
fn an_unplaced_camera_has_its_chip_in_the_tray_and_nowhere_else() {
    let tray = Geometry::Tray { camera: key(1) };
    let likely = Some(Likelihood::Likely);
    let drawn = draw(
        state_with_unlinked_map(3),
        on(vec![chip(to_camera(1), likely, READY, tray)]),
    );
    let words = "Likely · Yard · 65% · 12-25 s";
    let rows = drawn.harness.get_all_by_role(egui::accesskit::Role::Button);
    let labels: Vec<String> = rows
        .filter_map(|n| egui_kittest::kittest::NodeT::accesskit_node(&n).label())
        .filter(|l| l.contains(words))
        .collect();
    assert_eq!(labels.len(), 1, "{labels:?}");
    assert!(labels[0].starts_with("Yard"), "{labels:?}");
    assert!(drawn.chip_words().is_empty());
    assert!(drawn.listed.is_empty(), "{:?}", drawn.listed);
    assert_eq!(drawn.side_labels(words), 0);
    assert_eq!(drawn.side_labels(predict_view::panel_title()), 0);
}

#[test]
fn a_camera_missing_from_the_map_has_its_chip_in_both_lists() {
    let mut state = state_with_unlinked_map(3);
    let site = state.sitemap.site.as_mut().expect("a built map");
    site.cameras.retain(|view, _| view.camera != key(1));
    let tray = Geometry::Tray { camera: key(1) };
    let likely = Some(Likelihood::Likely);
    let drawn = draw(state, on(vec![chip(to_camera(1), likely, READY, tray)]));
    let words = "Likely · Yard · 65% · 12-25 s";
    assert!(drawn.chip_words().is_empty());
    assert_eq!(drawn.listed, [words]);
    assert_eq!(drawn.side_labels(words), 1);
    assert_eq!(drawn.side_labels(predict_view::panel_title()), 1);
}

#[test]
fn a_chip_with_no_room_on_the_canvas_is_listed_by_its_words() {
    // Each story puts a chip at the same camera; the places beside it run out.
    let crowd = (1..=6).map(|id| {
        let k_of_n = Assessment::Learning { k: id, n: 20 };
        let to = chip(to_camera(1), None, k_of_n, way(1, k_of_n));
        story(u64::from(id), vec![to])
    });
    let drawn = draw(
        placed(),
        Prediction {
            paths: Vec::new(),
            stories: crowd.collect(),
        },
    );
    let on_canvas = drawn.chip_words();
    assert!(!on_canvas.is_empty() && !drawn.listed.is_empty());
    let mut all = [on_canvas, drawn.listed.clone()].concat();
    all.sort();
    let every: Vec<_> = (1..=6)
        .map(|k| format!("Yard · Learning {k} of 20"))
        .collect();
    assert_eq!(all, every, "each chip is in exactly one of the two places");
}

#[test]
fn a_chip_beside_a_camera_the_map_does_not_draw_is_listed() {
    let at = Geometry::AtDestination {
        camera: key(1),
        reason: GeometryReason::Overdue,
        about: key(1),
    };
    let drawn = draw(
        state_with_unlinked_map(3),
        on(vec![chip(to_camera(1), None, Assessment::NoWindow, at)]),
    );
    assert!(drawn.chip_words().is_empty());
    assert_eq!(drawn.listed, ["Yard · The usual arrival time has passed"]);
}
