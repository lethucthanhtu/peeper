//! Headless egui UI tests driven through the AccessKit tree via `egui_kittest`.
//!
//! Each test renders real `camdeck_app::ui` screens without a window or GPU, queries widgets by
//! AccessKit role and accessible name (`kittest::Queryable`), drives clicks / focus / keyboard /
//! text input, and asserts both application state and updated accessibility tree state.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use camdeck_app::detection_area::{AreaMsg, EditorPhase};
use camdeck_app::gl_upload::TileTextures;
use camdeck_app::i18n::{self, Key, Lang};
use camdeck_app::preset_schedule::ScheduleEditorState;
use camdeck_app::state::{AppState, Msg, PtzCmd, update};
use camdeck_app::ui::detection_area::AreaOffer;
use camdeck_app::ui::modal::PopupManager;
use camdeck_app::ui::settings::{SettingsSection, SettingsState};
use camdeck_app::ui::theme::{self, ThemeMode};
use camdeck_app::ui::{DialogContext, TileSource};
use camdeck_config::model::{CameraConfig, Config, Layout, Weekday};
use camdeck_config::paths::DataDir;
use camdeck_core::area::{DetectionArea, DetectionZone};
use camdeck_core::caps::Capabilities;
use camdeck_core::frame::{DecodedFrame, TileSize};
use camdeck_core::ids::{DeviceId, PresetId, PresetKey, ProviderId};
use camdeck_core::secret::{InMemorySecretStore, SecretStore};
use camdeck_core::traits::Preset;
use camdeck_media::path::TileView;
use eframe::egui::accesskit::{Role, Toggled};
use eframe::egui::{self, Key as EguiKey};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

/// Language and theme are process-global, and `cargo test` runs the tests of this file on
/// parallel threads, so a test holds this lock for as long as it relies on them.
static GLOBALS: Mutex<()> = Mutex::new(());

/// Holds [`GLOBALS`] for one test and restores the process-global language and theme on drop,
/// before the lock is released, so tests stay isolated even under `cargo test`.
struct RestoreGlobals {
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl Drop for RestoreGlobals {
    fn drop(&mut self) {
        i18n::set_lang(Lang::Vi);
        theme::set_mode(ThemeMode::Dark);
    }
}

/// The app's startup order (`main.rs`): fonts first (registers the Semibold family that
/// `theme::font_semibold` names, else egui panics), then the styles.
fn install_app_look(ctx: &egui::Context) {
    i18n::install_fonts(ctx);
    theme::install(ctx);
}

fn setup_english_dark() -> RestoreGlobals {
    // A test that panicked still restored the globals on unwind, so a poisoned lock is safe.
    let lock = GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_lang(Lang::En);
    theme::set_mode(ThemeMode::Dark);
    RestoreGlobals { _lock: lock }
}

#[test]
fn a_test_holds_the_globals_lock_until_it_has_restored_them() {
    let restore = setup_english_dark();
    assert!(matches!(
        GLOBALS.try_lock(),
        Err(std::sync::TryLockError::WouldBlock)
    ));
    drop(restore);
    // Released, and the language is back to the default before anyone else can take it.
    let _held = GLOBALS.try_lock().expect("released on drop");
    assert_eq!(i18n::current(), Lang::Vi);
}

/// A folder path that the settings accept: absolute and on a drive that is neither C: nor
/// `%SystemDrive%`. The check is pure path logic and nothing is created there, so the drive
/// does not need to exist on the test machine.
fn accepted_folder(name: &str) -> String {
    let system = std::env::var("SystemDrive")
        .ok()
        .and_then(|v| v.bytes().next())
        .map(|b| b.to_ascii_uppercase());
    // At most one of D: and E: is the system drive.
    let drive = if system == Some(b'D') { b'E' } else { b'D' };
    format!(r"{}:\{name}", drive as char)
}

#[test]
fn the_accepted_test_folder_is_never_on_the_system_drive() {
    let path = accepted_folder("CustomSnaps");
    assert!(
        camdeck_app::ui::settings::accept_dir(Path::new(&path)).is_ok(),
        "{path}"
    );
}

fn test_data_dir(root: &Path) -> DataDir {
    DataDir::resolve(Some(root.join("data").into()), root)
}

fn sample_camera(id: &DeviceId, name: &str) -> CameraConfig {
    CameraConfig::new(
        id.clone(),
        name,
        ProviderId::lan(),
        PresetKey::new("ezviz-h8c"),
        "192.0.2.10",
    )
}

fn state_with_camera(root: &Path) -> (AppState, DeviceId) {
    let id = DeviceId::lan("cam1");
    let mut cfg = Config::default();
    cfg.camera.push(sample_camera(&id, "Front Gate"));
    let mut state = AppState::new(&test_data_dir(root), &cfg, Layout::default());
    let _ = update(
        &mut state,
        Msg::PresetsLoaded(
            id.clone(),
            vec![
                Preset {
                    id: PresetId::new("1"),
                    name: "Driveway".into(),
                },
                Preset {
                    id: PresetId::new("2"),
                    name: "Porch".into(),
                },
            ],
        ),
    );
    (state, id)
}

struct EditableAreaTiles;

impl TileSource for EditableAreaTiles {
    fn view(&self, _id: &DeviceId) -> Option<TileView> {
        None
    }

