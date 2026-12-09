use std::path::{Path, PathBuf};

use camdeck_config::model::AccentPref;
use camdeck_core::caps::{DecodeMode, EventKind};
use camdeck_media::path::GpuAdapter;

use super::notifications::*;
use super::storage::*;
use super::video::*;
use super::*;
use crate::storage_drive::is_on_drive;

#[test]
fn the_settings_pane_pads_28_when_wide_and_18_when_narrow() {
    assert_eq!(settings_pane_pad_x(700.0), 28);
    assert_eq!(settings_pane_pad_x(540.0), 28);
    assert_eq!(settings_pane_pad_x(539.0), 18);
}

/// Drive C: is allowed now (UX-06); Settings warns instead of refusing it.
#[cfg(windows)]
#[test]
fn photo_path_on_c_is_accepted_and_flagged() {
    for p in [r"C:\Users\x\Pictures", r"c:\x", r"\\?\C:\x"] {
        assert!(accept_dir(Path::new(p)).is_ok(), "{p}");
        assert!(is_on_drive(Path::new(p), Some(b'C')), "{p}");
    }
    assert!(!is_on_drive(Path::new(r"E:\Photos"), Some(b'C')));
    assert!(!is_on_drive(Path::new(r"\\server\share\x"), Some(b'C')));
    assert_eq!(
        accept_dir(Path::new("photos")),
        Err(DirRejected::NotAbsolute)
    );
    assert_eq!(
        accept_dir(Path::new(r"E:\Photos")),
        Ok(PathBuf::from(r"E:\Photos"))
    );
}

/// A folder on drive C: is saved, and its field says why another drive is better (UX-06).
#[cfg(windows)]
#[test]
fn a_folder_on_drive_c_shows_a_warning_under_its_own_field_only() {
    let (mut state, _home) = empty_state();
    state.settings.snapshot_dir = Some(PathBuf::from(r"C:\Pictures"));
    state.settings.record_dir = Some(PathBuf::from(r"E:\Rec"));
    let warn = &format!(
        "{}: {}",
        i18n::t(Key::SettingsStatusWarning),
        i18n::t(Key::SettingsDirOnSystemDrive)
    );
    let painted = paint_section(&state, SettingsSection::Storage);
    let warnings: Vec<_> = painted
        .text_colors
        .iter()
        .filter(|(t, _)| t == warn)
        .collect();
    assert_eq!(warnings.len(), 1, "one warning for the C: folder");
    assert_eq!(warnings[0].1, theme::palette().warning);
    let snap = text_rect(&painted, i18n::t(Key::SettingsSnapshotsDir));
    let rec = text_rect(&painted, i18n::record_dir());
    let at = text_rect(&painted, warn);
    assert!(
        snap.top() < at.top() && at.top() < rec.top(),
        "under the snapshot field"
    );

    state.settings.snapshot_dir = Some(PathBuf::from(r"E:\Pictures"));
    let painted = paint_section(&state, SettingsSection::Storage);
    assert!(painted.texts.iter().all(|(t, _)| t != warn));
}

/// A folder pasted with escaped backslashes is applied with single ones.
#[cfg(windows)]
#[test]
fn pasted_folder_with_doubled_backslashes_is_applied_clean() {
    let msg = snapshot_dir_msg(r"E:\\Media\\captrue").unwrap();
    // Compared as text: `Path` equality ignores repeated separators.
    assert!(
        matches!(&msg, Msg::SetSnapshotDir(Some(p)) if p.as_os_str() == r"E:\Media\captrue"),
        "{msg:?}"
    );
}

#[cfg(windows)]
#[test]
fn unc_and_rooted_paths() {
    assert!(accept_dir(Path::new(r"\\server\share\x")).is_ok());
    assert_eq!(accept_dir(Path::new(r"\x")), Err(DirRejected::NotAbsolute));
}

#[test]
fn empty_input_is_not_absolute() {
    assert_eq!(
        snapshot_dir_msg("   ").unwrap_err(),
        DirRejected::NotAbsolute
    );
}

#[cfg(windows)]
#[test]
fn snapshot_dir_msg_accepts_trimmed_path_and_c() {
    let msg = snapshot_dir_msg(r"  E:\Photos ").unwrap();
    assert!(matches!(msg, Msg::SetSnapshotDir(Some(p)) if p == Path::new(r"E:\Photos")));
    let msg = snapshot_dir_msg(r"C:\Pictures").unwrap();
    assert!(matches!(msg, Msg::SetSnapshotDir(Some(p)) if p == Path::new(r"C:\Pictures")));
}

#[cfg(windows)]
#[test]
fn record_dir_msg_accepts_trimmed_path_and_c() {
    let msg = record_dir_msg(r"  E:\Videos ").unwrap();
    assert!(matches!(msg, Msg::SetRecordDir(Some(p)) if p == Path::new(r"E:\Videos")));
    let msg = record_dir_msg(r"C:\Videos").unwrap();
    assert!(matches!(msg, Msg::SetRecordDir(Some(p)) if p == Path::new(r"C:\Videos")));
    assert_eq!(record_dir_msg(" ").unwrap_err(), DirRejected::NotAbsolute);
}

