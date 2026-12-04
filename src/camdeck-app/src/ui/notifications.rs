//! Owner: V3 UI. Notification centre panel and alarm picture viewer.

use eframe::egui::{self, Align, Align2, Layout, RichText, Sense};

use camdeck_core::caps::EventKind;
use camdeck_core::ids::{AlarmId, DeviceId};
use camdeck_core::traits::Image;

use super::TileSource;
use super::icons::{self, Icon};
use super::modal::{self, ModalSpec, PanelSpec};
use super::theme::{self, DialogAction, radius, space, text};
use crate::i18n::{self, Key};
use crate::picture_cache::{LIST_THUMB_MAX, PictureCache};
use crate::state::{AlarmView, AppState, Msg, ThumbState};

/// Width kept free at the right of an alarm row for its action icon.
const ROW_ACTION_W: f32 = 36.0;

/// The kinds the filter offers: those present in the list, named kinds in
/// their fixed order first, then each unknown vendor code once.
fn filter_kinds(alarms: &[crate::state::AlarmView]) -> Vec<EventKind> {
    let mut out: Vec<EventKind> = EventKind::KNOWN
        .iter()
        .filter(|k| alarms.iter().any(|a| &a.kind == *k))
        .cloned()
        .collect();
    for a in alarms {
        if a.kind.raw().is_some() && !out.contains(&a.kind) {
            out.push(a.kind.clone());
        }
    }
    out
}

/// Two ids name the same physical camera: the same id, or a LAN camera and a cloud device that
/// report matching serials (the "linked" pair of the grid, see `hidden_bridge_cameras`).
fn same_camera(tiles: &dyn TileSource, a: &DeviceId, b: &DeviceId) -> bool {
    if a == b {
        return true;
    }
    match (tiles.serial(a), tiles.serial(b)) {
        (Some(x), Some(y)) => crate::wiring::serials_match(&x, &y),
        _ => false,
    }
}

/// The cameras the filter lists: those of the grid, then the devices that only appear in the
/// alarms (a cloud device without a tile). A cloud device that is linked to a LAN camera is not
/// listed again, the LAN entry stands for both.
fn camera_choices(state: &AppState, tiles: &dyn TileSource) -> Vec<DeviceId> {
    let linked = super::grid::hidden_bridge_cameras(state, tiles);
    let mut out: Vec<DeviceId> = state
        .cameras
        .iter()
        .map(|c| &c.id)
        .filter(|id| !linked.contains(*id))
        .cloned()
        .collect();
    for a in &state.notifications.alarms {
        if !out.iter().any(|id| same_camera(tiles, id, &a.device_id)) {
            out.push(a.device_id.clone());
        }
    }
    out
}

/// The alarms that pass the camera and kind filters; the camera filter covers linked devices.
fn filtered_alarms<'a>(
    state: &'a AppState,
    tiles: &dyn TileSource,
) -> Vec<&'a crate::state::AlarmView> {
    let n = &state.notifications;
    n.alarms
        .iter()
        .filter(|a| {
            n.filter_camera
                .as_ref()
                .is_none_or(|f| same_camera(tiles, &a.device_id, f))
        })
        .filter(|a| n.filter_kind.as_ref().is_none_or(|k| &a.kind == k))
        .collect()
}

/// What a list row's preview box shows.
enum RowThumb {
    Texture(egui::TextureHandle),
    /// Requested or waiting for a free fetch slot.
    Pending,
    /// Encrypted picture and the verification code is missing or wrong.
    Locked,
    /// No preview could be produced.
    Missing,
}

/// Resolves the preview of one alarm row without blocking: a cached texture, pixels that just
/// arrived (uploaded here, then handed back with `AlarmThumbTaken`), or a request for a row that
/// is on screen. Rows scrolled out of view never request anything.
fn row_thumb(
    ctx: &egui::Context,
    state: &AppState,
    cache: &mut PictureCache,
    alarm: &AlarmView,
    visible: bool,
    msgs: &mut Vec<Msg>,
) -> RowThumb {
    if let Some(tex) = cache.get(&alarm.device_id, &alarm.id, ctx) {
        return RowThumb::Texture(tex);
    }
    let key = (alarm.device_id.clone(), alarm.id.clone());
    match state.notifications.thumbs.get(&key) {
        Some(ThumbState::Ready(px)) => {
            let tex = cache.insert_pixels(alarm.device_id.clone(), alarm.id.clone(), px, ctx);
            msgs.push(Msg::AlarmThumbTaken(
                alarm.device_id.clone(),
                alarm.id.clone(),
            ));
            RowThumb::Texture(tex)
        }
        Some(ThumbState::Loading) => RowThumb::Pending,
        Some(ThumbState::Locked) => RowThumb::Locked,
        Some(ThumbState::Failed) => RowThumb::Missing,
        None => {
            if visible {
                msgs.push(Msg::RequestAlarmThumb(
                    alarm.device_id.clone(),
                    alarm.id.clone(),
                ));
            }
            RowThumb::Pending
        }
    }
}

