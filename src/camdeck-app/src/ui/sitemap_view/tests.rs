//! Site map view: the words, the AccessKit tree, the messages and the repaint budget.
//! Synthetic cameras only (documentation addresses, invented names).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use camdeck_config::model::{CameraConfig, Config, Layout};
use camdeck_config::paths::DataDir;
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
use camdeck_geo::grid::BlindSpot;
use camdeck_sitemap::build::{Answer, BuildMsg, Frames, Question};
use camdeck_sitemap::model::{BlindSpotEntry, OwnerEdit, SiteFile};
use camdeck_sitemap::{CameraKey, Class, StoryId, StoryState, ViewKey};

use super::{ViewState, canvas, show};
use crate::i18n;
use crate::sitemap::{CameraAnalysis, SitemapEffect, SitemapMsg, build_site, update};
use crate::state::{AppState, Effect, Msg};
use crate::story::site::Site;
use crate::ui::theme;

mod build3d;
mod edit;
mod facing;
mod heading;
/// Also the fixture of the 3D view's own unit tests.
pub(super) mod iso;
mod map_screen;
mod measure;
mod mount;
mod result;
mod sweep;

const NAMES: [&str; 3] = ["Gate", "Yard", "Shed"];

fn dev(n: usize) -> DeviceId {
    DeviceId::new(format!("synthetic-cam-{n}"))
}

fn key(n: usize) -> CameraKey {
    CameraKey(dev(n).as_str().to_owned())
}

fn state_with(n: usize) -> AppState {
    i18n::set_lang(i18n::Lang::En);
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let mut cfg = Config::default();
    for (i, name) in NAMES.iter().enumerate().take(n) {
        cfg.camera.push(CameraConfig::new(
            dev(i),
            (*name).to_owned(),
            ProviderId::lan(),
            PresetKey::new("generic"),
            format!("192.0.2.{}", 10 + i),
        ));
    }
    AppState::new(&dir, &cfg, Layout::default())
}

fn effects(state: &mut AppState, m: SitemapMsg) -> Vec<SitemapEffect> {
    update(state, m)
        .into_iter()
        .filter_map(|e| match e {
            Effect::Sitemap(e) => Some(e),
            _ => None,
        })
        .collect()
}

/// Runs a build of `n` cameras up to the solver and returns the solved site.
fn solved(state: &mut AppState, n: usize) -> SiteFile {
    effects(state, SitemapMsg::StartBuild);
    for i in 0..n {
        let frames = Frames::Day;
        effects(
            state,
            SitemapMsg::Grabbed {
                cam: key(i),
                frames,
            },
        );
    }
    let mut last = Vec::new();
    for i in 0..n {
        let analysis = Some(Box::new(CameraAnalysis::unmeasured(key(i))));
        last = effects(
            state,
            SitemapMsg::Analysed {
                cam: key(i),
                analysis,
            },
        );
    }
    let Some(SitemapEffect::Solve { analyses, .. }) = last.into_iter().next() else {
        panic!("the solver was not asked");
    };
    build_site(&analyses, None, None, 1, false).expect("a site")
}

/// A solved map of `n` cameras whose open question is about a height or distance, not a heading
/// (the synthetic solve leaves every heading a guess, which a heading question would ask first).
fn asking_scale(n: usize) -> AppState {
    let mut state = state_with(n);
    let site = solved(&mut state, n);
    let mut inputs = site.question_inputs();
    inputs.headings.clear();
    state.sitemap.site = Some(site);
    camdeck_sitemap::build::update(&mut state.sitemap.build, BuildMsg::Solved(inputs));
    state
}

/// A state showing a solved map of `n` cameras (build ready, every pose known).
fn state_with_map(n: usize) -> AppState {
    let mut state = state_with(n);
    let site = solved(&mut state, n);
    effects(&mut state, SitemapMsg::Solved(Box::new(site)));
    effects(&mut state, SitemapMsg::Answer(Answer::Skip));
    state
}

pub(super) fn blind_spot(name: Option<&str>) -> BlindSpotEntry {
    BlindSpotEntry {
        key: 9,
        name: name.map(str::to_owned),
        spot: BlindSpot {
            id: 9,
            cells: vec![(10, 10), (10, 11)],
            centroid_m: [2.6, 2.8],
            area_m2: 0.125,
        },
        extra: serde_json::Map::new(),
    }
}

fn empty_site() -> Site {
    Site {
        stories: Vec::new(),
        cameras: Vec::new(),
        links: Vec::new(),
        zones: HashMap::new(),
    }
}

/// The name a screen reader gives camera `n` on the map of `state`, facing included.
fn camera_name(state: &AppState, n: usize) -> String {
    let facings = crate::sitemap::facings(&state.sitemap);
    let facing = facings
        .iter()
        .find(|(v, _)| v.camera == key(n))
        .map(|(_, f)| *f);
    super::mark::label(NAMES[n], true, facing)
}

