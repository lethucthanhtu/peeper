//! One area on the canvas: the painted region and header, the title, the Rename button and the
//! move handling. The resize handle is in `resize`.

use camdeck_config::areas::{MAP_AREA_HEADER_H, ResolvedAreaRect};
use eframe::egui::{
    self, CornerRadius, Pos2, Rect, Sense, Stroke, Vec2, accesskit::Action, accesskit::Role,
};

use super::drag::{ActiveDrag, DRAG_THRESHOLD_PX};
use super::keys::{KEY_STEP, consume_arrow_delta, consume_key, lock_arrows};
use super::rename::{InlineRename, show_inline_rename};
use super::transform::MapTransform;
use super::{Map2dState, MapFocus};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::ui::icons::{self, Icon};
use crate::ui::map::a11y::set_a11y;
use crate::ui::theme::{self, radius, space, text};

mod resize;

#[allow(clippy::too_many_arguments)]
pub(super) fn show_area_region(
    ui: &mut egui::Ui,
    state: &AppState,
    xform: MapTransform,
    area: &ResolvedAreaRect,
    name: &str,
    cam_count: usize,
    is_drop_target: bool,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    let screen_rect = xform.rect_to_screen(area.rect);
    let header_h = (MAP_AREA_HEADER_H * xform.scale).clamp(28.0, 44.0);
    let header_rect =
        Rect::from_min_size(screen_rect.min, Vec2::new(screen_rect.width(), header_h));

    let is_renaming = mem.renaming.as_ref().is_some_and(|r| r.area_id == area.id);
    let is_dragging_this = matches!(
        &mem.drag,
        Some(ActiveDrag::MoveArea { id, moved: true, .. })
            | Some(ActiveDrag::ResizeArea { id, moved: true, .. })
            if id == &area.id
    );

    // Reserve top-right corner for the inline Rename icon button when not renaming.
    let rename_btn_side = 24.0;
    let rename_btn_rect = Rect::from_min_size(
        Pos2::new(
            header_rect.right() - space::SM - rename_btn_side,
            header_rect.center().y - rename_btn_side * 0.5,
        ),
        Vec2::splat(rename_btn_side),
    );

    let handle_rect = if is_renaming {
        header_rect
    } else {
        Rect::from_min_max(
            header_rect.min,
            Pos2::new(
                (rename_btn_rect.left() - space::XS).max(header_rect.left() + 24.0),
                header_rect.bottom(),
            ),
        )
    };

    // Area drag/keyboard focus handle on the header bar (when not inline-renaming).
    let area_resp = if !is_renaming {
        let resp = ui.interact(
            handle_rect,
            ui.make_persistent_id(("map2d.area", &area.id)),
            Sense::click_and_drag(),
        );
        let a11y_label = i18n::map_area_a11y(name, cam_count);
        set_a11y(
            ui,
            &resp,
            Role::Button,
            &a11y_label,
            Some(i18n::t(Key::MapAreaDesc)),
        );
        if mem.focus_target.as_ref() == Some(&MapFocus::Area(area.id.clone())) {
            mem.focus_target = None;
            resp.request_focus();
        }
        Some(resp)
    } else {
        None
    };

    let area_focused = area_resp.as_ref().is_some_and(egui::Response::has_focus);
    let area_hovered = area_resp.as_ref().is_some_and(egui::Response::hovered);

    // Paint the rounded area region.
    let fill = if is_drop_target || is_dragging_this || area_focused {
        pal.accent_soft
    } else if area_hovered {
        pal.bg_hover
    } else {
        pal.bg_card
    };
    let stroke = if is_drop_target || is_dragging_this || area_focused {
        Stroke::new(2.0, pal.accent)
    } else if area_hovered {
        Stroke::new(1.5, pal.border_strong)
    } else {
        Stroke::new(1.0, pal.border_strong)
    };
    let cr = CornerRadius::same(radius::MODAL);
    ui.painter()
        .rect(screen_rect, cr, fill, stroke, egui::StrokeKind::Inside);

    // Subtle header separator hairline.
    ui.painter().line_segment(
        [
            Pos2::new(screen_rect.left() + space::MD, header_rect.bottom()),
            Pos2::new(screen_rect.right() - space::MD, header_rect.bottom()),
        ],
        Stroke::new(1.0, pal.border),
    );

    if let Some(resp) = area_resp.as_ref()
        && resp.has_focus()
    {
        theme::paint_focus_ring(ui, resp, radius::MODAL);
    }

    // Inline rename editor OR title + camera count + Rename icon button.
    if is_renaming {
        show_inline_rename(ui, state, header_rect, area, name, mem, msgs);
    } else {
        let title_left = header_rect.left() + space::MD;
        let count_text = i18n::areas_camera_count(cam_count);
        let count_galley =
            ui.painter()
                .layout_no_wrap(count_text, theme::font(text::CAPTION), pal.text_muted);
        let max_title_w =
            (handle_rect.right() - title_left - count_galley.size().x - space::SM).max(32.0);
        let mut title_job = egui::text::LayoutJob::simple_singleline(
            name.to_owned(),
            theme::font_semibold(text::BODY),
            pal.text,
        );
        title_job.wrap.max_width = max_title_w;
        title_job.wrap.max_rows = 1;
        title_job.wrap.break_anywhere = true;
        let title_galley = ui.painter().layout_job(title_job);
        let title_pos = Pos2::new(
            title_left,
            header_rect.center().y - title_galley.size().y * 0.5,
        );
        let title_w = title_galley.size().x;
        ui.painter().galley(title_pos, title_galley, pal.text);
        let count_pos = Pos2::new(
            (title_left + title_w + space::SM).min(handle_rect.right() - count_galley.size().x),
            header_rect.center().y - count_galley.size().y * 0.5,
        );
        if count_pos.x >= title_left + 16.0 {
            ui.painter().galley(count_pos, count_galley, pal.text_muted);
        }

        // Rename icon button in the top-right of the area header.
        let rename_tip = i18n::areas_rename_a11y(name);
        let rename_resp = ui
            .scope_builder(egui::UiBuilder::new().max_rect(rename_btn_rect), |ui| {
                icons::button_sized(ui, Icon::Edit, &rename_tip, true, false, rename_btn_side)
            })
            .inner;
        if rename_resp.clicked() {
            mem.creating_area = None;
            mem.renaming = Some(InlineRename {
                area_id: area.id.clone(),
                draft: name.to_owned(),
                error: None,
                focus_input: true,
            });
        }
    }

    // Handle drag, double-click, AccessKit Click, F2, Enter/Space, and arrow keys on the area
    // handle.
    if let Some(resp) = area_resp {
        let accesskit_clicked =
            ui.input(|i| i.has_accesskit_action_request(resp.id, Action::Click));
        let mut open_rename = resp.double_clicked() || accesskit_clicked;
        if resp.has_focus() {
            lock_arrows(ui, resp.id);
            if consume_key(ui.ctx(), egui::Key::F2)
                || consume_key(ui.ctx(), egui::Key::Enter)
                || consume_key(ui.ctx(), egui::Key::Space)
            {
                open_rename = true;
            } else if let Some((dx, dy, shift, _)) = consume_arrow_delta(ui.ctx()) {
                if shift {
                    let next = area
                        .rect
                        .resize(area.rect.w + dx * KEY_STEP, area.rect.h + dy * KEY_STEP);
                    msgs.push(Msg::ResizeArea {
                        id: area.id.clone(),
                        rect: next,
                    });
                    mem.announce(i18n::map_status_resized_area(name));
                } else {
                    let (next, _, _) = area.rect.translate(dx * KEY_STEP, dy * KEY_STEP);
                    msgs.push(Msg::MoveArea {
                        id: area.id.clone(),
                        rect: next,
                    });
                    mem.announce(i18n::map_status_moved_area(name));
                }
            }
        }
        if open_rename {
            mem.creating_area = None;
            mem.renaming = Some(InlineRename {
                area_id: area.id.clone(),
                draft: name.to_owned(),
                error: None,
                focus_input: true,
            });
        }
        if resp.drag_started()
            && let Some(origin) = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| resp.interact_pointer_pos())
        {
            mem.drag = Some(ActiveDrag::MoveArea {
                id: area.id.clone(),
                start_rect: area.rect,
                current_rect: area.rect,
                origin_screen: origin,
                moved: false,
            });
        }
        if resp.dragged()
            && let Some(ActiveDrag::MoveArea {
                id,
                start_rect,
                current_rect,
                origin_screen,
                moved,
            }) = &mut mem.drag
            && id == &area.id
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let delta = pos - *origin_screen;
            if delta.length() >= DRAG_THRESHOLD_PX {
                *moved = true;
            }
            if *moved {
                let (wx, wy) = xform.delta_to_world(delta);
                let (next, _, _) = start_rect.translate(wx, wy);
                *current_rect = next;
            }
        }
        if resp.drag_stopped()
            && let Some(ActiveDrag::MoveArea {
                id,
                start_rect,
                mut current_rect,
                origin_screen,
                mut moved,
            }) = mem.drag.take()
            && id == area.id
        {
            if let Some(pos) = resp.interact_pointer_pos() {
                let delta = pos - origin_screen;
                if delta.length() >= DRAG_THRESHOLD_PX {
                    moved = true;
                    let (wx, wy) = xform.delta_to_world(delta);
                    let (next, _, _) = start_rect.translate(wx, wy);
                    current_rect = next;
                }
            }
            if moved {
                msgs.push(Msg::MoveArea {
                    id: area.id.clone(),
                    rect: current_rect,
                });
                mem.announce(i18n::map_status_moved_area(name));
            }
        }
    }

    resize::show_resize_handle(ui, xform, screen_rect, area, name, mem, msgs);
}
