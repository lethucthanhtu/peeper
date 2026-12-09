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
use camdeck_app::ui::modal::{self, ModalSpec, PopupManager};
use camdeck_app::ui::settings::{SettingsSection, SettingsState};
use camdeck_app::ui::theme::{self, ThemeMode};
use camdeck_app::ui::{DialogContext, TileSource};
use camdeck_config::model::{AccentPref, CameraConfig, Config, Layout, SharperZoom, Weekday};
use camdeck_config::paths::DataDir;
use camdeck_core::area::{DetectionArea, DetectionZone};
use camdeck_core::caps::Capabilities;
use camdeck_core::frame::{DecodedFrame, TileSize};
use camdeck_core::ids::{DeviceId, PresetId, PresetKey, ProviderId};
use camdeck_core::secret::{InMemorySecretStore, SecretStore};
use camdeck_core::traits::Preset;
use camdeck_media::path::TileView;
use eframe::egui::accesskit::{Live, Role, Toggled};
use eframe::egui::{self, Key as EguiKey};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

// Per-screen AccessKit name, role and focus tests (UX-63); they reuse this file's harness.
#[path = "ui_accesskit/add_camera.rs"]
mod add_camera;
#[path = "ui_accesskit/common.rs"]
mod common;
#[path = "ui_accesskit/fullscreen.rs"]
mod fullscreen;
#[path = "ui_accesskit/toast.rs"]
mod toast;
#[path = "ui_accesskit/update_dialog.rs"]
mod update_dialog;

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
        theme::set_accent(AccentPref::default());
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
    theme::set_accent(AccentPref::Rose);
    drop(restore);
    // Released, and the globals are back to the defaults before anyone else can take it. Wait
    // for the lock rather than `try_lock`: a test already waiting on it may take it first, and
    // it restores the same defaults when it lets go.
    let _held = GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(i18n::current(), Lang::Vi);
    assert_eq!(theme::current_mode(), ThemeMode::Dark);
    assert_eq!(theme::current_accent(), AccentPref::default());
}

/// A folder path that the settings accept without the system-drive warning: absolute and on a
/// drive that is not `%SystemDrive%`. The check is pure path logic and nothing is created there, so the drive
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
    assert!(
        !camdeck_app::storage_drive::is_on_system_drive(Path::new(&path)),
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

/// The name of the one camera [`state_with_camera`] sets up.
const CAMERA_NAME: &str = "Front Gate";

fn state_with_camera(root: &Path) -> (AppState, DeviceId) {
    let id = DeviceId::lan("cam1");
    let mut cfg = Config::default();
    cfg.camera.push(sample_camera(&id, CAMERA_NAME));
    let mut state = AppState::new(&test_data_dir(root), &cfg, Layout::default());
    let _ = update(
        &mut state,
        Msg::PresetsLoaded(
            id.clone(),
            vec![
                Preset {
                    id: PresetId::new("1"),
                    name: "Driveway".into(),
                    position: None,
                },
                Preset {
                    id: PresetId::new("2"),
                    name: "Porch".into(),
                    position: None,
                },
            ],
        ),
    );
    (state, id)
}

// =============================================================================================
// The whole window (`ui::draw`): title bar, rail, camera list and grid, as the app draws them.
// =============================================================================================

/// A tile source with no running tiles: every camera tile shows its idle placeholder.
struct NoTiles;

impl TileSource for NoTiles {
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
}

/// The state one whole-window harness keeps between frames.
struct WindowHs {
    state: AppState,
    ui: camdeck_app::ui::UiState,
    /// Every message the frames returned, in order (not applied to `state`).
    msgs: Vec<Msg>,
}

/// `state` with reduced motion on. The fake tile sources never deliver a frame, so a live
/// tile keeps its "waiting for picture" spinner turning and `Harness::run` never settles;
/// reduced motion draws still dots instead. Only tests that show a live tile need this.
fn still(mut state: AppState) -> AppState {
    state.settings.reduce_motion = true;
    state
}

/// The real `ui::draw` in a 1280 x 800 window, in English, with the given state.
fn whole_window(env: &Env, state: AppState) -> Harness<'_, WindowHs> {
    whole_window_sized(env, state, egui::vec2(1280.0, 800.0))
}

/// [`whole_window`] in a window of `size` points.
fn whole_window_sized(env: &Env, state: AppState, size: egui::Vec2) -> Harness<'_, WindowHs> {
    whole_window_with(env, state, size, NoTiles)
}

/// [`whole_window_sized`] with the running tiles `tiles` instead of none.
fn whole_window_with<T: TileSource + 'static>(
    env: &Env,
    mut state: AppState,
    size: egui::Vec2,
    tiles: T,
) -> Harness<'_, WindowHs> {
    state.settings.language = camdeck_config::model::LanguagePref::En;
    Harness::builder()
        .with_size(size)
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            move |ui, hs: &mut WindowHs| {
                let mut frame = eframe::Frame::_new_kittest();
                let dialogs = env.dialogs();
                let msgs =
                    camdeck_app::ui::draw(ui, &mut frame, &hs.state, &tiles, &dialogs, &mut hs.ui);
                hs.msgs.extend(msgs);
            },
            WindowHs {
                state,
                ui: camdeck_app::ui::UiState::default(),
                msgs: Vec::new(),
            },
        )
}

#[test]
fn the_title_bar_has_no_search_field() {
    use camdeck_app::ui::theme::size;

    let _restore = setup_english_dark();
    let env = Env::new();
    let (state, _) = state_with_camera(env.data_dir.root());
    let mut harness = whole_window(&env, state);
    harness.run();

    let in_bar = |r: egui::Rect| r.center().y < size::TOOLBAR_H;
    let search = i18n::list_search_hint();
    let bar_search: Vec<egui::Rect> = harness
        .query_all_by_label(search)
        .map(|n| n.rect())
        .filter(|r| in_bar(*r))
        .collect();
    assert!(
        bar_search.is_empty(),
        "no search in the title bar: {bar_search:?}"
    );
    let bar_inputs: Vec<egui::Rect> = harness
        .query_all_by_role(Role::TextInput)
        .map(|n| n.rect())
        .filter(|r| in_bar(*r))
        .collect();
    assert!(
        bar_inputs.is_empty(),
        "no text input in the title bar: {bar_inputs:?}"
    );
    // The camera list keeps its own search field, under the title bar.
    assert!(
        harness
            .query_all_by_role(Role::TextInput)
            .any(|n| !in_bar(n.rect())),
        "the camera list still has its search field"
    );
}

/// Applies the messages the frames returned to the state, as the app does between frames.
fn apply_msgs(harness: &mut Harness<'_, WindowHs>) {
    let hs = harness.state_mut();
    for msg in std::mem::take(&mut hs.msgs) {
        let _ = update(&mut hs.state, msg);
    }
}

#[test]
fn add_camera_is_the_one_entry_point_and_holds_the_import() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let state = AppState::new(&env.data_dir, &Config::default(), Layout::default());
    let mut harness = whole_window(&env, state);
    harness.run();

    // No separate Import button anywhere: not in the camera list, not on the empty grid.
    let imports: Vec<String> = harness
        .query_all_by_role(Role::Button)
        .filter_map(|n| n.accesskit_node().label())
        .filter(|l| l.starts_with("Import"))
        .collect();
    assert!(
        imports.is_empty(),
        "no Import button of its own: {imports:?}"
    );

    // Add camera opens the one flow...
    harness
        .query_all_by_role_and_label(Role::Button, i18n::add_camera())
        .next()
        .expect("an Add camera button")
        .click();
    harness.run();
    assert!(
        harness
            .state()
            .msgs
            .iter()
            .any(|m| matches!(m, Msg::OpenAddCamera)),
        "{:?}",
        harness.state().msgs
    );
    apply_msgs(&mut harness);
    harness.run();

    // ...whose first step keeps the import of an EZVIZ Studio profile as one of its methods.
    let import = i18n::t(Key::AddCamMethodImport);
    assert_eq!(import, "Import from EZVIZ Studio");
    harness
        .get_by_role_and_label(Role::RadioButton, import)
        .click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::AddCamContinue))
        .click();
    harness.run();
    assert!(
        harness
            .state()
            .msgs
            .iter()
            .any(|m| matches!(m, Msg::OpenImport)),
        "Continue on the import method opens the importer: {:?}",
        harness.state().msgs
    );
}

/// Opens the camera picker of the first empty tile with a click and returns its rows.
fn open_empty_tile_picker(harness: &mut Harness<'_, WindowHs>) -> usize {
    harness
        .query_all_by_label(i18n::assign_camera())
        .next()
        .unwrap_or_else(|| panic!("an empty tile"))
        .click();
    harness.run();
    harness.query_all_by_role(Role::MenuItem).count()
}

#[test]
fn shortcuts_still_fire_while_an_empty_tiles_picker_is_open() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let (state, _) = state_with_camera(env.data_dir.root());
    let mut harness = whole_window(&env, state);
    harness.run();
    assert!(
        open_empty_tile_picker(&mut harness) > 0,
        "the picker is open"
    );

    // N (notifications) and 3 (the 3 x 3 layout) still act with the picker open.
    harness.key_press(EguiKey::N);
    harness.run();
    harness.key_press(EguiKey::Num3);
    harness.run();
    let msgs = &harness.state().msgs;
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Msg::ToggleNotificationCenter)),
        "N opened the notifications: {msgs:?}"
    );
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Msg::SetGrid(camdeck_config::model::Grid::G9))),
        "3 set the 3 x 3 layout: {msgs:?}"
    );

    // Escape still closes the picker.
    harness.state_mut().msgs.clear();
    assert!(open_empty_tile_picker(&mut harness) > 0, "open again");
    harness.key_press(EguiKey::Escape);
    harness.run();
    assert_eq!(
        harness.query_all_by_role(Role::MenuItem).count(),
        0,
        "Escape closed the picker"
    );
}

/// Four cameras on a 2 x 2 grid, one per corner tile.
fn state_with_four_cameras(root: &Path) -> (AppState, Vec<DeviceId>) {
    let ids: Vec<DeviceId> = (1..=4).map(|n| DeviceId::lan(&format!("cam{n}"))).collect();
    let mut cfg = Config::default();
    for (n, id) in ids.iter().enumerate() {
        cfg.camera
            .push(sample_camera(id, &format!("Camera {}", n + 1)));
    }
    let mut state = AppState::new(&test_data_dir(root), &cfg, Layout::default());
    let _ = update(&mut state, Msg::SetGrid(camdeck_config::model::Grid::G4));
    let page = state.page;
    for (slot, id) in ids.iter().enumerate() {
        let _ = update(
            &mut state,
            Msg::AssignTile {
                page,
                slot,
                device: Some(id.clone()),
            },
        );
    }
    // Detection adds a section of switches above the menu rows, as on a real camera.
    state.settings.detection.enabled = true;
    (state, ids)
}

/// Cameras with PTZ presets, so each tile's More menu has a Preset schedule row.
struct PresetTiles;

impl TileSource for PresetTiles {
    fn view(&self, _id: &DeviceId) -> Option<TileView> {
        None
    }

    fn take_frame(&self, _id: &DeviceId) -> Option<DecodedFrame> {
        None
    }

    fn set_visible(&self, _id: &DeviceId, _visible: bool) {}

    fn set_target(&self, _id: &DeviceId, _size: TileSize) {}

    fn capabilities(&self, _id: &DeviceId) -> Option<Capabilities> {
        Some(Capabilities {
            ptz: Some(camdeck_core::caps::PtzCaps {
                presets: true,
                ..Default::default()
            }),
            ..Capabilities::default()
        })
    }
}

#[test]
fn the_tile_more_menu_stays_in_the_window_at_every_corner() {
    let _restore = setup_english_dark();
    let env = Env::new();
    for size in [egui::vec2(1280.0, 800.0), egui::vec2(760.0, 480.0)] {
        let (state, ids) = state_with_four_cameras(env.data_dir.root());
        let mut harness = whole_window_with(&env, still(state), size, PresetTiles);
        harness.run();
        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
        for id in &ids {
            let popup = camdeck_app::ui::audio::more_popup_id(id);
            egui::Popup::open_id(&harness.ctx, popup);
            harness.state_mut().ui.tile_menus.insert(id.clone());
            for _ in 0..6 {
                harness.run();
            }
            let area = harness
                .ctx
                .memory(|m| m.area_rect(popup))
                .filter(|_| egui::Popup::is_id_open(&harness.ctx, popup))
                .unwrap_or_else(|| panic!("{id:?}: the More menu is open"));
            let ctxt = format!("window {size:?}, tile {id:?}, menu {area:?}");
            assert!(window.contains_rect(area), "menu leaves the window: {ctxt}");
            let rows: Vec<egui::Rect> = harness
                .query_all_by_role(Role::MenuItem)
                .map(|n| n.rect())
                .collect();
            assert!(!rows.is_empty(), "the menu has rows: {ctxt}");
            for (i, a) in rows.iter().enumerate() {
                assert!(area.contains_rect(*a), "row {a:?} is clipped: {ctxt}");
                assert_eq!(
                    a.left() - area.left(),
                    theme::size::MENU_PAD + 1.0,
                    "menu padding + border: {ctxt}"
                );
                assert_eq!(
                    area.right() - a.right(),
                    theme::size::MENU_PAD + 1.0,
                    "full-width row: {ctxt}"
                );
                for b in &rows[i + 1..] {
                    assert!(
                        !a.intersects(b.shrink(0.5)),
                        "rows overlap {a:?} {b:?}: {ctxt}"
                    );
                }
            }
            egui::Popup::close_all(&harness.ctx);
            harness.run();
        }
    }
}

#[test]
fn the_camera_list_row_menu_uses_full_width_menu_rows() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let (state, _) = state_with_camera(env.data_dir.root());
    let mut harness = whole_window(&env, state);
    harness.run();
    harness
        .query_all_by_label_contains(CAMERA_NAME)
        .next()
        .expect("the list shows the camera")
        .click_secondary();
    harness.run();
    let item_rect = harness
        .query_by_role_and_label(Role::MenuItem, i18n::t(Key::ListSetGroup))
        .map(|n| n.rect())
        .unwrap_or_else(|| {
            let buttons: Vec<String> = harness
                .query_all_by_label(i18n::t(Key::ListSetGroup))
                .map(|n| format!("{:?}", n.accesskit_node().role()))
                .collect();
            panic!("\"Set group\" is a menu item, found roles {buttons:?}")
        });
    assert_eq!(
        item_rect.width(),
        camdeck_app::ui::menu::LIST_WIDTH,
        "a full-width row of the pick list"
    );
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

/// A schedule dialog on `state`'s camera `id`, with one row that stores preset `stored`.
struct SchedHs {
    state: AppState,
    device: DeviceId,
    mem: ScheduleEditorState,
}

fn schedule_picker_harness(
    state: AppState,
    id: &DeviceId,
    stored: u16,
) -> Harness<'static, SchedHs> {
    let mut mem = ScheduleEditorState::default();
    mem.load(id.clone(), &state.preset_schedule_for(id));
    mem.add_row();
    mem.rows[0].preset = stored;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(880.0, 600.0))
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut SchedHs| {
                let _ = camdeck_app::ui::preset_schedule::show_body(
                    ui,
                    &hs.state,
                    &hs.device,
                    &mut hs.mem,
                    Some((Weekday::Mon, 8 * 60)),
                );
            },
            SchedHs {
                state,
                device: id.clone(),
                mem,
            },
        );
    harness.run_steps(2);
    harness
}

fn picker_value(harness: &Harness<'_, SchedHs>) -> Option<String> {
    harness
        .get_by_role_and_label(Role::ComboBox, i18n::t(Key::PresetSchedulePreset))
        .accesskit_node()
        .value()
}

#[test]
fn preset_schedule_picks_a_preset_by_name_and_stores_its_id() {
    let _restore = setup_english_dark();
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        theme::set_mode(mode);
        let home = tempfile::tempdir().expect("tempdir");
        let (state, id) = state_with_camera(home.path());
        let mut harness = schedule_picker_harness(state, &id, 1);
        harness.check_accessibility();
        assert_eq!(picker_value(&harness).as_deref(), Some("#1 Driveway"));

        // Open the picker and pick "Porch" by its name: the row stores Porch's id, 2.
        harness
            .get_by_role_and_label(Role::ComboBox, i18n::t(Key::PresetSchedulePreset))
            .click();
        harness.run_steps(3);
        harness.check_accessibility();
        assert!(
            harness
                .query_by_role_and_label(Role::Button, "Driveway")
                .is_some(),
            "every preset is offered by name ({mode:?})"
        );
        harness.get_by_role_and_label(Role::Button, "Porch").click();
        harness.run_steps(3);
        assert_eq!(harness.state().mem.rows[0].preset, 2, "{mode:?}");
        assert_eq!(picker_value(&harness).as_deref(), Some("#2 Porch"));
        assert!(
            harness
                .query_by_role_and_label(Role::Button, "Porch")
                .is_none(),
            "picking closes the popup ({mode:?})"
        );
    }
}

#[test]
fn preset_schedule_picker_works_from_the_keyboard() {
    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let (state, id) = state_with_camera(home.path());
    let mut harness = schedule_picker_harness(state, &id, 1);

    harness
        .get_by_role_and_label(Role::ComboBox, i18n::t(Key::PresetSchedulePreset))
        .focus();
    harness.run_steps(2);
    harness.key_press(EguiKey::Enter);
    harness.run_steps(3);
    let picker = harness.get_by_role_and_label(Role::ComboBox, i18n::t(Key::PresetSchedulePreset));
    assert_eq!(picker.accesskit_node().data().is_expanded(), Some(true));
    // Opening puts focus on the stored preset; Tab moves to the next card, Enter picks it.
    assert!(
        harness
            .get_by_role_and_label(Role::Button, "Driveway")
            .is_focused(),
        "focus lands on the stored preset (focused={:?})",
        harness.ctx.memory(|m| m.focused())
    );
    harness.key_press(EguiKey::Tab);
    harness.run_steps(2);
    assert!(
        harness
            .get_by_role_and_label(Role::Button, "Porch")
            .is_focused()
    );
    harness.key_press(EguiKey::Enter);
    harness.run_steps(3);
    assert_eq!(harness.state().mem.rows[0].preset, 2);
    let picker = harness.get_by_role_and_label(Role::ComboBox, i18n::t(Key::PresetSchedulePreset));
    assert!(
        picker.is_focused(),
        "focus returns to the picker after a pick"
    );
    assert_eq!(picker.accesskit_node().data().is_expanded(), Some(false));
}

#[test]
fn preset_schedule_flags_a_preset_the_camera_no_longer_has() {
    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let (state, id) = state_with_camera(home.path());
    let mut harness = schedule_picker_harness(state, &id, 7);
    harness.check_accessibility();

    let missing = format!("#7 {}", i18n::t(Key::PresetScheduleMissingPreset));
    assert_eq!(picker_value(&harness).as_deref(), Some(missing.as_str()));
    let hint = i18n::t(Key::PresetScheduleMissingPresetHint);
    assert_eq!(
        harness
            .get_by_role_and_label(Role::ComboBox, i18n::t(Key::PresetSchedulePreset))
            .accesskit_node()
            .description()
            .as_deref(),
        Some(hint)
    );
    assert_eq!(
        harness.get_by_label(hint).accesskit_node().live(),
        Live::Polite
    );
    assert!(
        harness
            .get_by_role_and_label(Role::Button, i18n::t(Key::PresetScheduleRunNow))
            .accesskit_node()
            .is_disabled(),
        "Run now cannot go to a missing preset"
    );
    // The stored id is kept until the user picks another one.
    assert_eq!(harness.state().mem.rows[0].preset, 7);
    harness
        .get_by_role_and_label(Role::ComboBox, i18n::t(Key::PresetSchedulePreset))
        .click();
    harness.run_steps(3);
    harness
        .get_by_role_and_label(Role::Button, "Driveway")
        .click();
    harness.run_steps(3);
    assert_eq!(harness.state().mem.rows[0].preset, 1);
    assert!(harness.query_by_label(hint).is_none());
}

#[test]
fn preset_schedule_names_an_unnamed_preset_by_its_number() {
    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let (mut state, id) = state_with_camera(home.path());
    // Listed first, but it is preset 3: the fallback names the number, not the list position.
    let _ = update(
        &mut state,
        Msg::PresetsLoaded(
            id.clone(),
            vec![
                Preset {
                    id: PresetId::new("3"),
                    name: String::new(),
                    position: None,
                },
                Preset {
                    id: PresetId::new("1"),
                    name: "Driveway".into(),
                    position: None,
                },
            ],
        ),
    );
    let mut harness = schedule_picker_harness(state, &id, 3);
    let unnamed = i18n::ptz_preset_numbered(3);
    assert_eq!(picker_value(&harness), Some(format!("#3 {unnamed}")));
    harness
        .get_by_role_and_label(Role::ComboBox, i18n::t(Key::PresetSchedulePreset))
        .click();
    harness.run_steps(3);
    harness.check_accessibility();
    assert!(
        harness
            .query_by_role_and_label(Role::Button, &unnamed)
            .is_some()
    );
    harness
        .get_by_role_and_label(Role::Button, "Driveway")
        .click();
    harness.run_steps(3);
    assert_eq!(harness.state().mem.rows[0].preset, 1);
}

#[test]
fn preset_schedule_weekday_buttons_size_spacing_keyboard_and_accesskit() {
    use camdeck_app::ui::theme::{size, space};

    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let (state, id) = state_with_camera(home.path());

    struct Hs {
        state: AppState,
        device: DeviceId,
        mem: ScheduleEditorState,
        emitted: Vec<Msg>,
    }

    let mut mem = ScheduleEditorState::default();
    mem.load(id.clone(), &state.preset_schedule_for(&id));
    mem.add_row();

    let mut harness = Harness::builder()
        .with_size(egui::vec2(880.0, 560.0))
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut Hs| {
                let body = camdeck_app::ui::preset_schedule::show_body_outcome(
                    ui,
                    &hs.state,
                    &hs.device,
                    &mut hs.mem,
                    Some((Weekday::Mon, 8 * 60)),
                );
                let msgs = camdeck_app::ui::preset_schedule::show_footer_outcome(
                    ui,
                    &hs.device,
                    &mut hs.mem,
                    body,
                );
                hs.emitted.extend(msgs);
            },
            Hs {
                state,
                device: id,
                mem,
                emitted: Vec::new(),
            },
        );
    harness.run_steps(2);
    harness.check_accessibility();

    // Weekday buttons sit in a named AccessKit group.
    assert!(
        harness
            .query_by_role_and_label(Role::Group, i18n::t(Key::PresetScheduleDays))
            .is_some(),
        "weekday buttons must sit in a labelled Group"
    );

    // Every weekday chip meets the UI DNA >= 28x28 minimum hit target, has the full day name,
    // toggled state, and standard >= 4 px (space::XS) horizontal spacing between neighbours.
    let mut rects = Vec::new();
    for wd in Weekday::ALL {
        let name = i18n::weekday_full(wd);
        let node = harness.get_by_role_and_label(Role::Button, name);
        let r = node.rect();
        assert!(
            r.width() >= size::BUTTON_H_SM && r.height() >= size::BUTTON_H_SM,
            "weekday {name} below 28x28: {r:?}"
        );
        assert_eq!(
            node.accesskit_node().toggled(),
            Some(Toggled::True),
            "weekday {name} starts checked"
        );
        rects.push(r);
    }
    for pair in rects.windows(2) {
        let gap = pair[1].left() - pair[0].right();
        assert!(
            gap >= space::XS - 0.5,
            "weekday gap {gap} below standard gap {} ({:?} vs {:?})",
            space::XS,
            pair[0],
            pair[1]
        );
    }

    // Keyboard toggle: focus Tuesday, press Space to uncheck, then Enter to check again without
    // submitting the dialog.
    let tue = i18n::weekday_full(Weekday::Tue);
    harness.get_by_role_and_label(Role::Button, tue).focus();
    harness.run_steps(2);
    harness.key_press(EguiKey::Space);
    harness.run_steps(2);
    assert!(!harness.state().mem.rows[0].days[1]);
    assert_eq!(
        harness
            .get_by_role_and_label(Role::Button, tue)
            .accesskit_node()
            .toggled(),
        Some(Toggled::False)
    );
    harness.key_press(EguiKey::Enter);
    harness.run_steps(2);
    assert!(harness.state().mem.rows[0].days[1]);
    assert_eq!(
        harness
            .get_by_role_and_label(Role::Button, tue)
            .accesskit_node()
            .toggled(),
        Some(Toggled::True)
    );
    assert!(
        harness.state().emitted.is_empty(),
        "Enter on a focused weekday button must toggle it, not save the dialog"
    );
}

#[test]
fn preset_schedule_dedupes_linked_cameras_and_binds_preset_provider() {
    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let lan_a = DeviceId::lan("cam1");
    let lan_b = DeviceId::lan("cam2");
    let cloud_a = DeviceId::bridge("ezviz", "AAAA1111");
    let cloud_b = DeviceId::bridge("ezviz", "BBBB2222");
    let cloud_c = DeviceId::bridge("imou", "CCCC3333");

    let mut cfg = Config::default();
    for (id, name, provider) in [
        (&lan_a, "Front Gate", ProviderId::lan()),
        (&lan_b, "Backyard", ProviderId::lan()),
        (&cloud_a, "Front Gate", ProviderId::bridge("ezviz")),
        (&cloud_b, "Backyard", ProviderId::bridge("ezviz")),
        (&cloud_c, "Porch", ProviderId::bridge("imou")),
    ] {
        cfg.camera.push(CameraConfig::new(
            id.clone(),
            name,
            provider,
            PresetKey::new("ezviz-h8c"),
            "192.0.2.10",
        ));
    }
    let mut state = AppState::new(&test_data_dir(home.path()), &cfg, Layout::default());
    let _ = update(
        &mut state,
        Msg::PresetsLoaded(
            lan_a.clone(),
            vec![Preset {
                id: PresetId::new("1"),
                name: "Driveway".into(),
                position: None,
            }],
        ),
    );
    let _ = update(
        &mut state,
        Msg::PresetsLoaded(
            lan_b.clone(),
            vec![Preset {
                id: PresetId::new("1"),
                name: "Lawn".into(),
                position: None,
            }],
        ),
    );

    // Linked twins share a hardware serial in the name book (the same serials live tiles report).
    for (id, serial) in [
        (&lan_a, "CS-H8c-R100-AAAA1111"),
        (&cloud_a, "AAAA1111"),
        (&lan_b, "BBBB2222"),
        (&cloud_b, "BBBB2222"),
        (&cloud_c, "CCCC3333"),
    ] {
        state.names.insert(
            id.clone(),
            camdeck_app::names::VendorInfo {
                name: None,
                model: None,
                serial: Some(serial.into()),
            },
        );
    }

    // Even if opened with the linked cloud twin ID, canonical_device binds to the LAN twin that
    // holds the presets, and the Cameras list shows 3 physical entries instead of 5.
    let target = camdeck_app::ui::preset_schedule::canonical_device(&state, &cloud_a);
    assert_eq!(target, lan_a);

    struct Hs {
        state: AppState,
        device: DeviceId,
        mem: ScheduleEditorState,
        emitted: Vec<Msg>,
    }

    let mut mem = ScheduleEditorState::default();
    mem.load(target.clone(), &state.preset_schedule_for(&target));
    mem.add_row();

    let mut harness = Harness::builder()
        .with_size(egui::vec2(880.0, 560.0))
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut Hs| {
                let body = camdeck_app::ui::preset_schedule::show_body_outcome(
                    ui,
                    &hs.state,
                    &hs.device,
                    &mut hs.mem,
                    Some((Weekday::Mon, 8 * 60)),
                );
                let msgs = camdeck_app::ui::preset_schedule::show_footer_outcome(
                    ui,
                    &hs.device,
                    &mut hs.mem,
                    body,
                );
                hs.emitted.extend(msgs);
            },
            Hs {
                state,
                device: target.clone(),
                mem,
                emitted: Vec::new(),
            },
        );
    harness.run_steps(2);
    harness.check_accessibility();

    // Cameras TabList shows 3 physical cameras, not 5.
    assert!(
        harness
            .query_by_role_and_label(Role::TabList, i18n::t(Key::PresetScheduleCameras))
            .is_some(),
        "Cameras column must expose a labelled TabList"
    );
    let tabs: Vec<(String, Option<bool>, Option<Toggled>)> = harness
        .query_all_by_role(Role::Tab)
        .map(|n| {
            let ak = n.accesskit_node();
            (
                ak.label().unwrap_or_default(),
                ak.is_selected(),
                ak.toggled(),
            )
        })
        .collect();
    assert_eq!(
        tabs,
        vec![
            ("Front Gate".into(), Some(true), None),
            ("Backyard".into(), Some(false), None),
            ("Porch".into(), Some(false), None),
        ],
        "5 linked entries must dedupe to 3 physical camera tabs exposing selected state (not toggle)"
    );

    // Run now targets the preset-capable LAN device, not the linked cloud twin.
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::PresetScheduleRunNow))
        .click();
    harness.run_steps(2);
    assert!(harness.state().emitted.iter().any(
        |m| matches!(m, Msg::Ptz(dev, PtzCmd::Goto(p)) if dev == &lan_a && p == &PresetId::new("1"))
    ));
}

