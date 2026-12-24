//! AccessKit-level tests of the "Auto-turn to scan" switch, driven by `egui_kittest`.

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

fn open(auto_scan: bool) -> Harness<'static, Hs> {
    i18n::set_lang(i18n::Lang::En);
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    let mut state = AppState::new(&data_dir, &Config::default(), Layout::default());
    state.settings.map.auto_scan = auto_scan;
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

fn switch<'h>(h: &'h Harness<'static, Hs>) -> egui_kittest::Node<'h> {
    h.get_by_role_and_label(Role::Switch, i18n::t(Key::SettingsMapAutoScan))
}

/// The positions the switch asked to save.
fn asked(h: &Harness<'static, Hs>) -> Vec<bool> {
    let msgs = h.state().msgs.iter();
    msgs.map(|m| match m {
        Msg::SetMapConfig(c) => c.auto_scan,
        other => panic!("unexpected {other:?}"),
    })
    .collect()
}

#[test]
fn a_click_asks_to_save_the_other_position_once() {
    for on in [true, false] {
        let mut h = open(on);
        switch(&h).click();
        h.run();
        assert_eq!(asked(&h), [!on]);
    }
}

#[test]
fn the_keyboard_flips_the_switch() {
    for on in [true, false] {
        let mut h = open(on);
        h.key_press(egui::Key::Tab);
        h.run();
        assert!(switch(&h).is_focused());
        h.key_press(egui::Key::Space);
        h.run();
        assert_eq!(asked(&h), [!on]);
    }
}

#[test]
fn a_screen_reader_gets_the_position_and_the_hint() {
    for (on, toggled) in [(true, Toggled::True), (false, Toggled::False)] {
        let h = open(on);
        let node = switch(&h).accesskit_node();
        assert_eq!(node.toggled(), Some(toggled));
        let hint = i18n::t(Key::SettingsMapAutoScanHint);
        assert_eq!(node.description().as_deref(), Some(hint));
    }
}

#[test]
fn the_hint_says_the_cameras_return_and_the_data_is_kept() {
    let h = open(true);
    let hint = i18n::t(Key::SettingsMapAutoScanHint);
    for part in [
        "return to their first saved position",
        "is kept",
        "stops it",
    ] {
        assert!(hint.contains(part), "{part}");
    }
    h.get_by_label(hint);
}

#[test]
fn both_languages_have_their_own_texts() {
    for key in [Key::SettingsMapAutoScan, Key::SettingsMapAutoScanHint] {
        let texts = [i18n::Lang::En, i18n::Lang::Vi].map(|lang| {
            i18n::set_lang(lang);
            i18n::t(key)
        });
        i18n::set_lang(i18n::Lang::En);
        assert!(texts.iter().all(|t| !t.is_empty()));
        assert_ne!(texts[0], texts[1]);
    }
}

#[test]
fn an_untouched_switch_sends_nothing() {
    let h = open(true);
    assert!(h.state().msgs.is_empty());
}

#[test]
fn the_detection_tab_of_settings_shows_the_switch_on_by_default() {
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
    let switch = h.get_by_role_and_label(Role::Switch, i18n::t(Key::SettingsMapAutoScan));
    assert_eq!(switch.accesskit_node().toggled(), Some(Toggled::True));
}
