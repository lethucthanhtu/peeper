//! One notification card: its picture or icon tile, heading and click targets.

use super::*;

/// Semantic heading colour for an event kind on a notification card (Hearth `.nk`).
pub(super) fn kind_heading_color(kind: &EventKind) -> egui::Color32 {
    let p = theme::palette();
    use EventKind as K;
    match kind {
        K::Person
        | K::Face
        | K::Intrusion
        | K::LineCrossing
        | K::Emergency
        | K::Smoke
        | K::Gas
        | K::Tamper => p.danger,
        K::LowBattery | K::Offline | K::Storage | K::WaterLeak | K::VideoLoss => p.warning,
        _ => p.text,
    }
}

/// What a list card's preview box shows.
pub(super) enum RowThumb {
    Texture(egui::TextureHandle),
    /// Requested or waiting for a free fetch slot.
    Pending,
    /// Encrypted picture and the verification code is missing or wrong.
    Locked,
    /// No preview could be produced.
    Missing,
}

/// Resolves the preview of one alarm card without blocking: a cached texture, pixels that just
/// arrived (uploaded here, then handed back with `AlarmThumbTaken`), or a request for a card that
/// is on screen. Cards scrolled out of view never request anything.
pub(super) fn row_thumb(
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

/// Paints a rounded 16:9 preview with its bottom-right `HH:MM` timestamp badge.
pub(super) fn paint_row_thumb(ui: &egui::Ui, rect: egui::Rect, thumb: &RowThumb) {
    let dark = theme::dark();
    let r = CornerRadius::same(radius::CONTROL);
    ui.painter().rect_filled(rect, r, dark.bg_tile);
    match thumb {
        RowThumb::Texture(tex) => {
            let tex_size = tex.size_vec2();
            if tex_size.x > 0.0 && tex_size.y > 0.0 {
                let scale = (rect.width() / tex_size.x).min(rect.height() / tex_size.y);
                let fitted = egui::Rect::from_center_size(rect.center(), tex_size * scale);
                egui::Image::new(tex).corner_radius(r).paint_at(ui, fitted);
            }
        }
        RowThumb::Locked => {
            let icon_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(20.0, 20.0));
            icons::paint(ui.painter(), icon_rect, Icon::Lock, dark.text_faint);
        }
        RowThumb::Missing => {
            let icon_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(20.0, 20.0));
            icons::paint(ui.painter(), icon_rect, Icon::Warning, dark.text_faint);
        }
        RowThumb::Pending => {}
    }
}

/// Paints the dark monospace `HH:MM` pill in the bottom-right corner of a picture.
pub(super) fn paint_time_badge(painter: &egui::Painter, rect: egui::Rect, clock: &str) {
    let dark = theme::dark();
    let font_id = FontId::new(10.5, FontFamily::Monospace);
    let galley = painter.layout_no_wrap(clock.to_owned(), font_id, dark.white);
    let pad = egui::vec2(6.0, 2.0);
    let badge_size = galley.size() + pad * 2.0;
    let badge_rect = egui::Rect::from_min_size(
        egui::pos2(
            rect.right() - badge_size.x - 6.0,
            rect.bottom() - badge_size.y - 6.0,
        ),
        badge_size,
    );
    painter.rect_filled(badge_rect, CornerRadius::same(radius::MD), dark.scrim);
    painter.galley(badge_rect.min + pad, galley, dark.white);
}

/// Makes the preview box a keyboard-focusable button that opens the lightbox. Registered after
/// the card-wide click target so it wins where the two overlap.
pub(super) fn preview_button(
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
    let pal = theme::palette();
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(radius::CONTROL),
            Stroke::new(2.0, pal.accent),
            egui::StrokeKind::Inside,
        );
        let hint_rect = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 6.0, rect.top() + 6.0),
            egui::vec2(22.0, 22.0),
        );
        let dark = theme::dark();
        ui.painter()
            .rect_filled(hint_rect, CornerRadius::same(radius::MD), dark.scrim);
        icons::paint(
            ui.painter(),
            hint_rect.shrink(4.0),
            Icon::Fullscreen,
            dark.white,
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label)
}

