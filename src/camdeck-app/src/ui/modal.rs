//! Shared scrollable modal window and anchored floating panel helper.
//!
//! Every dialog, floating viewer, and anchored panel in CamDeck goes through this module so
//! viewport-relative max height (~85% of the viewport), vertical `ScrollArea` body scrolling,
//! and sticky headers/footers are defined in one place and work cleanly at small window sizes.

use eframe::egui::{self, Align, Align2, Layout, RichText, Stroke};

use super::icons::{self, Icon};
use super::theme::{self, radius, space, text};
use crate::i18n;

/// Maximum fraction of the viewport height a modal or floating panel may occupy.
pub const VIEWPORT_HEIGHT_FRACTION: f32 = 0.85;
/// Maximum fraction of the viewport height a dropdown / popup list may occupy.
pub const POPUP_HEIGHT_FRACTION: f32 = 0.65;
/// Fallback footer height used on the very first frame before layout measurement settles.
const DEFAULT_FOOTER_H: f32 = 46.0;
/// Minimum scrollable body height so content stays usable even in cramped viewports.
const MIN_BODY_H: f32 = 64.0;

/// Maximum outer height for a modal window or floating panel in a viewport of `viewport_height`.
pub fn max_window_height(viewport_height: f32) -> f32 {
    if viewport_height <= 0.0 {
        return 0.0;
    }
    let margin = 2.0 * space::LG;
    let capped =
        (viewport_height * VIEWPORT_HEIGHT_FRACTION).min((viewport_height - margin).max(0.0));
    capped.max(120.0_f32.min(viewport_height))
}

/// Maximum outer width for a modal window or floating panel, clamped to fit the viewport.
pub fn max_window_width(viewport_width: f32, preferred: f32) -> f32 {
    if viewport_width <= 0.0 {
        return preferred;
    }
    let usable = (viewport_width - 2.0 * space::LG).max(200.0_f32.min(viewport_width));
    preferred.min(usable)
}

/// Maximum height for a dropdown/combo popup list in a viewport of `viewport_height`.
pub fn max_popup_height(viewport_height: f32) -> f32 {
    if viewport_height <= 0.0 {
        return 200.0;
    }
    let target = viewport_height * POPUP_HEIGHT_FRACTION;
    target.min(360.0).max(96.0_f32.min(viewport_height))
}

/// Computes the vertical `ScrollArea` cap so `header + body + footer` fits inside `max_inner_h`.
pub fn body_max_height(max_inner_h: f32, header_h: f32, footer_h: f32) -> f32 {
    let available = max_inner_h - header_h - footer_h;
    available.max(MIN_BODY_H.min(max_inner_h.max(0.0)))
}

/// Configuration for a centred modal window rendered by [`show_window`].
#[derive(Clone, Copy, Debug)]
pub struct ModalSpec<'a> {
    pub id: egui::Id,
    pub title: &'a str,
    pub min_width: f32,
    pub max_width: f32,
}

impl<'a> ModalSpec<'a> {
    pub fn new(id: egui::Id, title: &'a str) -> Self {
        Self {
            id,
            title,
            min_width: 320.0,
            max_width: 560.0,
        }
    }

    pub fn widths(mut self, min_width: f32, max_width: f32) -> Self {
        self.min_width = min_width;
        self.max_width = max_width;
        self
    }
}

/// Result returned by [`show_window`].
pub struct ModalOutcome<F> {
    /// Return value of the footer closure (when the window rendered this frame).
    pub value: Option<F>,
    /// `true` when the user clicked the close button or pressed Escape (with no inner popup open).
    pub closed: bool,
}

/// Renders a scrollable body capped to fit `max_inner_h` with a sticky footer below a separator.
///
/// The footer height is measured each frame and cached in egui temporary memory keyed by `id`,
/// so the scroll area shrinks precisely to keep the action buttons visible at any viewport size.
pub fn show_scrollable<S, B, F>(
    ui: &mut egui::Ui,
    id: egui::Id,
    max_inner_h: f32,
    state: &mut S,
    body: impl FnOnce(&mut egui::Ui, &mut S) -> B,
    footer: impl FnOnce(&mut egui::Ui, &mut S, B) -> F,
) -> F {
    let footer_key = id.with("footer_h");
    let prev_footer_h = ui
        .ctx()
        .data(|d| d.get_temp::<f32>(footer_key))
        .unwrap_or(DEFAULT_FOOTER_H);
    let body_cap = body_max_height(max_inner_h, 0.0, prev_footer_h);

    let body_out = egui::ScrollArea::vertical()
        .id_salt(id.with("body"))
        .max_height(body_cap)
        .auto_shrink([false, true])
        .show(ui, |ui| body(ui, state))
        .inner;

    let footer_start = ui.cursor().top();
    ui.separator();
    let footer_out = footer(ui, state, body_out);
    let measured_footer_h = (ui.cursor().top() - footer_start).max(0.0);
    if (measured_footer_h - prev_footer_h).abs() > 1.0 {
        ui.ctx()
            .data_mut(|d| d.insert_temp(footer_key, measured_footer_h));
        ui.ctx().request_repaint();
    }
    footer_out
}

