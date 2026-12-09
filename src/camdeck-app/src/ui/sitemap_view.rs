//! The site map tab: the cameras, the blind spots and the live stories on the ground plane, with
//! the Build-map flow, the one question card and the owner's edit tools (ADR-0064, spec §7).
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
//! - `edit` has the text fields that change a camera or name a blind spot;
//! - `facing` has the "which way does it look?" card and the heading field, `turn` the arrow on
//!   the map that answers it, and `bearing` the maths they share.

use std::collections::HashMap;
use std::time::Duration;

use eframe::egui;

use camdeck_sitemap::build::BuildState;
use camdeck_sitemap::{CameraKey, ViewKey};

use crate::i18n::{self, Key};
use crate::sitemap::{Mode, SitemapMsg};
use crate::state::{AppState, Msg};
use crate::story::site::Site;
use crate::ui::detect_overlay::DetectUi;
use crate::ui::theme::{self, space};

mod bearing;
mod canvas;
mod edit;
mod facing;
mod markers;
mod panels;
mod result;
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
}

/// The `[Areas] [Site map]` tab bar and the tab that is on. `areas` draws the existing 2D map and
/// returns its messages; the site map tab ages the live stories and draws itself.
pub fn host(
    ui: &mut egui::Ui,
    state: &AppState,
    mem: &mut ViewState,
    detect: &mut DetectUi,
    areas: impl FnOnce(&mut egui::Ui) -> Vec<Msg>,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let mode = state.sitemap.mode;
    let tabs = [
        (Mode::Areas, None, i18n::t(Key::SettingsAreas)),
        (Mode::SiteMap, None, i18n::t(Key::SmTitle)),
    ];
    ui.add_space(space::SM);
    ui.horizontal(|ui| {
        ui.add_space(space::MD);
        if let Some(next) = theme::segmented_control_named(
            ui,
            "camdeck.sitemap.tabs",
            i18n::t(Key::SmTitle),
            Some(mode),
            &tabs,
        ) && next != mode
        {
            msgs.push(Msg::Sitemap(SitemapMsg::SetMode(next)));
        }
    });
    ui.add_space(space::SM);
    match mode {
        Mode::Areas => msgs.extend(areas(ui)),
        Mode::SiteMap => {
            let hub = detect.story();
            hub.tick(std::time::Instant::now());
            let stories = hub.site(|key| crate::story::site::camera_name(state, key));
            msgs.extend(show(ui, state, mem, &stories));
        }
    }
    msgs
}

/// The site map tab: the empty state, the build in progress, or the map with its side panel.
pub fn show(ui: &mut egui::Ui, state: &AppState, mem: &mut ViewState, stories: &Site) -> Vec<Msg> {
    let mut msgs = Vec::new();
    if facing::open(state).is_none() {
        mem.heading = None;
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
        } else if failed {
            panels::failed(ui, true, &mut msgs);
            result::show(ui, state, &mut msgs);
        } else {
            panels::empty(ui, !state.canonical_cameras().is_empty(), &mut msgs);
        }
        return msgs;
    };
    if failed {
        panels::failed(ui, false, &mut msgs);
    }
    if !stories.stories.is_empty() {
        ui.ctx().request_repaint_after(STORY_REPAINT);
    }
    let names = names(state);
    let cx = markers::Ctx {
        state,
        site,
        names: &names,
    };
    let avail = ui.available_rect_before_wrap();
    let side_w = (avail.width() * SIDE_SHARE).min(SIDE_MAX_W);
    let (canvas_rect, side_rect) = split(avail, side_w);
    ui.scope_builder(egui::UiBuilder::new().max_rect(canvas_rect), |ui| {
        msgs.extend(markers::canvas(ui, &cx, mem, stories));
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
