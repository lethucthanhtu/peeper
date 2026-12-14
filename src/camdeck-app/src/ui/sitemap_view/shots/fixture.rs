//! The demo site the shots draw: five invented cameras on documentation addresses, never a real
//! camera, a real config or the owner's data. Every state goes through the app's own messages,
//! as in the view tests, and only the solved poses are then set by hand.

use std::path::Path;

use camdeck_config::model::{CameraConfig, Config, Layout};
use camdeck_config::paths::DataDir;
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
use camdeck_geo::grid::{BlindSpot, CELL_M};
use camdeck_geo::{Method, Source};
use camdeck_sitemap::build::Frames;
use camdeck_sitemap::model::{BlindSpotEntry, SiteFile};
use camdeck_sitemap::pose::CameraPose;
use camdeck_sitemap::{CameraKey, ViewKey};

use super::frames::Scene;
use crate::i18n::{self, Lang};
use crate::sitemap::{CameraAnalysis, SitemapEffect, SitemapMsg, build_site, update};
use crate::state::{AppState, Effect, Msg};
use crate::ui::sitemap_view::ViewState;

/// One demo camera: its names and where it stands, metres from the Gate camera.
struct Cam {
    vi: &'static str,
    en: &'static str,
    at: [f32; 2],
    yaw: f32,
}

const GATE: usize = 0;

const CAMS: [Cam; 5] = [
    Cam {
        vi: "Cam Cổng",
        en: "Gate cam",
        at: [0.0, 0.0],
        yaw: 0.0,
    },
    Cam {
        vi: "Cam Sân",
        en: "Yard cam",
        at: [10.0, 8.0],
        yaw: 300.0,
    },
    Cam {
        vi: "Cam Vườn",
        en: "Garden cam",
        at: [-8.0, 14.0],
        yaw: 120.0,
    },
    Cam {
        vi: "Cam Hông",
        en: "Side cam",
        at: [12.0, -4.0],
        yaw: 270.0,
    },
    Cam {
        vi: "Cam Hiên",
        en: "Porch",
        at: [2.0, 18.0],
        yaw: 180.0,
    },
];

/// The areas: Vietnamese name, English name, cameras.
const AREAS: [(&str, &str, &[usize]); 4] = [
    ("Lối vào", "Entrance", &[0]),
    ("Sân trước", "Front yard", &[1, 3]),
    ("Hiên", "Porch", &[4]),
    ("Vườn", "Garden", &[2]),
];

/// The blind spots, unnamed so the app names them: first cell, width and depth in cells.
/// 224 m², 19 m² and 4 m².
const SPOTS: [((i32, i32), i32, i32); 3] =
    [((52, 40), 64, 56), ((-60, 72), 16, 19), ((20, 84), 8, 8)];

/// What the harness hands to the Map screen for one frame.
pub(super) struct Shot {
    pub state: AppState,
    pub view: ViewState,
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
    match scene {
        Scene::Empty => {}
        Scene::Scanning => {
            start_build(&mut state);
            for n in 0..3 {
                analysed(&mut state, n);
            }
        }
        Scene::Placed => built(&mut state, lang, |_| {}),
        Scene::Blind => built(&mut state, lang, add_blind_spots),
        Scene::Correct => {
            built(&mut state, lang, |_| {});
            view.selected = Some(gate_view(&state));
        }
        Scene::CorrectDone => built(&mut state, lang, |site| {
            for (_, pose) in views_of(site, GATE) {
                pose.xy.source = Source::OwnerSet;
            }
        }),
        Scene::ScanFailed => {
            built(&mut state, lang, |_| {});
            sitemap(&mut state, SitemapMsg::StartBuild);
            sitemap(&mut state, SitemapMsg::Failed("demo".into()));
        }
        Scene::LowConfidence => built(&mut state, lang, |site| {
            site.scale.cov = 0.25;
            for n in [2, 4] {
                for (_, pose) in views_of(site, n) {
                    pose.xy.source = Source::Default;
                }
            }
        }),
    }
    Shot { state, view }
}

/// A state with the five demo cameras and no map.
fn cameras(lang: Lang) -> AppState {
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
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
    AppState::new(&dir, &cfg, Layout::default())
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
        let frames = Frames::Day;
        sitemap(
            state,
            SitemapMsg::Grabbed {
                cam: key(n),
                frames,
            },
        );
    }
}

fn analysed(state: &mut AppState, n: usize) -> Vec<SitemapEffect> {
    let analysis = Some(Box::new(CameraAnalysis::unmeasured(key(n))));
    sitemap(
        state,
        SitemapMsg::Analysed {
            cam: key(n),
            analysis,
        },
    )
}

/// Runs a whole build, places the cameras as the demo site has them, lets `adjust` change the
/// site, hands it to the app as the solver would, and adds the areas.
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
    site.scale.cov = 0.0025;
    for (n, cam) in CAMS.iter().enumerate() {
        for (_, pose) in views_of(&mut site, n) {
            pose.xy.value = cam.at;
            pose.yaw_deg.value = cam.yaw;
            if n != GATE {
                // Sure to within about a metre: a Fair badge, as the view tests use.
                pose.xy.source = Source::Auto(Method::Transit);
                pose.xy.cov = [[0.09, 0.0], [0.0, 0.09]];
            }
        }
    }
    adjust(&mut site);
    sitemap(state, SitemapMsg::Solved(Box::new(site)));
    for (vi, en, cams) in AREAS {
        let name = pick(lang, vi, en).to_owned();
        let cameras = cams.iter().map(|&n| dev(n)).collect();
        crate::state::update(state, Msg::AcceptAreaSuggestion { name, cameras });
    }
}

fn views_of(site: &mut SiteFile, n: usize) -> impl Iterator<Item = (&ViewKey, &mut CameraPose)> {
    let cam = key(n);
    site.cameras
        .iter_mut()
        .filter(move |(v, _)| v.camera == cam)
}

fn gate_view(state: &AppState) -> ViewKey {
    let site = state.sitemap.site.as_ref().expect("a built map");
    site.cameras
        .keys()
        .find(|v| v.camera == key(GATE))
        .cloned()
        .expect("the Gate camera on the map")
}

fn add_blind_spots(site: &mut SiteFile) {
    for (i, ((x0, y0), w, h)) in SPOTS.into_iter().enumerate() {
        let cells: Vec<(i32, i32)> = (x0..x0 + w)
            .flat_map(|x| (y0..y0 + h).map(move |y| (x, y)))
            .collect();
        let area_m2 = cells.len() as f32 * CELL_M * CELL_M;
        let centre = |lo: i32, n: i32| (lo as f32 + n as f32 / 2.0) * CELL_M;
        let key = u32::try_from(i + 1).expect("a few spots");
        site.blind_spots.push(BlindSpotEntry {
            key,
            name: None,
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
