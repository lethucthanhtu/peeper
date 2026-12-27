//! The states the shots draw, built on the demo site (`demo.rs`): invented cameras on
//! documentation addresses, never a real camera, a real config or the owner's data. Every state
//! goes through the app's own messages, as in the view tests; only the solved poses and the
//! build's inside-or-outside guesses are set by hand.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use camdeck_config::model::{CameraConfig, Config, Layout};
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
use camdeck_geo::grid::{BlindSpot, CELL_M};
use camdeck_geo::{Estimate, Source};
use camdeck_sitemap::build::Frames;
use camdeck_sitemap::model::{
    BlindSpotEntry, Mount, MountEstimate, PanReach, PoseBasis, SiteFile, Spatial,
};
use camdeck_sitemap::pose::CameraPose;
use camdeck_sitemap::{CameraKey, ViewKey};
#[cfg(feature = "map-shots")]
use eframe::egui;

use super::demo::{AREAS, CAMS, GARDEN, GATE, KITCHEN, ROUTES, SPOTS, TURNS};
use super::frames::Scene;
use super::low;
use super::place::place;
use super::walks::{self, Route};
use crate::i18n::{self, Lang};
use crate::sitemap::{CameraAnalysis, SitemapEffect, SitemapMsg, build_site, regrid, update};
use crate::state::{AppState, Effect, Msg};
use crate::ui::grid::GridMemory;
use crate::ui::sitemap_view::ViewState;
#[cfg(feature = "map-shots")]
use crate::ui::sitemap_view::camera_number::{Fact, NumberEdit};

/// What the harness hands to the Map screen for one frame.
pub(super) struct Shot {
    pub state: AppState,
    pub view: ViewState,
    /// Holds the story hub, which the prediction frames feed.
    pub grid: GridMemory,
}

fn dev(n: usize) -> DeviceId {
    DeviceId::new(format!("synthetic-cam-{n}"))
}

fn key(n: usize) -> CameraKey {
    CameraKey(dev(n).as_str().to_owned())
}

/// The app state for `scene` in `lang`, and the view's scratch state.
pub(super) fn shot(scene: Scene, lang: Lang) -> Shot {
    i18n::set_lang(lang);
    let mut state = cameras(lang);
    let mut view = ViewState::default();
    let mut grid = GridMemory::default();
    match scene {
        Scene::Empty => {}
        Scene::Scanning => {
            start_build(&mut state);
            for n in 0..3 {
                analysed(&mut state, n);
            }
        }
        Scene::ScanningPtz => {
            built(&mut state, lang, |_| {});
            super::sweep::start(&mut state, dev(GATE));
        }
        Scene::Placed => {
            built(&mut state, lang, |_| {});
            view.selected = Some(view_of(&state, GATE));
        }
        Scene::Predict | Scene::PredictOff | Scene::TrackingOff => {
            built(&mut state, lang, |_| {});
            state.settings.detection.enabled = true;
            state.settings.detection.story_tracking = true;
            state.settings.map.prediction = scene != Scene::PredictOff;
            state.settings.learned_file = own_learned_file();
            walks::know_poses(&mut state);
            let routes = ROUTES.map(|(n, walks)| Route { to: dev(n), walks });
            let hub = grid.detect.story();
            walks::walk(hub, &state, &dev(GATE), &routes, &dev(GARDEN));
            state.settings.detection.story_tracking = scene != Scene::TrackingOff;
            view.selected = Some(view_of(&state, GATE));
        }
        Scene::Blind => built(&mut state, lang, |site| add_blind_spots(site, lang)),
        Scene::Correct => {
            built(&mut state, lang, kitchen_guessed_outside);
            view.selected = Some(view_of(&state, KITCHEN));
            view.correct.open(key(KITCHEN), Mount::Indoor, None);
        }
        Scene::CorrectDone => {
            built(&mut state, lang, kitchen_guessed_outside);
            let (camera, mount) = (key(KITCHEN), Mount::Indoor);
            sitemap(&mut state, SitemapMsg::SetMountFact { camera, mount });
            view.selected = Some(view_of(&state, KITCHEN));
            view.correct
                .arm(key(KITCHEN), Mount::Indoor, Mount::Unknown);
        }
        Scene::ScanFailed => {
            built(&mut state, lang, |_| {});
            sitemap(&mut state, SitemapMsg::StartBuild);
            sitemap(&mut state, SitemapMsg::Failed("demo".into()));
            view.selected = Some(view_of(&state, GATE));
        }
        Scene::ScanFailedNoMap => {
            start_build(&mut state);
            sitemap(&mut state, SitemapMsg::Failed("demo".into()));
        }
        Scene::LowConfidence => {
            built(&mut state, lang, low::rough);
            view.selected = Some(view_of(&state, GARDEN));
        }
        Scene::LowConfidenceTray => {
            built(&mut state, lang, low::unlinked);
            view.selected = Some(view_of(&state, GARDEN));
        }
        #[cfg(feature = "map-shots")]
        Scene::NumberEdit | Scene::NumberError => {
            built(&mut state, lang, |_| {});
            let selected = view_of(&state, GATE);
            let value = state.sitemap.site.as_ref().expect("a map").cameras[&selected]
                .hfov_deg
                .value;
            view.number_edit = Some(NumberEdit::new(
                selected.clone(),
                Fact::FieldOfView,
                value,
                egui::Id::unique("map-shot-change-field-of-view"),
            ));
            if scene == Scene::NumberError {
                let editor = view.number_edit.as_mut().expect("the number editor");
                editor.text = "abc".to_owned();
                editor.invalid = true;
            }
            view.selected = Some(selected);
        }
    }
    Shot { state, view, grid }
}

