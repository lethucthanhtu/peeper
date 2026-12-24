//! Placing with the pointer and the keys: where the outline goes and where the camera lands.

use camdeck_geo::ConfidenceLabel;
use camdeck_geo::grid::CELL_M;
use camdeck_sitemap::model::SiteFile;

use super::super::camera_name;
use super::*;
use crate::i18n::map::badge::Word;
use crate::i18n::map::map2d_why;
use crate::ui::sitemap_view::badge;

#[test]
fn it_starts_in_the_middle_of_the_map_with_the_keyboard_on_the_outline() {
    let rig = Rig::placing();
    assert!(rig.has_focus(GHOST));
    rig.harness.get_by_role_and_label(Role::Status, HINT);
    assert_eq!(rig.edits().len(), 0);
}

#[test]
fn a_click_on_the_map_places_the_camera_there_once() {
    let mut rig = Rig::placing();
    let middle = rig.ghost();
    let at = middle + Vec2::new(60.0, 45.0);
    rig.point(at);
    assert!(rig.ghost().distance(at) < 1.0, "it follows the pointer");
    rig.click(at);
    let [x, y] = rig.placed_at();
    assert!(!rig.is_placing());
    // Right of and below the middle of the map: more x, less y.
    let mut keys = Rig::placing();
    keys.press(Key::Enter);
    let [cx, cy] = keys.placed_at();
    assert!(x > cx && y < cy, "{x},{y} from {cx},{cy}");
    // Later clicks place nothing more.
    rig.click(at + Vec2::new(-90.0, 20.0));
    assert_eq!(rig.edits().len(), 1);
}

#[test]
fn a_placed_camera_leaves_the_tray_and_is_good_by_the_owner() {
    let mut rig = Rig::placing();
    rig.press(Key::Enter);
    let at = rig.placed_at();
    assert!(rig.harness.query_by_label(YARD).is_none());
    let state = rig.state.borrow();
    let site = state.sitemap.site.as_ref().expect("a map");
    let stands = |site: &SiteFile| {
        let (view, pose) = site
            .cameras
            .iter()
            .find(|(v, _)| v.camera == key(1))
            .expect("Yard");
        let Ok(badge) = badge::position(site, &view.camera, pose) else {
            panic!("not placed");
        };
        assert_eq!(badge.level, ConfidenceLabel::Good);
        assert_eq!(badge.source, Word::Owner);
        assert!(near(pose.xy.value, at));
    };
    stands(site);
    let bytes = site.to_bytes().expect("bytes");
    stands(&SiteFile::from_bytes(&bytes).expect("a restart").file);
}

#[test]
fn after_placing_the_keyboard_is_on_the_new_camera() {
    let mut rig = Rig::placing();
    rig.press(Key::Enter);
    let name = camera_name(&rig.state.borrow(), 1);
    assert!(rig.has_focus(&name));
}

#[test]
fn after_placing_the_why_card_stands_above_the_facts() {
    let mut rig = Rig::placing();
    rig.press(Key::Enter);
    let at = |role, label: &str| rig.harness.get_by_role_and_label(role, label).rect();
    let why = at(Role::Heading, map2d_why::why_title());
    // Only the card of the camera that was just placed has a position by the owner.
    let mut facts = rig.harness.get_all_by_role(Role::Label);
    let says = |l: String| l.starts_with("Position: ") && l.ends_with("100% · Owner");
    let fact = facts.find(|n| n.accesskit_node().label().is_some_and(says));
    assert!(why.bottom() < fact.expect("Yard's position").rect().top());
}

#[test]
fn arrow_keys_move_the_outline_and_enter_places_it() {
    let mut start = Rig::placing();
    start.press(Key::Enter);
    let from = start.placed_at();

    let mut rig = Rig::placing();
    rig.press(Key::ArrowRight);
    rig.harness
        .key_press_modifiers(Modifiers::SHIFT, Key::ArrowUp);
    rig.harness.run();
    assert_eq!(rig.edits().len(), 0, "moving sends nothing");
    rig.press(Key::Enter);
    let to = rig.placed_at();
    let want = [from[0] + CELL_M, from[1] + 4.0 * CELL_M];
    assert!(near(to, want), "{from:?} to {to:?}, not {want:?}");
}

