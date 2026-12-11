//! The site map: area boxes and camera pins on one canvas.

use std::collections::BTreeMap;

use camdeck_config::areas::{AreaLayoutInput, MapPoint, ResolvedMapLayout, compute_map_layout};
use camdeck_config::map_placement;
use camdeck_core::ids::DeviceId;

use super::areas::canonicalize_saved_areas;
use super::effect::Effect;
use super::msg::Msg;
use super::playback::close_playback;
use super::{AppState, unrouted};

impl AppState {
    /// Computes the deterministic 2D sketch map layout for all current areas and canonical cameras,
    /// respecting saved area rectangles and camera marker positions (including across linked twins).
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

    /// Whether any area or camera has a custom saved 2D map position.
    pub fn has_custom_map_positions(&self) -> bool {
        self.settings.areas.iter().any(|a| a.map_rect.is_some())
            || !self.settings.map_cameras.is_empty()
    }
}

/// Opens the map and moves areas and cameras on it.
pub(super) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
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
        Msg::MoveArea { id, rect } => {
            let Some(next) = rect.sanitize() else {
                return Vec::new();
            };
            let layout = state.map_layout();
            let Some(prev) = layout.areas.iter().find(|a| a.id == id).map(|a| a.rect) else {
                return Vec::new();
            };
            let Some(area) = state.settings.areas.iter_mut().find(|a| a.id == id) else {
                return Vec::new();
            };
            let dx = next.x - prev.x;
            let dy = next.y - prev.y;
            area.map_rect = Some(next);
            let area_cams: Vec<DeviceId> = area.cameras.clone();
            for cam in area_cams {
                let (canonical, members) = state.area_group(&cam);
                let existing = members
                    .iter()
                    .find_map(|m| state.settings.map_cameras.get(m.as_str()).copied());
                if let Some(pos) = existing {
                    for m in &members {
                        state.settings.map_cameras.remove(m.as_str());
                    }
                    // Cameras keep their spot relative to the walls: inside
                    // stays inside, an outdoor camera stays outdoors.
                    let moved = pos.translated(dx, dy);
                    state
                        .settings
                        .map_cameras
                        .insert(canonical.as_str().to_owned(), moved);
                }
            }
            canonicalize_saved_areas(state);
            vec![Effect::SaveConfig]
        }
        Msg::ResizeArea { id, rect } => {
            let Some(next) = rect.sanitize() else {
                return Vec::new();
            };
            let layout = state.map_layout();
            let prev = layout
                .areas
                .iter()
                .find(|a| a.id == id)
                .map_or(next, |a| a.rect);
            let Some(area) = state.settings.areas.iter_mut().find(|a| a.id == id) else {
                return Vec::new();
            };
            area.map_rect = Some(next);
            let area_cams: Vec<DeviceId> = area.cameras.clone();
            for cam in area_cams {
                let (canonical, members) = state.area_group(&cam);
                let existing = members
                    .iter()
                    .find_map(|m| state.settings.map_cameras.get(m.as_str()).copied());
                if let Some(pos) = existing {
                    for m in &members {
                        state.settings.map_cameras.remove(m.as_str());
                    }
                    let followed = map_placement::follow_resize(prev, next, pos);
                    state
                        .settings
                        .map_cameras
                        .insert(canonical.as_str().to_owned(), followed);
                }
            }
            canonicalize_saved_areas(state);
            vec![Effect::SaveConfig]
        }
        Msg::MoveCameraOnMap {
            camera,
            pos,
            area_id,
        } => place_camera(state, &camera, pos, area_id, true),
        Msg::NudgeCameraOnMap {
            camera,
            pos,
            area_id,
        } => place_camera(state, &camera, pos, area_id, false),
        Msg::ResetMapLayout => {
            if !state.has_custom_map_positions() {
                return Vec::new();
            }
            for area in &mut state.settings.areas {
                area.map_rect = None;
            }
            state.settings.map_cameras.clear();
            vec![Effect::SaveConfig]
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

/// Puts `camera` at `pos` and makes it a member of `area_id` (`None`: unassigned). A pointer
/// drop (`settle`) snaps onto a nearby wall and keeps an inside drop clear of the title header
/// (`map_placement::settle_drop`); a key step lands exactly where asked, so it never gets stuck
/// at a wall or an inset. Either way the point is clamped to the map canvas.
fn place_camera(
    state: &mut AppState,
    camera: &DeviceId,
    pos: MapPoint,
    area_id: Option<String>,
    settle: bool,
) -> Vec<Effect> {
    if state.camera(camera).is_none() {
        return Vec::new();
    }
    let Some(clean_pos) = pos.sanitize() else {
        return Vec::new();
    };
    if let Some(ref target_id) = area_id
        && !state.settings.areas.iter().any(|a| a.id == *target_id)
    {
        return Vec::new();
    }
    let (canonical, members) = state.area_group(camera);
    if let Some(ref target_id) = area_id {
        let already_in_target = state
            .settings
            .areas
            .iter()
            .find(|a| a.id == *target_id)
            .is_some_and(|a| a.cameras.iter().any(|c| members.contains(c)));
        if !already_in_target {
            for area in &mut state.settings.areas {
                area.cameras.retain(|c| !members.contains(c));
            }
            if let Some(target) = state.settings.areas.iter_mut().find(|a| a.id == *target_id) {
                target.cameras.push(canonical.clone());
            }
        }
    } else {
        for area in &mut state.settings.areas {
            area.cameras.retain(|c| !members.contains(c));
        }
    }
    let target_rect = match (&area_id, settle) {
        (Some(target_id), true) => state
            .map_layout()
            .areas
            .into_iter()
            .find(|a| a.id == *target_id)
            .map(|a| a.rect),
        _ => None,
    };
    let final_pos = target_rect.map_or(clean_pos, |r| map_placement::settle_drop(r, clean_pos));
    for m in &members {
        state.settings.map_cameras.remove(m.as_str());
    }
    state
        .settings
        .map_cameras
        .insert(canonical.as_str().to_owned(), final_pos);
    canonicalize_saved_areas(state);
    vec![Effect::SaveConfig]
}
