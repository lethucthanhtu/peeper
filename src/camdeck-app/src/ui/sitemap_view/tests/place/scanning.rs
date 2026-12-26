//! A scan or a build over a saved map: the map stays on screen, it cannot be changed by button,
//! keyboard, click or undo, and a change that was open ends without sending anything.

use std::time::{Duration, Instant};

use camdeck_geo::Source;

use egui_kittest::Node;

use super::super::{dev, effects, state_with_map};
use super::*;
use crate::i18n::map::{map2d, map2d_sweep};
use crate::state::scan::{ScanBudget, ScanEvent, ScanInput, reduce_at};
use crate::ui::sitemap_view::shots::sweep;
use crate::ui::sitemap_view::words;

const CHANGE: &str = "Change heading of Gate";
const ARROW: &str = "Heading of Gate on the map";
const UNDO: &str = "Undo";

pub(in super::super) type Start = fn(&mut AppState);

/// The two ways the map gets busy.
pub(in super::super) const STARTS: [(&str, Start); 2] = [
    ("a sweep", |state| sweep::start(state, dev(0))),
    ("a build", |state| {
        effects(state, SitemapMsg::StartBuild);
    }),
];

/// A map of Gate and Yard, both on it.
fn a_map() -> AppState {
    let mut state = state_with_map(2);
    live(&mut state, 0);
    state
}

fn begin(rig: &mut Rig, start: Start) {
    start(&mut rig.state.borrow_mut());
    assert!(rig.state.borrow().sitemap.is_scanning());
    rig.harness.run();
}

/// Presses Stop. A camera that was turning goes back first, and the still build that follows a
/// sweep has its own Stop.
fn stop(rig: &mut Rig) {
    rig.enter(map2d::scan_stop());
    if rig.state.borrow().sitemap.sweep.is_active() {
        wind_down(&mut rig.state.borrow_mut());
        rig.harness.run();
        rig.enter(map2d::scan_stop());
    }
    assert!(!rig.state.borrow().sitemap.is_scanning());
}

/// Lets a stopped scan finish: the move answers, the cooldown passes, the park answers.
fn wind_down(state: &mut AppState) {
    let now = Instant::now();
    let later = now + ScanBudget::COOLDOWN + Duration::from_secs(1);
    let seq = state.scan.seq;
    for (input, at) in [
        (ScanInput::MoveDone, now),
        (ScanInput::Tick, later),
        (ScanInput::ParkDone, later),
    ] {
        reduce_at(state, ScanEvent::Runner { seq, input }, at);
    }
    assert!(!state.sitemap.sweep.is_active(), "the sweep is over");
}

/// Gives the keyboard focus to `camera` on the map.
fn focus(rig: &mut Rig, camera: &str) {
    marker_node(rig, camera).expect("on the map").focus();
    rig.harness.run();
    let node = marker_node(rig, camera).expect("on the map");
    assert!(node.is_focused(), "{camera}");
}

/// The middle of `camera` on the map.
fn marker(rig: &Rig, camera: &str) -> Option<Pos2> {
    marker_node(rig, camera).map(|n| n.rect().center())
}

/// The button of `camera` on the map.
fn marker_node<'a>(rig: &'a Rig, camera: &'a str) -> Option<Node<'a>> {
    let name = words::camera_label(camera, true);
    let mut all = rig.harness.query_all_by_label_contains(camera);
    all.find(|n| {
        let node = n.accesskit_node();
        node.role() == Role::Button && node.label().is_some_and(|l| l.starts_with(&name))
    })
}

fn poses(rig: &Rig) -> String {
    let state = rig.state.borrow();
    format!("{:?}", state.sitemap.site.as_ref().expect("a map").cameras)
}

/// Every message that would change the map.
fn changes(rig: &Rig) -> usize {
    let msgs = rig.msgs.borrow();
    let change = |m: &&Msg| {
        matches!(
            m,
            Msg::Sitemap(
                SitemapMsg::Edit(..)
                    | SitemapMsg::UndoHeading { .. }
                    | SitemapMsg::RenameBlindSpot { .. }
                    | SitemapMsg::SetMountFact { .. }
                    | SitemapMsg::SetKnownDistance { .. }
                    | SitemapMsg::StartBuild
                    | SitemapMsg::SweepThenBuild(_)
            )
        )
    };
    msgs.iter().filter(change).count()
}