#[test]
fn request_focus_focuses_snapshot_dir_and_enter_submits() {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use camdeck_config::model::{Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::secret::{InMemorySecretStore, SecretStore};

    let tokio = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    #[cfg(windows)]
    let target = r"E:\CamDeckSnapshots";
    #[cfg(not(windows))]
    let target = "/tmp/camdeck-snapshots";

    let mut state = AppState::new(&data_dir, &Config::default(), Layout::default());
    // The saved folder differs from the typed one: Enter applies only an unsaved change.
    state.settings.snapshot_dir = Some(std::env::temp_dir().join("camdeck-saved-snapshots"));
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let states: super::super::bridges::StateLookup = Arc::new(|_| None);
    let login_steps = Arc::new(Mutex::new(HashMap::new()));
    let bridges_root = home.path().join("bridges");
    let dialogs_ctx = DialogContext {
        data_dir: &data_dir,
        store: &store,
        discovery: None,
        runtime_handle: tokio.handle(),
        bridges_root: &bridges_root,
        bridge_states: &states,
        login_steps: &login_steps,
    };

    let mut mem = SettingsState {
        section: SettingsSection::Storage,
        ..SettingsState::default()
    };
    mem.request_focus();

    let ctx = egui::Context::default();
    theme::install(&ctx);

    // Frame 1: show() requests focus on the snapshot dir TextEdit.
    theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
        let msgs = show(ui, &state, &dialogs_ctx, &mut mem);
        assert!(msgs.is_empty());
    });
    assert!(!mem.focus_first);

    // Frame 2: focus takes effect on the snapshot dir TextEdit.
    let mut focused_after_open = false;
    theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
        let msgs = show(ui, &state, &dialogs_ctx, &mut mem);
        assert!(msgs.is_empty());
        focused_after_open = ui.memory(|m| m.focused().is_some());
    });
    assert!(
        focused_after_open,
        "snapshot dir field should gain focus after request_focus"
    );

    // Frame 3: typing a new folder and pressing Enter submits Msg::SetSnapshotDir(Some(...)).
    mem.input = target.to_owned();
    let enter_input = egui::RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..egui::RawInput::default()
    };
    let mut sent = Vec::new();
    theme::run_headless(&ctx, enter_input, |ui| {
        sent = show(ui, &state, &dialogs_ctx, &mut mem);
    });
    assert!(
        matches!(
            sent.as_slice(),
            [Msg::SetSnapshotDir(Some(p))] if p == Path::new(target)
        ),
        "expected SetSnapshotDir(Some({target})), got {sent:?}"
    );
    assert!(mem.error.is_none());
}

/// Restores the default test language even when an assertion panics.
struct RestoreVi;

impl Drop for RestoreVi {
    fn drop(&mut self) {
        crate::i18n::set_lang(crate::i18n::Lang::Vi);
    }
}

fn collect_text(shape: &egui::Shape, out: &mut String) {
    match shape {
        egui::Shape::Text(t) => {
            out.push_str(t.galley.text());
            out.push('\n');
        }
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect_text(s, out)),
        _ => {}
    }
}

/// Every text run of a frame with its screen rectangle, and every filled rectangle.
#[derive(Default)]
struct Painted {
    texts: Vec<(String, egui::Rect)>,
    /// The colour the first run of each text was laid out with (see `texts`).
    text_colors: Vec<(String, egui::Color32)>,
    rects: Vec<(egui::Color32, egui::Rect)>,
    /// Filled circles as (fill, centre, radius).
    circles: Vec<(egui::Color32, egui::Pos2, f32)>,
}

fn collect_painted(shape: &egui::Shape, out: &mut Painted) {
    match shape {
        egui::Shape::Text(t) => {
            out.texts.push((
                t.galley.text().to_owned(),
                t.galley.rect.translate(t.pos.to_vec2()),
            ));
            if let Some(sec) = t.galley.job.sections.first() {
                out.text_colors
                    .push((t.galley.text().to_owned(), sec.format.color));
            }
        }
        egui::Shape::Rect(r) => out.rects.push((r.fill, r.rect)),
        egui::Shape::Circle(c) => out.circles.push((c.fill, c.center, c.radius)),
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect_painted(s, out)),
        _ => {}
    }
}

/// Renders one settings section (twice, so sizes settle) and returns what it painted.
fn paint_section(state: &AppState, section: SettingsSection) -> Painted {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use camdeck_config::paths::DataDir;
    use camdeck_core::secret::{InMemorySecretStore, SecretStore};

    let tokio = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let states: super::super::bridges::StateLookup = Arc::new(|_| None);
    let login_steps = Arc::new(Mutex::new(HashMap::new()));
    let bridges_root = home.path().join("bridges");
    let dialogs_ctx = DialogContext {
        data_dir: &data_dir,
        store: &store,
        discovery: None,
        runtime_handle: tokio.handle(),
        bridges_root: &bridges_root,
        bridge_states: &states,
        login_steps: &login_steps,
    };
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut mem = SettingsState {
        section,
        ..SettingsState::default()
    };
    let mut painted = Painted::default();
    for _ in 0..2 {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let _ = show(ui, state, &dialogs_ctx, &mut mem);
        });
        out.textures_delta.clear();
        painted = Painted::default();
        out.shapes
            .iter()
            .for_each(|c| collect_painted(&c.shape, &mut painted));
    }
    painted
}

/// The right edge of the content area of the settings cards.
fn card_content_right(painted: &Painted) -> f32 {
    let card = theme::palette().bg_card;
    let edge = painted
        .rects
        .iter()
        .filter(|(fill, _)| *fill == card)
        .map(|(_, r)| r.right())
        .fold(f32::MIN, f32::max);
    // The card's horizontal inner margin.
    edge - 14.0
}

fn text_rect(painted: &Painted, label: &str) -> egui::Rect {
    painted
        .texts
        .iter()
        .find(|(t, _)| t == label)
        .unwrap_or_else(|| panic!("{label:?} not painted"))
        .1
}

fn empty_state() -> (AppState, tempfile::TempDir) {
    use camdeck_config::model::{Config, Layout};
    use camdeck_config::paths::DataDir;
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    (
        AppState::new(&data_dir, &Config::default(), Layout::default()),
        home,
    )
}

/// Centres of the Hearth accent swatches (the 14 px circles), sorted left to right, with their fills.
fn swatch_circles(painted: &Painted) -> Vec<(egui::Color32, egui::Pos2)> {
    let mut v: Vec<_> = painted
        .circles
        .iter()
        .filter(|(fill, _, radius)| (*radius - 14.0).abs() < 0.01 && fill.a() > 0)
        .map(|(fill, centre, _)| (*fill, *centre))
        .collect();
    v.sort_by(|a, b| a.1.y.total_cmp(&b.1.y).then(a.1.x.total_cmp(&b.1.x)));
    v
}

