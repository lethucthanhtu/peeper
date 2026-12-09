//! AccessKit-level tests of the notification centre, driven by `egui_kittest`.

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::tests::{FakeTiles, empty_state, view};
use super::*;

/// What a notification panel frame works on.
struct Hs {
    state: AppState,
    ui_state: NotificationsUiState,
    popups: modal::PopupManager,
    /// Every message the panel returned, in order.
    msgs: Vec<Msg>,
    _home: tempfile::TempDir,
}

/// An open English notification panel holding `alarms` (device id, alarm id).
fn open(alarms: &[(&str, &str)]) -> Harness<'static, Hs> {
    i18n::set_lang(i18n::Lang::En);
    let (mut state, home) = empty_state();
    state.notifications.open = true;
    for (device, id) in alarms {
        let mut a = view(EventKind::Motion);
        a.device_id = DeviceId::new(*device);
        a.id = AlarmId::new(*id);
        state.notifications.alarms.push(a);
    }
    let hs = Hs {
        state,
        ui_state: NotificationsUiState::default(),
        popups: modal::PopupManager::default(),
        msgs: Vec::new(),
        _home: home,
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .allow_missing_glyphs()
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui_state(
            |ui, hs: &mut Hs| {
                let msgs = show_panel(
                    ui.ctx(),
                    &hs.state,
                    &FakeTiles::default(),
                    &mut hs.ui_state,
                    &mut hs.popups,
                );
                hs.msgs.extend(msgs);
            },
            hs,
        );
    h.run();
    h
}

#[test]
fn an_inbox_that_never_got_an_alarm_says_why_and_offers_the_settings() {
    let mut h = open(&[]);
    assert!(
        h.query_by_label(i18n::t(Key::NotificationsEmptyHint))
            .is_some(),
        "the empty inbox explains when alarms show up"
    );
    h.get_by_role_and_label(Role::Button, i18n::t(Key::ActSettings))
        .click();
    h.run();
    assert!(
        h.state()
            .msgs
            .iter()
            .any(|m| matches!(m, Msg::OpenSettings))
    );
}

#[test]
fn a_filter_that_hides_every_alarm_is_named_and_one_button_drops_it() {
    let mut h = open(&[("ezviz:a", "1"), ("ezviz:b", "2")]);
    h.state_mut().state.notifications.filter_camera = Some(DeviceId::new("ezviz:a"));
    h.state_mut()
        .state
        .notifications
        .alarms
        .retain(|a| a.device_id.as_str() != "ezviz:a");
    h.state_mut().ui_state.category = NotifCategory::People;
    h.run();
    assert!(
        h.query_by_label(i18n::t(Key::NotificationsEmptyFiltered))
            .is_some()
    );
    assert!(
        h.query_by_label(i18n::t(Key::NotificationsEmptyHint))
            .is_none()
    );
    h.get_by_role_and_label(Role::Button, i18n::t(Key::SideFilterClear))
        .click();
    h.run();
    let hs = h.state();
    assert_eq!(hs.ui_state.category, NotifCategory::All);
    assert!(
        hs.msgs
            .iter()
            .any(|m| matches!(m, Msg::FilterAlarmsCamera(None)))
    );
    assert!(
        hs.msgs
            .iter()
            .any(|m| matches!(m, Msg::FilterAlarmsKind(None)))
    );
}

#[test]
fn with_several_cameras_the_camera_filter_reads_all_cameras_until_one_is_picked() {
    let mut h = open(&[("ezviz:a", "1"), ("ezviz:b", "2")]);
    let value = |h: &Harness<'_, Hs>| {
        h.get_by_role_and_label(Role::ComboBox, i18n::t(Key::NotificationsFilterCamera))
            .value()
    };
    assert_eq!(
        value(&h).as_deref(),
        Some(i18n::t(Key::NotificationsFilterAllCameras)),
        "the closed camera filter shows its default option, not its own name"
    );
    h.state_mut().state.notifications.filter_camera = Some(DeviceId::new("ezviz:b"));
    h.run();
    assert_ne!(
        value(&h).as_deref(),
        Some(i18n::t(Key::NotificationsFilterAllCameras))
    );
}

#[test]
fn the_kind_filter_is_named_and_shows_its_default_option() {
    let h = open(&[("ezviz:a", "1")]);
    let combo = h.get_by_role_and_label(Role::ComboBox, i18n::t(Key::NotificationsFilterKind));
    assert_eq!(
        combo.value().as_deref(),
        Some(i18n::t(Key::NotificationsFilterKind))
    );
}
