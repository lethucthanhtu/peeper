//! Focus order and title face of the popup header bar.

use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::*;

const EXTRA: &str = "Mark all read";

/// A header with one header action, and a body button below it.
fn harness() -> Harness<'static> {
    harness_with(false)
}

/// Like [`harness`]; `draggable` adds the strip that moves the OS window.
fn harness_with(draggable: bool) -> Harness<'static> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(520.0, 200.0))
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui(move |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            popup_header_with_extra(
                ui,
                egui::Id::unique("camdeck.test.header"),
                None,
                "Notifications",
                draggable,
                false,
                |ui| {
                    let _ = ui.button(EXTRA);
                },
            );
            let _ = ui.button("Body");
        });
    h.run();
    h
}

fn focused_label(h: &Harness<'static>) -> Option<String> {
    h.get_all_by_role(Role::Button)
        .find(|n| n.accesskit_node().is_focused())
        .and_then(|n| n.accesskit_node().data().label().map(str::to_owned))
}

/// The labels of the focused button after each of three Tab presses.
fn tab_order(mut h: Harness<'static>) -> Vec<Option<String>> {
    let mut order = Vec::new();
    for _ in 0..3 {
        h.key_press(egui::Key::Tab);
        h.run();
        order.push(focused_label(&h));
    }
    order
}

#[test]
fn tab_reaches_the_header_action_then_close_then_the_body() {
    let close = i18n::close_dialog().to_owned();
    let want = vec![Some(EXTRA.to_owned()), Some(close), Some("Body".to_owned())];
    assert_eq!(tab_order(harness()), want);
    // The drag strip of a native popup's header is no Tab stop.
    assert_eq!(tab_order(harness_with(true)), want);
}

#[test]
fn the_title_is_drawn_semibold() {
    let h = harness();
    let font = h
        .output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(t) if t.galley.text() == "Notifications" => {
                Some(t.galley.job.sections[0].format.font_id.clone())
            }
            _ => None,
        })
        .expect("the title is painted");
    assert_eq!(font, theme::font_semibold(text::TITLE));
}

#[test]
fn close_stays_at_the_right_edge_right_of_the_header_action() {
    let h = harness();
    let close = h.get_by_role_and_label(Role::Button, i18n::close_dialog());
    let extra = h.get_by_role_and_label(Role::Button, EXTRA);
    let close_rect = close.rect();
    assert!(extra.rect().max.x <= close_rect.min.x);
    assert!(close_rect.max.x > 480.0);
}