/// Renders one Hearth notification card (either a picture card or a 54 px icon card).
pub(super) fn show_alarm_card(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    state: &AppState,
    tiles: &dyn TileSource,
    alarm: &AlarmView,
    cache: &mut PictureCache,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    let is_unread = !alarm.read;
    let has_pb = tiles
        .capabilities(&alarm.device_id)
        .and_then(|c| c.playback)
        .is_some();

    let (fill, stroke) = if is_unread {
        (pal.bg_panel, Stroke::new(1.0, pal.border_strong))
    } else {
        (pal.bg_rail, Stroke::new(1.0, pal.border))
    };

    let mut preview: Option<(egui::Rect, RowThumb)> = None;
    let mut action_handled = false;

    let frame_resp = egui::Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(radius::MODAL)
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;

                // Left media: 16:9 picture or 54x54 icon box
                if alarm.has_picture {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(CARD_PIC_W, CARD_PIC_H), Sense::hover());
                    let thumb = row_thumb(ctx, state, cache, alarm, ui.is_rect_visible(rect), msgs);
                    paint_row_thumb(ui, rect, &thumb);
                    paint_time_badge(ui.painter(), rect, &i18n::format_clock_hhmm(alarm.at));
                    preview = Some((rect, thumb));
                } else {
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(CARD_ICON_BOX, CARD_ICON_BOX),
                        Sense::hover(),
                    );
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(radius::CONTROL),
                        pal.bg_active,
                    );
                    icons::paint(
                        ui.painter(),
                        rect.shrink(16.0),
                        icons::event_kind_icon(&alarm.kind),
                        pal.text_muted,
                    );
                }

                // Right body: colored event kind + time + unread dot, camera name, action buttons
                let body_w = ui.available_width().max(80.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(
                        body_w,
                        if alarm.has_picture {
                            CARD_PIC_H
                        } else {
                            CARD_ICON_BOX
                        },
                    ),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(body_w);
                        ui.spacing_mut().item_spacing.y = 3.0;

                        // Top header row: kind icon+label left, relative time + unread dot right
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if is_unread {
                                    let (dot_rect, _) = ui
                                        .allocate_exact_size(egui::vec2(8.0, 14.0), Sense::hover());
                                    ui.painter()
                                        .circle_filled(dot_rect.center(), 4.0, pal.accent);
                                }
                                let rel_time = i18n::format_relative_time(alarm.at);
                                ui.label(
                                    RichText::new(rel_time)
                                        .font(theme::font(text::CAPTION))
                                        .color(pal.text_muted),
                                );
                                let kind_w = ui.available_width().max(40.0);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(kind_w, 18.0),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        let kind_fg = kind_heading_color(&alarm.kind);
                                        icons::glyph(
                                            ui,
                                            icons::event_kind_icon(&alarm.kind),
                                            13.0,
                                            kind_fg,
                                        );
                                        let lbl = ui.add(
                                            egui::Label::new(
                                                RichText::new(i18n::event_kind_label(&alarm.kind))
                                                    .font(theme::font(text::BODY_SM))
                                                    .color(kind_fg)
                                                    .strong(),
                                            )
                                            .truncate(),
                                        );
                                        if let Some(code) = alarm.kind.raw()
                                            && code != crate::preset_schedule::EVENT_KIND
                                            && code != crate::area_sync::EVENT_KIND
                                        {
                                            lbl.on_hover_text(i18n::event_kind_raw_code(code));
                                        }
                                    },
                                );
                            });
                        });

                        // Camera name
                        ui.add(
                            egui::Label::new(
                                RichText::new(state.display_name(&alarm.device_id))
                                    .font(theme::font(text::BODY))
                                    .color(pal.text),
                            )
                            .truncate(),
                        );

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
                        if state.notifications.during_scan.contains(&alarm.id) {
                            ui.label(
                                RichText::new(i18n::scan::during_scan())
                                    .font(theme::font(text::CAPTION))
                                    .color(pal.text_muted),
                            );
                        }

                        // Push action buttons toward the bottom on picture cards.
                        let extra = (ui.available_height() - 32.0).max(4.0);
                        ui.add_space(extra);

                        // Explicit action buttons for keyboard & gamepad navigation.
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if alarm.has_picture {
                                if theme::icon_text_button(
                                    ui,
                                    ButtonKind::Secondary,
                                    Some(Icon::Eye),
                                    i18n::t(Key::NotificationsViewPicture),
                                    true,
                                    true,
                                )
                                .clicked()
                                {
                                    msgs.extend(open_picture_msgs(state, alarm));
                                    action_handled = true;
                                }
                                if has_pb
                                    && theme::icon_text_button(
                                        ui,
                                        ButtonKind::Ghost,
                                        Some(Icon::PlayOutline),
                                        i18n::t(Key::NotificationsViewPlayback),
                                        true,
                                        true,
                                    )
                                    .clicked()
                                {
                                    msgs.extend(open_alarm_msgs(state, alarm, true));
                                    action_handled = true;
                                }
                            } else if alarm.kind.raw() == Some(crate::preset_schedule::EVENT_KIND) {
                                if theme::icon_text_button(
                                    ui,
                                    ButtonKind::Ghost,
                                    Some(Icon::Calendar),
                                    i18n::t(Key::NotifOpenSchedule),
                                    true,
                                    true,
                                )
                                .clicked()
                                {
                                    msgs.push(Msg::MarkAlarmRead(alarm.id.clone()));
                                    msgs.push(Msg::OpenPresetSchedule(alarm.device_id.clone()));
                                    action_handled = true;
                                }
                            } else if alarm.kind == EventKind::Offline {
                                if theme::icon_text_button(
                                    ui,
                                    ButtonKind::Ghost,
                                    Some(Icon::Refresh),
                                    i18n::t(Key::NotifReconnect),
                                    true,
                                    true,
                                )
                                .clicked()
                                {
                                    msgs.push(Msg::MarkAlarmRead(alarm.id.clone()));
                                    msgs.push(Msg::Retry(alarm.device_id.clone()));
                                    action_handled = true;
                                }
                            } else if has_pb
                                && theme::icon_text_button(
                                    ui,
                                    ButtonKind::Ghost,
                                    Some(Icon::PlayOutline),
                                    i18n::t(Key::NotificationsViewPlayback),
                                    true,
                                    true,
                                )
                                .clicked()
                            {
                                msgs.extend(open_alarm_msgs(state, alarm, true));
                                action_handled = true;
                            }
                        });
                    },
                );
            });
        });

    // Card-wide click opens playback (registered first, then picture button wins on overlap).
    let row_sense = ui.interact(
        frame_resp.response.rect,
        egui::Id::unique(("alarm_row", alarm.id.as_str())),
        Sense::click(),
    );
    let mut picture_clicked = false;
    if let Some((rect, thumb)) = &preview {
        picture_clicked = preview_button(ui, *rect, alarm, thumb).clicked();
    }
    if action_handled {
        // Already handled by an explicit card button.
    } else if picture_clicked {
        msgs.extend(open_picture_msgs(state, alarm));
    } else if row_sense.clicked() {
        msgs.extend(open_alarm_msgs(state, alarm, has_pb));
    }
}