struct Rig {
    harness: egui_kittest::Harness<'static>,
    msgs: Rc<RefCell<Vec<Msg>>>,
}

fn rig(state: AppState, site: Site) -> Rig {
    let msgs = Rc::new(RefCell::new(Vec::new()));
    let out = Rc::clone(&msgs);
    let mut mem = ViewState::default();
    let mut harness = egui_kittest::Harness::builder()
        .with_size(egui::vec2(900.0, 640.0))
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui(move |ui| {
            let sent = show(ui, &state, &mut mem, &site);
            out.borrow_mut().extend(sent);
        });
    harness.run();
    Rig { harness, msgs }
}

fn sent(rig: &Rig) -> Vec<String> {
    rig.msgs.borrow().iter().map(|m| format!("{m:?}")).collect()
}

fn story() -> camdeck_sitemap::Story {
    camdeck_sitemap::Story {
        id: StoryId::new(1),
        class: Class::Person,
        linked: false,
        from: key(0),
        toward: Some(key(1)),
        state: StoryState::Overdue,
        top: Vec::new(),
    }
}

#[test]
fn empty_state_shows_build_map_button() {
    let state = state_with(2);
    let mut rig = rig(state, empty_site());
    rig.harness
        .get_by_label("Works best after a few people have walked between cameras.");
    rig.harness
        .get_by_role_and_label(Role::Button, "Build map from cameras")
        .click();
    rig.harness.run();
    let sent = sent(&rig);
    assert!(
        sent.iter().any(|m| m.contains("Sitemap(StartBuild)")),
        "{sent:?}"
    );
}

#[test]
fn empty_state_without_cameras_says_so() {
    let rig = rig(state_with(0), empty_site());
    rig.harness
        .get_by_label("Add at least one camera to build a map.");
}

#[test]
fn building_shows_progress_and_cancel() {
    let mut state = state_with(2);
    effects(&mut state, SitemapMsg::StartBuild);
    let mut rig = rig(state, empty_site());
    rig.harness.get_by_label("Building the map");
    rig.harness
        .get_by_label("Taking pictures from your cameras...");
    rig.harness
        .get_by_role_and_label(Role::Button, "Cancel")
        .click();
    rig.harness.run();
    assert!(sent(&rig).iter().any(|m| m.contains("CancelBuild")));
}

#[test]
fn failed_build_shows_a_generic_message_not_the_raw_text() {
    let mut state = state_with(1);
    effects(&mut state, SitemapMsg::Failed("raw diagnostic text".into()));
    let rig = rig(state, empty_site());
    rig.harness
        .get_by_label("The map could not be built. Try again in a moment.");
    assert!(rig.harness.query_by_label("raw diagnostic text").is_none());
    rig.harness
        .get_by_role_and_label(Role::Button, "Build map from cameras");
}

#[test]
fn draft_shows_ranges_not_bare_numbers() {
    let rig = rig(state_with_map(2), empty_site());
    rig.harness.get_by_label("Confidence: Rough");
    rig.harness.get_by_label("Height: Rough, ~3 m, ±1.5 m");
    rig.harness.get_by_label("Scale: Rough");
    assert!(
        rig.harness.query_by_label_contains("%").is_none(),
        "no percentages"
    );
}

#[test]
fn question_card_has_yes_change_skip() {
    let state = asking_scale(2);
    assert!(matches!(
        state.sitemap.build.state(),
        camdeck_sitemap::build::BuildState::Asking(_)
    ));
    let mut rig = rig(state, empty_site());
    rig.harness.get_by_role_and_label(Role::Button, "Yes");
    rig.harness
        .get_by_role_and_label(Role::Button, "It's ___ m");
    rig.harness.get_by_role_and_label(Role::Button, "Skip");
    rig.harness
        .get_by_role_and_label(Role::Button, "Yes")
        .click();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, "Skip")
        .click();
    rig.harness.run();
    let sent = sent(&rig);
    assert!(sent.iter().any(|m| m.contains("Answer(Yes)")), "{sent:?}");
    assert!(sent.iter().any(|m| m.contains("Answer(Skip)")), "{sent:?}");
}

#[test]
fn question_is_a_sentence_with_the_camera_name() {
    let mut state = state_with(2);
    let site = solved(&mut state, 2);
    effects(&mut state, SitemapMsg::Solved(Box::new(site)));
    let rig = rig(state, empty_site());
    let asked = rig
        .harness
        .query_by_label_contains("One question:")
        .is_some();
    assert!(asked);
}

