//! The one Map screen (ADR-0070): the sketch with "Build map from cameras" before a build, the
//! built map with the areas as zones after it, and area suggestions the owner accepts or
//! ignores. Synthetic cameras only.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use eframe::egui::{self, Key, Modifiers};
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use camdeck_core::caps::Capabilities;
use camdeck_core::frame::{DecodedFrame, TileSize};
use camdeck_core::ids::DeviceId;
use camdeck_media::path::TileView;

use super::{dev, effects, key, solved, state_with};
use crate::i18n;
use crate::sitemap::SitemapMsg;
use crate::state::{AppState, Msg};
use crate::ui::TileSource;
use crate::ui::grid::GridMemory;
use crate::ui::map::sketch::Map2dState;
use crate::ui::sitemap_view::ViewState;
use crate::ui::theme;

/// The rebuilt screen (map2d rebuild plan, lane A).
mod map2d;

/// The header, toolbar and no-map cards against the mockup (map2d rebuild plan, lane A).
mod map2d_shell;

/// The side cards of the rebuilt screen (map2d rebuild plan, lane C).
mod cards;

/// The "Forget learned paths" toolbar action (slice S1b).
mod forget;

/// The faults found on the rendered frames of the automatic scan.
mod frame_check;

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

struct Rig {
    harness: egui_kittest::Harness<'static>,
    msgs: Rc<RefCell<Vec<Msg>>>,
    memory: Rc<RefCell<ViewState>>,
}

impl Rig {
    /// What the screen sent, without its `MapShown`.
    fn sent(&self) -> Vec<String> {
        self.msgs
            .borrow()
            .iter()
            .filter(|m| !super::is_shown(m))
            .map(|m| format!("{m:?}"))
            .collect()
    }
}

/// Draws the Map screen into the given `Ui`.
type MapCall<'a> = &'a mut dyn FnMut(&mut egui::Ui);

/// The Map screen exactly as the app draws it.
fn rig(state: AppState) -> Rig {
    rig_below(state, |_| {})
}

/// The Map screen below `header`, which the app draws first in the same frame (like its header).
fn rig_below(state: AppState, mut header: impl FnMut(&mut egui::Ui) + 'static) -> Rig {
    let mut rig = rig_around(state, move |ui, map| {
        header(ui);
        map(ui);
    });
    rig.harness.run();
    rig
}

/// The Map screen drawn by `around`, which gets each frame's `Ui` and a call that draws the Map,
/// so it can draw more before or after it, or another screen instead. Only the one frame the
/// harness runs when it is built has run.
fn rig_around(state: AppState, mut around: impl FnMut(&mut egui::Ui, MapCall) + 'static) -> Rig {
    let msgs = Rc::new(RefCell::new(Vec::new()));
    let out = Rc::clone(&msgs);
    let mut sketch = Map2dState::default();
    let memory = Rc::new(RefCell::new(ViewState::default()));
    let view = Rc::clone(&memory);
    let mut grid = GridMemory::default();
    let harness = egui_kittest::Harness::builder()
        .with_size(egui::vec2(1100.0, 820.0))
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
            crate::ui::map::install(ctx);
        })
        .build_ui(move |ui| {
            let mut site = view.borrow_mut();
            let mut map = |ui: &mut egui::Ui| {
                let sent =
                    crate::ui::map::show(ui, &state, &NoTiles, &mut sketch, &mut site, &mut grid);
                out.borrow_mut().extend(sent);
            };
            around(ui, &mut map);
        });
    Rig {
        harness,
        msgs,
        memory,
    }
}

/// A built map of three cameras at `at` (Gate, Yard, Shed), every pose known.
fn built_at(at: [[f32; 2]; 3]) -> AppState {
    let mut state = state_with(3);
    let mut site = solved(&mut state, 3);
    for (i, xy) in at.iter().enumerate() {
        for (_, pose) in site.cameras.iter_mut().filter(|(v, _)| v.camera == key(i)) {
            pose.xy.value = *xy;
            pose.xy.source = camdeck_geo::Source::OwnerSet;
        }
    }
    effects(&mut state, SitemapMsg::Solved(Box::new(site)));
    state
}

fn make_area(state: &mut AppState, name: &str, cams: &[usize]) {
    crate::state::update(
        state,
        Msg::AcceptAreaSuggestion {
            name: name.into(),
            cameras: cams.iter().map(|&n| dev(n)).collect(),
        },
    );
}

