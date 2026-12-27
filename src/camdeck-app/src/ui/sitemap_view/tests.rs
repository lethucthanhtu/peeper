//! Site map view: the words, the AccessKit tree, the messages and the repaint budget.
//! Synthetic cameras only (documentation addresses, invented names).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use camdeck_config::model::{CameraConfig, Config, Layout};
use camdeck_core::caps::PtzCaps;
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
use camdeck_geo::grid::BlindSpot;
use camdeck_geo::{Method, Source};
use camdeck_sitemap::build::Frames;
use camdeck_sitemap::model::{BlindSpotEntry, PanReach, SiteFile};
use camdeck_sitemap::{CameraKey, Class, StoryId, StoryState, ViewKey};

use super::{ViewState, canvas, show};
use crate::i18n;
use crate::sitemap::{CameraAnalysis, SitemapEffect, SitemapMsg, build_site, update};
use crate::state::{AppState, Effect, Msg};
use crate::story::site::Site;
use crate::ui::theme;

mod auto_scan;
mod badge;
mod correct;
mod edit;
mod facing;
mod facts;
mod flat_answer;
mod heading;
mod help;
/// Also the fixture of the inside-or-outside guess's own unit tests.
pub(super) mod iso;
mod legend;
mod map_screen;
mod measure;
mod mount;
mod place;
mod predicted;
mod rearm;
mod result;
mod sweep;
mod tray;
mod undo;
mod why;

const NAMES: [&str; 3] = ["Gate", "Yard", "Shed"];

pub(super) fn dev(n: usize) -> DeviceId {
    DeviceId::new(format!("synthetic-cam-{n}"))
}

pub(super) fn key(n: usize) -> CameraKey {
    CameraKey(dev(n).as_str().to_owned())
}

fn state_with(n: usize) -> AppState {
    i18n::set_lang(i18n::Lang::En);
    let dir = crate::test_home::data_dir();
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

pub(super) fn effects(state: &mut AppState, m: SitemapMsg) -> Vec<SitemapEffect> {
    update(state, m)
        .into_iter()
        .filter_map(|e| match e {
            Effect::Sitemap(e) => Some(e),
            _ => None,
        })
        .collect()
}

#[test]
fn stop_editing_releases_the_placing_escape_hold() {
    let ctx = egui::Context::default();
    let mut mem = ViewState::default();
    crate::ui::map::placing(&ctx, true);
    mem.stop_editing(&ctx);
    let input = egui::RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..egui::RawInput::default()
    };
    let mut took = false;
    crate::ui::theme::run_headless(&ctx, input, |ui| {
        took = crate::ui::map::take(ui.ctx(), None);
    });
    assert!(took);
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
    let Some(SitemapEffect::Solve {
        analyses, previous, ..
    }) = last.into_iter().next()
    else {
        panic!("the solver was not asked");
    };
    // The map as it was goes in, as in the app, so the owner's edits carry over.
    build_site(&analyses, previous.as_deref(), 1, false).expect("a site")
}

/// A state showing a solved map of `n` cameras (build ready, every pose known), each camera
/// tied to the others so it is drawn on the map.
fn state_with_map(n: usize) -> AppState {
    let mut state = state_with_unlinked_map(n);
    if let Some(site) = state.sitemap.site.as_mut() {
        link(site);
    }
    state
}

/// Like [`state_with_map`], as the solver leaves it: no evidence ties a camera other than the
/// first to the others, so those are in the tray.
pub(super) fn state_with_unlinked_map(n: usize) -> AppState {
    let mut state = state_with(n);
    let site = solved(&mut state, n);
    effects(&mut state, SitemapMsg::Solved(Box::new(site)));
    state
}

/// Lets camera `n` turn.
pub(super) fn turns(state: &mut AppState, n: usize) {
    let caps = PtzCaps {
        continuous: true,
        ..PtzCaps::default()
    };
    state.sitemap.ptz_caps.insert(dev(n), caps);
}

