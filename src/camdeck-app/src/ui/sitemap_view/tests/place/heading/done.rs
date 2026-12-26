//! After the new heading is saved: how long Undo stays, what takes it away, and who gets the keys.

use camdeck_sitemap::model::Mount;

use super::super::super::correct::yard_outdoor;
use super::*;
use crate::i18n::map::map2d_edit;
use crate::ui::map::view::toast::STAY_S;

const LINE: &str = "Heading of Gate on the map: ";

/// Moves the clock `secs` on and draws a frame.
pub(super) fn wait(rig: &mut Rig, secs: f64) {
    let now = rig.harness.ctx.input(|i| i.time);
    rig.harness.input_mut().time = Some(now + secs);
    rig.harness.step();
    rig.harness.run();
}

/// The map just after the owner turned Gate's arrow by one step.
fn saved_in(state: AppState) -> Rig {
    let mut rig = turning_in(state);
    turn(&mut rig);
    rig
}

fn turn(rig: &mut Rig) {
    rig.press(Key::ArrowRight);
    rig.press(Key::Enter);
    assert_eq!(held(rig).1, Source::OwnerSet);
    assert!(line_up(rig));
}

fn line_up(rig: &Rig) -> bool {
    rig.harness.query_by_label_contains(LINE).is_some()
}

fn undos(rig: &Rig) -> usize {
    rig.harness
        .query_all_by_role_and_label(Role::Button, UNDO)
        .count()
}

fn ctrl_z(rig: &mut Rig) {
    rig.harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    rig.harness.run();
}

fn heading_undos(rig: &Rig) -> usize {
    let msgs = rig.msgs.borrow();
    let undo = |m: &&Msg| matches!(m, Msg::Sitemap(SitemapMsg::UndoHeading(_)));
    msgs.iter().filter(undo).count()
}

/// Every answer sent about where a camera is.
fn answers(rig: &Rig) -> Vec<Mount> {
    let answer = |m: &Msg| match m {
        Msg::Sitemap(SitemapMsg::SetMountFact { mount, .. }) => Some(mount.clone()),
        _ => None,
    };
    rig.msgs.borrow().iter().filter_map(answer).collect()
}

/// Selects a camera on the map.
fn select(rig: &mut Rig, name: &str) {
    let label = format!("Camera {name}, ");
    rig.harness.get_by_label_contains(&label).focus();
    rig.harness.run();
    rig.press(Key::Enter);
}

/// Answers "Indoors" about Yard, which leaves the Undo toast of that answer up.
fn correct_yard(rig: &mut Rig) {
    select(rig, "Yard");
    rig.enter("Change Yard to inside");
    rig.enter(map2d_edit::confirm());
    assert_eq!(answers(rig), [Mount::Indoor]);
}

#[test]
fn a_saved_heading_takes_the_undo_of_an_earlier_answer_away() {
    let mut rig = Rig::new(yard_outdoor());
    correct_yard(&mut rig);
    assert_eq!(undos(&rig), 1);
    select(&mut rig, "Gate");
    rig.enter(CHANGE);
    turn(&mut rig);
    assert_eq!(undos(&rig), 1, "one Undo at a time");
    ctrl_z(&mut rig);
    assert_eq!(heading_undos(&rig), 1);
    assert_eq!(answers(&rig), [Mount::Indoor], "the answer stays");
}

#[test]
fn a_later_answer_takes_the_undo_of_the_heading_away() {
    let mut rig = Rig::new(yard_outdoor());
    select(&mut rig, "Gate");
    rig.enter(CHANGE);
    turn(&mut rig);
    let set = held(&rig);
    correct_yard(&mut rig);
    assert!(!line_up(&rig));
    assert_eq!(undos(&rig), 1, "one Undo at a time");
    ctrl_z(&mut rig);
    assert_eq!(heading_undos(&rig), 0);
    assert_eq!(answers(&rig).len(), 2, "the answer is undone");
    assert_eq!(held(&rig), set, "the heading stays");
}

#[test]
fn a_map_that_can_no_longer_be_saved_has_no_undo() {
    let mut rig = saved_in(a_map());
    rig.state.borrow_mut().sitemap.read_only = true;
    rig.harness.run();
    assert_eq!(undos(&rig), 0);
    assert!(!line_up(&rig));
}

#[test]
fn a_heading_that_never_reaches_the_map_loses_its_undo_after_two_frames() {
    let mut rig = turning();
    let before = rig.state.borrow().sitemap.site.clone();
    // The press alone: no later frame draws before the map is put back.
    rig.harness.key_down(Key::Enter);
    rig.harness.step();
    saved(&rig);
    rig.state.borrow_mut().sitemap.site = before;
    for _ in 0..2 {
        rig.harness.step();
        assert!(line_up(&rig), "the map may still be about to hold it");
    }
    rig.harness.step();
    assert!(!line_up(&rig));
}

#[test]
fn ctrl_z_in_a_text_field_is_the_field_s() {
    let mut rig = saved_in(a_map());
    let set = held(&rig);
    rig.harness
        .get_by_role_and_label(Role::TextInput, "Name for blind spot 1")
        .focus();
    rig.harness.run();
    ctrl_z(&mut rig);
    assert_eq!(heading_undos(&rig), 0);
    assert_eq!(held(&rig), set);
    assert!(line_up(&rig));
}

#[test]
fn the_undo_goes_after_ten_idle_seconds_and_the_heading_stays() {
    let mut rig = saved_in(a_map());
    let set = held(&rig);
    wait(&mut rig, STAY_S - 1.0);
    assert!(line_up(&rig), "still up before ten seconds");
    wait(&mut rig, 1.5);
    assert!(!line_up(&rig));
    ctrl_z(&mut rig);
    assert_eq!(heading_undos(&rig), 0);
    assert_eq!(held(&rig), set);
}

#[test]
fn escape_is_the_map_s_again_and_keeps_the_heading() {
    let mut rig = saved_in(a_map());
    let set = held(&rig);
    rig.press(Key::Escape);
    assert_eq!(rig.closes(), 1);
    assert_eq!(held(&rig), set);
}

#[test]
fn opening_a_number_editor_keeps_a_finished_heading_undo() {
    let mut rig = saved_in(a_map());
    let set = held(&rig);
    assert!(line_up(&rig));

    rig.harness
        .get_by_role_and_label(Role::Button, "Change field of view of Gate")
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, "Change field of view of Gate")
        .click();
    rig.harness.run();
    assert!(
        rig.harness
            .query_by_role_and_label(Role::TextInput, "Field of view for Gate")
            .is_some()
    );
    assert!(
        line_up(&rig),
        "the finished heading still has an Undo toast"
    );

    rig.enter(UNDO);
    assert_eq!(heading_undos(&rig), 1);
    assert_eq!(held(&rig), (set.0 - 5.0, Source::Default));
    assert!(!line_up(&rig));
}