#[test]
fn before_a_build_the_screen_shows_no_build_button() {
    let rig = rig(state_with(2));
    // The empty frame has no tools: areas are made once a map is drawn.
    assert!(
        rig.harness
            .query_by_role_and_label(Role::Button, i18n::t(i18n::Key::MapNewArea))
            .is_none()
    );
    assert!(
        rig.harness
            .query_by_role_and_label(Role::Button, "Build map from cameras")
            .is_none()
    );
    // No camera is live yet, so the build has not started by itself either.
    let sent = rig.sent();
    assert!(
        sent.iter().all(|m| !m.contains("Sitemap(StartBuild)")),
        "{sent:?}"
    );
}

#[test]
fn after_a_build_each_area_is_a_named_zone_that_opens_its_editor() {
    let far = 40.0;
    let mut state = built_at([[0.0, 0.0], [2.0, 0.0], [far, far]]);
    make_area(&mut state, "Yard", &[0, 1]);
    let mut rig = rig(state);
    assert!(
        rig.harness
            .query_by_label("Build map from cameras")
            .is_none(),
        "the build button is gone once the map is built"
    );
    // The cameras sit on top of their zone and take a pointer click at its centre, so pick the
    // zone the way a screen reader does.
    rig.harness
        .get_by_role_and_label(Role::Button, &i18n::map_area_a11y("Yard", 2))
        .click_accesskit();
    rig.harness.run();
    rig.harness.get_by_label(&i18n::areas_rename_a11y("Yard"));
}

#[test]
fn close_cameras_are_suggested_and_accept_sends_the_area() {
    let mut rig = rig(built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]));
    rig.harness
        .get_by_role_and_label(Role::Button, &i18n::areas_accept_a11y("Near Gate"))
        .click();
    rig.harness.run();
    let sent = rig.sent();
    assert!(
        sent.iter()
            .any(|m| m.contains("AcceptAreaSuggestion") && m.contains("Near Gate")),
        "{sent:?}"
    );
}

#[test]
fn ignoring_a_suggestion_hides_it_and_sends_nothing() {
    let mut rig = rig(built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]));
    rig.harness
        .get_by_role_and_label(Role::Button, &i18n::areas_ignore_a11y("Near Gate"))
        .click();
    rig.harness.run();
    assert!(
        rig.harness
            .query_by_label(&i18n::areas_accept_a11y("Near Gate"))
            .is_none()
    );
    let sent = rig.sent();
    assert!(
        !sent.iter().any(|m| m.contains("AcceptAreaSuggestion")),
        "{sent:?}"
    );
}

/// Picks the "Yard" zone (cameras 0 and 1) the way a screen reader does.
fn picked_yard() -> Rig {
    let mut state = built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]);
    make_area(&mut state, "Yard", &[0, 1]);
    let mut rig = rig(state);
    rig.harness
        .get_by_role_and_label(Role::Button, &i18n::map_area_a11y("Yard", 2))
        .click_accesskit();
    rig.harness.run();
    rig
}

#[test]
fn escape_closes_the_zone_bar_before_the_map() {
    let mut rig = picked_yard();
    rig.harness.key_press(egui::Key::Escape);
    rig.harness.run();
    assert!(
        rig.harness
            .query_by_label(&i18n::areas_rename_a11y("Yard"))
            .is_none(),
        "the zone bar closed"
    );
    let sent = rig.sent();
    assert!(!sent.iter().any(|m| m.contains("CloseMap")), "{sent:?}");
}

#[test]
fn escape_cancels_the_camera_number_editor_without_closing_the_map() {
    for invalid in [false, true] {
        let mut rig = rig(built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]));
        rig.harness
            .get_by_role_and_label(Role::Button, "Change field of view of Gate")
            .scroll_to_me();
        rig.harness
            .get_by_role_and_label(Role::Button, "Change field of view of Gate")
            .click();
        rig.harness.run();
        let field = "Field of view for Gate";
        let input = rig.harness.get_by_role_and_label(Role::TextInput, field);
        assert!(input.is_focused());
        if invalid {
            input.focus();
            rig.harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
            rig.harness.run();
            rig.harness.key_press(Key::Backspace);
            rig.harness.run();
            rig.harness
                .get_by_role_and_label(Role::TextInput, field)
                .type_text("abc");
            rig.harness.run();
            rig.harness.key_press(Key::Tab);
            rig.harness.run();
            rig.harness
                .get_by_label("Enter a field of view from 20° to 130°.");
            assert!(
                !rig.harness
                    .get_by_role_and_label(Role::TextInput, field)
                    .is_focused(),
                "the editor is open without the focus"
            );
        }
        rig.harness.key_press(Key::Escape);
        rig.harness.run();
        assert!(
            rig.harness
                .query_by_role_and_label(Role::TextInput, field)
                .is_none()
        );
        assert!(
            rig.harness
                .get_by_role_and_label(Role::Button, "Change field of view of Gate")
                .is_focused(),
            "focus returns to Change"
        );
        assert!(
            !rig.sent().iter().any(|m| m.contains("CloseMap")),
            "{:?}",
            rig.sent()
        );
        assert!(
            !rig.sent().iter().any(|m| m.contains("CameraHfov")),
            "{:?}",
            rig.sent()
        );
    }
}