/// A learned file no other shot has: the hub saves its counts when a shot is dropped, and the next
/// shot on the same test thread would start from them.
fn own_learned_file() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    crate::test_home::root().join(format!("learned-{n}.json"))
}

/// A state with the demo cameras and no map.
fn cameras(lang: Lang) -> AppState {
    let dir = crate::test_home::data_dir();
    let mut cfg = Config::default();
    for (n, cam) in CAMS.iter().enumerate() {
        cfg.camera.push(CameraConfig::new(
            dev(n),
            pick(lang, cam.vi, cam.en).to_owned(),
            ProviderId::lan(),
            PresetKey::new("generic"),
            format!("192.0.2.{}", 10 + n),
        ));
    }
    let mut state = AppState::new(&dir, &cfg, Layout::default());
    state.sitemap.ptz_caps = TURNS.map(|(n, _)| (dev(n), low::turning())).into();
    state
}

fn pick(lang: Lang, vi: &'static str, en: &'static str) -> &'static str {
    match lang {
        Lang::Vi => vi,
        Lang::En => en,
    }
}

fn sitemap(state: &mut AppState, m: SitemapMsg) -> Vec<SitemapEffect> {
    update(state, m)
        .into_iter()
        .filter_map(|e| match e {
            Effect::Sitemap(e) => Some(e),
            _ => None,
        })
        .collect()
}

/// Starts a build and grabs a still from every camera.
fn start_build(state: &mut AppState) {
    sitemap(state, SitemapMsg::StartBuild);
    for n in 0..CAMS.len() {
        let (cam, frames) = (key(n), Frames::Day);
        sitemap(state, SitemapMsg::Grabbed { cam, frames });
    }
}

fn analysed(state: &mut AppState, n: usize) -> Vec<SitemapEffect> {
    let (cam, analysis) = (key(n), Some(Box::new(CameraAnalysis::unmeasured(key(n)))));
    sitemap(state, SitemapMsg::Analysed { cam, analysis })
}

