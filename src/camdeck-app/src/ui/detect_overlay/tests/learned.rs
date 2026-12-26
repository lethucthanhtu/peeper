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
fn poll_never_touches_a_learned_file_outside_its_data_dir() {
    let outside = tempfile::tempdir().expect("tempdir");
    let sentinel = outside.path().join("sitemap").join("learned.json");
    std::fs::create_dir_all(outside.path().join("sitemap")).expect("mkdir");
    std::fs::write(&sentinel, b"sentinel").expect("write");
    let (st, _) = state_with(objects(), false);
    let own = st.settings.learned_file.clone();
    std::fs::create_dir_all(own.parent().expect("parent")).expect("mkdir");
    std::fs::write(&own, b"own").expect("write");
    crate::ui::story_tick::advance_hub(
        &st,
        &mut crate::story::Hub::default(),
        &eframe::egui::Context::default(),
        std::time::Instant::now(),
        None,
    );
    assert_eq!(std::fs::read(&sentinel).expect("read"), b"sentinel");
    assert!(!own.exists(), "tracking off wipes the fixture's own file");
}