#[test]
fn its_value_sends_the_typed_metres() {
    let state = asking_scale(2);
    let mut rig = rig(state, empty_site());
    rig.harness
        .get_by_role_and_label(Role::Button, "It's ___ m")
        .click();
    rig.harness.run();
    rig.harness.get_by_label("Value in metres").focus();
    rig.harness
        .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    rig.harness.get_by_label("Value in metres").type_text("4.5");
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, "Set")
        .click();
    rig.harness.run();
    let sent = sent(&rig);
    assert!(
        sent.iter().any(|m| m.contains("Answer(Value(4.5))")),
        "{sent:?}"
    );
}

#[test]
fn unknown_pose_camera_drawn_greyed() {
    let mut state = state_with_map(2);
    let view = ViewKey {
        camera: key(1),
        view: camdeck_sitemap::View::Home,
    };
    state.sitemap.poses.insert(
        view,
        camdeck_sitemap::pose::PoseState::Unknown {
            since: std::time::Instant::now(),
        },
    );
    let gate = camera_name(&state, 0);
    let rig = rig(state, empty_site());
    rig.harness.get_by_label("Yard moved, direction unknown");
    rig.harness.get_by_label(&gate);
    let p = theme::palette();
    assert_eq!(canvas::camera_colour(false), p.text_faint);
    assert_ne!(canvas::camera_colour(true), canvas::camera_colour(false));
}

#[test]
fn cameras_have_accesskit_labels() {
    let state = state_with_map(3);
    let names: Vec<String> = (0..3).map(|n| camera_name(&state, n)).collect();
    let rig = rig(state, empty_site());
    for name in &names {
        rig.harness.get_by_role_and_label(Role::Button, name);
    }
    rig.harness
        .get_by_label_contains("Map. Cameras: Gate, Shed, Yard.");
}

#[test]
fn blind_spots_have_accesskit_labels() {
    let mut state = state_with_map(2);
    if let Some(site) = state.sitemap.site.as_mut() {
        site.blind_spots = vec![blind_spot(Some("Back lot"))];
    }
    let rig = rig(state, empty_site());
    rig.harness
        .get_by_label_contains("Blind spot \"Back lot\". Not covered by any camera, about 0.1 m²");
}

#[test]
fn unnamed_blind_spot_is_numbered() {
    let mut state = state_with_map(2);
    if let Some(site) = state.sitemap.site.as_mut() {
        site.blind_spots = vec![blind_spot(None)];
    }
    let rig = rig(state, empty_site());
    rig.harness
        .get_by_label_contains("Blind spot 1. Not covered");
    rig.harness.get_by_label("Name for blind spot 1");
}

#[test]
fn renaming_a_blind_spot_sends_the_key_and_name() {
    let mut state = state_with_map(2);
    if let Some(site) = state.sitemap.site.as_mut() {
        site.blind_spots = vec![blind_spot(None)];
    }
    let mut rig = rig(state, empty_site());
    rig.harness.get_by_label("Name for blind spot 1").focus();
    rig.harness
        .get_by_label("Name for blind spot 1")
        .type_text("Back lot");
    rig.harness.key_press(egui::Key::Enter);
    rig.harness.run();
    let sent = sent(&rig);
    assert!(
        sent.iter().any(|m| m.contains("RenameBlindSpot")
            && m.contains("key: 9")
            && m.contains("Back lot")),
        "{sent:?}"
    );
}

#[test]
fn height_field_sends_an_owner_edit() {
    let mut rig = rig(state_with_map(2), empty_site());
    rig.harness.get_by_label("Height (m)").focus();
    rig.harness
        .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    rig.harness.get_by_label("Height (m)").type_text("4");
    rig.harness.key_press(egui::Key::Enter);
    rig.harness.run();
    let want = format!("{:?}", OwnerEdit::CameraHeight(4.0));
    let sent = sent(&rig);
    assert!(
        sent.iter()
            .any(|m| m.contains("Edit(") && m.contains(&want)),
        "{sent:?}"
    );
}

#[test]
fn live_stories_show_on_the_map_as_cards() {
    let mut site = empty_site();
    site.cameras = vec![crate::story::site::Camera {
        key: key(0),
        name: "Gate".to_owned(),
        hold: None,
    }];
    site.stories.push(story());
    let rig = rig(state_with_map(2), site);
    rig.harness.get_by_label("Live stories");
    assert!(
        rig.harness
            .query_all_by_label_contains("Person left Gate")
            .next()
            .is_some()
    );
}

#[test]
fn a_camera_placed_without_evidence_is_named_as_not_linked() {
    let rig = rig(state_with_map(2), empty_site());
    // Camera 0 is the origin; camera 1 ("Yard") has no evidence tying it to it.
    rig.harness
        .get_by_label_contains("Yard not linked to the others yet");
}

