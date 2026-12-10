//! A camera marker on the canvas: painting, keyboard moves and the pointer drag.

use std::collections::HashMap;

use camdeck_config::areas::{MapPoint, ResolvedAreaRect, area_at_point};
use camdeck_core::ids::DeviceId;
use eframe::egui::{self, CornerRadius, Pos2, Rect, Sense, Stroke, Vec2, accesskit::Role};

use super::drag::{ActiveDrag, DRAG_THRESHOLD_PX};
use super::keys::{
    KEY_STEP, KEY_STEP_COARSE, KEY_STEP_FINE, consume_arrow_delta, consume_key, lock_arrows,
};
use super::transform::MapTransform;
use super::{Map2dState, MapFocus};
use crate::i18n::{self, Key};
use crate::state::Msg;
use crate::ui::icons::{self, Icon};
use crate::ui::map::a11y::set_a11y;
use crate::ui::theme::{self, radius, space, text};
use crate::ui::tile::TileState;

/// Height of a camera marker pill on the 2D sketch map (>= 24 px WCAG 2.5.8).
const MARKER_H: f32 = 34.0;
/// Minimum and maximum width of a camera marker pill.
const MARKER_MIN_W: f32 = 104.0;
const MARKER_MAX_W: f32 = 176.0;

#[allow(clippy::too_many_arguments)]
pub(super) fn show_camera_marker(
    ui: &mut egui::Ui,
    xform: MapTransform,
    live_areas: &[ResolvedAreaRect],
    area_names: &HashMap<&str, &str>,
    cam_id: DeviceId,
    cam_name: &str,
    tile_state: TileState,
    resolved_pos: MapPoint,
    current_area_id: Option<&str>,
    area_name: Option<&str>,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    let is_dragging = matches!(
        &mem.drag,
        Some(ActiveDrag::Camera { id, moved: true, .. }) if id == &cam_id
    );
    let world_pos = match &mem.drag {
        Some(ActiveDrag::Camera {
            id,
            current_world,
            moved: true,
            ..
        }) if id == &cam_id => *current_world,
        _ => resolved_pos,
    };

    let screen_center = xform.world_to_screen(world_pos);
    let galley_probe = ui.painter().layout_no_wrap(
        cam_name.to_owned(),
        theme::font_semibold(text::BODY_SM),
        pal.text,
    );
    // 10 (left pad) + 8 (dot) + 6 + 14 (camera icon) + 6 + text + 12 (right pad).
    let marker_w = (galley_probe.size().x + 56.0).clamp(MARKER_MIN_W, MARKER_MAX_W);
    let rect = Rect::from_center_size(screen_center, Vec2::new(marker_w, MARKER_H));

    let resp = ui.interact(
        rect,
        ui.make_persistent_id(("map2d.camera", cam_id.as_str())),
        Sense::click_and_drag(),
    );
    let state_word = tile_state.label();
    let a11y_label = i18n::map_camera_a11y(cam_name, state_word, area_name);
    set_a11y(
        ui,
        &resp,
        Role::Button,
        &a11y_label,
        Some(i18n::t(Key::MapCameraDesc)),
    );
    if mem.focus_target.as_ref() == Some(&MapFocus::Camera(cam_id.clone())) {
        mem.focus_target = None;
        resp.request_focus();
    }

    let fill = if is_dragging || resp.has_focus() {
        pal.accent_soft
    } else if resp.hovered() {
        pal.bg_hover
    } else {
        pal.bg_raised
    };
    let stroke = if is_dragging || resp.has_focus() {
        Stroke::new(2.0, pal.accent)
    } else {
        Stroke::new(1.0, pal.border_strong)
    };
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(radius::CONTROL),
        fill,
        stroke,
        egui::StrokeKind::Inside,
    );
    if resp.has_focus() {
        theme::paint_focus_ring(ui, &resp, radius::CONTROL);
    }

    // Status shape + colour (UI DNA: never colour alone — shape + accessible state word).
    let dot_center = Pos2::new(rect.left() + space::MD, rect.center().y);
    match tile_state {
        TileState::Live => {
            p.circle_filled(dot_center, 3.8, pal.success);
        }
        TileState::Connecting | TileState::Waking => {
            p.circle_stroke(dot_center, 3.4, Stroke::new(1.5, pal.warning));
        }
        TileState::Failed | TileState::Alarm => {
            p.circle_filled(dot_center, 4.0, pal.danger);
        }
        TileState::Offline | TileState::Paused => {
            p.circle_stroke(dot_center, 3.4, Stroke::new(1.5, pal.offline));
        }
    }

    let icon_rect = Rect::from_center_size(
        Pos2::new(dot_center.x + 14.0, rect.center().y),
        Vec2::splat(14.0),
    );
    icons::paint(
        p,
        icon_rect,
        Icon::Camera,
        if resp.hovered() || resp.has_focus() || is_dragging {
            pal.text
        } else {
            pal.text_muted
        },
    );

    let text_left = icon_rect.right() + space::S6;
    let max_text_w = (rect.right() - space::SM - text_left).max(20.0);
    let mut job = egui::text::LayoutJob::simple_singleline(
        cam_name.to_owned(),
        theme::font_semibold(text::BODY_SM),
        pal.text,
    );
    job.wrap.max_width = max_text_w;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = p.layout_job(job);
    p.galley(
        Pos2::new(text_left, rect.center().y - galley.size().y * 0.5),
        galley,
        pal.text,
    );

    let tip = match area_name {
        Some(a) => format!("{cam_name} · {state_word} · {a}"),
        None => format!("{cam_name} · {state_word}"),
    };
    let resp = resp.on_hover_text(tip);

    // Keyboard path when focused: Arrow keys move, Enter/Space opens camera.
    if resp.has_focus() {
        lock_arrows(ui, resp.id);
        if let Some((dx, dy, shift, ctrl)) = consume_arrow_delta(ui.ctx()) {
            let step = if ctrl {
                KEY_STEP_COARSE
            } else if shift {
                KEY_STEP_FINE
            } else {
                KEY_STEP
            };
            let candidate = world_pos.translated(dx * step, dy * step);
            let hit_area = area_at_point(live_areas, candidate);
            // An arrow move that would leave all areas stops at the current area's edge instead
            // of silently unassigning the camera.
            let target_area = match (current_area_id, hit_area) {
                (_, Some(hit)) => Some(hit.to_owned()),
                (Some(cur), None) => Some(cur.to_owned()),
                (None, None) => None,
            };
            let next_pos = if let Some(ref tid) = target_area {
                live_areas
                    .iter()
                    .find(|a| a.id == *tid)
                    .map(|a| a.rect.clamp_point_inside(candidate))
                    .unwrap_or(candidate)
            } else {
                candidate
            };
            let target_name = target_area
                .as_deref()
                .and_then(|aid| area_names.get(aid).copied());
            mem.announce(i18n::map_status_moved_cam(cam_name, target_name));
            msgs.push(Msg::MoveCameraOnMap {
                camera: cam_id.clone(),
                pos: next_pos,
                area_id: target_area,
            });
        } else if consume_key(ui.ctx(), egui::Key::Enter) || consume_key(ui.ctx(), egui::Key::Space)
        {
            msgs.push(Msg::OpenCameraFromMap(cam_id.clone()));
            return;
        }
    }

    // Pointer drag to move camera to another area or position.
    if resp.drag_started()
        && let Some(origin) = ui
            .input(|i| i.pointer.press_origin())
            .or_else(|| resp.interact_pointer_pos())
    {
        mem.drag = Some(ActiveDrag::Camera {
            id: cam_id.clone(),
            current_world: resolved_pos,
            origin_screen: origin,
            moved: false,
        });
    }
    if resp.dragged()
        && let Some(ActiveDrag::Camera {
            id,
            current_world,
            origin_screen,
            moved,
        }) = &mut mem.drag
        && id == &cam_id
        && let Some(pos) = resp.interact_pointer_pos()
    {
        if (pos - *origin_screen).length() >= DRAG_THRESHOLD_PX {
            *moved = true;
        }
        if *moved {
            let next = xform.screen_to_world(pos);
            if let Some(clean) = next.sanitize() {
                *current_world = clean;
            }
        }
    }
    if resp.drag_stopped()
        && let Some(ActiveDrag::Camera {
            id,
            mut current_world,
            origin_screen,
            mut moved,
        }) = mem.drag.take()
        && id == cam_id
    {
        if let Some(pos) = resp.interact_pointer_pos()
            && (pos - origin_screen).length() >= DRAG_THRESHOLD_PX
        {
            moved = true;
            if let Some(clean) = xform.screen_to_world(pos).sanitize() {
                current_world = clean;
            }
        }
        if moved {
            let target_area = area_at_point(live_areas, current_world).map(ToOwned::to_owned);
            let target_name = target_area
                .as_deref()
                .and_then(|aid| area_names.get(aid).copied());
            mem.announce(i18n::map_status_moved_cam(cam_name, target_name));
            msgs.push(Msg::MoveCameraOnMap {
                camera: cam_id.clone(),
                pos: current_world,
                area_id: target_area,
            });
            return;
        }
    }

    // Plain click (not a drag) opens the camera.
    if resp.clicked() {
        msgs.push(Msg::OpenCameraFromMap(cam_id));
    }
}
