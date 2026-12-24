//! The Map screen starts the automatic PTZ scan (ADR-0078 section 4): when it tells the app
//! what the cameras can do, and that a due camera starts with no click. Synthetic cameras only.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use eframe::egui;
use egui_kittest::kittest::Queryable;

use camdeck_core::caps::{Capabilities, PtzCaps};
use camdeck_core::frame::{DecodedFrame, TileSize};
use camdeck_core::ids::DeviceId;
use camdeck_media::path::TileView;

use super::sweep::preset;
use super::{dev, live, state_with, state_with_map};
use crate::i18n;
use crate::sitemap::{ScanRecords, SitemapEffect, SitemapMsg};
use crate::state::scan::make_scannable;
use crate::state::{AppState, Effect, Msg, update};
use crate::ui::TileSource;
use crate::ui::grid::GridMemory;
use crate::ui::map::sketch::Map2dState;
use crate::ui::sitemap_view::ViewState;
use crate::ui::theme;

mod editing;
mod late;
mod progress;

/// Camera 0 turns freely, camera 1 only goes to its saved positions, any other cannot turn.
/// `cloud` tells whether the turning goes through the vendor's cloud.
#[derive(Clone, Default)]
struct Tiles {
    cloud: bool,
    blind: Rc<Cell<bool>>,
}

fn caps_of(n: usize) -> PtzCaps {
    PtzCaps {
        continuous: n == 0,
        presets: true,
        ..PtzCaps::default()
    }
}

impl TileSource for Tiles {
    fn view(&self, _id: &DeviceId) -> Option<TileView> {
        None
    }
    fn take_frame(&self, _id: &DeviceId) -> Option<DecodedFrame> {
        None
    }
    fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
    fn set_target(&self, _id: &DeviceId, _size: TileSize) {}
    fn capabilities(&self, id: &DeviceId) -> Option<Capabilities> {
        let n = (0..2).find(|n| dev(*n) == *id && !self.blind.get());
        Some(Capabilities {
            ptz: n.map(caps_of),
            ..Capabilities::default()
        })
    }
    fn ptz_via_cloud(&self, _id: &DeviceId) -> bool {
        self.cloud
    }
}

/// The whole Map screen over a state that takes every message it sends, like the app.
struct Rig {
    harness: egui_kittest::Harness<'static>,
    state: Rc<RefCell<AppState>>,
    msgs: Rc<RefCell<Vec<SitemapMsg>>>,
    effects: Rc<RefCell<Vec<Effect>>>,
}

impl Rig {
    fn new(state: AppState, tiles: Tiles) -> Self {
        let state = Rc::new(RefCell::new(state));
        let msgs = Rc::new(RefCell::new(Vec::new()));
        let effects = Rc::new(RefCell::new(Vec::new()));
        let (st, out, fx) = (Rc::clone(&state), Rc::clone(&msgs), Rc::clone(&effects));
        let mut sketch = Map2dState::default();
        let mut site = ViewState::default();
        let mut grid = GridMemory::default();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1100.0, 820.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
                crate::ui::map::install(ctx);
            })
            .build_ui(move |ui| {
                let mut st = st.borrow_mut();
                if !st.map_open {
                    return;
                }
                let sent = crate::ui::map::show(ui, &st, &tiles, &mut sketch, &mut site, &mut grid);
                for m in sent {
                    if let Msg::Sitemap(m) = &m {
                        out.borrow_mut().push(m.clone());
                    }
                    fx.borrow_mut().extend(update(&mut st, m));
                }
            });
        harness.run();
        Self {
            harness,
            state,
            msgs,
            effects,
        }
    }

    /// Applies `m` as if the app got it from elsewhere, then draws again.
    fn apply(&mut self, m: Msg) {
        let fx = update(&mut self.state.borrow_mut(), m);
        self.effects.borrow_mut().extend(fx);
        self.harness.run();
    }

    /// The caps lists the screen sent so far.
    fn shown(&self) -> Vec<Vec<(DeviceId, PtzCaps)>> {
        let lists = self.msgs.borrow();
        lists
            .iter()
            .filter_map(|m| match m {
                SitemapMsg::MapShown(caps) => Some(caps.clone()),
                _ => None,
            })
            .collect()
    }

    fn cancels(&self) -> usize {
        let sent = self.msgs.borrow();
        sent.iter()
            .filter(|m| matches!(m, SitemapMsg::CancelBuild))
            .count()
    }

    /// Answers the last write of the scan records, so the waiting camera may start.
    fn records_are_on_disk(&mut self) {
        let ticket = self.effects.borrow().iter().rev().find_map(|e| match e {
            Effect::Sitemap(SitemapEffect::SaveScans { ticket, .. }) => Some(*ticket),
            _ => None,
        });
        let ticket = ticket.expect("a scan record was written");
        self.apply(Msg::Sitemap(SitemapMsg::ScansSaved { ticket, ok: true }));
    }

    fn has(&self, label: &str) -> bool {
        self.harness.query_by_label(label).is_some()
    }
}

