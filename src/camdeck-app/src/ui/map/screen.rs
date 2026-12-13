//! The one Map screen (ADR-0070, ADR-0078 S1): one canvas, the site map. Before a build it shows
//! the "Build map from cameras" panel; once a map is built (or a build runs) it shows the built
//! map with each area drawn as a named zone. The header, the new-area bar and the suggestions sit
//! above it either way, so the owner edits areas in one place.

use std::time::Instant;

use eframe::egui;

use super::sketch::{self, Map2dState};
use super::zone_bar;
use crate::sitemap::zones;
use crate::state::{AppState, Msg};
use crate::ui::TileSource;
use crate::ui::grid::GridMemory;
use crate::ui::sitemap_view::{self, ViewState};
use crate::ui::theme::space;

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
    super::escape::install(ui.ctx());
    super::escape::shown(ui.ctx());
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
    sitemap_view::track_ptz_cameras(site_mem, state, tiles);
    let found = state.sitemap.site.as_ref().map_or_else(Vec::new, |site| {
        zones::suggestions(state, site, crate::i18n::map::suggest_near)
    });
    zone_bar::escape(ui.ctx(), state, &mut site_mem.zone);
    let mut msgs = sketch::show(ui, state, sketch_mem, found);
    if msgs.iter().any(|m| matches!(m, Msg::CloseMap)) {
        // Escape closed the map: draw nothing under it that could still react this frame.
        return msgs;
    }
    zone_bar::show(ui, state, &mut site_mem.zone, &mut msgs);
    let hub = grid.detect.story();
    hub.tick(Instant::now());
    let stories = hub.site(|key| crate::story::site::camera_name(state, key));
    msgs.extend(sitemap_view::show(ui, state, site_mem, &stories));
    msgs
}