#[test]
fn a_single_camera_is_not_called_unlinked() {
    let rig = rig(state_with_map(1), empty_site());
    assert!(
        rig.harness
            .query_by_label_contains("not linked to the others")
            .is_none()
    );
}

#[test]
fn read_only_map_says_changes_are_not_saved() {
    let mut state = state_with_map(2);
    state.sitemap.read_only = true;
    let rig = rig(state, empty_site());
    rig.harness.get_by_label_contains("made by a newer Peeper");
}

#[test]
fn read_only_map_cannot_be_built_again() {
    let mut state = state_with_map(2);
    state.sitemap.read_only = true;
    let mut rig = rig(state, empty_site());
    rig.harness.get_by_label_contains("made by a newer Peeper");
    let button = rig
        .harness
        .get_by_role_and_label(Role::Button, "Build again");
    assert!(button.accesskit_node().is_disabled());
    button.click();
    rig.harness.run();
    assert!(
        !sent(&rig).iter().any(|m| m.contains("StartBuild")),
        "{:?}",
        sent(&rig)
    );
}

#[test]
fn an_unreadable_file_shows_a_note_and_no_build_button() {
    let mut state = state_with(2);
    effects(&mut state, SitemapMsg::Unreadable);
    let rig = rig(state, empty_site());
    rig.harness.get_by_label_contains("could not be read");
    assert!(
        rig.harness
            .query_by_role_and_label(Role::Button, "Build map from cameras")
            .is_none()
    );
}

#[test]
fn view_round_trips_between_site_and_screen() {
    let frame = canvas::Frame::fit(
        egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(400.0, 300.0)),
        [-2.0, -1.0],
        [8.0, 5.0],
    );
    let p = [3.0, 2.0];
    let back = frame.to_site(frame.to_screen(p));
    assert!((back[0] - p[0]).abs() < 1e-3 && (back[1] - p[1]).abs() < 1e-3);
    // +y is up on the screen.
    assert!(frame.to_screen([0.0, 4.0]).y < frame.to_screen([0.0, 0.0]).y);
}

/// How long the frame that draws the view asks to wait before the next one.
fn repaint_delay(state: &AppState, site: &Site) -> Duration {
    repaint_delay_from(state, site, ViewState::default())
}

/// [`repaint_delay`], starting from the view state `mem`.
fn repaint_delay_from(state: &AppState, site: &Site, mut mem: ViewState) -> Duration {
    let ctx = egui::Context::default();
    i18n::install_fonts(&ctx);
    theme::install(&ctx);
    let mut delay = Duration::ZERO;
    for _ in 0..3 {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            show(ui, state, &mut mem, site);
        });
        out.textures_delta.clear();
        delay = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
    }
    delay
}

#[test]
fn zero_idle_repaints() {
    let idle = Duration::MAX;
    assert_eq!(
        repaint_delay(&state_with_map(2), &empty_site()),
        idle,
        "ready map"
    );
    assert_eq!(
        repaint_delay(&state_with(2), &empty_site()),
        idle,
        "empty state"
    );
    let mut building = state_with(2);
    effects(&mut building, SitemapMsg::StartBuild);
    assert!(
        repaint_delay(&building, &empty_site()) < idle,
        "a running build keeps drawing"
    );
}

#[test]
fn question_guess_is_what_yes_confirms() {
    let q = Question::CameraHeight {
        cam: key(0),
        guess_m: 3.0,
    };
    assert_eq!(q.guess(), 3.0);
}

#[test]
fn arrow_key_moves_a_focused_camera_one_cell() {
    let state = state_with_map(2);
    let gate = camera_name(&state, 0);
    let mut rig = rig(state, empty_site());
    rig.harness
        .get_by_role_and_label(Role::Button, &gate)
        .focus();
    rig.harness.run();
    rig.harness.key_press(egui::Key::ArrowRight);
    rig.harness.run();
    let sent = sent(&rig);
    assert!(
        sent.iter()
            .any(|m| m.contains("CameraPosition") && m.contains("CameraKey(\"synthetic-cam-0\")")),
        "{sent:?}"
    );
}

#[test]
fn dragging_a_camera_sends_its_new_place_on_release() {
    let state = state_with_map(2);
    let gate = camera_name(&state, 0);
    let mut rig = rig(state, empty_site());
    let from = rig
        .harness
        .get_by_role_and_label(Role::Button, &gate)
        .rect()
        .center();
    rig.harness.hover_at(from);
    rig.harness.run();
    rig.harness.drag_at(from);
    rig.harness.run_steps(2);
    let to = from + egui::vec2(40.0, 0.0);
    rig.harness.hover_at(to);
    rig.harness.run_steps(2);
    rig.harness.drop_at(to);
    rig.harness.run();
    let sent = sent(&rig);
    assert!(
        sent.iter().any(|m| m.contains("CameraPosition")),
        "{sent:?}"
    );
}
