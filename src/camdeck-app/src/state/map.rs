//! The site map: area boxes and camera pins on one canvas.

use std::collections::BTreeMap;

use camdeck_config::areas::{AreaLayoutInput, MapPoint, ResolvedMapLayout, compute_map_layout};

use super::effect::Effect;
use super::msg::Msg;
use super::playback::close_playback;
use super::{AppState, unrouted};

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
        Msg::CloseMap => {
            state.map_open = false;
            Vec::new()
        }
        Msg::ToggleMap => {
            if state.map_open {
                state.map_open = false;
                Vec::new()
            } else {
                state.map_open = true;
                state.dialogs.open = None;
                state.audio.on = None;
                close_playback(state)
            }
        }
        Msg::Sitemap(m) => crate::sitemap::update(state, m),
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
            state.map_open = false;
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