/// The map with an invalid number for Gate that has lost the focus, its editor still open.
fn unfocused_invalid_number() -> Rig {
    let mut rig = rig(built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]));
    let change = "Change field of view of Gate";
    rig.harness
        .get_by_role_and_label(Role::Button, change)
        .scroll_to_me();
    rig.harness
        .get_by_role_and_label(Role::Button, change)
        .click();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::TextInput, GATE_VIEW)
        .type_text("abc");
    rig.harness.run();
    rig.harness.key_press(Key::Tab);
    rig.harness.run();
    rig
}

const GATE_VIEW: &str = "Field of view for Gate";

/// Presses Escape and returns whether the number editor of Gate is still open and whether the
/// map has been closed.
fn escape(rig: &mut Rig) -> (bool, bool) {
    rig.harness.key_press(Key::Escape);
    rig.harness.step();
    let field = rig
        .harness
        .query_by_role_and_label(Role::TextInput, GATE_VIEW);
    let closed = rig.sent().iter().any(|m| m.contains("CloseMap"));
    (field.is_some(), closed)
}

#[test]
fn escape_closes_the_map_again_after_it_cancelled_the_number_editor() {
    let mut rig = unfocused_invalid_number();
    assert_eq!(escape(&mut rig), (false, false));
    assert_eq!(escape(&mut rig), (false, true));
}

/// Corrects the number and presses Enter, then Escape in the very next frame. Returns whether
/// that closed the map.
fn enter_then_escape_at_once(rig: &mut Rig) -> bool {
    let field = rig
        .harness
        .get_by_role_and_label(Role::TextInput, GATE_VIEW);
    field.focus();
    rig.harness.run();
    rig.harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    rig.harness
        .get_by_role_and_label(Role::TextInput, GATE_VIEW)
        .type_text("72.5");
    rig.harness.run();
    rig.harness.key_down(Key::Enter);
    rig.harness.step();
    assert!(rig.sent().iter().any(|m| m.contains("CameraHfov(72.5)")));
    rig.harness.key_down(Key::Escape);
    rig.harness.step();
    rig.sent().iter().any(|m| m.contains("CloseMap"))
}

#[test]
fn escape_right_after_a_number_is_saved_is_the_map_s_again() {
    let mut rig = unfocused_invalid_number();
    assert!(enter_then_escape_at_once(&mut rig));
}

#[test]
fn escape_in_the_frame_after_opening_the_number_editor_cancels_only_the_editor() {
    let mut rig = rig(built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]));
    rig.harness
        .get_by_role_and_label(Role::Button, "Change field of view of Gate")
        .click();
    rig.harness.step();
    assert!(
        rig.harness
            .query_by_role_and_label(Role::TextInput, GATE_VIEW)
            .is_none(),
        "the editor starts after its Change action's frame"
    );
    rig.harness.key_press(Key::Escape);
    rig.harness.step();
    assert!(
        rig.harness
            .query_by_role_and_label(Role::TextInput, GATE_VIEW)
            .is_none()
    );
    assert!(
        !rig.sent().iter().any(|m| m.contains("CloseMap")),
        "{:?}",
        rig.sent()
    );
}

