//! Integration tests: ui_smoke.
#![forbid(unsafe_code)]

mod support;

use std::path::Path;

use camdeck_app::i18n::tile_text;
use camdeck_app::state::{AppState, Effect, Msg, update};
use camdeck_config::model::{CameraConfig, Config, Grid, Layout};
use camdeck_config::paths::DataDir;
use camdeck_core::caps::StreamId;
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
use camdeck_core::secret::SecretString;
use camdeck_media::path::TileView;
use camdeck_media::session::StateKind;

fn did(name: &str) -> DeviceId {
    DeviceId::lan(name)
}

fn cam(name: &str) -> CameraConfig {
    CameraConfig::new(
        did(name),
        format!("Camera {name}"),
        ProviderId::from("lan"),
        PresetKey::from("generic-onvif"),
        "192.168.1.20",
    )
}

fn view(state: StateKind) -> TileView {
    TileView {
        state,
        path: None,
        decoder: None,
        hint: None,
        stream: StreamId::Sub,
        retry: None,
    }
}

fn dir_at(home: &Path) -> DataDir {
    DataDir::resolve(Some(home.into()), Path::new("E:\\unused"))
}

fn fresh() -> AppState {
    AppState::new(
        &dir_at(Path::new("E:\\CamDeckTest")),
        &Config::default(),
        Layout::default(),
    )
}

fn with(names: &[&str]) -> AppState {
    let mut s = fresh();
    for n in names {
        update(&mut s, Msg::AddCamera(cam(n)));
    }
    s
}

fn slots(s: &AppState) -> Vec<Vec<Option<DeviceId>>> {
    s.layout.pages.clone()
}

#[test]
fn add_camera_saves_and_starts_tile() {
    let mut s = fresh();
    let fx = update(&mut s, Msg::AddCamera(cam("a")));
    assert!(fx.iter().any(|e| matches!(e, Effect::SaveConfig)));
    assert!(fx.iter().any(|e| matches!(e, Effect::SaveLayout)));
    assert!(
        fx.iter()
            .any(|e| matches!(e, Effect::StartTile(id) if id == &did("a")))
    );
    assert_eq!(s.layout.pages[0][0], Some(did("a")));
    assert_eq!(s.to_config().camera, vec![cam("a")]);
}

#[test]
fn edit_camera_keeps_slot() {
    let mut s = with(&["a"]);
    update(
        &mut s,
        Msg::AssignTile {
            page: 0,
            slot: 2,
            device: Some(did("a")),
        },
    );
    assert_eq!(s.layout.pages[0], vec![None, None, Some(did("a")), None]);
    let mut edited = cam("a");
    edited.host = "192.168.1.99".into();
    let fx = update(&mut s, Msg::EditCamera(edited));
    assert_eq!(s.layout.pages[0][2], Some(did("a")));
    assert_eq!(s.camera(&did("a")).unwrap().host, "192.168.1.99");
    assert!(fx.iter().any(|e| matches!(e, Effect::SaveConfig)));
    assert!(
        fx.iter()
            .any(|e| matches!(e, Effect::StopTile(id) if id == &did("a")))
    );
    assert!(
        fx.iter()
            .any(|e| matches!(e, Effect::StartTile(id) if id == &did("a")))
    );
}

#[test]
fn grid_change_reflows_pages() {
    let mut s = with(&["a", "b", "c", "d", "e"]);
    assert_eq!(s.layout.grid, Grid::G4);
    assert_eq!(s.layout.pages.len(), 2);
    let fx = update(&mut s, Msg::SetGrid(Grid::G9));
    assert_eq!(s.layout.pages.len(), 1);
    assert_eq!(s.layout.pages[0].len(), 9);
    assert_eq!(
        s.layout.pages[0].iter().flatten().count(),
        5,
        "{:?}",
        slots(&s)
    );
    assert!(fx.iter().any(|e| matches!(e, Effect::SaveLayout)));
    assert!(!fx.iter().any(|e| matches!(e, Effect::SwitchStream(..))));
    let fx = update(&mut s, Msg::SetGrid(Grid::G4));
    assert_eq!(s.layout.pages.len(), 2);
    assert!(!fx.iter().any(|e| matches!(e, Effect::SwitchStream(..))));
}

#[test]
fn stream_chosen_emits_switch_once() {
    let mut s = with(&["a"]);
    let fx = update(&mut s, Msg::StreamChosen(did("a"), StreamId::Sub));
    assert!(
        matches!(fx.as_slice(), [Effect::SwitchStream(id, StreamId::Sub)] if id == &did("a")),
        "{fx:?}"
    );
    let fx = update(&mut s, Msg::StreamChosen(did("a"), StreamId::Sub));
    assert!(fx.is_empty(), "{fx:?}");
    let fx = update(&mut s, Msg::StreamChosen(did("a"), StreamId::Main));
    assert!(matches!(
        fx.as_slice(),
        [Effect::SwitchStream(_, StreamId::Main)]
    ));
}