#[test]
fn arrow_keys_cannot_move_the_outline_off_the_map() {
    // The outline is painted inside the map, so its clip is the map.
    let map = |rig: &Rig| {
        let at = rig.ghost();
        let shapes = &rig.harness.output().shapes;
        let ring = shapes
            .iter()
            .find(|s| matches!(&s.shape, egui::Shape::Circle(c) if c.center.distance(at) < 1.0));
        ring.expect("the outline").clip_rect
    };
    for key in [
        Key::ArrowLeft,
        Key::ArrowRight,
        Key::ArrowUp,
        Key::ArrowDown,
    ] {
        let mut rig = Rig::placing();
        let map = map(&rig).expand(0.5);
        for _ in 0..60 {
            rig.harness.key_press_modifiers(Modifiers::SHIFT, key);
            rig.harness.run();
        }
        let ghost = rig.harness.get_by_role_and_label(Role::Button, GHOST);
        let outline = ghost.rect();
        assert!(map.contains_rect(outline), "{key:?}: {outline} in {map}");
    }
}

#[test]
fn holding_enter_on_the_button_places_nothing() {
    let mut rig = Rig::new(state_with_unlinked_map(3));
    rig.enter(YARD);
    rig.harness
        .get_by_role_and_label(Role::Button, BY_HAND)
        .focus();
    rig.harness.run();
    // Without a release in between, every further press is a repeat.
    for _ in 0..3 {
        rig.harness.key_down(Key::Enter);
        rig.harness.run();
    }
    assert!(rig.is_placing());
    assert_eq!(rig.edits().len(), 0);
    rig.harness.key_up(Key::Enter);
    rig.press(Key::Enter);
    rig.placed_at();
}

#[test]
fn an_arrow_key_takes_over_from_a_pointer_at_rest() {
    let mut rig = Rig::placing();
    let at = rig.ghost() + Vec2::new(50.0, 30.0);
    rig.point(at);
    for _ in 0..8 {
        rig.press(Key::ArrowLeft);
    }
    assert!(rig.ghost().x < at.x - 1.0);
}

#[test]
fn the_outline_hides_while_the_pointer_is_off_the_map() {
    let mut rig = Rig::placing();
    let middle = rig.ghost();
    rig.point(middle + Vec2::new(20.0, 0.0));
    rig.point(egui::pos2(2.0, 2.0));
    // Enter first brings the outline back, so the owner sees where the camera would go.
    rig.press(Key::Enter);
    assert!(rig.is_placing());
    assert_eq!(rig.edits().len(), 0);
    rig.press(Key::Enter);
    rig.placed_at();
}

#[test]
fn a_click_on_the_hint_places_nothing() {
    let mut rig = Rig::placing();
    let hint = rig.harness.get_by_role_and_label(Role::Status, HINT).rect();
    rig.click(hint.left_center() + Vec2::new(12.0, 0.0));
    assert!(rig.is_placing());
    assert_eq!(rig.edits().len(), 0);
}

#[test]
fn a_drag_over_another_camera_moves_nothing() {
    let mut rig = Rig::placing();
    let gate = camera_name(&rig.state.borrow(), 0);
    let gate = rig.harness.get_by_role_and_label(Role::Button, &gate);
    let from = gate.rect().center();
    let to = from + Vec2::new(80.0, 60.0);
    rig.point(from);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    rig.harness.event(button(from, true));
    rig.harness.run();
    rig.point(from + Vec2::new(40.0, 30.0));
    rig.point(to);
    rig.harness.event(button(to, false));
    rig.harness.run();
    assert_eq!(rig.edits().len(), 0);
    assert!(rig.is_placing());
}