#[test]
fn back_saves_a_valid_number_draft_once_and_drops_an_invalid_one() {
    for (text, saves) in [("abc", false), ("72.5", true)] {
        let mut rig = rig(built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]));
        rig.harness
            .get_by_role_and_label(Role::Button, "Change field of view of Gate")
            .click();
        rig.harness.run();
        let field = rig
            .harness
            .get_by_role_and_label(Role::TextInput, GATE_VIEW);
        field.focus();
        rig.harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
        rig.harness.run();
        rig.harness
            .get_by_role_and_label(Role::TextInput, GATE_VIEW)
            .type_text(text);
        rig.harness.run();
        rig.harness
            .get_by_role_and_label(Role::Button, i18n::t(i18n::Key::MapBackToGrid))
            .click();
        rig.harness.step();
        let saved: Vec<_> = rig
            .sent()
            .into_iter()
            .filter(|message| message.contains("CameraHfov"))
            .collect();
        assert_eq!(saved.len(), usize::from(saves), "{text}: {saved:?}");
        assert!(
            rig.memory.borrow().number_edit.is_none(),
            "{text}: Back must clear the number editor"
        );
        assert!(
            rig.sent()
                .iter()
                .any(|message| message.contains("CloseMap")),
            "{:?}",
            rig.sent()
        );
    }
}

#[test]
fn escape_right_after_a_number_is_saved_still_belongs_to_the_heading_being_set() {
    let mut rig = rig(built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]));
    let change = "Change heading of Gate";
    rig.harness
        .get_by_role_and_label(Role::Button, change)
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, change)
        .click();
    rig.harness.run();
    assert!(
        rig.harness
            .query_by_label_contains("Click the map where Gate looks.")
            .is_some()
    );
    rig.harness.key_press(Key::Escape);
    rig.harness.step();
    assert!(!rig.sent().iter().any(|m| m.contains("CloseMap")));
    rig.harness.key_press(Key::Escape);
    rig.harness.step();
    assert!(rig.sent().iter().any(|m| m.contains("CloseMap")));
}

#[test]
fn opening_heading_ends_an_invalid_number_editor_and_keeps_escape_working() {
    let mut rig = unfocused_invalid_number();
    let change = "Change heading of Gate";
    rig.harness
        .get_by_role_and_label(Role::Button, change)
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, change)
        .click();
    rig.harness.run();
    assert!(
        rig.harness
            .query_by_role_and_label(Role::TextInput, GATE_VIEW)
            .is_none()
    );
    assert!(
        rig.harness
            .query_by_label_contains("Click the map where Gate looks.")
            .is_some(),
        "heading placement starts"
    );

    rig.harness.key_press(Key::Escape);
    rig.harness.run();
    assert!(
        rig.harness
            .query_by_label_contains("Click the map where Gate looks.")
            .is_none()
    );
    assert!(!rig.sent().iter().any(|m| m.contains("CloseMap")));
    rig.harness.key_press(Key::Escape);
    rig.harness.run();
    assert!(rig.sent().iter().any(|m| m.contains("CloseMap")));
}

#[test]
fn opening_heading_saves_a_valid_number_draft_once() {
    let mut rig = rig(built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]));
    rig.harness
        .get_by_role_and_label(Role::Button, "Change field of view of Gate")
        .click();
    rig.harness.run();
    let field = rig
        .harness
        .get_by_role_and_label(Role::TextInput, GATE_VIEW);
    field.focus();
    rig.harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::TextInput, GATE_VIEW)
        .type_text("72.5");
    rig.harness.run();

    let change = "Change heading of Gate";
    rig.harness
        .get_by_role_and_label(Role::Button, change)
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, change)
        .click();
    rig.harness.run();
    assert_eq!(
        rig.sent()
            .iter()
            .filter(|message| message.contains("CameraHfov(72.5)"))
            .count(),
        1
    );
}

#[test]
fn opening_a_number_editor_ends_heading_and_leaves_escape_ordered() {
    let mut rig = rig(built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]));
    let heading = "Change heading of Gate";
    rig.harness
        .get_by_role_and_label(Role::Button, heading)
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, heading)
        .click();
    rig.harness.run();
    assert!(
        rig.harness
            .query_by_label_contains("Click the map where Gate looks.")
            .is_some()
    );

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
            .query_by_role_and_label(Role::TextInput, GATE_VIEW)
            .is_some()
    );
    assert!(
        rig.harness
            .query_by_label_contains("Click the map where Gate looks.")
            .is_none(),
        "heading placement ends before the number editor opens"
    );

    rig.harness.key_press(Key::Escape);
    rig.harness.run();
    assert!(
        rig.harness
            .query_by_role_and_label(Role::TextInput, GATE_VIEW)
            .is_none()
    );
    assert!(!rig.sent().iter().any(|m| m.contains("CloseMap")));
    rig.harness.key_press(Key::Escape);
    rig.harness.run();
    assert!(rig.sent().iter().any(|m| m.contains("CloseMap")));
}

