//! The built map on the Map screen (ADR-0070): the cameras, the blind spots and the live stories
//! on the ground plane, the build that starts by itself and never asks anything (ADR-0078 §3),
//! and the owner's edit tools (ADR-0064, spec §7).
//!
//! The view only reads the app state and returns messages; it keeps its scratch state (what is
//! selected, what is being typed, a drag in progress) in [`ViewState`]. It draws only when the
//! owner looks at it and asks for a new frame only while a build runs or a live story ages, so an
//! idle map costs nothing.
//!
//! - `words` has the sentences and the confidence words (never a bare number or a percentage);
//! - `canvas` maps metres to pixels and paints the ground, the cones and the stories;
//! - `markers` has the cameras and the blind spots you can focus, click and drag;
//! - `badge` grades where each camera stands (Good, Fair, Low) and `place_label` names it with
//!   inside or outside; `tray` lists the cameras that are not on the map yet;
//! - `panels` has the empty, building and failed states and the side panel;
//! - `sweep` has the progress of a running PTZ sweep and the pan ranges it found;
//! - `measure` has "Measure turning range", its question, its progress and its result;
//! - `edit` has the text fields that change a camera or name a blind spot;
//! - `facing` has the heading field and its compass words, and `bearing` the maths of a heading;
//! - `iso` has the Flat / 3D toggle and the 3D view of the walls, buildings and camera heights.

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use eframe::egui;

use camdeck_sitemap::build::BuildState;
use camdeck_sitemap::{CameraKey, ViewKey};

use camdeck_media::session::StateKind;

use crate::sitemap::SitemapMsg;
use crate::state::{AppState, Msg};
use crate::story::site::Site;
use crate::ui::theme::space;

mod badge;
mod bearing;
mod build3d;
mod canvas;
mod edit;
mod facing;
mod iso;
mod mark;
mod markers;
mod measure;
mod panels;
mod place_label;
pub(crate) mod result;
mod sweep;
mod tray;
mod words;

#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;

/// How often the "building" view redraws, so its progress line follows the build.
const BUILD_REPAINT: Duration = Duration::from_millis(500);
/// How often a map with live stories redraws, so "expected" and "overdue" follow the clock.
const STORY_REPAINT: Duration = Duration::from_secs(1);
/// The widest the side panel gets, pixels.
const SIDE_MAX_W: f32 = 300.0;
/// The side panel never takes more than this share of the width.
const SIDE_SHARE: f32 = 0.4;

/// What the site map view remembers between frames.
#[derive(Debug, Default)]
pub struct ViewState {
    /// The camera view whose editor is open.
    selected: Option<ViewKey>,
    /// A camera being dragged and where it would land (metres).
    drag: Option<(ViewKey, [f32; 2])>,
    /// The blind spot the owner clicked on the map.
    spot: Option<u32>,
    /// What is typed in the height field of the open camera.
    height: String,
    /// What is typed in the heading field of the open camera.
    yaw: String,
    /// The camera the owner picked in the known-distance editor.
    dist_to: Option<CameraKey>,
    /// What is typed in the distance field.
    dist: String,
    /// Blind-spot names being typed, by blind-spot key.
    names: HashMap<u32, String>,
    /// The PTZ cameras "Measure turning range" offers, in list order.
    ptz: Vec<camdeck_core::ids::DeviceId>,
    /// The measure question was just opened and its Cancel should take focus.
    measure_focus: bool,
    /// The live cameras when the build last started by itself. It starts by itself again only
    /// when a camera goes live that is not in this set, never after a Cancel with the same set.
    auto_seen: Option<BTreeSet<CameraKey>>,
    /// The camera marker that should take the keyboard focus on the next frame.
    focus_camera: Option<ViewKey>,
    /// The zone the owner picked on the map, with its rename draft.
    pub(crate) zone: Option<crate::ui::map::zone_bar::ZoneEdit>,
    /// The Flat / 3D toggle and the cached 3D scene.
    iso: iso::IsoState,
}

/// Tells the view which PTZ cameras "Measure turning range" could measure; call once a frame
/// before [`prebuild`] or [`show`].
pub fn track_ptz_cameras(mem: &mut ViewState, state: &AppState, tiles: &dyn crate::ui::TileSource) {
    mem.ptz = measure::ptz_cameras(state, tiles);
}

/// The top of the Map screen before any map is built: the empty-state notes, or the failure
/// banner and the result of the last try. Starts the build by itself as soon as a camera is live,
/// and again when a new camera goes live (ADR-0078 §3).
pub fn prebuild(ui: &mut egui::Ui, state: &AppState, mem: &mut ViewState) -> Vec<Msg> {
    let mut msgs = Vec::new();
    auto_start(state, mem, &mut msgs);
    if state.sitemap.sweep.is_active() {
        sweep::progress(ui, state, &mut msgs);
        ui.ctx().request_repaint_after(BUILD_REPAINT);
    } else if matches!(state.sitemap.build.state(), BuildState::Failed(_)) {
        panels::failed(ui, true, &mut msgs);
        result::show(ui, state, &mut msgs);
    } else {
        let has_cameras = !state.canonical_cameras().is_empty();
        panels::empty(ui, has_cameras);
    }
    msgs
}