/// Renders a scrollable body + sticky footer inside an existing `Ui`, capped to ~85% of the
/// current viewport height. Used by dialog modules so both modal windows and standalone headless
/// tests share the exact same layout.
pub fn show_inline<S, B, F>(
    ui: &mut egui::Ui,
    id_salt: &str,
    state: &mut S,
    body: impl FnOnce(&mut egui::Ui, &mut S) -> B,
    footer: impl FnOnce(&mut egui::Ui, &mut S, B) -> F,
) -> F {
    let viewport_h = ui.ctx().content_rect().height();
    let cap = max_window_height(viewport_h);
    // Reserve space for window margins + sticky title header when inside a modal window.
    let inner_cap = (cap - 2.0 * space::LG - 44.0).max(MIN_BODY_H);
    show_scrollable(
        ui,
        egui::Id::unique(id_salt),
        inner_cap,
        state,
        body,
        footer,
    )
}

/// Renders a centred modal [`egui::Window`] capped to ~85% of the viewport height, with a sticky
/// title header, a vertically scrollable body, and a sticky footer.
pub fn show_window<S, B, F>(
    ctx: &egui::Context,
    spec: ModalSpec<'_>,
    state: &mut S,
    body: impl FnOnce(&mut egui::Ui, &mut S) -> B,
    footer: impl FnOnce(&mut egui::Ui, &mut S, B) -> F,
) -> ModalOutcome<F> {
    let pal = theme::palette();
    let popup_was_open = egui::Popup::is_any_open(ctx);
    let viewport = ctx.content_rect();
    let max_h = max_window_height(viewport.height());
    let max_w = max_window_width(viewport.width(), spec.max_width);
    let min_w = spec.min_width.min(max_w);
    let margin = space::LG;

    let mut open = true;
    let mut value = None;
    egui::Window::new(spec.title)
        .id(spec.id)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(viewport.center())
        .min_width(min_w)
        .max_width(max_w)
        .max_height(max_h)
        .frame(
            egui::Frame::window(&ctx.global_style())
                .fill(pal.bg_raised)
                .inner_margin(egui::Margin::same(margin as i8)),
        )
        .show(ctx, |ui| {
            ui.set_min_width((min_w - 2.0 * margin).max(0.0));
            ui.set_max_width((max_w - 2.0 * margin).max(120.0));
            let content_top = ui.cursor().top();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(spec.title)
                        .font(theme::font(text::TITLE))
                        .color(pal.text)
                        .strong(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icons::button(ui, Icon::Close, i18n::close_dialog(), true, false).clicked() {
                        open = false;
                    }
                });
            });
            ui.separator();
            let header_h = (ui.cursor().top() - content_top).max(0.0);
            let inner_max_h = (max_h - 2.0 * margin - header_h).max(MIN_BODY_H);
            value = Some(show_scrollable(
                ui,
                spec.id,
                inner_max_h,
                state,
                body,
                footer,
            ));
        });

    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        && !popup_was_open
        && !egui::Popup::is_any_open(ctx)
    {
        open = false;
    }

    ModalOutcome {
        value,
        closed: !open,
    }
}

/// Configuration for an anchored floating panel rendered by [`show_anchored_panel`].
#[derive(Clone, Copy, Debug)]
pub struct PanelSpec {
    pub id: egui::Id,
    pub anchor: Align2,
    pub offset: egui::Vec2,
    pub preferred_width: f32,
}

