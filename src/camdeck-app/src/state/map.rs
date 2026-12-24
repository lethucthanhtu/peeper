//! The site map: area boxes and camera pins on one canvas.

use std::collections::BTreeMap;

use camdeck_config::areas::{AreaLayoutInput, MapPoint, ResolvedMapLayout, compute_map_layout};
use camdeck_config::model::MapConfig;

use super::effect::Effect;
use super::msg::Msg;
use super::playback::close_playback;
use super::{AppState, unrouted};
use crate::eco::Window;
use crate::sitemap::{SitemapMsg, Visit};

impl AppState {
    /// Computes the deterministic 2D layout for all current areas and canonical cameras, from the
    /// retired area sketch's saved rectangles and marker positions (including across linked twins).
    /// Read only: the site map uses it as a weak inside/outside prior (ADR-0078 §1a).
    pub fn map_layout(&self) -> ResolvedMapLayout {
        let summaries = self.area_groups();
        let unassigned = self.unassigned_cameras();
        let mut canonical_saved: BTreeMap<String, MapPoint> = BTreeMap::new();
        for canon in self.canonical_cameras() {
            let (_, members) = self.area_group(&canon);
            let pos = self
                .settings
                .map_cameras
                .get(canon.as_str())
                .copied()
                .or_else(|| {
                    members
                        .iter()
                        .find_map(|m| self.settings.map_cameras.get(m.as_str()).copied())
                });
            if let Some(p) = pos.and_then(MapPoint::sanitize) {
                canonical_saved.insert(canon.as_str().to_owned(), p);
            }
        }
        let inputs: Vec<AreaLayoutInput<'_>> = summaries
            .iter()
            .map(|s| {
                let saved_rect = self
                    .settings
                    .areas
                    .iter()
                    .find(|a| a.id == s.id)
                    .and_then(|a| a.map_rect);
                AreaLayoutInput {
                    id: s.id.as_str(),
                    cameras: s.cameras.as_slice(),
                    saved_rect,
                }
            })
            .collect();
        compute_map_layout(&inputs, &unassigned, &canonical_saved)
    }
}

/// Leaves the Map screen and ends its visit, so no further camera turns by itself (ADR-0078
/// section 4). Every way out goes through here; does nothing when the Map is not open.
pub(super) fn close(state: &mut AppState) -> Vec<Effect> {
    if !state.map_open {
        return Vec::new();
    }
    state.map_open = false;
    state.map_stopped = false;
    crate::sitemap::update(state, SitemapMsg::MapHidden)
}

/// Saves the switches of the map. The one for the automatic scan also takes effect at once.
fn set_config(state: &mut AppState, next: MapConfig) -> Vec<Effect> {
    if state.settings.map == next {
        return Vec::new();
    }
    state.settings.map = next;
    let mut fx = vec![Effect::SaveConfig];
    fx.extend(crate::sitemap::update(state, SitemapMsg::AutoScanSwitched));
    fx
}

/// What each pass tells the state about the window. A hidden window shows neither the Map nor its
/// Stop, so the visit ends (ADR-0078 section 4). The screen stays open and tells
/// [`SitemapMsg::MapShown`] when it is drawn again, which is a new visit.
pub(crate) fn window_msgs(window: Window) -> Vec<Msg> {
    let mut msgs = vec![Msg::WindowAway(window.away())];
    if window.hidden {
        msgs.push(Msg::Sitemap(SitemapMsg::MapHidden));
    }
    msgs
}

/// Opens and closes the map, and opens a camera from it.
pub(super) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    if !state.preview && super::preview::needs_preview(&msg) {
        return Vec::new();
    }
    match msg {
        Msg::OpenMap => {
            state.map_open = true;
            state.dialogs.open = None;
            state.audio.on = None;
            close_playback(state)
        }
        Msg::CloseMap => close(state),
        Msg::SetMapConfig(next) => set_config(state, next),
        Msg::ToggleMap => {
            if state.map_open {
                close(state)
            } else {
                state.map_open = true;
                state.dialogs.open = None;
                state.audio.on = None;
                close_playback(state)
            }
        }
        // The screen can close in the frame that queued this one, and hiding to the tray draws one
        // more frame: a closed or hidden Map starts no scan.
        Msg::Sitemap(SitemapMsg::MapShown(_)) if !state.map_open || state.map_hidden => Vec::new(),
        Msg::Sitemap(SitemapMsg::MapHidden) => {
            state.map_hidden = true;
            // A hidden window says so on every pass: only an open visit can end.
            if !state.map_open || state.sitemap.visit == Visit::Away {
                return Vec::new();
            }
            crate::sitemap::update(state, SitemapMsg::MapHidden)
        }
        Msg::Sitemap(m) => {
            // Stop ends the automatic pass, also one that waits for a build; a visit that opens
            // after it (the window was hidden) counts as served.
            let ends_pass = match &m {
                SitemapMsg::CancelBuild => {
                    state.map_stopped = state.map_open;
                    state.sitemap.visit == Visit::Open
                }
                SitemapMsg::MapShown(_) => state.map_stopped,
                _ => false,
            };
            if ends_pass {
                state.sitemap.visit = Visit::Served;
            }
            crate::sitemap::update(state, m)
        }
        Msg::OpenCameraFromMap(id) => {
            if state.camera(&id).is_none() {
                return Vec::new();
            }
            let (canonical, members) = state.area_group(&id);
            let mut fx = Vec::new();
            if state.playback.take().is_some() {
                fx.push(Effect::PlaybackStop);
            }
            let mut found: Option<(usize, usize)> = None;
            'search: for (pi, page) in state.layout.pages.iter().enumerate() {
                for (si, slot) in page.iter().enumerate() {
                    if slot.as_ref().is_some_and(|d| members.contains(d)) {
                        found = Some((pi, si));
                        break 'search;
                    }
                }
            }
            if found.is_none() {
                state.place(canonical.clone());
                fx.push(Effect::StartTile(canonical.clone()));
                'after: for (pi, page) in state.layout.pages.iter().enumerate() {
                    for (si, slot) in page.iter().enumerate() {
                        if slot.as_ref() == Some(&canonical) {
                            found = Some((pi, si));
                            break 'after;
                        }
                    }
                }
            }
            fx.extend(close(state));
            if let Some((page, slot)) = found {
                state.page = page;
                state.set_fullscreen(Some(slot));
                fx.push(Effect::SaveLayout);
            }
            fx
        }
        other => unrouted(other),
    }
}