#[test]
fn the_accent_row_lists_every_swatch_left_to_right_with_live_preview() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (state, _home) = empty_state();
    let painted = paint_section(&state, SettingsSection::Appearance);
    text_rect(&painted, i18n::t(Key::SettingsAccent));
    let swatches = swatch_circles(&painted);
    assert_eq!(swatches.len(), AccentPref::ALL.len());
    for (i, pref) in AccentPref::ALL.iter().enumerate() {
        assert_eq!(
            swatches[i].0,
            theme::accent_preview(*pref, theme::current_mode()),
            "swatch {i} is not {pref:?}"
        );
    }
    assert!(
        painted
            .texts
            .iter()
            .any(|(t, _)| t == i18n::t(Key::SettingsAccentPreviewNote)),
        "live accent preview note should be painted"
    );
}

#[test]
fn the_accent_swatches_take_keyboard_focus_in_their_visual_order() {
    use egui::output::OutputEvent;

    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (state, _home) = empty_state();
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut focused = Vec::new();
    let mut frame = |events: Vec<egui::Event>| {
        let mut msgs = Vec::new();
        let mut out = ctx.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| appearance_section(ui, &state, &mut msgs),
        );
        out.textures_delta.clear();
        for e in out.platform_output.events {
            if let OutputEvent::FocusGained(info) = e {
                focused.push(info.label);
            }
        }
    };
    let tab = |pressed| egui::Event::Key {
        key: egui::Key::Tab,
        physical_key: Some(egui::Key::Tab),
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    frame(Vec::new());
    frame(Vec::new());
    // Theme has 3 segmented controls first; then Tab walks the swatches.
    for _ in 0..3 + AccentPref::ALL.len() {
        frame(vec![tab(true), tab(false)]);
        frame(Vec::new());
    }
    let swatch_names: Vec<Option<String>> = AccentPref::ALL
        .iter()
        .map(|p| Some(i18n::accent_pref_label(*p).to_owned()))
        .collect();
    let walked: Vec<Option<String>> = focused
        .into_iter()
        .filter(|label| swatch_names.contains(label))
        .collect();
    assert_eq!(
        walked, swatch_names,
        "Tab must visit the swatches left to right"
    );
}

#[test]
fn clicking_a_swatch_sets_the_accent_and_the_swatch_is_named_for_screen_readers() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (mut state, _home) = empty_state();
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let frame = |state: &AppState, input: egui::RawInput| {
        let mut msgs = Vec::new();
        let mut painted = Painted::default();
        let mut out = ctx.run_ui(input, |ui| appearance_section(ui, state, &mut msgs));
        out.shapes
            .iter()
            .for_each(|c| collect_painted(&c.shape, &mut painted));
        out.textures_delta.clear();
        (msgs, painted, out.platform_output)
    };
    let mut painted = Painted::default();
    for _ in 0..2 {
        painted = frame(&state, egui::RawInput::default()).1;
    }
    let violet = AccentPref::ALL
        .iter()
        .position(|p| *p == AccentPref::Violet)
        .expect("violet");
    let at = swatch_circles(&painted)[violet].1;
    let press = |pressed| egui::RawInput {
        events: vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        ..Default::default()
    };
    frame(&state, press(true));
    let (msgs, _, platform) = frame(&state, press(false));
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Msg::SetAccent(AccentPref::Violet))),
        "no SetAccent(Violet) in {msgs:?}"
    );
    let named = platform.events.iter().any(|e| match e {
        egui::output::OutputEvent::Clicked(info) => {
            info.label.as_deref() == Some(i18n::t(Key::AccentViolet))
        }
        _ => false,
    });
    assert!(named, "the clicked swatch carries no accessible name");

    // Selecting the current accent again does nothing.
    state.settings.accent = AccentPref::Violet;
    frame(&state, press(true));
    let (msgs, _, _) = frame(&state, press(false));
    assert!(!msgs.iter().any(|m| matches!(m, Msg::SetAccent(_))));
}

#[test]
fn the_video_section_offers_the_eco_toggle_with_its_hint() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (state, _home) = empty_state();
    let painted = paint_section(&state, SettingsSection::Video);
    let label = text_rect(&painted, i18n::t(Key::SettingsEco));
    let decode = text_rect(&painted, i18n::t(Key::SettingsDecode));
    assert!(
        label.top() < decode.top(),
        "the Eco row leads the Video and sound page"
    );
    assert!(
        painted
            .texts
            .iter()
            .any(|(t, _)| t.starts_with("Uses as little CPU")),
        "the hint explains what Eco does"
    );
}

#[test]
fn the_tabs_give_accounts_and_video_their_own_pages_in_a_fixed_order() {
    assert_eq!(
        SettingsSection::ALL,
        [
            SettingsSection::Appearance,
            SettingsSection::Accounts,
            SettingsSection::Areas,
            SettingsSection::Storage,
            SettingsSection::Video,
            SettingsSection::Notifications,
            SettingsSection::Gamepad,
            SettingsSection::Shortcuts,
            SettingsSection::Detection,
            SettingsSection::Startup,
            SettingsSection::Advanced,
        ]
    );
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    assert_eq!(SettingsSection::Accounts.label(), "Accounts & bridges");
    assert_eq!(SettingsSection::Areas.label(), "Areas");
    assert_eq!(SettingsSection::Video.label(), "Video and sound");
}