#[test]
fn preset_schedule_tab_order_accesskit_labels_live_errors_and_focus() {
    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let (state, id) = state_with_camera(home.path());

    struct Hs {
        state: AppState,
        device: DeviceId,
        mem: ScheduleEditorState,
        emitted: Vec<Msg>,
    }

    let mut mem = ScheduleEditorState::default();
    mem.load(id.clone(), &state.preset_schedule_for(&id));

    let mut harness = Harness::builder()
        .with_size(egui::vec2(880.0, 560.0))
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut Hs| {
                let body = camdeck_app::ui::preset_schedule::show_body_outcome(
                    ui,
                    &hs.state,
                    &hs.device,
                    &mut hs.mem,
                    Some((Weekday::Mon, 8 * 60)),
                );
                let msgs = camdeck_app::ui::preset_schedule::show_footer_outcome(
                    ui,
                    &hs.device,
                    &mut hs.mem,
                    body,
                );
                hs.emitted.extend(msgs);
            },
            Hs {
                state,
                device: id,
                mem,
                emitted: Vec::new(),
            },
        );
    harness.run_steps(2);
    harness.check_accessibility();

    // Empty schedule consumes FirstControl by focusing "Add schedule".
    assert!(harness.state().mem.focus_target.is_none());
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::PresetScheduleAdd))
        .click();
    harness.run_steps(2);
    assert_eq!(harness.state().mem.rows.len(), 1);

    // Time input has an AccessKit label and receives focus after Add.
    let time_input =
        harness.get_by_role_and_label(Role::TextInput, i18n::t(Key::PresetScheduleTime));
    assert!(time_input.is_focused(), "Add schedule must focus Time");

    // Wide single-line row controls sit strictly left-to-right matching Tab order:
    // Toggle < Time < Preset < Monday < Sunday < Run now < Remove.
    let toggle_x = harness
        .get_by_role_and_label(Role::Switch, i18n::t(Key::PresetScheduleRowEnabled))
        .rect()
        .center()
        .x;
    let time_x = harness
        .get_by_role_and_label(Role::TextInput, i18n::t(Key::PresetScheduleTime))
        .rect()
        .center()
        .x;
    let preset_x = harness
        .get_by_role_and_label(Role::ComboBox, i18n::t(Key::PresetSchedulePreset))
        .rect()
        .center()
        .x;
    let mon_x = harness
        .get_by_role_and_label(Role::Button, i18n::weekday_full(Weekday::Mon))
        .rect()
        .center()
        .x;
    let sun_x = harness
        .get_by_role_and_label(Role::Button, i18n::weekday_full(Weekday::Sun))
        .rect()
        .center()
        .x;
    let run_x = harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::PresetScheduleRunNow))
        .rect()
        .center()
        .x;
    let remove_x = harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::PresetScheduleRemove))
        .rect()
        .center()
        .x;
    assert!(
        toggle_x < time_x
            && time_x < preset_x
            && preset_x < mon_x
            && mon_x < sun_x
            && sun_x < run_x
            && run_x < remove_x,
        "row controls must be strictly left-to-right: {:?}",
        [toggle_x, time_x, preset_x, mon_x, sun_x, run_x, remove_x]
    );

    // Invalid time emits a Live::Polite validation label, and pressing Enter keeps focus on the
    // invalid Time input (never stranding focus) with its error description attached.
    {
        let input =
            harness.get_by_role_and_label(Role::TextInput, i18n::t(Key::PresetScheduleTime));
        input.focus();
        input.set_text_value_accesskit("25:99");
    }
    harness.run_steps(2);
    let err_text = i18n::t(Key::PresetScheduleInvalidTime);
    let err_node = harness.get_by_label(err_text);
    assert_eq!(err_node.accesskit_node().live(), Live::Polite);
    assert!(
        harness
            .get_by_role_and_label(Role::TextInput, i18n::t(Key::PresetScheduleTime))
            .is_focused(),
        "Time input must be focused BEFORE pressing Enter (focused={:?})",
        harness.ctx.memory(|m| m.focused())
    );

    harness.key_press(EguiKey::Enter);
    harness.run_steps(2);
    let time_after_enter =
        harness.get_by_role_and_label(Role::TextInput, i18n::t(Key::PresetScheduleTime));
    assert!(
        time_after_enter.is_focused(),
        "Enter on invalid Time must keep focus on the Time input (focused={:?}, time={:?})",
        harness.ctx.memory(|m| m.focused()),
        harness.state().mem.rows[0].time_text
    );
    assert_eq!(
        time_after_enter.accesskit_node().description().as_deref(),
        Some(err_text),
        "invalid Time input must expose the error text as its AccessKit description"
    );
    assert!(
        harness.state().emitted.is_empty(),
        "Enter on invalid Time must not emit SavePresetSchedule"
    );

    // Enter adds an assertive Alert node, so screen readers announce why nothing was saved.
    let alert_text = i18n::preset_schedule_save_blocked(err_text);
    let alert_id = {
        let alert = harness.get_by_role_and_label(Role::Alert, &alert_text);
        assert_eq!(alert.accesskit_node().live(), Live::Assertive);
        alert.accesskit_node().id()
    };
    // A second Enter replaces it with a fresh node, which is announced again.
    harness.key_press(EguiKey::Enter);
    harness.run_steps(2);
    let alert = harness.get_by_role_and_label(Role::Alert, &alert_text);
    assert_eq!(alert.accesskit_node().live(), Live::Assertive);
    assert_ne!(
        alert.accesskit_node().id(),
        alert_id,
        "each invalid Enter must create a new alert node"
    );
    assert_eq!(
        harness.get_by_label(err_text).accesskit_node().live(),
        Live::Polite,
        "the inline complaint stays polite"
    );
    // Further invalid Enters keep replacing the alert: the tree never piles them up.
    for _ in 0..3 {
        harness.key_press(EguiKey::Enter);
        harness.run_steps(2);
        assert_eq!(
            harness.query_all_by_role(Role::Alert).count(),
            1,
            "repeated invalid Enters must leave at most one Alert node"
        );
    }

    // Removing the only row returns focus to "Add schedule".
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::PresetScheduleRemove))
        .click();
    harness.run_steps(2);
    assert!(harness.state().mem.rows.is_empty());
    assert!(
        harness
            .get_by_role_and_label(Role::Button, i18n::t(Key::PresetScheduleAdd))
            .is_focused(),
        "removing the last row must return focus to Add schedule"
    );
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

    // 6. A relative path is refused with an accessible error and leaves state unchanged.
    {
        let input = harness.get_by_role_and_label(Role::TextInput, snaps_label);
        input.focus();
        input.set_text_value_accesskit("RelativeSnaps");
    }
    harness.run();
    let apply_buttons: Vec<_> = harness
        .get_all_by_role_and_label(Role::Button, i18n::t(Key::Apply))
        .collect();
    apply_buttons[0].click();
    harness.run();
    assert_eq!(harness.state().state.settings.snapshot_dir, None);
    let error = format!(
        "{}: {}",
        i18n::t(Key::SettingsStatusError),
        i18n::t(Key::DirRejectedNotAbsolute)
    );
    let _ =
        harness.get_by(|n| n.role() == Role::Alert && n.value().as_deref() == Some(error.as_str()));

    // 7. A folder on the system drive is saved (owner decision D1, UX-06) and the field shows an
    // accessible warning about it. The check never touches the disk.
    let on_system = format!(r"{}\SystemSnaps", system_drive_root());
    {
        let input = harness.get_by_role_and_label(Role::TextInput, snaps_label);
        input.focus();
        input.set_text_value_accesskit(&on_system);
    }
    harness.run();
    let apply_buttons: Vec<_> = harness
        .get_all_by_role_and_label(Role::Button, i18n::t(Key::Apply))
        .collect();
    apply_buttons[0].click();
    harness.run();
    assert_eq!(
        harness.state().state.settings.snapshot_dir,
        Some(PathBuf::from(&on_system))
    );
    // The warning is a polite status line: icon, the word "Warning:" and the message (UX-50).
    let warning = format!(
        "{}: {}",
        i18n::t(Key::SettingsStatusWarning),
        i18n::t(Key::SettingsDirOnSystemDrive)
    );
    let _ = harness
        .get_by(|n| n.role() == Role::Status && n.value().as_deref() == Some(warning.as_str()));
}

/// `%SystemDrive%` as `X:`, falling back to `C:`.
fn system_drive_root() -> String {
    std::env::var("SystemDrive")
        .ok()
        .filter(|v| v.len() == 2 && v.ends_with(':'))
        .unwrap_or_else(|| "C:".to_owned())
}

#[test]
fn sharper_zoom_setting_works_via_accesskit() {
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
        .get_by_role_and_label(Role::Tab, i18n::t(Key::SettingsVideo))
        .click();
    harness.run();

    // Auto is the default and is the checked segment.
    assert_eq!(
        harness.state().state.settings.sharper_zoom,
        SharperZoom::Auto
    );
    let off = i18n::t(Key::SettingsSharperZoomOff);
    assert_eq!(
        harness
            .get_by_role_and_label(Role::RadioButton, off)
            .accesskit_node()
            .toggled(),
        Some(Toggled::False)
    );
    harness
        .get_by_role_and_label(Role::RadioButton, off)
        .click();
    harness.run();
    assert_eq!(
        harness.state().state.settings.sharper_zoom,
        SharperZoom::Off
    );
    assert_eq!(
        harness.state().state.to_config().media.sharper_zoom,
        SharperZoom::Off,
        "the choice is saved"
    );
    assert_eq!(
        harness
            .get_by_role_and_label(Role::RadioButton, off)
            .accesskit_node()
            .toggled(),
        Some(Toggled::True)
    );
}

fn mcp_settings() -> SettingsState {
    let mut mem = SettingsState::default();
    mem.section = SettingsSection::Advanced;
    mem
}

/// ADR-0047: the Allow switch that opens the listener, the port, the masked token with Reveal/Hide
/// and Regenerate, and the snippets, driven through the AccessKit tree in both languages. The token must not be on screen
/// (in any label) until Reveal, and must be gone again after Hide or Regenerate.
#[allow(clippy::expect_used)] // a test helper: a failed setup should panic
fn mcp_http_panel_flow(lang: Lang) {
    let _restore = setup_english_dark();
    i18n::set_lang(lang);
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
    camdeck_app::mcp_http::ensure_token(store.as_ref()).expect("token");

    struct PanelState {
        state: AppState,
        mem: SettingsState,
    }
    let initial = PanelState {
        state,
        mem: mcp_settings(),
    };
    let mut harness = Harness::builder()
        .with_size(egui::vec2(760.0, 1800.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut PanelState| {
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

    let switch_label = i18n::t(Key::SettingsMcpAllow);
    assert_eq!(
        harness
            .get_by_role_and_label(Role::Switch, switch_label)
            .accesskit_node()
            .toggled(),
        Some(Toggled::False)
    );
    assert!(
        harness.query_by_label(i18n::t(Key::McpHttpTitle)).is_none(),
        "no connection panel while Allow is off"
    );

    harness
        .get_by_role_and_label(Role::Switch, switch_label)
        .click();
    harness.run();
    assert!(harness.state().state.settings.mcp_allow);
    let port = harness.state().state.settings.mcp_http_port;
    assert!(port >= 49152, "a port from the dynamic range: {port}");

    let _ = harness.get_by_label(i18n::t(Key::McpHttpTitle));
    let _ = harness.get_by_label(&i18n::mcp_http_port(port));
    let url = format!("http://127.0.0.1:{port}/mcp");
    assert!(
        harness.query_all_by_label_contains(&url).count() >= 4,
        "the address and each snippet name the URL"
    );
    let _ = harness.get_by_label_contains("claude mcp add --transport http peeper");
    // The Claude Code command and its JSON both read the variable.
    assert!(
        harness
            .query_all_by_label_contains("${PEEPER_MCP_TOKEN}")
            .count()
            >= 2
    );
    let _ = harness.get_by_label_contains("${env:PEEPER_MCP_TOKEN}");
    let _ = harness.get_by_label_contains("${input:peeper-token}");
    assert!(
        harness.query_by_label_contains("pmcp_").is_none(),
        "no token on screen before Reveal"
    );

    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::McpHttpReveal))
        .click();
    harness.run();
    let _ = harness.get_by_label_contains("pmcp_");
    assert!(
        harness
            .query_by_role_and_label(Role::Button, i18n::t(Key::McpHttpReveal))
            .is_none()
    );

    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::McpHttpHide))
        .click();
    harness.run();
    assert!(harness.query_by_label_contains("pmcp_").is_none());

    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::McpHttpReveal))
        .click();
    harness.run();
    assert_eq!(harness.state().state.mcp_http_epoch, 0);
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::McpHttpRegenerate))
        .click();
    harness.run();
    assert_eq!(
        harness.state().state.mcp_http_epoch,
        0,
        "Regenerate asks first and changes nothing yet"
    );
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::Confirm))
        .click();
    harness.run();
    assert_eq!(harness.state().state.mcp_http_epoch, 1);
    assert!(
        harness.query_by_label_contains("pmcp_").is_none(),
        "Regenerate hides the token it replaced"
    );

    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::McpHttpNewPort))
        .click();
    harness.run();
    assert_ne!(harness.state().state.settings.mcp_http_port, port);

    harness
        .get_by_role_and_label(Role::Switch, switch_label)
        .click();
    harness.run();
    assert!(!harness.state().state.settings.mcp_allow);
    assert!(harness.query_by_label(i18n::t(Key::McpHttpTitle)).is_none());
}

#[test]
fn mcp_http_panel_works_via_accesskit_in_english() {
    mcp_http_panel_flow(Lang::En);
}

#[test]
fn mcp_http_panel_works_via_accesskit_in_vietnamese() {
    mcp_http_panel_flow(Lang::Vi);
}

/// With Allow off there is no listener to connect to: no connection panel, no Claude Desktop block,
/// and no separate HTTP switch.
#[test]
fn the_connection_panel_needs_agent_access() {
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
    struct PanelState {
        state: AppState,
        mem: SettingsState,
    }
    let initial = PanelState {
        state,
        mem: mcp_settings(),
    };
    let mut harness = Harness::builder()
        .with_size(egui::vec2(760.0, 900.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut PanelState| {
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
    assert!(harness.query_by_label(i18n::t(Key::McpHttpTitle)).is_none());
    assert!(
        harness
            .query_by_label(i18n::t(Key::McpDesktopTitle))
            .is_none()
    );
    assert!(
        harness
            .query_by_role_and_label(Role::Button, i18n::t(Key::McpDesktopInstall))
            .is_none()
    );
    assert!(
        harness.query_all_by_role(Role::Switch).all(|n| n
            .accesskit_node()
            .label()
            .is_some_and(|l| !l.contains("HTTP"))),
        "the listener follows Allow, so there is no HTTP switch"
    );
    assert_eq!(harness.state().state.settings.mcp_http_port, 0);
}

/// What the Settings dialog needs that outlives a harness.
struct Env {
    _home: tempfile::TempDir,
    data_dir: DataDir,
    bridges_root: PathBuf,
    tokio_rt: tokio::runtime::Runtime,
    store: Arc<dyn SecretStore>,
    states: camdeck_app::ui::bridges::StateLookup,
    login_steps: Arc<Mutex<HashMap<String, camdeck_bridge::host::LoginStep>>>,
}

impl Env {
    // A helper outside a `#[test]` fn: a failed setup should stop the test with its cause.
    #[allow(clippy::expect_used)]
    fn new() -> Env {
        let home = tempfile::tempdir().expect("tempdir");
        Env {
            data_dir: test_data_dir(home.path()),
            bridges_root: home.path().join("bridges"),
            _home: home,
            tokio_rt: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio runtime"),
            store: Arc::new(InMemorySecretStore::new()),
            states: Arc::new(|_| None),
            login_steps: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn dialogs(&self) -> DialogContext<'_> {
        DialogContext {
            data_dir: &self.data_dir,
            store: &self.store,
            discovery: None,
            runtime_handle: self.tokio_rt.handle(),
            bridges_root: &self.bridges_root,
            bridge_states: &self.states,
            login_steps: &self.login_steps,
        }
    }
}

/// The Settings body (rail and Shortcuts page) or, with `chrome`, the whole dialog window.
struct ShortcutsHs {
    state: AppState,
    mem: SettingsState,
    popups: PopupManager,
    /// The dialog is open (only used with the window chrome).
    open: bool,
}

/// Settings > Shortcuts inside the real dialog window (`modal::show_window`), so the dialog's own
/// Esc-to-close check runs after the page, as it does in the app.
fn shortcuts_dialog(env: &Env) -> Harness<'_, ShortcutsHs> {
    let state = AppState::new(&env.data_dir, &Config::default(), Layout::default());
    let mut popups = PopupManager::default();
    popups.set_embed_fallback(true);
    let mut mem = SettingsState::default();
    mem.section = SettingsSection::Shortcuts;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(760.0, 600.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut ShortcutsHs| {
                if !hs.open {
                    return;
                }
                let dialogs = env.dialogs();
                let spec = ModalSpec::new(
                    egui::Id::unique(("camdeck.dialog", "settings")),
                    "settings",
                    "Settings",
                )
                .widths(540.0, 940.0)
                .default_size(720.0, 560.0)
                .min_size(540.0, 400.0)
                .resizable(true)
                .body_padding(false)
                .show_footer(false);
                let ShortcutsHs {
                    state,
                    mem,
                    popups,
                    open,
                } = hs;
                let out = modal::show_window(
                    ui.ctx(),
                    popups,
                    spec,
                    mem,
                    |ui, mem| camdeck_app::ui::settings::show_body(ui, state, &dialogs, mem),
                    |_ui, _mem, msgs| msgs,
                );
                for msg in out.value.unwrap_or_default() {
                    let _ = update(state, msg);
                }
                if out.closed {
                    *open = false;
                }
            },
            ShortcutsHs {
                state,
                mem,
                popups,
                open: true,
            },
        );
    harness.run();
    harness
}

/// The Settings body alone, opened on the Shortcuts page.
fn shortcuts_page(env: &Env) -> Harness<'_, ShortcutsHs> {
    let state = AppState::new(&env.data_dir, &Config::default(), Layout::default());
    let mut mem = SettingsState::default();
    mem.section = SettingsSection::Shortcuts;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(720.0, 560.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut ShortcutsHs| {
                let dialogs = env.dialogs();
                let msgs =
                    camdeck_app::ui::settings::show_body(ui, &hs.state, &dialogs, &mut hs.mem);
                for msg in msgs {
                    let _ = update(&mut hs.state, msg);
                }
            },
            ShortcutsHs {
                state,
                mem,
                popups: PopupManager::default(),
                open: true,
            },
        );
    harness.run();
    harness
}

/// The accessible name of an action's Change button, as the page builds it.
fn change_name(action: Key, keys: &str) -> String {
    format!(
        "{}: {} ({keys})",
        i18n::t(Key::ShortcutChange),
        i18n::t(action)
    )
}

/// The same button while its action waits for a key: it reads Cancel.
fn cancel_name(action: Key, keys: &str) -> String {
    format!("{}: {} ({keys})", i18n::t(Key::Cancel), i18n::t(action))
}

fn saved_chords(h: &Harness<'_, ShortcutsHs>, id: &str) -> Option<Vec<String>> {
    h.state().state.settings.shortcuts.bindings.get(id).cloned()
}

/// Whether the button with this name holds the keyboard focus.
fn button_has_focus(h: &Harness<'_, ShortcutsHs>, name: &str) -> bool {
    h.get_by_role_and_label(Role::Button, name).is_focused()
}

/// Settings > Shortcuts by screen reader and keyboard: press-to-bind, a reserved key, the inline
/// conflict with Use here and Cancel, then reset one and reset all (asked first).
#[test]
fn shortcuts_bind_and_resolve_a_conflict_via_accesskit() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = shortcuts_page(&env);
    let record = i18n::t(Key::ActRecord);
    let snapshot = i18n::t(Key::ActSnapshot);

    // 1. Change Record: the keycaps give way to the "Press a key" cell; Ctrl+R binds and saves.
    harness
        .get_by_role_and_label(Role::Button, &change_name(Key::ActRecord, "R"))
        .click_accesskit();
    harness.run();
    let _ = harness.get_by_label(&i18n::shortcut_press(record));
    let _ = harness.get_by_label(i18n::t(Key::ShortcutPressKey));
    let _ = harness.get_by_role_and_label(Role::Button, &cancel_name(Key::ActRecord, "R"));
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::R);
    harness.run();
    assert_eq!(
        saved_chords(&harness, "camera.record"),
        Some(vec!["Ctrl+R".to_string()])
    );
    assert!(
        harness
            .query_by_label(i18n::t(Key::ShortcutPressKey))
            .is_none()
    );

    // 2. A reserved key is refused and the capture goes on; Esc cancels it and the focus comes
    // back to Change.
    harness
        .get_by_role_and_label(Role::Button, &change_name(Key::ActRecord, "Control plus R"))
        .click_accesskit();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    let _ = harness.get_by_label(&i18n::shortcut_reserved("Enter"));
    let _ = harness.get_by_label(i18n::t(Key::ShortcutPressKey));
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(
        harness
            .query_by_label(&i18n::shortcut_press(record))
            .is_none()
    );
    assert!(button_has_focus(
        &harness,
        &change_name(Key::ActRecord, "Control plus R")
    ));
    assert_eq!(
        saved_chords(&harness, "camera.record"),
        Some(vec!["Ctrl+R".to_string()])
    );

    // 3. S belongs to Snapshot: the note names it and what Snapshot will become; Cancel keeps
    // both as they were and gives the focus back to Change.
    let note = format!(
        "{}\n{}",
        i18n::shortcut_used_by("S", snapshot),
        i18n::shortcut_conflict_hint(snapshot, "S", true)
    );
    harness
        .get_by_role_and_label(Role::Button, &change_name(Key::ActRecord, "Control plus R"))
        .click_accesskit();
    harness.run();
    harness.key_press(egui::Key::S);
    harness.run();
    let _ = harness.get_by_label(&note);
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::Cancel))
        .click_accesskit();
    harness.run();
    assert!(harness.query_by_label(&note).is_none());
    assert_eq!(saved_chords(&harness, "camera.snapshot"), None);
    assert!(button_has_focus(
        &harness,
        &change_name(Key::ActRecord, "Control plus R")
    ));

    // 4. Again, and "Use S here": Record takes S, Snapshot is left unbound, the focus is back.
    harness
        .get_by_role_and_label(Role::Button, &change_name(Key::ActRecord, "Control plus R"))
        .click_accesskit();
    harness.run();
    harness.key_press(egui::Key::S);
    harness.run();
    assert!(
        harness
            .get_by_role_and_label(Role::Button, &i18n::shortcut_use_here("S"))
            .is_focused(),
        "a conflict puts the focus on its first button"
    );
    harness
        .get_by_role_and_label(Role::Button, &i18n::shortcut_use_here("S"))
        .click_accesskit();
    harness.run();
    assert_eq!(
        saved_chords(&harness, "camera.record"),
        Some(vec!["S".to_string()])
    );
    assert_eq!(saved_chords(&harness, "camera.snapshot"), Some(Vec::new()));
    let _ = harness.get_by_role_and_label(
        Role::Button,
        &change_name(Key::ActSnapshot, i18n::t(Key::ShortcutUnbound)),
    );
    assert!(button_has_focus(
        &harness,
        &change_name(Key::ActRecord, "S")
    ));

    // 5. Reset Snapshot takes S back; Reset all asks first, Cancel changes nothing, Confirm
    // clears every override.
    harness
        .get_by_role_and_label(
            Role::Button,
            &format!("{}: {snapshot}", i18n::t(Key::ResetDefault)),
        )
        .click_accesskit();
    harness.run();
    assert_eq!(saved_chords(&harness, "camera.snapshot"), None);
    assert_eq!(saved_chords(&harness, "camera.record"), Some(Vec::new()));
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::ShortcutResetAll))
        .click_accesskit();
    harness.run();
    let _ = harness.get_by_label(i18n::t(Key::ShortcutResetAllAsk));
    assert!(
        !harness.state().state.settings.shortcuts.bindings.is_empty(),
        "nothing is reset before Confirm"
    );
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::Cancel))
        .click_accesskit();
    harness.run();
    assert!(
        harness
            .query_by_label(i18n::t(Key::ShortcutResetAllAsk))
            .is_none()
    );
    assert_eq!(saved_chords(&harness, "camera.record"), Some(Vec::new()));
    assert!(button_has_focus(&harness, i18n::t(Key::ShortcutResetAll)));
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::ShortcutResetAll))
        .click_accesskit();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::Confirm))
        .click_accesskit();
    harness.run();
    assert!(harness.state().state.settings.shortcuts.bindings.is_empty());
    // Reset all is dimmed now, so the focus lands on the first row's Change button.
    let focused = harness
        .get_all_by_role(Role::Button)
        .find(|b| b.is_focused())
        .expect("a button holds the focus after Confirm");
    let label = focused.accesskit_node().label().unwrap_or_default();
    assert!(
        label.starts_with(&format!(
            "{}: {}",
            i18n::t(Key::ShortcutChange),
            i18n::t(Key::ActFullscreen)
        )),
        "unexpected focus: {label}"
    );
}

/// The prompt, the reserved reason and the reset-all question are polite live regions; a
/// conflict (it needs an answer) is assertive.
#[test]
fn shortcut_prompts_are_live_regions_and_the_conflict_is_assertive() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = shortcuts_page(&env);
    let record = i18n::t(Key::ActRecord);
    let live =
        |h: &Harness<'_, ShortcutsHs>, label: &str| h.get_by_label(label).accesskit_node().live();

    harness
        .get_by_role_and_label(Role::Button, &change_name(Key::ActRecord, "R"))
        .click_accesskit();
    harness.run();
    assert_eq!(live(&harness, &i18n::shortcut_press(record)), Live::Polite);
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(
        live(&harness, &i18n::shortcut_reserved("Enter")),
        Live::Polite
    );
    harness.key_press(egui::Key::S);
    harness.run();
    let note = format!(
        "{}\n{}",
        i18n::shortcut_used_by("S", i18n::t(Key::ActSnapshot)),
        i18n::shortcut_conflict_hint(i18n::t(Key::ActSnapshot), "S", true)
    );
    assert_eq!(live(&harness, &note), Live::Assertive);
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::Cancel))
        .click_accesskit();
    harness.run();
    // Reset all is offered once something differs from the defaults.
    harness
        .state_mut()
        .state
        .settings
        .shortcuts
        .bindings
        .insert("camera.record".to_owned(), vec!["Ctrl+R".to_owned()]);
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::ShortcutResetAll))
        .click_accesskit();
    harness.run();
    assert_eq!(
        live(&harness, i18n::t(Key::ShortcutResetAllAsk)),
        Live::Polite
    );
}

/// Esc answers a pending conflict with Cancel and must not close the Settings dialog; with
/// nothing pending, the same Esc closes it. Checked through the dialog window itself.
#[test]
fn esc_cancels_a_conflict_and_the_question_without_closing_the_dialog() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = shortcuts_dialog(&env);
    let open_conflict = |h: &mut Harness<'_, ShortcutsHs>| {
        h.get_by_role_and_label(Role::Button, &change_name(Key::ActRecord, "R"))
            .click_accesskit();
        h.run();
        h.key_press(egui::Key::S);
        h.run();
    };
    let use_here = i18n::shortcut_use_here("S");

    open_conflict(&mut harness);
    let _ = harness.get_by_role_and_label(Role::Button, &use_here);
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.state().open, "Esc on a conflict closed the dialog");
    assert!(
        harness
            .query_by_role_and_label(Role::Button, &use_here)
            .is_none()
    );
    assert_eq!(
        saved_chords(&harness, "camera.record"),
        None,
        "Esc binds nothing"
    );
    assert!(button_has_focus(
        &harness,
        &change_name(Key::ActRecord, "R")
    ));

    // The reset-all question is answered the same way.
    harness
        .state_mut()
        .state
        .settings
        .shortcuts
        .bindings
        .insert("camera.record".to_owned(), vec!["Ctrl+R".to_owned()]);
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::ShortcutResetAll))
        .click_accesskit();
    harness.run();
    let _ = harness.get_by_label(i18n::t(Key::ShortcutResetAllAsk));
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(
        harness.state().open,
        "Esc on the question closed the dialog"
    );
    assert!(
        harness
            .query_by_label(i18n::t(Key::ShortcutResetAllAsk))
            .is_none()
    );
    assert_eq!(
        saved_chords(&harness, "camera.record"),
        Some(vec!["Ctrl+R".to_string()])
    );

    // A capture takes its Esc too: it stops waiting and the dialog stays.
    harness
        .get_by_role_and_label(Role::Button, &change_name(Key::ActRecord, "Control plus R"))
        .click_accesskit();
    harness.run();
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.state().open, "Esc on a capture closed the dialog");
    assert!(
        harness
            .query_by_label(i18n::t(Key::ShortcutPressKey))
            .is_none()
    );

    // With nothing pending, Esc closes the dialog as before.
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().open, "a plain Esc closes the dialog");
}

/// Tab and Shift+Tab leave a capture and move the keyboard focus on, instead of being refused.
#[test]
fn tab_and_shift_tab_leave_a_capture_and_move_the_focus() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = shortcuts_page(&env);
    let cancel = cancel_name(Key::ActRecord, "R");
    for (modifiers, name) in [
        (egui::Modifiers::NONE, "Tab"),
        (egui::Modifiers::SHIFT, "Shift+Tab"),
    ] {
        harness
            .get_by_role_and_label(Role::Button, &change_name(Key::ActRecord, "R"))
            .click_accesskit();
        harness.run();
        harness.get_by_role_and_label(Role::Button, &cancel).focus();
        harness.run();
        harness.key_press_modifiers(modifiers, egui::Key::Tab);
        harness.run();
        assert!(
            harness
                .query_by_label(i18n::t(Key::ShortcutPressKey))
                .is_none(),
            "{name} ended the capture"
        );
        assert!(
            harness
                .query_by_label(&i18n::shortcut_reserved("Tab"))
                .is_none(),
            "{name} is no reserved key"
        );
        assert!(
            !button_has_focus(&harness, &change_name(Key::ActRecord, "R")),
            "{name} moved the focus off the button it was on"
        );
        assert_eq!(saved_chords(&harness, "camera.record"), None);
    }
}

/// Tab reads a changed row as it looks, left to right: Reset, then Change.
#[test]
fn tab_visits_reset_before_change_in_a_changed_row() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = shortcuts_page(&env);
    harness
        .state_mut()
        .state
        .settings
        .shortcuts
        .bindings
        .insert("camera.record".to_owned(), vec!["Ctrl+R".to_owned()]);
    harness.run();
    let reset = format!(
        "{}: {}",
        i18n::t(Key::ResetDefault),
        i18n::t(Key::ActRecord)
    );
    let change = change_name(Key::ActRecord, "Control plus R");
    harness.get_by_role_and_label(Role::Button, &reset).focus();
    harness.run();
    assert!(button_has_focus(&harness, &reset));
    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        button_has_focus(&harness, &change),
        "Tab goes Reset, Change"
    );
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Tab);
    harness.run();
    assert!(button_has_focus(&harness, &reset), "Shift+Tab goes back");
}

/// Leaving the page, or closing and reopening the dialog, forgets a half-finished capture.
#[test]
fn a_pending_capture_does_not_survive_leaving_the_page_or_closing_the_dialog() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = shortcuts_page(&env);
    harness
        .get_by_role_and_label(Role::Button, &change_name(Key::ActRecord, "R"))
        .click_accesskit();
    harness.run();
    let _ = harness.get_by_label(i18n::t(Key::ShortcutPressKey));
    harness
        .get_by_role_and_label(Role::Tab, i18n::t(Key::SettingsAppearance))
        .click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Tab, i18n::t(Key::SettingsShortcuts))
        .click();
    harness.run();
    assert!(
        harness
            .query_by_label(i18n::t(Key::ShortcutPressKey))
            .is_none(),
        "the capture came back after a visit to another page"
    );

    // Reopening the dialog starts clean even when it closed in the middle of a capture.
    harness
        .get_by_role_and_label(Role::Button, &change_name(Key::ActRecord, "R"))
        .click_accesskit();
    harness.run();
    let _ = harness.get_by_label(i18n::t(Key::ShortcutPressKey));
    harness.state_mut().mem.request_focus();
    harness.run();
    assert!(
        harness
            .query_by_label(i18n::t(Key::ShortcutPressKey))
            .is_none(),
        "the capture survived a reopen"
    );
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

// ---- w4-popups: embedded confirmations ----

const CONFIRM_TITLE: &str = "Delete preset?";
const OPENER: &str = "Open confirmation";
const MAIN_OTHER: &str = "Main window button";
const CONFIRM_BODY: &str = "Confirm in body";
const CANCEL_FOOTER: &str = "Cancel in footer";

