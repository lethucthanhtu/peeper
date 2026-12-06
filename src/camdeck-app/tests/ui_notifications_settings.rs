//! Settings > Notifications through the AccessKit tree (`egui_kittest`): grouped event-kind
//! switches with descriptions, the At startup choice and the per-camera switches.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use camdeck_app::i18n::{self, Key, Lang};
use camdeck_app::state::{AppState, update};
use camdeck_app::ui::DialogContext;
use camdeck_app::ui::settings::{SettingsSection, SettingsState};
use camdeck_app::ui::theme::{self, ThemeMode};
use camdeck_config::model::{CameraConfig, Config, Layout, StartupNotify};
use camdeck_config::paths::DataDir;
use camdeck_core::caps::EventKind;
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
use camdeck_core::secret::{InMemorySecretStore, SecretStore};
use eframe::egui;
use eframe::egui::accesskit::{Role, Toggled};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

struct Page {
    state: AppState,
    mem: SettingsState,
}

#[test]
fn notification_kinds_are_labelled_switches_and_at_startup_is_a_radio_choice() {
    i18n::set_lang(Lang::En);
    theme::set_mode(ThemeMode::Dark);
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    let cam = DeviceId::lan("a");
    let mut cfg = Config::default();
    cfg.camera.push(CameraConfig::new(
        cam.clone(),
        "Front Gate",
        ProviderId::lan(),
        PresetKey::new("ezviz-h8c"),
        "192.0.2.10",
    ));
    let state = AppState::new(&data_dir, &cfg, Layout::default());
    assert_eq!(
        state.settings.notifications.at_startup,
        StartupNotify::Summary
    );
    let tokio_rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let states: camdeck_app::ui::bridges::StateLookup = Arc::new(|_| None);
    let login_steps = Arc::new(Mutex::new(HashMap::new()));
    let bridges_root = home.path().join("bridges");
    let mut mem = SettingsState::default();
    mem.section = SettingsSection::Notifications;
    let page = Page { state, mem };
    let mut harness = Harness::builder()
        // Tall enough that every row of the page is laid out.
        .with_size(egui::vec2(760.0, 3200.0))
        .allow_missing_glyphs()
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui_state(
            |ui, p: &mut Page| {
                let dialogs = DialogContext {
                    data_dir: &data_dir,
                    store: &store,
                    discovery: None,
                    runtime_handle: tokio_rt.handle(),
                    bridges_root: &bridges_root,
                    bridge_states: &states,
                    login_steps: &login_steps,
                };
                for msg in camdeck_app::ui::settings::show_body(ui, &p.state, &dialogs, &mut p.mem)
                {
                    let _ = update(&mut p.state, msg);
                }
            },
            page,
        );
    harness.run();

    // Group headings and per-kind descriptions are on the page.
    for key in [
        Key::SettingsNotificationsGeneral,
        Key::SettingsNotificationsGroupPeople,
        Key::SettingsNotificationsGroupSound,
        Key::SettingsNotificationsGroupSafety,
        Key::SettingsNotificationsGroupSystem,
        Key::SettingsNotificationsCamerasHint,
    ] {
        harness.get_by_label(i18n::t(key));
    }
    harness.get_by_label(i18n::event_kind_desc(&EventKind::Smoke));

    // Every known kind is one switch named after the kind.
    for kind in EventKind::KNOWN.iter() {
        harness.get_by_role_and_label(Role::Switch, i18n::event_kind_label(kind));
    }

    // The row description is the switch's accessible description, not only visible text.
    assert_eq!(
        harness
            .get_by_role_and_label(Role::Switch, i18n::event_kind_label(&EventKind::Smoke))
            .accesskit_node()
            .description()
            .as_deref(),
        Some(i18n::event_kind_desc(&EventKind::Smoke))
    );

    // Turning a kind off goes to the config.
    let smoke = i18n::event_kind_label(&EventKind::Smoke);
    {
        let node = harness.get_by_role_and_label(Role::Switch, smoke);
        assert_eq!(node.accesskit_node().toggled(), Some(Toggled::True));
        node.click();
    }
    harness.run();
    assert!(
        !harness
            .state()
            .state
            .settings
            .notifications
            .kind_enabled("smoke")
    );
    assert_eq!(
        harness
            .get_by_role_and_label(Role::Switch, smoke)
            .accesskit_node()
            .toggled(),
        Some(Toggled::False)
    );

    // At startup: the choices are radio buttons inside a radio group named after the row.
    let summary = i18n::t(Key::SettingsNotificationsAtStartupSummary);
    let nothing = i18n::t(Key::SettingsNotificationsAtStartupNothing);
    let group = harness.get_by_role_and_label(
        Role::RadioGroup,
        i18n::t(Key::SettingsNotificationsAtStartup),
    );
    group.get_by_role_and_label(Role::RadioButton, summary);
    group.get_by_role_and_label(Role::RadioButton, nothing);
    // The group holds only its own segments.
    assert!(
        group
            .query_by_role_and_label(Role::Switch, i18n::event_kind_label(&EventKind::Smoke))
            .is_none()
    );

    // Summary is selected; picking Nothing is saved.
    assert_eq!(
        harness
            .get_by_role_and_label(Role::RadioButton, summary)
            .accesskit_node()
            .toggled(),
        Some(Toggled::True)
    );
    harness
        .get_by_role_and_label(Role::RadioButton, nothing)
        .click();
    harness.run();
    assert_eq!(
        harness.state().state.settings.notifications.at_startup,
        StartupNotify::Nothing
    );

    // The camera override is a switch with the camera's name.
    harness
        .get_by_role_and_label(Role::Switch, "Front Gate")
        .click();
    harness.run();
    assert_eq!(
        harness
            .state()
            .state
            .settings
            .notifications
            .cameras
            .get(cam.as_str()),
        Some(&false)
    );
    i18n::set_lang(Lang::Vi);
}