#[test]
fn remove_camera_clears_slots() {
    let mut s = with(&["a", "b"]);
    update(&mut s, Msg::TileUpdate(did("a"), view(StateKind::Live)));
    update(&mut s, Msg::ToggleFullscreen(0));
    let fx = update(&mut s, Msg::RemoveCamera(did("a")));
    assert!(
        !s.layout
            .pages
            .iter()
            .flatten()
            .flatten()
            .any(|d| d == &did("a"))
    );
    assert!(s.camera(&did("a")).is_none());
    assert!(!s.tiles.contains_key(&did("a")));
    assert_eq!(s.fullscreen, None);
    assert_eq!(s.layout.pages[0][1], Some(did("b")));
    assert!(
        fx.iter()
            .any(|e| matches!(e, Effect::StopTile(id) if id == &did("a")))
    );
    assert!(fx.iter().any(|e| matches!(e, Effect::SaveConfig)));
    assert!(fx.iter().any(|e| matches!(e, Effect::SaveLayout)));
}

#[test]
fn snapshot_uses_default_dir_on_data_drive() {
    let t = tempfile::tempdir().unwrap();
    let dir = dir_at(t.path());
    let mut s = AppState::new(&dir, &Config::default(), Layout::default());
    update(&mut s, Msg::AddCamera(cam("a")));
    let fx = update(&mut s, Msg::Snapshot(did("a")));
    assert!(
        matches!(fx.as_slice(), [Effect::Snapshot(id, p)] if id == &did("a") && p == &t.path().join("snapshots")),
        "{fx:?}"
    );
    let custom = t.path().join("shots");
    update(&mut s, Msg::SetSnapshotDir(Some(custom.clone())));
    let fx = update(&mut s, Msg::Snapshot(did("a")));
    assert!(matches!(fx.as_slice(), [Effect::Snapshot(_, p)] if p == &custom));
}

#[test]
fn ephemeral_secret_not_in_state() {
    let mut s = with(&["a"]);
    let fx = update(
        &mut s,
        Msg::EphemeralSecret(did("a"), SecretString::from("FAKE-CODE-123")),
    );
    assert!(matches!(fx.as_slice(), [Effect::SetEphemeral(id, _)] if id == &did("a")));
    assert!(!format!("{s:?}").contains("FAKE-CODE-123"));
    assert!(!format!("{fx:?}").contains("FAKE-CODE-123"));
}

#[test]
fn tile_update_shows_vietnamese_text() {
    let mut s = with(&["a"]);
    update(
        &mut s,
        Msg::TileUpdate(did("a"), view(StateKind::AuthFailed)),
    );
    assert_eq!(
        tile_text(&s.tiles[&did("a")]),
        "Nhập lại mật khẩu / mã xác minh"
    );
    assert_eq!(
        tile_text(&view(StateKind::Reconnecting)),
        "Đang kết nối lại"
    );
    assert_eq!(tile_text(&view(StateKind::Closed)), "Ngoại tuyến");
    assert_eq!(tile_text(&view(StateKind::Live)), "");
}

#[test]
fn presets_fetched_once_when_tile_goes_live() {
    use camdeck_core::ids::PresetId;
    use camdeck_core::traits::Preset;

    let mut s = with(&["a"]);
    let fetches = |fx: &[Effect]| {
        fx.iter()
            .filter(|e| matches!(e, Effect::FetchPresets(id) if id == &did("a")))
            .count()
    };
    let fx = update(&mut s, Msg::TileUpdate(did("a"), view(StateKind::Opening)));
    assert_eq!(fetches(&fx), 0);
    let fx = update(&mut s, Msg::TileUpdate(did("a"), view(StateKind::Live)));
    assert_eq!(fetches(&fx), 1);
    let fx = update(&mut s, Msg::TileUpdate(did("a"), view(StateKind::Live)));
    assert_eq!(fetches(&fx), 0, "staying live does not refetch");

    let list = vec![Preset {
        id: PresetId::new("1"),
        name: "Cổng".into(),
        position: None,
    }];
    update(&mut s, Msg::PresetsLoaded(did("a"), list.clone()));
    assert_eq!(s.presets.get(&did("a")), Some(&list));
    update(&mut s, Msg::PresetsLoaded(did("gone"), list));
    assert!(!s.presets.contains_key(&did("gone")));

    update(&mut s, Msg::RemoveCamera(did("a")));
    assert!(s.presets.is_empty());
}