/// A main window with an opener button and a second main-window button, and one modal embedded
/// confirmation drawn through `modal::show_window` while `open` is set.
struct EmbeddedHs {
    popups: PopupManager,
    open: bool,
    /// Times the overlay body was drawn.
    body_draws: u32,
    main_clicks: u32,
    confirm_clicks: u32,
    /// The body asks for the focus on its own button on its first draw (like VerifyCode).
    autofocus_body: bool,
}

/// The same frame order as the app: `begin_frame`, the main window, the dialog, `end_frame`
/// (which returns the focus to the opener once the overlay is gone).
fn embedded_confirmation() -> Harness<'static, EmbeddedHs> {
    let mut popups = PopupManager::default();
    popups.set_embed_fallback(true);
    // One id for every frame: a fresh id each frame would reset the window each time.
    let dialog_id = egui::Id::unique("camdeck.test.embedded_confirmation");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(640.0, 480.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            move |ui, hs: &mut EmbeddedHs| {
                let ctx = ui.ctx().clone();
                hs.popups
                    .begin_frame(&std::collections::BTreeMap::new(), false, false);
                ui.horizontal(|ui| {
                    if ui.button(OPENER).clicked() {
                        hs.open = true;
                    }
                    if ui.button(MAIN_OTHER).clicked() {
                        hs.main_clicks += 1;
                    }
                });
                if hs.open {
                    let spec =
                        ModalSpec::new(dialog_id, "test_embedded_confirmation", CONFIRM_TITLE)
                            .widths(340.0, 420.0)
                            .default_size(400.0, 200.0)
                            .embedded(true)
                            .modal(true);
                    let EmbeddedHs {
                        popups,
                        open,
                        body_draws,
                        confirm_clicks,
                        autofocus_body,
                        ..
                    } = hs;
                    let autofocus = *autofocus_body;
                    let out = modal::show_window(
                        &ctx,
                        popups,
                        spec,
                        body_draws,
                        |ui, draws| {
                            *draws += 1;
                            ui.label("This cannot be undone.");
                            let confirm = ui.button(CONFIRM_BODY);
                            if autofocus && *draws == 1 {
                                confirm.request_focus();
                            }
                            confirm.clicked()
                        },
                        |ui, _draws, confirmed| (confirmed, ui.button(CANCEL_FOOTER).clicked()),
                    );
                    if let Some((confirmed, cancelled)) = out.value {
                        if confirmed {
                            *confirm_clicks += 1;
                        }
                        if cancelled {
                            *open = false;
                        }
                    }
                    if out.closed {
                        *open = false;
                    }
                }
                let _ = hs.popups.end_frame(&ctx);
            },
            EmbeddedHs {
                popups,
                open: false,
                body_draws: 0,
                main_clicks: 0,
                confirm_clicks: 0,
                autofocus_body: false,
            },
        );
    harness.run();
    harness
}

/// Clicks the opener the way a user does: Tab focus on it, then an activation by the screen reader.
fn open_embedded_confirmation(harness: &mut Harness<'_, EmbeddedHs>) {
    harness.get_by_role_and_label(Role::Button, OPENER).focus();
    harness.run();
    assert!(
        harness
            .get_by_role_and_label(Role::Button, OPENER)
            .is_focused(),
        "the opener holds the focus before the overlay opens"
    );
    harness
        .get_by_role_and_label(Role::Button, OPENER)
        .click_accesskit();
    harness.run();
    assert!(harness.state().open, "the opener opened the confirmation");
}

/// The names of the buttons that hold the keyboard focus now (none, or one).
fn focused_button_names(harness: &Harness<'_, EmbeddedHs>) -> Vec<String> {
    harness
        .get_all_by_role(Role::Button)
        .filter(|n| n.is_focused())
        .filter_map(|n| n.accesskit_node().label())
        .collect()
}

/// A screen reader announces the overlay as a modal dialog named by its title, and only while
/// it is open.
#[test]
fn embedded_confirmation_is_a_modal_dialog_named_by_its_title() {
    let _restore = setup_english_dark();
    let mut harness = embedded_confirmation();
    assert!(
        harness
            .query_by_role_and_label(Role::Dialog, CONFIRM_TITLE)
            .is_none(),
        "no dialog before the overlay opens"
    );
    open_embedded_confirmation(&mut harness);
    let dialog = harness.get_by_role_and_label(Role::Dialog, CONFIRM_TITLE);
    assert!(
        dialog.accesskit_node().is_modal(),
        "the dialog node is marked modal"
    );
    // The body and footer are inside the same overlay.
    let _ = harness.get_by_role_and_label(Role::Button, CONFIRM_BODY);
    let _ = harness.get_by_role_and_label(Role::Button, CANCEL_FOOTER);
}

/// While the overlay is open, Tab and Shift+Tab stay on its widgets, and the main-window buttons
/// take no focus (the control: before the overlay opens, Tab does reach them).
#[test]
fn embedded_confirmation_traps_keyboard_focus_inside_the_overlay() {
    let _restore = setup_english_dark();
    let mut harness = embedded_confirmation();

    // Control: with no overlay, Tab moves from the opener to the other main-window button.
    harness.get_by_role_and_label(Role::Button, OPENER).focus();
    harness.run();
    harness.key_press(egui::Key::Tab);
    harness.run();
    assert_eq!(focused_button_names(&harness), vec![MAIN_OTHER.to_owned()]);

    open_embedded_confirmation(&mut harness);
    let overlay_buttons: Vec<String> = vec![
        i18n::close_dialog().to_owned(),
        CONFIRM_BODY.to_owned(),
        CANCEL_FOOTER.to_owned(),
    ];
    let mut visited = std::collections::BTreeSet::new();
    for step in 0..8 {
        harness.key_press(egui::Key::Tab);
        harness.run();
        let focused = focused_button_names(&harness);
        visited.extend(focused.iter().cloned());
        assert!(
            !focused.iter().any(|n| n == OPENER || n == MAIN_OTHER),
            "Tab step {step} moved the focus to a main-window button: {focused:?}"
        );
        assert!(
            focused.iter().all(|n| overlay_buttons.contains(n)),
            "Tab step {step} left the overlay: {focused:?}"
        );
    }
    assert!(
        visited.len() >= 2,
        "Tab cycles through the overlay widgets, visited {visited:?}"
    );
    for step in 0..4 {
        harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Tab);
        harness.run();
        let focused = focused_button_names(&harness);
        assert!(
            !focused.iter().any(|n| n == OPENER || n == MAIN_OTHER),
            "Shift+Tab step {step} moved the focus to a main-window button: {focused:?}"
        );
    }

    // Asking for the focus on a main-window button from outside does not work either.
    harness
        .get_by_role_and_label(Role::Button, MAIN_OTHER)
        .focus();
    harness.run();
    assert!(
        !harness
            .get_by_role_and_label(Role::Button, MAIN_OTHER)
            .is_focused(),
        "a main-window button took the focus under the modal overlay"
    );
}

/// A mouse click on a main-window button under the overlay does nothing, while the overlay's own
/// button still works.
#[test]
fn embedded_confirmation_blocks_clicks_on_the_main_window() {
    let _restore = setup_english_dark();
    let mut harness = embedded_confirmation();
    let click_main_button = |h: &mut Harness<'_, EmbeddedHs>| {
        let at = h
            .get_by_role_and_label(Role::Button, MAIN_OTHER)
            .rect()
            .center();
        h.hover_at(at);
        h.run();
        h.drag_at(at);
        h.run();
        h.drop_at(at);
        h.run();
    };
    // Control: with no overlay the same mouse click reaches the button.
    click_main_button(&mut harness);
    assert_eq!(
        harness.state().main_clicks,
        1,
        "the click reaches the button"
    );

    open_embedded_confirmation(&mut harness);
    click_main_button(&mut harness);
    assert_eq!(
        harness.state().main_clicks,
        1,
        "the scrim took the click under the overlay"
    );
    assert!(harness.state().open, "the overlay stays open");

    harness
        .get_by_role_and_label(Role::Button, CONFIRM_BODY)
        .click_accesskit();
    harness.run();
    assert_eq!(harness.state().confirm_clicks, 1, "the overlay still works");
}

/// Esc closes the overlay, and its body is no longer drawn.
#[test]
fn embedded_confirmation_closes_on_escape() {
    let _restore = setup_english_dark();
    let mut harness = embedded_confirmation();
    open_embedded_confirmation(&mut harness);
    assert!(harness.state().body_draws > 0, "the body was drawn");

    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().open, "Esc closed the overlay");
    let draws = harness.state().body_draws;
    harness.run();
    assert_eq!(harness.state().body_draws, draws, "the body is not drawn");
    assert!(
        harness
            .query_by_role_and_label(Role::Dialog, CONFIRM_TITLE)
            .is_none()
    );
    assert!(
        harness
            .query_by_role_and_label(Role::Button, CONFIRM_BODY)
            .is_none()
    );
}

/// After the overlay closes (Esc, its Cancel button, or its close button) the focus is back on
/// the button that opened it.
#[test]
fn embedded_confirmation_returns_focus_to_the_opener_on_close() {
    let _restore = setup_english_dark();
    type Closer = fn(&mut Harness<'_, EmbeddedHs>);
    let closers: [(&str, Closer); 3] = [
        ("Esc", |h| h.key_press(egui::Key::Escape)),
        ("footer button", |h| {
            h.get_by_role_and_label(Role::Button, CANCEL_FOOTER)
                .click_accesskit()
        }),
        ("header close button", |h| {
            h.get_by_role_and_label(Role::Button, i18n::close_dialog())
                .click_accesskit()
        }),
    ];
    for (name, close) in closers {
        let mut harness = embedded_confirmation();
        open_embedded_confirmation(&mut harness);
        // Move the focus into the overlay first, so it is not still on the opener by chance.
        harness.key_press(egui::Key::Tab);
        harness.run();
        assert!(
            !harness
                .get_by_role_and_label(Role::Button, OPENER)
                .is_focused(),
            "{name}: the focus left the opener while the overlay was open"
        );

        close(&mut harness);
        harness.run();
        assert!(!harness.state().open, "{name}: the overlay closed");
        assert_eq!(
            focused_button_names(&harness),
            vec![OPENER.to_owned()],
            "{name}: the focus returns to the opener"
        );
    }
}

/// A body that takes the focus on its first pass (like the verification-code field) is not
/// mistaken for the opener: after the overlay closes, the focus is back on the real opener.
#[test]
fn embedded_confirmation_returns_focus_to_the_opener_when_the_body_autofocuses() {
    let _restore = setup_english_dark();
    let mut harness = embedded_confirmation();
    harness.state_mut().autofocus_body = true;
    open_embedded_confirmation(&mut harness);
    assert_eq!(
        focused_button_names(&harness),
        vec![CONFIRM_BODY.to_owned()],
        "the body took the focus on its first pass"
    );

    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().open, "Esc closed the overlay");
    assert_eq!(
        focused_button_names(&harness),
        vec![OPENER.to_owned()],
        "the focus returns to the opener, not to the body's own button"
    );
}

// ---- w4-settings: settings tabs ----

/// Settings item 11 (UX-52, UX-12): Accounts & bridges and Video and sound are their own tabs; the
/// MCP switches live in the AI assistants block under Advanced and the video switches under Video.
#[test]
fn settings_tabs_give_accounts_and_mcp_their_own_pages() {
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

    struct TabsState {
        state: AppState,
        mem: SettingsState,
        msgs: Vec<Msg>,
    }
    let initial = TabsState {
        state,
        mem: SettingsState::default(),
        msgs: Vec::new(),
    };
    let mut harness = Harness::builder()
        .with_size(egui::vec2(760.0, 900.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut TabsState| {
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
                hs.msgs.extend(msgs);
            },
            initial,
        );
    harness.run();

    for section in SettingsSection::ALL {
        let _ = harness.get_by_role_and_label(Role::Tab, section.label());
    }
    let allow = i18n::t(Key::SettingsMcpAllow);

    harness
        .get_by_role_and_label(Role::Tab, i18n::t(Key::SettingsVideo))
        .click();
    harness.run();
    assert_eq!(harness.state().mem.section, SettingsSection::Video);
    assert!(
        harness
            .query_by_role_and_label(Role::Switch, allow)
            .is_none()
    );
    let _ = harness.get_by_role_and_label(Role::Switch, i18n::t(Key::SettingsEco));
    // Full duplex talk is the default; the half-duplex switch is off and turns on (ADR-0054).
    let half_duplex =
        harness.get_by_role_and_label(Role::Switch, i18n::t(Key::SettingsMuteWhileTalking));
    assert_eq!(half_duplex.accesskit_node().toggled(), Some(Toggled::False));
    half_duplex.click();
    harness.run();
    assert!(
        harness
            .state()
            .msgs
            .iter()
            .any(|m| matches!(m, Msg::SetMuteLiveWhileTalking(true))),
        "the switch turns half-duplex talk on"
    );

    harness
        .get_by_role_and_label(Role::Tab, i18n::t(Key::SettingsAdvanced))
        .click();
    harness.run();
    assert_eq!(harness.state().mem.section, SettingsSection::Advanced);
    assert!(
        harness
            .query_by_role_and_label(Role::Switch, i18n::t(Key::SettingsEco))
            .is_none(),
        "Eco mode moved to Video and sound"
    );
    let _ = harness.get_by_role_and_label(Role::Switch, allow);
    let _ = harness.get_by_role_and_label(Role::Switch, i18n::t(Key::SettingsMcpControl));
    assert!(
        harness.query_all_by_role(Role::Switch).all(|n| n
            .accesskit_node()
            .label()
            .is_some_and(|l| !l.contains("HTTP"))),
        "no separate HTTP switch"
    );

    harness
        .get_by_role_and_label(Role::Tab, i18n::t(Key::SettingsAccounts))
        .click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::SettingsAdvancedManage))
        .click();
    harness.run();
    assert!(
        harness
            .state()
            .msgs
            .iter()
            .any(|m| matches!(m, Msg::OpenBridges)),
        "Manage opens the bridges dialog"
    );
}

// ---- w9-syncflow: sign in and sync ----

struct SyncUi {
    state: AppState,
    mem: SettingsState,
    /// The `Debug` text of every message the page sent (`Msg` is not `Clone`).
    sent: Vec<String>,
}

/// The Accounts page of Settings. Messages the page sends are applied to the state, like the app
/// does, and their names kept for the test to read.
/// The alert whose text is `words` (not the text run inside it).
fn alert<'a, S>(harness: &'a Harness<'_, S>, words: &'a str) -> egui_kittest::Node<'a> {
    harness.get_by(move |n| n.role() == Role::Alert && n.value().as_deref() == Some(words))
}

fn sync_harness(
    state: AppState,
    dir: &Path,
    rt: &tokio::runtime::Runtime,
) -> Harness<'static, SyncUi> {
    let data_dir = test_data_dir(dir);
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let bridges_root = dir.join("bridges");
    let states: camdeck_app::ui::bridges::StateLookup = Arc::new(|_| None);
    let login_steps = Arc::new(Mutex::new(HashMap::new()));
    let handle = rt.handle().clone();
    let mut mem = SettingsState::default();
    mem.section = SettingsSection::Accounts;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(760.0, 900.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            move |ui, s: &mut SyncUi| {
                let dialogs = DialogContext {
                    data_dir: &data_dir,
                    store: &store,
                    discovery: None,
                    runtime_handle: &handle,
                    bridges_root: &bridges_root,
                    bridge_states: &states,
                    login_steps: &login_steps,
                };
                let msgs = camdeck_app::ui::settings::show_body(ui, &s.state, &dialogs, &mut s.mem);
                for m in msgs {
                    s.sent.push(format!("{m:?}"));
                    let _ = update(&mut s.state, m);
                }
            },
            SyncUi {
                state,
                mem,
                sent: Vec::new(),
            },
        );
    harness.run();
    harness
}

fn sync_state(dir: &Path, available: bool) -> AppState {
    let mut state = AppState::new(&test_data_dir(dir), &Config::default(), Layout::default());
    state.sync.available = available;
    state
}

#[test]
fn google_sign_in_is_a_keyboard_button_and_signing_in_can_be_cancelled() {
    use camdeck_app::sync_flow::{Account, Preview, SyncStatus};

    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        let _restore = setup_english_dark();
        theme::set_mode(mode);
        let home = tempfile::tempdir().expect("tempdir");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        let mut harness = sync_harness(sync_state(home.path(), true), home.path(), &rt);
        harness.check_accessibility();

        // Keyboard only: focus the Google button and press Enter.
        let button = harness.get_by_role_and_label(Role::Button, i18n::t(Key::SyncSignInGoogle));
        button.focus();
        harness.run();
        harness.key_press(EguiKey::Enter);
        harness.run();
        assert!(
            harness.state().sent.iter().any(|m| m == "SyncSignIn"),
            "Enter on the Google button starts the sign-in: {:?}",
            harness.state().sent
        );
        assert_eq!(harness.state().state.sync.status, SyncStatus::SigningIn);

        // While the browser is open the page says so and offers a way out.
        let _ = harness.get_by_label(i18n::t(Key::SyncWaitingForBrowser));
        let cancel = harness.get_by_role_and_label(Role::Button, i18n::t(Key::SyncCancelSignIn));
        cancel.focus();
        harness.run();
        harness.key_press(EguiKey::Enter);
        harness.run();
        assert!(
            harness.state().sent.iter().any(|m| m == "SyncCancelSignIn"),
            "Enter on Cancel stops the wait: {:?}",
            harness.state().sent
        );
        assert!(
            harness
                .query_by_role_and_label(Role::Button, i18n::t(Key::SyncSignInGoogle))
                .is_none(),
            "no second sign-in while one waits"
        );

        // The service answers: the account is set and the first sync starts without another click.
        let fx = update(
            &mut harness.state_mut().state,
            Msg::SyncSignedIn(Ok((
                Account {
                    email: "a@b.c".into(),
                },
                Preview {
                    cameras: 2,
                    accounts: 1,
                    preferences: 6,
                },
            ))),
        );
        assert_eq!(fx.len(), 1, "the first sync starts by itself");
        harness.run();
        assert!(
            harness
                .query_by_role_and_label(Role::Button, i18n::t(Key::SyncSignInGoogle))
                .is_none(),
            "the button is gone once signed in"
        );
        let _ = harness.get_by_label(&i18n::sync_preview_counts(2, 1, 6));
    }
}

#[test]
fn a_good_round_shows_when_it_ran_and_its_notices() {
    use camdeck_app::sync_flow::{Account, KeyOutcome, SyncReport};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        let _restore = setup_english_dark();
        theme::set_mode(mode);
        let home = tempfile::tempdir().expect("tempdir");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        let mut state = sync_state(home.path(), true);
        state.sync.restored(
            true,
            Some(Account {
                email: "a@b.c".into(),
            }),
        );
        state.sync.keys_ready(Ok(KeyOutcome::Ready));
        let at = SystemTime::now() - Duration::from_secs(3 * 3600);
        let secs = at.duration_since(UNIX_EPOCH).expect("after 1970").as_secs();
        state.sync.finished(Ok(SyncReport {
            pulled: 1,
            pushed: 2,
            conflicts: 1,
            unreadable: 1,
            too_large: 1,
            at: i64::try_from(secs).expect("secs"),
        }));
        let harness = sync_harness(state, home.path(), &rt);
        harness.check_accessibility();
        let status = harness.get_by_label(i18n::t(Key::SyncStatusUpToDate));
        assert_eq!(status.accesskit_node().live(), Live::Polite);
        let when = i18n::format_relative_time(UNIX_EPOCH + Duration::from_secs(secs));
        let _ = harness.get_by_label(&i18n::sync_last_synced(&when));
        let _ = harness.get_by_label(&i18n::sync_conflict_notice(1));
        let _ = harness.get_by_label(&i18n::sync_skipped_notice(2));
        let _ = harness.get_by_role_and_label(Role::Button, i18n::t(Key::SyncNow));
    }
}

#[test]
fn offline_says_it_retries_by_itself_and_never_reads_as_up_to_date() {
    use camdeck_app::sync_flow::{Account, KeyOutcome, SyncError};
    use camdeck_app::ui::sync_settings;

    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let mut state = sync_state(home.path(), true);
    state.sync.restored(
        true,
        Some(Account {
            email: "a@b.c".into(),
        }),
    );
    state.sync.keys_ready(Ok(KeyOutcome::Ready));
    state.sync.finished(Err(SyncError::Network));
    let harness = sync_harness(state, home.path(), &rt);
    harness.check_accessibility();
    let (_, words) = harness.state().state.sync.indicator();
    assert_eq!(
        i18n::t(Key::SyncStatusOffline),
        sync_settings::status_text(words)
    );
    assert!(
        harness
            .query_by_label(i18n::t(Key::SyncStatusUpToDate))
            .is_none(),
        "offline never reads as up to date"
    );
    let _ = harness.get_by_role_and_label(Role::Button, i18n::t(Key::SyncRetry));
}

#[test]
fn a_failed_sync_is_announced_and_try_again_is_reachable_by_keyboard() {
    use camdeck_app::sync_flow::{Account, SyncError, SyncStatus};

    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let mut state = sync_state(home.path(), true);
    state.sync.restored(
        true,
        Some(Account {
            email: "a@b.c".into(),
        }),
    );
    state.sync.finished(Err(SyncError::Refused));
    let mut harness = sync_harness(state, home.path(), &rt);

    let status = harness.get_by_label(i18n::t(Key::SyncStatusFailed));
    assert_eq!(
        status.accesskit_node().live(),
        Live::Polite,
        "the status is a live region"
    );
    let _ = harness.get_by_label(i18n::t(Key::SyncErrorRefused));

    let retry = harness.get_by_role_and_label(Role::Button, i18n::t(Key::SyncRetry));
    retry.focus();
    harness.run();
    harness.key_press(EguiKey::Enter);
    harness.run();
    assert!(
        harness.state().sent.iter().any(|m| m == "SyncNow"),
        "Enter on Try again asks for a new sync"
    );
    assert_eq!(harness.state().state.sync.status, SyncStatus::Syncing);
}

#[test]
fn sign_out_returns_to_the_form_and_the_page_has_no_sign_in_without_a_service() {
    use camdeck_app::sync_flow::{Account, SyncStatus};

    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let mut state = sync_state(home.path(), true);
    state.sync.restored(
        true,
        Some(Account {
            email: "a@b.c".into(),
        }),
    );
    let mut harness = sync_harness(state, home.path(), &rt);
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::SyncSignOut))
        .click();
    harness.run();
    // Signing out asks first; nothing is sent until the question is answered.
    assert!(
        harness.state().sent.is_empty(),
        "{:?}",
        harness.state().sent
    );
    let _ = harness.get_by_label(i18n::t(Key::SyncSignOutAsk));
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::SyncSignOut))
        .click();
    harness.run();
    assert_eq!(harness.state().state.sync.status, SyncStatus::SignedOut);
    // The service is asked once, without forgetting the sync data.
    assert!(
        harness
            .state()
            .sent
            .iter()
            .any(|m| m.contains("SyncSignOut") && m.contains("false")),
        "{:?}",
        harness.state().sent
    );
    let _ = harness.get_by_label(i18n::t(Key::SyncLocalMode));
    let _ = harness.get_by_role_and_label(Role::Button, i18n::t(Key::SyncSignInGoogle));

    let off = sync_harness(sync_state(home.path(), false), home.path(), &rt);
    assert!(
        off.query_by_role_and_label(Role::Button, i18n::t(Key::SyncSignInGoogle))
            .is_none()
    );
    let _ = off.get_by_label(i18n::t(Key::SyncLocalMode));
}

#[test]
fn a_failed_sign_in_is_an_assertive_alert() {
    use camdeck_app::sync_flow::{SyncError, SyncStatus};

    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let mut state = sync_state(home.path(), true);
    state.sync.status = SyncStatus::Failed(SyncError::BadCredentials);
    let harness = sync_harness(state, home.path(), &rt);

    let error = alert(&harness, i18n::t(Key::SyncErrorBadCredentials));
    let node = error.accesskit_node();
    assert_eq!(node.role(), Role::Alert, "the error is an alert");
    assert_eq!(
        node.live(),
        Live::Assertive,
        "a screen reader hears the error as soon as it appears"
    );
}

#[test]
fn the_title_bar_sync_state_reads_from_an_icon_and_a_status_not_only_a_colour() {
    use camdeck_app::sync_flow::{Account, SyncError, SyncReport};
    use camdeck_app::ui::{sync_settings, theme::size};

    let _restore = setup_english_dark();
    let env = Env::new();
    let (mut state, _) = state_with_camera(env.data_dir.root());
    state.sync.available = true;
    state.sync.restored(
        true,
        Some(Account {
            email: "a@b.c".into(),
        }),
    );
    state
        .sync
        .keys_ready(Ok(camdeck_app::sync_flow::KeyOutcome::Ready));
    state.sync.finished(Ok(SyncReport::default()));
    let mut harness = whole_window(&env, state);
    harness.run();

    let (_, words) = harness.state().state.sync.indicator();
    let tip = i18n::sync_indicator_tip(sync_settings::status_text(words));
    let node = harness.get_by_label(&tip);
    assert_eq!(node.accesskit_node().role(), Role::Status);
    assert_eq!(node.accesskit_node().live(), Live::Polite);
    assert!(
        node.rect().center().y < size::TOOLBAR_H,
        "the indicator is in the title bar"
    );

    // A failure changes the words a screen reader hears, and the icon's shape (tested per tone in
    // sync_settings), not only the colour.
    harness.state_mut().state.sync.begin_sync();
    harness
        .state_mut()
        .state
        .sync
        .finished(Err(SyncError::Network));
    harness.run();
    let (_, failed) = harness.state().state.sync.indicator();
    assert_ne!(failed, words);
    let _ = harness.get_by_label(&i18n::sync_indicator_tip(sync_settings::status_text(
        failed,
    )));
}

// ---- w4-settings: copy button and regenerate confirm ----

/// Moves the harness clock to `seconds` after `start` and runs one frame.
fn advance_clock(harness: &mut Harness<'_, CopyState>, start: f64, seconds: f64) {
    harness.input_mut().time = Some(start + seconds);
    harness.step();
}

struct CopyState {
    /// What the next click reports: did the copy work.
    works: bool,
    clicks: u32,
}

#[test]
fn copy_button_says_copied_for_two_seconds_then_goes_back() {
    use camdeck_app::ui::copy_button;

    let _restore = setup_english_dark();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(200.0, 80.0))
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, s: &mut CopyState| {
                let works = s.works;
                let clicks = &mut s.clicks;
                copy_button::show(ui, "one", None, || {
                    *clicks += 1;
                    works
                });
            },
            CopyState {
                works: true,
                clicks: 0,
            },
        );
    harness.run();
    let copy = i18n::t(Key::SettingsMcpCopy);
    let copied = i18n::t(Key::SettingsMcpCopied);
    let start = harness.ctx.input(|i| i.time);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, copied)
            .is_none()
    );

    harness.get_by_role_and_label(Role::Button, copy).click();
    // `step` runs one frame per queued event; the last one is the release, which is the click.
    harness.step();
    let now = harness.ctx.input(|i| i.time);
    harness.run();
    assert_eq!(harness.state().clicks, 1);
    let _ = harness.get_by_role_and_label(Role::Button, copied);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, copy)
            .is_none()
    );
    let delay = harness.output().viewport_output[&egui::ViewportId::ROOT].repaint_delay;
    assert!(
        delay > std::time::Duration::ZERO && delay <= std::time::Duration::from_secs(2),
        "the revert is scheduled, not left to the next input: {delay:?}"
    );

    advance_clock(&mut harness, now, 1.5);
    let _ = harness.get_by_role_and_label(Role::Button, copied);
    advance_clock(&mut harness, now, 2.5);
    let _ = harness.get_by_role_and_label(Role::Button, copy);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, copied)
            .is_none()
    );
    assert!(harness.ctx.input(|i| i.time) > start + 2.0);

    // A second click starts the window again.
    harness.get_by_role_and_label(Role::Button, copy).click();
    harness.step();
    let again = harness.ctx.input(|i| i.time);
    harness.run();
    let _ = harness.get_by_role_and_label(Role::Button, copied);
    advance_clock(&mut harness, again, 1.9);
    let _ = harness.get_by_role_and_label(Role::Button, copied);
    advance_clock(&mut harness, again, 2.1);
    let _ = harness.get_by_role_and_label(Role::Button, copy);
}

#[test]
fn copy_button_keeps_its_name_and_stays_idle_when_the_copy_fails() {
    use camdeck_app::ui::copy_button;

    let _restore = setup_english_dark();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(200.0, 80.0))
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, s: &mut CopyState| {
                let works = s.works;
                let clicks = &mut s.clicks;
                copy_button::show(ui, "named", Some("Copy token"), || {
                    *clicks += 1;
                    works
                });
            },
            CopyState {
                works: false,
                clicks: 0,
            },
        );
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Copy token")
        .click();
    harness.run();
    assert_eq!(harness.state().clicks, 1);
    let _ = harness.get_by_role_and_label(Role::Button, "Copy token");
    assert!(
        harness
            .query_by_role_and_label(Role::Button, i18n::t(Key::SettingsMcpCopied))
            .is_none(),
        "a copy that failed does not claim success"
    );

    harness.state_mut().works = true;
    harness
        .get_by_role_and_label(Role::Button, "Copy token")
        .click();
    harness.run();
    let _ = harness.get_by_role_and_label(Role::Button, i18n::t(Key::SettingsMcpCopied));
}

