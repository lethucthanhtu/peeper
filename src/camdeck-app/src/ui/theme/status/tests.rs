//! Tests of the status marks and notices: size, tint and that red never stands alone.

use eframe::egui::accesskit::Role;
use eframe::egui::{self, Color32, Margin, Shape};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::*;
use crate::ui::theme::{self, DARK, LIGHT, ThemeMode, button_with_palette, contrast, install};

/// Runs `add` once in a 600 x 400 frame and returns its result with every shape it painted.
fn frame<R>(mode: ThemeMode, add: impl FnOnce(&mut egui::Ui) -> R) -> (R, Vec<Shape>) {
    let ctx = egui::Context::default();
    crate::i18n::install_fonts(&ctx);
    install(&ctx);
    theme::set_mode(mode);
    let mut add = Some(add);
    let mut out = None;
    let full = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(600.0, 400.0),
            )),
            ..Default::default()
        },
        |ui| {
            if let Some(f) = add.take() {
                out = Some(f(ui));
            }
        },
    );
    let mut full = full;
    full.textures_delta.clear();
    let shapes = full.shapes.into_iter().map(|c| c.shape).collect();
    (out.expect("the frame ran"), shapes)
}

fn in_ui<R>(add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    frame(ThemeMode::Dark, add).0
}

/// True when `shapes` hold a stroked path in `color`: what an icon is made of, as opposed to the
/// rect of a frame, the circle of a dot or the glyphs of a label.
fn has_icon_path(shapes: &[Shape], color: Color32) -> bool {
    shapes.iter().any(|s| match s {
        Shape::Path(p) => p.stroke.color == egui::epaint::ColorMode::Solid(color),
        Shape::Vec(v) => has_icon_path(v, color),
        _ => false,
    })
}

fn modes() -> [(ThemeMode, &'static theme::Palette); 2] {
    [(ThemeMode::Dark, &DARK), (ThemeMode::Light, &LIGHT)]
}

#[test]
fn the_idle_status_tone_uses_the_offline_grey() {
    assert_eq!(StatusTone::Idle.color(), theme::palette().offline);
    assert_ne!(StatusTone::Idle.color(), theme::palette().text_faint);
}

#[test]
fn a_status_chip_pads_10_by_5_round_its_line() {
    assert_eq!(theme::STATUS_CHIP_MARGIN, Margin::symmetric(10, 5));
    let chip = in_ui(|ui| status_chip(ui, StatusTone::Good, "Running").rect);
    assert_eq!(chip.height(), 26.0, "{chip:?}");
}

#[test]
fn an_error_notice_pads_12_by_10() {
    assert_eq!(theme::ERROR_NOTICE_MARGIN, Margin::symmetric(12, 10));
    let (outer, line) = in_ui(|ui| {
        let line = ui.fonts_mut(|f| f.row_height(&theme::font(theme::text::BODY_SM)));
        let outer = ui.scope(|ui| error_notice(ui, "Failed")).response.rect;
        (outer, line)
    });
    // One line, 10 above and below, inside a 1 px border.
    assert!(
        (outer.height() - (line + 20.0 + 2.0)).abs() < 0.5,
        "notice {} high for a {line} line",
        outer.height()
    );
}

#[test]
fn a_failed_status_is_drawn_as_an_icon_and_the_others_stay_dots() {
    for (mode, p) in modes() {
        let (_, bad) = frame(mode, |ui| status_dot(ui, StatusTone::Bad));
        assert!(has_icon_path(&bad, p.danger), "{mode:?}: a red dot alone");
        for tone in [StatusTone::Good, StatusTone::Warn, StatusTone::Idle] {
            let (_, other) = frame(mode, |ui| status_dot(ui, tone));
            assert!(!has_icon_path(&other, tone.color()), "{mode:?} {tone:?}");
        }
    }
}

#[test]
fn a_failed_status_chip_carries_the_icon_next_to_its_label() {
    for (mode, p) in modes() {
        let (_, shapes) = frame(mode, |ui| status_chip(ui, StatusTone::Bad, "Offline"));
        assert!(has_icon_path(&shapes, p.danger), "{mode:?}");
    }
}

#[test]
fn error_notices_and_alerts_carry_a_warning_icon() {
    for (mode, p) in modes() {
        let (_, notice) = frame(mode, |ui| error_notice(ui, "Could not connect"));
        assert!(has_icon_path(&notice, p.danger), "{mode:?} notice");
        let (_, alert) = frame(mode, |ui| {
            error_alert(ui, "Wrong password");
        });
        assert!(has_icon_path(&alert, p.danger), "{mode:?} alert");
    }
}

#[test]
fn a_danger_line_leads_with_the_icon_and_returns_its_text() {
    for (mode, p) in modes() {
        let (resp, shapes) = frame(mode, |ui| danger_line(ui, "Bad name", text::CAPTION));
        assert!(has_icon_path(&shapes, p.danger), "{mode:?}");
        assert!(resp.rect.width() > 0.0, "{mode:?}: the text is laid out");
    }
}

#[test]
fn the_notice_icon_clears_3_to_1_on_the_notice_fill() {
    for p in [&DARK, &LIGHT] {
        let c = contrast(p.danger, p.danger_bg);
        assert!(c >= 3.0, "danger on danger_bg is {c:.2}:1");
    }
}

#[test]
fn danger_buttons_carry_an_icon_and_the_other_kinds_do_not() {
    for (mode, p) in modes() {
        for (kind, color) in [
            (theme::ButtonKind::Danger, p.danger),
            (theme::ButtonKind::DangerSolid, p.on_danger),
        ] {
            let (_, shapes) = frame(mode, |ui| ui.add(button_with_palette(p, kind, "Delete")));
            assert!(has_icon_path(&shapes, color), "{mode:?} {kind:?}");
        }
        for kind in [
            theme::ButtonKind::Primary,
            theme::ButtonKind::Secondary,
            theme::ButtonKind::Ghost,
        ] {
            let color = p.text;
            let (_, shapes) = frame(mode, |ui| ui.add(button_with_palette(p, kind, "Save")));
            assert!(!has_icon_path(&shapes, color), "{mode:?} {kind:?}");
        }
    }
}

#[test]
fn a_danger_button_keeps_its_accessible_name() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(300.0, 80.0))
        .with_context_setup(|ctx| {
            crate::i18n::install_fonts(ctx);
            install(ctx);
        })
        .build_ui(|ui| {
            ui.add(button_with_palette(
                theme::palette(),
                theme::ButtonKind::Danger,
                "Delete",
            ));
        });
    h.run();
    h.get_by_role_and_label(Role::Button, "Delete");
}
