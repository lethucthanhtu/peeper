//! The larger picture: opening it from a preview and its keys.

use super::*;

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
                &FakeTiles::playback(),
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
    let pos = egui::pos2(thumb.right() + 40.0, row.top() + 18.0);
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
fn lightbox_handles_escape_and_left_right_arrow_keys() {
    let (mut state, _home) = empty_state();
    let a0 = picture_alarm("p0");
    let a1 = picture_alarm("p1");
    let a2 = picture_alarm("p2");
    state.notifications.alarms = vec![a0.clone(), a1.clone(), a2.clone()];
    state.notifications.viewing_picture =
        Some((a1.device_id.clone(), a1.id.clone(), None, Some(1)));

    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut ui_state = NotificationsUiState::default();
    let mut popups = modal::PopupManager::default();
    let key_evt = |key| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let run = |ctx: &egui::Context,
               state: &AppState,
               ui_state: &mut NotificationsUiState,
               popups: &mut modal::PopupManager,
               events: Vec<egui::Event>| {
        let mut out = Vec::new();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            events,
            ..egui::RawInput::default()
        };
        theme::run_headless(ctx, input, |ui| {
            out = show_panel(ui.ctx(), state, &FakeTiles::playback(), ui_state, popups);
        });
        out
    };

    let left = run(
        &ctx,
        &state,
        &mut ui_state,
        &mut popups,
        vec![key_evt(egui::Key::ArrowLeft)],
    );
    assert!(
        matches!(left.as_slice(), [Msg::FetchAlarmPicture(_, id, Some(0))] if id == &a0.id),
        "ArrowLeft should step to previous picture: {left:?}"
    );
    let right = run(
        &ctx,
        &state,
        &mut ui_state,
        &mut popups,
        vec![key_evt(egui::Key::ArrowRight)],
    );
    assert!(
        matches!(right.as_slice(), [Msg::FetchAlarmPicture(_, id, Some(2))] if id == &a2.id),
        "ArrowRight should step to next picture: {right:?}"
    );
    let esc = run(
        &ctx,
        &state,
        &mut ui_state,
        &mut popups,
        vec![key_evt(egui::Key::Escape)],
    );
    assert!(
        matches!(esc.as_slice(), [Msg::CloseAlarmPicture]),
        "Escape should close the lightbox: {esc:?}"
    );
}

#[test]
fn escape_closes_only_the_lightbox_when_notification_center_is_also_open() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data = camdeck_config::paths::DataDir::resolve(
        Some(dir.path().as_os_str().to_owned()),
        dir.path(),
    );
    let mut state = AppState::new(
        &data,
        &camdeck_config::model::Config::default(),
        camdeck_config::model::Layout::default(),
    );
    let a = AlarmView {
        id: AlarmId::new("a1"),
        device_id: DeviceId::new("ezviz:cam"),
        camera_name: "Gate".into(),
        kind: EventKind::Person,
        at: UNIX_EPOCH + std::time::Duration::from_secs(600),
        has_picture: true,
        read: false,
        detail: None,
    };
    state.notifications.open = true;
    state.notifications.alarms = vec![a.clone()];
    state.notifications.viewing_picture = Some((a.device_id.clone(), a.id.clone(), None, Some(0)));

    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut ui_state = NotificationsUiState::default();
    let mut popups = modal::PopupManager::default();
    popups.set_embed_fallback(true);

    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280.0, 760.0),
        )),
        events: vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..egui::RawInput::default()
    };
    let mut msgs = Vec::new();
    theme::run_headless(&ctx, input, |ui| {
        msgs = show_panel(
            ui.ctx(),
            &state,
            &FakeTiles::serials(Vec::new()),
            &mut ui_state,
            &mut popups,
        );
    });
    assert!(
        msgs.iter().any(|m| matches!(m, Msg::CloseAlarmPicture)),
        "Escape should close the lightbox: {msgs:?}"
    );
    assert!(
        !msgs
            .iter()
            .any(|m| matches!(m, Msg::CloseNotificationCenter)),
        "Escape while lightbox is open must not close Notification Center: {msgs:?}"
    );
}
