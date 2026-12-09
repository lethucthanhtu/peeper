//! Tests for the notification centre.

use super::*;

pub(super) fn view(kind: EventKind) -> AlarmView {
    AlarmView {
        id: AlarmId::new("a"),
        device_id: DeviceId::new("ezviz:cam"),
        camera_name: "Gate".into(),
        kind,
        at: UNIX_EPOCH,
        has_picture: false,
        read: false,
        detail: None,
    }
}

pub(super) struct NoTiles;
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

/// Size of the chip strip drawn into `width` px, with `total` alarms.
fn chips_size(width: f32, total: usize) -> egui::Vec2 {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(width + 40.0, 200.0),
        )),
        ..Default::default()
    };
    let mut size = egui::Vec2::ZERO;
    theme::run_headless(&ctx, input, |ui| {
        let shown = ui.scope(|ui| {
            ui.set_width(width);
            category_chips(ui, Some(NotifCategory::All), total)
        });
        size = shown.response.rect.size();
    });
    size
}

#[test]
fn the_category_chips_fit_one_line_in_the_default_panel() {
    // The panel is 460 wide and its filter strip has 14 px of padding each side.
    let strip_w = 460.0 - 2.0 * 14.0;
    let restore = i18n::current();
    for lang in [i18n::Lang::En, i18n::Lang::Vi] {
        i18n::set_lang(lang);
        for total in [0, 266, 12_345] {
            let size = chips_size(strip_w, total);
            assert!(size.y <= 28.5, "{lang:?} {total}: chips take {} px", size.y);
            assert!(
                size.x <= strip_w + 0.5,
                "{lang:?} {total}: {} px wide",
                size.x
            );
        }
    }
    i18n::set_lang(restore);
}

#[test]
fn two_selectors_share_a_line_without_overflowing() {
    let strip_w = 460.0 - 2.0 * 14.0;
    let w = selector_width(strip_w);
    assert!(2.0 * w + SELECTOR_GAP <= strip_w, "{w} px each");
    assert!(w >= 120.0, "wide enough for a camera name: {w}");
    // Never collapses below a usable width.
    assert_eq!(selector_width(10.0), 80.0);
}

#[test]
fn category_chips_partition_event_kinds() {
    assert!(NotifCategory::People.matches(&EventKind::Person));
    assert!(NotifCategory::People.matches(&EventKind::Face));
    assert!(!NotifCategory::People.matches(&EventKind::Motion));

    assert!(NotifCategory::Motion.matches(&EventKind::Motion));
    assert!(NotifCategory::Motion.matches(&EventKind::Vehicle));
    assert!(!NotifCategory::Motion.matches(&EventKind::LowBattery));

    assert!(NotifCategory::System.matches(&EventKind::LowBattery));
    assert!(NotifCategory::System.matches(&EventKind::Offline));
    assert!(!NotifCategory::System.matches(&EventKind::Person));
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
fn a_toast_click_with_nothing_to_open_still_focuses_the_camera() {
    let (mut state, _tiles, _home) = linked_state();
    let mut a = state.notifications.alarms[0].clone();
    a.has_picture = false;
    a.detail = None;
    state.notifications.alarms[0] = a.clone();
    let msgs = toast_open_msgs(&state, &a, false);
    assert!(matches!(
        msgs.as_slice(),
        [Msg::MarkAlarmRead(_), Msg::ToastActivated(d)] if d == &a.device_id
    ));
    // With playback the event opens and no extra focus is added.
    let msgs = toast_open_msgs(&state, &a, true);
    assert!(matches!(msgs.last(), Some(Msg::OpenPlaybackAt(..))));
}

#[test]
fn clicking_an_alarm_opens_its_playback_at_the_alarm_time() {
    let (mut state, _tiles, _home) = linked_state();
    let mut a = state.notifications.alarms[0].clone();
    a.at = UNIX_EPOCH + std::time::Duration::from_secs(1_700_001_200);
    a.has_picture = true;
    state.notifications.alarms[0] = a.clone();
    let msgs = open_alarm_msgs(&state, &a, true);
    assert!(matches!(
        msgs.as_slice(),
        [Msg::MarkAlarmRead(_), Msg::OpenPlaybackAt(d, id, 1_700_001_200)]
            if d == &a.device_id && id == &a.id
    ));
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

pub(super) fn empty_state() -> (AppState, tempfile::TempDir) {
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
                sd_card: None,
            }),
            ..camdeck_core::caps::Capabilities::default()
        })
    }
}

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
            out = show_panel(ui.ctx(), state, &PlaybackTiles, ui_state, popups);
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
            &SerialTiles(Vec::new()),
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