#[test]
fn the_connect_panel_has_a_named_copy_button_for_each_setup() {
    use camdeck_app::ui::mcp_connect::{self, DesktopInstall};

    let _restore = setup_english_dark();
    let desktop = DesktopInstall::new(
        FakeOpener::new(false),
        PathBuf::from("no-such-dir/peeper.mcpb"),
    );
    let mut harness = Harness::builder()
        .with_size(egui::vec2(760.0, 1800.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui(move |ui| mcp_connect::panel(ui, 50123, &desktop));
    harness.run();
    // Each button names what it copies, so a screen reader can tell the six apart.
    for caption in [
        Key::McpHttpClaudeCode,
        Key::McpHttpClaudeCodeJson,
        Key::McpCodex,
        Key::McpHttpCursor,
        Key::McpHttpVsCode,
        Key::McpGemini,
    ] {
        let name = i18n::copy_what(i18n::t(caption));
        assert_eq!(
            harness
                .query_all_by_role_and_label(Role::Button, &name)
                .count(),
            1,
            "one copy button is named {name:?}"
        );
    }
    assert_eq!(
        harness
            .query_all_by_role_and_label(Role::Button, i18n::t(Key::SettingsMcpCopy))
            .count(),
        0,
        "no copy button is a bare \"Copy\""
    );
}

/// The HTTP panel on its own, with the messages it sends collected.
struct HttpPanelHs {
    store: Arc<dyn SecretStore>,
    msgs: Vec<Msg>,
}

#[allow(clippy::expect_used)] // a test helper: a failed setup should panic
fn http_panel_harness() -> Harness<'static, HttpPanelHs> {
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    camdeck_app::mcp_http::ensure_token(store.as_ref()).expect("token");
    Harness::builder()
        .with_size(egui::vec2(760.0, 1800.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut HttpPanelHs| {
                let view = camdeck_app::ui::mcp_connect::HttpView {
                    port: 49200,
                    status: camdeck_app::mcp_http::HttpStatus::Running,
                    store: &hs.store,
                };
                let msgs = camdeck_app::ui::mcp_connect::http_panel(ui, &view);
                hs.msgs.extend(msgs);
            },
            HttpPanelHs {
                store,
                msgs: Vec::new(),
            },
        )
}

fn regenerations(h: &Harness<'_, HttpPanelHs>) -> usize {
    h.state()
        .msgs
        .iter()
        .filter(|m| matches!(m, Msg::McpHttpRegenerate))
        .count()
}

#[test]
fn regenerate_asks_first_and_cancel_changes_nothing() {
    let _restore = setup_english_dark();
    let mut h = http_panel_harness();
    h.run();
    let regenerate = i18n::t(Key::McpHttpRegenerate);
    let ask = i18n::t(Key::McpHttpRegenerateAsk);
    assert!(
        h.query_by_label(ask).is_none(),
        "no question before the click"
    );

    h.get_by_role_and_label(Role::Button, regenerate).click();
    h.run();
    assert_eq!(regenerations(&h), 0, "the click only asks");
    let question = h.get_by_label(ask);
    assert_eq!(
        question.accesskit_node().live(),
        Live::Polite,
        "the question is read out when it appears"
    );
    assert!(
        h.query_by_role_and_label(Role::Button, regenerate)
            .is_none(),
        "the question takes the place of the button"
    );
    assert!(
        button_has_focus_in(&h, i18n::t(Key::Cancel)),
        "Cancel holds the focus"
    );
    // A screen reader that lands on either answer hears what it answers.
    for answer in [Key::Cancel, Key::Confirm] {
        assert_eq!(
            h.get_by_role_and_label(Role::Button, i18n::t(answer))
                .accesskit_node()
                .description()
                .as_deref(),
            Some(ask),
            "{answer:?} carries the question"
        );
    }

    h.get_by_role_and_label(Role::Button, i18n::t(Key::Cancel))
        .click();
    h.run();
    assert_eq!(regenerations(&h), 0, "Cancel sends no message");
    assert!(h.query_by_label(ask).is_none());
    assert!(
        button_has_focus_in(&h, regenerate),
        "the focus goes back to the Regenerate button"
    );
}

#[test]
fn regenerate_confirm_sends_the_message_once() {
    let _restore = setup_english_dark();
    let mut h = http_panel_harness();
    h.run();
    h.get_by_role_and_label(Role::Button, i18n::t(Key::McpHttpRegenerate))
        .click();
    h.run();
    h.get_by_role_and_label(Role::Button, i18n::t(Key::Confirm))
        .click();
    h.run();
    assert_eq!(regenerations(&h), 1);
    assert!(
        h.query_by_label(i18n::t(Key::McpHttpRegenerateAsk))
            .is_none()
    );
    assert!(
        button_has_focus_in(&h, i18n::t(Key::McpHttpRegenerate)),
        "the focus is back on Regenerate"
    );
}

#[test]
fn regenerate_question_works_from_the_keyboard_and_esc_cancels() {
    let _restore = setup_english_dark();
    let mut h = http_panel_harness();
    h.run();
    let regenerate = i18n::t(Key::McpHttpRegenerate);

    // Enter on the focused Regenerate button asks; Enter on Cancel (focused) answers no.
    h.get_by_role_and_label(Role::Button, regenerate).focus();
    h.run();
    h.key_press(EguiKey::Enter);
    h.run();
    let _ = h.get_by_label(i18n::t(Key::McpHttpRegenerateAsk));
    assert!(button_has_focus_in(&h, i18n::t(Key::Cancel)));
    h.key_press(EguiKey::Enter);
    h.run();
    assert_eq!(regenerations(&h), 0, "Enter lands on the safe answer");
    assert!(
        h.query_by_label(i18n::t(Key::McpHttpRegenerateAsk))
            .is_none()
    );

    // Esc is Cancel too.
    h.get_by_role_and_label(Role::Button, regenerate).click();
    h.run();
    let _ = h.get_by_label(i18n::t(Key::McpHttpRegenerateAsk));
    h.key_press(EguiKey::Escape);
    h.run();
    assert_eq!(regenerations(&h), 0);
    assert!(
        h.query_by_label(i18n::t(Key::McpHttpRegenerateAsk))
            .is_none()
    );
    assert!(button_has_focus_in(&h, regenerate));

    // Tab reaches Confirm after Cancel, and Enter there regenerates.
    h.get_by_role_and_label(Role::Button, regenerate).click();
    h.run();
    h.key_press(EguiKey::Tab);
    h.run();
    assert!(button_has_focus_in(&h, i18n::t(Key::Confirm)));
    h.key_press(EguiKey::Enter);
    h.run();
    assert_eq!(regenerations(&h), 1);
}

#[test]
fn regenerate_question_is_translated() {
    let _restore = setup_english_dark();
    i18n::set_lang(Lang::Vi);
    let mut h = http_panel_harness();
    h.run();
    h.get_by_role_and_label(Role::Button, i18n::t(Key::McpHttpRegenerate))
        .click();
    h.run();
    let ask = i18n::t(Key::McpHttpRegenerateAsk);
    assert!(ask.contains("mã mới"), "{ask}");
    let _ = h.get_by_label(ask);
}

fn button_has_focus_in(h: &Harness<'_, HttpPanelHs>, name: &str) -> bool {
    h.get_by_role_and_label(Role::Button, name).is_focused()
}

// ---- w4-mcp-beeper: Claude Desktop install button and the connect blocks ----

/// An [`Opener`](camdeck_app::ui::mcp_connect::Opener) that records what it was asked to open and
/// starts nothing. With `fail` set it answers with an error, as when no program is registered.
struct FakeOpener {
    opened: Mutex<Vec<PathBuf>>,
    fail: bool,
}

impl FakeOpener {
    fn new(fail: bool) -> Arc<Self> {
        Arc::new(Self {
            opened: Mutex::new(Vec::new()),
            fail,
        })
    }

    fn opened(&self) -> Vec<PathBuf> {
        self.opened.lock().map(|v| v.clone()).unwrap_or_default()
    }
}

impl camdeck_app::ui::mcp_connect::Opener for FakeOpener {
    fn open(&self, path: &Path) -> std::io::Result<()> {
        if let Ok(mut v) = self.opened.lock() {
            v.push(path.to_path_buf());
        }
        if self.fail {
            Err(std::io::Error::other("no program for .mcpb"))
        } else {
            Ok(())
        }
    }
}

struct DesktopHs {
    state: AppState,
    mem: SettingsState,
    toasts: camdeck_app::ui::toast::ToastHost,
}

impl DesktopHs {
    fn toast_texts(&self) -> Vec<String> {
        self.toasts
            .queue()
            .visible()
            .map(|t| t.text.clone())
            .collect()
    }
}

/// Settings > MCP with agent access on and port 50123, `opener` as the program that opens files,
/// and a `peeper.mcpb` next to the (temporary) exe folder when `with_file` is set.
#[allow(clippy::expect_used)] // a test helper: a failed setup should panic
fn desktop_harness(opener: Arc<FakeOpener>, with_file: bool) -> Harness<'static, DesktopHs> {
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = test_data_dir(home.path());
    let mut state = AppState::new(&data_dir, &Config::default(), Layout::default());
    state.settings.mcp_allow = true;
    state.settings.mcp_http_port = 50123;
    let tokio_rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    camdeck_app::mcp_http::ensure_token(store.as_ref()).expect("token");
    let states: camdeck_app::ui::bridges::StateLookup = Arc::new(|_| None);
    let login_steps = Arc::new(Mutex::new(HashMap::new()));
    let bridges_root = home.path().join("bridges");
    let exe_dir = home.path().join("app");
    std::fs::create_dir_all(&exe_dir).expect("exe dir");
    let mcpb = camdeck_app::ui::mcp_connect::mcpb_path(&exe_dir);
    if with_file {
        std::fs::write(&mcpb, b"PK").expect("write the extension");
    }
    let mut mem = mcp_settings();
    mem.set_mcp_desktop(camdeck_app::ui::mcp_connect::DesktopInstall::new(
        opener, mcpb,
    ));
    let initial = DesktopHs {
        state,
        mem,
        toasts: camdeck_app::ui::toast::ToastHost::default(),
    };
    let mut harness = Harness::builder()
        .with_size(egui::vec2(760.0, 2400.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            move |ui, hs: &mut DesktopHs| {
                let _home = &home;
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
                let _ = hs.toasts.show(ui.ctx(), &[]);
            },
            initial,
        );
    harness.run();
    harness
}

#[test]
fn the_install_button_is_found_by_its_accessible_name() {
    let _restore = setup_english_dark();
    for lang in [Lang::En, Lang::Vi] {
        i18n::set_lang(lang);
        let h = desktop_harness(FakeOpener::new(false), true);
        let _ = h.get_by_role_and_label(Role::Button, i18n::t(Key::McpDesktopInstall));
        let _ = h.get_by_label(i18n::t(Key::McpDesktopTitle));
        assert!(
            h.query_by_label(i18n::t(Key::McpDesktopMissing)).is_none(),
            "no missing-file note when the file is there"
        );
    }
    i18n::set_lang(Lang::En);
    assert_eq!(i18n::t(Key::McpDesktopInstall), "Install in Claude Desktop");
}

#[test]
fn clicking_install_opens_the_extension_once() {
    let _restore = setup_english_dark();
    let opener = FakeOpener::new(false);
    let mut h = desktop_harness(opener.clone(), true);
    assert!(opener.opened().is_empty(), "nothing opens by itself");
    h.get_by_role_and_label(Role::Button, i18n::t(Key::McpDesktopInstall))
        .click();
    h.run();
    let opened = opener.opened();
    assert_eq!(opened.len(), 1, "one click opens the file once: {opened:?}");
    assert!(
        opened[0].ends_with("peeper.mcpb"),
        "the extension file is opened: {:?}",
        opened[0]
    );
    assert!(opened[0].is_file(), "the file that was opened exists");
    assert!(
        h.state().toast_texts().is_empty(),
        "a good open shows no error"
    );
}

#[test]
fn the_steps_name_the_port_and_the_copy_token_button() {
    let _restore = setup_english_dark();
    let h = desktop_harness(FakeOpener::new(false), true);
    let _ = h.get_by_label(i18n::t(Key::McpDesktopStep1));
    let _ = h.get_by_label(&i18n::mcp_desktop_step2(50123));
    // The step sends the user to the Copy token button, which is on the same page.
    let _ = h.get_by_role_and_label(Role::Button, "Copy token");
}

#[test]
fn a_missing_extension_shows_the_note_and_no_install_button() {
    let _restore = setup_english_dark();
    for lang in [Lang::En, Lang::Vi] {
        i18n::set_lang(lang);
        let opener = FakeOpener::new(false);
        let h = desktop_harness(opener.clone(), false);
        let _ = h.get_by_label(i18n::t(Key::McpDesktopTitle));
        let _ = h.get_by_label(i18n::t(Key::McpDesktopMissing));
        assert!(
            h.query_by_role_and_label(Role::Button, i18n::t(Key::McpDesktopInstall))
                .is_none(),
            "no Install button without the file"
        );
        assert!(opener.opened().is_empty());
    }
}

#[test]
fn no_text_names_the_stdio_helper() {
    let _restore = setup_english_dark();
    for lang in [Lang::En, Lang::Vi] {
        i18n::set_lang(lang);
        for with_file in [true, false] {
            let h = desktop_harness(FakeOpener::new(false), with_file);
            for gone in ["peeper-mcp", "stdio", "pipe"] {
                assert!(
                    h.query_by_label_contains(gone).is_none(),
                    "{gone:?} is on screen ({lang:?}, file: {with_file})"
                );
            }
        }
    }
}

#[test]
fn the_http_blocks_come_before_claude_desktop() {
    let _restore = setup_english_dark();
    let h = desktop_harness(FakeOpener::new(false), true);
    let top = |text: &str| h.get_by_label_contains(text).rect().top();
    let claude_code = top("claude mcp add --transport http peeper");
    let codex = top("codex mcp add peeper");
    let cursor = top("${env:PEEPER_MCP_TOKEN}");
    let gemini = top("httpUrl");
    let desktop = h.get_by_label(i18n::t(Key::McpDesktopTitle)).rect().top();
    let install = h
        .get_by_role_and_label(Role::Button, i18n::t(Key::McpDesktopInstall))
        .rect()
        .top();
    assert!(claude_code < codex, "Claude Code, then Codex");
    assert!(codex < cursor, "then Cursor");
    assert!(cursor < gemini, "then Gemini CLI");
    assert!(
        gemini < desktop,
        "Claude Desktop comes after every HTTP block"
    );
    assert!(desktop < install, "its title is above its button");
}

#[test]
fn the_generated_text_never_holds_the_token() {
    let _restore = setup_english_dark();
    let h = desktop_harness(FakeOpener::new(false), true);
    assert!(
        h.query_by_label_contains("pmcp_").is_none(),
        "no token anywhere before Reveal, in any block"
    );
}

#[test]
fn a_failed_open_shows_an_error_toast() {
    let _restore = setup_english_dark();
    let opener = FakeOpener::new(true);
    let mut h = desktop_harness(opener.clone(), true);
    h.get_by_role_and_label(Role::Button, i18n::t(Key::McpDesktopInstall))
        .click();
    h.step();
    h.step();
    assert_eq!(opener.opened().len(), 1);
    assert_eq!(
        h.state().toast_texts(),
        vec![i18n::t(Key::McpDesktopOpenFailed).to_owned()],
        "the user is told the file did not open"
    );
}

// ---- w4-settings: storage folder picker ----

/// A folder dialog that answers with a fixed result and remembers that it was asked. While
/// `hold` is set it waits, as if the user were still choosing.
struct FakeFolderPicker {
    answer: Option<PathBuf>,
    asked: Mutex<u32>,
    hold: std::sync::atomic::AtomicBool,
    answered: std::sync::atomic::AtomicBool,
}

impl FakeFolderPicker {
    fn new(answer: Option<PathBuf>, hold: bool) -> Arc<Self> {
        Arc::new(Self {
            answer,
            asked: Mutex::new(0),
            hold: std::sync::atomic::AtomicBool::new(hold),
            answered: std::sync::atomic::AtomicBool::new(false),
        })
    }

    fn asked(&self) -> u32 {
        self.asked.lock().map(|n| *n).unwrap_or(0)
    }

    /// Waits (up to about two seconds) until the dialog has answered on its worker thread.
    fn wait_answered(&self) {
        for _ in 0..400 {
            if self.answered.load(std::sync::atomic::Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // Give the worker time to hand the answer to the slot.
        std::thread::sleep(std::time::Duration::from_millis(30));
    }

    fn release(&self) {
        self.hold.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

impl camdeck_app::ui::folder_picker::FolderPicker for FakeFolderPicker {
    fn pick(
        &self,
        _start: Option<&Path>,
        _owner: Option<camdeck_app::ui::folder_picker::Owner>,
    ) -> Option<PathBuf> {
        if let Ok(mut n) = self.asked.lock() {
            *n += 1;
        }
        for _ in 0..2000 {
            if !self.hold.load(std::sync::atomic::Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        self.answered
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self.answer.clone()
    }
}

struct PickerHs {
    state: AppState,
    mem: SettingsState,
    msgs: Vec<Msg>,
    /// Whether Settings is shown; false stands for a closed Settings window.
    open: bool,
}

/// Settings > Storage with `picker` as the folder dialog.
#[allow(clippy::expect_used)] // a test helper: a failed setup should panic
fn picker_harness(picker: Arc<FakeFolderPicker>) -> Harness<'static, PickerHs> {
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
    let mut mem = SettingsState::default();
    mem.section = SettingsSection::Storage;
    mem.set_folder_picker(picker);
    let initial = PickerHs {
        state,
        mem,
        msgs: Vec::new(),
        open: true,
    };
    let mut harness = Harness::builder()
        .with_size(egui::vec2(760.0, 900.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            move |ui, hs: &mut PickerHs| {
                let _home = &home;
                if !hs.open {
                    return;
                }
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
                hs.msgs.extend(msgs);
            },
            initial,
        );
    harness.run();
    harness
}

fn snapshot_field(harness: &Harness<'_, PickerHs>) -> String {
    harness
        .get_by_role_and_label(Role::TextInput, i18n::t(Key::SettingsSnapshotsDir))
        .value()
        .unwrap_or_default()
}

/// Steps frames until `done` holds or about a second has passed.
fn step_until(harness: &mut Harness<'_, PickerHs>, done: impl Fn(&PickerHs) -> bool) {
    for _ in 0..200 {
        harness.step();
        if done(harness.state()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    harness.run();
}

/// Closes Settings, then opens it again the way the app does (`request_focus` on open).
fn close_settings(harness: &mut Harness<'_, PickerHs>) {
    harness.state_mut().open = false;
    harness.run();
}

fn reopen_settings(harness: &mut Harness<'_, PickerHs>) {
    let hs = harness.state_mut();
    hs.open = true;
    hs.mem.request_focus();
    harness.run();
}

/// Clicks the snapshot folder's Browse… and waits until the (held) dialog is open.
#[allow(clippy::expect_used)] // a test helper: a missing button should panic
fn open_snapshot_dialog(harness: &mut Harness<'_, PickerHs>, picker: &Arc<FakeFolderPicker>) {
    harness
        .get_all_by_role_and_label(Role::Button, i18n::t(Key::SettingsBrowse))
        .next()
        .expect("the snapshot field has a Browse… button")
        .click();
    let p = picker.clone();
    step_until(harness, move |_| p.asked() > 0);
}

/// Opens Settings > Storage with `answer` as the folder dialog's reply, clicks the snapshot
/// folder's Browse…, and waits for the worker thread to answer.
fn browse_snapshot_folder(answer: Option<PathBuf>) -> (Vec<Msg>, String, u32) {
    let _restore = setup_english_dark();
    let picker = FakeFolderPicker::new(answer, false);
    let mut harness = picker_harness(picker.clone());
    let field_before = snapshot_field(&harness);

    let browse = i18n::t(Key::SettingsBrowse);
    let buttons: Vec<_> = harness
        .get_all_by_role_and_label(Role::Button, browse)
        .collect();
    assert_eq!(buttons.len(), 2, "both folder fields offer Browse…");
    buttons[0].click();
    let p = picker.clone();
    step_until(&mut harness, move |hs| p.asked() > 0 && !hs.msgs.is_empty());
    let field_after = snapshot_field(&harness);
    let msgs = std::mem::take(&mut harness.state_mut().msgs);
    // Cancel must keep the text exactly as it was.
    if msgs.is_empty() {
        assert_eq!(
            field_after, field_before,
            "a cancelled pick keeps the old folder"
        );
    }
    (msgs, field_after, picker.asked())
}

/// Settings item 12: a folder picked in the dialog is filled in and applied.
#[test]
fn storage_browse_applies_the_picked_folder() {
    let picked = accepted_folder("PickedSnaps");
    let (msgs, field, asked) = browse_snapshot_folder(Some(PathBuf::from(&picked)));
    assert_eq!(asked, 1);
    assert_eq!(field, picked);
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Msg::SetSnapshotDir(Some(p)) if p == Path::new(&picked))),
        "the picked folder is applied"
    );
}

/// Settings item 12: cancelling the dialog changes nothing.
#[test]
fn storage_browse_cancel_keeps_the_old_folder() {
    let (msgs, _field, asked) = browse_snapshot_folder(None);
    assert_eq!(asked, 1);
    assert!(
        !msgs.iter().any(|m| matches!(m, Msg::SetSnapshotDir(_))),
        "a cancelled pick sends nothing"
    );
}

/// While one folder dialog is open, neither field offers another, and a folder picked after the
/// user moved to another tab is still applied right away (not on the next visit to Storage).
#[test]
#[allow(clippy::expect_used)]
fn storage_browse_survives_a_tab_switch_and_blocks_a_second_dialog() {
    let _restore = setup_english_dark();
    let picked = accepted_folder("PickedLater");
    let picker = FakeFolderPicker::new(Some(PathBuf::from(&picked)), true);
    let mut harness = picker_harness(picker.clone());
    let browse = i18n::t(Key::SettingsBrowse);
    harness
        .get_all_by_role_and_label(Role::Button, browse)
        .next()
        .expect("the snapshot field has a Browse… button")
        .click();
    let p = picker.clone();
    step_until(&mut harness, move |_| p.asked() > 0);
    let disabled = harness
        .get_all_by_role_and_label(Role::Button, browse)
        .filter(|b| b.accesskit_node().is_disabled())
        .count();
    assert_eq!(disabled, 2, "both Browse… actions wait for the open dialog");

    harness.state_mut().mem.section = SettingsSection::Appearance;
    harness.run();
    picker.release();
    step_until(&mut harness, |hs| !hs.msgs.is_empty());
    assert!(
        harness
            .state()
            .msgs
            .iter()
            .any(|m| matches!(m, Msg::SetSnapshotDir(Some(p)) if p == Path::new(&picked))),
        "the folder picked while on another tab is applied"
    );
    assert_eq!(picker.asked(), 1);
}

/// A folder picked after Settings was closed is dropped: reopening Settings must not quietly
/// change the snapshot folder.
#[test]
fn storage_browse_drops_a_pick_that_finishes_after_settings_closed() {
    let _restore = setup_english_dark();
    let picker = FakeFolderPicker::new(Some(PathBuf::from(accepted_folder("TooLate"))), true);
    let mut harness = picker_harness(picker.clone());
    let before = snapshot_field(&harness);
    open_snapshot_dialog(&mut harness, &picker);

    close_settings(&mut harness);
    picker.release();
    picker.wait_answered();
    harness.run();
    reopen_settings(&mut harness);
    harness.run();

    assert!(
        !harness
            .state()
            .msgs
            .iter()
            .any(|m| matches!(m, Msg::SetSnapshotDir(_))),
        "a pick finished while Settings was closed is not applied"
    );
    assert_eq!(
        snapshot_field(&harness),
        before,
        "the field keeps its folder"
    );
}

/// Closing and reopening Settings is the way out of a dialog that never comes back: Browse… is
/// usable again, and the old dialog's late answer is ignored.
#[test]
fn storage_browse_is_free_again_after_reopening_settings() {
    let _restore = setup_english_dark();
    let picker = FakeFolderPicker::new(Some(PathBuf::from(accepted_folder("Stuck"))), true);
    let mut harness = picker_harness(picker.clone());
    open_snapshot_dialog(&mut harness, &picker);

    close_settings(&mut harness);
    reopen_settings(&mut harness);
    let disabled = harness
        .get_all_by_role_and_label(Role::Button, i18n::t(Key::SettingsBrowse))
        .filter(|b| b.accesskit_node().is_disabled())
        .count();
    assert_eq!(disabled, 0, "both Browse… actions work again");

    picker.release();
    picker.wait_answered();
    harness.run();
    harness.run();
    assert!(
        !harness
            .state()
            .msgs
            .iter()
            .any(|m| matches!(m, Msg::SetSnapshotDir(_))),
        "the abandoned dialog's answer is ignored"
    );
}

/// The 1/4/9/16 layout switch in the header is a radio group: four radio buttons, one selected,
/// each a hit target of at least 28 px.
#[test]
fn the_header_layout_switch_is_a_radio_group_with_one_selected_layout() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let (state, _) = state_with_camera(env.data_dir.root());
    let mut harness = whole_window(&env, state);
    harness.run();
    let label = i18n::grid_layout(4);
    let four = harness
        .query_by_role_and_label(Role::RadioButton, &label)
        .unwrap_or_else(|| panic!("the {label:?} layout is a radio button"));
    assert!(four.rect().height() >= 28.0, "a 28 px hit target");
    let picked = [1u8, 4, 9, 16]
        .into_iter()
        .filter(|n| {
            harness
                .query_by_role_and_label(Role::RadioButton, &i18n::grid_layout(*n))
                .is_some_and(|b| b.accesskit_node().toggled() == Some(Toggled::True))
        })
        .count();
    assert_eq!(picked, 1, "exactly one layout is selected");
}

// ---- #5 tile More menu insets ----

/// Opens the More menu of one tile with the detection area section (editable), the preset
/// schedule and the device sheet rows. Returns the harness and the popup's outer rect.
#[allow(clippy::expect_used)] // a test helper: a failed setup should panic
fn open_more_menu_with_area() -> (Harness<'static>, egui::Rect) {
    use camdeck_app::ui::audio::{self, MoreMenu, TileAudio};
    use camdeck_app::ui::theme::size;

    let home = tempfile::tempdir().expect("tempdir");
    let (state, id) = state_with_camera(home.path());
    let more = MoreMenu {
        device: true,
        preset_schedule: true,
        area: Some(AreaOffer::Editable),
        ..MoreMenu::audio(TileAudio::None)
    };
    let popup = audio::more_popup_id(&id);
    let mut open = false;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(820.0, 620.0))
        .with_context_setup(install_app_look)
        .build_ui(move |ui| {
            let _home = &home;
            let (_, now) = audio::show_sized(ui, &state, &id, &more, size::ICON_BUTTON, open);
            open = now;
        });
    harness.run();
    harness.get_by_label(i18n::tile_more()).click();
    for _ in 0..4 {
        harness.run();
    }
    let area = harness
        .ctx
        .memory(|m| m.area_rect(popup))
        .expect("the More menu is open");
    (harness, area)
}

/// The rect of the first `Role::Label` node whose text is `text`.
fn label_rect(harness: &Harness<'_>, text: &str) -> egui::Rect {
    harness
        .query_all_by_label(text)
        .find(|n| n.accesskit_node().role() == Role::Label)
        .unwrap_or_else(|| panic!("a label {text:?}"))
        .rect()
}

#[test]
fn tile_more_menu_rows_are_inset_from_the_menu_frame_by_the_menu_padding() {
    use camdeck_app::ui::theme::size;

    let _restore = setup_english_dark();
    let (harness, area) = open_more_menu_with_area();
    let rows: Vec<egui::Rect> = harness
        .query_all_by_role(Role::MenuItem)
        .map(|n| n.rect())
        .collect();
    assert_eq!(rows.len(), 3, "edit area, preset schedule, device sheet");
    for r in &rows {
        let ctxt = format!("row {r:?} in menu {area:?}");
        assert!(
            r.left() - area.left() >= size::MENU_PAD,
            "left inset: {ctxt}"
        );
        assert!(
            area.right() - r.right() >= size::MENU_PAD,
            "right inset: {ctxt}"
        );
        assert!(r.top() - area.top() >= size::MENU_PAD, "top inset: {ctxt}");
        assert!(
            area.bottom() - r.bottom() >= size::MENU_PAD,
            "bottom inset: {ctxt}"
        );
    }
    // The text content of the menu sits further in than the rows, never on the frame.
    for text in [i18n::t(Key::AreaGroup), i18n::t(Key::AreaShow)] {
        let r = label_rect(&harness, text);
        assert!(
            r.left() - area.left() >= size::MENU_PAD + size::MENU_ROW_INSET,
            "{text:?} at {r:?} sits on the menu edge {area:?}"
        );
    }
    let switch = harness
        .get_by_role_and_label(Role::Switch, i18n::t(Key::AreaShow))
        .rect();
    assert!(
        area.right() - switch.right() >= size::MENU_PAD + size::MENU_ROW_INSET,
        "the switch {switch:?} sits on the menu edge {area:?}"
    );
}

#[test]
fn edit_detection_area_row_lines_up_with_the_other_menu_rows() {
    use camdeck_app::ui::theme::size;

    let _restore = setup_english_dark();
    let (harness, _area) = open_more_menu_with_area();
    let row = |label: &str| {
        harness
            .query_by_role_and_label(Role::MenuItem, label)
            .unwrap_or_else(|| panic!("menu row {label:?}"))
            .rect()
    };
    let edit = row(i18n::t(Key::AreaEdit));
    let device = row(i18n::t(Key::DeviceSheet));
    let schedule = row(i18n::t(Key::PresetScheduleTitle));
    for sibling in [device, schedule] {
        assert!(
            (edit.left() - sibling.left()).abs() < 0.5
                && (edit.width() - sibling.width()).abs() < 0.5
                && (edit.height() - sibling.height()).abs() < 0.5,
            "edit row {edit:?} vs sibling {sibling:?}"
        );
    }
    assert!((edit.height() - size::MENU_ITEM_H).abs() < 0.5, "{edit:?}");
    // The row's icon starts MENU_ROW_INSET in; the section heading and the switch label above
    // it start on the same line.
    let icon_left = edit.left() + size::MENU_ROW_INSET;
    for text in [i18n::t(Key::AreaGroup), i18n::t(Key::AreaShow)] {
        let r = label_rect(&harness, text);
        assert!(
            (r.left() - icon_left).abs() < 0.5,
            "{text:?} starts at {} but the edit row's icon at {icon_left}",
            r.left()
        );
    }
}

// ---- #16 copy button in block ----

/// The Connect panel (seven setups plus the URL block) on its own, wide enough for one line each.
fn connect_panel_16() -> Harness<'static> {
    use camdeck_app::ui::mcp_connect::{self, DesktopInstall};

    let desktop = DesktopInstall::new(
        FakeOpener::new(false),
        PathBuf::from("no-such-dir/peeper.mcpb"),
    );
    let mut harness = Harness::builder()
        .with_size(egui::vec2(760.0, 2000.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui(move |ui| mcp_connect::panel(ui, 50123, &desktop));
    harness.run();
    harness
}

/// The smallest `Group` node that holds `inner`: the code block drawn around a copy button.
fn enclosing_group_16<S>(harness: &Harness<'_, S>, inner: egui::Rect) -> Option<egui::Rect> {
    harness
        .query_all_by_role(Role::Group)
        .map(|g| g.rect())
        .filter(|g| g.contains_rect(inner))
        .min_by(|a, b| a.area().total_cmp(&b.area()))
}

/// The copy button of the block captioned `caption` sits one padding (plus the 1 px border) in
/// from the block's top-right corner.
fn assert_copy_in_top_right_corner_16<S>(harness: &Harness<'_, S>, caption: Key) {
    use camdeck_app::ui::theme::space;

    let name = i18n::copy_what(i18n::t(caption));
    let button = harness.get_by_role_and_label(Role::Button, &name).rect();
    let block = enclosing_group_16(harness, button)
        .unwrap_or_else(|| panic!("{name:?} is not inside a code block"));
    let eps = 0.75;
    let inset = space::SM + 1.0;
    assert!(
        (block.right() - button.right() - inset).abs() <= eps,
        "{name:?}: right edge {} sits one padding in from the block's {}",
        button.right(),
        block.right()
    );
    assert!(
        (button.top() - block.top() - inset).abs() <= eps,
        "{name:?}: top {} sits one padding below the block's {}",
        button.top(),
        block.top()
    );
    assert!(
        button.bottom() <= block.bottom() - inset + eps,
        "{name:?}: the button stays inside the block"
    );
}

#[test]
fn every_connect_block_has_its_copy_button_in_its_top_right_corner_16() {
    let _restore = setup_english_dark();
    let harness = connect_panel_16();
    for caption in [
        Key::McpHttpClaudeCode,
        Key::McpHttpClaudeCodeJson,
        Key::McpCodex,
        Key::McpHttpCursor,
        Key::McpHttpVsCode,
        Key::McpGemini,
    ] {
        assert_copy_in_top_right_corner_16(&harness, caption);
    }
}

#[test]
fn the_server_address_block_has_its_copy_button_in_its_top_right_corner_16() {
    let _restore = setup_english_dark();
    let harness = desktop_harness(FakeOpener::new(false), true);
    assert_copy_in_top_right_corner_16(&harness, Key::McpHttpUrl);
}

#[test]
fn connect_block_text_does_not_run_under_its_copy_button_16() {
    use camdeck_app::ui::theme::space;

    let _restore = setup_english_dark();
    let harness = connect_panel_16();
    let name = i18n::copy_what(i18n::t(Key::McpHttpClaudeCode));
    let button = harness.get_by_role_and_label(Role::Button, &name).rect();
    let block = enclosing_group_16(&harness, button)
        .unwrap_or_else(|| panic!("the button is inside a code block"));
    let text: Vec<egui::Rect> = harness
        .query_all_by_role(Role::Label)
        .map(|l| l.rect())
        .filter(|l| block.contains_rect(*l))
        .collect();
    assert!(!text.is_empty(), "the block holds its snippet text");
    for t in text {
        assert!(
            t.right() <= button.left() - space::SM + 0.75,
            "text ending at {} runs under the button starting at {}",
            t.right(),
            button.left()
        );
    }
}

#[test]
fn token_action_buttons_are_a_gap_token_apart_16() {
    use camdeck_app::ui::theme::space;

    let _restore = setup_english_dark();
    let h = desktop_harness(FakeOpener::new(false), true);
    let mut rects: Vec<(String, egui::Rect)> = [
        i18n::t(Key::McpHttpReveal),
        i18n::t(Key::McpHttpCopyToken),
        i18n::t(Key::McpHttpRegenerate),
    ]
    .into_iter()
    .map(|name| {
        (
            name.to_owned(),
            h.get_by_role_and_label(Role::Button, name).rect(),
        )
    })
    .collect();
    rects.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
    for pair in rects.windows(2) {
        let ((a_name, a), (b_name, b)) = (&pair[0], &pair[1]);
        assert!(
            // The text button is 28 px and the icon button 30 px high, so their centres differ by 1.
            (a.center().y - b.center().y).abs() < 2.0,
            "{a_name:?} {a:?} and {b_name:?} {b:?} share one row"
        );
        assert!(
            b.left() - a.right() >= space::SM - 0.01,
            "{a_name:?} -> {b_name:?}: gap {} is under the {} px token",
            b.left() - a.right(),
            space::SM
        );
    }
}

// ---- #5 review: separators inside the inset settings section ----

/// The x span of every horizontal line segment painted inside `area` (the menu separators).
fn separator_spans(harness: &Harness<'_>, area: egui::Rect) -> Vec<(f32, f32)> {
    let mut spans = Vec::new();
    for clipped in &harness.output().shapes {
        if let egui::Shape::LineSegment { points, .. } = &clipped.shape {
            let (a, b) = (points[0], points[1]);
            let horizontal = (a.y - b.y).abs() < 0.5 && (a.x - b.x).abs() > area.width() / 2.0;
            if horizontal && area.contains(a) && area.contains(b) {
                spans.push((a.x.min(b.x), a.x.max(b.x)));
            }
        }
    }
    spans
}

#[test]
#[allow(clippy::expect_used)] // a failed setup should panic
fn every_separator_in_the_tile_more_menu_has_the_same_width() {
    use camdeck_app::ui::audio::{self, MoreMenu, OfferedSettings, TileAudio};
    use camdeck_app::ui::theme::size;
    use camdeck_core::caps::NightVisionMode;

    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let (state, id) = state_with_camera(home.path());
    let more = MoreMenu {
        device: true,
        preset_schedule: true,
        settings: OfferedSettings {
            human: true,
            night_vision: vec![NightVisionMode::Smart, NightVisionMode::Ir],
            defence_mode: true,
            ..OfferedSettings::default()
        },
        ..MoreMenu::audio(TileAudio::None)
    };
    let popup = audio::more_popup_id(&id);
    let mut open = false;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(820.0, 900.0))
        .with_context_setup(install_app_look)
        .build_ui(move |ui| {
            let _home = &home;
            let (_, now) = audio::show_sized(ui, &state, &id, &more, size::ICON_BUTTON, open);
            open = now;
        });
    harness.run();
    harness.get_by_label(i18n::tile_more()).click();
    for _ in 0..4 {
        harness.run();
    }
    let area = harness
        .ctx
        .memory(|m| m.area_rect(popup))
        .expect("the More menu is open");
    let spans = separator_spans(&harness, area);
    // Detection | night vision | defence schedule inside the settings section, plus the
    // separators between the menu's sections.
    assert!(spans.len() >= 3, "found the separators: {spans:?}");
    let (left, right) = spans[0];
    for &(l, r) in &spans {
        assert!(
            (l - left).abs() < 0.5 && (r - right).abs() < 0.5,
            "separators differ in width: {spans:?}"
        );
    }
}

/// Connect Orca: the panel shows the Orca step with its own named copy button, next to the others.
#[test]
fn the_connect_panel_has_a_connect_orca_entry_with_its_copy_button() {
    use camdeck_app::ui::mcp_connect::{self, DesktopInstall};

    let _restore = setup_english_dark();
    let desktop = DesktopInstall::new(
        FakeOpener::new(false),
        PathBuf::from("no-such-dir/peeper.mcpb"),
    );
    let mut harness = Harness::builder()
        .with_size(egui::vec2(760.0, 2000.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui(move |ui| mcp_connect::panel(ui, 50123, &desktop));
    harness.run();

    let caption = i18n::t(Key::McpOrca);
    assert!(caption.starts_with("Orca:"), "{caption}");
    let _ = harness.get_by_label(caption);
    assert_eq!(
        harness
            .query_all_by_role_and_label(Role::Button, &i18n::copy_what(caption))
            .count(),
        1,
        "the Orca step has one copy button named after it"
    );
}

/// Playback UI DNA integration test: header & playbar controls meet 28 px minimum hit targets,
/// expose AccessKit roles and selected states (source radio group, speed radio buttons, event
/// chips, timeline slider), and lay out left-to-right matching Tab order.
#[test]
fn playback_screen_exposes_accesskit_roles_hit_targets_and_left_to_right_order() {
    use camdeck_app::state::{AlarmView, PlaybackState, PlaybackStatus};
    use camdeck_core::caps::EventKind;
    use camdeck_core::ids::AlarmId;

    let _restore = setup_english_dark();
    let env = Env::new();
    let (mut state, id) = state_with_camera(env.data_dir.root());
    let day_start: i64 = 1_760_000_000;
    let alarm_t = day_start + 4_000;
    state.playback = Some(PlaybackState {
        device: id.clone(),
        day: (2025, 10, 9),
        day_start_unix: day_start,
        status: PlaybackStatus::Ready,
        segments: vec![(day_start + 3_600, day_start + 7_200)],
        playing: Some((day_start + 3_600, day_start + 7_200)),
        request_id: 1,
        cloud_segments: vec![(day_start + 10_000, day_start + 14_000)],
        alarm_unix: Some(alarm_t),
        paused: None,
        selection: Some((day_start + 3_800, day_start + 4_200)),
        open_gen: 1,
    });
    state.notifications.alarms.push(AlarmView {
        id: AlarmId::new("a1"),
        device_id: id,
        camera_name: "Front Gate".into(),
        kind: EventKind::Person,
        at: std::time::UNIX_EPOCH + std::time::Duration::from_secs(alarm_t as u64),
        has_picture: false,
        read: false,
        detail: None,
    });

    let mut harness = whole_window(&env, state);
    harness.run();

    // Header: Prev -> Next -> Today -> SD -> Cloud -> Close, all >= 28x28.
    let sd_name = format!("{}: {}", i18n::pb_source_group(), i18n::pb_source_sd());
    let cloud_name = format!("{}: {}", i18n::pb_source_group(), i18n::pb_source_cloud());
    let header_specs: Vec<(Role, String)> = vec![
        (Role::Button, i18n::playback_prev_day().to_owned()),
        (Role::Button, i18n::playback_next_day().to_owned()),
        (Role::Button, i18n::playback_today().to_owned()),
        (Role::RadioButton, sd_name.clone()),
        (Role::RadioButton, cloud_name.clone()),
        (Role::Button, i18n::pb_header_close().to_owned()),
    ];
    let mut header_xs = Vec::new();
    for (role, label) in &header_specs {
        let node = harness.get_by_role_and_label(*role, label);
        let r = node.rect();
        assert!(
            r.width() >= 28.0 && r.height() >= 28.0,
            "header control {label:?} below 28x28: {r:?}"
        );
        header_xs.push(r.center().x);
    }
    assert!(
        header_xs.windows(2).all(|w| w[0] < w[1]),
        "header controls must sit left-to-right: {header_xs:?}"
    );

    // Source radio group & selected states.
    assert!(
        harness
            .query_by_role_and_label(Role::RadioGroup, i18n::pb_source_group())
            .is_some(),
        "source radio group exposed"
    );
    assert_eq!(
        harness
            .get_by_role_and_label(Role::RadioButton, &sd_name)
            .accesskit_node()
            .toggled(),
        Some(Toggled::True)
    );
    assert_eq!(
        harness
            .get_by_role_and_label(Role::RadioButton, &cloud_name)
            .accesskit_node()
            .toggled(),
        Some(Toggled::False)
    );

    // Header title is exposed as an accessible Label with its full text.
    let full_title = i18n::pb_header_title("Front Gate");
    assert!(
        harness
            .query_all_by_role(Role::Label)
            .any(|n| n.accesskit_node().value().as_deref() == Some(full_title.as_str())),
        "playback header title {full_title:?} must be exposed in AccessKit"
    );

    // Speed chips: named RadioGroup + RadioButtons with 1x selected and height >= 28.
    assert!(
        harness
            .query_by_role_and_label(Role::RadioGroup, i18n::playback_speed_group())
            .is_some(),
        "speed radio group must be named"
    );
    for (lbl, want) in [
        (i18n::playback_speed_half(), Toggled::False),
        ("1×", Toggled::True),
        ("2×", Toggled::False),
        ("4×", Toggled::False),
    ] {
        let node = harness.get_by_role_and_label(Role::RadioButton, lbl);
        let r = node.rect();
        assert!(
            r.width() >= 28.0 && r.height() >= 28.0,
            "speed chip {lbl:?} below 28x28: {r:?}"
        );
        assert_eq!(node.accesskit_node().toggled(), Some(want));
    }

    // Playbar controls left-to-right.
    let playbar_labels = [
        i18n::playback_back_10(),
        i18n::playback_pause(),
        i18n::playback_forward_10(),
        i18n::playback_play_selection(),
        i18n::playback_clear_selection(),
        i18n::playback_refresh(),
        i18n::playback_snapshot(),
    ];
    let playbar_xs: Vec<f32> = playbar_labels
        .iter()
        .map(|l| {
            harness
                .get_by_role_and_label(Role::Button, l)
                .rect()
                .center()
                .x
        })
        .collect();
    assert!(
        playbar_xs.windows(2).all(|w| w[0] < w[1]),
        "playbar controls must sit left-to-right: {playbar_xs:?}"
    );

    // Timeline track exposes Role::Slider with numeric value, min, max and formatted time.
    let track_label = format!(
        "{} · {}",
        i18n::playback(),
        i18n::playback_segments_count(1)
    );
    let track = harness.get_by_role_and_label(Role::Slider, &track_label);
    assert!(track.rect().height() >= 28.0);
    let track_node = track.accesskit_node();
    assert_eq!(track_node.min_numeric_value(), Some(0.0));
    assert_eq!(track_node.max_numeric_value(), Some(86_400.0));
    assert_eq!(track_node.numeric_value(), Some(3_600.0));
    assert_eq!(track_node.value().as_deref(), Some("01:00:00"));

    // Active event chip exposes selected state and >= 28 px height.
    let event_label = format!("{} 01:06", i18n::event_kind_label(&EventKind::Person));
    let ev = harness.get_by_role_and_label(Role::Button, &event_label);
    assert!(ev.rect().height() >= 28.0);
    assert_eq!(ev.accesskit_node().toggled(), Some(Toggled::True));

    // Focusing the timeline slider and pressing ArrowRight steps playback forward.
    harness
        .get_by_role_and_label(Role::Slider, &track_label)
        .focus();
    harness.run();
    harness.state_mut().msgs.clear();
    harness.key_press(EguiKey::ArrowRight);
    harness.run();
    assert!(
        harness.state().msgs.iter().any(|m| matches!(
            m,
            Msg::PlaybackPlay {
                from_unix,
                to_unix
            } if *from_unix == day_start + 3_610 && *to_unix == day_start + 7_200
        )),
        "ArrowRight on focused timeline slider should step forward: {:?}",
        harness.state().msgs
    );
}

/// Playback error state card places Secondary ("Back to live") left of Primary ("Retry")
/// per UI DNA §3.3.
#[test]
fn playback_failed_card_orders_secondary_before_primary() {
    use camdeck_app::state::{PlaybackState, PlaybackStatus};

    let _restore = setup_english_dark();
    let env = Env::new();
    let (mut state, id) = state_with_camera(env.data_dir.root());
    state.playback = Some(PlaybackState {
        device: id,
        day: (2025, 10, 9),
        day_start_unix: 1_760_000_000,
        status: PlaybackStatus::Failed("timed out".into()),
        segments: Vec::new(),
        playing: None,
        request_id: 1,
        cloud_segments: Vec::new(),
        alarm_unix: None,
        paused: None,
        selection: None,
        open_gen: 1,
    });
    let mut harness = whole_window(&env, state);
    harness.run();
    let retry = harness
        .get_by_role_and_label(Role::Button, i18n::retry())
        .rect();
    let back = harness
        .query_all_by_role_and_label(Role::Button, i18n::playback_back_to_live())
        .map(|n| n.rect())
        .find(|r| (r.center().y - retry.center().y).abs() < 4.0)
        .expect("Back to live button in the failed state card row");
    assert!(
        back.center().x < retry.center().x,
        "Secondary must sit left of Primary: back={back:?} retry={retry:?}"
    );
}

/// ADR-0056: Opening the PTZ preset picker on a tile renders the two-column thumbnail card grid
/// with unique AccessKit button labels, inline rename (Escape cancels without closing popup;
/// Save commits `Msg::RenamePreset`), Delete, and Save position actions.
#[test]
fn preset_thumbnail_picker_inline_rename_and_actions_work_via_accesskit() {
    use camdeck_app::state::ThumbPixels;
    use camdeck_app::ui::theme::{self, ThemeMode};

    let _restore = setup_english_dark();
    for (mode, accent) in [
        (ThemeMode::Dark, AccentPref::Blue),
        (ThemeMode::Light, AccentPref::Rose),
    ] {
        theme::set_mode(mode);
        theme::set_accent(accent);
        let env = Env::new();
        let (mut state, id) = state_with_camera(env.data_dir.root());
        let _ = update(&mut state, Msg::SetGrid(camdeck_config::model::Grid::G1));
        let page = state.page;
        let _ = update(
            &mut state,
            Msg::AssignTile {
                page,
                slot: 0,
                device: Some(id.clone()),
            },
        );
        let px = ThumbPixels {
            size: [4, 2],
            rgba: std::sync::Arc::from([0x60u8; 4 * 2 * 4]),
        };
        let _ = update(
            &mut state,
            Msg::PresetThumbReady {
                device: id.clone(),
                preset: PresetId::new("1"),
                pixels: px,
            },
        );
        let mut harness =
            whole_window_with(&env, still(state), egui::vec2(1024.0, 720.0), PresetTiles);
        // Hover over the tile so the PTZ overlay chrome (including the Presets trigger) shows.
        harness.hover_at(egui::pos2(540.0, 360.0));
        harness.run();

        harness
            .get_by_role_and_label(Role::ComboBox, i18n::ptz_preset())
            .click();
        harness.run();

        // Both preset cards sit side-by-side without overlapping.
        let driveway = harness
            .get_by_role_and_label(Role::Button, "Driveway")
            .rect();
        let porch = harness.get_by_role_and_label(Role::Button, "Porch").rect();
        assert!(
            driveway.max.x <= porch.min.x,
            "{mode:?}/{accent:?}: cards must not overlap: {driveway:?} vs {porch:?}"
        );

        // Inline rename: Escape cancels without closing the popup, Save commits the new name.
        let rename_btn = i18n::ptz_preset_action_for(i18n::t(Key::PtzPresetRename), "Driveway");
        harness
            .get_by_role_and_label(Role::Button, &rename_btn)
            .click();
        harness.run();
        assert!(
            harness
                .query_by_role_and_label(Role::TextInput, &rename_btn)
                .is_some(),
            "inline rename TextInput should appear"
        );
        harness.key_press(EguiKey::Escape);
        harness.run();
        assert!(
            harness
                .query_by_role_and_label(Role::Button, "Driveway")
                .is_some(),
            "first Escape cancels inline edit while keeping preset picker open"
        );

        // Clicking Save position emits Msg::OpenSavePreset.
        harness.state_mut().msgs.clear();
        harness
            .get_by_role_and_label(Role::MenuItem, i18n::t(Key::PtzPresetSave))
            .click();
        harness.run();
        assert!(
            harness.state().msgs.iter().any(|m| matches!(
                m,
                Msg::OpenSavePreset { device, default_index } if device == &id && *default_index == 3
            )),
            "Save position must open the save preset dialog: {:?}",
            harness.state().msgs
        );
    }
}

/// PTZ preset positions view modes (Cards / List / Table): segmented mode toggle persists in
/// config, List and Table render with full AccessKit semantics (List/ListItem and
/// Grid/Row/ColumnHeader/GridCell), cloud/camera source and schedule columns show accurately,
/// untrusted names strip invisible chars, and ArrowDown + Enter dispatches Goto on a fake PTZ.
#[test]
fn preset_view_modes_persist_render_list_and_table_and_keyboard_goto_works() {
    use camdeck_config::model::{
        CameraPresetSchedule, PresetScheduleEntry, PresetViewMode, ScheduleTime, Weekday,
    };

    let _restore = setup_english_dark();
    for (mode, accent) in [
        (ThemeMode::Dark, AccentPref::Blue),
        (ThemeMode::Light, AccentPref::Rose),
    ] {
        theme::set_mode(mode);
        theme::set_accent(accent);
        let env = Env::new();
        let (mut state, id) = one_up_state(env.data_dir.root());
        // Include an untrusted preset name with invisible/bidi chars + a cloud-borrowed name +
        // a scheduled preset so Table columns are exercised end to end.
        let _ = update(
            &mut state,
            Msg::PresetsLoaded(
                id.clone(),
                vec![
                    Preset {
                        id: PresetId::new("1"),
                        name: "Driveway\u{200B}\u{202E} Main Entrance Very Long Camera Label"
                            .into(),
                        position: None,
                    },
                    Preset {
                        id: PresetId::new("2"),
                        name: "Porch".into(),
                        position: None,
                    },
                ],
            ),
        );
        let _ = update(
            &mut state,
            Msg::PresetCloudNames(
                id.clone(),
                std::collections::HashSet::from([PresetId::new("2")]),
            ),
        );
        let _ = update(
            &mut state,
            Msg::SavePresetSchedule {
                device: id.clone(),
                schedule: CameraPresetSchedule {
                    enabled: true,
                    entries: vec![PresetScheduleEntry {
                        time: ScheduleTime::new(7, 0).expect("time"),
                        days: vec![Weekday::Mon, Weekday::Wed],
                        preset: 2,
                        enabled: true,
                    }],
                },
            },
        );

        let clean_first = "Driveway Main Entrance Very Long Camera Label";
        let mut harness =
            whole_window_with(&env, still(state), egui::vec2(1024.0, 720.0), TalkPtzTiles);
        harness.hover_at(egui::pos2(600.0, 360.0));
        harness.run();

        // Open preset picker: default mode is Cards.
        harness
            .get_by_role_and_label(Role::ComboBox, i18n::ptz_preset())
            .click();
        harness.run();
        let cards_btn = i18n::t(Key::PtzPresetViewCards);
        let list_btn = i18n::t(Key::PtzPresetViewList);
        let table_btn = i18n::t(Key::PtzPresetViewTable);
        assert_eq!(
            harness
                .get_by_role_and_label(Role::Button, cards_btn)
                .accesskit_node()
                .toggled(),
            Some(Toggled::True)
        );

        // Toggle to List view and verify persistence + List/ListItem AccessKit + Go button.
        harness.state_mut().msgs.clear();
        harness
            .get_by_role_and_label(Role::Button, list_btn)
            .click();
        harness.run();
        assert!(
            harness
                .state()
                .msgs
                .iter()
                .any(|m| matches!(m, Msg::SetPresetViewMode(PresetViewMode::List)))
        );
        apply_msgs(&mut harness);
        harness.run();
        assert_eq!(
            harness.state().state.to_config().ui.preset_view_mode,
            PresetViewMode::List
        );
        assert_eq!(
            harness
                .get_by_role_and_label(Role::Button, list_btn)
                .accesskit_node()
                .toggled(),
            Some(Toggled::True)
        );
        let _ = harness.get_by_role_and_label(Role::List, i18n::ptz_preset());
        let first_item = harness.get_by_role_and_label(Role::ListItem, clean_first);
        assert!(
            !first_item
                .accesskit_node()
                .label()
                .unwrap_or_default()
                .contains('\u{200B}'),
            "invisible characters must be stripped from preset names"
        );
        let go_porch = i18n::ptz_preset_action_for(i18n::t(Key::PtzPresetGo), "Porch");
        let go_rect = harness
            .get_by_role_and_label(Role::Button, &go_porch)
            .rect();
        assert!(
            go_rect.width() >= 28.0 && go_rect.height() >= 28.0,
            "Go button hit target too small: {go_rect:?}"
        );

        // Keyboard navigation in List: focus first item, ArrowDown -> Porch, Enter -> Goto(2).
        first_item.focus();
        harness.run();
        harness.state_mut().msgs.clear();
        harness.key_press(EguiKey::ArrowDown);
        harness.run();
        assert!(
            !harness
                .state()
                .msgs
                .iter()
                .any(|m| matches!(m, Msg::Ptz(_, PtzCmd::Move(_)))),
            "ArrowDown inside preset list must not pan camera"
        );
        assert!(
            harness
                .get_by_role_and_label(Role::ListItem, "Porch")
                .is_focused()
        );
        harness.key_press(EguiKey::Enter);
        harness.run();
        assert!(
            harness.state().msgs.iter().any(|m| matches!(
                m,
                Msg::Ptz(d, PtzCmd::Goto(p)) if d == &id && p == &PresetId::new("2")
            )),
            "Enter in List view must dispatch Goto(2) ({mode:?}/{accent:?})"
        );
        apply_msgs(&mut harness);
        harness.run();

        // Reopen picker and toggle to Table view: Grid semantics, 5 headers, Source + Schedule.
        harness
            .get_by_role_and_label(Role::ComboBox, i18n::ptz_preset())
            .click();
        harness.run();
        harness.state_mut().msgs.clear();
        harness
            .get_by_role_and_label(Role::Button, table_btn)
            .click();
        harness.run();
        apply_msgs(&mut harness);
        harness.run();
        assert_eq!(
            harness.state().state.to_config().ui.preset_view_mode,
            PresetViewMode::Table
        );
        let _ = harness.get_by_role_and_label(Role::Grid, i18n::ptz_preset());
        for col in [
            Key::PtzPresetColIndex,
            Key::PtzPresetColName,
            Key::PtzPresetColSource,
            Key::PtzPresetColSchedule,
            Key::PtzPresetColActions,
        ] {
            let _ = harness.get_by_role_and_label(Role::ColumnHeader, i18n::t(col));
        }
        let _ = harness.get_by_role_and_label(Role::GridCell, i18n::t(Key::PtzPresetSourceCamera));
        let _ = harness.get_by_role_and_label(Role::GridCell, i18n::t(Key::PtzPresetSourceCloud));
        let _ = harness.get_by_role_and_label(Role::GridCell, "07:00");

        // Keyboard navigation in Table: Name cell is a GridCell containing an actionable Button
        // with Click action; focus first Button, ArrowDown -> Porch, Enter -> Goto(2).
        let first_table_btn = harness.get_by_role_and_label(Role::Button, clean_first);
        assert!(
            first_table_btn
                .accesskit_node()
                .data()
                .supports_action(egui::accesskit::Action::Click),
            "table row go-to control must expose Click action"
        );
        assert_eq!(
            first_table_btn.parent().map(|p| p.accesskit_node().role()),
            Some(Role::GridCell),
            "table row go-to Button must be inside a GridCell"
        );
        first_table_btn.focus();
        harness.run();
        harness.state_mut().msgs.clear();
        harness.key_press(EguiKey::ArrowDown);
        harness.run();
        let porch_btn = harness.get_by_role_and_label(Role::Button, "Porch");
        assert!(porch_btn.is_focused());
        assert!(
            porch_btn
                .accesskit_node()
                .data()
                .supports_action(egui::accesskit::Action::Click)
        );
        harness.key_press(EguiKey::Enter);
        harness.run();
        assert!(
            harness.state().msgs.iter().any(|m| matches!(
                m,
                Msg::Ptz(d, PtzCmd::Goto(p)) if d == &id && p == &PresetId::new("2")
            )),
            "Enter in Table view must dispatch Goto(2) ({mode:?}/{accent:?})"
        );
    }
}

/// Regression test for Cards mode keyboard navigation: arrow keys (Right/Left/Down/Up, Home/End)
/// move focus between cards in the two-column grid without panning the camera, and Enter sends
/// Goto to the focused preset via the fake PTZ tile.
#[test]
fn preset_cards_mode_keyboard_arrows_and_enter_goto_works() {
    use camdeck_config::model::PresetViewMode;

    let _restore = setup_english_dark();
    let env = Env::new();
    let (mut state, id) = one_up_state(env.data_dir.root());
    assert_eq!(state.settings.preset_view_mode, PresetViewMode::Cards);
    let _ = update(
        &mut state,
        Msg::PresetsLoaded(
            id.clone(),
            vec![
                Preset {
                    id: PresetId::new("1"),
                    name: "Driveway".into(),
                    position: None,
                },
                Preset {
                    id: PresetId::new("2"),
                    name: "Porch".into(),
                    position: None,
                },
                Preset {
                    id: PresetId::new("3"),
                    name: "Backyard".into(),
                    position: None,
                },
            ],
        ),
    );

    let mut harness =
        whole_window_with(&env, still(state), egui::vec2(1024.0, 720.0), TalkPtzTiles);
    harness.hover_at(egui::pos2(600.0, 360.0));
    harness.run();

    harness
        .get_by_role_and_label(Role::ComboBox, i18n::ptz_preset())
        .click();
    harness.run();

    // Two-column Cards layout: row 0 = [Driveway, Porch], row 1 = [Backyard].
    assert!(
        harness
            .get_by_role_and_label(Role::Button, "Driveway")
            .is_focused(),
        "opening Cards picker should focus the first card"
    );

    harness.state_mut().msgs.clear();
    for (key, expected) in [
        (EguiKey::ArrowRight, "Porch"),
        (EguiKey::ArrowLeft, "Driveway"),
        (EguiKey::ArrowDown, "Backyard"),
        (EguiKey::ArrowUp, "Driveway"),
        (EguiKey::End, "Backyard"),
        (EguiKey::Home, "Driveway"),
        (EguiKey::ArrowRight, "Porch"),
    ] {
        harness.key_press(key);
        harness.run();
        assert!(
            harness
                .get_by_role_and_label(Role::Button, expected)
                .is_focused(),
            "after {key:?}, expected focus on {expected}"
        );
    }
    assert!(
        !harness
            .state()
            .msgs
            .iter()
            .any(|m| matches!(m, Msg::Ptz(_, PtzCmd::Move(_)))),
        "arrow navigation in Cards mode must not pan the PTZ camera: {:?}",
        harness.state().msgs
    );

    // Pressing Enter dispatches Goto for Porch (#2) and closes the popup.
    harness.key_press(EguiKey::Enter);
    harness.run();
    assert!(
        harness.state().msgs.iter().any(|m| matches!(
            m,
            Msg::Ptz(d, PtzCmd::Goto(p)) if d == &id && p == &PresetId::new("2")
        )),
        "Enter on focused card must emit Goto(2): {:?}",
        harness.state().msgs
    );
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Porch")
            .is_none(),
        "preset picker should close after Enter"
    );
}

/// The preset schedule dialog shares the same persisted Cards / List / Table toggle and renders
/// Table mode cleanly even inside a narrow schedule viewport.
#[test]
fn preset_schedule_picker_shares_view_mode_toggle_and_renders_table_narrow() {
    use camdeck_config::model::PresetViewMode;

    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let (state, id) = state_with_camera(home.path());
    let mut mem = ScheduleEditorState::default();
    mem.load(id.clone(), &state.preset_schedule_for(&id));
    mem.add_row();
    mem.rows[0].preset = 1;

    struct NarrowSchedHs {
        state: AppState,
        device: DeviceId,
        mem: ScheduleEditorState,
    }
    let mut harness = Harness::builder()
        .with_size(egui::vec2(520.0, 560.0))
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut NarrowSchedHs| {
                let emitted = camdeck_app::ui::preset_schedule::show_body(
                    ui,
                    &hs.state,
                    &hs.device,
                    &mut hs.mem,
                    Some((Weekday::Mon, 8 * 60)),
                );
                for m in emitted {
                    let _ = update(&mut hs.state, m);
                }
            },
            NarrowSchedHs {
                state,
                device: id,
                mem,
            },
        );
    harness.run_steps(2);

    // Open the row's preset picker and switch to Table mode.
    harness
        .get_by_role_and_label(Role::ComboBox, i18n::t(Key::PresetSchedulePreset))
        .click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::PtzPresetViewTable))
        .click();
    harness.run();
    assert_eq!(
        harness.state().state.settings.preset_view_mode,
        PresetViewMode::Table
    );
    let _ = harness.get_by_role_and_label(Role::Grid, i18n::ptz_preset());
    let _ = harness.get_by_role_and_label(Role::ColumnHeader, i18n::t(Key::PtzPresetColSource));

    // Picking Porch in Table mode (actionable Button inside GridCell) stores preset #2.
    let porch_btn = harness.get_by_role_and_label(Role::Button, "Porch");
    assert_eq!(
        porch_btn.parent().map(|p| p.accesskit_node().role()),
        Some(Role::GridCell)
    );
    assert!(
        porch_btn
            .accesskit_node()
            .data()
            .supports_action(egui::accesskit::Action::Click)
    );
    porch_btn.click();
    harness.run();
    assert_eq!(harness.state().mem.rows[0].preset, 2);
}

// =============================================================================================
// Tile hover bar: one talk control, never under the PTZ pad (owner wave 6 item #2).
// =============================================================================================

/// A PTZ camera that can listen and talk back: the tile shows the pad, the zoom pill, the
/// speaker and the push-to-talk mic.
struct TalkPtzTiles;

impl TileSource for TalkPtzTiles {
    fn view(&self, _id: &DeviceId) -> Option<TileView> {
        None
    }

    fn take_frame(&self, _id: &DeviceId) -> Option<DecodedFrame> {
        None
    }

    fn set_visible(&self, _id: &DeviceId, _visible: bool) {}

    fn set_target(&self, _id: &DeviceId, _size: TileSize) {}

    fn capabilities(&self, _id: &DeviceId) -> Option<Capabilities> {
        Some(Capabilities {
            ptz: Some(camdeck_core::caps::PtzCaps {
                continuous: true,
                presets: true,
                ..Default::default()
            }),
            audio: Some(camdeck_core::caps::AudioCaps {
                listen: true,
                talk: true,
            }),
            ..Capabilities::default()
        })
    }
}

/// One camera on a 1 x 1 grid, so the tile fills the content area.
fn one_up_state(root: &Path) -> (AppState, DeviceId) {
    let (mut state, id) = state_with_camera(root);
    let _ = update(&mut state, Msg::SetGrid(camdeck_config::model::Grid::G1));
    let page = state.page;
    let _ = update(
        &mut state,
        Msg::AssignTile {
            page,
            slot: 0,
            device: Some(id.clone()),
        },
    );
    (state, id)
}

/// Hovers the middle of the window and lets the hover chrome fade in.
fn hover_tile(harness: &mut Harness<'_, WindowHs>, at: egui::Pos2) {
    harness.hover_at(at);
    for _ in 0..12 {
        harness.step();
    }
    harness.run();
}

/// Every talk control in the window, and every other button whose rect covers one of them.
fn talk_controls_and_overlaps(harness: &Harness<'_, WindowHs>) -> (Vec<egui::Rect>, Vec<String>) {
    // The tile's mic toggles (UX-78); the focus view's tool bar is still hold-only.
    let labels = [i18n::t(Key::TalkToggleIdle), i18n::talk_hold()];
    let is_talk = |label: Option<String>| label.is_some_and(|l| labels.contains(&l.as_str()));
    let mics: Vec<egui::Rect> = harness
        .query_all_by_role(Role::Button)
        .filter(|n| is_talk(n.accesskit_node().label()))
        .map(|n| n.rect())
        .collect();
    // The tile itself is a focusable button ("<camera>, <state>") that the controls sit on;
    // it is the backdrop, not a cover.
    let tile_prefix = format!("{CAMERA_NAME}, ");
    let is_tile = |label: Option<&str>| label.is_some_and(|l| l.starts_with(&tile_prefix));
    let overlaps = harness
        .query_all_by_role(Role::Button)
        .filter(|n| !is_talk(n.accesskit_node().label()))
        .filter(|n| !is_tile(n.accesskit_node().label().as_deref()))
        .filter(|n| mics.iter().any(|m| m.intersects(n.rect().shrink(0.5))))
        .map(|n| format!("{:?} {:?}", n.accesskit_node().label(), n.rect()))
        .collect();
    (mics, overlaps)
}

#[test]
fn with_default_motion_a_live_tile_without_a_picture_shows_a_turning_spinner() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let (state, _) = one_up_state(env.data_dir.root());
    assert!(!state.settings.reduce_motion, "motion is on by default");
    let mut harness = whole_window_with(&env, state, egui::vec2(1280.0, 800.0), TalkPtzTiles);
    harness.run_steps(4);
    assert!(
        harness
            .query_by_label(i18n::waiting_for_picture())
            .is_some(),
        "the live tile says it is waiting for a picture"
    );
    // The turning spinner asks for a repaint every frame, so the window never settles;
    // the still dots of reduced motion would let it settle.
    assert!(
        harness.try_run().is_err(),
        "the spinner keeps the window repainting"
    );
}

#[test]
fn a_ptz_tile_shows_one_talk_control_that_nothing_covers() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let (state, _) = one_up_state(env.data_dir.root());
    let mut harness =
        whole_window_with(&env, still(state), egui::vec2(1280.0, 800.0), TalkPtzTiles);
    harness.run();
    hover_tile(&mut harness, egui::pos2(760.0, 420.0));
    assert!(
        harness.query_by_label(i18n::ptz_zoom_in()).is_some(),
        "the PTZ zoom pill shows on hover"
    );
    let (mics, overlaps) = talk_controls_and_overlaps(&harness);
    assert_eq!(mics.len(), 1, "one talk control on the tile: {mics:?}");
    assert!(
        overlaps.is_empty(),
        "the talk control is covered by {overlaps:?}"
    );
}

#[test]
fn the_focus_view_shows_one_talk_control_that_nothing_covers() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let (mut state, _) = one_up_state(env.data_dir.root());
    let _ = update(&mut state, Msg::ToggleFullscreen(0));
    let mut harness =
        whole_window_with(&env, still(state), egui::vec2(1280.0, 800.0), TalkPtzTiles);
    harness.run();
    // The pointer rests on the bottom bar: the focus view's bars stay, and the tile's hover
    // chrome shows too, the worst case for duplicates.
    hover_tile(&mut harness, egui::pos2(640.0, 770.0));
    // Playback is on the tile's hover bar and on the focus view's tool bar.
    assert_eq!(
        harness.query_all_by_label(i18n::playback()).count(),
        2,
        "the focus view's tool bar shows"
    );
    assert!(
        harness.query_by_label(i18n::ptz_zoom_in()).is_some(),
        "the PTZ zoom pill shows"
    );
    let (mics, overlaps) = talk_controls_and_overlaps(&harness);
    assert_eq!(
        mics.len(),
        1,
        "one talk control in the focus view: {mics:?}"
    );
    assert!(
        overlaps.is_empty(),
        "the talk control is covered by {overlaps:?}"
    );
}