    fn take_frame(&self, _id: &DeviceId) -> Option<DecodedFrame> {
        None
    }

    fn set_visible(&self, _id: &DeviceId, _visible: bool) {}

    fn set_target(&self, _id: &DeviceId, _size: TileSize) {}

    fn capabilities(&self, _id: &DeviceId) -> Option<Capabilities> {
        None
    }

    fn detection_area(&self, _id: &DeviceId) -> Option<AreaOffer> {
        Some(AreaOffer::Editable)
    }
}

#[test]
fn preset_schedule_row_controls_work_via_accesskit() {
    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let (state, id) = state_with_camera(home.path());

    struct ScheduleHarnessState {
        state: AppState,
        device: DeviceId,
        mem: ScheduleEditorState,
        emitted: Vec<Msg>,
    }

    let mut mem = ScheduleEditorState::default();
    mem.load(id.clone(), &state.preset_schedule_for(&id));
    mem.add_row();
    assert_eq!(mem.rows.len(), 1);
    assert!(mem.rows[0].enabled);

    let initial = ScheduleHarnessState {
        state,
        device: id.clone(),
        mem,
        emitted: Vec::new(),
    };

    let mut harness = Harness::builder()
        .with_size(egui::vec2(820.0, 520.0))
        .with_context_setup(install_app_look)
        // `preset_schedule::show_body` schedules a 30 s clock refresh each frame; step explicitly.
        .build_ui_state(
            |ui, hs: &mut ScheduleHarnessState| {
                let msgs = camdeck_app::ui::preset_schedule::show_body(
                    ui,
                    &hs.state,
                    &hs.device,
                    &mut hs.mem,
                    Some((Weekday::Mon, 8 * 60)),
                );
                hs.emitted.extend(msgs);
            },
            initial,
        );
    harness.run_steps(2);
    harness.check_accessibility();

    // 1. Toggle the row's enabled switch by AccessKit role + label.
    let row_switch_label = i18n::t(Key::PresetScheduleRowEnabled);
    {
        let switch = harness.get_by_role_and_label(Role::Switch, row_switch_label);
        assert_eq!(switch.accesskit_node().toggled(), Some(Toggled::True));
        switch.click();
    }
    harness.run_steps(2);
    assert!(!harness.state().mem.rows[0].enabled);
    assert_eq!(
        harness
            .get_by_role_and_label(Role::Switch, row_switch_label)
            .accesskit_node()
            .toggled(),
        Some(Toggled::False)
    );

    // 2. Toggle a weekday chip by full weekday accessible name.
    let was_mon = harness.state().mem.rows[0].days[0];
    harness
        .get_by_role_and_label(Role::Button, i18n::weekday_full(Weekday::Mon))
        .click();
    harness.run_steps(2);
    assert_eq!(harness.state().mem.rows[0].days[0], !was_mon);

    // 3. Edit the schedule time field via AccessKit text input.
    {
        let time_input = harness.get_by_role(Role::TextInput);
        time_input.focus();
        time_input.set_text_value_accesskit("09:30");
    }
    harness.run_steps(2);
    assert_eq!(harness.state().mem.rows[0].time_text, "09:30");
    assert!(harness.state().mem.rows[0].parsed_time().is_some());

    // 4. Click "Run now" and verify a PTZ Goto message is emitted for preset #1.
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::PresetScheduleRunNow))
        .click();
    harness.run_steps(2);
    assert!(
        harness
            .state()
            .emitted
            .iter()
            .any(|m| matches!(m, Msg::Ptz(dev, PtzCmd::Goto(p)) if dev == &id && p == &PresetId::new("1"))),
        "expected Ptz Goto #1 in {:?}",
        harness.state().emitted
    );

    // 5. Click "Add schedule" to add a second row, then remove one via "Remove".
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::PresetScheduleAdd))
        .click();
    harness.run_steps(2);
    assert_eq!(harness.state().mem.rows.len(), 2);

    let remove_buttons: Vec<_> = harness
        .get_all_by_role_and_label(Role::Button, i18n::t(Key::PresetScheduleRemove))
        .collect();
    assert_eq!(remove_buttons.len(), 2);
    remove_buttons[0].click();
    harness.run_steps(2);
    assert_eq!(harness.state().mem.rows.len(), 1);
}

