//! AccessKit-level tests of the whole Settings body (`show_body`), driven by `egui_kittest`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use camdeck_config::model::{Config, Layout};
use camdeck_config::paths::DataDir;
use camdeck_core::secret::{InMemorySecretStore, SecretStore};
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::*;

/// Everything `show_body` needs besides the app state, kept alive for the harness.
struct Env {
    _home: tempfile::TempDir,
    data_dir: DataDir,
    store: Arc<dyn SecretStore>,
    tokio: tokio::runtime::Runtime,
    states: crate::ui::bridges::StateLookup,
    login_steps: Arc<Mutex<HashMap<String, camdeck_bridge::host::LoginStep>>>,
    bridges_root: std::path::PathBuf,
}

impl Env {
    fn new() -> Self {
        let home = tempfile::tempdir().expect("tempdir");
        Self {
            data_dir: DataDir::resolve(Some(home.path().join("data").into()), home.path()),
            store: Arc::new(InMemorySecretStore::new()),
            tokio: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime"),
            states: Arc::new(|_| None),
            login_steps: Arc::new(Mutex::new(HashMap::new())),
            bridges_root: home.path().join("bridges"),
            _home: home,
        }
    }

    fn dialogs(&self) -> DialogContext<'_> {
        DialogContext {
            data_dir: &self.data_dir,
            store: &self.store,
            discovery: None,
            runtime_handle: self.tokio.handle(),
            bridges_root: &self.bridges_root,
            bridge_states: &self.states,
            login_steps: &self.login_steps,
        }
    }
}

/// The state a Settings harness frame works on.
pub(super) struct Hs {
    pub state: AppState,
    pub mem: SettingsState,
    /// Every message the body returned, in order.
    pub msgs: Vec<Msg>,
    env: Env,
}

/// Opens Settings on `section` (English) after `mutate` changed the app state.
pub(super) fn open(
    section: SettingsSection,
    mutate: impl FnOnce(&mut AppState),
) -> Harness<'static, Hs> {
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let env = Env::new();
    let mut state = AppState::new(&env.data_dir, &Config::default(), Layout::default());
    mutate(&mut state);
    let hs = Hs {
        state,
        mem: SettingsState {
            section,
            ..SettingsState::default()
        },
        msgs: Vec::new(),
        env,
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(900.0, 1400.0))
        .allow_missing_glyphs()
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui_state(
            |ui, hs: &mut Hs| {
                let dialogs = hs.env.dialogs();
                let msgs = show_body(ui, &hs.state, &dialogs, &mut hs.mem);
                hs.msgs.extend(msgs);
            },
            hs,
        );
    h.run();
    h
}

#[test]
fn the_page_title_and_each_group_title_are_headings() {
    let h = open(SettingsSection::Startup, |_| {});
    let title = h.get_by_role_and_label(Role::Heading, i18n::t(Key::SettingsStartup));
    assert_eq!(title.accesskit_node().data().level(), Some(1));
    let group = h.get_by_role_and_label(Role::Heading, i18n::t(Key::SettingsStartupGroup));
    assert_eq!(group.accesskit_node().data().level(), Some(2));
    h.get_by_role_and_label(Role::Heading, i18n::t(Key::SettingsUpdatesGroup));
}

#[test]
fn a_fresh_profile_starts_with_run_on_startup_off() {
    use egui::accesskit::Toggled;
    let h = open(SettingsSection::Startup, |_| {});
    let switch = h.get_by_role_and_label(Role::Switch, i18n::t(Key::SettingsRunOnStartup));
    assert_eq!(
        switch.accesskit_node().data().toggled(),
        Some(Toggled::False)
    );
}

#[test]
fn the_theme_hint_uses_the_same_word_as_the_option() {
    let h = open(SettingsSection::Appearance, |_| {});
    let option = i18n::t(Key::ThemeSystem);
    // The theme and the language rows both offer "System".
    assert!(
        h.query_all_by_role_and_label(Role::RadioButton, option)
            .count()
            >= 1
    );
    let hint = i18n::t(Key::SettingsThemeHintSystem);
    assert!(hint.contains(option), "{hint:?} should say {option:?}");
    h.get_by_label(hint);
    assert!(h.query_by_label_contains("automatic").is_none());
}

/// Whether every button named `label` is disabled (and there is at least one).
fn buttons_disabled(h: &Harness<'static, Hs>, label: &str) -> Vec<bool> {
    h.query_all_by_role_and_label(Role::Button, label)
        .map(|b| b.accesskit_node().data().is_disabled())
        .collect()
}

#[test]
fn storage_apply_is_off_until_a_folder_is_typed() {
    let mut h = open(SettingsSection::Storage, |_| {});
    let apply = i18n::t(Key::Apply);
    // Snapshot and recording fields: both match what is saved.
    assert_eq!(buttons_disabled(&h, apply), vec![true, true]);

    let other = std::env::temp_dir().join("camdeck-apply-test");
    h.state_mut().mem.input = other.display().to_string();
    h.run();
    assert_eq!(buttons_disabled(&h, apply), vec![false, true]);

    // Typing the saved folder back means nothing is left to apply.
    let saved = h.state().state.snapshot_dir().display().to_string();
    h.state_mut().mem.input = saved;
    h.run();
    assert_eq!(buttons_disabled(&h, apply), vec![true, true]);
}

