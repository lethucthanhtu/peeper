//! The Picture Lightbox viewport: a full-bleed dark overlay, native or embedded.

use eframe::egui::{self, Pos2, Vec2};

use super::{
    ModalSpec, PopupManager, build_viewport_builder, capture_popup_rect,
    handle_popup_frameless_chrome, popup_viewport_id, theme,
};

/// Builds the OS `ViewportBuilder` for a full-bleed frameless lightbox viewport.
pub(super) fn build_lightbox_viewport_builder(
    spec: &ModalSpec<'_>,
    initial_pos: Option<Pos2>,
    initial_size: Vec2,
    level: egui::WindowLevel,
) -> egui::ViewportBuilder {
    build_viewport_builder(spec, initial_pos, initial_size, false, level)
}

/// Renders a full-bleed dark overlay (the Picture Lightbox).
///
/// When native OS viewports are active (`popups.uses_native_viewport(ctx)`), opens a dedicated
/// frameless native OS viewport centred over the parent window, raises and focuses it on arrival,
/// and routes its keyboard input (`Esc`, `Left`, `Right`) to `body`. When embedded fallback is
/// active, draws a full-viewport `Order::Foreground` area moved to the top of the root context.
///
/// `body` receives `(ui, state, is_native)` and returns `true` when the lightbox requests close.
/// Returns `true` when the lightbox should close (from `body`, OS close button, or outside scrim
/// click).
pub fn show_lightbox_viewport<S>(
    ctx: &egui::Context,
    popups: &mut PopupManager,
    spec: ModalSpec<'_>,
    state: &mut S,
    body: impl FnOnce(&mut egui::Ui, &mut S, bool) -> bool,
) -> bool {
    if popups.uses_native_viewport(ctx) {
        let viewport_id = popup_viewport_id(spec.kind);
        let arriving = !popups.active.contains_key(spec.kind);
        let parent_outer = ctx.input(|i| i.viewport().outer_rect);
        let (initial_pos, initial_size) = popups.ensure_active(
            spec.kind,
            parent_outer,
            spec.default_size,
            spec.min_size,
            spec.anchor,
        );
        let level = popups.window_level(spec.kind, spec.title);
        let builder = build_lightbox_viewport_builder(&spec, initial_pos, initial_size, level);

        let mut entered = false;
        let mut live_rect = None;
        let mut body_opt = Some(body);

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ctx.show_viewport_immediate(viewport_id, builder, |ui, _class| {
                entered = true;
                let vp_ctx = ui.ctx().clone();
                live_rect = vp_ctx.input(|i| capture_popup_rect(i.viewport()));
                let mut closed = vp_ctx.input(|i| i.viewport().close_requested());
                let pal = theme::palette();

                egui::CentralPanel::no_frame()
                    .frame(egui::Frame::new().fill(pal.scrim_lightbox))
                    .show(ui, |ui| {
                        if let Some(b) = body_opt.take() {
                            closed |= b(ui, state, true);
                        }
                    });

                handle_popup_frameless_chrome(&vp_ctx, spec.id, spec.resizable);
                closed
            })
        }));

        match result {
            Ok(mut closed) => {
                if spec.dismiss_on_outside_click && popups.scrim_dismissed {
                    closed = true;
                }
                popups.record_live(spec.kind, live_rect, closed);
                if !closed {
                    if arriving {
                        ctx.send_viewport_cmd_to(viewport_id, egui::ViewportCommand::Focus);
                    }
                    if spec.modal {
                        popups.modal_open_this_frame = Some(viewport_id);
                        popups.modal_dismiss_on_scrim = spec.dismiss_on_outside_click;
                    }
                }
                return closed;
            }
            Err(payload) => {
                if entered {
                    std::panic::resume_unwind(payload);
                }
                tracing::warn!(
                    kind = spec.kind,
                    "native lightbox viewport could not be created; falling back to embedded overlay"
                );
                popups.embed_fallback = true;
                if let Some(b) = body_opt.take() {
                    return show_embedded_lightbox(ctx, spec.id, state, b);
                }
                return false;
            }
        }
    }

    show_embedded_lightbox(ctx, spec.id, state, body)
}

fn show_embedded_lightbox<S>(
    ctx: &egui::Context,
    id: egui::Id,
    state: &mut S,
    body: impl FnOnce(&mut egui::Ui, &mut S, bool) -> bool,
) -> bool {
    let viewport = ctx.content_rect();
    if !viewport.is_positive() {
        return false;
    }
    let mut closed = false;
    let area = egui::Area::new(id)
        .fixed_pos(viewport.min)
        .order(egui::Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            ui.set_min_size(viewport.size());
            ui.set_max_size(viewport.size());
            closed = body(ui, state, false);
        });
    ctx.move_to_top(area.response.layer_id);
    closed
}
