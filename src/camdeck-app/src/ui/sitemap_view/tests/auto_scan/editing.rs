//! An automatic scan that starts while the owner changes the map: the change ends, nothing is
//! saved, and the old value is not sent back as the owner's.

use egui::Key;
use egui::accesskit::Role;

use super::super::state_with_unlinked_map;
use super::*;

const CHANGE: &str = "Change heading of Gate";
const ARROW: &str = "Heading of Gate on the map";
const UNDO: &str = "Undo";
const YARD: &str = "Yard: Nothing links it to the other cameras yet";
const BY_HAND: &str = "Place by hand";
const HINT: &str = "Click the map where Yard is. Arrow keys move, Enter places, Esc cancels.";

impl Rig {
    fn press(&mut self, key: Key) {
        self.harness.key_press(key);
        self.harness.run();
    }

    fn edits(&self) -> usize {
        let sent = self.msgs.borrow();
        let edit =
            |m: &&SitemapMsg| matches!(m, SitemapMsg::Edit(..) | SitemapMsg::UndoHeading { .. });
        sent.iter().filter(edit).count()
    }

    fn poses(&self) -> String {
        let state = self.state.borrow();
        format!("{:?}", state.sitemap.site.as_ref().expect("a map").cameras)
    }

    /// The Map over the saved map of `st`, before any camera can be scanned.
    fn idle(st: AppState) -> Self {
        let mut st = open(st);
        let none = SitemapMsg::ScansLoaded(ScanRecords::default());
        update(&mut st, Msg::Sitemap(none));
        let mut rig = Self::new(st, Tiles::default());
        rig.state.borrow_mut().sitemap.build = Default::default();
        rig.harness.run();
        rig
    }

    /// Focuses a button and presses Enter.
    fn enter(&mut self, label: &str) {
        self.harness
            .get_by_role_and_label(Role::Button, label)
            .focus();
        self.harness.run();
        self.press(Key::Enter);
    }

    /// Opens the arrow of Gate's heading and turns it one step.
    fn turning() -> Self {
        let mut rig = Self::idle(state_with_map(2));
        rig.enter(CHANGE);
        rig.press(Key::ArrowRight);
        assert!(rig.has(ARROW));
        rig
    }

    /// The screen starts the scan by itself: a camera got ready.
    fn scan_by_itself(&mut self) {
        make_scannable(&mut self.state.borrow_mut(), &dev(0));
        self.harness.run();
        self.records_are_on_disk();
        assert!(self.state.borrow().scan.is_scanning(&dev(0)));
        self.harness.run();
    }
}

#[test]
fn an_open_heading_ends_and_nothing_is_sent() {
    let mut rig = Rig::turning();
    let before = rig.poses();
    rig.scan_by_itself();
    assert!(!rig.has(ARROW));
    rig.press(Key::Enter);
    assert_eq!(rig.edits(), 0);
    assert_eq!(rig.poses(), before);
}

#[test]
fn the_undo_bar_goes_and_nothing_is_sent() {
    let mut rig = Rig::turning();
    rig.press(Key::Enter);
    assert!(rig.has(UNDO));
    assert_eq!(rig.edits(), 1);
    let before = rig.poses();
    rig.scan_by_itself();
    assert!(!rig.has(UNDO));
    assert_eq!(rig.edits(), 1, "only the owner's own change");
    assert_eq!(rig.poses(), before);
}

#[test]
fn an_open_place_by_hand_ends_and_nothing_is_sent() {
    let mut rig = Rig::idle(state_with_unlinked_map(3));
    rig.enter(YARD);
    rig.enter(BY_HAND);
    rig.press(Key::ArrowRight);
    assert!(rig.has(HINT));
    let before = rig.poses();
    rig.scan_by_itself();
    assert!(!rig.has(HINT));
    rig.press(Key::Enter);
    assert_eq!(rig.edits(), 0);
    assert_eq!(rig.poses(), before);
}