/// The node of `role` whose text is `text` (a label's text is its value, not its name).
fn by_role_text<'a>(h: &'a Harness<'_, Hs>, role: Role, text: &'a str) -> egui_kittest::Node<'a> {
    h.get_by(move |n| n.role() == role && n.value().as_deref() == Some(text))
}

#[test]
fn a_rejected_folder_shows_an_icon_and_the_word_error() {
    let mut h = open(SettingsSection::Storage, |_| {});
    h.state_mut().mem.input = "relative/path".to_owned();
    h.state_mut().mem.error = Some(storage::DirRejected::NotAbsolute);
    h.run();
    let words = i18n::t(Key::SettingsStatusError);
    let line = format!(
        "{words}: {}",
        storage::rejected_text(storage::DirRejected::NotAbsolute)
    );
    let alert = by_role_text(&h, Role::Alert, &line);
    assert_eq!(
        alert.accesskit_node().data().live(),
        Some(egui::accesskit::Live::Assertive)
    );
}

#[test]
fn a_system_drive_folder_shows_the_word_warning() {
    let mut h = open(SettingsSection::Storage, |_| {});
    let line = format!(
        "{}: {}",
        i18n::t(Key::SettingsStatusWarning),
        i18n::t(Key::SettingsDirOnSystemDrive)
    );
    // The saved folders may already sit on the system drive (CI's temp dir does), so compare
    // a typed folder off the system drive with one on it instead of expecting exactly one.
    let warnings = |h: &Harness<'_, Hs>| {
        h.query_all_by(|n| n.role() == Role::Status && n.value().as_deref() == Some(line.as_str()))
            .count()
    };
    h.state_mut().mem.input = "Z:/Peeper/shots".to_owned();
    h.run();
    let elsewhere = warnings(&h);
    h.state_mut().mem.input = "C:/Peeper/shots".to_owned();
    h.run();
    assert_eq!(warnings(&h), elsewhere + 1);
}

#[test]
fn the_log_level_row_says_inline_that_it_applies_after_restart() {
    let h = open(SettingsSection::Advanced, |_| {});
    h.get_by_label(i18n::t(Key::SettingsLogRestartTip));
}

#[test]
fn start_minimized_says_why_it_is_off_while_run_on_startup_is_off() {
    let h = open(SettingsSection::Startup, |_| {});
    h.get_by_label(i18n::t(Key::SettingsStartMinimizedNeedsRun));
    let switch = h.get_by_role_and_label(Role::Switch, i18n::t(Key::SettingsStartMinimized));
    assert!(switch.accesskit_node().data().is_disabled());

    let h = open(SettingsSection::Startup, |s| {
        s.settings.run_on_startup = true
    });
    assert!(
        h.query_by_label(i18n::t(Key::SettingsStartMinimizedNeedsRun))
            .is_none()
    );
    h.get_by_label(i18n::t(Key::SettingsStartMinimizedHint));
}

#[test]
fn each_quiet_hours_field_is_named_for_screen_readers() {
    let h = open(SettingsSection::Notifications, |s| {
        s.settings.notifications.enabled = true;
        s.settings.notifications.dnd = Some(camdeck_config::model::DndSchedule {
            start: (22, 5),
            end: (7, 45),
        });
    });
    for row in [
        Key::SettingsNotificationsDndStart,
        Key::SettingsNotificationsDndEnd,
    ] {
        for unit in [
            Key::SettingsNotificationsHour,
            Key::SettingsNotificationsMinute,
        ] {
            let name = format!("{}, {}", i18n::t(row), i18n::t(unit));
            h.get_by_role_and_label(Role::SpinButton, &name);
        }
    }
}

#[test]
fn notification_settings_are_disabled_with_a_reason_while_notifications_are_off() {
    let h = open(SettingsSection::Notifications, |s| {
        s.settings.notifications.enabled = false
    });
    // `open` sets English, so read the texts after it.
    let smoke = i18n::event_kind_label(&camdeck_core::caps::EventKind::Smoke);
    let reason = i18n::t(Key::SettingsNotificationsOffReason);
    h.get_by_label(reason);
    let kind = h.get_by_role_and_label(Role::Switch, smoke);
    assert!(kind.accesskit_node().data().is_disabled());
    let dnd = h.get_by_role_and_label(Role::Switch, i18n::t(Key::SettingsNotificationsDnd));
    assert!(dnd.accesskit_node().data().is_disabled());
    let master = h.get_by_role_and_label(Role::Switch, i18n::t(Key::SettingsNotificationsEnabled));
    assert!(!master.accesskit_node().data().is_disabled());

    let h = open(SettingsSection::Notifications, |s| {
        s.settings.notifications.enabled = true
    });
    assert!(h.query_by_label(reason).is_none());
    let kind = h.get_by_role_and_label(Role::Switch, smoke);
    assert!(!kind.accesskit_node().data().is_disabled());
}

