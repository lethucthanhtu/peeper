//! Alarm previews: when they are asked for, cached and drawn.

use super::*;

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
                out = show_panel(
                    ui.ctx(),
                    state,
                    &FakeTiles::default(),
                    &mut ui_state,
                    &mut popups,
                );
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
fn a_failed_preview_shows_a_marker_that_a_pending_one_does_not() {
    let shapes = |thumb: RowThumb| {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let rect = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(120.0, 90.0));
            paint_row_thumb(ui, rect, &thumb);
        });
        out.textures_delta.clear();
        out.shapes.len()
    };
    assert!(shapes(RowThumb::Missing) > shapes(RowThumb::Pending));
}
