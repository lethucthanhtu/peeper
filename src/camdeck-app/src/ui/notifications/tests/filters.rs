//! The category chips, the camera and kind filters.

use super::*;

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
                let _ = show_panel(
                    ui.ctx(),
                    state,
                    &FakeTiles::default(),
                    &mut ui_state,
                    &mut popups,
                );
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
                    &FakeTiles::serials(Vec::new()),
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
                    &FakeTiles::serials(Vec::new()),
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
                &FakeTiles::serials(Vec::new()),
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
                    &FakeTiles::serials(Vec::new()),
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
    let filtered = visible_alarms(
        &state,
        &FakeTiles::serials(Vec::new()),
        NotifCategory::System,
    );
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].kind, EventKind::Doorbell);
}