#[test]
fn per_kind_filter_combo_emits_single_kind_and_filters_list() {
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
    state.notifications.open = true;
    state.notifications.alarms = vec![
        AlarmView {
            id: AlarmId::new("a1"),
            device_id: DeviceId::new("ezviz:cam"),
            camera_name: "Gate".into(),
            kind: EventKind::Doorbell,
            at: UNIX_EPOCH + std::time::Duration::from_secs(600),
            has_picture: false,
            read: false,
            detail: None,
        },
        AlarmView {
            id: AlarmId::new("a2"),
            device_id: DeviceId::new("ezviz:cam"),
            camera_name: "Gate".into(),
            kind: EventKind::Offline,
            at: UNIX_EPOCH + std::time::Duration::from_secs(500),
            has_picture: false,
            read: false,
            detail: None,
        },
    ];

    // Open the kind ComboBox and verify clicking "Doorbell" emits FilterAlarmsKind(Some(Doorbell)).
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut ui_state = NotificationsUiState::default();
    let mut popups = modal::PopupManager::default();
    popups.set_embed_fallback(true);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 760.0));

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Text(t) => {
                out.push((
                    t.galley.text().to_owned(),
                    t.galley.rect.translate(t.pos.to_vec2()),
                ));
            }
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    collect_texts(s, out);
                }
            }
            _ => {}
        }
    }

    // Settle layout over 2 frames, then locate the kind ComboBox button by its label.
    let mut kind_btn_center = None;
    let kind_label = i18n::t(Key::NotificationsFilterKind);
    for _ in 0..2 {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..egui::RawInput::default()
            },
            |ui| {
                let _ = show_panel(
                    ui.ctx(),
                    &state,
                    &SerialTiles(Vec::new()),
                    &mut ui_state,
                    &mut popups,
                );
            },
        );
        out.textures_delta.clear();
        let mut texts = Vec::new();
        for clipped in &out.shapes {
            collect_texts(&clipped.shape, &mut texts);
        }
        for (text, r) in texts {
            if text == kind_label {
                kind_btn_center = Some(r.center());
            }
        }
    }
    let btn_pos = kind_btn_center.expect("per-kind filter ComboBox should render");

    // Click to open the dropdown.
    for pressed in [true, false] {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![
                    egui::Event::PointerMoved(btn_pos),
                    egui::Event::PointerButton {
                        pos: btn_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..egui::RawInput::default()
            },
            |ui| {
                let _ = show_panel(
                    ui.ctx(),
                    &state,
                    &SerialTiles(Vec::new()),
                    &mut ui_state,
                    &mut popups,
                );
            },
        );
        out.textures_delta.clear();
    }

    // Find the Doorbell item inside the open dropdown popup.
    let doorbell_label = i18n::event_kind_label(&EventKind::Doorbell);
    let mut item_pos = None;
    let mut out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(screen),
            ..egui::RawInput::default()
        },
        |ui| {
            let _ = show_panel(
                ui.ctx(),
                &state,
                &SerialTiles(Vec::new()),
                &mut ui_state,
                &mut popups,
            );
        },
    );
    out.textures_delta.clear();
    let mut texts = Vec::new();
    for clipped in &out.shapes {
        collect_texts(&clipped.shape, &mut texts);
    }
    for (text, r) in texts {
        if text == doorbell_label && r.center().y > btn_pos.y {
            item_pos = Some(r.center());
        }
    }
    let item_pos = item_pos.expect("Doorbell option should appear in per-kind dropdown");

    // Click Doorbell option.
    let mut msgs = Vec::new();
    for pressed in [true, false] {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![
                    egui::Event::PointerMoved(item_pos),
                    egui::Event::PointerButton {
                        pos: item_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..egui::RawInput::default()
            },
            |ui| {
                msgs.extend(show_panel(
                    ui.ctx(),
                    &state,
                    &SerialTiles(Vec::new()),
                    &mut ui_state,
                    &mut popups,
                ));
            },
        );
        out.textures_delta.clear();
    }
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Msg::FilterAlarmsKind(Some(EventKind::Doorbell)))),
        "clicking Doorbell in kind combo must emit FilterAlarmsKind(Some(Doorbell)): {msgs:?}"
    );

    // With filter_kind = Some(Doorbell), visible_alarms returns only Doorbell even under System chip.
    state.notifications.filter_kind = Some(EventKind::Doorbell);
    let filtered = visible_alarms(&state, &SerialTiles(Vec::new()), NotifCategory::System);
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].kind, EventKind::Doorbell);
}

#[test]
fn save_alarm_picture_allocates_unique_filenames_without_overwriting() {
    let dir = tempfile::tempdir().expect("tempdir");
    let alarm = AlarmView {
        id: AlarmId::new("a1"),
        device_id: DeviceId::new("ezviz:cam"),
        camera_name: "Gate".into(),
        kind: EventKind::Person,
        at: UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000),
        has_picture: true,
        read: false,
        detail: None,
    };
    let img1 = Image {
        mime: "image/png",
        bytes: b"first-image".to_vec(),
    };
    let img2 = Image {
        mime: "image/png",
        bytes: b"second-image".to_vec(),
    };

    let p1 = save_alarm_picture(dir.path(), Some(&alarm), &img1).expect("first save");
    let p2 = save_alarm_picture(dir.path(), Some(&alarm), &img2).expect("second save");
    assert_ne!(p1, p2);
    assert_eq!(
        p1.file_name().and_then(|n| n.to_str()),
        Some("alarm-1700000000.png")
    );
    assert_eq!(
        p2.file_name().and_then(|n| n.to_str()),
        Some("alarm-1700000000-1.png")
    );
    assert_eq!(std::fs::read(&p1).expect("read p1"), b"first-image");
    assert_eq!(std::fs::read(&p2).expect("read p2"), b"second-image");
}