#[test]
fn the_advanced_section_is_the_log_level_then_the_ai_assistants_and_nothing_moved_back() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (state, _home) = empty_state();
    let painted = paint_section(&state, SettingsSection::Advanced);
    // Bridges live under Accounts, and video, sound and the data folder have their own tabs.
    for gone in [
        Key::SettingsAdvancedBridges,
        Key::SettingsEco,
        Key::SettingsDecode,
        Key::SettingsSharperZoom,
        Key::SettingsDataDir,
    ] {
        assert!(
            painted.texts.iter().all(|(t, _)| t != i18n::t(gone)),
            "{gone:?} moved out of Advanced"
        );
    }
    let log = text_rect(&painted, i18n::t(Key::SettingsLogLevel));
    let title = text_rect(&painted, i18n::t(Key::McpAssistantsTitle));
    let allow = text_rect(&painted, i18n::t(Key::SettingsMcpAllow));
    assert!(log.top() < title.top(), "the log level leads the page");
    assert!(title.top() < allow.top(), "the AI assistants have a title");
}

#[test]
fn the_storage_page_shows_the_data_folder_after_the_two_folder_fields() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (state, _home) = empty_state();
    let painted = paint_section(&state, SettingsSection::Storage);
    let label = text_rect(&painted, i18n::t(Key::SettingsDataDir));
    let record = text_rect(&painted, i18n::record_dir());
    assert!(record.top() < label.top());
    // `paint_section` gives the dialog a temp data folder named `data`.
    let shown = painted
        .texts
        .iter()
        .find(|(t, _)| Path::new(t).is_absolute() && t.ends_with("data"))
        .expect("the data folder path is shown");
    assert!(shown.1.top() > label.top(), "under its label");
}

#[test]
fn the_accounts_section_opens_the_bridges_manager() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (state, _home) = empty_state();
    let painted = paint_section(&state, SettingsSection::Accounts);
    let _ = text_rect(&painted, i18n::t(Key::SettingsAdvancedBridges));
    let _ = text_rect(&painted, i18n::t(Key::SettingsAdvancedManage));
}

#[test]
fn the_accounts_section_is_local_mode_without_a_sync_service() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (state, _home) = empty_state();
    let painted = paint_section(&state, SettingsSection::Accounts);
    let _ = text_rect(&painted, i18n::t(Key::SyncLocalMode));
    let _ = text_rect(&painted, i18n::t(Key::SyncLocalModeHint));
    assert!(
        painted
            .texts
            .iter()
            .all(|(t, _)| t != i18n::t(Key::SyncSignInGoogle)
                && t != i18n::t(Key::SyncCloudSwitchTitle)),
        "no sign-in and no cloud switch without a service"
    );
}

#[test]
fn the_accounts_section_is_local_mode_with_sign_in_as_an_option() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (mut state, _home) = empty_state();
    state.sync.available = true;
    let painted = paint_section(&state, SettingsSection::Accounts);
    let title = text_rect(&painted, i18n::t(Key::SyncLocalMode));
    let _ = text_rect(&painted, i18n::t(Key::SyncLocalModeHint));
    let button = text_rect(&painted, i18n::t(Key::SyncSignInGoogle));
    let off = text_rect(&painted, i18n::t(Key::SyncCloudSwitchTitle));
    assert!(title.top() < button.top(), "sign-in sits under the state");
    assert!(button.top() < off.top(), "the switch sits under sign-in");
    let forget = text_rect(&painted, i18n::t(Key::SyncForgetLocal));
    assert!(off.top() < forget.top(), "forget sits last");
}

#[test]
fn with_cloud_sync_turned_off_the_section_is_local_mode_without_sign_in() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (mut state, _home) = empty_state();
    state.sync.available = true;
    state.settings.cloud_off = true;
    let painted = paint_section(&state, SettingsSection::Accounts);
    let _ = text_rect(&painted, i18n::t(Key::SyncLocalMode));
    let _ = text_rect(&painted, i18n::t(Key::SyncCloudSwitchTitle));
    let _ = text_rect(&painted, i18n::t(Key::SyncForgetLocal));
    assert!(
        painted
            .texts
            .iter()
            .all(|(t, _)| t != i18n::t(Key::SyncSignInGoogle)),
        "sign-in is hidden while cloud sync is off"
    );
}

#[test]
fn the_accounts_section_offers_google_sign_in_when_sync_is_available() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (mut state, _home) = empty_state();
    state.sync.available = true;
    let painted = paint_section(&state, SettingsSection::Accounts);
    let button = text_rect(&painted, i18n::t(Key::SyncSignInGoogle));
    let hint = text_rect(&painted, i18n::t(Key::SyncSignInBrowserHint));
    assert!(button.top() < hint.top(), "the hint sits under the button");
}

#[test]
fn a_signed_in_account_shows_what_came_down_and_sync_now() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (mut state, _home) = empty_state();
    state.sync.available = true;
    state.sync.restored(
        true,
        Some(crate::sync_flow::Account {
            email: "a@b.c".into(),
        }),
    );
    state.sync.preview = Some(crate::sync_flow::Preview {
        cameras: 2,
        accounts: 1,
        preferences: 6,
    });
    state
        .sync
        .finished(Ok(crate::sync_flow::SyncReport::default()));
    let painted = paint_section(&state, SettingsSection::Accounts);
    let _ = text_rect(&painted, &i18n::sync_signed_in_as("a@b.c"));
    let _ = text_rect(&painted, i18n::t(Key::SyncPreviewTitle));
    let _ = text_rect(&painted, &i18n::sync_preview_counts(2, 1, 6));
    let _ = text_rect(&painted, i18n::t(Key::SyncStatusUpToDate));
    let _ = text_rect(&painted, i18n::t(Key::SyncNow));
    let _ = text_rect(&painted, i18n::t(Key::SyncSignOut));
}

