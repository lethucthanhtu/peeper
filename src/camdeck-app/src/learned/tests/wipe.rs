//! Every wipe reaches the disk: a locked file is tried again, and a file from a newer app or a
//! camera removed while the app was closed get no exception.

use std::time::Instant;

use camdeck_sitemap::StoryEngine;
use camdeck_sitemap::model::LearnedFile;

use super::super::fixtures::{Fake, input, key, secs, teach};
use super::super::{Saver, SyncInput};

/// A store holding what one walk from `front` to `back` taught, as written by `read_only`'s app.
fn taught(read_only: bool) -> Fake {
    let mut engine = StoryEngine::new();
    teach(&mut engine, "front", "back", Instant::now());
    let mut file = LearnedFile::new();
    engine.export_into(&mut file);
    assert!(!file.transits.is_empty());
    Fake {
        file: Some(file).into(),
        read_only,
        ..Fake::default()
    }
}

fn mentions(store: &Fake, cam: &str) -> bool {
    let file = store.file.borrow();
    let file = file.as_ref().expect("a file");
    file.zones
        .keys()
        .chain(file.heights.keys())
        .any(|v| v.camera == key(cam))
}

fn forget(cams: &[&str]) -> SyncInput {
    SyncInput {
        forget_epoch: 1,
        ..input(cams)
    }
}

fn off(cams: &[&str]) -> SyncInput {
    SyncInput {
        tracking: false,
        ..input(cams)
    }
}

#[test]
fn a_locked_file_is_deleted_by_a_later_forget_try() {
    let store = taught(false);
    let (t0, mut engine, mut saver) = (Instant::now(), StoryEngine::new(), Saver::default());
    saver.sync_engine(&store, &mut engine, &input(&["front", "back"]), t0);
    store.locked.set(true);
    saver.sync_engine(
        &store,
        &mut engine,
        &forget(&["front", "back"]),
        secs(t0, 1),
    );
    assert!(store.file.borrow().is_some(), "the delete failed");
    store.locked.set(false);
    saver.sync_engine(
        &store,
        &mut engine,
        &forget(&["front", "back"]),
        secs(t0, 62),
    );
    assert!(
        store.file.borrow().is_none(),
        "tried again within the minute after"
    );
}

#[test]
fn tracking_off_tries_again_when_the_file_was_locked() {
    let store = taught(false);
    let (t0, mut engine, mut saver) = (Instant::now(), StoryEngine::new(), Saver::default());
    store.locked.set(true);
    saver.sync_engine(&store, &mut engine, &off(&["front"]), t0);
    saver.sync_engine(&store, &mut engine, &off(&["front"]), secs(t0, 1));
    assert_eq!(store.deletes.get(), 1, "not every frame");
    store.locked.set(false);
    saver.sync_engine(&store, &mut engine, &off(&["front"]), secs(t0, 61));
    assert!(store.file.borrow().is_none());
    saver.sync_engine(&store, &mut engine, &off(&["front"]), secs(t0, 200));
    assert_eq!(store.deletes.get(), 2, "once deleted, left alone");
}

#[test]
fn forget_deletes_a_file_from_a_newer_app_too() {
    let store = taught(true);
    let (t0, mut engine, mut saver) = (Instant::now(), StoryEngine::new(), Saver::default());
    saver.sync_engine(&store, &mut engine, &input(&["front", "back"]), t0);
    saver.sync_engine(
        &store,
        &mut engine,
        &forget(&["front", "back"]),
        secs(t0, 1),
    );
    assert!(store.file.borrow().is_none());
    assert!(engine.transit().stats().is_empty());
}

#[test]
fn a_removed_camera_is_wiped_from_a_newer_file_too() {
    let store = taught(true);
    let (t0, mut engine, mut saver) = (Instant::now(), StoryEngine::new(), Saver::default());
    saver.sync_engine(&store, &mut engine, &input(&["front", "back"]), t0);
    saver.sync_engine(&store, &mut engine, &input(&["front"]), secs(t0, 1));
    assert!(
        store
            .file
            .borrow()
            .as_ref()
            .is_none_or(|_| !mentions(&store, "back"))
    );
}

#[test]
fn a_camera_removed_while_the_app_was_closed_is_dropped_on_load() {
    let store = taught(false);
    assert!(mentions(&store, "back"));
    let (t0, mut engine, mut saver) = (Instant::now(), StoryEngine::new(), Saver::default());
    saver.sync_engine(&store, &mut engine, &input(&["front"]), t0);
    assert!(!mentions(&store, "back"), "written at once without it");
    assert!(mentions(&store, "front"));
}
