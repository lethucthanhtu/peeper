use super::*;

#[test]
fn eco_off_a_shown_window_or_playback_leave_the_tiles_alone() {
    let (mut st, watched, _) = eco_state();
    let (tiles, mut mem) = (Rec::default(), GridMemory::default());
    background(
        &st,
        &tiles,
        &mut mem,
        eco::Window::default(),
        &egui::Context::default(),
    );
    let blurred = eco::Window {
        hidden: false,
        unfocused: true,
    };
    background(&st, &tiles, &mut mem, blurred, &egui::Context::default());
    st.playback = Some(super::super::super::shell::tests::playback_of(&watched));
    background(&st, &tiles, &mut mem, HIDDEN, &egui::Context::default());
    st.playback = None;
    st.settings.eco = false;
    background(&st, &tiles, &mut mem, HIDDEN, &egui::Context::default());
    assert!(tiles.visible().is_empty() && tiles.taken().is_empty());

    let msgs = background_detect(&st, &tiles, &mut mem, &egui::Context::default());
    assert!(msgs.is_empty());
    assert!(tiles.visible().is_empty(), "streams stay untouched");
    assert_eq!(tiles.taken(), vec![watched]);
}
