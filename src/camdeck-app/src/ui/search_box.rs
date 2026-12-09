//! The search box at the top of the camera list: a text field with a magnifier, a clear (x)
//! button while it holds text, and Esc to clear it. Screen readers hear it as "Search cameras".

use eframe::egui::{self, Sense};

use super::icons::{self, Icon};
use super::theme::{self, radius, size, text};
use crate::i18n;

/// Space kept free at the right of the field for the clear button.
const CLEAR_ROOM: i8 = 36;

/// The field's id, so Esc can tell whether it has the focus.
fn field_id(ui: &egui::Ui) -> egui::Id {
    ui.scope_id().with("camdeck.list.search")
}

/// Draws the search box and edits `query`. `focus` asks for the keyboard focus once (Ctrl+K).
/// Esc clears the text while the field has the focus; with nothing to clear it passes on as
/// usual. Returns the text field's response.
pub fn show(ui: &mut egui::Ui, query: &mut String, focus: &mut bool) -> egui::Response {
    let p = theme::palette();
    let id = field_id(ui);
    let hint = i18n::list_search_hint();
    // egui drops the focus of a text field on Esc before this frame's code runs, so "had the
    // focus a moment ago" is the test that works.
    let focused = ui.memory(|m| m.has_focus(id) || m.had_focus_last_frame(id));
    if focused
        && !query.is_empty()
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        query.clear();
        ui.memory_mut(|m| m.request_focus(id));
    }
    let right = if query.is_empty() { 10 } else { CLEAR_ROOM };
    let search = ui.add(
        egui::TextEdit::singleline(query)
            .id(id)
            .hint_text(hint)
            .font(theme::font(text::BODY))
            .desired_width(f32::INFINITY)
            .margin(egui::Margin {
                left: 30,
                right,
                top: 6,
                bottom: 6,
            }),
    );
    // The hint disappears once there is text, so the field carries its own accessible name.
    ui.ctx().accesskit_node_builder(search.id, |node| {
        node.set_label(hint);
    });
    if std::mem::take(focus) {
        search.request_focus();
    }
    if ui.is_rect_visible(search.rect) {
        icons::paint(
            ui.painter(),
            egui::Rect::from_center_size(
                search.rect.left_center() + egui::vec2(16.0, 0.0),
                egui::vec2(14.0, 14.0),
            ),
            Icon::Search,
            p.text_faint,
        );
    }
    if !query.is_empty() && clear_button(ui, search.rect).clicked() {
        query.clear();
        ui.memory_mut(|m| m.request_focus(id));
    }
    search
}