/// Whether the rail button whose name starts with `prefix` is announced as toggled on.
fn rail_toggled(harness: &Harness<'_, WindowHs>, prefix: &str) -> bool {
    let nodes: Vec<_> = harness
        .query_all_by_role(Role::Button)
        .filter(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.starts_with(prefix))
        })
        .collect();
    assert_eq!(nodes.len(), 1, "one rail button named {prefix}…");
    nodes[0].accesskit_node().toggled() == Some(Toggled::True)
}

#[test]
fn a_rail_provider_is_a_named_toggle_that_filters_the_camera_list() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let (state, _) = state_with_camera(env.data_dir.root());
    let mut harness = whole_window(&env, state);
    harness.run();
    let lan = i18n::t(Key::SideLanName);
    let all = i18n::t(Key::SideAllCameras);
    let _ = harness.get_by_role_and_label(Role::Button, all);
    assert!(!rail_toggled(&harness, &format!("{lan}, ")));
    assert!(
        harness
            .query_by_label(&i18n::side_filter_showing(lan))
            .is_none()
    );

    harness
        .query_all_by_role(Role::Button)
        .find(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.starts_with(&format!("{lan}, ")))
        })
        .expect("the LAN provider in the rail")
        .click();
    harness.run();
    assert!(
        rail_toggled(&harness, &format!("{lan}, ")),
        "the filtered provider is on"
    );
    let _ = harness.get_by_label(&i18n::side_filter_showing(lan));

    harness.get_by_role_and_label(Role::Button, all).click();
    harness.run();
    assert!(
        !rail_toggled(&harness, &format!("{lan}, ")),
        "All cameras clears it"
    );
    assert!(
        harness
            .query_by_label(&i18n::side_filter_showing(lan))
            .is_none()
    );
}