#[test]
fn detection_area_editor_keyboard_path_works_via_accesskit() {
    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let (mut state, id) = state_with_camera(home.path());
    let area = DetectionArea::new(DetectionZone::Motion, 3, 4).expect("3x4 area");
    let _ = update(&mut state, Msg::Area(AreaMsg::Edit(id.clone())));
    let _ = update(&mut state, Msg::Area(AreaMsg::Read(id.clone(), Ok(area))));

    struct AreaHarnessState {
        state: AppState,
        popups: PopupManager,
        tiles: EditableAreaTiles,
        textures: TileTextures,
    }

    let initial = AreaHarnessState {
        state,
        popups: PopupManager::default(),
        tiles: EditableAreaTiles,
        textures: TileTextures::default(),
    };

    let mut harness = Harness::builder()
        .with_size(egui::vec2(720.0, 620.0))
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut AreaHarnessState| {
                let msgs = camdeck_app::ui::detection_area::show(
                    ui.ctx(),
                    &mut hs.popups,
                    &hs.state,
                    &hs.tiles,
                    &hs.textures,
                );
                for msg in msgs {
                    let _ = update(&mut hs.state, msg);
                }
            },
            initial,
        );
    harness.run();

    // Locate the grid canvas by its AccessKit CheckBox role and verify initial label/state.
    {
        let grid = harness.get_by_role(Role::CheckBox);
        assert_eq!(
            grid.accesskit_node().label().as_deref(),
            Some("Detection area grid. 0 of 12 cells marked. Row 1, column 1")
        );
        assert_eq!(grid.accesskit_node().toggled(), Some(Toggled::False));
        grid.focus();
    }
    harness.run();

    // Move to row 2, column 2 with arrows and toggle the cell with Space.
    harness.key_press(EguiKey::ArrowRight);
    harness.key_press(EguiKey::ArrowDown);
    harness.key_press(EguiKey::Space);
    harness.run();

    let draft = harness
        .state()
        .state
        .area
        .editor()
        .expect("editor open")
        .draft
        .as_ref()
        .expect("draft loaded");
    assert_eq!(draft.active_count(), 1);
    assert!(draft.get(1, 1));
    {
        let grid = harness.get_by_role(Role::CheckBox);
        assert_eq!(
            grid.accesskit_node().label().as_deref(),
            Some("Detection area grid. 1 of 12 cells marked. Row 2, column 2")
        );
        assert_eq!(grid.accesskit_node().toggled(), Some(Toggled::True));
    }

    // Press A to select all cells.
    harness.key_press(EguiKey::A);
    harness.run();
    assert_eq!(
        harness
            .state()
            .state
            .area
            .editor()
            .expect("editor open")
            .draft
            .as_ref()
            .expect("draft")
            .active_count(),
        12
    );

    // Click Clear, then Select all, then Save via AccessKit button names.
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::AreaClear))
        .click();
    harness.run();
    assert_eq!(
        harness
            .state()
            .state
            .area
            .editor()
            .expect("editor open")
            .draft
            .as_ref()
            .expect("draft")
            .active_count(),
        0
    );

    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::AreaSelectAll))
        .click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::Save))
        .click();
    harness.run();
    assert!(matches!(
        harness
            .state()
            .state
            .area
            .editor()
            .expect("editor open")
            .phase,
        EditorPhase::Saving(_)
    ));
}

