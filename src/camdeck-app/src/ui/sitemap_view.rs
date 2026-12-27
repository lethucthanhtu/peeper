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
//! - `turn_range` has the wedge of how far a PTZ camera can turn;
//! - `place` lets the owner put a camera from the tray on the map by hand;
//! - `panels` has the empty, building and failed states and the side panel;
//! - `auto_scan` tells the app that the screen is open, which starts the PTZ scans that are due;
//! - `sweep` has the progress of a running PTZ sweep and the pan ranges it found;
//! - `measure` has "Measure turning range", its question, its progress and its result;
//! - `edit` has the text fields that change a camera or name a blind spot;
//! - `facing` has the heading field and its compass words, and `bearing` the maths of a heading;
//! - `iso` has the inside-or-outside guess of each camera, read from the map as shown.

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use eframe::egui;

use camdeck_sitemap::build::BuildState;
use camdeck_sitemap::{CameraKey, ViewKey};

use camdeck_media::session::StateKind;

use crate::sitemap::SitemapMsg;
use crate::state::{AppState, Msg};
use crate::story::site::Site;

pub(crate) mod auto_scan;
mod badge;
mod bearing;
mod camera_number;
mod canvas;
mod edit;
mod facing;
mod iso;
mod mark;
mod markers;
mod measure;
mod pane_canvas;
mod pane_side;
mod panels;
mod place;
mod place_label;
mod prediction;
pub(crate) use prediction::ChipKey;
pub(crate) use prediction::drawn_at as prediction_drawn_at;
pub(crate) use prediction::off_canvas as prediction_off_canvas;
pub(crate) use prediction::switch as prediction_switch;
pub(crate) mod result;
pub(crate) mod sweep;
mod tray;
mod turn_range;
mod words;

pub(crate) use pane_side::placed_line;

#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;

/// How often the "building" view redraws, so its progress line follows the build.
const BUILD_REPAINT: Duration = Duration::from_millis(500);
/// How often a map with live stories redraws, so "expected" and "overdue" follow the clock.
const STORY_REPAINT: Duration = Duration::from_secs(1);

/// What the site map view remembers between frames.
#[derive(Debug, Default)]
pub struct ViewState {
    /// The camera view whose editor is open.
    selected: Option<ViewKey>,
    /// The one field-of-view or reach correction open in the camera card.
    number_edit: Option<camera_number::NumberEdit>,
    /// A camera being dragged and where it would land (metres).
    drag: Option<(ViewKey, [f32; 2])>,
    /// The blind spot the owner clicked on the map.
    spot: Option<u32>,
    /// The camera the owner picked in the known-distance editor.
    dist_to: Option<CameraKey>,
    /// What is typed in the distance field.
    dist: String,
    /// Blind-spot names being typed, by blind-spot key.
    names: HashMap<u32, String>,
    /// The PTZ cameras "Measure turning range" offers, in list order.
    ptz: Vec<camdeck_core::ids::DeviceId>,
    /// What the app was last told about the PTZ cameras.
    told: auto_scan::Told,
    /// The camera being swept turns through its vendor's cloud.
    swept_by_cloud: bool,
    /// The measure question was just opened and its Cancel should take focus.
    measure_focus: bool,
    /// The live cameras when the build last started by itself. It starts by itself again only
    /// when a camera goes live that is not in this set, never after a Cancel with the same set.
    auto_seen: Option<BTreeSet<CameraKey>>,
    /// The camera marker that should take the keyboard focus on the next frame.
    focus_camera: Option<ViewKey>,
    /// The camera being placed by hand, while that mode is on.
    placing: Option<place::Place>,
    /// The zone the owner picked on the map, with its rename draft.
    pub(crate) zone: Option<crate::ui::map::zone_bar::ZoneEdit>,
    /// The cached map the inside-or-outside guess reads.
    iso: iso::IsoState,
    /// The inside-or-outside correction: its popover and its Undo toast.
    pub(crate) correct: crate::ui::map::view::popover::Correct,
    /// The prediction chips the canvas had no room for when it last drew.
    pub(crate) prediction_no_room: Vec<ChipKey>,
}

impl ViewState {
    fn end_number_edit(&mut self, ctx: &egui::Context) {
        if let Some(edit) = self.number_edit.take() {
            camera_number::close(ctx, None, edit.input);
        }
    }

    /// Ends every transient map edit. Nothing is saved or undone, including any camera number
    /// draft.
    pub(crate) fn stop_editing(&mut self, ctx: &egui::Context) {
        self.end_number_edit(ctx);
        crate::ui::map::placing(ctx, false);
        self.placing = None;
        self.drag = None;
        self.zone = None;
        self.correct = Default::default();
    }
}

/// Ends an editor when the Map is left, saving only a valid draft that is still editable.
pub(crate) fn leave(ctx: &egui::Context, state: &AppState, mem: &mut ViewState) -> Vec<Msg> {
    let Some(edit) = mem.number_edit.as_ref() else {
        return Vec::new();
    };
    let name = crate::sitemap::device_of(state, &edit.view.camera)
        .map(|id| state.display_name(&id))
        .unwrap_or_default();
    let can_save = if state.sitemap.editable() {
        state
            .sitemap
            .site
            .as_ref()
            .and_then(|site| {
                let pose = site.cameras.get(&edit.view)?;
                Some(
                    badge::linked(site, &edit.view.camera, pose)
                        && !(edit.fact == camera_number::Fact::Reach
                            && site.scale.label() == camdeck_geo::ConfidenceLabel::Low),
                )
            })
            .unwrap_or(false)
    } else {
        false
    };
    let saved = camera_number::save_on_leave(ctx, mem, &name, can_save);
    saved.map_or_else(Vec::new, |msg| vec![Msg::Sitemap(msg)])
}

