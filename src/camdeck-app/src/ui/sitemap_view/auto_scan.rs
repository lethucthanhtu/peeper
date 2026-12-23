//! Tells the app that the Map screen is open and what its PTZ cameras can do, so the cameras
//! that are due are scanned with no click (ADR-0078 section 4). Which camera is due, and
//! whether it may move at all, is decided by [`crate::sitemap::auto_scan`], never here.

use camdeck_core::caps::PtzCaps;
use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_media::session::StateKind;

use super::ViewState;
use crate::sitemap::{SitemapMsg, Visit};
use crate::state::{AppState, Msg};
use crate::ui::TileSource;

/// What this screen knows of one PTZ camera that can make it due.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Camera {
    id: DeviceId,
    caps: PtzCaps,
    live: bool,
    presets: Vec<PresetId>,
}

/// What the app was told last, and whether a build ran on the frame before.
#[derive(Debug, Default)]
pub(super) struct Told {
    cameras: Vec<Camera>,
    building: bool,
}

/// Sends [`SitemapMsg::MapShown`] when the screen opens, when a camera may have become due, and
/// when a build has ended, because no scan starts while one runs. Also notes for the panels which
/// cameras "Measure turning range" offers and how the camera being swept is reached. Call once a
/// frame, before [`super::show`] and [`super::auto_start`]: a build that starts first would hold
/// the scan back.
pub(crate) fn tell(state: &AppState, tiles: &dyn TileSource, mem: &mut ViewState) -> Option<Msg> {
    let now = Told {
        cameras: ptz_cameras(state, tiles),
        building: state.sitemap.build.is_busy(),
    };
    let ended = mem.told.building && !now.building;
    let due = state.sitemap.visit == Visit::Away || ended || mem.told.cameras != now.cameras;
    let turning = now.cameras.iter().filter(|c| c.caps.continuous);
    mem.ptz = turning.map(|c| c.id.clone()).collect();
    let swept = state.sitemap.sweep.current();
    mem.swept_by_cloud = swept.is_some_and(|id| id.is_bridge() || tiles.ptz_via_cloud(id));
    mem.told = now;
    due.then(|| {
        let caps = mem.told.cameras.iter().map(|c| (c.id.clone(), c.caps));
        Msg::Sitemap(SitemapMsg::MapShown(caps.collect()))
    })
}

/// Every camera known to turn, in list order, also those that only go to saved positions.
fn ptz_cameras(state: &AppState, tiles: &dyn TileSource) -> Vec<Camera> {
    let cameras = state.canonical_cameras().into_iter();
    cameras
        .filter_map(|id| {
            let caps = tiles.capabilities(&id)?.ptz?;
            let live = state.tiles.get(&id).map(|tile| tile.state) == Some(StateKind::Live);
            let saved = state.presets.get(&id).into_iter().flatten();
            let presets = saved.map(|p| p.id.clone()).collect();
            Some(Camera {
                id,
                caps,
                live,
                presets,
            })
        })
        .collect()
}