/// Runs a whole build, places the cameras as the demo site has them with the build sure of
/// which side of the house each is on, lets `adjust` change the site, hands it to the app as the
/// solver would, and adds the areas.
fn built(state: &mut AppState, lang: Lang, adjust: impl FnOnce(&mut SiteFile)) {
    start_build(state);
    let mut last = Vec::new();
    for n in 0..CAMS.len() {
        last = analysed(state, n);
    }
    let Some(SitemapEffect::Solve {
        analyses, previous, ..
    }) = last.into_iter().next()
    else {
        panic!("the build did not ask the solver");
    };
    let mut site = build_site(&analyses, previous.as_deref(), 1, false).expect("a demo site");
    site.scale.cov = 0.04;
    for (n, cam) in CAMS.iter().enumerate() {
        for (_, pose) in views_of(&mut site, n) {
            place(pose, cam);
        }
    }
    regrid(&mut site);
    let spatial = site.spatial.get_or_insert_with(Spatial::default);
    for (n, cam) in CAMS.iter().enumerate() {
        let mount = if cam.indoor {
            Mount::Indoor
        } else {
            Mount::Outdoor
        };
        spatial.mounts.insert(key(n), guess(cam.at, cam.yaw, mount));
    }
    for (n, span) in TURNS {
        let range = PanReach::from_scan(-span / 2.0, span / 2.0, 1.0, false).expect("a range");
        site.reach.insert(key(n), range);
    }
    adjust(&mut site);
    sitemap(state, SitemapMsg::Solved(Box::new(site)));
    for (vi, en, cams) in AREAS {
        let name = pick(lang, vi, en).to_owned();
        let cameras = cams.iter().map(|&n| dev(n)).collect();
        crate::state::update(state, Msg::AcceptAreaSuggestion { name, cameras });
    }
}

pub(super) fn views_of(
    site: &mut SiteFile,
    n: usize,
) -> impl Iterator<Item = (&ViewKey, &mut CameraPose)> {
    let cam = key(n);
    site.cameras
        .iter_mut()
        .filter(move |(v, _)| v.camera == cam)
}

pub(super) fn view_of(state: &AppState, n: usize) -> ViewKey {
    let site = state.sitemap.site.as_ref().expect("a built map");
    site.cameras
        .keys()
        .find(|v| v.camera == key(n))
        .cloned()
        .expect("the camera on the map")
}

/// The build's guess that a camera at `at` facing `yaw_deg` is mounted `mount`, sure enough for a
/// Fair label.
fn guess(at: [f32; 2], yaw_deg: f32, mount: Mount) -> MountEstimate {
    let est = |value| Estimate {
        value,
        cov: 0.04,
        source: Source::Default,
    };
    MountEstimate {
        height_m: est(2.6),
        tilt_deg: est(30.0),
        mount,
        confidence: 0.8,
        basis: PoseBasis { xy: at, yaw_deg },
        extra: serde_json::Map::new(),
    }
}

/// The build got the Kitchen camera wrong: it guesses outside, for the owner to correct.
fn kitchen_guessed_outside(site: &mut SiteFile) {
    let spatial = site.spatial.as_mut().expect("the guesses set");
    let cam = &CAMS[KITCHEN];
    spatial
        .mounts
        .insert(key(KITCHEN), guess(cam.at, cam.yaw, Mount::Outdoor));
}

/// Adds the owner's spots after the ones the build found, with keys of their own.
fn add_blind_spots(site: &mut SiteFile, lang: Lang) {
    let first = site.blind_spots.iter().map(|e| e.key).max().unwrap_or(0);
    for (i, spot) in SPOTS.iter().enumerate() {
        let ((x0, y0), w, h) = (spot.cell, spot.w, spot.h);
        let cells: Vec<(i32, i32)> = (x0..x0 + w)
            .flat_map(|x| (y0..y0 + h).map(move |y| (x, y)))
            .collect();
        let area_m2 = cells.len() as f32 * CELL_M * CELL_M;
        let centre = |lo: i32, n: i32| (lo as f32 + n as f32 / 2.0) * CELL_M;
        let key = first + u32::try_from(i + 1).expect("a few spots");
        site.blind_spots.push(BlindSpotEntry {
            key,
            name: Some(pick(lang, spot.vi, spot.en).to_owned()),
            spot: BlindSpot {
                id: key,
                cells,
                centroid_m: [centre(x0, w), centre(y0, h)],
                area_m2,
            },
            extra: serde_json::Map::new(),
        });
    }
}