#[test]
fn settings_toggles_tabs_and_folder_input_work_via_accesskit() {
    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = test_data_dir(home.path());
    let state = AppState::new(&data_dir, &Config::default(), Layout::default());
    let tokio_rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let states: camdeck_app::ui::bridges::StateLookup = Arc::new(|_| None);
    let login_steps = Arc::new(Mutex::new(HashMap::new()));
    let bridges_root = home.path().join("bridges");

    struct SettingsHarnessState {
        state: AppState,
        mem: SettingsState,
    }

    let initial = SettingsHarnessState {
        state,
        mem: SettingsState::default(),
    };
    assert!(!initial.state.settings.popups_on_top);
    assert!(!initial.state.settings.system_title_bar);

    let mut harness = Harness::builder()
        .with_size(egui::vec2(720.0, 560.0))
        // Headless `egui::Context` only ships Ubuntu-Light (no `eframe` system_fonts),
        // which lacks Vietnamese diacritics such as `"Tiếng Việt"` in Appearance.
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut SettingsHarnessState| {
                let dialogs = DialogContext {
                    data_dir: &data_dir,
                    store: &store,
                    discovery: None,
                    runtime_handle: tokio_rt.handle(),
                    bridges_root: &bridges_root,
                    bridge_states: &states,
                    login_steps: &login_steps,
                };
                let msgs =
                    camdeck_app::ui::settings::show_body(ui, &hs.state, &dialogs, &mut hs.mem);
                for msg in msgs {
                    let _ = update(&mut hs.state, msg);
                }
            },
            initial,
        );
    harness.run();

    // 1. Toggle "Keep floating windows on top" switch in Appearance.
    let on_top_label = i18n::t(Key::SettingsPopupsOnTop);
    {
        let toggle = harness.get_by_role_and_label(Role::Switch, on_top_label);
        assert_eq!(toggle.accesskit_node().toggled(), Some(Toggled::False));
        toggle.click();
    }
    harness.run();
    assert!(harness.state().state.settings.popups_on_top);
    assert_eq!(
        harness
            .get_by_role_and_label(Role::Switch, on_top_label)
            .accesskit_node()
            .toggled(),
        Some(Toggled::True)
    );

    // 2. Toggle "Use system title bar" switch.
    let title_bar_label = i18n::t(Key::SettingsSystemTitleBar);
    harness
        .get_by_role_and_label(Role::Switch, title_bar_label)
        .click();
    harness.run();
    assert!(harness.state().state.settings.system_title_bar);

    // 3. Switch to the Storage section via its navigation rail Tab.
    let storage_label = i18n::t(Key::SettingsStorage);
    harness
        .get_by_role_and_label(Role::Tab, storage_label)
        .click();
    harness.run();
    assert_eq!(harness.state().mem.section, SettingsSection::Storage);
    assert_eq!(
        harness
            .get_by_role_and_label(Role::Tab, storage_label)
            .accesskit_node()
            .toggled(),
        Some(Toggled::True)
    );

    // 4. Edit the snapshots folder field via its labelled TextInput and click Apply.
    let custom_snaps = accepted_folder("CustomSnaps");
    let snaps_label = i18n::t(Key::SettingsSnapshotsDir);
    {
        let input = harness.get_by_role_and_label(Role::TextInput, snaps_label);
        input.focus();
        input.set_text_value_accesskit(&custom_snaps);
    }
    harness.run();
    let apply_buttons: Vec<_> = harness
        .get_all_by_role_and_label(Role::Button, i18n::t(Key::Apply))
        .collect();
    assert!(!apply_buttons.is_empty());
    apply_buttons[0].click();
    harness.run();
    assert_eq!(
        harness.state().state.settings.snapshot_dir,
        Some(PathBuf::from(&custom_snaps))
    );

    // 5. Reset snapshots folder back to default.
    let reset_buttons: Vec<_> = harness
        .get_all_by_role_and_label(Role::Button, i18n::t(Key::ResetDefault))
        .collect();
    reset_buttons[0].click();
    harness.run();
    assert_eq!(harness.state().state.settings.snapshot_dir, None);

    // 6. Entering a path on C: is rejected with an accessible error message and leaves state
    // unchanged. C: is rejected on every machine (whatever `%SystemDrive%` says), and the check
    // never touches the disk, so this literal needs no particular drive layout.
    {
        let input = harness.get_by_role_and_label(Role::TextInput, snaps_label);
        input.focus();
        input.set_text_value_accesskit(r"C:\ForbiddenSnaps");
    }
    harness.run();
    let apply_buttons: Vec<_> = harness
        .get_all_by_role_and_label(Role::Button, i18n::t(Key::Apply))
        .collect();
    apply_buttons[0].click();
    harness.run();
    assert_eq!(harness.state().state.settings.snapshot_dir, None);
    let _ = harness.get_by_label(i18n::t(Key::DirRejectedSystemDrive));
}