/// Sends an automatic [`SitemapMsg::StartBuild`]: only with no map, an idle build, a writable
/// file and a live camera, and only when a camera is live that was not live at the last automatic
/// start (so a Cancel with the same cameras stays cancelled). It never sends a sweep or a scan,
/// so it never moves a PTZ camera.
pub(crate) fn auto_start(state: &AppState, mem: &mut ViewState, msgs: &mut Vec<Msg>) {
    let sm = &state.sitemap;
    if sm.site.is_some()
        || sm.read_only
        || sm.sweep.is_active()
        || !matches!(sm.build.state(), BuildState::Idle)
    {
        return;
    }
    let live = live_cameras(state);
    let new = match &mem.auto_seen {
        Some(seen) => !live.is_subset(seen),
        None => !live.is_empty(),
    };
    if !new {
        return;
    }
    mem.auto_seen = Some(live);
    msgs.push(Msg::Sitemap(SitemapMsg::StartBuild));
}

/// The configured cameras (by canonical key, so twins count once) that stream live. A tile with
/// no state yet (the app just started) does not count, so the build waits for the streams instead
/// of grabbing from none.
fn live_cameras(state: &AppState) -> BTreeSet<CameraKey> {
    state
        .cameras
        .iter()
        .filter(|c| {
            state
                .tiles
                .get(&c.id)
                .is_some_and(|t| t.state == StateKind::Live)
        })
        .map(|c| crate::sitemap::key_of(state, &c.id))
        .collect()
}

/// The built map: the build in progress, or the map with its zones and its side panel (with no
/// map yet it falls back to [`prebuild`]).
pub fn show(ui: &mut egui::Ui, state: &AppState, mem: &mut ViewState, stories: &Site) -> Vec<Msg> {
    let mut msgs = Vec::new();
    if state.sitemap.sweep.is_active() {
        sweep::progress(ui, state, &mut msgs);
        ui.ctx().request_repaint_after(BUILD_REPAINT);
        return msgs;
    }
    let build = state.sitemap.build.state();
    if matches!(
        build,
        BuildState::Capturing | BuildState::Analysing { .. } | BuildState::Draft
    ) {
        panels::building(ui, build, &mut msgs);
        ui.ctx().request_repaint_after(BUILD_REPAINT);
        return msgs;
    }
    let failed = matches!(build, BuildState::Failed(_));
    let Some(site) = state.sitemap.site.as_ref() else {
        if state.sitemap.read_only {
            panels::unreadable(ui);
            return msgs;
        }
        return prebuild(ui, state, mem);
    };
    if failed {
        panels::failed(ui, false, &mut msgs);
    }
    if !stories.stories.is_empty() {
        ui.ctx().request_repaint_after(STORY_REPAINT);
    }
    let names = names(state);
    let (zones, unplaced) = crate::sitemap::zones::zones(state, site);
    let facings = crate::sitemap::facings(&state.sitemap);
    let places = iso::places(state, site, &mut mem.iso);
    let cx = markers::Ctx {
        state,
        site,
        names: &names,
        zones: &zones,
        unplaced: &unplaced,
        facings: &facings,
        places: &places,
    };
    let avail = ui.available_rect_before_wrap();
    let side_w = (avail.width() * SIDE_SHARE).min(SIDE_MAX_W);
    let (canvas_rect, side_rect) = split(avail, side_w);
    ui.scope_builder(egui::UiBuilder::new().max_rect(canvas_rect), |ui| {
        iso::toggle(ui, &mut mem.iso);
        if mem.iso.on {
            iso::canvas(ui, &cx, mem);
        } else {
            msgs.extend(markers::canvas(ui, &cx, mem, stories));
        }
    });
    ui.scope_builder(egui::UiBuilder::new().max_rect(side_rect), |ui| {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                tray::show(ui, &cx, mem);
                panels::side(ui, &cx, mem, stories, &mut msgs);
            });
    });
    msgs
}

/// Cuts `rect` into the canvas on the left and a side panel `side_w` wide on the right.
fn split(rect: egui::Rect, side_w: f32) -> (egui::Rect, egui::Rect) {
    let gap = space::MD;
    let mut canvas = rect;
    canvas.max.x = (rect.max.x - side_w - gap).max(rect.min.x);
    let mut side = rect;
    side.min.x = rect.max.x - side_w;
    (canvas, side)
}

/// The display name of every camera on the map, by canonical key.
fn names(state: &AppState) -> HashMap<CameraKey, String> {
    state
        .canonical_cameras()
        .into_iter()
        .map(|id| (crate::sitemap::key_of(state, &id), state.display_name(&id)))
        .collect()
}
