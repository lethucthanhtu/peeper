//! The saver against the live pipeline: tracker, story engine, store.

use std::time::Instant;

use camdeck_sitemap::StoryEngine;
use camdeck_sitemap::model::{LEARNED_VERSION, LearnedFile};

use super::fixtures::{Fake, best_guess, input, key, secs, teach, touch};
use super::{FsLearnedStore, LearnedStore, Saver};

fn fs_store(dir: &tempfile::TempDir) -> FsLearnedStore {
    FsLearnedStore::new(dir.path().join("sitemap").join("learned.json"))
}

/// A saver that has opened the store at `t0` and is ready for the first write at `t0 + 60 s`.
fn started(
    store: &dyn LearnedStore,
    engine: &mut StoryEngine,
    cams: &[&str],
    t0: Instant,
) -> Saver {
    let mut saver = Saver::default();
    saver.sync_engine(store, engine, &input(cams), t0);
    saver
}

#[test]
fn what_was_learned_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let store = fs_store(&dir);
    let t0 = Instant::now();
    let mut engine = StoryEngine::new();
    let mut saver = started(&store, &mut engine, &["front", "back"], t0);
    let end = teach(&mut engine, "front", "back", t0);
    // One person who is never seen again: once the story settles it is a sink count.
    touch(&mut engine, "front", end);
    engine.tick(secs(end, 700));
    saver.sync_engine(
        &store,
        &mut engine,
        &input(&["front", "back"]),
        secs(end, 701),
    );
    assert!(store.path().exists(), "written after a minute");

    let mut fresh = StoryEngine::new();
    let _saver = started(&store, &mut fresh, &["front", "back"], secs(end, 800));
    let (mut was, mut now) = (LearnedFile::new(), LearnedFile::new());
    engine.export_into(&mut was);
    fresh.export_into(&mut now);
    assert!(!was.transits.is_empty());
    assert!(was.sinks.values().any(|c| c.exits > 0 && c.indoors > 0));
    assert_eq!(now, was);
    assert_eq!(fresh.transit().stats(), engine.transit().stats());
    assert_eq!(fresh.sinks().counts(), engine.sinks().counts());
    let before = best_guess(&mut engine, "front", secs(end, 900));
    let after = best_guess(&mut fresh, "front", secs(end, 900));
    assert!(before.is_some());
    assert_eq!(before, after);
}

#[test]
fn without_the_preview_gate_nothing_touches_the_disk() {
    let fake = Fake::default();
    *fake.file.borrow_mut() = Some(LearnedFile::new());
    let t0 = Instant::now();
    let mut engine = StoryEngine::new();
    let mut saver = Saver::default();
    let mut gated = input(&["front", "back"]);
    gated.preview = false;
    saver.sync_engine(&fake, &mut engine, &gated, t0);
    teach(&mut engine, "front", "back", t0);
    gated.forget_epoch = 1;
    saver.sync_engine(&fake, &mut engine, &gated, secs(t0, 3600));
    gated.tracking = false;
    saver.sync_engine(&fake, &mut engine, &gated, secs(t0, 3700));
    saver.flush_engine(&fake, &engine, secs(t0, 3800));
    assert_eq!(fake.calls(), (0, 0, 0));
    assert!(fake.file.borrow().is_some(), "an existing file stays");
}

#[test]
fn tracking_off_deletes_the_file_and_forgets() {
    let dir = tempfile::tempdir().unwrap();
    let store = fs_store(&dir);
    let t0 = Instant::now();
    let mut engine = StoryEngine::new();
    let mut saver = started(&store, &mut engine, &["front", "back"], t0);
    let end = teach(&mut engine, "front", "back", t0);
    saver.sync_engine(
        &store,
        &mut engine,
        &input(&["front", "back"]),
        secs(end, 1),
    );
    assert!(store.path().exists());

    let mut off = input(&["front", "back"]);
    off.tracking = false;
    saver.sync_engine(&store, &mut engine, &off, secs(end, 2));
    assert!(!store.path().exists());
    assert!(engine.transit().stats().is_empty());
    saver.flush_engine(&store, &engine, secs(end, 3));
    assert!(!store.path().exists(), "the exit does not bring it back");
}

#[test]
fn forget_deletes_the_file_and_resets_the_engine() {
    let dir = tempfile::tempdir().unwrap();
    let store = fs_store(&dir);
    let t0 = Instant::now();
    let mut engine = StoryEngine::new();
    let mut saver = started(&store, &mut engine, &["front", "back"], t0);
    let end = teach(&mut engine, "front", "back", t0);
    saver.sync_engine(
        &store,
        &mut engine,
        &input(&["front", "back"]),
        secs(end, 1),
    );
    assert!(store.path().exists());

    let mut forget = input(&["front", "back"]);
    forget.forget_epoch = 1;
    saver.sync_engine(&store, &mut engine, &forget, secs(end, 2));
    assert!(!store.path().exists());
    assert!(engine.transit().stats().is_empty());
    assert!(engine.sinks().counts().is_empty());
    assert!(
        engine
            .zones()
            .zones(&super::fixtures::vk("front"))
            .is_empty()
    );
}

