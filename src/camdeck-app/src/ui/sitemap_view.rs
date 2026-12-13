//! The built map on the Map screen (ADR-0070): the cameras, the blind spots and the live stories
//! on the ground plane, with the Build-map flow, the one question card and the owner's edit tools
//! (ADR-0064, spec §7).
//!
//! The view only reads the app state and returns messages; it keeps its scratch state (what is
//! selected, what is being typed, a drag in progress) in [`ViewState`]. It draws only when the
//! owner looks at it and asks for a new frame only while a build runs or a live story ages, so an
//! idle map costs nothing.
//!
//! - `words` has the sentences and the confidence words (never a bare number or a percentage);
//! - `canvas` maps metres to pixels and paints the ground, the cones and the stories;
//! - `markers` has the cameras and the blind spots you can focus, click and drag;
//! - `panels` has the empty, building and failed states and the side panel;
//! - `sweep` has the "Sweep PTZ cameras first" option, its progress and the pan ranges it found;
//! - `measure` has "Measure turning range", its question, its progress and its result;
//! - `edit` has the text fields that change a camera or name a blind spot;
//! - `facing` has the "which way does it look?" card and the heading field, `turn` the arrow on
//!   the map that answers it, and `bearing` the maths they share;
//! - `iso` has the Flat / 3D toggle and the 3D view of the walls, buildings and camera heights.

use std::collections::HashMap;
use std::time::Duration;

use eframe::egui;

use camdeck_sitemap::build::BuildState;
use camdeck_sitemap::{CameraKey, ViewKey};

use crate::state::{AppState, Msg};
use crate::story::site::Site;
use crate::ui::theme::space;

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
mod result;
mod sweep;
mod turn;
mod words;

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
    /// Whether the question card is showing its "It's ___ m" field.
    typing_value: bool,
    /// The "It's ___ m" field was just opened and should take focus.
    focus_value: bool,
    /// What was typed in that field.
    value: String,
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
    /// The heading being turned for the open "which way does it look?" question.
    heading: Option<bearing::Draft>,
    /// The camera pictures that question shows.
    stills: facing::StillCache,
    /// The PTZ cameras "Sweep PTZ cameras first" could scan now.
    offer: sweep::Offer,
    /// The PTZ cameras "Measure turning range" offers, in list order.
    ptz: Vec<camdeck_core::ids::DeviceId>,
    /// The measure question was just opened and its Cancel should take focus.
    measure_focus: bool,
    /// "Sweep PTZ cameras first" is ticked. Remembered while the app runs, never saved.
    sweep_first: bool,
    /// The zone the owner picked on the map, with its rename draft.
    pub(crate) zone: Option<crate::ui::map::zone_bar::ZoneEdit>,
    /// The Flat / 3D toggle and the cached 3D scene.
    iso: iso::IsoState,
}

/// Tells the view which PTZ cameras "Sweep PTZ cameras first" could scan; call once a frame
/// before [`prebuild`] or [`show`].
pub fn offer_sweep(mem: &mut ViewState, state: &AppState, tiles: &dyn crate::ui::TileSource) {
    mem.offer = sweep::offer(state, tiles);
    mem.ptz = measure::ptz_cameras(state, tiles);
}

/// The top of the Map screen before any map is built: the "Build map from cameras" banner, or
/// the failure banner and the result of the last try.
pub fn prebuild(ui: &mut egui::Ui, state: &AppState, mem: &mut ViewState) -> Vec<Msg> {
    let mut msgs = Vec::new();
    if state.sitemap.sweep.is_active() {
        sweep::progress(ui, state, &mut msgs);
        ui.ctx().request_repaint_after(BUILD_REPAINT);
    } else if matches!(state.sitemap.build.state(), BuildState::Failed(_)) {
        panels::failed(ui, true, mem, state, &mut msgs);
        result::show(ui, state, &mut msgs);
    } else {
        let has_cameras = !state.canonical_cameras().is_empty();
        panels::empty(ui, has_cameras, mem, state, &mut msgs);
    }
    msgs
}

/// The built map: the build in progress, or the map with its zones and its side panel (with no
/// map yet it falls back to [`prebuild`]).
pub fn show(ui: &mut egui::Ui, state: &AppState, mem: &mut ViewState, stories: &Site) -> Vec<Msg> {
    let mut msgs = Vec::new();
    if facing::open(state).is_none() {
        mem.heading = None;
    }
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
        panels::failed(ui, false, mem, state, &mut msgs);
    }
    if !stories.stories.is_empty() {
        ui.ctx().request_repaint_after(STORY_REPAINT);
    }
    let names = names(state);
    let (zones, unplaced) = crate::sitemap::zones::zones(state, site);
    let facings = crate::sitemap::facings(&state.sitemap);
    let cx = markers::Ctx {
        state,
        site,
        names: &names,
        zones: &zones,
        unplaced: &unplaced,
        facings: &facings,
    };
    let avail = ui.available_rect_before_wrap();
    let side_w = (avail.width() * SIDE_SHARE).min(SIDE_MAX_W);
    let (canvas_rect, side_rect) = split(avail, side_w);
    ui.scope_builder(egui::UiBuilder::new().max_rect(canvas_rect), |ui| {
        // The heading question turns its arrow on the flat map, so the map stays flat (and the
        // toggle hidden) while that question is open.
        let turning = facing::open(state).is_some();
        if !turning {
            iso::toggle(ui, &mut mem.iso);
        }
        if mem.iso.on && !turning {
            msgs.extend(iso::canvas(ui, &cx, mem));
        } else {
            msgs.extend(markers::canvas(ui, &cx, mem, stories));
        }
    });
    ui.scope_builder(egui::UiBuilder::new().max_rect(side_rect), |ui| {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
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
