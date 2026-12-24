//! The empty screen against its mockup frame: the framed plan with the legend, the caption and
//! the word about the scale under it, and what the card promises. Synthetic cameras only.

use camdeck_core::ids::DeviceId;
use eframe::egui::epaint::ColorMode;
use eframe::egui::{Pos2, Rect, Shape, Stroke, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use crate::i18n::map::map2d_canvas as foot;
use crate::i18n::{self, Lang};
use crate::ui::shell::tests::state_with;
use crate::ui::theme;

/// The empty screen in `lang`, drawn once in a window of the mockup's size.
fn screen(lang: Lang) -> Harness<'static> {
    i18n::set_lang(lang);
    let state = state_with(&[(&DeviceId::new("synthetic-cam-0"), "Gate")], false);
    let mut harness = Harness::builder()
        .with_size(vec2(1100.0, 780.0))
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui(move |ui| super::show(ui, &state));
    harness.run();
    harness
}

/// Every painted text with its place, top to bottom as painted.
fn texts(h: &Harness) -> Vec<(String, Rect)> {
    let shapes = h.output().shapes.iter();
    shapes
        .filter_map(|s| match &s.shape {
            Shape::Text(t) => Some((
                t.galley.text().to_owned(),
                t.galley.rect.translate(t.pos.to_vec2()),
            )),
            _ => None,
        })
        .collect()
}

/// Where `words` is painted.
fn place(texts: &[(String, Rect)], words: &str) -> Rect {
    let found = texts.iter().find(|(text, _)| text == words);
    found.map_or_else(|| panic!("{words:?} is not in {texts:?}"), |(_, r)| *r)
}

/// The plan: the dark rounded fill of the empty map, and its edge. The window behind it has the
/// same colour and is painted first.
fn plan(h: &Harness) -> (Rect, Stroke) {
    let ground = theme::palette().bg_app;
    let shapes = h.output().shapes.iter();
    let mut fills = shapes.clone().filter_map(|s| match &s.shape {
        Shape::Rect(r) if r.fill == ground && r.rect.height() > 200.0 => Some(r.rect),
        _ => None,
    });
    let rect = fills.next_back().expect("a dark plan");
    let mut edge = shapes.filter_map(|s| match &s.shape {
        Shape::Rect(r) if r.rect == rect && r.stroke.width > 0.0 => Some(r.stroke),
        _ => None,
    });
    (rect, edge.next_back().unwrap_or(Stroke::NONE))
}

#[test]
fn the_plan_has_an_edge_and_holds_the_headline() {
    let h = screen(Lang::En);
    let (plan, edge) = plan(&h);
    assert_eq!(edge, Stroke::new(1.0, theme::palette().border_strong));
    let headline = place(&texts(&h), "No camera on the map yet");
    assert!(plan.contains_rect(headline), "{headline:?} in {plan:?}");
    let middle: Pos2 = plan.center();
    assert!((headline.center().x - middle.x).abs() < 2.0);
    assert!(headline.center().y < middle.y, "a little above the middle");
}

#[test]
fn the_legend_the_caption_and_the_word_about_the_scale_stand_under_the_plan() {
    for lang in [Lang::En, Lang::Vi] {
        let h = screen(lang);
        let (plan, _) = plan(&h);
        let texts = texts(&h);
        let legend = place(&texts, foot::field_of_view_in(lang));
        let caption = place(&texts, foot::caption_in(lang));
        let scale = place(&texts, foot::scale_hidden_in(lang));
        assert!(legend.top() >= plan.bottom(), "{legend:?} under {plan:?}");
        assert!(caption.top() >= legend.center().y, "{caption:?}");
        assert!(scale.top() >= plan.bottom() && scale.right() <= plan.right() + 0.5);
        for at in [legend, caption] {
            assert!(!at.intersects(scale), "{at:?} meets {scale:?}");
        }
    }
}

#[test]
fn nothing_on_the_empty_screen_reads_like_a_measured_scale() {
    for lang in [Lang::En, Lang::Vi] {
        for (text, _) in texts(&screen(lang)) {
            assert!(!text.contains('±'), "{text:?}");
            assert!(!text.contains("5 m"), "{text:?}");
        }
    }
}

#[test]
fn the_card_ticks_that_the_scan_starts_by_itself_and_that_pictures_stay() {
    let said = [
        (
            Lang::En,
            [
                "Starts by itself when a camera is live",
                "Pictures stay on this PC",
            ],
        ),
        (
            Lang::Vi,
            [
                "Tự bắt đầu khi có camera đang phát",
                "Ảnh chụp ở lại máy này",
            ],
        ),
    ];
    for (lang, rows) in said {
        let h = screen(lang);
        let ticks: Vec<Rect> = h
            .output()
            .shapes
            .iter()
            .filter(|s| match &s.shape {
                Shape::Path(p) => p.stroke.color == ColorMode::Solid(theme::palette().text),
                _ => false,
            })
            .map(|s| s.shape.visual_bounding_rect())
            .collect();
        for words in rows {
            let row = h.get_by_label(words).rect();
            let ticked =
                |t: &&Rect| t.right() <= row.left() && row.y_range().contains(t.center().y);
            assert!(ticks.iter().any(|t| ticked(&t)), "{words:?}: {ticks:?}");
        }
    }
}

#[test]
fn the_text_says_what_the_scan_reads_and_that_cameras_may_turn() {
    let said = [
        (
            Lang::En,
            "Peeper reads pictures from your cameras to guess their position and heading. \
             While the map is open, turning (PTZ) cameras may turn by themselves for a while.",
        ),
        (
            Lang::Vi,
            "Peeper quét ảnh từ các camera để đoán vị trí và hướng nhìn. \
             Khi bản đồ đang mở, camera xoay (PTZ) có thể tự xoay một lúc.",
        ),
    ];
    for (lang, body) in said {
        place(&texts(&screen(lang)), body);
    }
}