/// The map of `state` where camera `n` can turn, and a scan that covered `share` of its turn saw
/// from 60 degrees left to 30 degrees right of home.
fn swept(mut state: AppState, n: usize, share: f32) -> AppState {
    turns(&mut state, n);
    let site = state.sitemap.site.as_mut().expect("a built map");
    let range = PanReach::from_scan(-60.0, 30.0, share, false).expect("a range");
    site.reach.insert(key(n), range);
    state
}

/// Ties every camera of `site` with no evidence to the others: an automatic position, sure to
/// within a metre or so (a Fair badge).
pub(super) fn link(site: &mut SiteFile) {
    for pose in site.cameras.values_mut() {
        if pose.xy.source == Source::Default {
            pose.xy.source = Source::Auto(Method::Transit);
            pose.xy.cov = [[0.09, 0.0], [0.0, 0.09]];
        }
    }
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

pub(super) fn empty_site() -> Site {
    Site {
        stories: Vec::new(),
        cameras: Vec::new(),
        links: Vec::new(),
        zones: HashMap::new(),
    }
}

/// The name a screen reader gives camera `n` on the map of `state`, facing and confidence
/// included.
fn camera_name(state: &AppState, n: usize) -> String {
    let facings = crate::sitemap::facings(&state.sitemap);
    let facing = facings
        .iter()
        .find(|(v, _)| v.camera == key(n))
        .map(|(_, f)| *f);
    let label = super::mark::label(NAMES[n], true, facing);
    let site = state.sitemap.site.as_ref().expect("a built map");
    let (view, pose) = site
        .cameras
        .iter()
        .find(|(v, _)| v.camera == key(n))
        .expect("camera on the map");
    // A camera in the tray has no badge and no marker: the name it would have if it were drawn.
    let position =
        super::badge::position(site, &view.camera, pose).unwrap_or_else(|_| super::badge::Badge {
            level: camdeck_geo::ConfidenceLabel::Low,
            source: crate::i18n::map::badge::Word::Auto,
            why: String::new(),
        });
    super::mark::a11y_name(&label, &position)
}

pub(super) struct Rig {
    pub(super) harness: egui_kittest::Harness<'static>,
    msgs: Rc<RefCell<Vec<Msg>>>,
}

pub(super) fn rig(state: AppState, site: Site) -> Rig {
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

/// Like [`rig`], but each site map message the view sends is applied to the state at once, as
/// the app does, so the next frame shows its result.
fn applying_rig(state: AppState, site: Site) -> Rig {
    let msgs = Rc::new(RefCell::new(Vec::new()));
    let out = Rc::clone(&msgs);
    let mut state = state;
    let mut mem = ViewState::default();
    let mut harness = egui_kittest::Harness::builder()
        .with_size(egui::vec2(900.0, 640.0))
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui(move |ui| {
            let sent = show(ui, &state, &mut mem, &site);
            for m in &sent {
                if let Msg::Sitemap(m) = m {
                    update(&mut state, m.clone());
                }
            }
            out.borrow_mut().extend(sent);
        });
    harness.run();
    Rig { harness, msgs }
}

/// Whether `m` only tells the app that the Map screen is open, which a rig with a state that
/// never changes sends on every frame.
fn is_shown(m: &Msg) -> bool {
    matches!(m, Msg::Sitemap(SitemapMsg::MapShown(_)))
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
        elapsed_s: 0.0,
        top: Vec::new(),
        candidates: Vec::new(),
    }
}

#[test]
fn empty_state_has_no_build_button() {
    let rig = rig(state_with(2), empty_site());
    rig.harness
        .get_by_label("Works best after a few people have walked between cameras.");
    assert!(
        rig.harness
            .query_by_role_and_label(Role::Button, "Build map from cameras")
            .is_none()
    );
}

/// Marks camera `n` of `state` as streaming live.
fn live(state: &mut AppState, n: usize) {
    state.tiles.insert(
        dev(n),
        camdeck_media::path::TileView {
            state: camdeck_media::session::StateKind::Live,
            path: None,
            decoder: None,
            hint: None,
            stream: camdeck_core::caps::StreamId::Main,
            retry: None,
        },
    );
}

/// Draws one frame of the view of `state` with the view state `mem`; returns what it sent.
fn frame(state: &AppState, mem: &mut ViewState) -> Vec<Msg> {
    let ctx = egui::Context::default();
    i18n::install_fonts(&ctx);
    theme::install(&ctx);
    let mut sent = Vec::new();
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        sent = show(ui, state, mem, &empty_site());
    });
    out.textures_delta.clear();
    sent
}