#[test]
fn escape_closes_an_open_picker_before_the_number_editor() {
    let mut rig = unfocused_invalid_number();
    let picker = i18n::t(i18n::Key::MapCameraArea);
    rig.harness
        .get_by_role_and_label(Role::ComboBox, picker)
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::ComboBox, picker)
        .click();
    rig.harness.run();
    assert!(egui::Popup::is_any_open(&rig.harness.ctx));
    assert_eq!(escape(&mut rig), (true, false));
    assert!(!egui::Popup::is_any_open(&rig.harness.ctx));
    assert_eq!(escape(&mut rig), (false, false));
}

#[test]
fn escape_in_another_field_leaves_the_number_editor_open() {
    let mut rig = unfocused_invalid_number();
    rig.harness
        .query_all_by_role(Role::TextInput)
        .find(|n| n.accesskit_node().label().as_deref() != Some(GATE_VIEW))
        .expect("the known distance field")
        .focus();
    rig.harness.run();
    assert_eq!(escape(&mut rig), (true, false));
    assert_eq!(escape(&mut rig), (false, false));
}

#[test]
fn renaming_a_zone_sends_the_new_name() {
    let mut rig = picked_yard();
    let label = i18n::areas_rename_a11y("Yard");
    let field = rig.harness.get_by_label(&label);
    field.focus();
    field.type_text(" north");
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, i18n::t(i18n::Key::Save))
        .click();
    rig.harness.run();
    let sent = rig.sent();
    assert!(
        sent.iter()
            .any(|m| m.contains("RenameArea") && m.contains("Yard north")),
        "{sent:?}"
    );
}

/// Whether the zone button of "Yard" (two cameras) has the keyboard focus.
fn yard_zone_focused(rig: &Rig) -> bool {
    rig.harness
        .get_by_role_and_label(Role::Button, &i18n::map_area_a11y("Yard", 2))
        .accesskit_node()
        .is_focused()
}

#[test]
fn escape_in_the_zone_bar_gives_the_focus_back_to_its_zone() {
    let mut rig = picked_yard();
    rig.harness.key_press(egui::Key::Escape);
    rig.harness.run();
    assert!(yard_zone_focused(&rig));
}

#[test]
fn closing_the_zone_bar_gives_the_focus_back_to_its_zone() {
    let mut rig = picked_yard();
    rig.harness
        .get_by_role_and_label(Role::Button, i18n::t(i18n::Key::Close))
        .click();
    rig.harness.run();
    assert!(
        rig.harness
            .query_by_label(&i18n::areas_rename_a11y("Yard"))
            .is_none(),
        "the zone bar closed"
    );
    assert!(yard_zone_focused(&rig));
}

#[test]
fn escape_in_a_side_panel_field_cancels_it_and_keeps_the_map() {
    let mut rig = rig(built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]));
    let field = rig
        .harness
        .query_all_by_role(Role::TextInput)
        .next()
        .expect("a number field in the side panel");
    field.focus();
    field.type_text("9");
    rig.harness.run();
    rig.harness.key_press(egui::Key::Escape);
    rig.harness.run();
    let sent = rig.sent();
    assert!(!sent.iter().any(|m| m.contains("CloseMap")), "{sent:?}");
    assert!(!sent.iter().any(|m| m.contains("Edit(")), "{sent:?}");
}

#[test]
fn escape_with_the_area_picker_open_closes_only_the_picker() {
    let state = built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]);
    let gate = super::camera_name(&state, 0);
    let mut rig = rig(state);
    rig.harness
        .get_by_role_and_label(Role::Button, &gate)
        .click_accesskit();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::ComboBox, i18n::t(i18n::Key::MapCameraArea))
        .click_accesskit();
    rig.harness.run();
    assert!(egui::Popup::is_any_open(&rig.harness.ctx));
    rig.harness.key_press(egui::Key::Escape);
    rig.harness.run();
    assert!(!egui::Popup::is_any_open(&rig.harness.ctx));
    let sent = rig.sent();
    assert!(!sent.iter().any(|m| m.contains("CloseMap")), "{sent:?}");
}