/// Renders an anchored floating panel (such as the notification centre) with a sticky header and a
/// vertically scrollable body capped to fit ~85% of the viewport height.
pub fn show_anchored_panel<S, H>(
    ctx: &egui::Context,
    spec: PanelSpec,
    state: &mut S,
    header: impl FnOnce(&mut egui::Ui, &mut S) -> H,
    body: impl FnOnce(&mut egui::Ui, &mut S, H),
) {
    let pal = theme::palette();
    let viewport = ctx.content_rect();
    let margin = space::MD;
    let width = max_window_width(viewport.width(), spec.preferred_width);
    let max_h = max_window_height(viewport.height()).min(
        (viewport.height() - spec.offset.y.abs() - space::SM).max(120.0_f32.min(viewport.height())),
    );

    egui::Area::new(spec.id)
        .anchor(spec.anchor, spec.offset)
        .order(egui::Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::window(&ctx.global_style())
                .fill(pal.bg_raised)
                .stroke(Stroke::new(1.0, pal.border))
                .corner_radius(radius::LG)
                .inner_margin(egui::Margin::same(margin as i8))
                .show(ui, |ui| {
                    ui.set_width((width - 2.0 * margin).max(160.0));
                    let content_top = ui.cursor().top();
                    let header_out = header(ui, state);
                    let header_h = (ui.cursor().top() - content_top).max(0.0);
                    let body_cap = body_max_height((max_h - 2.0 * margin).max(0.0), header_h, 0.0);
                    // An `Area` hands its content the size it had in the previous pass as the
                    // maximum rectangle. A scroll area that only asks for "whatever is available"
                    // therefore keeps the height of the last, possibly empty, list and never grows
                    // back (the notification list after the camera filter returned to "All").
                    // Asking for the cap as the minimum scrolled height makes the viewport start at
                    // the cap and then shrink to the real content of this pass.
                    egui::ScrollArea::vertical()
                        .id_salt(spec.id.with("body"))
                        .max_height(body_cap)
                        .min_scrolled_height(body_cap)
                        .auto_shrink([false, true])
                        .show(ui, |ui| body(ui, state, header_out));
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_window_height_tracks_viewport_fraction() {
        assert!((max_window_height(800.0) - 680.0).abs() < 0.01);
        assert!((max_window_height(400.0) - 340.0).abs() < 0.01);
        assert!(max_window_height(200.0) <= 200.0);
        assert!(max_window_height(200.0) >= 120.0);
    }

    #[test]
    fn tall_modal_caps_height_and_keeps_sticky_footer_visible_at_small_window_size() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let small_viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 400.0));
        let mut footer_rect = egui::Rect::NOTHING;
        let mut window_rect = egui::Rect::NOTHING;

        // Run two frames so measured footer height settles.
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(small_viewport),
                ..egui::RawInput::default()
            };
            theme::run_headless(&ctx, input, |ui| {
                let _ = show_window(
                    ui.ctx(),
                    ModalSpec::new(egui::Id::unique("test.tall_modal"), "Tall Modal")
                        .widths(360.0, 480.0),
                    &mut (),
                    |ui, ()| {
                        for i in 0..50 {
                            ui.label(format!("Row {i}"));
                        }
                    },
                    |ui, (), ()| {
                        let resp = theme::add_button(ui, theme::ButtonKind::Primary, "Save", true);
                        footer_rect = resp.rect;
                        window_rect = ui.clip_rect();
                    },
                );
            });
        }

        assert!(
            footer_rect.bottom() <= small_viewport.bottom(),
            "sticky footer ({footer_rect:?}) must stay inside small viewport ({small_viewport:?})"
        );
        assert!(
            footer_rect.top() >= small_viewport.top(),
            "sticky footer must stay inside viewport top"
        );
        assert!(
            window_rect.height() <= max_window_height(small_viewport.height()) + 8.0,
            "window clip height ({}) should respect viewport cap ({})",
            window_rect.height(),
            max_window_height(small_viewport.height())
        );
    }

    #[test]
    fn anchored_panel_height_follows_body_in_the_same_frame() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
        let id = egui::Id::unique("test.anchored_resize");
        let frame = |rows: usize| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..egui::RawInput::default()
            };
            theme::run_headless(&ctx, input, |ui| {
                show_anchored_panel(
                    ui.ctx(),
                    PanelSpec {
                        id,
                        anchor: Align2::RIGHT_TOP,
                        offset: egui::vec2(-space::LG, 44.0),
                        preferred_width: 380.0,
                    },
                    &mut (),
                    |ui, ()| {
                        ui.label("Header");
                    },
                    |ui, (), ()| {
                        for i in 0..rows {
                            ui.label(format!("Alarm {i}"));
                        }
                    },
                );
            });
            ctx.memory(|m| m.area_rect(id)).expect("panel shown")
        };

        for _ in 0..3 {
            frame(60);
        }
        let steady = frame(60);
        for _ in 0..3 {
            frame(0);
        }
        let empty = frame(0);
        assert!(
            empty.height() < steady.height() / 2.0,
            "an empty body must still shrink the panel: {steady:?} -> {empty:?}"
        );
        // One single frame after the list grows again (the camera filter went back to "All"):
        // the panel must already have its final height, not the stale one of the empty list.
        let first = frame(60);
        assert!(
            (first.height() - steady.height()).abs() < 0.5,
            "stale panel height after the body grew: {steady:?} -> {first:?}"
        );
    }

    #[test]
    fn anchored_panel_caps_height_at_small_viewport() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let small_viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 400.0));
        let mut body_clip = egui::Rect::NOTHING;

        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(small_viewport),
                ..egui::RawInput::default()
            };
            theme::run_headless(&ctx, input, |ui| {
                show_anchored_panel(
                    ui.ctx(),
                    PanelSpec {
                        id: egui::Id::unique("test.anchored"),
                        anchor: Align2::RIGHT_TOP,
                        offset: egui::vec2(-space::LG, 44.0),
                        preferred_width: 380.0,
                    },
                    &mut (),
                    |ui, ()| {
                        ui.label("Header");
                        ui.separator();
                    },
                    |ui, (), ()| {
                        body_clip = ui.clip_rect();
                        for i in 0..40 {
                            ui.label(format!("Alarm {i}"));
                        }
                    },
                );
            });
        }

        assert!(
            body_clip.bottom() <= small_viewport.bottom(),
            "anchored panel scroll body ({body_clip:?}) must stay inside small viewport ({small_viewport:?})"
        );
    }
}