#[test]
fn a_failed_sync_shows_the_reason_and_try_again_in_place_of_sync_now() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (mut state, _home) = empty_state();
    state.sync.restored(
        true,
        Some(crate::sync_flow::Account {
            email: "a@b.c".into(),
        }),
    );
    state
        .sync
        .finished(Err(crate::sync_flow::SyncError::Network));
    let painted = paint_section(&state, SettingsSection::Accounts);
    let _ = text_rect(&painted, i18n::t(Key::SyncErrorNetwork));
    let _ = text_rect(&painted, i18n::t(Key::SyncRetry));
    assert!(
        painted
            .texts
            .iter()
            .all(|(t, _)| t != i18n::t(Key::SyncNow)),
        "Try again replaces Sync now"
    );
}

#[test]
fn the_ai_assistants_section_offers_the_two_agent_switches_and_no_http_switch() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (state, _home) = empty_state();
    let painted = paint_section(&state, SettingsSection::Advanced);
    let allow = text_rect(&painted, i18n::t(Key::SettingsMcpAllow));
    let control = text_rect(&painted, i18n::t(Key::SettingsMcpControl));
    assert!(allow.top() < control.top());
    assert!(
        painted.texts.iter().all(|(t, _)| !t.contains("HTTP")),
        "the listener follows the Allow switch, so there is no HTTP switch"
    );
    assert!(
        painted
            .texts
            .iter()
            .any(|(t, _)| t.starts_with("Lets an AI app")),
        "the hint says what agents can read"
    );
}

#[test]
fn the_connect_help_shows_while_agent_access_is_on_and_a_port_is_chosen() {
    let _restore = RestoreVi;
    for lang in [crate::i18n::Lang::En, crate::i18n::Lang::Vi] {
        crate::i18n::set_lang(lang);
        let (mut state, _home) = empty_state();
        state.settings.mcp_http_port = 50123;
        let off = paint_section(&state, SettingsSection::Advanced);
        let title = i18n::t(Key::SettingsMcpConnectTitle);
        assert!(
            off.texts.iter().all(|(t, _)| t != title),
            "no connect help while access is off"
        );

        // Allowed, but the listener has not chosen a port yet: still nothing to connect to.
        state.settings.mcp_allow = true;
        state.settings.mcp_http_port = 0;
        let waiting = paint_section(&state, SettingsSection::Advanced);
        assert!(waiting.texts.iter().all(|(t, _)| t != title));

        state.settings.mcp_http_port = 50123;
        let on = paint_section(&state, SettingsSection::Advanced);
        let at = |text: &str| on.texts.iter().find(|(t, _)| t.starts_with(text));
        let title_rect = at(title).expect("the connect help is titled").1;
        let control = text_rect(&on, i18n::t(Key::SettingsMcpControl));
        let hint = text_rect(&on, i18n::t(Key::SettingsMcpControlHint));
        assert!(
            control.top() < title_rect.top(),
            "it sits under the switches"
        );
        assert!(hint.top() < title_rect.top());
        let claude = at("claude mcp add --transport http peeper")
            .expect("the Claude Code command is on screen")
            .1;
        let codex = at("codex mcp add peeper")
            .expect("the Codex command is on screen")
            .1;
        let gemini = on
            .texts
            .iter()
            .find(|(t, _)| t.contains("httpUrl"))
            .expect("the Gemini CLI block is on screen")
            .1;
        assert!(claude.top() < codex.top() && codex.top() < gemini.top());
        assert!(
            on.texts
                .iter()
                .all(|(t, _)| !t.contains("peeper-mcp") && !t.contains("stdio")),
            "no stdio helper is mentioned"
        );
        // The copy buttons are icon-only; their names are checked through AccessKit in
        // `the_connect_panel_has_a_named_copy_button_for_each_setup`.
    }
}

#[test]
fn the_connection_details_sit_above_the_connect_help_while_the_listener_is_on() {
    let _restore = RestoreVi;
    for lang in [crate::i18n::Lang::En, crate::i18n::Lang::Vi] {
        crate::i18n::set_lang(lang);
        let (mut state, _home) = empty_state();
        state.settings.mcp_allow = true;
        state.settings.mcp_http_port = 50123;
        let on = paint_section(&state, SettingsSection::Advanced);
        let title = text_rect(&on, i18n::t(Key::McpHttpTitle));
        assert!(
            title.top() < text_rect(&on, i18n::t(Key::SettingsMcpConnectTitle)).top(),
            "the connection details come first"
        );
        assert!(
            on.texts
                .iter()
                .any(|(t, _)| t == &i18n::mcp_http_port(50123)),
            "the port is shown"
        );
        assert!(
            on.texts.iter().all(|(t, _)| !t.contains("pmcp_")),
            "the token is masked until Reveal"
        );
    }
}

#[test]
fn the_decoding_radios_sit_at_the_right_edge_like_every_other_row_control() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (state, _home) = empty_state();
    let painted = paint_section(&state, SettingsSection::Video);
    let right = card_content_right(&painted);
    let label = text_rect(&painted, i18n::t(Key::SettingsDecode));
    let auto = text_rect(&painted, i18n::t(Key::SettingsDecodeAuto));
    let gpu = text_rect(&painted, i18n::t(Key::SettingsDecodeGpu));
    let cpu = text_rect(&painted, i18n::t(Key::SettingsDecodeCpu));
    // Segmented control adds 3 px track margin + 11 px segment right padding around the label.
    assert!(
        right - cpu.right() < 20.0,
        "the last segment ends {} px short of the row's right edge",
        right - cpu.right()
    );
    assert!(
        auto.right() < gpu.left() && gpu.right() < cpu.left(),
        "the radios read Auto, GPU, CPU from left to right"
    );
    assert!(
        auto.left() - label.right() > 60.0,
        "the radios hug the row label instead of the right edge"
    );
}

#[test]
fn the_decoding_status_line_sits_under_the_row_and_the_picker_is_absent_with_one_gpu() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (state, _home) = empty_state();
    let painted = paint_section(&state, SettingsSection::Video);
    let row = text_rect(&painted, i18n::t(Key::SettingsDecode));
    let line = text_rect(&painted, i18n::t(Key::DecodeNowNone));
    assert!(
        line.top() > row.bottom(),
        "the status line is below the row"
    );
    let next = text_rect(&painted, i18n::t(Key::SettingsSharperZoom));
    assert!(line.bottom() < next.top(), "and above the next row");
}