/// The Map screen is open over `st`.
fn open(mut st: AppState) -> AppState {
    update(&mut st, Msg::OpenMap);
    st
}

/// The Map screen is open, the records were read and Gate can be scanned.
fn due(mut st: AppState) -> AppState {
    make_scannable(&mut st, &dev(0));
    let none = SitemapMsg::ScansLoaded(ScanRecords::default());
    update(&mut st, Msg::Sitemap(none));
    open(st)
}

#[test]
fn opening_the_map_tells_once_what_every_ptz_camera_can_do() {
    for st in [state_with(3), state_with_map(3)] {
        let mut rig = Rig::new(open(st), Tiles::default());
        for _ in 0..5 {
            rig.harness.step();
        }
        let all = vec![(dev(0), caps_of(0)), (dev(1), caps_of(1))];
        assert_eq!(rig.shown(), vec![all]);
    }
}

#[test]
fn a_change_that_can_make_a_camera_due_is_told_once_more() {
    let tiles = Tiles::default();
    tiles.blind.set(true);
    let mut rig = Rig::new(open(state_with_map(2)), tiles.clone());
    assert_eq!(rig.shown(), vec![Vec::new()], "no camera is known to turn");

    tiles.blind.set(false);
    rig.harness.run();
    assert_eq!(rig.shown().len(), 2, "the streams told what they can do");

    let saved = vec![preset("1"), preset("2")];
    rig.state.borrow_mut().presets.insert(dev(0), saved);
    rig.harness.run();
    assert_eq!(rig.shown().len(), 3, "the saved positions arrived");

    live(&mut rig.state.borrow_mut(), 0);
    rig.harness.run();
    assert_eq!(rig.shown().len(), 4, "the camera went live");

    rig.harness.run();
    assert_eq!(rig.shown().len(), 4);
}

#[test]
fn every_opening_tells_again() {
    let mut rig = Rig::new(open(state_with_map(2)), Tiles::default());
    rig.apply(Msg::CloseMap);
    assert_eq!(rig.shown().len(), 1, "a closed map tells nothing");
    rig.apply(Msg::OpenMap);
    assert_eq!(rig.shown().len(), 2);
}

#[test]
fn a_due_camera_starts_with_no_click() {
    for st in [state_with(2), state_with_map(2)] {
        let mut rig = Rig::new(due(st), Tiles::default());
        assert!(rig.state.borrow().sitemap.sweep.is_active());
        rig.records_are_on_disk();
        let st = rig.state.borrow();
        assert_eq!(st.sitemap.sweep.current(), Some(&dev(0)));
    }
}

/// The records are read while the first build runs, so the pass has to wait for its end.
#[test]
fn a_camera_that_was_due_during_a_build_starts_when_the_build_ends() {
    let mut st = state_with(2);
    make_scannable(&mut st, &dev(0));
    let mut rig = Rig::new(open(st), Tiles::default());
    assert!(rig.state.borrow().sitemap.build.is_busy());
    let none = SitemapMsg::ScansLoaded(ScanRecords::default());
    rig.apply(Msg::Sitemap(none));
    assert!(!rig.state.borrow().sitemap.sweep.is_active());

    rig.apply(Msg::Sitemap(SitemapMsg::Failed("x".into())));
    assert!(rig.state.borrow().sitemap.sweep.is_active());
    assert_eq!(rig.shown().len(), 2);
}

/// Stop on a running build ends the pass that waited for it, also when a camera changes later.
#[test]
fn stopping_a_build_starts_no_scan() {
    let mut st = state_with(2);
    make_scannable(&mut st, &dev(0));
    let mut rig = Rig::new(open(st), Tiles::default());
    let none = SitemapMsg::ScansLoaded(ScanRecords::default());
    rig.apply(Msg::Sitemap(none));
    rig.apply(Msg::Sitemap(SitemapMsg::CancelBuild));
    assert!(!rig.state.borrow().sitemap.build.is_busy());
    assert!(!rig.state.borrow().sitemap.sweep.is_active());

    let told = rig.shown().len();
    live(&mut rig.state.borrow_mut(), 1);
    rig.harness.run();
    assert!(rig.shown().len() > told, "another camera went live");
    assert!(!rig.state.borrow().sitemap.sweep.is_active());
}