#[test]
fn the_list_header_view_toggles_are_named_and_persist_the_mode() {
    use camdeck_config::model::ListMode;
    let _restore = setup_english_dark();
    let env = Env::new();
    let (state, _) = state_with_camera(env.data_dir.root());
    let mut harness = whole_window(&env, state);
    harness.run();
    let list = i18n::t(Key::ListViewList);
    let cards = i18n::t(Key::ListViewCards);
    let toggled = |h: &Harness<'_, WindowHs>, name: &str| {
        h.get_by_role_and_label(Role::Button, name)
            .accesskit_node()
            .toggled()
            == Some(Toggled::True)
    };
    assert!(toggled(&harness, list) && !toggled(&harness, cards));

    harness.get_by_role_and_label(Role::Button, cards).click();
    harness.run();
    assert!(
        harness
            .state()
            .msgs
            .iter()
            .any(|m| matches!(m, Msg::SetListMode(ListMode::Cards)))
    );
    apply_msgs(&mut harness);
    harness.run();
    assert_eq!(harness.state().state.settings.list_mode, ListMode::Cards);
    assert_eq!(
        harness.state().state.to_config().ui.list_mode,
        ListMode::Cards
    );
    assert!(toggled(&harness, cards) && !toggled(&harness, list));
    // Card view keeps the camera as a named list item.
    assert!(harness.query_all_by_role(Role::ListItem).any(|n| {
        n.accesskit_node()
            .label()
            .is_some_and(|l| l.starts_with(CAMERA_NAME))
    }));
}

// =============================================================================================
// Settings > Areas (ADR-0060): create, rename, delete, assign, reorder, suggestions, twins.
// =============================================================================================

fn areas_dialog(env: &Env, state: AppState) -> Harness<'_, ShortcutsHs> {
    let mut popups = PopupManager::default();
    popups.set_embed_fallback(true);
    let mut mem = SettingsState::default();
    mem.section = SettingsSection::Areas;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(760.0, 860.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut ShortcutsHs| {
                if !hs.open {
                    return;
                }
                let dialogs = env.dialogs();
                let spec = ModalSpec::new(
                    egui::Id::unique(("camdeck.dialog", "settings")),
                    "settings",
                    "Settings",
                )
                .widths(540.0, 940.0)
                .default_size(720.0, 820.0)
                .min_size(540.0, 400.0)
                .resizable(true)
                .body_padding(false)
                .show_footer(false);
                let ShortcutsHs {
                    state,
                    mem,
                    popups,
                    open,
                } = hs;
                let out = modal::show_window(
                    ui.ctx(),
                    popups,
                    spec,
                    mem,
                    |ui, mem| camdeck_app::ui::settings::show_body(ui, state, &dialogs, mem),
                    |_ui, _mem, msgs| msgs,
                );
                for msg in out.value.unwrap_or_default() {
                    let _ = update(state, msg);
                }
                if out.closed {
                    *open = false;
                }
            },
            ShortcutsHs {
                state,
                mem,
                popups,
                open: true,
            },
        );
    harness.run();
    harness
}

fn state_for_areas(data_dir: &DataDir) -> AppState {
    let mut cfg = Config::default();
    let g1 = DeviceId::lan("garden-1");
    let g1_cloud = DeviceId::bridge("ezviz", "SERGARDEN1");
    let g2 = DeviceId::lan("garden-2");
    let porch = DeviceId::lan("porch-1");
    for (id, name, provider) in [
        (&g1, "Garden 1", ProviderId::lan()),
        (&g1_cloud, "Garden 1", ProviderId::new("ezviz")),
        (&g2, "Garden 2", ProviderId::lan()),
        (&porch, "Porch", ProviderId::lan()),
    ] {
        cfg.camera.push(CameraConfig::new(
            id.clone(),
            name,
            provider,
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
    }
    let mut state = AppState::new(data_dir, &cfg, Layout::default());
    // Link Garden 1 LAN + cloud twin via serial so they count as one canonical camera.
    let mut book = camdeck_app::names::NameBook::default();
    book.insert(
        g1,
        camdeck_app::names::VendorInfo {
            name: None,
            model: Some("CS-H8c".into()),
            serial: Some("CS-H8c-R100-SERGARDEN1".into()),
        },
    );
    book.insert(
        g1_cloud,
        camdeck_app::names::VendorInfo {
            name: None,
            model: Some("CS-H8c".into()),
            serial: Some("SERGARDEN1".into()),
        },
    );
    let _ = update(&mut state, Msg::NamesUpdated(book));
    state
}

#[test]
fn areas_page_crud_suggestions_twins_and_escape_work_via_accesskit() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let state = state_for_areas(&env.data_dir);
    let mut harness = areas_dialog(&env, state);

    // Areas tab is present and selected.
    let tab = harness.get_by_role_and_label(Role::Tab, i18n::t(Key::SettingsAreas));
    assert_eq!(tab.accesskit_node().toggled(), Some(Toggled::True));

    // Linked twin pair collapses to one camera (3 canonical cameras, not 4).
    assert_eq!(harness.state().state.canonical_cameras().len(), 3);

    // Suggestion "Garden" appears with unique accessible button names; accept it.
    harness
        .get_by_role_and_label(Role::Button, "Accept suggestion: Garden")
        .click();
    harness.run();
    assert_eq!(harness.state().state.areas().len(), 1);
    assert_eq!(harness.state().state.area_groups()[0].name, "Garden");
    assert_eq!(harness.state().state.area_groups()[0].cameras.len(), 2);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Accept suggestion: Garden")
            .is_none(),
        "accepted suggestion must disappear"
    );

    // Reorder Garden 2 above Garden 1 via its accessible button.
    harness
        .get_by_role_and_label(Role::Button, "Move Garden 2 up in Garden")
        .click();
    harness.run();
    let garden_cams = &harness.state().state.area_groups()[0].cameras;
    assert_eq!(garden_cams[0], DeviceId::lan("garden-2"));
    assert_eq!(garden_cams[1], DeviceId::lan("garden-1"));

    // Create a new area "Front" via the labelled TextInput and Create button.
    let new_input = harness.get_by_role_and_label(Role::TextInput, i18n::t(Key::AreasNewLabel));
    new_input.focus();
    new_input.set_text_value_accesskit("Front");
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::AreasCreate))
        .click();
    harness.run();
    assert_eq!(harness.state().state.areas().len(), 2);
    assert_eq!(harness.state().state.areas()[1].name, "Front");

    // Open inline assign tray for Front, assign Porch, then Esc closes the tray without closing Settings.
    harness
        .get_by_role_and_label(Role::Button, "Assign cameras: Front")
        .click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Add Porch to Front")
        .click();
    harness.run();
    assert_eq!(
        harness.state().state.area_groups()[1].cameras,
        vec![DeviceId::lan("porch-1")]
    );
    harness.key_press(EguiKey::Escape);
    harness.run();
    assert!(
        harness.state().open,
        "Esc closes the assign tray without closing Settings"
    );
    assert!(harness.state().mem.areas.assigning.is_none());

    // Inline rename: Esc cancels without closing Settings; saving renames the area.
    harness
        .get_by_role_and_label(Role::Button, "Rename area: Front")
        .click();
    harness.run();
    assert!(
        harness
            .query_by_role_and_label(Role::TextInput, "Rename area: Front")
            .is_some()
    );
    harness.key_press(EguiKey::Escape);
    harness.run();
    assert!(
        harness.state().open,
        "Esc cancels inline rename without closing Settings"
    );
    assert!(harness.state().mem.areas.renaming.is_none());

    harness
        .get_by_role_and_label(Role::Button, "Rename area: Front")
        .click();
    harness.run();
    let ren_input = harness.get_by_role_and_label(Role::TextInput, "Rename area: Front");
    ren_input.focus();
    ren_input.set_text_value_accesskit("Courtyard");
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::Save))
        .click();
    harness.run();
    assert_eq!(harness.state().state.areas()[1].name, "Courtyard");

    // Inline delete confirmation: polite live prompt, Cancel focused first, Esc cancels without closing Settings.
    harness
        .get_by_role_and_label(Role::Button, "Delete area: Courtyard")
        .click();
    harness.run();
    let ask = i18n::areas_delete_ask("Courtyard");
    let prompt = harness.get_by_label(&ask);
    assert_eq!(prompt.accesskit_node().live(), Live::Polite);
    assert!(
        harness
            .get_by_role_and_label(Role::Button, i18n::t(Key::Cancel))
            .is_focused(),
        "Cancel must hold focus first on destructive delete confirm"
    );
    harness.key_press(EguiKey::Escape);
    harness.run();
    assert!(
        harness.state().open,
        "Esc cancels delete confirm without closing Settings"
    );
    assert_eq!(harness.state().state.areas().len(), 2);

    // Reopen delete confirm and confirm deletion.
    harness
        .get_by_role_and_label(Role::Button, "Delete area: Courtyard")
        .click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::AreasDeleteConfirm))
        .click();
    harness.run();
    assert_eq!(harness.state().state.areas().len(), 1);
    assert_eq!(
        harness.state().state.unassigned_cameras(),
        vec![DeviceId::lan("porch-1")]
    );
}

#[test]
fn areas_page_ignore_suggestion_and_renders_in_light_dark_and_rose_accent() {
    let _restore = setup_english_dark();
    let env = Env::new();
    for (mode, accent) in [
        (ThemeMode::Dark, camdeck_config::model::AccentPref::Blue),
        (ThemeMode::Light, camdeck_config::model::AccentPref::Rose),
    ] {
        theme::set_mode(mode);
        theme::set_accent(accent);
        let state = state_for_areas(&env.data_dir);
        let mut harness = areas_dialog(&env, state);
        harness
            .get_by_role_and_label(Role::Button, "Ignore suggestion: Garden")
            .click();
        harness.run();
        assert!(harness.state().state.areas().is_empty());
        assert!(
            harness
                .query_by_role_and_label(Role::Button, "Ignore suggestion: Garden")
                .is_none(),
            "ignored suggestion must stay dismissed in this session ({mode:?}, {accent:?})"
        );
    }
}

#[test]
fn areas_page_restores_focus_after_accepting_suggestion_removing_and_assigning() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let state = state_for_areas(&env.data_dir);
    let mut harness = areas_dialog(&env, state);

    // 1. Accepting the only suggestion moves focus to the newly created area's Assign button.
    harness
        .get_by_role_and_label(Role::Button, "Accept suggestion: Garden")
        .click();
    harness.run();
    assert!(
        harness
            .get_by_role_and_label(Role::Button, "Assign cameras: Garden")
            .is_focused(),
        "focus must move to the new area's Assign button after accepting the last suggestion"
    );

    // 2. Removing the first camera moves focus to the next remaining camera's Remove button.
    harness
        .get_by_role_and_label(Role::Button, "Remove Garden 1 from Garden")
        .click();
    harness.run();
    assert!(
        harness
            .get_by_role_and_label(Role::Button, "Remove Garden 2 from Garden")
            .is_focused(),
        "focus must move to the next camera's Remove button"
    );

    // 3. Removing the last camera moves focus to the area's Assign button.
    harness
        .get_by_role_and_label(Role::Button, "Remove Garden 2 from Garden")
        .click();
    harness.run();
    assert!(
        harness
            .get_by_role_and_label(Role::Button, "Assign cameras: Garden")
            .is_focused(),
        "focus must move to Assign cameras after removing the last camera"
    );

    // 4. In the assign tray, adding a camera moves focus to the next candidate; adding the last
    //    candidate moves focus to the tray's Done button.
    harness
        .get_by_role_and_label(Role::Button, "Assign cameras: Garden")
        .click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Add Garden 1 to Garden")
        .click();
    harness.run();
    assert!(
        harness
            .get_by_role_and_label(Role::Button, "Add Garden 2 to Garden")
            .is_focused(),
        "focus must move to the next candidate in the assign tray"
    );
    harness
        .get_by_role_and_label(Role::Button, "Add Garden 2 to Garden")
        .click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Add Porch to Garden")
        .click();
    harness.run();
    assert!(
        harness
            .get_by_role_and_label(Role::Button, i18n::t(Key::AreasAssignDone))
            .is_focused(),
        "focus must move to Done after assigning the last remaining camera"
    );
}

#[test]
fn sidebar_groups_by_area_in_list_and_card_modes_with_move_to_area_menu() {
    use camdeck_config::areas::Area;
    use camdeck_config::model::ListMode;

    let _restore = setup_english_dark();
    let env = Env::new();
    for mode in [ListMode::List, ListMode::Cards] {
        let mut state = state_for_areas(&env.data_dir);
        state.settings.list_mode = mode;
        state.settings.areas = vec![
            Area {
                id: "area:garden".into(),
                name: "Garden".into(),
                cameras: vec![DeviceId::lan("garden-1"), DeviceId::lan("garden-2")],
                map_rect: None,
            },
            Area {
                id: "area:front".into(),
                name: "Front".into(),
                cameras: vec![],
                map_rect: None,
            },
        ];
        let mut harness = whole_window(&env, state);
        harness.run();

        // Area header for Garden shows with count 2 and is open; Front (0 cameras) is omitted.
        let garden_open = i18n::list_group_a11y("Garden", 2, true);
        let garden_hdr = harness.get_by_role_and_label(Role::Button, &garden_open);
        assert!(
            harness
                .query_by_role_and_label(Role::Button, &i18n::list_group_a11y("Front", 0, true))
                .is_none(),
            "empty area should not show a header in {mode:?}"
        );

        // Folding Garden hides its cameras while keeping Porch (unassigned) visible.
        garden_hdr.click();
        harness.run();
        assert!(
            harness.state().ui.list.collapsed.contains("area:garden"),
            "collapse state must be keyed by area.id in {mode:?}"
        );
        let garden_closed = i18n::list_group_a11y("Garden", 2, false);
        assert!(
            harness
                .query_by_role_and_label(Role::Button, &garden_closed)
                .is_some(),
            "folded header must appear in {mode:?}"
        );
        assert!(
            harness.query_all_by_role(Role::ListItem).any(|n| n
                .accesskit_node()
                .label()
                .as_deref()
                .unwrap_or("")
                .starts_with("Porch, ")),
            "unassigned Porch stays visible in {mode:?}"
        );
        assert!(
            !harness.query_all_by_role(Role::ListItem).any(|n| n
                .accesskit_node()
                .label()
                .as_deref()
                .unwrap_or("")
                .starts_with("Garden 1, ")),
            "folded Garden cameras must be hidden in {mode:?}"
        );

        // Renaming Garden preserves its collapsed state because fold state uses area.id.
        let _ = update(
            &mut harness.state_mut().state,
            Msg::RenameArea {
                id: "area:garden".into(),
                name: "Backyard".into(),
            },
        );
        harness.run();
        let renamed_closed = i18n::list_group_a11y("Backyard", 2, false);
        harness
            .get_by_role_and_label(Role::Button, &renamed_closed)
            .click();
        harness.run();

        // Right-click Porch -> "Move to area" -> Front moves Porch into Front.
        harness
            .query_all_by_role(Role::ListItem)
            .find(|n| {
                n.accesskit_node()
                    .label()
                    .as_deref()
                    .unwrap_or("")
                    .starts_with("Porch, ")
            })
            .expect("Porch item visible")
            .click_secondary();
        harness.run();
        let front_item = harness.get_by_role_and_label(Role::MenuItemCheckBox, "Front");
        assert_eq!(front_item.accesskit_node().toggled(), Some(Toggled::False));
        front_item.click();
        harness.run();
        apply_msgs(&mut harness);
        harness.run();
        assert_eq!(
            harness
                .state()
                .state
                .area_of(&DeviceId::lan("porch-1"))
                .map(|a| a.id.as_str()),
            Some("area:front"),
            "Move to area must assign Porch to Front in {mode:?}"
        );

        // Right-click Porch again -> Front is checked, and Remove from area unassigns it.
        harness
            .query_all_by_role(Role::ListItem)
            .find(|n| {
                n.accesskit_node()
                    .label()
                    .as_deref()
                    .unwrap_or("")
                    .starts_with("Porch, ")
            })
            .expect("Porch item visible under Front")
            .click_secondary();
        harness.run();
        let front_checked = harness.get_by_role_and_label(Role::MenuItemCheckBox, "Front");
        assert_eq!(
            front_checked.accesskit_node().toggled(),
            Some(Toggled::True)
        );
        harness
            .get_by_role_and_label(Role::MenuItem, i18n::t(Key::ListRemoveFromArea))
            .click();
        harness.run();
        apply_msgs(&mut harness);
        harness.run();
        assert!(
            harness
                .state()
                .state
                .area_of(&DeviceId::lan("porch-1"))
                .is_none(),
            "Remove from area must unassign Porch in {mode:?}"
        );
    }
}

#[test]
fn areas_page_ignoring_suggestions_restores_focus_across_remaining_and_last() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut cfg = Config::default();
    for (id, name) in [
        ("garden-1", "Garden 1"),
        ("garden-2", "Garden 2"),
        ("porch-1", "Porch 1"),
        ("porch-2", "Porch 2"),
    ] {
        cfg.camera.push(CameraConfig::new(
            DeviceId::lan(id),
            name,
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
    }
    let state = AppState::new(&env.data_dir, &cfg, Layout::default());
    let mut harness = areas_dialog(&env, state);

    // Ignoring the first of two suggestions moves focus to the next remaining Ignore button.
    harness
        .get_by_role_and_label(Role::Button, "Ignore suggestion: Garden")
        .click();
    harness.run();
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Ignore suggestion: Garden")
            .is_none(),
        "ignored Garden suggestion must disappear"
    );
    assert!(
        harness
            .get_by_role_and_label(Role::Button, "Ignore suggestion: Porch")
            .is_focused(),
        "focus must move to the next remaining suggestion's Ignore button"
    );

    // Ignoring the last remaining suggestion hides the card and moves focus to the New area input.
    harness
        .get_by_role_and_label(Role::Button, "Ignore suggestion: Porch")
        .click();
    harness.run();
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Ignore suggestion: Porch")
            .is_none(),
        "ignored Porch suggestion must disappear"
    );
    assert!(
        harness
            .get_by_role_and_label(Role::TextInput, i18n::t(Key::AreasNewLabel))
            .is_focused(),
        "focus must move to New area input after ignoring the last suggestion"
    );
    assert!(harness.state().state.areas().is_empty());
}

#[test]
fn sidebar_shift_f10_opens_move_to_area_context_menu_in_list_and_card_modes() {
    use camdeck_config::areas::Area;
    use camdeck_config::model::ListMode;

    let _restore = setup_english_dark();
    let env = Env::new();
    for mode in [ListMode::List, ListMode::Cards] {
        let mut state = state_for_areas(&env.data_dir);
        state.settings.list_mode = mode;
        state.settings.areas = vec![
            Area {
                id: "area:garden".into(),
                name: "Garden".into(),
                cameras: vec![DeviceId::lan("garden-1"), DeviceId::lan("garden-2")],
                map_rect: None,
            },
            Area {
                id: "area:front".into(),
                name: "Front".into(),
                cameras: vec![],
                map_rect: None,
            },
        ];
        let mut harness = whole_window(&env, state);
        harness.run();

        // Focus Porch and press Shift+F10 to open the Move to area menu from the keyboard.
        harness
            .query_all_by_role(Role::ListItem)
            .find(|n| {
                n.accesskit_node()
                    .label()
                    .as_deref()
                    .unwrap_or("")
                    .starts_with("Porch, ")
            })
            .expect("Porch item visible")
            .focus();
        harness.run();
        harness.key_press_modifiers(egui::Modifiers::SHIFT, EguiKey::F10);
        harness.run();

        let front_item = harness.get_by_role_and_label(Role::MenuItemCheckBox, "Front");
        assert_eq!(front_item.accesskit_node().toggled(), Some(Toggled::False));
        front_item.click();
        harness.run();
        apply_msgs(&mut harness);
        harness.run();
        assert_eq!(
            harness
                .state()
                .state
                .area_of(&DeviceId::lan("porch-1"))
                .map(|a| a.id.as_str()),
            Some("area:front"),
            "Shift+F10 Move to area must assign Porch to Front in {mode:?}"
        );

        // Open Shift+F10 again on Porch: Front is checked and Remove from area unassigns it.
        harness
            .query_all_by_role(Role::ListItem)
            .find(|n| {
                n.accesskit_node()
                    .label()
                    .as_deref()
                    .unwrap_or("")
                    .starts_with("Porch, ")
            })
            .expect("Porch item visible under Front")
            .focus();
        harness.run();
        harness.key_press_modifiers(egui::Modifiers::SHIFT, EguiKey::F10);
        harness.run();
        assert_eq!(
            harness
                .get_by_role_and_label(Role::MenuItemCheckBox, "Front")
                .accesskit_node()
                .toggled(),
            Some(Toggled::True)
        );
        harness
            .get_by_role_and_label(Role::MenuItem, i18n::t(Key::ListRemoveFromArea))
            .click();
        harness.run();
        apply_msgs(&mut harness);
        harness.run();
        assert!(
            harness
                .state()
                .state
                .area_of(&DeviceId::lan("porch-1"))
                .is_none(),
            "Shift+F10 Remove from area must unassign Porch in {mode:?}"
        );
    }
}