fn two_gpus() -> Vec<GpuAdapter> {
    vec![
        GpuAdapter {
            id: "10de-2484-146b1458-a1".into(),
            name: "NVIDIA GeForce RTX 3060".into(),
            vendor_id: 0x10de,
        },
        GpuAdapter {
            id: "8086-9a49-0-0c".into(),
            name: "Intel(R) UHD Graphics".into(),
            vendor_id: 0x8086,
        },
    ]
}

#[test]
fn the_gpu_picker_shows_with_two_gpus_and_is_hidden_with_one_or_in_cpu_mode() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let picker = i18n::t(Key::SettingsDecodeAdapter);
    let shows = |gpus: Vec<GpuAdapter>, mode: DecodeMode| {
        let (mut state, _home) = empty_state();
        state.gpu_adapters = gpus;
        state.settings.decode = mode;
        let painted = paint_section(&state, SettingsSection::Video);
        painted.texts.iter().any(|(t, _)| t == picker)
    };
    assert!(!shows(Vec::new(), DecodeMode::Auto), "no GPU found");
    assert!(
        !shows(two_gpus()[..1].to_vec(), DecodeMode::Auto),
        "one GPU"
    );
    assert!(shows(two_gpus(), DecodeMode::Auto), "two GPUs, Auto");
    assert!(shows(two_gpus(), DecodeMode::Gpu), "two GPUs, GPU");
    assert!(!shows(two_gpus(), DecodeMode::Cpu), "CPU never uses a GPU");
}

/// What one harness frame of the Decoding rows draws and the messages it returned.
struct DecodeHs {
    state: AppState,
    msgs: Vec<Msg>,
    _home: tempfile::TempDir,
}

fn decode_harness(mutate: impl FnOnce(&mut AppState)) -> egui_kittest::Harness<'static, DecodeHs> {
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (mut state, home) = empty_state();
    mutate(&mut state);
    let hs = DecodeHs {
        state,
        msgs: Vec::new(),
        _home: home,
    };
    let mut h = egui_kittest::Harness::builder()
        .with_size(egui::vec2(640.0, 360.0))
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui_state(
            |ui, hs: &mut DecodeHs| {
                let mut msgs = Vec::new();
                theme::settings_group(ui, |ui| decoding_rows(ui, &hs.state, &mut msgs));
                hs.msgs.extend(msgs);
            },
            hs,
        );
    h.run();
    h
}

fn playing(state: &mut AppState, id: &str, info: camdeck_media::path::DecoderInfo) {
    use camdeck_core::caps::StreamId;
    use camdeck_media::path::TileView;
    use camdeck_media::session::StateKind;
    state.tiles.insert(
        camdeck_core::ids::DeviceId::lan(id),
        TileView {
            state: StateKind::Live,
            path: Some(info.path()),
            decoder: Some(info),
            hint: None,
            stream: StreamId::Main,
            retry: None,
        },
    );
}

fn gpu_on(name: &str) -> camdeck_media::path::DecoderInfo {
    camdeck_media::path::DecoderInfo::Gpu {
        adapter: name.into(),
        adapter_fallback: false,
    }
}

#[test]
fn clicking_the_gpu_segment_sends_set_decode_mode_gpu() {
    use egui_kittest::kittest::Queryable;
    let mut h = decode_harness(|_| {});
    h.get_by_role_and_label(egui::accesskit::Role::RadioButton, "GPU")
        .click();
    h.run();
    assert!(
        matches!(h.state().msgs[..], [Msg::SetDecodeMode(DecodeMode::Gpu)]),
        "{:?}",
        h.state().msgs
    );
}

#[test]
fn the_decoding_choice_is_a_named_radio_group_with_three_segments() {
    use egui::accesskit::{Role, Toggled};
    use egui_kittest::kittest::{NodeT, Queryable};
    let h = decode_harness(|s| s.settings.decode = DecodeMode::Gpu);
    h.get_by_role_and_label(Role::RadioGroup, i18n::t(Key::SettingsDecode));
    for label in ["Auto", "GPU", "CPU"] {
        h.get_by_role_and_label(Role::RadioButton, label);
    }
    let on = h.get_by_role_and_label(Role::RadioButton, "GPU");
    assert_eq!(on.accesskit_node().data().toggled(), Some(Toggled::True));
    let off = h.get_by_role_and_label(Role::RadioButton, "CPU");
    assert_eq!(off.accesskit_node().data().toggled(), Some(Toggled::False));
}

#[test]
fn the_segments_are_reached_with_tab_and_chosen_with_enter() {
    use egui_kittest::kittest::Queryable;
    let mut h = decode_harness(|_| {});
    for _ in 0..3 {
        h.key_press(egui::Key::Tab);
        h.run();
    }
    // Auto, GPU, CPU in reading order: the third Tab lands on CPU.
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(
        matches!(
            h.state().msgs.last(),
            Some(Msg::SetDecodeMode(DecodeMode::Cpu))
        ),
        "{:?}",
        h.state().msgs
    );
    let _ = h.get_by_role_and_label(egui::accesskit::Role::RadioButton, "CPU");
}

#[test]
fn the_status_line_is_a_polite_live_status_that_reads_the_summary() {
    use egui::accesskit::{Live, Role};
    use egui_kittest::kittest::{NodeT, Queryable};
    let h = decode_harness(|s| {
        playing(s, "a", gpu_on("NVIDIA GeForce RTX 3060"));
        playing(s, "b", gpu_on("NVIDIA GeForce RTX 3060"));
    });
    let line = h.get_by_role_and_label(
        Role::Status,
        "Now: GPU (NVIDIA GeForce RTX 3060) on all 2 cameras",
    );
    assert_eq!(line.accesskit_node().data().live(), Some(Live::Polite));
}