#[test]
fn a_removed_camera_leaves_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let store = fs_store(&dir);
    let t0 = Instant::now();
    let mut engine = StoryEngine::new();
    let mut saver = started(&store, &mut engine, &["front", "back"], t0);
    let end = teach(&mut engine, "front", "back", t0);
    saver.sync_engine(
        &store,
        &mut engine,
        &input(&["front", "back"]),
        secs(end, 1),
    );
    let both = store.load().unwrap().unwrap().file;
    assert!(both.zones.keys().any(|v| v.camera == key("back")));
    assert!(!both.transits.is_empty());

    // Well inside the minute: a removal is written at once.
    saver.sync_engine(&store, &mut engine, &input(&["front"]), secs(end, 2));
    let left = store.load().unwrap().unwrap().file;
    assert!(left.zones.keys().all(|v| v.camera != key("back")));
    assert!(left.zones.keys().any(|v| v.camera == key("front")));
    assert!(
        left.transits.is_empty(),
        "the pair touched the removed camera"
    );
    assert_eq!(left.sinks.len(), 1, "the front exit keeps its counts");
}

#[test]
fn writes_are_one_a_minute_and_the_exit_writes_the_rest() {
    let fake = Fake::default();
    let t0 = Instant::now();
    let mut engine = StoryEngine::new();
    let cams = input(&["front"]);
    let mut saver = started(&fake, &mut engine, &["front"], t0);
    assert_eq!(fake.calls(), (1, 0, 0));

    touch(&mut engine, "front", secs(t0, 5));
    saver.sync_engine(&fake, &mut engine, &cams, secs(t0, 30));
    saver.sync_engine(&fake, &mut engine, &cams, secs(t0, 59));
    assert_eq!(fake.saves.get(), 0, "not within a minute");
    saver.sync_engine(&fake, &mut engine, &cams, secs(t0, 61));
    assert_eq!(fake.saves.get(), 1);

    touch(&mut engine, "front", secs(t0, 70));
    saver.sync_engine(&fake, &mut engine, &cams, secs(t0, 90));
    assert_eq!(fake.saves.get(), 1, "the second change waits");
    saver.sync_engine(&fake, &mut engine, &cams, secs(t0, 122));
    assert_eq!(fake.saves.get(), 2);

    saver.sync_engine(&fake, &mut engine, &cams, secs(t0, 190));
    assert_eq!(fake.saves.get(), 2, "nothing changed, nothing written");

    touch(&mut engine, "front", secs(t0, 200));
    saver.flush_engine(&fake, &engine, secs(t0, 210));
    assert_eq!(fake.saves.get(), 3, "the exit writes the pending change");
    saver.flush_engine(&fake, &engine, secs(t0, 211));
    assert_eq!(fake.saves.get(), 3);
}

#[test]
fn a_file_from_a_newer_app_is_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let store = fs_store(&dir);
    std::fs::create_dir_all(store.path().parent().unwrap()).unwrap();
    let newer = br#"{"version":99,"zones":[],"future":{"a":1}}"#;
    std::fs::write(store.path(), newer).unwrap();

    let t0 = Instant::now();
    let mut engine = StoryEngine::new();
    let mut saver = started(&store, &mut engine, &["front", "back"], t0);
    let end = teach(&mut engine, "front", "back", t0);
    saver.sync_engine(
        &store,
        &mut engine,
        &input(&["front", "back"]),
        secs(end, 1),
    );
    // Learning goes on in memory; only a wipe may touch the file (see `wipe`).
    saver.sync_engine(
        &store,
        &mut engine,
        &input(&["front", "back"]),
        secs(end, 200),
    );
    saver.flush_engine(&store, &engine, secs(end, 300));
    assert_eq!(std::fs::read(store.path()).unwrap(), newer);
}

#[test]
fn a_broken_file_is_not_overwritten_either() {
    let dir = tempfile::tempdir().unwrap();
    let store = fs_store(&dir);
    std::fs::create_dir_all(store.path().parent().unwrap()).unwrap();
    std::fs::write(store.path(), b"not json").unwrap();

    let t0 = Instant::now();
    let mut engine = StoryEngine::new();
    let mut saver = started(&store, &mut engine, &["front", "back"], t0);
    let end = teach(&mut engine, "front", "back", t0);
    saver.sync_engine(
        &store,
        &mut engine,
        &input(&["front", "back"]),
        secs(end, 1),
    );
    saver.flush_engine(&store, &engine, secs(end, 300));
    assert_eq!(std::fs::read(store.path()).unwrap(), b"not json");
}

#[test]
fn a_version_1_file_is_upgraded_on_the_first_write() {
    let dir = tempfile::tempdir().unwrap();
    let store = fs_store(&dir);
    std::fs::create_dir_all(store.path().parent().unwrap()).unwrap();
    std::fs::write(store.path(), br#"{"version":1}"#).unwrap();
    let t0 = Instant::now();
    let mut engine = StoryEngine::new();
    let mut saver = started(&store, &mut engine, &["front"], t0);
    touch(&mut engine, "front", secs(t0, 1));
    saver.sync_engine(&store, &mut engine, &input(&["front"]), secs(t0, 61));
    let saved = store.load().unwrap().unwrap();
    assert_eq!(saved.file.version, LEARNED_VERSION);
    assert!(!saved.file.zones.is_empty());
}

mod hub;
mod wipe;
