//! The saver inside the story hub, driven by the app state like the live pipeline drives it.

use crate::state::AppState;
use crate::story::Hub;
use crate::story::tests::serial;
use camdeck_config::model::{Config, Layout};
use camdeck_config::paths::DataDir;

/// A file the saver reads without complaint.
const EMPTY: &[u8] = br#"{"version":2}"#;

/// Tracking on, with the data folder (and so the learned file) inside `home`.
fn state(home: &tempfile::TempDir, preview: bool) -> AppState {
    let dir = DataDir::resolve(Some(home.path().into()), home.path());
    let mut cfg = Config::default();
    cfg.detection.story_tracking = true;
    let mut st = AppState::new(&dir, &cfg, Layout::default());
    st.preview = preview;
    st
}

fn file_in(dir: &tempfile::TempDir) -> std::path::PathBuf {
    let file = dir.path().join("sitemap").join("learned.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, EMPTY).unwrap();
    file
}

#[test]
fn tracking_off_then_dropping_the_hub_does_not_bring_the_file_back() {
    let _turn = serial();
    let dir = tempfile::tempdir().unwrap();
    let file = file_in(&dir);
    let mut st = state(&dir, true);
    let mut hub = Hub::default();
    assert!(hub.follow_settings(&st));
    assert!(file.exists(), "tracking on keeps what was learned");
    st.settings.detection.story_tracking = false;
    assert!(!hub.follow_settings(&st));
    assert!(!file.exists(), "tracking off deletes it");
    drop(hub);
    assert!(!file.exists(), "the exit write finds nothing to save");
}

#[test]
fn a_release_build_leaves_the_file_alone() {
    let _turn = serial();
    let dir = tempfile::tempdir().unwrap();
    let file = file_in(&dir);
    let mut st = state(&dir, false);
    let mut hub = Hub::default();
    hub.follow_settings(&st);
    st.settings.detection.story_tracking = false;
    hub.follow_settings(&st);
    drop(hub);
    assert_eq!(std::fs::read(&file).unwrap(), EMPTY);
}