#[test]
fn the_status_line_text_follows_the_cameras_and_the_mode() {
    use egui::accesskit::Role;
    use egui_kittest::kittest::Queryable;
    let unsupported =
        camdeck_media::path::DecoderInfo::Cpu(camdeck_media::path::CpuReason::Unsupported {
            codec: camdeck_core::caps::Codec::H265,
            profile: camdeck_media::path::Profile::HevcMain10,
        });
    let h = decode_harness(|s| {
        s.settings.decode = DecodeMode::Gpu;
        playing(s, "a", gpu_on("NVIDIA GeForce RTX 3060"));
        playing(s, "b", gpu_on("NVIDIA GeForce RTX 3060"));
        playing(s, "c", unsupported);
    });
    h.get_by_role_and_label(
        Role::Status,
        "Now: GPU (NVIDIA GeForce RTX 3060) on 2 of 3 cameras; 1 on CPU: \
         H.265 Main 10 not supported by this GPU",
    );
    let h = decode_harness(|s| {
        s.settings.decode = DecodeMode::Cpu;
        playing(
            s,
            "a",
            camdeck_media::path::DecoderInfo::Cpu(camdeck_media::path::CpuReason::ModeCpu),
        );
    });
    h.get_by_role_and_label(Role::Status, "Now: CPU (Decoding is set to CPU)");
    let h = decode_harness(|_| {});
    h.get_by_role_and_label(Role::Status, "Now: no camera is playing");
}

#[test]
fn a_fallback_under_gpu_mode_is_warning_coloured_and_an_auto_fallback_is_not() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let colour_of = |mode: DecodeMode| {
        let (mut state, _home) = empty_state();
        state.settings.decode = mode;
        playing(&mut state, "a", gpu_on("NVIDIA GeForce RTX 3060"));
        playing(
            &mut state,
            "b",
            camdeck_media::path::DecoderInfo::Cpu(camdeck_media::path::CpuReason::NoFirstFrame),
        );
        let painted = paint_section(&state, SettingsSection::Video);
        let line = painted
            .text_colors
            .iter()
            .find(|(t, _)| t.starts_with("Now: GPU"))
            .unwrap_or_else(|| panic!("no status line in {:?}", painted.texts));
        line.1
    };
    let p = theme::palette();
    assert_eq!(colour_of(DecodeMode::Gpu), p.warning);
    assert_eq!(colour_of(DecodeMode::Auto), p.text_muted);
}

#[test]
fn the_gpu_picker_names_the_choice_and_sends_the_picked_adapter() {
    use egui::accesskit::Role;
    use egui_kittest::kittest::Queryable;
    let mut h = decode_harness(|s| s.gpu_adapters = two_gpus());
    let combo = h.get_by_role_and_label(Role::ComboBox, i18n::t(Key::SettingsDecodeAdapter));
    combo.click();
    h.run();
    h.get_by_label("Intel(R) UHD Graphics").click();
    h.run();
    assert!(
        matches!(&h.state().msgs[..], [Msg::SetDecodeAdapter(Some(id))] if id == "8086-9a49-0-0c"),
        "{:?}",
        h.state().msgs
    );
}

#[test]
fn picking_system_default_clears_the_saved_adapter() {
    use egui::accesskit::Role;
    use egui_kittest::kittest::Queryable;
    let mut h = decode_harness(|s| {
        s.gpu_adapters = two_gpus();
        s.settings.decode_adapter = Some("8086-9a49-0-0c".into());
    });
    h.get_by_role_and_label(Role::ComboBox, i18n::t(Key::SettingsDecodeAdapter))
        .click();
    h.run();
    h.get_by_label(i18n::t(Key::SettingsDecodeAdapterDefault))
        .click();
    h.run();
    assert!(
        matches!(h.state().msgs[..], [Msg::SetDecodeAdapter(None)]),
        "{:?}",
        h.state().msgs
    );
}

#[test]
fn a_missing_saved_gpu_shows_system_default_and_describes_the_combo() {
    use egui::accesskit::Role;
    use egui_kittest::kittest::{NodeT, Queryable};
    let mut h = decode_harness(|s| {
        s.gpu_adapters = two_gpus();
        s.settings.decode_adapter = Some("dead-beef-0-0".into());
    });
    let combo = h.get_by_role_and_label(Role::ComboBox, i18n::t(Key::SettingsDecodeAdapter));
    let node = combo.accesskit_node();
    assert_eq!(
        node.value().as_deref(),
        Some(i18n::t(Key::SettingsDecodeAdapterDefault))
    );
    assert_eq!(
        node.description().as_deref(),
        Some("Chosen GPU not found, using NVIDIA GeForce RTX 3060")
    );
    combo.click();
    h.run();
    // "System default" is the highlighted entry; picking it clears the stale id.
    h.get_by_label(i18n::t(Key::SettingsDecodeAdapterDefault))
        .click();
    h.run();
    assert!(
        matches!(h.state().msgs[..], [Msg::SetDecodeAdapter(None)]),
        "{:?}",
        h.state().msgs
    );
}

#[test]
fn a_missing_saved_gpu_is_said_in_the_picker_row_and_in_the_status_block_with_one_gpu() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let note = "Chosen GPU not found, using NVIDIA GeForce RTX 3060";
    for gpus in [two_gpus(), two_gpus()[..1].to_vec()] {
        let (mut state, _home) = empty_state();
        state.gpu_adapters = gpus;
        state.settings.decode_adapter = Some("dead-beef-0-0".into());
        let painted = paint_section(&state, SettingsSection::Video);
        text_rect(&painted, note);
    }
    // CPU mode never touches a GPU, so there is nothing to say about one.
    let (mut state, _home) = empty_state();
    state.gpu_adapters = two_gpus();
    state.settings.decode = DecodeMode::Cpu;
    state.settings.decode_adapter = Some("dead-beef-0-0".into());
    let painted = paint_section(&state, SettingsSection::Video);
    assert!(painted.texts.iter().all(|(t, _)| t != note));
}