#[test]
fn the_saved_map_stays_with_the_progress_and_stop() {
    for (what, start) in STARTS {
        let mut rig = Rig::new(a_map());
        begin(&mut rig, start);
        assert!(marker(&rig, "Gate").is_some(), "{what}");
        assert!(marker(&rig, "Yard").is_some(), "{what}");
        let kept = map2d_sweep::kept_while_scanning();
        assert!(rig.harness.query_by_label(kept).is_some(), "{what}");
        let empty = map2d::scan_canvas();
        assert!(rig.harness.query_by_label(empty).is_none(), "{what}");
        stop(&mut rig);
    }
}

#[test]
fn no_button_that_changes_the_map_is_there() {
    for (what, start) in STARTS {
        let mut rig = Rig::new(a_map());
        assert!(rig.harness.query_by_label(CHANGE).is_some());
        begin(&mut rig, start);
        for name in [CHANGE, map2d::forget(), map2d::rescan()] {
            assert!(rig.harness.query_by_label(name).is_none(), "{what}: {name}");
        }

        let mut rig = Rig::new(state_with_unlinked_map(3));
        rig.enter(YARD);
        assert!(rig.harness.query_by_label(BY_HAND).is_some());
        begin(&mut rig, start);
        assert!(rig.harness.query_by_label(BY_HAND).is_none(), "{what}");
    }
}

#[test]
fn neither_a_drag_nor_the_keys_move_a_camera() {
    for (what, start) in STARTS {
        let mut rig = Rig::new(a_map());
        begin(&mut rig, start);
        rig.msgs.borrow_mut().clear();
        let before = poses(&rig);
        let at = marker(&rig, "Gate").expect("Gate on the map");
        rig.click(at);
        focus(&mut rig, "Gate");
        for key in [Key::ArrowRight, Key::ArrowDown, Key::Enter, Key::Space] {
            rig.press(key);
        }
        drag(&mut rig, at, at + Vec2::new(60.0, 0.0));
        assert_eq!(changes(&rig), 0, "{what}");
        assert_eq!(poses(&rig), before, "{what}");
    }
}

/// Without a scan the same drag and the same key do move the camera.
#[test]
fn the_drag_and_the_key_of_these_tests_move_a_camera_at_rest() {
    let mut rig = Rig::new(a_map());
    focus(&mut rig, "Gate");
    rig.press(Key::ArrowRight);
    assert_eq!(changes(&rig), 1);

    let mut rig = Rig::new(a_map());
    let at = marker(&rig, "Gate").expect("Gate on the map");
    drag(&mut rig, at, at + Vec2::new(60.0, 0.0));
    assert_eq!(changes(&rig), 1);
}

/// The map repaints all through a drag, so this counts frames instead of waiting for rest.
fn drag(rig: &mut Rig, from: Pos2, to: Pos2) {
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for event in [
        egui::Event::PointerMoved(from),
        button(from, true),
        egui::Event::PointerMoved(from.lerp(to, 0.5)),
        egui::Event::PointerMoved(to),
        button(to, false),
    ] {
        rig.harness.event(event);
        rig.harness.run_steps(2);
    }
}

#[test]
fn placing_ends_for_good_and_a_click_or_enter_places_nothing() {
    for (what, start) in STARTS {
        let mut rig = Rig::placing();
        let (at, before) = (rig.ghost(), poses(&rig));
        begin(&mut rig, start);
        rig.is_over_with_the_map_unchanged();
        rig.click(at);
        rig.press(Key::Enter);
        rig.is_over_with_the_map_unchanged();
        stop(&mut rig);
        rig.is_over_with_the_map_unchanged();
        assert_eq!(poses(&rig), before, "{what}");
    }
}

#[test]
fn the_map_alone_ends_placing_and_says_it_failed() {
    for (what, start) in STARTS {
        let mut state = state_with_unlinked_map(3);
        live(&mut state, 0);
        let mut rig = Rig::map_alone(state);
        rig.start_placing();
        let at = rig.ghost();
        begin(&mut rig, start);
        assert!(!rig.is_placing(), "{what}");
        assert!(rig.harness.query_by_label(GHOST).is_none(), "{what}");
        assert!(rig.harness.query_by_label(FAILED).is_some(), "{what}");
        rig.click(at);
        rig.press(Key::Enter);
        assert_eq!(rig.edits().len(), 0, "{what}");
    }
}

/// The key and the scan come in the same frame.
#[test]
fn enter_in_the_frame_the_scan_starts_places_nothing() {
    for (what, start) in STARTS {
        let mut rig = Rig::placing();
        let before = poses(&rig);
        start(&mut rig.state.borrow_mut());
        rig.press(Key::Enter);
        rig.is_over_with_the_map_unchanged();
        assert_eq!(poses(&rig), before, "{what}");
    }
}