/// The x at the right end of the field: a 32 px hit area around a small icon.
fn clear_button(ui: &mut egui::Ui, field: egui::Rect) -> egui::Response {
    let side = size::MIN_HIT;
    let rect = egui::Rect::from_center_size(
        field.right_center() - egui::vec2(side / 2.0, 0.0),
        egui::vec2(side, side),
    );
    let label = i18n::shell_search_clear();
    let resp = ui
        .interact(rect, field_id(ui).with("clear"), Sense::click())
        .on_hover_text(label);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if ui.is_rect_visible(rect) {
        let p = theme::palette();
        let painter = ui.painter();
        if resp.hovered() {
            painter.rect_filled(
                rect.shrink(4.0),
                egui::CornerRadius::same(radius::CONTROL),
                p.bg_hover,
            );
        }
        icons::paint(
            painter,
            egui::Rect::from_center_size(rect.center(), egui::vec2(12.0, 12.0)),
            Icon::Close,
            if resp.hovered() { p.text } else { p.text_muted },
        );
        theme::paint_focus_ring(ui, &resp, radius::CONTROL);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Harness {
        ctx: egui::Context,
        query: String,
        focus: bool,
        time: f64,
    }

    impl Harness {
        fn new(query: &str) -> Self {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            theme::set_mode(theme::ThemeMode::Dark);
            ctx.enable_accesskit();
            Self {
                ctx,
                query: query.to_owned(),
                focus: false,
                time: 0.0,
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            self.time += 0.1;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(300.0, 200.0),
                )),
                time: Some(self.time),
                events,
                ..egui::RawInput::default()
            };
            let (query, focus) = (&mut self.query, &mut self.focus);
            let mut out = self.ctx.run_ui(input, |ui| {
                show(ui, query, focus);
            });
            out.textures_delta.clear();
            out
        }

        /// Runs the frames that let the field take the focus.
        fn focused(query: &str) -> Self {
            let mut b = Self::new(query);
            b.focus = true;
            b.frame(vec![]);
            b.frame(vec![]);
            b
        }
    }

    fn node<'a>(
        out: &'a egui::FullOutput,
        role: egui::accesskit::Role,
        label: &str,
    ) -> Option<&'a egui::accesskit::Node> {
        let update = out.platform_output.accesskit_update.as_ref()?;
        update
            .nodes
            .iter()
            .map(|(_, n)| n)
            .find(|n| n.role() == role && n.label() == Some(label))
    }

    fn escape() -> Vec<egui::Event> {
        [true, false]
            .into_iter()
            .map(|pressed| egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: Some(egui::Key::Escape),
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .collect()
    }

    fn click_at(at: egui::Pos2) -> [Vec<egui::Event>; 3] {
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        [
            vec![egui::Event::PointerMoved(at)],
            vec![press(true)],
            vec![press(false)],
        ]
    }

    #[test]
    fn the_field_has_an_accessible_name() {
        let mut b = Harness::new("");
        b.frame(vec![]);
        let out = b.frame(vec![]);
        let hint = i18n::list_search_hint();
        assert!(
            node(&out, egui::accesskit::Role::TextInput, hint).is_some(),
            "a text field named {hint:?}"
        );
    }

    #[test]
    fn esc_clears_the_text_and_keeps_the_focus() {
        let mut b = Harness::focused("cam");
        b.frame(escape());
        assert!(b.query.is_empty());
        b.query.push_str("yard");
        b.frame(vec![]);
        assert!(
            b.ctx.memory(|m| m.focused()).is_some(),
            "the field keeps the focus after Esc"
        );
    }

    #[test]
    fn esc_leaves_the_text_alone_without_the_focus() {
        let mut b = Harness::new("cam");
        b.frame(vec![]);
        b.frame(escape());
        assert_eq!(b.query, "cam");
    }

    #[test]
    fn esc_in_an_empty_field_is_not_swallowed() {
        let mut b = Harness::focused("");
        let input = egui::RawInput {
            events: escape(),
            ..egui::RawInput::default()
        };
        let mut seen = false;
        let _ = b.ctx.run_ui(input, |ui| {
            show(ui, &mut b.query, &mut b.focus);
            seen = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        });
        assert!(
            seen,
            "an empty field leaves Esc for whoever handles it next"
        );
    }

    #[test]
    fn the_clear_button_shows_only_with_text() {
        let mut b = Harness::new("");
        b.frame(vec![]);
        let out = b.frame(vec![]);
        assert!(
            node(
                &out,
                egui::accesskit::Role::Button,
                i18n::shell_search_clear()
            )
            .is_none()
        );
        b.query.push('x');
        b.frame(vec![]);
        let out = b.frame(vec![]);
        assert!(
            node(
                &out,
                egui::accesskit::Role::Button,
                i18n::shell_search_clear()
            )
            .is_some()
        );
    }

    #[test]
    fn the_clear_button_is_32_px_and_clears_the_text() {
        let mut b = Harness::new("cam");
        b.frame(vec![]);
        let out = b.frame(vec![]);
        let btn = node(
            &out,
            egui::accesskit::Role::Button,
            i18n::shell_search_clear(),
        )
        .expect("a Clear search button");
        let r = btn.bounds().expect("bounds");
        assert!(r.x1 - r.x0 >= 32.0 && r.y1 - r.y0 >= 32.0, "{r:?}");
        let at = egui::pos2(((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32);
        for events in click_at(at) {
            b.frame(events);
        }
        assert!(b.query.is_empty(), "the click cleared {:?}", b.query);
        assert!(
            b.ctx.memory(|m| m.focused()).is_some(),
            "the field takes the focus back"
        );
    }
}
