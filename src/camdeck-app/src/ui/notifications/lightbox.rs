//! The full-viewport picture lightbox of the notification centre.

use super::*;

/// Picture-bearing alarms in display order (filtered list first, falling back to all alarms so
/// prev/next always works even if the active filter changed while viewing).
pub(super) fn lightbox_sequence<'a>(
    state: &'a AppState,
    tiles: &dyn TileSource,
    category: NotifCategory,
    current_alarm: &AlarmId,
) -> Vec<&'a AlarmView> {
    let visible: Vec<&AlarmView> = visible_alarms(state, tiles, category)
        .into_iter()
        .filter(|a| a.has_picture)
        .collect();
    if visible.iter().any(|a| &a.id == current_alarm) {
        return visible;
    }
    state
        .notifications
        .alarms
        .iter()
        .filter(|a| a.has_picture)
        .collect()
}

/// Renders a translucent circular icon button inside the dark lightbox.
pub(super) fn lightbox_circle_button(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    id: egui::Id,
    icon: Icon,
    tip: &str,
    enabled: bool,
) -> egui::Response {
    let pal = theme::palette();
    let dark = theme::dark();
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(rect, id, sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tip));
    let bg = if !enabled {
        pal.lightbox_btn_bg.gamma_multiply(0.35)
    } else if resp.hovered() {
        pal.lightbox_btn_hover
    } else {
        pal.lightbox_btn_bg
    };
    let fg = if enabled { dark.white } else { dark.text_faint };
    ui.painter()
        .circle_filled(rect.center(), rect.width() * 0.5, bg);
    icons::paint(ui.painter(), rect.shrink(rect.width() * 0.28), icon, fg);
    theme::paint_focus_ring(ui, &resp, radius::PILL);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(tip)
    } else {
        resp
    }
}