/// The top of the Map screen before any map is built: the empty-state notes, or the failure
/// banner and the result of the last try. Starts the build by itself as soon as a camera is live,
/// and again when a new camera goes live (ADR-0078 §3).
pub fn prebuild(ui: &mut egui::Ui, state: &AppState, mem: &mut ViewState) -> Vec<Msg> {
    let mut msgs = Vec::new();
    auto_start(state, mem, &mut msgs);
    if state.sitemap.sweep.is_active() {
        sweep::progress(ui, state, mem, &mut msgs);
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
/// start (so a Cancel with the same cameras stays cancelled). It starts only the build;
/// the scans of PTZ cameras start from [`auto_scan::tell`].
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

/// [`show_with_prediction`] with the prediction of an empty story hub, for the tests of the rest
/// of the screen.
#[cfg(test)]
pub(crate) fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    mem: &mut ViewState,
    stories: &Site,
) -> Vec<Msg> {
    let prediction = state
        .sitemap
        .site
        .as_ref()
        .map(|site| {
            crate::story::Hub::default().prediction(state, std::time::Instant::now(), |camera| {
                badge::drawn_at(site, camera).is_some()
            })
        })
        .unwrap_or(crate::story::PredictionState::Off);
    show_with_prediction(ui, state, mem, stories, &prediction)
}

/// The built map with its zones and its side panel. While a scan or a build runs, the saved map
/// stays, for viewing only, beside the progress. With no map yet: the progress, or [`prebuild`].
pub(crate) fn show_with_prediction(
    ui: &mut egui::Ui,
    state: &AppState,
    mem: &mut ViewState,
    stories: &Site,
    prediction: &crate::story::PredictionState,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let kept = state.sitemap.site.is_some();
    if state
        .sitemap
        .site
        .as_ref()
        .is_none_or(|site| site.cameras.is_empty())
        && mem.number_edit.is_some()
    {
        mem.end_number_edit(ui.ctx());
    }
    if !kept && state.sitemap.sweep.is_active() {
        sweep::progress(ui, state, mem, &mut msgs);
        ui.ctx().request_repaint_after(BUILD_REPAINT);
        return msgs;
    }
    let build = state.sitemap.build.state();
    if !kept
        && matches!(
            build,
            BuildState::Capturing | BuildState::Analysing { .. } | BuildState::Draft
        )
    {
        panels::building(ui, build, &mut msgs);
        ui.ctx().request_repaint_after(BUILD_REPAINT);
        return msgs;
    }
    let Some(site) = state.sitemap.site.as_ref() else {
        if state.sitemap.read_only {
            panels::unreadable(ui);
            return msgs;
        }
        return prebuild(ui, state, mem);
    };
    if matches!(
        prediction,
        crate::story::PredictionState::On(model)
            if !model.paths.is_empty() || !model.stories.is_empty()
    ) {
        ui.ctx().request_repaint_after(Duration::from_secs(1));
    }
    let scanning = state.sitemap.is_scanning();
    if !state.sitemap.editable() && mem.number_edit.is_some() {
        mem.end_number_edit(ui.ctx());
    }
    if !scanning && matches!(build, BuildState::Failed(_)) {
        crate::ui::map::view::cards::failed::over_map(ui, state, &mut msgs);
    }
    if !stories.stories.is_empty() {
        ui.ctx().request_repaint_after(STORY_REPAINT);
    }
    let names = names(state);
    let (zones, unplaced) = crate::sitemap::zones::zones(state, site);
    let facings = crate::sitemap::facings(&state.sitemap);
    let places = iso::places(state, site, &mut mem.iso);
    let ptz = markers::ptz_keys(state);
    let cx = markers::Ctx {
        state,
        site,
        names: &names,
        zones: &zones,
        unplaced: &unplaced,
        facings: &facings,
        places: &places,
        ptz: &ptz,
    };
    // Both halves change `mem`, one after the other, inside one layout call.
    let mem = std::cell::RefCell::new(mem);
    let mut canvas_msgs = Vec::new();
    let mut side_msgs = Vec::new();
    crate::ui::map::view::cards::layout(
        ui,
        |ui| {
            let mem = &mut mem.borrow_mut();
            canvas_msgs = pane_canvas::show(ui, &cx, mem, stories, prediction);
            place::show(ui, &cx, mem, &mut canvas_msgs);
        },
        |ui| {
            let mem = &mut mem.borrow_mut();
            if scanning {
                crate::ui::map::view::cards::scanning::side(ui, state, mem, &mut side_msgs);
            } else {
                pane_side::show(ui, &cx, mem, stories, prediction, &mut side_msgs);
            }
        },
    );
    msgs.extend(canvas_msgs);
    msgs.extend(side_msgs);
    msgs
}

/// The display name of every camera on the map, by canonical key.
fn names(state: &AppState) -> HashMap<CameraKey, String> {
    state
        .canonical_cameras()
        .into_iter()
        .map(|id| (crate::sitemap::key_of(state, &id), state.display_name(&id)))
        .collect()
}
