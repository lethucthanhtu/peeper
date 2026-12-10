//! The one Map screen (ADR-0070). Before a Build map it is the area sketch with a "Build map from
//! cameras" banner on top; once a map is built (or a build runs) it is the built map with each
//! area drawn as a named zone. The header, the new-area bar and the suggestions stay the same in
//! both, so the owner edits areas in one place.

use std::time::Instant;

use eframe::egui;

use camdeck_sitemap::build::BuildState;

use super::sketch::{self, Map2dState};
use super::zone_bar;
use crate::i18n::Key;
use crate::sitemap::zones;
use crate::state::{AppState, Msg};
use crate::ui::TileSource;
use crate::ui::grid::GridMemory;
use crate::ui::sitemap_view::{self, ViewState};
use crate::ui::story_card::text::fill;
use crate::ui::theme::space;

/// Whether the screen shows the built map: a map is saved, cannot be read, or is being built.
fn built(state: &AppState) -> bool {
    state.sitemap.site.is_some()
        || state.sitemap.read_only
        || matches!(
            state.sitemap.build.state(),
            BuildState::Capturing | BuildState::Analysing { .. } | BuildState::Draft
        )
}

/// Draws the Map screen and returns what the owner asked for. A camera opened from the map
/// becomes the selected tile.
pub fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    tiles: &dyn TileSource,
    sketch_mem: &mut Map2dState,
    site_mem: &mut ViewState,
    grid: &mut GridMemory,
) -> Vec<Msg> {
    let msgs = draw(ui, state, tiles, sketch_mem, site_mem, grid);
    let opened = msgs
        .iter()
        .rfind(|m| matches!(m, Msg::OpenCameraFromMap(_)));
    if let Some(Msg::OpenCameraFromMap(id)) = opened {
        grid.selected = Some(id.clone());
    }
    msgs
}

fn draw(
    ui: &mut egui::Ui,
    state: &AppState,
    tiles: &dyn TileSource,
    sketch_mem: &mut Map2dState,
    site_mem: &mut ViewState,
    grid: &mut GridMemory,
) -> Vec<Msg> {
    ui.add_space(space::SM);
    if !built(state) {
        let mut msgs = sitemap_view::prebuild(ui, state);
        ui.add_space(space::SM);
        msgs.extend(sketch::show(ui, state, tiles, sketch_mem));
        return msgs;
    }
    let found = state.sitemap.site.as_ref().map_or_else(Vec::new, |site| {
        zones::suggestions(state, site, |camera| {
            fill(Key::MapSuggestNear, &[("camera", camera)])
        })
    });
    // With a zone picked, Escape closes its bar first; the next Escape closes the map.
    if site_mem.zone.is_some()
        && state.dialogs.open.is_none()
        && ui
            .ctx()
            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        site_mem.zone = None;
    }
    let mut msgs = sketch::show_above_map(ui, state, sketch_mem, found);
    zone_bar::show(ui, state, &mut site_mem.zone, &mut msgs);
    let hub = grid.detect.story();
    hub.tick(Instant::now());
    let stories = hub.site(|key| crate::story::site::camera_name(state, key));
    msgs.extend(sitemap_view::show(ui, state, site_mem, &stories));
    msgs
}