/// Paints a preview into its fixed box: the picture fitted with its aspect ratio kept, a lock
/// for an encrypted picture, or just the empty box while loading or when unavailable.
fn paint_row_thumb(ui: &egui::Ui, rect: egui::Rect, thumb: &RowThumb) {
    let pal = theme::palette();
    ui.painter().rect_filled(rect, radius::SM, pal.bg_input);
    match thumb {
        RowThumb::Texture(tex) => {
            let tex_size = tex.size_vec2();
            if tex_size.x > 0.0 && tex_size.y > 0.0 {
                let scale = (rect.width() / tex_size.x).min(rect.height() / tex_size.y);
                let fitted = egui::Rect::from_center_size(rect.center(), tex_size * scale);
                egui::Image::new(tex)
                    .corner_radius(radius::SM)
                    .paint_at(ui, fitted);
            }
        }
        RowThumb::Locked => {
            let side = 20.0;
            let icon_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(side, side));
            icons::paint(ui.painter(), icon_rect, Icon::Lock, pal.text_faint);
        }
        RowThumb::Missing => {
            let side = 20.0;
            let icon_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(side, side));
            icons::paint(ui.painter(), icon_rect, Icon::Warning, pal.text_faint);
        }
        RowThumb::Pending => {}
    }
}

/// Makes the preview box a keyboard-focusable button that opens the larger picture. Registered
/// after the row-wide click target so it wins where the two overlap.
fn preview_button(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    alarm: &AlarmView,
    thumb: &RowThumb,
) -> egui::Response {
    let resp = ui.interact(
        rect,
        egui::Id::unique(("alarm_thumb", alarm.id.as_str())),
        Sense::click(),
    );
    let label = i18n::t(match thumb {
        RowThumb::Missing => Key::NotificationsPreviewUnavailable,
        _ => Key::NotificationsEnlargePicture,
    });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect,
            radius::SM,
            egui::Stroke::new(2.0, theme::palette().accent),
            egui::StrokeKind::Outside,
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label)
}

#[derive(Default)]
pub struct NotificationsUiState {
    pub picture_texture: Option<(AlarmId, egui::TextureHandle)>,
    // For prev/next in picture viewer
    pub current_view_index: Option<usize>,
    pub current_view_device: Option<DeviceId>,
    // Picture cache for thumbnails (list + toast)
    pub picture_cache: PictureCache,
}

/// Decodes an alarm picture into an `egui::ColorImage` (full size).
pub fn decode_alarm_image(image: &Image) -> Option<egui::ColorImage> {
    let format = match image.mime {
        "image/png" => image::ImageFormat::Png,
        "image/jpeg" => image::ImageFormat::Jpeg,
        _ => return None,
    };
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(&image.bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    reader.limits(limits);
    let rgba = reader.decode().ok()?.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(
        size,
        rgba.as_raw(),
    ))
}

/// What a click on an alarm row does: mark it read, then open its recording at the alarm time
/// (which starts playing on its own), or the picture when the camera has no playback.
fn open_alarm_msgs(
    state: &AppState,
    alarm: &crate::state::AlarmView,
    has_playback: bool,
) -> Vec<Msg> {
    if alarm.detail.is_some() {
        return vec![Msg::MarkAlarmRead(alarm.id.clone())];
    }
    if has_playback {
        let at = alarm
            .at
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        vec![
            Msg::MarkAlarmRead(alarm.id.clone()),
            Msg::OpenPlaybackAt(alarm.device_id.clone(), alarm.id.clone(), at),
        ]
    } else if alarm.has_picture {
        open_picture_msgs(state, alarm)
    } else {
        vec![Msg::MarkAlarmRead(alarm.id.clone())]
    }
}

/// What a click on the preview inside an alarm row does: mark it read and open the larger
/// picture, even when the camera also has playback (a click elsewhere on the row opens that).
fn open_picture_msgs(state: &AppState, alarm: &crate::state::AlarmView) -> Vec<Msg> {
    // Index among this device's picture-bearing alarms, matching the order the composition root
    // uses for prev/next.
    let index = state
        .notifications
        .alarms
        .iter()
        .filter(|a| a.device_id == alarm.device_id && a.has_picture)
        .position(|a| a.id == alarm.id);
    vec![
        Msg::MarkAlarmRead(alarm.id.clone()),
        Msg::FetchAlarmPicture(alarm.device_id.clone(), alarm.id.clone(), index),
    ]
}