#[test]
fn map2d_reachable_from_settings_and_sidebar_with_keyboard_moves_f2_rename_and_open() {
    use camdeck_config::areas::Area;

    let _restore = setup_english_dark();
    let env = Env::new();

    // 1. Settings > Areas has an "Open 2D map" button that opens the map.
    let state = state_for_areas(&env.data_dir);
    let mut settings_harness = areas_dialog(&env, state);
    settings_harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::AreasOpenMap))
        .click();
    settings_harness.run();
    assert!(
        settings_harness.state().state.map_open,
        "clicking Open 2D map in Settings > Areas must open the map"
    );

    // 2. Main window: sidebar areas section has "Area map" button that opens the 2D sketch map.
    let mut state = state_for_areas(&env.data_dir);
    state.settings.areas = vec![
        Area {
            id: "area:garden".into(),
            name: "Garden".into(),
            cameras: vec![DeviceId::lan("garden-1"), DeviceId::lan("garden-2")],
            map_rect: None,
        },
        Area {
            id: "area:front".into(),
            name: "Front".into(),
            cameras: vec![],
            map_rect: None,
        },
    ];
    let mut harness = whole_window(&env, still(state));
    harness.run();

    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::SidebarAreaMap))
        .click();
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert!(
        harness.state().state.map_open,
        "clicking Area map in the sidebar areas section must open the 2D map"
    );

    // Areas and cameras expose accessible names on the 2D sketch map.
    let garden_label = i18n::map_area_a11y("Garden", 2);
    let front_label = i18n::map_area_a11y("Front", 0);
    let garden_before = harness
        .state()
        .state
        .map_layout()
        .areas
        .into_iter()
        .find(|a| a.id == "area:garden")
        .unwrap()
        .rect;

    // 3. Keyboard arrow key moves focused area and persists map_rect.
    harness
        .get_by_role_and_label(Role::Button, &garden_label)
        .focus();
    harness.run();
    harness.key_press(EguiKey::ArrowRight);
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    let garden_moved = harness.state().state.areas()[0]
        .map_rect
        .expect("area map_rect persisted after arrow move");
    assert!(
        garden_moved.x > garden_before.x,
        "ArrowRight must move area right: before={garden_before:?}, after={garden_moved:?}"
    );

    // 4. Shift+ArrowRight resizes focused area and persists width change.
    harness
        .get_by_role_and_label(Role::Button, &garden_label)
        .focus();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::SHIFT, EguiKey::ArrowRight);
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    let garden_resized = harness.state().state.areas()[0]
        .map_rect
        .expect("area map_rect persisted after Shift+Arrow resize");
    assert!(
        garden_resized.w > garden_moved.w,
        "Shift+ArrowRight must widen area: before={garden_moved:?}, after={garden_resized:?}"
    );

    // 5. F2 opens inline rename on focused area; Esc cancels without closing map; Save renames.
    harness
        .get_by_role_and_label(Role::Button, &front_label)
        .focus();
    harness.run();
    harness.key_press(EguiKey::F2);
    harness.run();
    assert!(
        harness
            .query_by_role_and_label(Role::TextInput, "Rename area: Front")
            .is_some(),
        "F2 must open inline rename input"
    );
    harness.key_press(EguiKey::Escape);
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert!(
        harness.state().state.map_open,
        "Esc during inline rename must cancel rename without closing the map"
    );
    assert!(
        harness
            .query_by_role_and_label(Role::TextInput, "Rename area: Front")
            .is_none()
    );

    harness
        .get_by_role_and_label(Role::Button, &front_label)
        .focus();
    harness.run();
    harness.key_press(EguiKey::F2);
    harness.run();
    let ren = harness.get_by_role_and_label(Role::TextInput, "Rename area: Front");
    ren.focus();
    ren.set_text_value_accesskit("Courtyard");
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::Save))
        .click();
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert_eq!(harness.state().state.areas()[1].name, "Courtyard");

    // 6. Keyboard arrow key moves focused camera marker and persists map_cameras.
    let porch_before = harness
        .state()
        .state
        .map_layout()
        .cameras
        .into_iter()
        .find(|c| c.id == DeviceId::lan("porch-1"))
        .unwrap()
        .pos;
    let porch_label = harness
        .query_all_by_role(Role::Button)
        .find_map(|n| {
            let lbl = n.accesskit_node().label()?.to_owned();
            lbl.starts_with("Porch, ").then_some(lbl)
        })
        .expect("Porch marker button visible");
    harness
        .get_by_role_and_label(Role::Button, &porch_label)
        .focus();
    harness.run();
    harness.key_press(EguiKey::ArrowUp);
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    let porch_after = *harness
        .state()
        .state
        .settings
        .map_cameras
        .get(DeviceId::lan("porch-1").as_str())
        .expect("Porch position persisted after arrow move");
    assert!(
        porch_after.y < porch_before.y,
        "ArrowUp must move camera marker upward: before={porch_before:?}, after={porch_after:?}"
    );

    // 7. Pressing Enter on a focused camera marker opens it and leaves the map.
    let garden1_label = harness
        .query_all_by_role(Role::Button)
        .find_map(|n| {
            let lbl = n.accesskit_node().label()?.to_owned();
            lbl.starts_with("Garden 1, ").then_some(lbl)
        })
        .expect("Garden 1 marker button visible");
    harness
        .get_by_role_and_label(Role::Button, &garden1_label)
        .focus();
    harness.run();
    harness.key_press(EguiKey::Enter);
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert!(
        !harness.state().state.map_open,
        "Enter on a camera marker must close the map and open the camera"
    );
    assert!(
        harness.state().state.fullscreen.is_some(),
        "opening a camera from the map must focus its tile"
    );
}

#[test]
fn map2d_renders_in_light_dark_and_rose_accent_and_accepts_suggestions() {
    let _restore = setup_english_dark();
    let env = Env::new();
    for (mode, accent) in [
        (ThemeMode::Dark, camdeck_config::model::AccentPref::Blue),
        (ThemeMode::Light, camdeck_config::model::AccentPref::Rose),
    ] {
        theme::set_mode(mode);
        theme::set_accent(accent);
        let mut state = state_for_areas(&env.data_dir);
        state.map_open = true;
        let mut harness = whole_window(&env, still(state));
        harness.run();

        // Suggestion strip appears on the map; accepting creates the area and places it on map.
        harness
            .get_by_role_and_label(Role::Button, "Accept suggestion: Garden")
            .click();
        harness.run();
        apply_msgs(&mut harness);
        harness.run();
        assert_eq!(harness.state().state.areas().len(), 1);
        assert_eq!(harness.state().state.areas()[0].name, "Garden");
        assert!(
            harness
                .query_by_role_and_label(Role::Button, &i18n::map_area_a11y("Garden", 2))
                .is_some(),
            "accepted suggestion must immediately appear as a region on the 2D map ({mode:?}, {accent:?})"
        );
    }
}

#[test]
fn map2d_pointer_drag_camera_into_area_and_click_to_open() {
    use camdeck_config::areas::Area;

    let _restore = setup_english_dark();
    let env = Env::new();
    let mut state = state_for_areas(&env.data_dir);
    state.settings.areas = vec![
        Area {
            id: "area:garden".into(),
            name: "Garden".into(),
            cameras: vec![DeviceId::lan("garden-1"), DeviceId::lan("garden-2")],
            map_rect: None,
        },
        Area {
            id: "area:front".into(),
            name: "Front".into(),
            cameras: vec![],
            map_rect: None,
        },
    ];
    state.map_open = true;
    let mut harness = whole_window(&env, still(state));
    harness.run();

    // Drag unassigned Porch camera marker into the Front area region.
    let porch_pos = harness
        .query_all_by_role(Role::Button)
        .find(|n| {
            n.accesskit_node()
                .label()
                .as_deref()
                .unwrap_or("")
                .starts_with("Porch, ")
        })
        .expect("Porch marker visible")
        .rect()
        .center();
    let front_header = harness
        .get_by_role_and_label(Role::Button, &i18n::map_area_a11y("Front", 0))
        .rect();
    // Target comfortably below the Front area's header inside the Front region.
    let drop_target = egui::pos2(front_header.center().x, front_header.bottom() + 60.0);

    harness.hover_at(porch_pos);
    harness.run();
    harness.drag_at(porch_pos);
    harness.run();
    harness.hover_at(drop_target);
    harness.run();
    harness.drop_at(drop_target);
    harness.run();
    apply_msgs(&mut harness);
    harness.run();

    assert_eq!(
        harness
            .state()
            .state
            .area_of(&DeviceId::lan("porch-1"))
            .map(|a| a.id.as_str()),
        Some("area:front"),
        "dragging Porch into Front must assign it to Front and persist its position"
    );
    assert!(
        harness
            .state()
            .state
            .settings
            .map_cameras
            .contains_key(DeviceId::lan("porch-1").as_str())
    );

    // Plain click on Porch opens it and closes the map.
    harness
        .query_all_by_role(Role::Button)
        .find(|n| {
            n.accesskit_node()
                .label()
                .as_deref()
                .unwrap_or("")
                .starts_with("Porch, ")
        })
        .expect("Porch marker visible inside Front")
        .click();
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert!(!harness.state().state.map_open);
    assert!(harness.state().state.fullscreen.is_some());
}

#[test]
fn map2d_arrow_keys_keep_focus_locked_across_repeated_moves() {
    use camdeck_config::areas::Area;

    let _restore = setup_english_dark();
    let env = Env::new();
    let mut state = state_for_areas(&env.data_dir);
    state.settings.areas = vec![Area {
        id: "area:garden".into(),
        name: "Garden".into(),
        cameras: vec![DeviceId::lan("garden-1"), DeviceId::lan("garden-2")],
        map_rect: None,
    }];
    state.map_open = true;
    let mut harness = whole_window(&env, state);
    harness.run();

    // Focus Garden 1 ONCE and press ArrowRight twice without re-focusing.
    let g1_id = DeviceId::lan("garden-1");
    let x0 = harness
        .state()
        .state
        .map_layout()
        .cameras
        .into_iter()
        .find(|c| c.id == g1_id)
        .unwrap()
        .pos
        .x;
    let g1_label = harness
        .query_all_by_role(Role::Button)
        .find_map(|n| {
            let lbl = n.accesskit_node().label()?.to_owned();
            lbl.starts_with("Garden 1, ").then_some(lbl)
        })
        .expect("Garden 1 marker button visible");
    harness
        .get_by_role_and_label(Role::Button, &g1_label)
        .focus();
    harness.run();

    harness.key_press(EguiKey::ArrowRight);
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    let x1 = harness.state().state.settings.map_cameras[g1_id.as_str()].x;
    assert!(
        x1 > x0,
        "first ArrowRight must move marker right: {x0} -> {x1}"
    );
    assert!(
        harness
            .get_by_role_and_label(Role::Button, &g1_label)
            .is_focused(),
        "marker must retain keyboard focus after first ArrowRight"
    );

    harness.key_press(EguiKey::ArrowRight);
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    let x2 = harness.state().state.settings.map_cameras[g1_id.as_str()].x;
    assert!(
        x2 > x1,
        "second ArrowRight without re-focusing must move marker right again: {x1} -> {x2}"
    );
    assert!(
        harness
            .get_by_role_and_label(Role::Button, &g1_label)
            .is_focused(),
        "marker must retain keyboard focus after second ArrowRight"
    );
}

#[test]
fn map2d_inline_rename_error_uses_assertive_live_label_outside_canvas() {
    use camdeck_config::areas::Area;

    let _restore = setup_english_dark();
    let env = Env::new();
    let mut state = state_for_areas(&env.data_dir);
    state.settings.areas = vec![
        Area {
            id: "area:garden".into(),
            name: "Garden".into(),
            cameras: vec![DeviceId::lan("garden-1")],
            map_rect: None,
        },
        Area {
            id: "area:front".into(),
            name: "Front".into(),
            cameras: vec![],
            map_rect: None,
        },
    ];
    state.map_open = true;
    let mut harness = whole_window(&env, state);
    harness.run();

    // Open inline rename on Front via F2 and submit duplicate name "Garden".
    let front_label = i18n::map_area_a11y("Front", 0);
    let g1_rect = harness
        .query_all_by_role(Role::Button)
        .find(|n| {
            n.accesskit_node()
                .label()
                .as_deref()
                .unwrap_or("")
                .starts_with("Garden 1, ")
        })
        .expect("Garden 1 visible")
        .rect();
    harness
        .get_by_role_and_label(Role::Button, &front_label)
        .focus();
    harness.run();
    harness.key_press(EguiKey::F2);
    harness.run();
    let ren = harness.get_by_role_and_label(Role::TextInput, "Rename area: Front");
    ren.focus();
    ren.set_text_value_accesskit("Garden");
    harness.run();
    harness.key_press(EguiKey::Enter);
    harness.run();

    let err = harness.get_by_label(i18n::t(Key::AreasNameDuplicate));
    assert_eq!(
        err.accesskit_node().live(),
        Live::Assertive,
        "inline rename validation error must be an assertive live region"
    );
    let g1_live = harness
        .query_all_by_role(Role::Button)
        .find(|n| {
            n.accesskit_node()
                .label()
                .as_deref()
                .unwrap_or("")
                .starts_with("Garden 1, ")
        })
        .expect("Garden 1 visible")
        .rect();
    assert!(
        !err.rect().intersects(g1_live) && err.rect().top() > g1_live.bottom(),
        "inline rename error {:?} must sit below canvas marker {:?} (before={:?})",
        err.rect(),
        g1_live,
        g1_rect
    );
}

#[test]
fn map2d_arrow_move_stops_at_area_edge_and_never_silently_unassigns() {
    use camdeck_config::areas::{Area, MapRect};

    let _restore = setup_english_dark();
    let env = Env::new();
    let mut state = state_for_areas(&env.data_dir);
    let garden_rect = MapRect {
        x: 200.0,
        y: 120.0,
        w: 220.0,
        h: 180.0,
    };
    state.settings.areas = vec![Area {
        id: "area:garden".into(),
        name: "Garden".into(),
        cameras: vec![DeviceId::lan("garden-1")],
        map_rect: Some(garden_rect),
    }];
    state.map_open = true;
    let mut harness = whole_window(&env, state);
    harness.run();

    let g1_id = DeviceId::lan("garden-1");
    let g1_label = harness
        .query_all_by_role(Role::Button)
        .find_map(|n| {
            let lbl = n.accesskit_node().label()?.to_owned();
            lbl.starts_with("Garden 1, ").then_some(lbl)
        })
        .expect("Garden 1 visible");
    harness
        .get_by_role_and_label(Role::Button, &g1_label)
        .focus();
    harness.run();

    // Press ArrowLeft repeatedly past the left edge of Garden (into empty canvas space).
    for _ in 0..10 {
        harness.key_press(EguiKey::ArrowLeft);
        harness.run();
        apply_msgs(&mut harness);
        harness.run();
    }

    assert_eq!(
        harness.state().state.area_of(&g1_id).map(|a| a.id.as_str()),
        Some("area:garden"),
        "repeated ArrowLeft past area edge must never silently unassign camera"
    );
    let pos = harness.state().state.settings.map_cameras[g1_id.as_str()];
    assert!(
        garden_rect.contains(pos),
        "camera must stop at Garden's inner edge ({garden_rect:?}), got {pos:?}"
    );
}

#[test]
fn map2d_a11y_live_region_escape_focus_and_roles() {
    use camdeck_config::areas::Area;

    let _restore = setup_english_dark();
    let env = Env::new();
    let mut state = state_for_areas(&env.data_dir);
    state.settings.areas = vec![Area {
        id: "area:garden".into(),
        name: "Garden".into(),
        cameras: vec![DeviceId::lan("garden-1")],
        map_rect: None,
    }];
    let mut harness = whole_window(&env, state);
    harness.run();

    // Open map via sidebar "Area map" button.
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::SidebarAreaMap))
        .click();
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert!(harness.state().state.map_open);

    // 1. Polite live status region exists on frame 1 BEFORE any announcement is set.
    let initial_status = harness
        .query_all_by_role(Role::Status)
        .find(|n| n.accesskit_node().live() == Live::Polite)
        .expect("polite Role::Status live region must exist before first announcement");
    assert_eq!(
        initial_status
            .accesskit_node()
            .label()
            .as_deref()
            .unwrap_or(""),
        ""
    );

    // 2. Resize handle is Role::Button (reliable 2D corner grip on Windows UIA) with clear
    //    keyboard/drag description, and acts on AccessKit Click as well as Enter/Space/Arrows.
    let resize_label = i18n::map_resize_a11y("Garden");
    {
        let resize_btn = harness.get_by_role_and_label(Role::Button, &resize_label);
        assert_eq!(
            resize_btn.accesskit_node().description().as_deref(),
            Some(i18n::t(Key::MapResizeDesc))
        );
    }
    let rect_before = harness.state().state.map_layout().areas[0].rect;
    harness
        .get_by_role_and_label(Role::Button, &resize_label)
        .click_accesskit();
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    let rect_after_click = harness.state().state.map_layout().areas[0].rect;
    assert!(
        rect_after_click.w != rect_before.w || rect_after_click.h != rect_before.h,
        "AccessKit Click on resize handle Role::Button must resize the area: {rect_before:?} -> {rect_after_click:?}"
    );
    harness
        .get_by_role_and_label(Role::Button, &resize_label)
        .focus();
    harness.run();
    harness.key_press(EguiKey::Enter);
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    let rect_after_enter = harness.state().state.map_layout().areas[0].rect;
    assert!(
        rect_after_enter.w != rect_after_click.w || rect_after_enter.h != rect_after_click.h,
        "Enter on focused resize handle Role::Button must resize the area: {rect_after_click:?} -> {rect_after_enter:?}"
    );

    // 3. Repeated identical ArrowRight moves announce, clear, and re-announce distinctly.
    let garden_label = i18n::map_area_a11y("Garden", 1);
    harness
        .get_by_role_and_label(Role::Button, &garden_label)
        .focus();
    harness.run();

    harness.key_press(EguiKey::ArrowRight);
    harness.step();
    let first_msg = harness
        .query_all_by_role(Role::Status)
        .find(|n| n.accesskit_node().live() == Live::Polite)
        .and_then(|n| n.accesskit_node().label())
        .expect("first move announced");
    assert_eq!(
        first_msg.trim_end_matches('\u{200B}'),
        i18n::map_status_moved_area("Garden")
    );
    apply_msgs(&mut harness);
    harness.run();
    assert!(
        harness.state().ui.map2d.status_announcement.is_empty(),
        "status_announcement must clear after the frame it was announced"
    );

    harness.key_press(EguiKey::ArrowRight);
    harness.step();
    let second_msg = harness
        .query_all_by_role(Role::Status)
        .find(|n| n.accesskit_node().live() == Live::Polite)
        .and_then(|n| n.accesskit_node().label())
        .expect("second identical move re-announced");
    assert_eq!(
        second_msg.trim_end_matches('\u{200B}'),
        i18n::map_status_moved_area("Garden")
    );
    assert_ne!(
        first_msg, second_msg,
        "repeated identical announcements must carry distinct text so screen readers re-announce"
    );
    apply_msgs(&mut harness);
    harness.run();

    // 4. Area header (Role::Button) activates inline rename on Enter; Esc cancels rename only.
    harness.key_press(EguiKey::Enter);
    harness.run();
    assert!(
        harness
            .query_by_role_and_label(Role::TextInput, "Rename area: Garden")
            .is_some(),
        "Enter on area header Role::Button must open inline rename"
    );
    harness.key_press(EguiKey::Escape);
    harness.run();
    assert!(harness.state().state.map_open);

    // 5. Escape when idle closes the map and returns focus to sidebar "Area map" button.
    harness.key_press(EguiKey::Escape);
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert!(!harness.state().state.map_open);
    assert!(
        harness
            .get_by_role_and_label(Role::Button, i18n::t(Key::SidebarAreaMap))
            .is_focused(),
        "Escape closing the map must return keyboard focus to sidebar Area map button"
    );
}

#[test]
fn map2d_area_header_accesskit_click_opens_inline_rename() {
    use camdeck_config::areas::Area;

    let _restore = setup_english_dark();
    let env = Env::new();
    let mut state = state_for_areas(&env.data_dir);
    state.settings.areas = vec![Area {
        id: "area:garden".into(),
        name: "Garden".into(),
        cameras: vec![DeviceId::lan("garden-1")],
        map_rect: None,
    }];
    state.map_open = true;
    let mut harness = whole_window(&env, state);
    harness.run();

    let garden_label = i18n::map_area_a11y("Garden", 1);

    // A plain single pointer click does not unexpectedly open inline rename (keeps header
    // drag-friendly), while AccessKit default action (Action::Click) activates inline rename.
    harness
        .get_by_role_and_label(Role::Button, &garden_label)
        .click();
    harness.run();
    assert!(
        harness
            .query_by_role_and_label(Role::TextInput, "Rename area: Garden")
            .is_none(),
        "single pointer click on area header must not open inline rename"
    );

    harness
        .get_by_role_and_label(Role::Button, &garden_label)
        .click_accesskit();
    harness.run();
    let rename = harness.get_by_role_and_label(Role::TextInput, "Rename area: Garden");
    assert!(
        rename.is_focused(),
        "AccessKit Click default action on area header Role::Button must open and focus inline rename"
    );
}

#[test]
fn map2d_escape_with_collapsed_sidebar_focuses_toggle_and_does_not_steal_on_reopen() {
    use camdeck_config::areas::Area;

    let _restore = setup_english_dark();
    let env = Env::new();
    let mut state = state_for_areas(&env.data_dir);
    state.settings.areas = vec![Area {
        id: "area:garden".into(),
        name: "Garden".into(),
        cameras: vec![DeviceId::lan("garden-1")],
        map_rect: None,
    }];
    let mut harness = whole_window(&env, state);
    harness.run();

    // Open the map from the sidebar, then collapse the sidebar while the map is open.
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::SidebarAreaMap))
        .click();
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert!(harness.state().state.map_open);

    harness
        .get_by_role_and_label(Role::Button, i18n::toggle_sidebar())
        .click();
    harness.run();
    assert!(!harness.state().ui.sidebar_open);

    // Move focus onto a canvas area so Escape is pressed from inside the map.
    harness
        .get_by_role_and_label(Role::Button, &i18n::map_area_a11y("Garden", 1))
        .focus();
    harness.run();

    // Press Escape: closes map, lands focus on the visible sidebar toggle, and does NOT leave a
    // stale `focus_area_map` request behind.
    harness.key_press(EguiKey::Escape);
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert!(!harness.state().state.map_open);
    assert!(
        !harness.state().ui.list.focus_area_map,
        "closing map with collapsed sidebar must not leave focus_area_map set"
    );
    assert!(
        harness
            .get_by_role_and_label(Role::Button, i18n::toggle_sidebar())
            .is_focused(),
        "closing map with collapsed sidebar must land focus on the visible sidebar toggle"
    );

    // Reopen the sidebar: focus must stay on the toggle button and never be stolen by "Area map".
    harness.key_press(EguiKey::Space);
    harness.run();
    assert!(harness.state().ui.sidebar_open);
    assert!(
        !harness
            .get_by_role_and_label(Role::Button, i18n::t(Key::SidebarAreaMap))
            .is_focused(),
        "reopening the sidebar must not steal focus onto Area map"
    );
    assert!(
        harness
            .get_by_role_and_label(Role::Button, i18n::toggle_sidebar())
            .is_focused(),
        "focus must remain on the sidebar toggle button after reopening the sidebar"
    );
}

#[test]
fn map2d_back_to_grid_restores_focus_with_open_and_collapsed_sidebar() {
    use camdeck_config::areas::Area;

    let _restore = setup_english_dark();
    let env = Env::new();
    let mut state = state_for_areas(&env.data_dir);
    state.settings.areas = vec![Area {
        id: "area:garden".into(),
        name: "Garden".into(),
        cameras: vec![DeviceId::lan("garden-1")],
        map_rect: None,
    }];
    let mut harness = whole_window(&env, state);
    harness.run();

    // 1. Sidebar open: clicking "Back to grid" returns focus to sidebar "Area map" button.
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::SidebarAreaMap))
        .click();
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert!(harness.state().state.map_open);

    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::MapBackToGrid))
        .click();
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert!(!harness.state().state.map_open);
    assert!(
        harness
            .get_by_role_and_label(Role::Button, i18n::t(Key::SidebarAreaMap))
            .is_focused(),
        "Back to grid with visible sidebar must return focus to sidebar Area map button"
    );

    // 2. Sidebar collapsed: clicking "Back to grid" returns focus to the visible sidebar toggle
    //    and leaves no stale `focus_area_map` request.
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::SidebarAreaMap))
        .click();
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert!(harness.state().state.map_open);

    harness
        .get_by_role_and_label(Role::Button, i18n::toggle_sidebar())
        .click();
    harness.run();
    assert!(!harness.state().ui.sidebar_open);

    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::MapBackToGrid))
        .click();
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert!(!harness.state().state.map_open);
    assert!(!harness.state().ui.list.focus_area_map);
    assert!(
        harness
            .get_by_role_and_label(Role::Button, i18n::toggle_sidebar())
            .is_focused(),
        "Back to grid with collapsed sidebar must return focus to sidebar toggle button"
    );
}

#[test]
fn map2d_sidebar_button_visible_with_zero_areas_and_opens_empty_state() {
    let _restore = setup_english_dark();
    let env = Env::new();

    // 1. With cameras and zero areas: sidebar Area map button is visible, opens empty state with
    //    explanation, Create area CTA, and ADR-0060 suggestions (never applied silently).
    let state = state_for_areas(&env.data_dir);
    assert!(state.areas().is_empty());
    let mut harness = whole_window(&env, state);
    harness.run();

    let map_btn = harness.get_by_role_and_label(Role::Button, i18n::t(Key::SidebarAreaMap));
    assert_eq!(map_btn.accesskit_node().toggled(), Some(Toggled::False));
    map_btn.click();
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert!(harness.state().state.map_open);
    assert!(
        harness.state().state.areas().is_empty(),
        "opening the map must never apply area suggestions silently"
    );

    // Empty state explains areas and shows both Create area and ADR-0060 suggestion buttons.
    let _ = harness.get_by_role_and_label(Role::Heading, i18n::t(Key::MapEmptyAreasTitle));
    let _ = harness.get_by_role_and_label(Role::Button, "Accept suggestion: Garden");
    let _ = harness.get_by_role_and_label(Role::Button, "Ignore suggestion: Garden");

    // Closing the map while zero areas exist still returns focus to the visible sidebar Area map.
    harness.key_press(EguiKey::Escape);
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert!(!harness.state().state.map_open);
    assert!(
        harness
            .get_by_role_and_label(Role::Button, i18n::t(Key::SidebarAreaMap))
            .is_focused(),
        "Escape from zero-area map must return focus to sidebar Area map button"
    );

    // Reopen and click Create area from the empty state card: opens & focuses the inline input,
    // creating an area immediately leaves the empty state and renders the 2D canvas.
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::SidebarAreaMap))
        .click();
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::MapEmptyCreateArea))
        .click();
    harness.run();
    let input = harness.get_by_role_and_label(Role::TextInput, i18n::t(Key::AreasNewLabel));
    assert!(
        input.is_focused(),
        "Create area button must focus the new-area input"
    );
    input.type_text("Backyard");
    harness.run();
    harness.key_press(EguiKey::Enter);
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert_eq!(harness.state().state.areas().len(), 1);
    assert_eq!(harness.state().state.areas()[0].name, "Backyard");
    assert!(
        harness
            .query_by_role_and_label(Role::Heading, i18n::t(Key::MapEmptyAreasTitle))
            .is_none(),
        "creating the first area must leave the empty state"
    );
    let _ = harness.get_by_role_and_label(Role::Button, &i18n::map_area_a11y("Backyard", 0));
}

#[test]
fn map2d_empty_state_with_zero_cameras_renders_in_dark_and_light_modes() {
    let _restore = setup_english_dark();
    let env = Env::new();

    for (mode, accent) in [
        (ThemeMode::Dark, AccentPref::Blue),
        (ThemeMode::Light, AccentPref::Rose),
    ] {
        theme::set_mode(mode);
        theme::set_accent(accent);
        let state = AppState::new(&env.data_dir, &Config::default(), Layout::default());
        assert!(state.cameras.is_empty() && state.areas().is_empty());
        let mut harness = whole_window(&env, state);
        harness.run();

        // Sidebar Area map button is visible even with zero cameras and zero areas.
        harness
            .get_by_role_and_label(Role::Button, i18n::t(Key::SidebarAreaMap))
            .click();
        harness.run();
        apply_msgs(&mut harness);
        harness.run();
        assert!(harness.state().state.map_open);

        let _ = harness.get_by_role_and_label(Role::Heading, i18n::t(Key::MapEmptyAreasTitle));
        let create_rect = harness
            .get_by_role_and_label(Role::Button, i18n::t(Key::MapEmptyCreateArea))
            .rect();
        // Empty-state Add camera sits in the central pane right beside Create area (distinct from
        // the rail/sidebar Add camera buttons).
        let add_in_card = harness
            .query_all_by_role_and_label(Role::Button, i18n::add_camera())
            .find(|n| n.rect().min.x >= create_rect.max.x - 1.0)
            .expect("empty-state Add camera button should sit beside Create area");
        add_in_card.click();
        harness.run();
        assert!(
            harness
                .state()
                .msgs
                .iter()
                .any(|m| matches!(m, Msg::OpenAddCamera)),
            "clicking Add camera in empty map state must open Add camera ({mode:?}, {accent:?})"
        );
    }
}

// ---- w10-claude-sync: account keys (ADR-0051, decision A) ----

fn sync_account() -> camdeck_app::sync_flow::Account {
    camdeck_app::sync_flow::Account {
        email: "a@b.c".into(),
    }
}

/// Signed in; the key step answered `outcome`.
fn keys_state(dir: &Path, outcome: camdeck_app::sync_flow::KeyOutcome) -> AppState {
    let mut state = sync_state(dir, true);
    state.sync.restored(true, Some(sync_account()));
    state.sync.keys_ready(Ok(outcome));
    state
}

#[allow(clippy::expect_used)] // a test helper: a failed setup should panic
fn new_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime")
}

#[test]
fn the_recovery_code_is_shown_once_and_saving_it_starts_the_first_sync() {
    use camdeck_app::sync_flow::{KeyOutcome, KeyPhase, RecoveryText, SyncStatus};

    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let rt = new_runtime();
    let code = "ABCD-EFGH-JKMN-PQRS-TVWX-YZ23";
    let state = keys_state(
        home.path(),
        KeyOutcome::NewRecovery(RecoveryText::new(code.into())),
    );
    let mut harness = sync_harness(state, home.path(), &rt);

    let title = harness.get_by_label(i18n::t(Key::SyncRecoveryTitle));
    assert_eq!(
        title.accesskit_node().live(),
        Live::Polite,
        "a screen reader hears the card appear"
    );
    let _ = harness.get_by_label(code);
    let _ = harness.get_by_role_and_label(Role::Button, i18n::t(Key::SyncRecoveryCopy));
    assert!(
        harness
            .query_by_label(i18n::t(Key::SyncRecoveryReplaced))
            .is_none(),
        "a first code replaces nothing"
    );
    assert!(
        harness
            .query_by_role_and_label(Role::Button, i18n::t(Key::SyncNow))
            .is_none(),
        "no sync before the code is saved"
    );
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::SyncRecoverySaved))
        .click();
    harness.run();
    let sent = &harness.state().sent;
    assert!(sent.iter().any(|m| m == "SyncRecoverySaved"), "{sent:?}");
    assert!(
        sent.iter().all(|m| !m.contains("ABCD")),
        "the code is never printed"
    );
    assert_eq!(harness.state().state.sync.keys, KeyPhase::Ready);
    assert_eq!(harness.state().state.sync.status, SyncStatus::Syncing);
    assert!(
        harness.query_by_label(code).is_none(),
        "the code is gone for good"
    );
}

#[test]
fn a_replacement_recovery_code_says_the_old_one_no_longer_works() {
    use camdeck_app::sync_flow::{KeyOutcome, KeyPhase, RecoveryText};

    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let rt = new_runtime();
    let code = "ABCD-EFGH-JKMN-PQRS-TVWX-YZ23";
    let mut state = keys_state(home.path(), KeyOutcome::Ready);
    state.sync.keys = KeyPhase::ShowRecovery {
        code: RecoveryText::new(code.into()),
        replaced: true,
    };
    let harness = sync_harness(state, home.path(), &rt);

    let _ = harness.get_by_label(code);
    let _ = harness.get_by_label(i18n::t(Key::SyncRecoveryReplaced));
}

