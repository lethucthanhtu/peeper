//! "Place by hand" on the whole Map screen, with a real pointer and real keys: one placement
//! sends one edit, and every way out leaves the map as it was.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use camdeck_core::caps::Capabilities;
use camdeck_core::frame::{DecodedFrame, TileSize};
use camdeck_core::ids::DeviceId;
use camdeck_media::path::TileView;
use camdeck_sitemap::ViewKey;
use camdeck_sitemap::model::OwnerEdit;
use eframe::egui::{self, Key, Modifiers, Pos2, Vec2};
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use super::{key, live, state_with_unlinked_map};
use crate::i18n;
use crate::sitemap::SitemapMsg;
use crate::state::{AppState, Msg};
use crate::ui::TileSource;
use crate::ui::grid::GridMemory;
use crate::ui::map::sketch::Map2dState;
use crate::ui::sitemap_view::ViewState;
use crate::ui::theme;

mod heading;
mod placing;
pub(super) mod scanning;
mod ways_out;

const YARD: &str = "Yard: Nothing links it to the other cameras yet";
const SHED: &str = "Shed: Nothing links it to the other cameras yet";
const BY_HAND: &str = "Place by hand";
const GHOST: &str = "Place Yard: use arrow keys, Enter to place";
const HINT: &str = "Click the map where Yard is. Arrow keys move, Enter places, Esc cancels.";
const FAILED: &str = "Could not place Yard. Try again.";

/// No live video in these tests.
struct NoTiles;

impl TileSource for NoTiles {
    fn view(&self, _id: &DeviceId) -> Option<TileView> {
        None
    }
    fn take_frame(&self, _id: &DeviceId) -> Option<DecodedFrame> {
        None
    }
    fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
    fn set_target(&self, _id: &DeviceId, _size: TileSize) {}
    fn capabilities(&self, _id: &DeviceId) -> Option<Capabilities> {
        None
    }
}

/// The Map screen, which applies what it sends as the app does.
struct Rig {
    harness: egui_kittest::Harness<'static>,
    state: Rc<RefCell<AppState>>,
    msgs: Rc<RefCell<Vec<Msg>>>,
    /// Whether the app shows the Map or another screen.
    shown: Rc<Cell<bool>>,
}

/// What a [`Rig`] draws.
type Draw =
    fn(&mut egui::Ui, &AppState, &mut Map2dState, &mut ViewState, &mut GridMemory) -> Vec<Msg>;

impl Rig {
    fn new(state: AppState) -> Self {
        Self::drawing(state, |ui, app, sketch, site, grid| {
            crate::ui::map::show(ui, app, &NoTiles, sketch, site, grid)
        })
    }

    /// The built map without the Map screen around it, which ends every change itself when a scan
    /// starts: only the guards of the map are left.
    fn map_alone(state: AppState) -> Self {
        Self::drawing(state, |ui, app, _, site, _| {
            super::show(ui, app, site, &super::empty_site())
        })
    }

    fn drawing(state: AppState, draw: Draw) -> Self {
        let state = Rc::new(RefCell::new(state));
        let msgs = Rc::new(RefCell::new(Vec::new()));
        let shown = Rc::new(Cell::new(true));
        let (app, out, on) = (Rc::clone(&state), Rc::clone(&msgs), Rc::clone(&shown));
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
                if !on.get() {
                    return;
                }
                let mut app = app.borrow_mut();
                let sent = draw(ui, &app, &mut sketch, &mut site, &mut grid);
                for m in &sent {
                    if let Msg::Sitemap(m) = m
                        && !matches!(m, SitemapMsg::MapShown(_))
                    {
                        crate::state::update(&mut app, Msg::Sitemap(m.clone()));
                    }
                }
                out.borrow_mut().extend(sent);
            });
        harness.run();
        Self {
            harness,
            state,
            msgs,
            shown,
        }
    }

    /// The Map with Yard's card open and placing it by hand on, started from the keyboard.
    fn placing() -> Self {
        Self::placing_in(state_with_unlinked_map(3))
    }

    fn placing_in(mut state: AppState) -> Self {
        live(&mut state, 0);
        let mut rig = Self::new(state);
        rig.start_placing();
        rig
    }

    fn start_placing(&mut self) {
        self.enter(YARD);
        self.enter(BY_HAND);
        assert!(self.is_placing());
        self.msgs.borrow_mut().clear();
    }

    /// Focuses a button and presses Enter.
    fn enter(&mut self, label: &str) {
        self.harness
            .get_by_role_and_label(Role::Button, label)
            .focus();
        self.harness.run();
        self.press(Key::Enter);
    }

    fn press(&mut self, key: Key) {
        self.harness.key_press(key);
        self.harness.run();
    }

    fn is_placing(&self) -> bool {
        self.harness.query_by_label(HINT).is_some()
    }

    fn has_focus(&self, label: &str) -> bool {
        self.harness
            .get_by_role_and_label(Role::Button, label)
            .is_focused()
    }

    fn point(&mut self, at: Pos2) {
        self.harness.event(egui::Event::PointerMoved(at));
        self.harness.run();
    }

    /// A press and a release at `at`, as a mouse sends them.
    fn click(&mut self, at: Pos2) {
        self.point(at);
        for pressed in [true, false] {
            self.harness.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            self.harness.run();
        }
    }

    fn ghost(&self) -> Pos2 {
        self.harness
            .get_by_role_and_label(Role::Button, GHOST)
            .rect()
            .center()
    }

    /// Every edit sent since placing started.
    fn edits(&self) -> Vec<(ViewKey, OwnerEdit)> {
        let edit = |m: &Msg| match m {
            Msg::Sitemap(SitemapMsg::Edit(view, edit)) => Some((view.clone(), *edit)),
            _ => None,
        };
        self.msgs.borrow().iter().filter_map(edit).collect()
    }

    /// The one place Yard was put at.
    fn placed_at(&self) -> [f32; 2] {
        match &self.edits()[..] {
            [(view, OwnerEdit::CameraPosition(at))] if view.camera == key(1) => *at,
            other => panic!("not one placement of Yard: {other:?}"),
        }
    }

    fn closes(&self) -> usize {
        let msgs = self.msgs.borrow();
        msgs.iter()
            .filter(|m| format!("{m:?}").contains("CloseMap"))
            .count()
    }

    /// Placing is over, nothing was sent, and it does not come back.
    fn is_over_with_the_map_unchanged(&mut self) {
        self.harness.run();
        assert!(!self.is_placing());
        assert!(self.harness.query_by_label(GHOST).is_none());
        assert!(self.harness.query_by_label(FAILED).is_none());
        assert_eq!(self.edits().len(), 0);
    }
}

fn near(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01
}