/// Settings > Shortcuts by screen reader and keyboard: press-to-bind, a reserved key, the inline
/// "used by" conflict with Cancel and Replace, then reset one and reset all.
#[test]
fn shortcuts_bind_and_resolve_a_conflict_via_accesskit() {
    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = test_data_dir(home.path());
    let state = AppState::new(&data_dir, &Config::default(), Layout::default());
    let tokio_rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let states: camdeck_app::ui::bridges::StateLookup = Arc::new(|_| None);
    let login_steps = Arc::new(Mutex::new(HashMap::new()));
    let bridges_root = home.path().join("bridges");

    struct Hs {
        state: AppState,
        mem: SettingsState,
    }
    let mut harness = Harness::builder()
        .with_size(egui::vec2(720.0, 560.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut Hs| {
                let dialogs = DialogContext {
                    data_dir: &data_dir,
                    store: &store,
                    discovery: None,
                    runtime_handle: tokio_rt.handle(),
                    bridges_root: &bridges_root,
                    bridge_states: &states,
                    login_steps: &login_steps,
                };
                let msgs =
                    camdeck_app::ui::settings::show_body(ui, &hs.state, &dialogs, &mut hs.mem);
                for msg in msgs {
                    let _ = update(&mut hs.state, msg);
                }
            },
            Hs {
                state,
                mem: SettingsState::default(),
            },
        );
    harness.run();
    harness
        .get_by_role_and_label(Role::Tab, i18n::t(Key::SettingsShortcuts))
        .click();
    harness.run();
    assert_eq!(harness.state().mem.section, SettingsSection::Shortcuts);
    let saved = |h: &Harness<'_, Hs>, id: &str| {
        h.state().state.settings.shortcuts.bindings.get(id).cloned()
    };
    let record = i18n::t(Key::ActRecord);
    let snapshot = i18n::t(Key::ActSnapshot);
    let change =
        |name: &str, keys: &str| format!("{}: {name} ({keys})", i18n::t(Key::ShortcutChange));

    // 1. Change Record, press Ctrl+R: bound and saved.
    harness
        .get_by_role_and_label(Role::Button, &change(record, "R"))
        .click_accesskit();
    harness.run();
    let _ = harness.get_by_label(&i18n::shortcut_press(record));
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::R);
    harness.run();
    assert_eq!(
        saved(&harness, "camera.record"),
        Some(vec!["Ctrl+R".to_string()])
    );

    // 2. A reserved key is refused and the capture goes on; Esc cancels it.
    harness
        .get_by_role_and_label(Role::Button, &change(record, "Ctrl+R"))
        .click_accesskit();
    harness.run();
    harness.key_press(egui::Key::Tab);
    harness.run();
    let _ = harness.get_by_label(&i18n::shortcut_reserved("Tab"));
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(
        harness
            .query_by_label(&i18n::shortcut_press(record))
            .is_none()
    );
    assert_eq!(
        saved(&harness, "camera.record"),
        Some(vec!["Ctrl+R".to_string()])
    );

    // 3. S belongs to Snapshot: the note names it; Cancel keeps both as they were.
    let used_by = i18n::shortcut_used_by("S", snapshot);
    harness
        .get_by_role_and_label(Role::Button, &change(record, "Ctrl+R"))
        .click_accesskit();
    harness.run();
    harness.key_press(egui::Key::S);
    harness.run();
    let _ = harness.get_by_label(&used_by);
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::Cancel))
        .click_accesskit();
    harness.run();
    assert!(harness.query_by_label(&used_by).is_none());
    assert_eq!(saved(&harness, "camera.snapshot"), None);

    // 4. Again, and Replace: Record takes S, Snapshot is left unbound.
    harness
        .get_by_role_and_label(Role::Button, &change(record, "Ctrl+R"))
        .click_accesskit();
    harness.run();
    harness.key_press(egui::Key::S);
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::ShortcutReplace))
        .click_accesskit();
    harness.run();
    assert_eq!(
        saved(&harness, "camera.record"),
        Some(vec!["S".to_string()])
    );
    assert_eq!(saved(&harness, "camera.snapshot"), Some(Vec::new()));
    let _ = harness.get_by_role_and_label(
        Role::Button,
        &change(snapshot, i18n::t(Key::ShortcutUnbound)),
    );

    // 5. Reset Snapshot takes S back; Reset all clears every override.
    harness
        .get_by_role_and_label(
            Role::Button,
            &format!("{}: {snapshot}", i18n::t(Key::ResetDefault)),
        )
        .click_accesskit();
    harness.run();
    assert_eq!(saved(&harness, "camera.snapshot"), None);
    assert_eq!(saved(&harness, "camera.record"), Some(Vec::new()));
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::ShortcutResetAll))
        .click_accesskit();
    harness.run();
    assert!(harness.state().state.settings.shortcuts.bindings.is_empty());
}

