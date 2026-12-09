//! First run: no camera yet (UX-72).
//!
//! A card that is only as big as what it holds, centred in the window, with the two ways in
//! (add a camera, sign in) and a three-step tip strip below them: add a camera, arrange the
//! grid, open one fullscreen.

use eframe::egui::{self, Align, Layout, RichText, Sense};

use super::icons::{self, Icon};
use super::theme::{self, space, text};
use crate::i18n;
use crate::state::Msg;

/// The card is never wider than this.
const CARD_MAX_W: f32 = 560.0;
/// From this card width the three tips sit side by side, below it they stack.
const COLUMNS_MIN_W: f32 = 480.0;
/// A height change smaller than this does not need another frame.
const HEIGHT_EPSILON: f32 = 0.5;

/// Whether a card `width` wide has room for the tips in three columns.
fn tips_in_columns(width: f32) -> bool {
    width >= COLUMNS_MIN_W
}

/// Top edge of a card `content_h` tall that is centred in `area`, but never above it.
fn card_top(area: egui::Rect, content_h: f32) -> f32 {
    (area.center().y - content_h / 2.0).max(area.top())
}

/// Draws the first-run card in the free space of `ui`. `row_width` is the measured width of
/// the button row (kept by the caller so the row can be centred), `sign_in` the label of the
/// second button.
pub fn show(ui: &mut egui::Ui, row_width: &mut f32, sign_in: &str) -> Vec<Msg> {
    let area = ui.available_rect_before_wrap();
    let height_id = egui::Id::unique("camdeck.empty_state.height");
    let known_h = ui
        .ctx()
        .data(|d| d.get_temp::<f32>(height_id))
        .unwrap_or(0.0);
    let width = CARD_MAX_W.min(area.width());
    let card = egui::Rect::from_min_max(
        egui::pos2(area.center().x - width / 2.0, card_top(area, known_h)),
        egui::pos2(area.center().x + width / 2.0, area.bottom().max(area.top())),
    );
    let mut msgs = Vec::new();
    let out = ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(card)
            .layout(Layout::top_down(Align::Center)),
        |ui| {
            header(ui);
            msgs.extend(actions(ui, row_width, sign_in));
            ui.add_space(space::LG + space::SM);
            tips(ui, width);
        },
    );
    let content_h = out.response.rect.height();
    if (content_h - known_h).abs() > HEIGHT_EPSILON {
        ui.ctx().data_mut(|d| d.insert_temp(height_id, content_h));
        ui.ctx().request_repaint();
    }
    msgs
}

/// The icon, the title and the one-line explanation.
fn header(ui: &mut egui::Ui) {
    let pal = theme::palette();
    let (icon_rect, _) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), Sense::hover());
    icons::paint(ui.painter(), icon_rect, Icon::Video, pal.text_faint);
    ui.add_space(space::MD);
    ui.label(
        RichText::new(i18n::empty_title())
            .font(theme::font(text::HEADING))
            .color(pal.text)
            .strong(),
    );
    ui.add_space(space::XS);
    ui.add(
        egui::Label::new(
            RichText::new(i18n::empty_detail())
                .font(theme::font(text::BODY))
                .color(pal.text_muted),
        )
        .halign(Align::Center)
        .wrap(),
    );
}

/// The button row: add a camera, or sign in. Centred by the width measured last frame.
fn actions(ui: &mut egui::Ui, row_width: &mut f32, sign_in: &str) -> Vec<Msg> {
    let mut msgs = Vec::new();
    ui.add_space(space::LG);
    ui.horizontal(|ui| {
        ui.add_space(((ui.available_width() - *row_width) / 2.0).max(0.0));
        let start = ui.cursor().left();
        if theme::add_button(ui, theme::ButtonKind::Primary, i18n::add_camera(), true).clicked() {
            msgs.push(Msg::OpenAddCamera);
        }
        if theme::add_button(ui, theme::ButtonKind::Secondary, sign_in, true).clicked() {
            msgs.push(Msg::OpenBridges);
        }
        *row_width = ui.min_rect().right() - start;
    });
    msgs
}