/// Renders the notification centre floating panel and alarm picture viewer.
pub fn show_panel(
    ctx: &egui::Context,
    state: &AppState,
    tiles: &dyn TileSource,
    ui_state: &mut NotificationsUiState,
    popups: &mut modal::PopupManager,
) -> Vec<Msg> {
    let mut msgs = Vec::new();

    // 1. Picture viewer window (if active)
    if let Some((dev_id, alarm_id, maybe_img, maybe_idx)) = &state.notifications.viewing_picture {
        // Keep the UI's prev/next bookkeeping in sync with the alarm currently shown.
        if ui_state.current_view_device.as_ref() != Some(dev_id) {
            ui_state.current_view_device = Some(dev_id.clone());
        }
        ui_state.current_view_index = *maybe_idx;
        let pal = theme::palette();
        let outcome = modal::show_window(
            ctx,
            popups,
            ModalSpec::new(
                egui::Id::unique("camdeck.alarm_picture_viewer"),
                "alarm_picture_viewer",
                i18n::t(Key::NotificationsViewPicture),
            )
            .widths(380.0, 680.0)
            .default_size(680.0, 540.0)
            .min_size(380.0, 320.0)
            .resizable(true)
            .dismiss_on_outside_click(true),
            ui_state,
            |ui, ui_state| {
                ui.add_space(space::XS);

                // Toolbar: prev / next / playback-at
                ui.horizontal(|ui| {
                    let has_prev = ui_state.current_view_index.is_some_and(|i| i > 0);
                    let has_next = {
                        if let Some(idx) = ui_state.current_view_index {
                            let filtered: Vec<_> = state
                                .notifications
                                .alarms
                                .iter()
                                .filter(|a| a.device_id == *dev_id && a.has_picture)
                                .collect();
                            idx + 1 < filtered.len()
                        } else {
                            false
                        }
                    };

                    if has_prev {
                        if icons::button(
                            ui,
                            Icon::ChevronLeft,
                            i18n::t(Key::NotificationsPrevPicture),
                            true,
                            false,
                        )
                        .clicked()
                        {
                            msgs.push(Msg::FetchPrevPicture(dev_id.clone(), alarm_id.clone()));
                        }
                    } else {
                        ui.add_space(32.0);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let has_pb = tiles
                            .capabilities(dev_id)
                            .and_then(|c| c.playback)
                            .is_some();
                        if has_pb
                            && icons::button(
                                ui,
                                Icon::Playback,
                                i18n::t(Key::NotificationsPlaybackAt),
                                true,
                                false,
                            )
                            .clicked()
                            && let Some(alarm) = state
                                .notifications
                                .alarms
                                .iter()
                                .find(|a| a.id == *alarm_id)
                        {
                            msgs.push(Msg::OpenPlaybackAt(
                                dev_id.clone(),
                                alarm_id.clone(),
                                alarm
                                    .at
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .unwrap_or_default()
                                    .as_secs() as i64,
                            ));
                        }
                        if has_next
                            && icons::button(
                                ui,
                                Icon::ChevronRight,
                                i18n::t(Key::NotificationsNextPicture),
                                true,
                                false,
                            )
                            .clicked()
                        {
                            msgs.push(Msg::FetchNextPicture(dev_id.clone(), alarm_id.clone()));
                        }
                    });
                });

                ui.add_space(space::XS);

                match maybe_img {
                    Some(img) => {
                        if ui_state.picture_texture.as_ref().map(|(id, _)| id) != Some(alarm_id)
                            && let Some(color_img) = decode_alarm_image(img)
                        {
                            let tex = ui.ctx().load_texture(
                                format!("alarm-pic-{}", alarm_id.as_str()),
                                color_img,
                                egui::TextureOptions::LINEAR,
                            );
                            ui_state.picture_texture = Some((alarm_id.clone(), tex));
                        }
                        if let Some((_, tex)) = &ui_state.picture_texture {
                            let img_max_w = ui.available_width().max(160.0);
                            let img_max_h = (ui.ctx().content_rect().height() - 160.0).max(160.0);
                            let max_size = egui::vec2(img_max_w, img_max_h);
                            ui.add(
                                egui::Image::new(tex)
                                    .max_size(max_size)
                                    .corner_radius(radius::CONTROL),
                            );
                        } else {
                            ui.label(
                                RichText::new(i18n::t(Key::NotificationsPictureError))
                                    .color(pal.text_muted),
                            );
                        }
                    }
                    None => {
                        ui.label(
                            RichText::new(i18n::t(Key::NotificationsPictureLoading))
                                .color(pal.text_muted),
                        );
                    }
                }
            },
            |ui, _ui_state, ()| {
                theme::dialog_actions(ui, &[DialogAction::primary(i18n::t(Key::Close))]) == Some(0)
            },
        );

        if outcome.closed || outcome.value == Some(true) {
            ui_state.picture_texture = None;
            ui_state.current_view_index = None;
            ui_state.current_view_device = None;
            msgs.push(Msg::CloseAlarmPicture);
        }
    }

    // 2. Notification Center Panel
    if !state.notifications.open {
        return msgs;
    }

    let pal = theme::palette();
    let in_native = popups.uses_native_viewport(ctx);
    let panel_closed = modal::show_anchored_panel(
        ctx,
        popups,
        PanelSpec {
            id: egui::Id::unique("camdeck.notifications_panel"),
            kind: "notifications_panel",
            title: i18n::t(Key::NotificationsTitle),
            anchor: Align2::RIGHT_TOP,
            offset: egui::vec2(-space::LG, theme::size::TOOLBAR_H + space::XS),
            preferred_width: 420.0,
            default_height: 560.0,
        },
        &mut msgs,
        |ui, msgs| {
            // In native OS mode the frameless/system header already carries the title and close
            // button; only render the inline header row in embedded fallback mode (plus the
            // "Mark all read" link when unread > 0).
            if !in_native {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(i18n::t(Key::NotificationsTitle))
                            .font(theme::font(text::TITLE))
                            .color(pal.text)
                            .strong(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::close_icon_button(ui, i18n::close_dialog()).clicked() {
                            msgs.push(Msg::CloseNotificationCenter);
                        }
                        if state.notifications.unread > 0 {
                            let mark_all = ui.add(
                                egui::Button::new(
                                    RichText::new(i18n::t(Key::NotificationsMarkAllRead))
                                        .font(theme::font(text::CAPTION))
                                        .color(pal.accent),
                                )
                                .frame(false),
                            );
                            if mark_all.clicked() {
                                msgs.push(Msg::MarkAllAlarmsRead);
                            }
                        }
                    });
                });
                ui.add_space(space::XS);
            } else if state.notifications.unread > 0 {
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mark_all = ui.add(
                            egui::Button::new(
                                RichText::new(i18n::t(Key::NotificationsMarkAllRead))
                                    .font(theme::font(text::CAPTION))
                                    .color(pal.accent),
                            )
                            .frame(false),
                        );
                        if mark_all.clicked() {
                            msgs.push(Msg::MarkAllAlarmsRead);
                        }
                    });
                });
                ui.add_space(space::XS);
            }

            // Filters row: Camera and EventKind
            let combo_w = ((ui.available_width() - space::SM) / 2.0).clamp(110.0, 180.0);
            let popup_h = modal::max_popup_height(ui.ctx().content_rect().height());
            ui.horizontal(|ui| {
                // Camera filter
                let current_cam = state.notifications.filter_camera.as_ref();
                let cam_label = match current_cam {
                    Some(id) => state.display_name(id),
                    None => i18n::t(Key::NotificationsFilterAllCameras).to_owned(),
                };
                // `width` is only a minimum; cap it so a long name truncates instead of
                // widening the panel.
                ui.allocate_ui(egui::vec2(combo_w, ui.spacing().interact_size.y), |ui| {
                    ui.set_max_width(combo_w);
                    egui::ComboBox::from_id_salt("camdeck.notif.filter_camera")
                        .selected_text(cam_label)
                        .width(combo_w)
                        .truncate()
                        .height(popup_h)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(
                                    current_cam.is_none(),
                                    i18n::t(Key::NotificationsFilterAllCameras),
                                )
                                .clicked()
                                && current_cam.is_some()
                            {
                                msgs.push(Msg::FilterAlarmsCamera(None));
                            }
                            for id in camera_choices(state, tiles) {
                                let is_sel = current_cam == Some(&id);
                                let name = state.display_name(&id);
                                if ui.selectable_label(is_sel, name).clicked() && !is_sel {
                                    msgs.push(Msg::FilterAlarmsCamera(Some(id)));
                                }
                            }
                        });
                });

                // Kind filter
                let current_kind = state.notifications.filter_kind.as_ref();
                let kind_label = match current_kind {
                    Some(k) => i18n::event_kind_label(k),
                    None => i18n::t(Key::NotificationsFilterAllKinds),
                };
                // `width` is only a minimum; cap it so a long name truncates instead of
                // widening the panel.
                ui.allocate_ui(egui::vec2(combo_w, ui.spacing().interact_size.y), |ui| {
                    ui.set_max_width(combo_w);
                    egui::ComboBox::from_id_salt("camdeck.notif.filter_kind")
                        .selected_text(kind_label)
                        .width(combo_w)
                        .truncate()
                        .height(popup_h)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(
                                    current_kind.is_none(),
                                    i18n::t(Key::NotificationsFilterAllKinds),
                                )
                                .clicked()
                                && current_kind.is_some()
                            {
                                msgs.push(Msg::FilterAlarmsKind(None));
                            }
                            for k in filter_kinds(&state.notifications.alarms) {
                                let is_sel = current_kind == Some(&k);
                                let lbl = match k.raw() {
                                    Some(code) if code != crate::preset_schedule::EVENT_KIND => {
                                        format!("{} {code}", i18n::event_kind_label(&k))
                                    }
                                    _ => i18n::event_kind_label(&k).to_owned(),
                                };
                                if ui.selectable_label(is_sel, lbl).clicked() && !is_sel {
                                    msgs.push(Msg::FilterAlarmsKind(Some(k)));
                                }
                            }
                        });
                });
            });

            ui.separator();
        },
        |ui, msgs, ()| {
            // Alarms list (inside the shared vertical ScrollArea)
            let filtered = filtered_alarms(state, tiles);

            if filtered.is_empty() {
                ui.add_space(space::MD);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(i18n::t(Key::NotificationsEmpty)).color(pal.text_faint));
                });
                ui.add_space(space::MD);
            } else {
                for alarm in filtered {
                    let is_unread = !alarm.read;
                    let has_pb = tiles
                        .capabilities(&alarm.device_id)
                        .and_then(|c| c.playback)
                        .is_some();

                    let mut preview: Option<(egui::Rect, RowThumb)> = None;
                    let resp = egui::Frame::new()
                        .fill(if is_unread {
                            pal.bg_active
                        } else {
                            pal.transparent
                        })
                        .corner_radius(radius::MD)
                        .inner_margin(egui::Margin::symmetric(space::SM as i8, space::XS as i8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                // Preview, fetched lazily once the row is on screen.
                                if alarm.has_picture {
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::vec2(
                                            LIST_THUMB_MAX as f32,
                                            LIST_THUMB_MAX as f32 * 0.75,
                                        ),
                                        Sense::hover(),
                                    );
                                    let thumb = row_thumb(
                                        ctx,
                                        state,
                                        &mut ui_state.picture_cache,
                                        alarm,
                                        ui.is_rect_visible(rect),
                                        msgs,
                                    );
                                    paint_row_thumb(ui, rect, &thumb);
                                    preview = Some((rect, thumb));
                                }

                                // Camera name, then kind and time. The column keeps room for the
                                // action icon and truncates, so a long name never widens the panel.
                                let text_w = (ui.available_width() - ROW_ACTION_W).max(60.0);
                                ui.vertical(|ui| {
                                    ui.set_max_width(text_w);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(state.display_name(&alarm.device_id))
                                                .color(pal.text)
                                                .strong(),
                                        )
                                        .truncate(),
                                    );
                                    ui.horizontal(|ui| {
                                        icons::event_kind_chip(
                                            ui,
                                            &alarm.kind,
                                            theme::font(text::CAPTION),
                                            pal.text_muted,
                                        );
                                        let rel_time = i18n::format_relative_time(alarm.at);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(rel_time)
                                                    .font(theme::font(text::CAPTION))
                                                    .color(pal.text_faint),
                                            )
                                            .truncate(),
                                        );
                                    });
                                    if let Some(detail) = &alarm.detail {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(detail)
                                                    .font(theme::font(text::CAPTION))
                                                    .color(pal.warning),
                                            )
                                            .wrap(),
                                        );
                                    }
                                });

                                // Right side action indicator / icon
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if alarm.detail.is_none() {
                                        if has_pb {
                                            let tip = i18n::t(Key::NotificationsViewPlayback);
                                            icons::button(ui, Icon::Playback, tip, true, false);
                                        } else if alarm.has_picture {
                                            let tip = i18n::t(Key::NotificationsViewPicture);
                                            icons::button(ui, Icon::Camera, tip, true, false);
                                        }
                                    }
                                });
                            });
                        });

                    // Make row clickable
                    let row_sense = ui.interact(
                        resp.response.rect,
                        egui::Id::unique(("alarm_row", alarm.id.as_str())),
                        Sense::click(),
                    );
                    let mut picture_clicked = false;
                    if let Some((rect, thumb)) = &preview {
                        picture_clicked = preview_button(ui, *rect, alarm, thumb).clicked();
                    }
                    if picture_clicked {
                        msgs.extend(open_picture_msgs(state, alarm));
                    } else if row_sense.clicked() {
                        msgs.extend(open_alarm_msgs(state, alarm, has_pb));
                    }
                }
            }
        },
    );

    if panel_closed {
        msgs.push(Msg::CloseNotificationCenter);
    }

    msgs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_strings_exist() {
        // Just ensure the keys compile
        let _ = Key::NotificationsPrevPicture;
        let _ = Key::NotificationsNextPicture;
        let _ = Key::NotificationsPlaybackAt;
    }

    fn view(kind: EventKind) -> crate::state::AlarmView {
        crate::state::AlarmView {
            id: AlarmId::new("a"),
            device_id: DeviceId::new("ezviz:cam"),
            camera_name: "Gate".into(),
            kind,
            at: std::time::SystemTime::UNIX_EPOCH,
            has_picture: false,
            read: false,
            detail: None,
        }
    }

    struct NoTiles;
    impl TileSource for NoTiles {
        fn view(&self, _id: &DeviceId) -> Option<camdeck_media::path::TileView> {
            None
        }
        fn take_frame(&self, _id: &DeviceId) -> Option<camdeck_core::frame::DecodedFrame> {
            None
        }
        fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
        fn set_target(&self, _id: &DeviceId, _size: camdeck_core::frame::TileSize) {}
        fn capabilities(&self, _id: &DeviceId) -> Option<camdeck_core::caps::Capabilities> {
            None
        }
    }

    #[test]
    fn switching_camera_filter_keeps_panel_geometry() {
        use camdeck_config::model::{Config, Layout as GridLayout};
        use camdeck_config::paths::DataDir;

        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let mut state = AppState::new(&data_dir, &Config::default(), GridLayout::default());
        let long = DeviceId::new("ezviz:long");
        state.cameras.push(crate::state::CameraView {
            id: long.clone(),
            name: "Camera phòng khách tầng hai phía cửa sổ ban công".into(),
            provider: camdeck_core::ids::ProviderId::lan(),
            preset: camdeck_core::ids::PresetKey::from("ezviz-h8c"),
            host: "192.0.2.10".into(),
            rtsp_port: 554,
            onvif_port: 80,
            username: None,
            main_path: None,
            sub_path: None,
            needs_secret: false,
        });
        state.notifications.open = true;
        for (i, dev) in [long.clone(), DeviceId::new("ezviz:cam")]
            .iter()
            .cycle()
            .take(12)
            .enumerate()
        {
            let mut a = view(EventKind::Motion);
            a.id = AlarmId::new(format!("a{i}"));
            a.device_id = dev.clone();
            state.notifications.alarms.push(a);
        }

        let ctx = egui::Context::default();
        theme::install(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
        let mut ui_state = NotificationsUiState::default();
        let mut popups = modal::PopupManager::default();
        let panel_id = egui::Id::unique("camdeck.notifications_panel");
        let mut rect_for = |state: &AppState| {
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    ..egui::RawInput::default()
                };
                theme::run_headless(&ctx, input, |ui| {
                    let _ = show_panel(ui.ctx(), state, &NoTiles, &mut ui_state, &mut popups);
                });
            }
            ctx.memory(|m| m.area_rect(panel_id)).expect("panel shown")
        };

        let all = rect_for(&state);
        state.notifications.filter_camera = Some(long.clone());
        let one = rect_for(&state);
        state.notifications.filter_camera = None;
        let back = rect_for(&state);

        assert!(all.width() > 0.0);
        assert!(
            (one.width() - all.width()).abs() < 0.5 && (one.left() - all.left()).abs() < 0.5,
            "panel must keep its width and position when a camera is picked: {all:?} -> {one:?}"
        );
        assert!(
            (back.width() - all.width()).abs() < 0.5 && (back.top() - all.top()).abs() < 0.5,
            "panel must come back to the same geometry: {all:?} -> {back:?}"
        );
        assert!(
            back.right() <= screen.right(),
            "panel stays on screen: {back:?}"
        );
    }

    /// Tile source that only knows serials.
    struct SerialTiles(Vec<(DeviceId, &'static str)>);
    impl TileSource for SerialTiles {
        fn view(&self, _id: &DeviceId) -> Option<camdeck_media::path::TileView> {
            None
        }
        fn take_frame(&self, _id: &DeviceId) -> Option<camdeck_core::frame::DecodedFrame> {
            None
        }
        fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
        fn set_target(&self, _id: &DeviceId, _size: camdeck_core::frame::TileSize) {}
        fn capabilities(&self, _id: &DeviceId) -> Option<camdeck_core::caps::Capabilities> {
            None
        }
        fn serial(&self, id: &DeviceId) -> Option<String> {
            self.0
                .iter()
                .find(|(d, _)| d == id)
                .map(|(_, s)| (*s).to_owned())
        }
    }

    fn camera(id: &str, name: &str, lan: bool) -> crate::state::CameraView {
        crate::state::CameraView {
            id: DeviceId::new(id),
            name: name.into(),
            provider: if lan {
                camdeck_core::ids::ProviderId::lan()
            } else {
                camdeck_core::ids::ProviderId::bridge("ezviz")
            },
            preset: camdeck_core::ids::PresetKey::from("ezviz-h8c"),
            host: String::new(),
            rtsp_port: 554,
            onvif_port: 80,
            username: None,
            main_path: None,
            sub_path: None,
            needs_secret: false,
        }
    }

    fn linked_state() -> (AppState, SerialTiles, tempfile::TempDir) {
        use camdeck_config::model::{Config, Layout as GridLayout};
        use camdeck_config::paths::DataDir;
        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let mut state = AppState::new(&data_dir, &Config::default(), GridLayout::default());
        state.cameras.push(camera("lan:aaaa", "Gate", true));
        state
            .cameras
            .push(camera("bridge:ezviz:F1234567", "Gate (cloud)", false));
        state
            .cameras
            .push(camera("bridge:ezviz:G7654321", "Garage", false));
        let tiles = SerialTiles(vec![
            (DeviceId::new("lan:aaaa"), "F1234567"),
            (DeviceId::new("bridge:ezviz:F1234567"), "F1234567"),
            (DeviceId::new("bridge:ezviz:G7654321"), "G7654321"),
        ]);
        for (i, dev) in [
            "bridge:ezviz:F1234567",
            "bridge:ezviz:G7654321",
            "bridge:ezviz:F1234567",
        ]
        .iter()
        .enumerate()
        {
            let mut a = view(EventKind::Motion);
            a.id = AlarmId::new(format!("a{i}"));
            a.device_id = DeviceId::new(*dev);
            state.notifications.alarms.push(a);
        }
        (state, tiles, home)
    }

    #[test]
    fn clicking_an_alarm_opens_its_playback_at_the_alarm_time() {
        let (mut state, _tiles, _home) = linked_state();
        let mut a = state.notifications.alarms[0].clone();
        a.at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_001_200);
        a.has_picture = true;
        state.notifications.alarms[0] = a.clone();
        let msgs = open_alarm_msgs(&state, &a, true);
        assert!(matches!(
            msgs.as_slice(),
            [Msg::MarkAlarmRead(_), Msg::OpenPlaybackAt(d, id, 1_700_001_200)]
                if d == &a.device_id && id == &a.id
        ));
        // No playback: falls back to the picture viewer.
        let msgs = open_alarm_msgs(&state, &a, false);
        assert!(matches!(
            msgs.as_slice(),
            [Msg::MarkAlarmRead(_), Msg::FetchAlarmPicture(_, _, Some(0))]
        ));
    }

    fn picture_alarm(id: &str) -> AlarmView {
        let mut a = view(EventKind::Motion);
        a.id = AlarmId::new(id);
        a.has_picture = true;
        a
    }

    fn one_pixel() -> crate::state::ThumbPixels {
        crate::state::ThumbPixels {
            size: [1, 1],
            rgba: std::sync::Arc::from(vec![9u8, 8, 7, 255]),
        }
    }

    fn empty_state() -> (AppState, tempfile::TempDir) {
        use camdeck_config::model::{Config, Layout as GridLayout};
        use camdeck_config::paths::DataDir;
        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        (
            AppState::new(&data_dir, &Config::default(), GridLayout::default()),
            home,
        )
    }

    #[test]
    fn a_visible_row_without_a_preview_requests_it_once_per_frame_and_off_screen_rows_do_not() {
        let (state, _home) = empty_state();
        let ctx = egui::Context::default();
        let mut cache = PictureCache::default();
        let alarm = picture_alarm("p1");
        let mut msgs = Vec::new();
        let t = row_thumb(&ctx, &state, &mut cache, &alarm, false, &mut msgs);
        assert!(matches!(t, RowThumb::Pending));
        assert!(msgs.is_empty());
        row_thumb(&ctx, &state, &mut cache, &alarm, true, &mut msgs);
        assert!(matches!(
            msgs.as_slice(),
            [Msg::RequestAlarmThumb(d, a)] if *d == alarm.device_id && *a == alarm.id
        ));
    }

    #[test]
    fn ready_pixels_become_a_cached_texture_and_are_handed_back() {
        let (mut state, _home) = empty_state();
        let ctx = egui::Context::default();
        let mut cache = PictureCache::default();
        let alarm = picture_alarm("p1");
        state.notifications.thumbs.insert(
            (alarm.device_id.clone(), alarm.id.clone()),
            ThumbState::Ready(one_pixel()),
        );
        let mut msgs = Vec::new();
        let t = row_thumb(&ctx, &state, &mut cache, &alarm, true, &mut msgs);
        assert!(matches!(t, RowThumb::Texture(_)));
        assert!(matches!(msgs.as_slice(), [Msg::AlarmThumbTaken(_, _)]));
        assert_eq!(cache.len(), 1);
        // Once cached, later frames neither upload again nor send anything.
        state.notifications.thumbs.clear();
        let mut later = Vec::new();
        let t = row_thumb(&ctx, &state, &mut cache, &alarm, true, &mut later);
        assert!(matches!(t, RowThumb::Texture(_)));
        assert!(later.is_empty());
    }

    #[test]
    fn locked_and_failed_previews_never_request_again() {
        let (mut state, _home) = empty_state();
        let ctx = egui::Context::default();
        let mut cache = PictureCache::default();
        let alarm = picture_alarm("p1");
        let key = (alarm.device_id.clone(), alarm.id.clone());
        let mut msgs = Vec::new();
        state
            .notifications
            .thumbs
            .insert(key.clone(), ThumbState::Locked);
        assert!(matches!(
            row_thumb(&ctx, &state, &mut cache, &alarm, true, &mut msgs),
            RowThumb::Locked
        ));
        state.notifications.thumbs.insert(key, ThumbState::Failed);
        assert!(matches!(
            row_thumb(&ctx, &state, &mut cache, &alarm, true, &mut msgs),
            RowThumb::Missing
        ));
        assert!(msgs.is_empty());
    }

    #[test]
    fn the_panel_asks_for_previews_of_rows_with_pictures_and_draws_locked_ones() {
        let (mut state, _home) = empty_state();
        state.notifications.open = true;
        for i in 0..3 {
            state
                .notifications
                .alarms
                .push(picture_alarm(&format!("p{i}")));
        }
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
        let mut ui_state = NotificationsUiState::default();
        let mut popups = modal::PopupManager::default();
        let mut frame = |state: &AppState| {
            let mut out = Vec::new();
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    ..egui::RawInput::default()
                };
                theme::run_headless(&ctx, input, |ui| {
                    out = show_panel(ui.ctx(), state, &NoTiles, &mut ui_state, &mut popups);
                });
            }
            out
        };
        let msgs = frame(&state);
        let requested = msgs
            .iter()
            .filter(|m| matches!(m, Msg::RequestAlarmThumb(_, _)))
            .count();
        assert_eq!(
            requested, 3,
            "every visible picture row asks for its preview"
        );

        for a in state.notifications.alarms.clone() {
            state
                .notifications
                .thumbs
                .insert((a.device_id, a.id), ThumbState::Locked);
        }
        let msgs = frame(&state);
        assert!(
            !msgs
                .iter()
                .any(|m| matches!(m, Msg::RequestAlarmThumb(_, _))),
            "locked previews are not requested again: {msgs:?}"
        );
    }

    #[test]
    fn linked_lan_and_cloud_camera_are_one_filter_entry() {
        let (state, tiles, _home) = linked_state();
        let ids: Vec<String> = camera_choices(&state, &tiles)
            .iter()
            .map(|d| d.as_str().to_owned())
            .collect();
        assert_eq!(ids, vec!["lan:aaaa", "bridge:ezviz:G7654321"]);
    }

    #[test]
    fn a_device_that_only_appears_in_alarms_is_a_filter_entry_once() {
        let (mut state, tiles, _home) = linked_state();
        for i in 0..2 {
            let mut a = view(EventKind::Motion);
            a.id = AlarmId::new(format!("z{i}"));
            a.device_id = DeviceId::new("bridge:ezviz:Z0000001");
            state.notifications.alarms.push(a);
        }
        let ids = camera_choices(&state, &tiles);
        assert_eq!(ids.len(), 3);
        assert_eq!(ids[2].as_str(), "bridge:ezviz:Z0000001");
    }

    #[test]
    fn filtering_by_the_lan_camera_lists_the_alarms_of_its_cloud_twin() {
        let (mut state, tiles, _home) = linked_state();
        state.notifications.filter_camera = Some(DeviceId::new("lan:aaaa"));
        let ids: Vec<&str> = filtered_alarms(&state, &tiles)
            .iter()
            .map(|a| a.id.as_str())
            .collect();
        assert_eq!(ids, vec!["a0", "a2"]);
        state.notifications.filter_camera = Some(DeviceId::new("bridge:ezviz:G7654321"));
        assert_eq!(filtered_alarms(&state, &tiles).len(), 1);
        state.notifications.filter_camera = None;
        assert_eq!(filtered_alarms(&state, &tiles).len(), 3);
    }

    #[test]
    fn kind_filter_lists_present_kinds_and_keeps_unknown_codes() {
        let alarms = [
            view(EventKind::from("10099")),
            view(EventKind::Person),
            view(EventKind::Motion),
            view(EventKind::Person),
            view(EventKind::from("10099")),
        ];
        let kinds = filter_kinds(&alarms);
        assert_eq!(
            kinds,
            vec![
                EventKind::Motion,
                EventKind::Person,
                EventKind::from("10099")
            ]
        );
    }

    #[test]
    fn unknown_kind_chip_shows_a_generic_title_and_the_code() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let r = icons::event_kind_chip(
                ui,
                &EventKind::from("10099"),
                theme::font(text::CAPTION),
                theme::palette().text_muted,
            );
            assert!(r.rect.width() > 0.0);
        });
        assert_eq!(
            i18n::event_kind_label(&EventKind::from("10099")),
            i18n::t(Key::EventKindOther)
        );
        assert!(i18n::event_kind_raw_code("10099").contains("10099"));
    }

    #[test]
    fn clicking_the_preview_opens_the_picture_even_when_the_camera_has_playback() {
        let (mut state, _tiles, _home) = linked_state();
        let mut a = state.notifications.alarms[0].clone();
        a.has_picture = true;
        state.notifications.alarms[0] = a.clone();
        let msgs = open_picture_msgs(&state, &a);
        assert!(matches!(
            msgs.as_slice(),
            [Msg::MarkAlarmRead(m), Msg::FetchAlarmPicture(d, p, Some(0))]
                if m == &a.id && d == &a.device_id && p == &a.id
        ));
    }

    /// A tile source whose cameras all have SD playback.
    struct PlaybackTiles;
    impl TileSource for PlaybackTiles {
        fn view(&self, _id: &DeviceId) -> Option<camdeck_media::path::TileView> {
            None
        }
        fn take_frame(&self, _id: &DeviceId) -> Option<camdeck_core::frame::DecodedFrame> {
            None
        }
        fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
        fn set_target(&self, _id: &DeviceId, _size: camdeck_core::frame::TileSize) {}
        fn capabilities(&self, _id: &DeviceId) -> Option<camdeck_core::caps::Capabilities> {
            Some(camdeck_core::caps::Capabilities {
                playback: Some(camdeck_core::caps::PlaybackCaps {
                    sd: true,
                    cloud: false,
                }),
                ..camdeck_core::caps::Capabilities::default()
            })
        }
    }

    /// Drives the panel with one picture alarm on a camera that has playback.
    struct PanelHarness {
        ctx: egui::Context,
        state: AppState,
        ui_state: NotificationsUiState,
        popups: modal::PopupManager,
        _home: tempfile::TempDir,
    }

    impl PanelHarness {
        fn new(thumb: ThumbState) -> Self {
            let (mut state, home) = empty_state();
            state.notifications.open = true;
            let alarm = picture_alarm("p0");
            state
                .notifications
                .thumbs
                .insert((alarm.device_id.clone(), alarm.id.clone()), thumb);
            state.notifications.alarms.push(alarm);
            let ctx = egui::Context::default();
            theme::install(&ctx);
            let mut h = Self {
                ctx,
                state,
                ui_state: NotificationsUiState::default(),
                popups: modal::PopupManager::default(),
                _home: home,
            };
            // Let the panel's sizing pass and its first placement settle.
            for _ in 0..6 {
                h.frame(Vec::new());
            }
            h
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> Vec<Msg> {
            let mut out = Vec::new();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                events,
                ..egui::RawInput::default()
            };
            theme::run_headless(&self.ctx, input, |ui| {
                out = show_panel(
                    ui.ctx(),
                    &self.state,
                    &PlaybackTiles,
                    &mut self.ui_state,
                    &mut self.popups,
                );
            });
            out
        }

        fn rect_of(&self, id: egui::Id) -> egui::Rect {
            self.ctx
                .read_response(id)
                .unwrap_or_else(|| panic!("widget {id:?} was not shown"))
                .rect
        }

        fn thumb_id() -> egui::Id {
            egui::Id::unique(("alarm_thumb", "p0"))
        }

        fn row_id() -> egui::Id {
            egui::Id::unique(("alarm_row", "p0"))
        }

        /// A primary click at `pos`: press in one frame, release in the next.
        fn click(&mut self, pos: egui::Pos2) -> Vec<Msg> {
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let mut msgs = self.frame(vec![egui::Event::PointerMoved(pos)]);
            msgs.extend(self.frame(vec![button(true)]));
            msgs.extend(self.frame(vec![button(false)]));
            msgs.extend(self.frame(Vec::new()));
            msgs
        }
    }

    #[test]
    fn clicking_the_preview_picture_routes_to_the_larger_picture() {
        let mut h = PanelHarness::new(ThumbState::Locked);
        let pos = h.rect_of(PanelHarness::thumb_id()).center();
        let msgs = h.click(pos);
        assert!(
            matches!(
                msgs.as_slice(),
                [Msg::MarkAlarmRead(_), Msg::FetchAlarmPicture(_, _, Some(0))]
            ),
            "{msgs:?}"
        );
    }

    #[test]
    fn clicking_elsewhere_on_the_card_still_opens_playback() {
        let mut h = PanelHarness::new(ThumbState::Locked);
        let row = h.rect_of(PanelHarness::row_id());
        let thumb = h.rect_of(PanelHarness::thumb_id());
        let pos = egui::pos2(thumb.right() + 40.0, row.center().y);
        assert!(row.contains(pos) && !thumb.contains(pos));
        let msgs = h.click(pos);
        assert!(
            matches!(
                msgs.as_slice(),
                [Msg::MarkAlarmRead(_), Msg::OpenPlaybackAt(_, _, _)]
            ),
            "{msgs:?}"
        );
    }

    #[test]
    fn the_preview_is_a_keyboard_button_that_opens_the_picture() {
        let mut h = PanelHarness::new(ThumbState::Locked);
        h.ctx
            .memory_mut(|m| m.request_focus(PanelHarness::thumb_id()));
        h.frame(Vec::new());
        let key = |pressed| egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let mut msgs = h.frame(vec![key(true)]);
        msgs.extend(h.frame(vec![key(false)]));
        assert!(
            matches!(
                msgs.as_slice(),
                [Msg::MarkAlarmRead(_), Msg::FetchAlarmPicture(_, _, Some(0))]
            ),
            "{msgs:?}"
        );
    }

    #[test]
    fn a_failed_preview_shows_a_marker_that_a_pending_one_does_not() {
        // The empty box used to be identical for "still loading" and "failed".
        let shapes = |thumb: RowThumb| {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let rect =
                    egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(120.0, 90.0));
                paint_row_thumb(ui, rect, &thumb);
            });
            out.textures_delta.clear();
            out.shapes.len()
        };
        assert!(shapes(RowThumb::Missing) > shapes(RowThumb::Pending));
    }
}