#[test]
fn a_new_pc_shows_its_approval_code_and_can_unlock_with_the_recovery_code() {
    use camdeck_app::sync_flow::KeyOutcome;

    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let rt = new_runtime();
    let state = keys_state(
        home.path(),
        KeyOutcome::AwaitingApproval {
            code: Some("ABCD-EFGH".into()),
            confirmed: false,
        },
    );
    let mut harness = sync_harness(state, home.path(), &rt);

    let title = harness.get_by_label(i18n::t(Key::SyncApprovalTitle));
    assert_eq!(title.accesskit_node().live(), Live::Polite);
    let code = harness.get_by_role_and_label(Role::Label, "ABCD-EFGH");
    assert_eq!(
        code.accesskit_node().label().as_deref(),
        Some(i18n::sync_approval_code("ABCD-EFGH").as_str()),
        "a screen reader says what the letters are for"
    );
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::SyncApprovalCheck))
        .click();
    harness.run();
    assert!(
        harness
            .state()
            .sent
            .iter()
            .any(|m| m == "SyncCheckApproval"),
        "{:?}",
        harness.state().sent
    );
    // The answer: still waiting.
    harness
        .state_mut()
        .state
        .sync
        .keys_ready(Ok(KeyOutcome::AwaitingApproval {
            code: Some("ABCD-EFGH".into()),
            confirmed: false,
        }));
    harness.run();

    let field = harness.get_by_role_and_label(Role::TextInput, i18n::t(Key::SyncRecoverField));
    field.focus();
    field.set_text_value_accesskit("WXYZ-2345");
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::SyncRecoverButton))
        .click();
    harness.run();
    let sent = &harness.state().sent;
    assert!(
        sent.iter()
            .any(|m| m.starts_with("SyncKeyAction(Recover") && !m.contains("WXYZ")),
        "the code is sent but never printed: {sent:?}"
    );
    assert!(harness.state().state.sync.key_busy);
}

fn devices_state(dir: &Path) -> AppState {
    use camdeck_app::sync_flow::{DeviceRow, KeyOutcome, KeyView, PendingRow, SyncReport};
    let mut state = keys_state(dir, KeyOutcome::Ready);
    state.sync.finished(Ok(SyncReport::default()));
    state.sync.key_view_ready(Ok(KeyView {
        devices: vec![
            DeviceRow {
                id: "d1".into(),
                name: "desk".into(),
                this_device: true,
            },
            DeviceRow {
                id: "d3".into(),
                name: "laptop".into(),
                this_device: false,
            },
        ],
        pending: vec![PendingRow {
            id: "d2".into(),
            name: "tablet".into(),
            code: Some("ABCD-EFGH".into()),
        }],
    }));
    state
}

#[test]
fn a_waiting_device_is_approved_with_its_code_in_the_description() {
    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let rt = new_runtime();
    let mut harness = sync_harness(devices_state(home.path()), home.path(), &rt);

    let _ = harness.get_by_label(&i18n::sync_this_device("desk"));
    let approve = harness.get_by_role_and_label(Role::Button, i18n::t(Key::SyncApprove));
    let words = approve
        .accesskit_node()
        .description()
        .unwrap_or_default()
        .to_owned();
    assert!(
        words.contains("tablet") && words.contains("ABCD-EFGH"),
        "the button says who and which code: {words}"
    );
    approve.click();
    harness.run();
    assert!(
        harness
            .state()
            .sent
            .iter()
            .any(|m| m == "SyncKeyAction(Approve(\"d2\"))"),
        "{:?}",
        harness.state().sent
    );
    let _ = harness.get_by_role_and_label(Role::Button, i18n::t(Key::SyncDeny));
}

#[test]
fn a_new_pc_without_a_code_yet_says_it_waits_for_the_other_device() {
    use camdeck_app::sync_flow::KeyOutcome;

    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let rt = new_runtime();
    let state = keys_state(
        home.path(),
        KeyOutcome::AwaitingApproval {
            code: None,
            confirmed: false,
        },
    );
    let harness = sync_harness(state, home.path(), &rt);

    let _ = harness.get_by_label(i18n::t(Key::SyncApprovalWaiting));
    assert!(
        harness
            .query_by_label(i18n::t(Key::SyncApprovalHint))
            .is_none(),
        "no code to match yet"
    );
    assert!(
        harness
            .query_by_role_and_label(Role::Button, i18n::t(Key::SyncCodesMatch))
            .is_none(),
        "nothing to confirm without a code"
    );
    let _ = harness.get_by_role_and_label(Role::Button, i18n::t(Key::SyncApprovalCheck));
}

#[test]
fn a_new_pc_confirms_the_codes_match_by_keyboard_before_it_trusts_the_other_device() {
    use camdeck_app::sync_flow::{KeyDone, KeyOutcome, KeyPhase};

    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let rt = new_runtime();
    let state = keys_state(
        home.path(),
        KeyOutcome::AwaitingApproval {
            code: Some("ABCD-EFGH".into()),
            confirmed: false,
        },
    );
    let mut harness = sync_harness(state, home.path(), &rt);

    let _ = harness.get_by_label(i18n::t(Key::SyncCodesMatchHint));
    let button = harness.get_by_role_and_label(Role::Button, i18n::t(Key::SyncCodesMatch));
    let words = button
        .accesskit_node()
        .description()
        .unwrap_or_default()
        .to_owned();
    assert!(
        words.contains("ABCD-EFGH"),
        "the button says which code it confirms: {words}"
    );
    button.focus();
    harness.run_steps(2);
    harness.key_press(EguiKey::Enter);
    harness.run_steps(2);
    assert!(
        harness
            .state()
            .sent
            .iter()
            .any(|m| m == "SyncKeyAction(ConfirmPairing)"),
        "{:?}",
        harness.state().sent
    );
    assert!(harness.state().state.sync.key_busy);

    // Confirmed: the button is gone and the page says what is left to do.
    harness
        .state_mut()
        .state
        .sync
        .key_done(Ok(KeyDone::PairingConfirmed));
    harness.run();
    assert_eq!(
        harness.state().state.sync.keys,
        KeyPhase::AwaitingApproval {
            code: Some("ABCD-EFGH".into()),
            confirmed: true
        }
    );
    assert!(
        harness
            .query_by_role_and_label(Role::Button, i18n::t(Key::SyncCodesMatch))
            .is_none()
    );
    let _ = harness.get_by_label(i18n::t(Key::SyncCodesConfirmed));
    let _ = harness.get_by_role_and_label(Role::Button, i18n::t(Key::SyncApprovalCheck));
}

#[test]
fn a_changed_device_list_is_announced_until_the_user_has_seen_it() {
    use camdeck_app::sync_flow::{DeviceRow, KeyView};

    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let rt = new_runtime();
    let mut state = devices_state(home.path());
    state.sync.key_view_ready(Ok(KeyView {
        devices: vec![DeviceRow {
            id: "d1".into(),
            name: "desk".into(),
            this_device: true,
        }],
        pending: Vec::new(),
    }));
    let mut harness = sync_harness(state, home.path(), &rt);

    let words = i18n::sync_devices_removed("laptop");
    let notice = harness.get_by_label(&words);
    assert_eq!(notice.accesskit_node().live(), Live::Polite);
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::SyncNoticeSeen))
        .click();
    harness.run();
    assert!(
        harness
            .state()
            .sent
            .iter()
            .any(|m| m == "SyncDeviceNoticeSeen"),
        "{:?}",
        harness.state().sent
    );
    assert!(harness.query_by_label(&words).is_none(), "seen: gone");
}

#[test]
fn a_request_without_a_code_cannot_be_approved_and_can_be_checked_again() {
    use camdeck_app::sync_flow::PendingRow;

    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let rt = new_runtime();
    let mut state = devices_state(home.path());
    let mut view = state.sync.key_view.clone().expect("a device list");
    view.pending = vec![PendingRow {
        id: "d2".into(),
        name: "tablet".into(),
        code: None,
    }];
    state.sync.key_view_ready(Ok(view));
    let mut harness = sync_harness(state, home.path(), &rt);

    let approve = harness.get_by_role_and_label(Role::Button, i18n::t(Key::SyncApprove));
    assert!(
        approve.accesskit_node().is_disabled(),
        "nothing to match, nothing to approve"
    );
    let words = approve
        .accesskit_node()
        .description()
        .unwrap_or_default()
        .to_owned();
    assert!(
        words.contains(i18n::t(Key::SyncPendingWaiting)),
        "the button says why: {words}"
    );
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::SyncApprovalCheck))
        .click();
    harness.run();
    assert!(
        harness
            .state()
            .sent
            .iter()
            .any(|m| m == "SyncRefreshDevices"),
        "{:?}",
        harness.state().sent
    );
}

/// The button labelled `label` whose description is `description`.
fn button_described<'a>(
    harness: &'a Harness<'_, SyncUi>,
    label: &'a str,
    description: &str,
) -> egui_kittest::Node<'a> {
    harness
        .query_all_by_role_and_label(Role::Button, label)
        .find(|n| n.accesskit_node().description().as_deref() == Some(description))
        .unwrap_or_else(|| panic!("no {label} button described as {description}"))
}

#[test]
fn removing_a_device_asks_first_with_cancel_focused() {
    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let rt = new_runtime();
    let mut harness = sync_harness(devices_state(home.path()), home.path(), &rt);
    let remove = i18n::t(Key::SyncRemoveDevice);
    let ask = i18n::sync_remove_ask("laptop");

    assert_eq!(
        harness
            .query_all_by_role_and_label(Role::Button, remove)
            .count(),
        1,
        "this PC has no Remove button"
    );
    button_described(&harness, remove, "laptop").click();
    harness.run();
    harness.run();
    let question = harness.get_by_label(&ask);
    assert_eq!(question.accesskit_node().live(), Live::Polite);
    assert!(
        button_described(&harness, i18n::t(Key::Cancel), &ask).is_focused(),
        "Cancel takes focus (ui-dna §3.7)"
    );
    assert!(
        !harness.state().sent.iter().any(|m| m.contains("Remove")),
        "nothing is removed before the confirm"
    );
    button_described(&harness, remove, &ask).click();
    harness.run();
    assert!(
        harness
            .state()
            .sent
            .iter()
            .any(|m| m == "SyncKeyAction(Remove(\"d3\"))"),
        "{:?}",
        harness.state().sent
    );
    assert!(
        harness.query_by_label(&ask).is_none(),
        "the question closes"
    );
}

#[test]
fn regenerating_the_recovery_code_asks_first_and_cancel_keeps_the_old_one() {
    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let rt = new_runtime();
    let mut harness = sync_harness(devices_state(home.path()), home.path(), &rt);
    let ask = i18n::t(Key::SyncRegenerateAsk);

    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::SyncRegenerate))
        .click();
    harness.run();
    harness.run();
    assert!(button_described(&harness, i18n::t(Key::Cancel), ask).is_focused());
    button_described(&harness, i18n::t(Key::Cancel), ask).click();
    harness.run();
    assert!(harness.query_by_label(ask).is_none());
    assert!(
        !harness
            .state()
            .sent
            .iter()
            .any(|m| m.contains("Regenerate")),
        "{:?}",
        harness.state().sent
    );

    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::SyncRegenerate))
        .click();
    harness.run();
    button_described(&harness, i18n::t(Key::SyncRegenerateConfirm), ask).click();
    harness.run();
    assert!(
        harness
            .state()
            .sent
            .iter()
            .any(|m| m == "SyncKeyAction(RegenerateRecovery)"),
        "{:?}",
        harness.state().sent
    );
}

#[test]
fn a_failed_key_action_is_an_assertive_alert() {
    use camdeck_app::sync_flow::SyncError;

    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let rt = new_runtime();
    let mut state = devices_state(home.path());
    state.sync.key_error = Some(SyncError::LastDevice);
    let harness = sync_harness(state, home.path(), &rt);

    let error = alert(&harness, i18n::t(Key::SyncErrorLastDevice));
    assert_eq!(error.accesskit_node().role(), Role::Alert);
    assert_eq!(error.accesskit_node().live(), Live::Assertive);
}

#[test]
fn the_title_bar_says_when_the_keys_wait_for_the_user() {
    use camdeck_app::sync_flow::{KeyOutcome, SyncStatusText};
    use camdeck_app::ui::sync_settings;

    let _restore = setup_english_dark();
    let env = Env::new();
    let (mut state, _) = state_with_camera(env.data_dir.root());
    state.sync.available = true;
    state.sync.restored(true, Some(sync_account()));
    state.sync.keys_ready(Ok(KeyOutcome::AwaitingApproval {
        code: Some("ABCD-EFGH".into()),
        confirmed: false,
    }));
    let mut harness = whole_window(&env, state);
    harness.run();

    let (_, words) = harness.state().state.sync.indicator();
    assert_eq!(words, SyncStatusText::NeedsKey);
    let tip = i18n::sync_indicator_tip(sync_settings::status_text(words));
    let node = harness.get_by_label(&tip);
    assert_eq!(node.accesskit_node().role(), Role::Status);
}

// ============================================================================
// About dialog (Q-05): links, safe HTTPS opener, copy version info, keyboard,
// light/dark + accent, and Vietnamese localization.
// ============================================================================

struct AboutHs {
    state: AppState,
    mem: camdeck_app::ui::about::AboutState,
    popups: PopupManager,
    open: bool,
    msgs: Vec<Msg>,
}

fn about_body_harness(state: AppState) -> Harness<'static, AboutHs> {
    let mut harness = Harness::builder()
        .with_size(egui::vec2(440.0, 960.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut AboutHs| {
                let emitted = camdeck_app::ui::about::show_body(ui, &hs.state, &mut hs.mem);
                hs.msgs.extend(emitted);
            },
            AboutHs {
                state,
                mem: Default::default(),
                popups: PopupManager::default(),
                open: true,
                msgs: Vec::new(),
            },
        );
    harness.run();
    harness
}

fn about_dialog_harness(state: AppState) -> Harness<'static, AboutHs> {
    let mut popups = PopupManager::default();
    popups.set_embed_fallback(true);
    let mut harness = Harness::builder()
        .with_size(egui::vec2(520.0, 980.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut AboutHs| {
                if !hs.open {
                    return;
                }
                let spec = ModalSpec::new(
                    egui::Id::unique(("camdeck.dialog", "about")),
                    "about",
                    i18n::t(Key::AboutTitle),
                )
                .widths(380.0, 460.0)
                .default_size(440.0, 900.0)
                .min_size(380.0, 420.0)
                .resizable(true)
                .show_footer(false);
                let (emitted, closed) = camdeck_app::ui::about::show(
                    ui.ctx(),
                    &mut hs.popups,
                    spec,
                    &hs.state,
                    &mut hs.mem,
                );
                hs.msgs.extend(emitted);
                if closed {
                    hs.open = false;
                }
            },
            AboutHs {
                state,
                mem: Default::default(),
                popups,
                open: true,
                msgs: Vec::new(),
            },
        );
    harness.run();
    harness
}

#[test]
fn about_dialog_exposes_every_required_link_with_link_role_and_opens_safe_https_urls() {
    use camdeck_app::links::{self, ProjectLink};

    let _restore = setup_english_dark();
    let env = Env::new();
    let state = AppState::new(&env.data_dir, &Config::default(), Layout::default());
    let mut harness = about_body_harness(state);

    let expected_web_links = [
        (Key::AboutRepository, ProjectLink::Repository),
        (Key::AboutDocumentation, ProjectLink::Documentation),
        (Key::AboutReleaseNotes, ProjectLink::Releases),
        (Key::AboutReportBug, ProjectLink::ReportBug),
        (Key::AboutRequestFeature, ProjectLink::RequestFeature),
        (Key::AboutSecurityPolicy, ProjectLink::SecurityPolicy),
        (Key::AboutPrivacy, ProjectLink::PrivacyPolicy),
        (Key::AboutLicenseShort, ProjectLink::License),
    ];

    for (key, target) in expected_web_links {
        let label = i18n::t(key);
        let node = harness.get_by_role_and_label(Role::Link, label);
        let rect = node.rect();
        assert!(
            rect.height() >= 28.0 && rect.width() >= 28.0,
            "link {label:?} target size too small: {rect:?}"
        );
        node.click();
        harness.step();
        let opened: Vec<String> = harness
            .output()
            .platform_output
            .commands
            .iter()
            .filter_map(|cmd| match cmd {
                egui::OutputCommand::OpenUrl(u) => Some(u.url.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            opened,
            vec![target.url().to_owned()],
            "clicking {label:?} should open {}",
            target.url()
        );
        assert!(
            links::is_safe_https_url(target.url()),
            "URL constant must be valid https: {}",
            target.url()
        );
        harness.run();
    }

    // Third-party licences opens the local notices file via Msg::OpenNotices.
    let notices_label = i18n::t(Key::AboutNotices);
    let notices_node = harness.get_by_role_and_label(Role::Link, notices_label);
    let notices_rect = notices_node.rect();
    assert!(
        notices_rect.height() >= 28.0 && notices_rect.width() >= 28.0,
        "notices link target size too small: {notices_rect:?}"
    );
    notices_node.click();
    harness.run();
    assert!(
        harness
            .state()
            .msgs
            .iter()
            .any(|m| matches!(m, Msg::OpenNotices)),
        "expected Msg::OpenNotices, got {:?}",
        harness.state().msgs
    );
}

#[test]
fn about_copy_version_info_copies_sanitized_text_and_shows_copied_feedback() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let state = AppState::new(&env.data_dir, &Config::default(), Layout::default());
    let mut harness = about_body_harness(state);

    let copy_label = i18n::t(Key::AboutCopyVersionInfo);
    let copy_btn = harness.get_by_role_and_label(Role::Button, copy_label);
    let rect = copy_btn.rect();
    assert!(
        rect.height() >= 28.0 && rect.width() >= 28.0,
        "copy button target size too small: {rect:?}"
    );
    copy_btn.click();
    harness.step();
    let copied: Vec<String> = harness
        .output()
        .platform_output
        .commands
        .iter()
        .filter_map(|cmd| match cmd {
            egui::OutputCommand::CopyText(t) => Some(t.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(copied.len(), 1, "expected one CopyText command: {copied:?}");
    let text = &copied[0];
    assert!(text.contains(camdeck_app::brand::APP_NAME), "{text}");
    assert!(text.contains(env!("CARGO_PKG_VERSION")), "{text}");
    assert!(text.contains("OS:"), "{text}");
    assert!(text.contains("Build:"), "{text}");
    assert!(
        !text.contains('@')
            && !text.contains('\\')
            && !text.contains(":/")
            && !text.contains("/Users/")
            && !text.contains("/home/"),
        "copied version info must not contain user paths or email: {text}"
    );
    if let Ok(profile) = std::env::var("USERPROFILE")
        && !profile.is_empty()
    {
        assert!(
            !text
                .to_ascii_lowercase()
                .contains(&profile.to_ascii_lowercase()),
            "copied version info leaked USERPROFILE: {text}"
        );
    }

    harness.run();
    let _ = harness.get_by_role_and_label(Role::Button, i18n::t(Key::SettingsMcpCopied));
}

#[test]
fn about_check_for_updates_emits_message_and_disables_while_busy() {
    use camdeck_app::state::UpdateStatus;

    let _restore = setup_english_dark();
    let env = Env::new();
    let state = AppState::new(&env.data_dir, &Config::default(), Layout::default());
    let mut harness = about_body_harness(state);

    let check_label = i18n::t(Key::UpdateCheck);
    harness
        .get_by_role_and_label(Role::Button, check_label)
        .click();
    harness.run();
    assert!(
        harness
            .state()
            .msgs
            .iter()
            .any(|m| matches!(m, Msg::CheckForUpdates)),
        "expected Msg::CheckForUpdates, got {:?}",
        harness.state().msgs
    );

    harness.state_mut().state.update = UpdateStatus::Checking;
    harness.run();
    let btn = harness.get_by_role_and_label(Role::Button, check_label);
    assert!(
        btn.accesskit_node().is_disabled(),
        "Check for updates must be disabled while checking"
    );
}

#[test]
fn about_dialog_keyboard_tab_order_enter_activation_and_escape_close() {
    use camdeck_app::links;

    let _restore = setup_english_dark();
    let env = Env::new();
    let state = AppState::new(&env.data_dir, &Config::default(), Layout::default());
    let mut harness = about_dialog_harness(state);

    // Tab forward until focus lands on Copy version info, then Check for updates, then Repository.
    let copy_label = i18n::t(Key::AboutCopyVersionInfo);
    let check_label = i18n::t(Key::UpdateCheck);
    let repo_label = i18n::t(Key::AboutRepository);

    let mut reached_copy = false;
    let mut reached_check = false;
    let mut reached_repo = false;
    for _ in 0..16 {
        harness.key_press(EguiKey::Tab);
        harness.run();
        if harness
            .get_by_role_and_label(Role::Button, copy_label)
            .is_focused()
        {
            reached_copy = true;
        } else if reached_copy
            && harness
                .get_by_role_and_label(Role::Button, check_label)
                .is_focused()
        {
            reached_check = true;
        } else if reached_check
            && harness
                .get_by_role_and_label(Role::Link, repo_label)
                .is_focused()
        {
            reached_repo = true;
            break;
        }
    }
    assert!(reached_copy, "Tab did not reach Copy version info");
    assert!(
        reached_check,
        "Tab did not move from Copy version info to Check for updates"
    );
    assert!(
        reached_repo,
        "Tab did not move from Check for updates to Repository link"
    );

    // Pressing Enter on the focused Repository link opens the HTTPS repository URL.
    // `key_press` runs both KeyDown (where egui triggers link activation) and KeyUp (which clears
    // commands on the next frame), so dispatch KeyDown first to inspect the emitted OpenUrl.
    harness.key_down(EguiKey::Enter);
    harness.step();
    let opened: Vec<String> = harness
        .output()
        .platform_output
        .commands
        .iter()
        .filter_map(|cmd| match cmd {
            egui::OutputCommand::OpenUrl(u) => Some(u.url.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(opened, vec![links::REPOSITORY.to_owned()]);
    harness.key_up(EguiKey::Enter);
    harness.run();

    // Pressing Escape closes the About dialog.
    harness.key_press(EguiKey::Escape);
    harness.run();
    assert!(
        !harness.state().open,
        "Escape should close the About dialog"
    );
}

#[test]
fn about_dialog_renders_in_light_dark_rose_accent_and_vietnamese() {
    let _restore = setup_english_dark();
    let env = Env::new();

    for (lang, mode, accent) in [
        (Lang::En, ThemeMode::Dark, AccentPref::default()),
        (Lang::En, ThemeMode::Light, AccentPref::default()),
        (Lang::En, ThemeMode::Light, AccentPref::Rose),
        (Lang::Vi, ThemeMode::Dark, AccentPref::default()),
    ] {
        i18n::set_lang(lang);
        theme::set_mode(mode);
        theme::set_accent(accent);
        let state = AppState::new(&env.data_dir, &Config::default(), Layout::default());
        let harness = about_body_harness(state);

        let _ = harness.get_by_role_and_label(Role::Button, i18n::t(Key::AboutCopyVersionInfo));
        let _ = harness.get_by_role_and_label(Role::Button, i18n::t(Key::UpdateCheck));
        for key in [
            Key::AboutRepository,
            Key::AboutDocumentation,
            Key::AboutReleaseNotes,
            Key::AboutReportBug,
            Key::AboutRequestFeature,
            Key::AboutSecurityPolicy,
            Key::AboutPrivacy,
            Key::AboutLicenseShort,
            Key::AboutNotices,
        ] {
            let label = i18n::t(key);
            let _ = harness.get_by_role_and_label(Role::Link, label);
            assert!(!label.contains('@'), "link label contains @: {label}");
        }
    }
}

#[test]
fn about_dialog_exposes_headings_live_update_statuses_and_no_unnamed_image() {
    use camdeck_app::state::UpdateStatus;
    use camdeck_app::update::{Asset, Release, UpdateError, Version};

    let _restore = setup_english_dark();
    let env = Env::new();
    let mut state = AppState::new(&env.data_dir, &Config::default(), Layout::default());
    state.update = UpdateStatus::UpToDate;
    let mut harness = about_body_harness(state);

    // Decorative brand mark must not expose an unnamed Role::Image (WCAG 1.1.1).
    let unnamed_images = harness
        .query_all_by_role(Role::Image)
        .filter(|n| n.accesskit_node().label().is_none_or(|l| l.is_empty()))
        .count();
    assert_eq!(unnamed_images, 0, "found unnamed Role::Image in About");

    // Semantic heading structure (WCAG 1.3.1).
    let _ = harness.get_by_role_and_label(Role::Heading, camdeck_app::brand::APP_NAME);
    let _ = harness.get_by_role_and_label(Role::Heading, i18n::t(Key::AboutSectionProject));
    let _ = harness.get_by_role_and_label(Role::Heading, i18n::t(Key::AboutSectionLegal));
    let _ = harness.get_by_role_and_label(Role::Heading, i18n::t(Key::AboutBuiltWith));

    // UpToDate status chip is exposed as a polite status live region (WCAG 4.1.3).
    let up_to_date = harness.get_by_role_and_label(Role::Status, i18n::t(Key::AboutUpToDateChip));
    assert_eq!(up_to_date.accesskit_node().live(), Live::Polite);

    // Built-with stack chips are exposed to AccessKit.
    for tech in ["egui", "tract", "YOLOX-nano", "FFmpeg", "Rust"] {
        let _ =
            harness.get_by(move |n| n.role() == Role::Label && n.value().as_deref() == Some(tech));
    }

    // NoReleases uses a wrapping polite status region.
    harness.state_mut().state.update = UpdateStatus::NoReleases;
    harness.run();
    let no_rel = harness.get_by_role_and_label(Role::Status, i18n::t(Key::UpdateNoReleases));
    assert_eq!(no_rel.accesskit_node().live(), Live::Polite);

    // Failed update uses an assertive Alert live region (WCAG 4.1.3).
    harness.state_mut().state.update = UpdateStatus::Failed(UpdateError::Offline);
    harness.run();
    let fail_text = i18n::update_failed(&UpdateError::Offline);
    let alert_node = alert(&harness, &fail_text);
    assert_eq!(alert_node.accesskit_node().live(), Live::Assertive);

    // A found update is a "View update" button that opens the one update dialog (UX-53); the
    // release link lives in that dialog, not in About.
    let release_url = "https://github.com/lethucthanhtu/peeper/releases/tag/v0.6.0".to_owned();
    harness.state_mut().state.update = UpdateStatus::Available(Release {
        version: Version {
            major: 0,
            minor: 6,
            patch: 0,
        },
        notes: "Release highlights.".into(),
        page_url: release_url,
        msi: Asset {
            name: "Peeper-0.6.0-x64.msi".into(),
            url: "https://github.com/lethucthanhtu/peeper/releases/download/v0.6.0/Peeper-0.6.0-x64.msi"
                .into(),
            size: 1024,
        },
        sha256: Asset {
            name: "Peeper-0.6.0-x64.msi.sha256".into(),
            url: "https://github.com/lethucthanhtu/peeper/releases/download/v0.6.0/Peeper-0.6.0-x64.msi.sha256"
                .into(),
            size: 64,
        },
    });
    harness.run();
    assert!(
        harness
            .query_by_role_and_label(Role::Link, i18n::t(Key::UpdateReleasePage))
            .is_none()
    );
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::UpdateView))
        .click();
    harness.run();
    assert!(matches!(harness.state().msgs.as_slice(), [Msg::OpenUpdate]));
}

#[test]
fn about_dialog_works_at_minimum_width_and_tabs_through_all_links() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let state = AppState::new(&env.data_dir, &Config::default(), Layout::default());
    let mut harness = Harness::builder()
        .with_size(egui::vec2(380.0, 960.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut AboutHs| {
                let emitted = camdeck_app::ui::about::show_body(ui, &hs.state, &mut hs.mem);
                hs.msgs.extend(emitted);
            },
            AboutHs {
                state,
                mem: Default::default(),
                popups: PopupManager::default(),
                open: true,
                msgs: Vec::new(),
            },
        );
    harness.run();

    let expected_order = [
        (Role::Button, i18n::t(Key::AboutCopyVersionInfo)),
        (Role::Button, i18n::t(Key::UpdateCheck)),
        (Role::Link, i18n::t(Key::AboutRepository)),
        (Role::Link, i18n::t(Key::AboutDocumentation)),
        (Role::Link, i18n::t(Key::AboutReleaseNotes)),
        (Role::Link, i18n::t(Key::AboutReportBug)),
        (Role::Link, i18n::t(Key::AboutRequestFeature)),
        (Role::Link, i18n::t(Key::AboutSecurityPolicy)),
        (Role::Link, i18n::t(Key::AboutPrivacy)),
        (Role::Link, i18n::t(Key::AboutLicenseShort)),
        (Role::Link, i18n::t(Key::AboutNotices)),
    ];

    let mut next_idx = 0usize;
    for _ in 0..24 {
        harness.key_press(EguiKey::Tab);
        harness.run();
        if let Some(&(role, label)) = expected_order.get(next_idx)
            && harness.get_by_role_and_label(role, label).is_focused()
        {
            next_idx += 1;
            if next_idx == expected_order.len() {
                break;
            }
        }
    }
    assert_eq!(
        next_idx,
        expected_order.len(),
        "Tab order stopped before {:?}",
        expected_order.get(next_idx)
    );
}

#[test]
fn sign_out_can_also_forget_the_sync_data_and_cancel_keeps_everything() {
    use camdeck_app::sync_flow::{Account, SyncStatus};

    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let mut state = sync_state(home.path(), true);
    state.sync.restored(
        true,
        Some(Account {
            email: "a@b.c".into(),
        }),
    );
    let mut harness = sync_harness(state, home.path(), &rt);
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::SyncSignOut))
        .click();
    harness.run();
    harness.check_accessibility();
    let ask = harness.get_by_label(i18n::t(Key::SyncSignOutAsk));
    assert_eq!(ask.accesskit_node().live(), Live::Polite);
    let tick = harness.get_by_role_and_label(Role::CheckBox, i18n::t(Key::SyncForgetData));
    tick.click();
    harness.run();

    // Cancel keeps the account and drops the tick.
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::Cancel))
        .click();
    harness.run();
    assert!(
        harness.state().sent.is_empty(),
        "{:?}",
        harness.state().sent
    );
    assert_ne!(harness.state().state.sync.status, SyncStatus::SignedOut);
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::SyncSignOut))
        .click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::SyncSignOut))
        .click();
    harness.run();
    assert!(
        harness
            .state()
            .sent
            .iter()
            .any(|m| m.contains("SyncSignOut") && m.contains("false")),
        "a new question starts unticked: {:?}",
        harness.state().sent
    );
}

#[test]
fn cloud_sync_can_be_turned_off_only_while_signed_out_and_hides_sign_in() {
    let _restore = setup_english_dark();
    let home = tempfile::tempdir().expect("tempdir");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let mut harness = sync_harness(sync_state(home.path(), true), home.path(), &rt);
    harness.check_accessibility();
    let _ = harness.get_by_label(i18n::t(Key::SyncLocalModeHint));
    let _ = harness.get_by_role_and_label(Role::Button, i18n::t(Key::SyncSignInGoogle));

    harness
        .get_by_role_and_label(Role::Switch, i18n::t(Key::SyncCloudSwitchTitle))
        .click();
    harness.run();
    assert!(
        harness
            .state()
            .sent
            .iter()
            .any(|m| m.contains("SetCloudOff(true)")),
        "{:?}",
        harness.state().sent
    );
    assert!(harness.state().state.settings.cloud_off);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, i18n::t(Key::SyncSignInGoogle))
            .is_none(),
        "sign-in is hidden once cloud sync is off"
    );
    let _ = harness.get_by_label(i18n::t(Key::SyncLocalMode));
    harness.check_accessibility();
}
