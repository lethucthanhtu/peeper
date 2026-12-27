//! The app logic syncs tracking settings to the learned-file saver. Fixtures keep that file in a
//! temp dir and never touch a real one.

use super::*;

#[test]
fn the_fixture_keeps_learned_paths_in_its_own_temp_dir() {
    let (st, _) = state_with(objects(), false);
    assert!(
        st.settings
            .learned_file
            .starts_with(crate::test_home::root())
    );
}

#[test]
fn story_logic_tick_deletes_learned_file_when_tracking_is_off() {
    let outside = tempfile::tempdir().expect("tempdir");
    let sentinel = outside.path().join("sitemap").join("learned.json");
    std::fs::create_dir_all(outside.path().join("sitemap")).expect("mkdir");
    std::fs::write(&sentinel, b"sentinel").expect("write");
    let (st, _) = state_with(objects(), false);
    let own = st.settings.learned_file.clone();
    std::fs::create_dir_all(own.parent().expect("parent")).expect("mkdir");
    std::fs::write(&own, b"own").expect("write");
    // This is the same app logic pass used regardless of whether Map, Playback, or an empty
    // screen is currently painted; quitting afterwards must not write the file back.
    let mut hub = crate::story::Hub::default();
    crate::ui::story_tick::advance_hub(
        &st,
        &mut hub,
        &eframe::egui::Context::default(),
        std::time::Instant::now(),
        None,
    );
    assert_eq!(std::fs::read(&sentinel).expect("read"), b"sentinel");
    assert!(!own.exists(), "tracking off wipes the fixture's own file");
    drop(hub);
    assert!(
        !own.exists(),
        "quitting after the logic pass does not restore it"
    );
}