/// Opens Advanced with agent access on and agent control as given.
pub(super) fn open_agents(control: bool) -> Harness<'static, Hs> {
    open(SettingsSection::Advanced, |s| {
        s.settings.mcp_allow = true;
        s.settings.mcp_control = control;
    })
}

pub(super) fn click_control_switch(h: &mut Harness<'static, Hs>) {
    h.get_by_role_and_label(Role::Switch, i18n::t(Key::SettingsMcpControl))
        .click();
    h.run();
}

fn click_button(h: &mut Harness<'static, Hs>, label: &str) {
    h.get_by_role_and_label(Role::Button, label).click();
    h.run();
}

fn control_msgs(h: &Harness<'static, Hs>) -> Vec<bool> {
    h.state()
        .msgs
        .iter()
        .filter_map(|m| match m {
            Msg::SetMcpControl(on) => Some(*on),
            _ => None,
        })
        .collect()
}

#[test]
fn turning_agent_control_on_asks_first_and_sends_nothing_until_yes() {
    let mut h = open_agents(false);
    let question = i18n::t(Key::SettingsMcpControlAsk);
    assert!(h.query_by_label(question).is_none(), "no question yet");

    click_control_switch(&mut h);
    h.get_by_label(question);
    assert!(control_msgs(&h).is_empty(), "nothing is sent before Yes");

    click_button(&mut h, i18n::t(Key::SettingsMcpControlAskYes));
    assert_eq!(control_msgs(&h), [true]);
    assert!(h.query_by_label(question).is_none(), "the question closes");
}

#[test]
fn cancelling_the_agent_control_question_sends_nothing() {
    let mut h = open_agents(false);
    click_control_switch(&mut h);
    let cancel = h.get_by_role_and_label(Role::Button, i18n::t(Key::Cancel));
    assert!(
        cancel.accesskit_node().is_focused(),
        "Cancel has focus, so Enter is the safe answer"
    );
    click_button(&mut h, i18n::t(Key::Cancel));
    assert!(control_msgs(&h).is_empty());
    assert!(
        h.query_by_label(i18n::t(Key::SettingsMcpControlAsk))
            .is_none()
    );
}

#[test]
fn turning_agent_control_off_needs_no_confirmation() {
    let mut h = open_agents(true);
    click_control_switch(&mut h);
    assert_eq!(control_msgs(&h), [false]);
    assert!(
        h.query_by_label(i18n::t(Key::SettingsMcpControlAsk))
            .is_none()
    );
}

#[test]
fn the_ai_assistants_section_has_one_heading_under_advanced() {
    for allow in [false, true] {
        let h = open(SettingsSection::Advanced, |s| {
            s.settings.mcp_allow = allow;
            s.settings.mcp_http_port = 50000;
        });
        let headings = h
            .query_all_by_role_and_label(Role::Heading, i18n::t(Key::McpAssistantsTitle))
            .count();
        assert_eq!(headings, 1, "access on: {allow}");
    }
}

#[test]
fn the_video_and_sound_page_titles_its_two_groups() {
    let h = open(SettingsSection::Video, |_| {});
    let title = h.get_by_role_and_label(Role::Heading, i18n::t(Key::SettingsVideo));
    assert_eq!(title.accesskit_node().data().level(), Some(1));
    for group in [Key::SettingsVideoPerformance, Key::SettingsVideoSound] {
        let heading = h.get_by_role_and_label(Role::Heading, i18n::t(group));
        assert_eq!(heading.accesskit_node().data().level(), Some(2));
    }
    h.get_by_role_and_label(Role::Switch, i18n::t(Key::SettingsEco));
}

#[test]
fn the_reduce_motion_switch_sits_in_appearance_and_sends_its_message() {
    let mut h = open(SettingsSection::Appearance, |_| {});
    let switch = h.get_by_role_and_label(Role::Switch, i18n::t(Key::SettingsReduceMotion));
    assert_eq!(
        switch.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::False)
    );
    switch.click();
    h.run();
    assert!(
        h.state()
            .msgs
            .iter()
            .any(|m| matches!(m, Msg::SetReduceMotion(true)))
    );
}

#[test]
fn reduce_motion_is_kept_and_saved_once() {
    let env = Env::new();
    let mut state = AppState::new(&env.data_dir, &Config::default(), Layout::default());
    let fx = crate::state::update(&mut state, Msg::SetReduceMotion(true));
    assert!(state.settings.reduce_motion);
    assert!(matches!(fx.as_slice(), [crate::state::Effect::SaveConfig]));
    assert!(crate::state::update(&mut state, Msg::SetReduceMotion(true)).is_empty());
    assert!(state.to_config().ui.reduce_motion);
}
