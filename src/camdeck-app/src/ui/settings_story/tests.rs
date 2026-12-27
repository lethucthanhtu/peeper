//! AccessKit-level tests of the Tracking story switch, driven by `egui_kittest`.

use camdeck_config::model::{Config, Layout};
use camdeck_config::paths::DataDir;
use eframe::egui::{
    self,
    accesskit::{Role, Toggled},
};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::show;
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::ui::theme;

struct Hs {
    state: AppState,
    msgs: Vec<Msg>,
    _home: tempfile::TempDir,
}

fn open(tracking: bool) -> Harness<'static, Hs> {
    i18n::set_lang(i18n::Lang::En);
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    let mut state = AppState::new(&data_dir, &Config::default(), Layout::default());
    state.settings.detection.story_tracking = tracking;
    let hs = Hs {
        state,
        msgs: Vec::new(),
        _home: home,
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(700.0, 200.0))
        .allow_missing_glyphs()
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui_state(
            |ui, hs: &mut Hs| {
                let msg = show(ui, &hs.state);
                hs.msgs.extend(msg);
            },
            hs,
        );
    h.run();
    h
}

#[test]
fn the_switch_is_named_tracking_story_and_starts_off() {
    let h = open(false);
    let switch = h.get_by_role_and_label(Role::Switch, i18n::t(Key::StoryTitle));
    assert_eq!(switch.accesskit_node().toggled(), Some(Toggled::False));
    assert!(!h.state().state.settings.detection.story_tracking);
}

#[test]
fn the_hint_explains_in_memory_storage_and_frame_based_expiry() {
    let h = open(false);
    let en = i18n::t(Key::SettingsStoryTrackingHint);
    assert!(
        en.contains("people, vehicles and animals")
            && en.contains("colours")
            && en.contains("live and in map pictures")
            && en.contains("Tracks and colours")
            && en.contains("memory")
            && en.contains("never saved")
            && en.contains("10 minutes")
            && en.contains("new frame")
            && en.contains("entry and exit zones")
            && en.contains("travel times")
            && en.contains("counts")
            && !en.contains("learned.json")
            && !en.contains("camera updates")
    );
    h.get_by_label(en);

    i18n::set_lang(i18n::Lang::Vi);
    let vi = i18n::t(Key::SettingsStoryTrackingHint);
    assert!(
        vi.contains("người, xe và động vật")
            && vi.contains("hình trực tiếp và hình trên bản đồ")
            && vi.contains("Đường đi và màu sắc")
            && vi.contains("bộ nhớ")
            && vi.contains("không bao giờ được lưu")
            && vi.contains("10 phút")
            && vi.contains("hình mới")
            && vi.contains("vùng vào và ra")
            && vi.contains("thời gian di chuyển")
            && vi.contains("số lượt")
            && !vi.contains("learned.json")
            && !vi.contains("cập nhật camera")
    );
    i18n::set_lang(i18n::Lang::En);
}

#[test]
fn clicking_the_switch_asks_to_save_story_tracking_on() {
    let mut h = open(false);
    h.get_by_role_and_label(Role::Switch, i18n::t(Key::StoryTitle))
        .click();
    h.run();
    let saved: Vec<bool> = h
        .state()
        .msgs
        .iter()
        .filter_map(|m| match m {
            Msg::SetDetectionConfig(c) => Some(c.story_tracking),
            _ => None,
        })
        .collect();
    assert_eq!(saved, vec![true]);
}

#[test]
fn clicking_an_on_switch_asks_to_save_it_off_and_changes_nothing_else() {
    let mut h = open(true);
    let before = h.state().state.settings.detection.clone();
    h.get_by_role_and_label(Role::Switch, i18n::t(Key::StoryTitle))
        .click();
    h.run();
    let sent = h.state().msgs.iter().find_map(|m| match m {
        Msg::SetDetectionConfig(c) => Some(c.clone()),
        _ => None,
    });
    let mut expected = before;
    expected.story_tracking = false;
    assert_eq!(sent, Some(expected));
}

#[test]
fn an_untouched_switch_sends_nothing() {
    let h = open(false);
    assert!(h.state().msgs.is_empty());
}

#[test]
fn the_detection_tab_of_settings_shows_the_switch_off_by_default() {
    use std::sync::{Arc, Mutex};

    use camdeck_core::secret::{InMemorySecretStore, SecretStore};

    use crate::ui::settings::{SettingsSection, SettingsState, show_body};
    use crate::ui::{DialogContext, bridges};

    i18n::set_lang(i18n::Lang::En);
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    let state = AppState::new(&data_dir, &Config::default(), Layout::default());
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let tokio = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let states: bridges::StateLookup = Arc::new(|_| None);
    let login_steps = Arc::new(Mutex::new(std::collections::HashMap::new()));
    let bridges_root = home.path().join("bridges");
    let dialogs = DialogContext {
        data_dir: &data_dir,
        store: &store,
        discovery: None,
        runtime_handle: tokio.handle(),
        bridges_root: &bridges_root,
        bridge_states: &states,
        login_steps: &login_steps,
    };
    let mut mem = SettingsState::default();
    mem.section = SettingsSection::Detection;
    let mut h = Harness::builder()
        .with_size(egui::vec2(900.0, 1400.0))
        // The sliders of the rest of the Detection tab are not named; this test only checks the
        // wiring of the switch.
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui(|ui| {
            show_body(ui, &state, &dialogs, &mut mem);
        });
    h.run();
    let switch = h.get_by_role_and_label(Role::Switch, i18n::t(Key::StoryTitle));
    assert_eq!(switch.accesskit_node().toggled(), Some(Toggled::False));
}