/// Renders a dark-translucent secondary button inside the lightbox caption bar (`Save picture`).
pub(super) fn lightbox_secondary_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    enabled: bool,
) -> egui::Response {
    let pal = theme::palette();
    let dark = theme::dark();
    let fg = if enabled { dark.white } else { dark.text_faint };
    let font_id = theme::font(text::BODY);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font_id, fg);
    let w = (28.0 + 15.0 + 6.0 + galley.size().x).ceil();
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 34.0), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let bg = if enabled && resp.hovered() {
        pal.lightbox_btn_hover
    } else {
        pal.lightbox_btn_bg
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(radius::CONTROL), bg);
    let ic_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 14.0 + 7.5, rect.center().y),
        egui::vec2(15.0, 15.0),
    );
    icons::paint(ui.painter(), ic_rect, icon, fg);
    let text_pos = egui::pos2(rect.left() + 35.0, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(text_pos, galley, fg);
    theme::paint_focus_ring(ui, &resp, radius::CONTROL);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Renders the Hearth full-viewport dark picture lightbox (`#screen=lightbox`).
///
/// Uses [`modal::show_lightbox_viewport`] so in production (native OS viewports) the lightbox
/// opens in its own frameless, raised, focused viewport above the Notification Center window,
/// while headless/embedded mode draws a full-viewport `Order::Foreground` overlay.
#[allow(clippy::too_many_arguments)]
pub(super) fn show_lightbox(
    ctx: &egui::Context,
    popups: &mut modal::PopupManager,
    state: &AppState,
    tiles: &dyn TileSource,
    ui_state: &mut NotificationsUiState,
    dev_id: &DeviceId,
    alarm_id: &AlarmId,
    maybe_img: Option<&Image>,
    maybe_idx: Option<usize>,
    msgs: &mut Vec<Msg>,
) {
    if ui_state.current_view_device.as_ref() != Some(dev_id) {
        ui_state.current_view_device = Some(dev_id.clone());
    }
    ui_state.current_view_index = maybe_idx;

    let seq = lightbox_sequence(state, tiles, ui_state.category, alarm_id);
    let cur_pos = seq.iter().position(|a| &a.id == alarm_id);
    let prev_alarm = cur_pos.and_then(|i| (i > 0).then(|| seq[i - 1]));
    let next_alarm = cur_pos.and_then(|i| (i + 1 < seq.len()).then(|| seq[i + 1]));
    let alarm_meta = state
        .notifications
        .alarms
        .iter()
        .find(|a| &a.id == alarm_id);

    let spec = modal::ModalSpec::new(
        egui::Id::unique("camdeck.alarm_picture_viewer"),
        "alarm_picture_viewer",
        i18n::t(Key::NotificationsViewPicture),
    )
    .default_size(1040.0, 680.0)
    .min_size(520.0, 360.0)
    .resizable(true)
    .modal(true)
    .dismiss_on_outside_click(true);

    let mut go_prev = false;
    let mut go_next = false;
    let mut state_bundle = (&mut *msgs, &mut *ui_state);

    let close = modal::show_lightbox_viewport(
        ctx,
        popups,
        spec,
        &mut state_bundle,
        |ui, (msgs, ui_state), is_native| {
            let vp_ctx = ui.ctx().clone();
            let mut close =
                vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            if prev_alarm.is_some()
                && vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft))
            {
                go_prev = true;
            }
            if next_alarm.is_some()
                && vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight))
            {
                go_next = true;
            }

            let viewport = ui.max_rect();
            if !viewport.is_positive() {
                return close;
            }
            let pal = theme::palette();
            let dark = theme::dark();

            let (bg_rect, bg_resp) =
                ui.allocate_exact_size(viewport.size(), Sense::click_and_drag());
            ui.painter().rect_filled(bg_rect, 0.0, pal.scrim_lightbox);

            // Compute centred 16:9 image stage + caption footer inside the dark scrim.
            let max_stage_w = (viewport.width() * 0.78).clamp(260.0, 980.0);
            let caption_h = 52.0;
            let max_stage_h = (viewport.height() - 96.0 - caption_h).max(160.0);
            let pic_w = max_stage_w.min(max_stage_h * (16.0 / 9.0));
            let pic_h = (pic_w * (9.0 / 16.0)).min(max_stage_h);
            let total_h = pic_h + 12.0 + caption_h;
            let top_y = (viewport.center().y - total_h * 0.5).max(viewport.top() + 24.0);
            let left_x = viewport.center().x - pic_w * 0.5;
            let pic_rect =
                egui::Rect::from_min_size(egui::pos2(left_x, top_y), egui::vec2(pic_w, pic_h));
            let caption_rect = egui::Rect::from_min_size(
                egui::pos2(left_x, pic_rect.bottom() + 12.0),
                egui::vec2(pic_w, caption_h),
            );

            // Picture surface (16 px radius)
            let pic_r = CornerRadius::same(radius::POPUP);
            ui.painter().rect_filled(pic_rect, pic_r, dark.bg_tile);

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
                        let tex_size = tex.size_vec2();
                        if tex_size.x > 0.0 && tex_size.y > 0.0 {
                            let scale =
                                (pic_rect.width() / tex_size.x).min(pic_rect.height() / tex_size.y);
                            let fitted =
                                egui::Rect::from_center_size(pic_rect.center(), tex_size * scale);
                            egui::Image::new(tex)
                                .corner_radius(pic_r)
                                .paint_at(ui, fitted);
                        }
                    } else {
                        ui.painter().text(
                            pic_rect.center(),
                            Align2::CENTER_CENTER,
                            i18n::t(Key::NotificationsPictureError),
                            theme::font(text::BODY),
                            dark.text_muted,
                        );
                    }
                }
                None => {
                    ui.painter().text(
                        pic_rect.center(),
                        Align2::CENTER_CENTER,
                        i18n::t(Key::NotificationsPictureLoading),
                        theme::font(text::BODY),
                        dark.text_muted,
                    );
                }
            }

            if let Some(alarm) = alarm_meta {
                let clock = i18n::format_clock_hhmm(alarm.at);
                paint_time_badge(ui.painter(), pic_rect, &clock);
            }

            // Caption + Save picture / Play back bar
            ui.scope_builder(egui::UiBuilder::new().max_rect(caption_rect), |ui| {
                ui.horizontal_centered(|ui| {
                    let cam_name = state.display_name(dev_id);
                    let title = match alarm_meta {
                        Some(a) => format!("{cam_name} · {}", i18n::format_clock_hhmm(a.at)),
                        None => cam_name,
                    };
                    let subtitle = alarm_meta
                        .map(|a| i18n::event_kind_label(&a.kind))
                        .unwrap_or("");
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(
                            RichText::new(title)
                                .font(theme::font(text::TITLE))
                                .color(dark.white)
                                .strong(),
                        );
                        if !subtitle.is_empty() {
                            ui.label(
                                RichText::new(subtitle)
                                    .font(theme::font(text::BODY_SM))
                                    .color(pal.lightbox_sub),
                            );
                        }
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = space::SM;
                        let has_pb = tiles
                            .capabilities(dev_id)
                            .and_then(|c| c.playback)
                            .is_some();
                        if has_pb
                            && let Some(alarm) = alarm_meta
                            && theme::icon_text_button(
                                ui,
                                ButtonKind::Primary,
                                Some(Icon::PlayOutline),
                                i18n::t(Key::NotificationsViewPlayback),
                                false,
                                true,
                            )
                            .clicked()
                        {
                            let at = alarm
                                .at
                                .duration_since(UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_secs() as i64;
                            msgs.push(Msg::OpenPlaybackAt(dev_id.clone(), alarm_id.clone(), at));
                            close = true;
                        }
                        if lightbox_secondary_button(
                            ui,
                            Icon::Import,
                            i18n::t(Key::NotifSavePicture),
                            maybe_img.is_some(),
                        )
                        .clicked()
                            && let Some(img) = maybe_img
                        {
                            match save_alarm_picture(&state.snapshot_dir(), alarm_meta, img) {
                                Ok(path) => msgs.push(Msg::Banner(Banner {
                                    kind: BannerKind::Info,
                                    text: i18n::snapshot_saved(&path),
                                })),
                                Err(err) => msgs.push(Msg::Banner(Banner {
                                    kind: BannerKind::Error,
                                    text: i18n::snapshot_failed(&err),
                                })),
                            }
                        }
                    });
                });
            });

            // Floating circular Close (top-right) and Prev / Next (left/right edges)
            let close_rect = egui::Rect::from_min_size(
                egui::pos2(viewport.right() - 16.0 - 40.0, viewport.top() + 16.0),
                egui::vec2(40.0, 40.0),
            );
            if lightbox_circle_button(
                ui,
                close_rect,
                egui::Id::unique("camdeck.lightbox.close"),
                Icon::Close,
                i18n::t(Key::NotifCloseLightbox),
                true,
            )
            .clicked()
            {
                close = true;
            }

            let prev_rect = egui::Rect::from_min_size(
                egui::pos2(viewport.left() + 20.0, viewport.center().y - 22.0),
                egui::vec2(44.0, 44.0),
            );
            if lightbox_circle_button(
                ui,
                prev_rect,
                egui::Id::unique("camdeck.lightbox.prev"),
                Icon::ChevronLeft,
                i18n::t(Key::NotificationsPrevPicture),
                prev_alarm.is_some(),
            )
            .clicked()
            {
                go_prev = true;
            }

            let next_rect = egui::Rect::from_min_size(
                egui::pos2(viewport.right() - 20.0 - 44.0, viewport.center().y - 22.0),
                egui::vec2(44.0, 44.0),
            );
            if lightbox_circle_button(
                ui,
                next_rect,
                egui::Id::unique("camdeck.lightbox.next"),
                Icon::ChevronRight,
                i18n::t(Key::NotificationsNextPicture),
                next_alarm.is_some(),
            )
            .clicked()
            {
                go_next = true;
            }

            let on_stage = |pos: egui::Pos2| {
                pic_rect.contains(pos)
                    || caption_rect.contains(pos)
                    || close_rect.contains(pos)
                    || prev_rect.contains(pos)
                    || next_rect.contains(pos)
            };
            // Clicking the dark backdrop outside the stage closes the lightbox; in native mode,
            // dragging the backdrop moves the frameless viewport.
            if is_native
                && bg_resp.drag_started_by(egui::PointerButton::Primary)
                && vp_ctx
                    .input(|i| i.pointer.press_origin())
                    .is_some_and(|pos| !on_stage(pos))
            {
                vp_ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            } else if bg_resp.clicked()
                && vp_ctx
                    .input(|i| i.pointer.interact_pos())
                    .is_some_and(|pos| !on_stage(pos))
            {
                close = true;
            }
            close
        },
    );

    if go_prev && let Some(target) = prev_alarm {
        let target_idx = cur_pos.map(|i| i.saturating_sub(1));
        msgs.push(Msg::FetchAlarmPicture(
            target.device_id.clone(),
            target.id.clone(),
            target_idx,
        ));
    } else if go_next && let Some(target) = next_alarm {
        let target_idx = cur_pos.map(|i| i + 1);
        msgs.push(Msg::FetchAlarmPicture(
            target.device_id.clone(),
            target.id.clone(),
            target_idx,
        ));
    }

    if close {
        ui_state.picture_texture = None;
        ui_state.current_view_index = None;
        ui_state.current_view_device = None;
        msgs.push(Msg::CloseAlarmPicture);
    }
}
