//! The saver inside the story hub, driven by the app state like the live pipeline drives it.
//! Every state here is a release build's: the file follows story tracking, not the preview gate.

use std::time::Instant;

use camdeck_config::model::{CameraConfig, Config, Layout};
use camdeck_config::paths::DataDir;
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
use camdeck_sitemap::StoryEngine;
use camdeck_sitemap::model::LearnedFile;

use super::{FsLearnedStore, LearnedStore, fs_store, key, teach};
use crate::sitemap::SitemapMsg;
use crate::state::{AppState, Msg, update};
use crate::story::Hub;
use crate::story::tests::serial;

/// The app without `preview`, with the default settings and these cameras, and with the data
/// folder (and so the learned file) inside `home`.
fn release_state(home: &tempfile::TempDir, cams: &[&str]) -> AppState {
    let dir = DataDir::resolve(Some(home.path().into()), home.path());
    let mut cfg = Config::default();
    for cam in cams {
        cfg.camera.push(CameraConfig::new(
            DeviceId::lan(cam),
            *cam,
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
    }
    let mut st = AppState::new(&dir, &cfg, Layout::default());
    st.preview = false;
    st
}

/// [`release_state`] with story tracking turned on, and a learned file about "gate" and "shed".
fn learning(home: &tempfile::TempDir, cams: &[&str]) -> (AppState, FsLearnedStore) {
    let mut engine = StoryEngine::new();
    let ids = ["gate", "shed"].map(DeviceId::lan);
    teach(
        &mut engine,
        ids[0].as_str(),
        ids[1].as_str(),
        Instant::now(),
    );
    let mut file = LearnedFile::new();
    engine.export_into(&mut file);
    let store = fs_store(home);
    store.save(&file).unwrap();
    let mut st = release_state(home, cams);
    st.settings.detection.story_tracking = true;
    (st, store)
}

/// The cameras the file on disk has zones for.
fn learned_cameras(store: &FsLearnedStore) -> Vec<String> {
    let file = store.load().unwrap().expect("a learned file").file;
    file.zones.keys().map(|v| v.camera.0.clone()).collect()
}

#[test]
fn a_release_build_with_default_settings_creates_no_file() {
    let _turn = serial();
    let dir = tempfile::tempdir().unwrap();
    let st = release_state(&dir, &["gate", "shed"]);
    let mut hub = Hub::default();
    assert!(!hub.follow_settings(&st), "story tracking starts off");
    drop(hub);
    assert!(!fs_store(&dir).path().exists());
}

#[test]
fn a_release_build_drops_a_removed_camera_from_the_file() {
    let _turn = serial();
    let dir = tempfile::tempdir().unwrap();
    let (st, store) = learning(&dir, &["gate"]);
    assert_eq!(learned_cameras(&store).len(), 2);
    let mut hub = Hub::default();
    assert!(hub.follow_settings(&st));
    let left = learned_cameras(&store);
    assert_eq!(left, [key(DeviceId::lan("gate").as_str()).0]);
}

#[test]
fn a_release_build_deletes_the_file_on_forget() {
    let _turn = serial();
    let dir = tempfile::tempdir().unwrap();
    let (mut st, store) = learning(&dir, &["gate", "shed"]);
    let mut hub = Hub::default();
    assert!(hub.follow_settings(&st));
    assert!(store.path().exists(), "tracking on keeps what was learned");
    update(&mut st, Msg::Sitemap(SitemapMsg::ForgetLearned));
    hub.follow_settings(&st);
    assert!(!store.path().exists());
}

#[test]
fn tracking_off_then_dropping_the_hub_does_not_bring_the_file_back() {
    let _turn = serial();
    let dir = tempfile::tempdir().unwrap();
    let (mut st, store) = learning(&dir, &["gate", "shed"]);
    let mut hub = Hub::default();
    assert!(hub.follow_settings(&st));
    assert!(store.path().exists(), "tracking on keeps what was learned");
    st.settings.detection.story_tracking = false;
    assert!(!hub.follow_settings(&st));
    assert!(!store.path().exists(), "tracking off deletes it");
    drop(hub);
    assert!(
        !store.path().exists(),
        "the exit write finds nothing to save"
    );
}