/// The owner's report (2026-12-06): saving a preset area always kept the last two rows
/// selected. A preset without an area opens as a full 22 x 18 grid, and in a dialog about as
/// tall as the owner's the bottom rows sat below the fold, under the footer, so they could not
/// be seen or unmarked. The whole grid must fit above the footer.
#[test]
fn detection_area_editor_shows_the_whole_grid_above_the_footer() {
    let _restore = setup_english_dark();
    i18n::set_lang(Lang::Vi);
    let home = tempfile::tempdir().expect("tempdir");
    let (mut state, id) = state_with_camera(home.path());
    let _ = update(
        &mut state,
        Msg::Area(AreaMsg::EditPreset {
            id: id.clone(),
            preset: PresetId::new("1"),
            saved: None,
        }),
    );
    assert_eq!(
        state
            .area
            .editor()
            .and_then(|e| e.draft.as_ref())
            .map(|a| (a.rows(), a.cols())),
        Some((18, 22))
    );

    struct AreaHarnessState {
        state: AppState,
        popups: PopupManager,
        tiles: EditableAreaTiles,
        textures: TileTextures,
    }

    for size in [
        egui::vec2(720.0, 620.0),
        egui::vec2(1280.0, 720.0),
        egui::vec2(640.0, 480.0),
    ] {
        let initial = AreaHarnessState {
            state: state.clone(),
            popups: PopupManager::default(),
            tiles: EditableAreaTiles,
            textures: TileTextures::default(),
        };
        let mut harness = Harness::builder()
            .with_size(size)
            .with_context_setup(install_app_look)
            .build_ui_state(
                |ui, hs: &mut AreaHarnessState| {
                    let msgs = camdeck_app::ui::detection_area::show(
                        ui.ctx(),
                        &mut hs.popups,
                        &hs.state,
                        &hs.tiles,
                        &hs.textures,
                    );
                    for msg in msgs {
                        let _ = update(&mut hs.state, msg);
                    }
                },
                initial,
            );
        harness.run();
        let grid = harness.get_by_role(Role::CheckBox).rect();
        let save = harness
            .get_by_role_and_label(Role::Button, i18n::t(Key::Save))
            .rect();
        assert!(
            grid.bottom() <= save.top(),
            "at {size:?} the grid ends at {} but the footer starts at {}",
            grid.bottom(),
            save.top()
        );
    }
}

