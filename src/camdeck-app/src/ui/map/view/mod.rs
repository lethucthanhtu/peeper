//! The rebuilt 2D Map screen (plan `map2d-rebuild`, lane A): the header, the area chips and one
//! body per [`router::MapState`]. A built map is still drawn by the site map view; the states
//! with no map yet get their own canvas and cards.
//!
//! While it is open, the PTZ cameras that are due are scanned by themselves (ADR-0078 section 4).
//!
//! Absent by design until the data exists: coverage predictions and blind spots are not drawn, so
//! nothing on this screen claims what the app does not know.

pub(crate) mod cards;
mod forget;
pub(crate) mod frame;
mod header;
pub(crate) mod pill;
pub(crate) mod popover;
pub(crate) mod router;
pub(crate) mod summary_list;
pub(crate) mod toast;
mod toolbar;
mod undo_icon;
mod zone_strip;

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
use router::{Facts, MapState};

/// Draws the Map screen below the app bar and returns what the owner asked for.
pub(crate) fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    tiles: &dyn TileSource,
    sketch_mem: &mut Map2dState,
    site_mem: &mut ViewState,
    grid: &mut GridMemory,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    ui.add_space(space::SM);
    let found = state.sitemap.site.as_ref().map_or_else(Vec::new, |site| {
        zones::suggestions(state, site, crate::i18n::map::suggest_near)
    });
    if state.sitemap.is_scanning() {
        site_mem.stop_editing(ui.ctx());
    }
    zone_bar::escape(ui.ctx(), state, &mut site_mem.zone);
    if !sketch::begin(
        ui,
        state,
        sketch_mem,
        site_mem.number_edit_open(),
        &mut msgs,
    ) {
        // Escape closed the map: draw nothing under it that could still react this frame.
        msgs.extend(sitemap_view::leave(ui.ctx(), state, site_mem));
        site_mem.stop_editing(ui.ctx());
        return msgs;
    }
    let map = router::choose(Facts::read(state).with_correct(&site_mem.correct));
    header::show(ui, state, map, sketch_mem, &mut msgs);
    if header::has_tools(map) {
        sketch::below(ui, state, found, sketch_mem, &mut msgs);
    }
    let leaving = msgs.iter().any(|m| {
        matches!(
            m,
            Msg::CloseMap | Msg::OpenPlayback { .. } | Msg::OpenPlaybackAt(..)
        )
    });
    if leaving {
        msgs.extend(sitemap_view::leave(ui.ctx(), state, site_mem));
        site_mem.stop_editing(ui.ctx());
        return msgs;
    }
    msgs.extend(sitemap_view::auto_scan::tell(state, tiles, site_mem));
    // A running or failed re-scan keeps the saved map on screen, so it counts as a map here.
    let keeps = matches!(map, MapState::Scanning | MapState::Failed);
    let over_map = map.has_map() || (keeps && state.sitemap.site.is_some());
    // The area chips belong to a built map; a re-scan shows its progress or its banner instead.
    if map.has_map() {
        zone_strip::show(ui, state, site_mem);
    }
    zone_bar::show(ui, state, &mut site_mem.zone, &mut msgs);
    let hub = grid.detect.story();
    hub.tick(Instant::now());
    let stories = hub.site(|key| crate::story::site::camera_name(state, key));
    if over_map {
        // seam: replaced by lane B/C
        msgs.extend(sitemap_view::show(ui, state, site_mem, &stories));
        return msgs;
    }
    match map {
        MapState::Empty => {
            sitemap_view::auto_start(state, site_mem, &mut msgs);
            cards::empty::show(ui, state);
        }
        MapState::Scanning => cards::scanning::show(ui, state, site_mem, &mut msgs),
        MapState::Failed => cards::failed::show(ui, state, &mut msgs),
        _ => cards::unreadable(ui),
    }
    msgs
}