fn starts(msgs: &[Msg]) -> usize {
    msgs.iter()
        .filter(|m| matches!(m, Msg::Sitemap(SitemapMsg::StartBuild)))
        .count()
}

#[test]
fn the_build_starts_by_itself_once_a_camera_is_live() {
    let mut state = state_with(2);
    let mut mem = ViewState::default();
    assert_eq!(starts(&frame(&state, &mut mem)), 0, "no camera is live yet");
    live(&mut state, 0);
    assert_eq!(starts(&frame(&state, &mut mem)), 1);
    assert_eq!(starts(&frame(&state, &mut mem)), 0, "once per session");
}

#[test]
fn the_build_does_not_start_again_after_cancel() {
    let mut state = state_with(2);
    live(&mut state, 0);
    let mut mem = ViewState::default();
    for m in frame(&state, &mut mem) {
        crate::state::update(&mut state, m);
    }
    assert!(state.sitemap.build.is_busy());
    effects(&mut state, SitemapMsg::CancelBuild);
    assert_eq!(starts(&frame(&state, &mut mem)), 0);
}

#[test]
fn the_automatic_start_never_moves_a_camera() {
    let mut state = state_with(2);
    live(&mut state, 0);
    live(&mut state, 1);
    let mut mem = ViewState::default();
    let sent = frame(&state, &mut mem);
    assert_eq!(starts(&sent), 1, "{sent:?}");
    for m in sent {
        assert!(
            !matches!(m, Msg::Scan(_) | Msg::Ptz(..)),
            "auto-start sent {m:?}"
        );
        for e in crate::state::update(&mut state, m) {
            assert!(
                !matches!(e, Effect::Ptz(..) | Effect::Scan(_)),
                "auto-start moved a camera: {e:?}"
            );
        }
    }
}

#[test]
fn the_build_does_not_start_by_itself_over_a_map_or_a_newer_file() {
    let mut mapped = state_with_map(2);
    live(&mut mapped, 0);
    assert_eq!(
        starts(&frame(&mapped, &mut ViewState::default())),
        0,
        "a map exists"
    );
    let mut unreadable = state_with(2);
    effects(&mut unreadable, SitemapMsg::Unreadable);
    live(&mut unreadable, 0);
    assert_eq!(
        starts(&frame(&unreadable, &mut ViewState::default())),
        0,
        "unreadable file"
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
fn draft_shows_no_bare_percentages() {
    let rig = rig(state_with_map(2), empty_site());
    assert!(
        rig.harness.query_by_label_contains("%").is_none(),
        "no percentages"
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
    rig.harness
        .get_by_label_contains("Yard moved, direction unknown");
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
fn read_only_map_says_changes_are_not_saved() {
    let mut state = state_with_map(2);
    state.sitemap.read_only = true;
    let rig = rig(state, empty_site());
    rig.harness.get_by_label_contains("made by a newer Peeper");
}

#[test]
fn a_built_map_offers_no_build_again_button() {
    let rig = rig(state_with_map(2), empty_site());
    assert!(
        rig.harness
            .query_by_role_and_label(Role::Button, "Build again")
            .is_none()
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