#[test]
fn tile_more_menu_actions_are_full_width_menu_rows() {
    use camdeck_app::ui::audio::{self, MoreMenu, TileAudio};
    use camdeck_app::ui::{menu, theme::size};

    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let (state, id) = state_with_camera(home.path());
    let more = MoreMenu {
        device: true,
        preset_schedule: true,
        ..MoreMenu::audio(TileAudio::None)
    };

    let mut open = false;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(820.0, 520.0))
        .with_context_setup(install_app_look)
        .build_ui(move |ui| {
            let (_, now) = audio::show_sized(ui, &state, &id, &more, size::ICON_BUTTON, open);
            open = now;
        });
    harness.run();
    harness.get_by_label(i18n::tile_more()).click();
    harness.run();

    assert_eq!(
        harness.query_all_by_role(Role::TextInput).count(),
        0,
        "no menu row is a text field"
    );
    let row = |label: &str| {
        let node = harness
            .query_by_role_and_label(Role::MenuItem, label)
            .unwrap_or_else(|| panic!("menu row {label:?} is a menu item"));
        node.rect()
    };
    let schedule = row(i18n::t(Key::PresetScheduleTitle));
    let device = row(i18n::t(Key::DeviceSheet));
    for r in [schedule, device] {
        assert!(
            r.width() >= menu::WIDTH - 0.5,
            "a menu row fills the menu width: {r:?}"
        );
        assert!(
            (r.height() - size::MENU_ITEM_H).abs() < 0.5,
            "a menu row has the menu row height: {r:?}"
        );
    }
    assert!(
        schedule.intersect(device).area() <= 0.0 || schedule.bottom() <= device.top(),
        "menu rows do not overlap: {schedule:?} {device:?}"
    );
    assert!(
        (schedule.left() - device.left()).abs() < 0.5,
        "rows share one left edge"
    );
}

#[test]
fn pick_list_rows_and_action_rows_are_both_menu_items() {
    use camdeck_app::ui::icons::Icon;
    use camdeck_app::ui::menu;

    let _restore = setup_english_dark();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(320.0, 200.0))
        .with_context_setup(install_app_look)
        .build_ui(|ui| {
            let _ = menu::item(ui, "Front door");
            let _ = menu::action(ui, Icon::Camera, "Device");
        });
    harness.run();
    for label in ["Front door", "Device"] {
        assert!(
            harness
                .query_by_role_and_label(Role::MenuItem, label)
                .is_some(),
            "{label:?} is announced as a menu item"
        );
        assert!(
            harness
                .query_by_role_and_label(Role::Button, label)
                .is_none(),
            "{label:?} is not also a button"
        );
    }
}