/// The three first-run tips: side by side when the card is wide, stacked when it is narrow.
fn tips(ui: &mut egui::Ui, width: f32) {
    let steps = [
        (i18n::empty_tip1_title(), i18n::empty_tip1_detail()),
        (i18n::empty_tip2_title(), i18n::empty_tip2_detail()),
        (i18n::empty_tip3_title(), i18n::empty_tip3_detail()),
    ];
    if tips_in_columns(width) {
        ui.columns(steps.len(), |cols| {
            for (i, (col, (title, detail))) in cols.iter_mut().zip(steps).enumerate() {
                tip(col, i + 1, title, detail);
            }
        });
    } else {
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            for (i, (title, detail)) in steps.into_iter().enumerate() {
                if i > 0 {
                    ui.add_space(space::MD);
                }
                tip(ui, i + 1, title, detail);
            }
        });
    }
}

/// One tip: its number and title on top, the explanation under it.
fn tip(ui: &mut egui::Ui, number: usize, title: &str, detail: &str) {
    let pal = theme::palette();
    ui.with_layout(Layout::top_down(Align::Min), |ui| {
        ui.label(
            RichText::new(format!("{number}. {title}"))
                .font(theme::font(text::BODY))
                .color(pal.text)
                .strong(),
        );
        ui.add_space(space::XXS);
        ui.add(
            egui::Label::new(
                RichText::new(detail)
                    .font(theme::font(text::BODY_SM))
                    .color(pal.text_muted),
            )
            .wrap(),
        );
    });
}

#[cfg(test)]
mod tests {
    use eframe::egui::accesskit::Role;

    use super::*;

    fn area(h: f32) -> egui::Rect {
        egui::Rect::from_min_size(egui::pos2(0.0, 100.0), egui::vec2(800.0, h))
    }

    #[test]
    fn the_card_is_centred_when_it_fits_and_sticks_to_the_top_when_it_does_not() {
        assert_eq!(card_top(area(600.0), 200.0), 100.0 + 300.0 - 100.0);
        assert_eq!(card_top(area(150.0), 400.0), 100.0);
        assert_eq!(card_top(area(600.0), 0.0), 400.0);
    }

    #[test]
    fn tips_sit_in_columns_only_when_the_card_is_wide_enough() {
        assert!(tips_in_columns(CARD_MAX_W));
        assert!(tips_in_columns(COLUMNS_MIN_W));
        assert!(!tips_in_columns(COLUMNS_MIN_W - 1.0));
        assert!(!tips_in_columns(320.0));
    }

    fn setup() -> egui::Context {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        theme::set_mode(theme::ThemeMode::Dark);
        ctx.enable_accesskit();
        ctx
    }