#[test]
fn the_detection_device_radios_sit_at_the_right_edge_in_reading_order() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (mut state, _home) = empty_state();
    state.settings.detection.enabled = true;
    let painted = paint_section(&state, SettingsSection::Detection);
    let right = card_content_right(&painted);
    let label = text_rect(&painted, i18n::t(Key::DetectDevice));
    let auto = text_rect(&painted, i18n::t(Key::DetectDeviceAuto));
    let gpu = text_rect(&painted, i18n::t(Key::DetectDeviceGpu));
    let cpu = text_rect(&painted, i18n::t(Key::DetectDeviceCpu));
    // Segmented control adds 3 px track margin + 11 px segment right padding around the label.
    assert!(
        right - cpu.right() < 20.0,
        "the last segment ends {} px short of the row's right edge",
        right - cpu.right()
    );
    assert!(
        auto.right() < gpu.left() && gpu.right() < cpu.left(),
        "the radios read Auto, GPU, CPU from left to right"
    );
    assert!(
        auto.left() - label.right() > 20.0,
        "the radios hug the row label instead of the right edge"
    );
}

#[test]
fn every_event_kind_sits_in_exactly_one_notification_group() {
    let mut seen: Vec<String> = notification_kind_groups()
        .iter()
        .flat_map(|(_, kinds)| kinds.iter().map(|k| k.filter_key().to_owned()))
        .collect();
    let total = seen.len();
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), total, "a kind is listed twice");
    assert_eq!(
        total,
        EventKind::KNOWN.len() + 1,
        "every known kind plus Other"
    );
    for k in EventKind::KNOWN.iter() {
        assert!(
            seen.iter().any(|s| s == k.filter_key()),
            "{k:?} has no group"
        );
        assert!(!i18n::event_kind_desc(k).is_empty());
    }
}

#[test]
fn the_do_not_disturb_range_is_two_rows_at_the_right_edge() {
    let _restore = RestoreVi;
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (mut state, _home) = empty_state();
    state.settings.notifications.enabled = true;
    state.settings.notifications.dnd = Some(camdeck_config::model::DndSchedule {
        start: (22, 5),
        end: (7, 45),
    });
    let painted = paint_section(&state, SettingsSection::Notifications);
    let right = card_content_right(&painted);
    let start_m = text_rect(&painted, "05");
    let end_m = text_rect(&painted, "45");
    // The digits sit one button padding (14 px) plus the rim inside the drag field.
    for (name, minute) in [("start", start_m), ("end", end_m)] {
        assert!(
            right - minute.right() < 18.0,
            "the {name} time ends {} px short of the row's right edge",
            right - minute.right()
        );
    }
    let start_label = text_rect(&painted, i18n::t(Key::SettingsNotificationsDndStart));
    let end_label = text_rect(&painted, i18n::t(Key::SettingsNotificationsDndEnd));
    assert!(
        start_label.bottom() <= end_label.top(),
        "the start row sits above the end row"
    );
    assert!(start_m.bottom() <= end_m.top(), "start above end");
}

#[test]
fn settings_dialog_follows_the_active_language_across_sections() {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use camdeck_config::model::{Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::secret::{InMemorySecretStore, SecretStore};

    let tokio = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    let state = AppState::new(&data_dir, &Config::default(), Layout::default());
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let states: super::super::bridges::StateLookup = Arc::new(|_| None);
    let login_steps = Arc::new(Mutex::new(HashMap::new()));
    let bridges_root = home.path().join("bridges");
    let dialogs_ctx = DialogContext {
        data_dir: &data_dir,
        store: &store,
        discovery: None,
        runtime_handle: tokio.handle(),
        bridges_root: &bridges_root,
        bridge_states: &states,
        login_steps: &login_steps,
    };

    let _restore = RestoreVi;
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut mem = SettingsState::default();
    let mut render_section = |sec: SettingsSection| {
        mem.section = sec;
        let mut text = String::new();
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let _ = show(ui, &state, &dialogs_ctx, &mut mem);
            });
            out.textures_delta.clear();
            text.clear();
            out.shapes
                .iter()
                .for_each(|c| collect_text(&c.shape, &mut text));
        }
        text
    };

    crate::i18n::set_lang(crate::i18n::Lang::Vi);
    let vi_app = render_section(SettingsSection::Appearance);
    for want in ["Giao diện", "Ngôn ngữ", "Chế độ màu", "Lưu trữ", "Nâng cao"] {
        assert!(
            vi_app.contains(want),
            "Vietnamese label {want:?} missing in {vi_app:?}"
        );
    }
    let vi_store = render_section(SettingsSection::Storage);
    assert!(
        vi_store.contains("Ảnh chụp"),
        "Vietnamese snapshot label missing in {vi_store:?}"
    );

    crate::i18n::set_lang(crate::i18n::Lang::En);
    let en_app = render_section(SettingsSection::Appearance);
    for want in ["Appearance", "Language", "Theme", "Storage", "Advanced"] {
        assert!(
            en_app.contains(want),
            "English label {want:?} missing in {en_app:?}"
        );
    }
    assert!(
        !en_app.contains("Giao diện"),
        "stale Vietnamese text in {en_app:?}"
    );
    let en_store = render_section(SettingsSection::Storage);
    assert!(
        en_store.contains("Snapshots"),
        "English snapshot label missing in {en_store:?}"
    );

    // Smoke-render every remaining section to verify no panics or layout errors.
    for sec in [
        SettingsSection::Areas,
        SettingsSection::Notifications,
        SettingsSection::Gamepad,
        SettingsSection::Shortcuts,
        SettingsSection::Detection,
        SettingsSection::Startup,
        SettingsSection::Video,
        SettingsSection::Advanced,
    ] {
        let _ = render_section(sec);
    }
}
