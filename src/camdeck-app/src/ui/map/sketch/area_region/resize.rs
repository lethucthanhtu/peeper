//! The bottom-right resize handle of an area: pointer drag, arrow keys and Enter/Space/Click.

use camdeck_config::areas::{MAP_MIN_AREA_H, MAP_MIN_AREA_W, ResolvedAreaRect};
use eframe::egui::{self, Pos2, Rect, Sense, Stroke, Vec2, accesskit::Action, accesskit::Role};

use super::super::Map2dState;
use super::super::drag::{ActiveDrag, DRAG_THRESHOLD_PX};
use super::super::keys::{KEY_STEP, consume_arrow_delta, consume_key, lock_arrows};
use super::super::transform::MapTransform;
use crate::i18n::{self, Key};
use crate::state::Msg;
use crate::ui::map::a11y::set_a11y;
use crate::ui::theme::{self, radius};

/// Hit target size for the bottom-right area resize handle (>= 24 px WCAG 2.5.8).
const RESIZE_HANDLE_SIZE: f32 = 24.0;

pub(super) fn show_resize_handle(
    ui: &mut egui::Ui,
    xform: MapTransform,
    screen_rect: Rect,
    area: &ResolvedAreaRect,
    name: &str,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    // Bottom-right resize handle (pointer drag + keyboard arrows + Enter/Space/AccessKit Click).
    //
    // Accessibility role choice: we expose this 2D corner grip as `Role::Button` rather than
    // `Role::Splitter`. On Windows UIA (NVDA and Narrator), `Role::Button` reliably exposes name,
    // description (`HelpText`), keyboard focus, and `InvokePattern`, whereas `Role::Splitter`
    // models a 1D separator with a single orientation and range value that cannot accurately
    // represent simultaneous width + height resizing. To honor `Role::Button` semantics, Enter,
    // Space, and AccessKit `Action::Click` step-expand the area (wrapping cleanly to minimum size
    // at the canvas boundary) while arrow keys resize each axis independently.
    let handle = Rect::from_min_size(
        Pos2::new(
            screen_rect.right() - RESIZE_HANDLE_SIZE,
            screen_rect.bottom() - RESIZE_HANDLE_SIZE,
        ),
        Vec2::splat(RESIZE_HANDLE_SIZE),
    );
    let resize_resp = ui.interact(
        handle,
        ui.make_persistent_id(("map2d.resize", &area.id)),
        Sense::click_and_drag(),
    );
    let resize_label = i18n::map_resize_a11y(name);
    set_a11y(
        ui,
        &resize_resp,
        Role::Button,
        &resize_label,
        Some(i18n::t(Key::MapResizeDesc)),
    );
    let grip_color = if resize_resp.hovered() || resize_resp.has_focus() || resize_resp.dragged() {
        pal.accent
    } else {
        pal.text_muted
    };
    let p = ui.painter();
    let rb = handle.right_bottom() - Vec2::splat(5.0);
    p.line_segment(
        [rb - Vec2::new(8.0, 0.0), rb - Vec2::new(0.0, 8.0)],
        Stroke::new(1.5, grip_color),
    );
    p.line_segment(
        [rb - Vec2::new(4.0, 0.0), rb - Vec2::new(0.0, 4.0)],
        Stroke::new(1.5, grip_color),
    );
    let mut step_expand =
        ui.input(|i| i.has_accesskit_action_request(resize_resp.id, Action::Click));
    if resize_resp.has_focus() {
        lock_arrows(ui, resize_resp.id);
        theme::paint_focus_ring(ui, &resize_resp, radius::MD);
        if consume_key(ui.ctx(), egui::Key::Enter) || consume_key(ui.ctx(), egui::Key::Space) {
            step_expand = true;
        } else if let Some((dx, dy, _, _)) = consume_arrow_delta(ui.ctx()) {
            let next = area
                .rect
                .resize(area.rect.w + dx * KEY_STEP, area.rect.h + dy * KEY_STEP);
            msgs.push(Msg::ResizeArea {
                id: area.id.clone(),
                rect: next,
            });
            mem.announce(i18n::map_status_resized_area(name));
        }
    }
    if step_expand {
        let grown = area
            .rect
            .resize(area.rect.w + KEY_STEP, area.rect.h + KEY_STEP);
        let next = if (grown.w - area.rect.w).abs() < 0.5 && (grown.h - area.rect.h).abs() < 0.5 {
            area.rect.resize(MAP_MIN_AREA_W, MAP_MIN_AREA_H)
        } else {
            grown
        };
        msgs.push(Msg::ResizeArea {
            id: area.id.clone(),
            rect: next,
        });
        mem.announce(i18n::map_status_resized_area(name));
    }
    if resize_resp.drag_started()
        && let Some(origin) = ui
            .input(|i| i.pointer.press_origin())
            .or_else(|| resize_resp.interact_pointer_pos())
    {
        mem.drag = Some(ActiveDrag::ResizeArea {
            id: area.id.clone(),
            start_rect: area.rect,
            current_rect: area.rect,
            origin_screen: origin,
            moved: false,
        });
    }
    if resize_resp.dragged()
        && let Some(ActiveDrag::ResizeArea {
            id,
            start_rect,
            current_rect,
            origin_screen,
            moved,
        }) = &mut mem.drag
        && id == &area.id
        && let Some(pos) = resize_resp.interact_pointer_pos()
    {
        let delta = pos - *origin_screen;
        if delta.length() >= DRAG_THRESHOLD_PX {
            *moved = true;
        }
        if *moved {
            let (dw, dh) = xform.delta_to_world(delta);
            *current_rect = start_rect.resize(
                (start_rect.w + dw).max(MAP_MIN_AREA_W),
                (start_rect.h + dh).max(MAP_MIN_AREA_H),
            );
        }
    }
    if resize_resp.drag_stopped()
        && let Some(ActiveDrag::ResizeArea {
            id,
            start_rect,
            mut current_rect,
            origin_screen,
            mut moved,
        }) = mem.drag.take()
        && id == area.id
    {
        if let Some(pos) = resize_resp.interact_pointer_pos() {
            let delta = pos - origin_screen;
            if delta.length() >= DRAG_THRESHOLD_PX {
                moved = true;
                let (dw, dh) = xform.delta_to_world(delta);
                current_rect = start_rect.resize(
                    (start_rect.w + dw).max(MAP_MIN_AREA_W),
                    (start_rect.h + dh).max(MAP_MIN_AREA_H),
                );
            }
        }
        if moved {
            msgs.push(Msg::ResizeArea {
                id: area.id.clone(),
                rect: current_rect,
            });
            mem.announce(i18n::map_status_resized_area(name));
        }
    }
}
