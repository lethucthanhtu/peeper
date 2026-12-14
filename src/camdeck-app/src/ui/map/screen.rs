//! The one Map screen (ADR-0070, ADR-0078 S1): one canvas, the site map. Before a build it says
//! how the map is made; while a scan runs it shows its progress; once a map is built it shows the
//! map with each area drawn as a named zone. The header, the new-area bar and the suggestions sit
//! above it either way, so the owner edits areas in one place. The drawing lives in `view`.

use eframe::egui;

use super::sketch::Map2dState;
use crate::state::{AppState, Msg};
use crate::ui::TileSource;
use crate::ui::grid::GridMemory;
use crate::ui::sitemap_view::ViewState;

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
    let msgs = super::view::show(ui, state, tiles, sketch_mem, site_mem, grid);
    let opened = msgs
        .iter()
        .rfind(|m| matches!(m, Msg::OpenCameraFromMap(_)));
    if let Some(Msg::OpenCameraFromMap(id)) = opened {
        grid.selected = Some(id.clone());
    }
    msgs
}