#[test]
fn escape_while_the_map_is_building_closes_it_once() {
    let mut state = state_with(2);
    effects(&mut state, SitemapMsg::StartBuild);
    let mut rig = rig(state);
    rig.harness.key_press(egui::Key::Escape);
    rig.harness.run();
    let sent = rig.sent();
    let closes = sent.iter().filter(|m| m.contains("CloseMap")).count();
    assert_eq!(closes, 1, "{sent:?}");
}

#[test]
fn escape_with_a_popup_above_the_map_closes_only_that_popup() {
    let mut pick = 0;
    let header = move |ui: &mut egui::Ui| {
        egui::ComboBox::from_label("Header pick")
            .selected_text("One")
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut pick, 0, "One");
                ui.selectable_value(&mut pick, 1, "Two");
            });
    };
    let mut rig = rig_below(built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]), header);
    rig.harness
        .query_all_by_role(Role::ComboBox)
        .next()
        .expect("the header picker")
        .click();
    rig.harness.run();
    assert!(egui::Popup::is_any_open(&rig.harness.ctx));
    rig.harness.key_press(egui::Key::Escape);
    rig.harness.run();
    assert!(!egui::Popup::is_any_open(&rig.harness.ctx));
    let sent = rig.sent();
    assert!(!sent.iter().any(|m| m.contains("CloseMap")), "{sent:?}");
}

#[test]
fn escape_in_a_side_panel_field_keeps_a_new_area_draft() {
    let mut rig = rig(built_at([[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]));
    rig.harness
        .get_by_role_and_label(Role::Button, i18n::t(i18n::Key::MapNewArea))
        .click();
    rig.harness.run();
    let fields = rig.harness.query_all_by_role(Role::TextInput).count();
    let side = rig
        .harness
        .query_all_by_role(Role::TextInput)
        .last()
        .expect("a number field in the side panel");
    assert!(fields >= 2, "the draft name field and a side-panel field");
    side.focus();
    side.type_text("9");
    rig.harness.run();
    rig.harness.key_press(egui::Key::Escape);
    rig.harness.run();
    let sent = rig.sent();
    assert!(!sent.iter().any(|m| m.contains("Edit(")), "{sent:?}");
    assert_eq!(
        rig.harness.query_all_by_role(Role::TextInput).count(),
        fields,
        "the new-area draft stays open"
    );
}

/// A text field with `label`, focused on the first frame it shows.
fn focused_field(ui: &mut egui::Ui, text: &mut String, focus: &mut bool, label: &str) {
    let field = ui.add(egui::TextEdit::singleline(text));
    crate::ui::map::a11y::set_a11y(ui, &field, Role::TextInput, label, None);
    if std::mem::take(focus) {
        field.request_focus();
    }
}

#[test]
fn escape_in_a_field_focused_on_the_first_map_frame_cancels_it_and_keeps_the_map() {
    let map_on = Rc::new(Cell::new(false));
    let on = Rc::clone(&map_on);
    let (mut text, mut focus) = (String::new(), true);
    // The field is drawn after the Map, like its side-panel fields.
    let mut rig = rig_around(state_with(2), move |ui, map| {
        if on.get() {
            map(ui);
            focused_field(ui, &mut text, &mut focus, "Map field");
        }
    });
    map_on.set(true);
    rig.harness.step();
    assert!(
        rig.harness.ctx.text_edit_focused(),
        "the field has the focus"
    );
    rig.harness.key_press(egui::Key::Escape);
    rig.harness.run();
    let sent = rig.sent();
    assert!(!sent.iter().any(|m| m.contains("CloseMap")), "{sent:?}");
}

#[test]
fn escape_on_a_map_opened_from_a_screen_with_a_focused_field_closes_the_map() {
    let map_on = Rc::new(Cell::new(true));
    let on = Rc::clone(&map_on);
    let (mut text, mut focus) = (String::new(), true);
    let mut rig = rig_around(state_with(2), move |ui, map| {
        if on.get() {
            map(ui);
        } else {
            focused_field(ui, &mut text, &mut focus, "Other screen field");
        }
    });
    rig.harness.run();
    map_on.set(false);
    rig.harness.run();
    assert!(
        rig.harness.ctx.text_edit_focused(),
        "the other screen's field has the focus"
    );
    map_on.set(true);
    rig.harness.key_press(egui::Key::Escape);
    rig.harness.run();
    let sent = rig.sent();
    let closes = sent.iter().filter(|m| m.contains("CloseMap")).count();
    assert_eq!(closes, 1, "{sent:?}");
}
