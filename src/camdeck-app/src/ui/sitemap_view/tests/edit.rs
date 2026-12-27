//! The "Known distance to" editor: a placeholder until a camera is chosen, a short "Saved" line
//! once the map holds a distance, a reason when it cannot, and no distance measured from a camera
//! in the tray.

use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use super::super::shots::sweep;
use super::super::{ViewState, iso, markers, names, pane_side};
use super::{
    Rig, applying_rig, blind_spot, dev, empty_site, rig, sent, state_with_map,
    state_with_unlinked_map,
};
use crate::state::AppState;

const PICKER: &str = "Known distance to";

/// The camera the picker shows, as a screen reader reads it.
fn picked(rig: &Rig) -> Option<String> {
    rig.harness
        .get_by_role_and_label(Role::ComboBox, PICKER)
        .value()
}

#[test]
fn the_camera_picker_says_choose_a_camera_until_one_is_chosen() {
    let mut rig = rig(state_with_map(2), empty_site());
    assert_eq!(picked(&rig).as_deref(), Some("Choose a camera"));
    rig.harness
        .get_by_role_and_label(Role::ComboBox, PICKER)
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::ComboBox, PICKER)
        .click();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, "Yard")
        .click();
    rig.harness.run();
    assert_eq!(picked(&rig).as_deref(), Some("Yard"));
}

#[test]
fn a_stored_distance_says_saved_with_the_metres() {
    let mut rig = applying_rig(state_with_map(2), empty_site());
    pick(&mut rig, "Yard");
    assert!(rig.harness.query_by_label("Saved: 12 m").is_none());
    type_metres(&mut rig, "12");
    let sent = sent(&rig);
    assert!(
        sent.iter()
            .any(|m| m.contains("SetKnownDistance") && m.contains("metres: 12.0")),
        "{sent:?}"
    );
    rig.harness.get_by_label("Saved: 12 m");
}

/// Opens the picker and chooses `camera`.
fn pick(rig: &mut Rig, camera: &str) {
    rig.harness
        .get_by_role_and_label(Role::ComboBox, PICKER)
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::ComboBox, PICKER)
        .click();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, camera)
        .click();
    rig.harness.run();
}

/// Types `metres` into the distance field and presses Enter.
fn type_metres(rig: &mut Rig, metres: &str) {
    rig.harness.get_by_label("Distance (m)").focus();
    rig.harness.get_by_label("Distance (m)").type_text(metres);
    rig.harness.key_press(egui::Key::Enter);
    rig.harness.run();
}

fn distances_sent(rig: &Rig) -> Vec<String> {
    let mut sent = sent(rig);
    sent.retain(|m| m.contains("SetKnownDistance"));
    sent
}

#[test]
fn a_distance_past_the_edge_of_the_map_says_not_saved_and_sends_nothing() {
    let mut rig = applying_rig(state_with_map(2), empty_site());
    pick(&mut rig, "Yard");
    type_metres(&mut rig, "500");
    assert_eq!(distances_sent(&rig), Vec::<String>::new());
    rig.harness
        .get_by_label("Not saved: the map holds cameras within 100 m of its centre.");
    assert!(rig.harness.query_by_label_contains("Saved:").is_none());
}

#[test]
fn a_distance_the_map_did_not_take_shows_no_saved_line() {
    // This rig drops every message, as when the map is read-only or the change had no effect.
    let mut rig = rig(state_with_map(2), empty_site());
    pick(&mut rig, "Yard");
    type_metres(&mut rig, "12");
    assert_eq!(distances_sent(&rig).len(), 1);
    rig.harness.run();
    assert!(rig.harness.query_by_label_contains("Saved:").is_none());
}

#[test]
fn a_camera_in_the_tray_is_measured_from_a_camera_on_the_map() {
    let mut rig = applying_rig(state_with_unlinked_map(3), empty_site());
    let entry = "Yard: Nothing links it to the other cameras yet";
    rig.harness
        .get_by_role_and_label(Role::Button, entry)
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, entry)
        .click();
    rig.harness.run();
    rig.harness.get_by_role_and_label(Role::Heading, "Yard");
    rig.harness
        .get_by_role_and_label(Role::ComboBox, PICKER)
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::ComboBox, PICKER)
        .click();
    rig.harness.run();
    // Shed is in the tray too: no real place to measure from.
    assert!(
        rig.harness
            .query_by_role_and_label(Role::Button, "Shed")
            .is_none()
    );
    rig.harness
        .get_by_role_and_label(Role::Button, "Gate")
        .click();
    rig.harness.run();
    type_metres(&mut rig, "12");
    let sent = distances_sent(&rig);
    // Gate stays put; Yard, the camera in the tray, moves to 12 m from it.
    assert!(
        sent.len() == 1
            && sent[0]
                .contains(r#"a: CameraKey("synthetic-cam-0"), b: CameraKey("synthetic-cam-1")"#),
        "{sent:?}"
    );
    rig.harness.get_by_label("Saved: 12 m");
}

/// Whether the distance picker and the blind-spot name field of the side pane of `state` take
/// input. The Map screen swaps this pane for the scan card during a scan, so it is drawn alone.
fn side_pane_takes_input(mut state: AppState) -> [bool; 2] {
    let site = state.sitemap.site.as_mut().expect("a built map");
    site.blind_spots = vec![blind_spot(None)];
    let mut mem = ViewState::default();
    let harness = egui_kittest::Harness::builder()
        .with_size(egui::vec2(400.0, 1600.0))
        .with_context_setup(|ctx| {
            crate::i18n::install_fonts(ctx);
            crate::ui::theme::install(ctx);
        })
        .build_ui(move |ui| {
            let site = state.sitemap.site.as_ref().expect("a built map");
            let places = iso::places(&state, site, &mut mem.iso);
            let (names, ptz) = (names(&state), markers::ptz_keys(&state));
            let cx = markers::Ctx {
                state: &state,
                site,
                names: &names,
                zones: &[],
                unplaced: &[],
                facings: &crate::sitemap::facings(&state.sitemap),
                places: &places,
                ptz: &ptz,
            };
            pane_side::show(
                ui,
                &cx,
                &mut mem,
                &empty_site(),
                &crate::story::PredictionState::Off,
                &mut Vec::new(),
            );
        });
    [
        harness.get_by_role_and_label(Role::ComboBox, PICKER),
        harness.get_by_label("Name for blind spot 1"),
    ]
    .map(|node| !node.accesskit_node().is_disabled())
}

#[test]
fn the_side_pane_takes_input_only_while_the_map_is_editable() {
    assert_eq!(side_pane_takes_input(state_with_map(2)), [true; 2]);

    let mut read_only = state_with_map(2);
    read_only.sitemap.read_only = true;
    assert_eq!(side_pane_takes_input(read_only), [false; 2], "read-only");

    let mut scanning = state_with_map(2);
    sweep::start(&mut scanning, dev(0));
    assert!(scanning.sitemap.is_scanning());
    assert_eq!(side_pane_takes_input(scanning), [false; 2], "a scan");
}