    fn frame(
        ctx: &egui::Context,
        size: egui::Vec2,
        row_width: &mut f32,
        events: Vec<egui::Event>,
    ) -> (Vec<Msg>, egui::FullOutput) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..egui::RawInput::default()
        };
        let mut msgs = Vec::new();
        let mut out = ctx.run_ui(input, |ui| {
            msgs = show(ui, row_width, "Sign in");
        });
        out.textures_delta.clear();
        (msgs, out)
    }

    /// Runs frames until the card has measured itself and stopped moving.
    fn settle(ctx: &egui::Context, size: egui::Vec2, row_width: &mut f32) -> egui::FullOutput {
        let mut out = frame(ctx, size, row_width, vec![]).1;
        for _ in 0..4 {
            out = frame(ctx, size, row_width, vec![]).1;
        }
        out
    }

    fn nodes(out: &egui::FullOutput) -> Vec<egui::accesskit::Node> {
        out.platform_output
            .accesskit_update
            .as_ref()
            .map(|u| u.nodes.iter().map(|(_, n)| n.clone()).collect())
            .unwrap_or_default()
    }

    fn bounds_of(out: &egui::FullOutput, label: &str, role: Role) -> egui::accesskit::Rect {
        nodes(out)
            .iter()
            .find(|n| n.label() == Some(label) && n.role() == role)
            .and_then(|n| n.bounds())
            .unwrap_or_else(|| panic!("no {role:?} named {label:?}"))
    }

    #[test]
    fn the_card_is_centred_in_the_window_and_the_button_is_reachable() {
        let ctx = setup();
        let mut row = 0.0;
        let size = egui::vec2(900.0, 700.0);
        let out = settle(&ctx, size, &mut row);
        let title = nodes(&out)
            .into_iter()
            .find(|n| {
                n.value() == Some(i18n::empty_title()) || n.label() == Some(i18n::empty_title())
            })
            .and_then(|n| n.bounds())
            .expect("title");
        let add = bounds_of(&out, i18n::add_camera(), Role::Button);
        let tip3 = nodes(&out)
            .into_iter()
            .filter(|n| {
                n.value()
                    .is_some_and(|v| v.contains(i18n::empty_tip3_title()))
                    || n.label()
                        .is_some_and(|v| v.contains(i18n::empty_tip3_title()))
            })
            .filter_map(|n| n.bounds())
            .next()
            .expect("third tip");
        let top = title.y0.min(add.y0);
        let bottom = tip3.y1.max(add.y1);
        let middle = (top + bottom) / 2.0;
        assert!(
            (middle - f64::from(size.y) / 2.0).abs() < 60.0,
            "content spans {top}..{bottom}, window is {} tall",
            size.y
        );
        assert!(top > 0.0 && bottom < f64::from(size.y));
    }

    #[test]
    fn all_three_tips_are_in_the_accessibility_tree() {
        let ctx = setup();
        let mut row = 0.0;
        let out = settle(&ctx, egui::vec2(900.0, 700.0), &mut row);
        let texts: Vec<String> = nodes(&out)
            .iter()
            .filter_map(|n| n.value().or_else(|| n.label()).map(str::to_owned))
            .collect();
        for (n, title) in [
            (1, i18n::empty_tip1_title()),
            (2, i18n::empty_tip2_title()),
            (3, i18n::empty_tip3_title()),
        ] {
            let want = format!("{n}. {title}");
            assert!(texts.contains(&want), "missing {want:?}");
        }
    }

    #[test]
    fn a_narrow_window_stacks_the_tips_and_keeps_every_one_visible() {
        let ctx = setup();
        let mut row = 0.0;
        let size = egui::vec2(360.0, 900.0);
        let out = settle(&ctx, size, &mut row);
        let mut tops = Vec::new();
        for (n, title) in [
            (1, i18n::empty_tip1_title()),
            (2, i18n::empty_tip2_title()),
            (3, i18n::empty_tip3_title()),
        ] {
            let want = format!("{n}. {title}");
            let b = nodes(&out)
                .into_iter()
                .find(|node| {
                    node.value() == Some(want.as_str()) || node.label() == Some(want.as_str())
                })
                .and_then(|node| node.bounds())
                .unwrap_or_else(|| panic!("missing {want:?}"));
            assert!(
                b.x0 >= 0.0 && b.x1 <= f64::from(size.x),
                "{want} fits the width: {b:?}"
            );
            tops.push(b.y0);
        }
        assert!(tops[0] < tops[1] && tops[1] < tops[2], "stacked: {tops:?}");
    }

    #[test]
    fn the_add_camera_button_opens_the_add_dialog() {
        let ctx = setup();
        let mut row = 0.0;
        let size = egui::vec2(900.0, 700.0);
        let out = settle(&ctx, size, &mut row);
        let b = bounds_of(&out, i18n::add_camera(), Role::Button);
        let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut msgs = frame(&ctx, size, &mut row, vec![egui::Event::PointerMoved(at)]).0;
        msgs.extend(frame(&ctx, size, &mut row, vec![press(true)]).0);
        msgs.extend(frame(&ctx, size, &mut row, vec![press(false)]).0);
        assert!(
            msgs.iter().any(|m| matches!(m, Msg::OpenAddCamera)),
            "{msgs:?}"
        );
    }
}