#[test]
fn turning_the_heading_ends_and_keeps_the_old_one() {
    for (what, start) in STARTS {
        let mut rig = Rig::new(a_map());
        rig.enter(CHANGE);
        rig.press(Key::ArrowRight);
        assert!(rig.harness.query_by_label(ARROW).is_some());
        rig.msgs.borrow_mut().clear();
        let before = poses(&rig);
        begin(&mut rig, start);
        assert!(rig.harness.query_by_label(ARROW).is_none(), "{what}");
        rig.press(Key::Enter);
        stop(&mut rig);
        assert!(rig.harness.query_by_label(ARROW).is_none(), "{what}");
        assert_eq!(changes(&rig), 0, "{what}");
        assert_eq!(poses(&rig), before, "{what}");
    }
}

#[test]
fn the_undo_bar_goes_and_the_saved_heading_stays() {
    for (what, start) in STARTS {
        let mut rig = Rig::new(a_map());
        rig.enter(CHANGE);
        rig.press(Key::ArrowRight);
        rig.press(Key::Enter);
        assert!(rig.harness.query_by_label(UNDO).is_some());
        rig.msgs.borrow_mut().clear();
        let before = poses(&rig);
        begin(&mut rig, start);
        assert!(rig.harness.query_by_label(UNDO).is_none(), "{what}");
        stop(&mut rig);
        assert!(rig.harness.query_by_label(UNDO).is_none(), "{what}");
        assert_eq!(changes(&rig), 0, "{what}");
        assert_eq!(poses(&rig), before, "{what}");
        let state = rig.state.borrow();
        let site = state.sitemap.site.as_ref().expect("a map");
        let mut all = site.cameras.iter();
        let gate = all.find(|(v, _)| v.camera == key(0)).expect("Gate").1;
        assert_eq!(gate.yaw_deg.source, Source::OwnerSet, "{what}");
    }
}

#[test]
fn the_map_alone_takes_the_undo_bar_away() {
    for (what, start) in STARTS {
        let mut rig = Rig::map_alone(a_map());
        rig.enter(CHANGE);
        rig.press(Key::ArrowRight);
        rig.press(Key::Enter);
        assert!(rig.harness.query_by_label(UNDO).is_some(), "{what}");
        rig.msgs.borrow_mut().clear();
        begin(&mut rig, start);
        assert!(rig.harness.query_by_label(UNDO).is_none(), "{what}");
        rig.harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        rig.harness.run();
        assert_eq!(changes(&rig), 0, "{what}");
    }
}

/// Escape closes the Map, which is also how an automatic scan is stopped.
#[test]
fn escape_is_the_maps_again() {
    for (what, start) in STARTS {
        let mut rig = Rig::placing();
        begin(&mut rig, start);
        rig.press(Key::Escape);
        assert_eq!(rig.closes(), 1, "{what}");
    }
}

#[test]
fn with_no_saved_map_the_canvas_stays_empty() {
    for (what, start) in STARTS {
        let mut state = a_map();
        state.sitemap.site = None;
        let mut rig = Rig::new(state);
        begin(&mut rig, start);
        assert!(marker(&rig, "Gate").is_none(), "{what}");
        let empty = map2d::scan_canvas();
        assert!(rig.harness.query_by_label(empty).is_some(), "{what}");
        let kept = map2d_sweep::kept_while_scanning();
        assert!(rig.harness.query_by_label(kept).is_none(), "{what}");
    }
}

#[test]
fn an_area_picked_on_the_map_is_let_go_and_none_can_be_picked() {
    for (what, start) in STARTS {
        let mut state = a_map();
        let (name, cameras) = ("Front".into(), vec![dev(0), dev(1)]);
        crate::state::update(&mut state, Msg::AcceptAreaSuggestion { name, cameras });
        let mut rig = Rig::new(state);
        let (area, rename) = (
            i18n::map_area_a11y("Front", 2),
            i18n::areas_rename_a11y("Front"),
        );
        let pick = |rig: &mut Rig| {
            let zone = rig.harness.query_by_role_and_label(Role::Button, &area);
            if let Some(zone) = zone {
                zone.click_accesskit();
            }
            rig.harness.run();
        };
        pick(&mut rig);
        assert!(rig.harness.query_by_label(&rename).is_some(), "{what}");
        begin(&mut rig, start);
        assert!(rig.harness.query_by_label(&rename).is_none(), "{what}");
        pick(&mut rig);
        assert!(rig.harness.query_by_label(&rename).is_none(), "{what}");
    }
}
