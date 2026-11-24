//! Owner: V3 UI. Notification centre panel and alarm picture viewer.

use eframe::egui::{self, Align, Align2, Layout, RichText, Sense, Stroke};

use camdeck_core::caps::EventKind;
use camdeck_core::ids::AlarmId;
use camdeck_core::traits::Image;

use super::TileSource;
use super::icons::{self, Icon};
use super::theme::{self, radius, space, text};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};

#[derive(Default)]
pub struct NotificationsUiState {
    pub picture_texture: Option<(AlarmId, egui::TextureHandle)>,
}

/// Decodes an alarm picture into an `egui::ColorImage`.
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

/// Renders the notification centre dropdown panel anchored under the toolbar bell.
pub fn show_panel(
    ctx: &egui::Context,
    state: &AppState,
    tiles: &dyn TileSource,
    ui_state: &mut NotificationsUiState,
) -> Vec<Msg> {
    let mut msgs = Vec::new();

    // 1. Picture viewer window (if active)
    if let Some((_dev_id, alarm_id, maybe_img)) = &state.notifications.viewing_picture {
        let pal = theme::palette();
        let mut open = true;
        egui::Window::new(i18n::t(Key::NotificationsViewPicture))
            .id(egui::Id::unique("camdeck.alarm_picture_viewer"))
            .title_bar(false)
            .collapsible(false)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .frame(
                egui::Frame::window(&ctx.global_style())
                    .fill(pal.bg_raised)
                    .inner_margin(egui::Margin::same(space::LG as i8)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(i18n::t(Key::NotificationsViewPicture))
                            .font(theme::font(text::TITLE))
                            .color(pal.text)
                            .strong(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icons::button(ui, Icon::Close, i18n::close_dialog(), true, false)
                            .clicked()
                        {
                            open = false;
                        }
                    });
                });
                ui.separator();
                ui.add_space(space::SM);

                match maybe_img {
                    Some(img) => {
                        if ui_state.picture_texture.as_ref().map(|(id, _)| id) != Some(alarm_id)
                            && let Some(color_img) = decode_alarm_image(img)
                        {
                            let tex = ctx.load_texture(
                                format!("alarm-pic-{}", alarm_id.as_str()),
                                color_img,
                                egui::TextureOptions::LINEAR,
                            );
                            ui_state.picture_texture = Some((alarm_id.clone(), tex));
                        }
                        if let Some((_, tex)) = &ui_state.picture_texture {
                            let max_size = egui::vec2(640.0, 480.0);
                            ui.add(egui::Image::new(tex).max_size(max_size));
                        } else {
                            ui.label(
                                RichText::new("Could not decode picture format.")
                                    .color(pal.text_muted),
                            );
                        }
                    }
                    None => {
                        ui.label(
                            RichText::new("Loading picture or unavailable...")
                                .color(pal.text_muted),
                        );
                    }
                }
            });

        if !open || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            ui_state.picture_texture = None;
            msgs.push(Msg::CloseAlarmPicture);
        }
    }

    // 2. Notification Center Panel
    if !state.notifications.open {
        return msgs;
    }

    let pal = theme::palette();
    egui::Area::new(egui::Id::unique("camdeck.notifications_panel"))
        .anchor(Align2::RIGHT_TOP, egui::vec2(-space::LG, 42.0))
        .order(egui::Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::window(&ctx.global_style())
                .fill(pal.bg_raised)
                .stroke(Stroke::new(1.0, pal.border))
                .corner_radius(radius::LG)
                .inner_margin(egui::Margin::same(space::MD as i8))
                .show(ui, |ui| {
                    ui.set_width(380.0);

                    // Header row: Title, Mark all read, Close button
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(i18n::t(Key::NotificationsTitle))
                                .font(theme::font(text::TITLE))
                                .color(pal.text)
                                .strong(),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icons::button(ui, Icon::Close, i18n::close_dialog(), true, false)
                                .clicked()
                            {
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

                    // Filters row: Camera and EventKind
                    ui.horizontal(|ui| {
                        // Camera filter
                        let current_cam = state.notifications.filter_camera.as_ref();
                        let cam_label = match current_cam {
                            Some(id) => state
                                .camera(id)
                                .map(|c| c.name.as_str())
                                .unwrap_or("Camera"),
                            None => i18n::t(Key::NotificationsFilterAllCameras),
                        };
                        egui::ComboBox::from_id_salt("camdeck.notif.filter_camera")
                            .selected_text(cam_label)
                            .width(160.0)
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
                                for cam in &state.cameras {
                                    let is_sel = current_cam == Some(&cam.id);
                                    if ui.selectable_label(is_sel, &cam.name).clicked() && !is_sel {
                                        msgs.push(Msg::FilterAlarmsCamera(Some(cam.id.clone())));
                                    }
                                }
                            });

                        // Kind filter
                        let current_kind = state.notifications.filter_kind.as_ref();
                        let kind_label = match current_kind {
                            Some(k) => i18n::event_kind_label(k),
                            None => i18n::t(Key::NotificationsFilterAllKinds),
                        };
                        egui::ComboBox::from_id_salt("camdeck.notif.filter_kind")
                            .selected_text(kind_label)
                            .width(160.0)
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
                                let kinds = [
                                    EventKind::Motion,
                                    EventKind::Person,
                                    EventKind::Vehicle,
                                    EventKind::Sound,
                                    EventKind::Doorbell,
                                ];
                                for k in kinds {
                                    let is_sel = current_kind == Some(&k);
                                    let lbl = i18n::event_kind_label(&k);
                                    if ui.selectable_label(is_sel, lbl).clicked() && !is_sel {
                                        msgs.push(Msg::FilterAlarmsKind(Some(k)));
                                    }
                                }
                            });
                    });

                    ui.separator();

                    // Alarms list
                    let filtered: Vec<_> = state
                        .notifications
                        .alarms
                        .iter()
                        .filter(|a| {
                            if let Some(filter_dev) = &state.notifications.filter_camera
                                && &a.device_id != filter_dev
                            {
                                return false;
                            }
                            if let Some(filter_kind) = &state.notifications.filter_kind
                                && &a.kind != filter_kind
                            {
                                return false;
                            }
                            true
                        })
                        .collect();

                    if filtered.is_empty() {
                        ui.add_space(space::MD);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new(i18n::t(Key::NotificationsEmpty))
                                    .color(pal.text_faint),
                            );
                        });
                        ui.add_space(space::MD);
                    } else {
                        egui::ScrollArea::vertical()
                            .max_height(380.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                for alarm in filtered {
                                    let is_unread = !alarm.read;
                                    let has_pb = tiles
                                        .capabilities(&alarm.device_id)
                                        .and_then(|c| c.playback)
                                        .is_some();

                                    let resp = egui::Frame::new()
                                        .fill(if is_unread {
                                            pal.bg_active
                                        } else {
                                            pal.transparent
                                        })
                                        .corner_radius(radius::MD)
                                        .inner_margin(egui::Margin::symmetric(
                                            space::SM as i8,
                                            space::XS as i8,
                                        ))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                // Unread indicator dot
                                                let (dot_rect, _) = ui.allocate_exact_size(
                                                    egui::vec2(6.0, 16.0),
                                                    Sense::hover(),
                                                );
                                                if is_unread {
                                                    ui.painter().circle_filled(
                                                        dot_rect.center(),
                                                        3.0,
                                                        pal.accent,
                                                    );
                                                }

                                                // Camera name and Kind
                                                ui.vertical(|ui| {
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            RichText::new(&alarm.camera_name)
                                                                .color(pal.text)
                                                                .strong(),
                                                        );
                                                        ui.label(
                                                            RichText::new(i18n::event_kind_label(
                                                                &alarm.kind,
                                                            ))
                                                            .font(theme::font(text::CAPTION))
                                                            .color(pal.text_muted),
                                                        );
                                                    });
                                                    let rel_time =
                                                        i18n::format_relative_time(alarm.at);
                                                    ui.label(
                                                        RichText::new(rel_time)
                                                            .font(theme::font(text::CAPTION))
                                                            .color(pal.text_faint),
                                                    );
                                                });

                                                // Right side action indicator / icon
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        if has_pb {
                                                            let tip = i18n::t(
                                                                Key::NotificationsViewPlayback,
                                                            );
                                                            icons::button(
                                                                ui,
                                                                Icon::Playback,
                                                                tip,
                                                                true,
                                                                false,
                                                            );
                                                        } else if alarm.has_picture {
                                                            let tip = i18n::t(
                                                                Key::NotificationsViewPicture,
                                                            );
                                                            icons::button(
                                                                ui,
                                                                Icon::Camera,
                                                                tip,
                                                                true,
                                                                false,
                                                            );
                                                        }
                                                    },
                                                );
                                            });
                                        });

                                    // Make row clickable
                                    let row_sense = ui.interact(
                                        resp.response.rect,
                                        egui::Id::unique(("alarm_row", alarm.id.as_str())),
                                        Sense::click(),
                                    );
                                    if row_sense.clicked() {
                                        msgs.push(Msg::MarkAlarmRead(alarm.id.clone()));
                                        if has_pb {
                                            let (day, day_start_unix) =
                                                super::playback::day_of_time(alarm.at);
                                            msgs.push(Msg::CloseNotificationCenter);
                                            msgs.push(Msg::OpenPlayback {
                                                device: alarm.device_id.clone(),
                                                day,
                                                day_start_unix,
                                            });
                                        } else if alarm.has_picture {
                                            msgs.push(Msg::FetchAlarmPicture(
                                                alarm.device_id.clone(),
                                                alarm.id.clone(),
                                            ));
                                        }
                                    }
                                }
                            });
                    }
                });
        });

    msgs
}
