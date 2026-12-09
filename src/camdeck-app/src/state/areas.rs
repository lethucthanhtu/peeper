//! Areas: named groups of cameras by place, and suggested areas.

use std::collections::{HashMap, HashSet};

use camdeck_config::areas::{
    Area, AreaSuggestion, CameraSignalInput, clean_area_name, private_subnet_key,
    suggest_areas_from_signals,
};
use camdeck_core::ids::DeviceId;

use super::bridges::bridge_display_label;
use super::effect::Effect;
use super::msg::Msg;
use super::{AppState, unrouted};

/// Read-only projection of one camera area for the UI and camera list (ADR-0060).
///
/// Linked twin cameras are collapsed to one canonical `DeviceId` (LAN preferred over cloud
/// bridge), and each physical camera appears in at most one area.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AreaSummary {
    pub id: String,
    pub name: String,
    pub cameras: Vec<DeviceId>,
}

impl AppState {
    /// Read-only slice of persisted camera areas in saved order (ADR-0060).
    pub fn areas(&self) -> &[Area] {
        &self.settings.areas
    }

    /// Whether an area name is already in use (case-insensitively), optionally excluding one
    /// area id (for inline rename validation).
    pub fn area_name_taken(&self, raw_name: &str, ignore_id: Option<&str>) -> bool {
        let Some(clean) = clean_area_name(raw_name) else {
            return false;
        };
        let lower = clean.to_lowercase();
        self.settings
            .areas
            .iter()
            .any(|a| ignore_id != Some(a.id.as_str()) && a.name.to_lowercase() == lower)
    }

    /// The area that owns `id` (or any of its linked twins), if any.
    /// First area in saved order wins when twins were previously stored separately.
    pub fn area_of(&self, id: &DeviceId) -> Option<&Area> {
        let (_, members) = self.area_group(id);
        self.settings
            .areas
            .iter()
            .find(|a| a.cameras.iter().any(|c| members.contains(c)))
    }

    /// Read-only list of areas with their currently configured canonical cameras in order
    /// (ADR-0060). Linked twins count as one camera, and every physical camera appears in at
    /// most one area.
    pub fn area_groups(&self) -> Vec<AreaSummary> {
        let groups = self.physical_camera_groups();
        let mut member_to_canonical: HashMap<DeviceId, DeviceId> = HashMap::new();
        for g in &groups {
            if let Some(canon) = self.area_canonical(g) {
                for m in g {
                    member_to_canonical.insert(m.clone(), canon.clone());
                }
            }
        }
        let mut claimed: HashSet<DeviceId> = HashSet::new();
        self.settings
            .areas
            .iter()
            .map(|area| {
                let mut cameras = Vec::new();
                for id in &area.cameras {
                    if let Some(canon) = member_to_canonical.get(id)
                        && claimed.insert(canon.clone())
                    {
                        cameras.push(canon.clone());
                    }
                }
                AreaSummary {
                    id: area.id.clone(),
                    name: area.name.clone(),
                    cameras,
                }
            })
            .collect()
    }

    /// Currently configured canonical cameras not assigned to any area, in list order.
    pub fn unassigned_cameras(&self) -> Vec<DeviceId> {
        let assigned: HashSet<DeviceId> = self
            .area_groups()
            .into_iter()
            .flat_map(|g| g.cameras)
            .collect();
        self.canonical_cameras()
            .into_iter()
            .filter(|id| !assigned.contains(id))
            .collect()
    }

    /// Multi-signal local area suggestions for currently unassigned canonical cameras
    /// (legacy saved groups, shared camera names, private LAN subnet, shared cloud account).
    /// Pure local heuristics: no cloud calls, no image comparison, never applied silently.
    pub fn area_suggestions(&self) -> Vec<AreaSuggestion> {
        let unassigned = self.unassigned_cameras();
        let inputs: Vec<CameraSignalInput> = unassigned
            .into_iter()
            .map(|id| {
                let (_, members) = self.area_group(&id);
                let name = self.display_name(&id);
                let legacy_group = members
                    .iter()
                    .find_map(|m| self.group(m).map(ToOwned::to_owned));
                let network_key = members.iter().find_map(|m| {
                    let cam = self.camera(m)?;
                    if cam.id.is_bridge() {
                        return None;
                    }
                    private_subnet_key(&cam.host)
                });
                let (account_key, account_label) = members
                    .iter()
                    .find_map(|m| {
                        let cam = self.camera(m)?;
                        if !cam.id.is_bridge() {
                            return None;
                        }
                        let provider = cam.provider.as_str();
                        let bridge = self.settings.bridges.get(provider)?;
                        let prov_label = bridge_display_label(provider);
                        match bridge.accounts.as_slice() {
                            [] => None,
                            [only] => Some((
                                Some(format!("{provider}:{}", only.account_id)),
                                Some(format!("{prov_label} home")),
                            )),
                            many => {
                                let dev_ref =
                                    format!("device-key/{}", cam.id.as_str().replace(':', "/"));
                                let mut matches = many.iter().enumerate().filter(|(_, acc)| {
                                    acc.credential_refs.iter().any(|r| r == &dev_ref)
                                        || cam
                                            .username
                                            .as_deref()
                                            .is_some_and(|u| u == acc.account_id)
                                });
                                let (idx, acc) = matches.next()?;
                                if matches.next().is_some() {
                                    return None;
                                }
                                Some((
                                    Some(format!("{provider}:{}", acc.account_id)),
                                    Some(format!("{prov_label} account {}", idx + 1)),
                                ))
                            }
                        }
                    })
                    .unwrap_or((None, None));
                CameraSignalInput {
                    id,
                    name,
                    legacy_group,
                    network_key,
                    account_key,
                    account_label,
                }
            })
            .collect();
        suggest_areas_from_signals(&inputs, &self.settings.areas)
    }
}

/// Creates, renames, deletes and fills areas.
pub(super) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::CreateArea { name } => {
            let Some(clean) = clean_area_name(&name) else {
                return Vec::new();
            };
            if state.area_name_taken(&clean, None) {
                return Vec::new();
            }
            canonicalize_saved_areas(state);
            state.settings.areas.push(Area {
                id: format!("area:{}", uuid::Uuid::new_v4()),
                name: clean,
                cameras: Vec::new(),
                map_rect: None,
            });
            vec![Effect::SaveConfig]
        }
        Msg::RenameArea { id, name } => {
            let Some(clean) = clean_area_name(&name) else {
                return Vec::new();
            };
            if state.area_name_taken(&clean, Some(&id)) {
                return Vec::new();
            }
            let Some(area) = state.settings.areas.iter_mut().find(|a| a.id == id) else {
                return Vec::new();
            };
            if area.name == clean {
                return Vec::new();
            }
            area.name = clean;
            canonicalize_saved_areas(state);
            vec![Effect::SaveConfig]
        }
        Msg::DeleteArea { id } => {
            let before = state.settings.areas.len();
            let orphaned: Vec<DeviceId> = state
                .settings
                .areas
                .iter()
                .find(|a| a.id == id)
                .map(|a| a.cameras.clone())
                .unwrap_or_default();
            state.settings.areas.retain(|a| a.id != id);
            if state.settings.areas.len() == before {
                return Vec::new();
            }
            for cam in orphaned {
                let (_, members) = state.area_group(&cam);
                for m in members {
                    state.settings.map_cameras.remove(m.as_str());
                }
            }
            canonicalize_saved_areas(state);
            vec![Effect::SaveConfig]
        }
        Msg::AssignCameraToArea { camera, area_id } => {
            if state.camera(&camera).is_none() {
                return Vec::new();
            }
            if let Some(ref target_id) = area_id
                && !state.settings.areas.iter().any(|a| a.id == *target_id)
            {
                return Vec::new();
            }
            let (canonical, members) = state.area_group(&camera);
            if let Some(target_id) = area_id {
                let already_in_target = state
                    .settings
                    .areas
                    .iter()
                    .find(|a| a.id == target_id)
                    .is_some_and(|a| a.cameras.iter().any(|c| members.contains(c)));
                if already_in_target {
                    for area in &mut state.settings.areas {
                        if area.id == target_id {
                            let mut kept = false;
                            let mut next = Vec::with_capacity(area.cameras.len());
                            for c in area.cameras.drain(..) {
                                if members.contains(&c) {
                                    if !kept {
                                        next.push(canonical.clone());
                                        kept = true;
                                    }
                                } else {
                                    next.push(c);
                                }
                            }
                            area.cameras = next;
                        } else {
                            area.cameras.retain(|c| !members.contains(c));
                        }
                    }
                } else {
                    for area in &mut state.settings.areas {
                        area.cameras.retain(|c| !members.contains(c));
                    }
                    if let Some(target) =
                        state.settings.areas.iter_mut().find(|a| a.id == target_id)
                    {
                        target.cameras.push(canonical);
                    }
                    // Moving to a different area via Settings/sidebar resets custom map coordinates
                    // so the camera auto-places cleanly inside its new area.
                    for m in &members {
                        state.settings.map_cameras.remove(m.as_str());
                    }
                }
            } else {
                let mut removed = false;
                for area in &mut state.settings.areas {
                    let before = area.cameras.len();
                    area.cameras.retain(|c| !members.contains(c));
                    if area.cameras.len() != before {
                        removed = true;
                    }
                }
                if !removed {
                    return Vec::new();
                }
                for m in &members {
                    state.settings.map_cameras.remove(m.as_str());
                }
            }
            canonicalize_saved_areas(state);
            vec![Effect::SaveConfig]
        }
        Msg::ReorderCameraInArea {
            area_id,
            camera,
            delta,
        } => {
            if delta == 0 {
                return Vec::new();
            }
            canonicalize_saved_areas(state);
            let (canonical, _) = state.area_group(&camera);
            let configured: HashSet<DeviceId> =
                state.cameras.iter().map(|c| c.id.clone()).collect();
            let Some(area) = state.settings.areas.iter_mut().find(|a| a.id == area_id) else {
                return Vec::new();
            };
            let visible_positions: Vec<usize> = area
                .cameras
                .iter()
                .enumerate()
                .filter(|(_, id)| configured.contains(*id))
                .map(|(i, _)| i)
                .collect();
            let Some(vis_idx) = visible_positions
                .iter()
                .position(|&i| area.cameras[i] == canonical)
            else {
                return Vec::new();
            };
            let target_vis = if delta < 0 {
                vis_idx.checked_sub(delta.unsigned_abs())
            } else {
                vis_idx
                    .checked_add(delta.unsigned_abs())
                    .filter(|&t| t < visible_positions.len())
            };
            let Some(target_vis) = target_vis else {
                return Vec::new();
            };
            area.cameras
                .swap(visible_positions[vis_idx], visible_positions[target_vis]);
            vec![Effect::SaveConfig]
        }
        Msg::AcceptAreaSuggestion { name, cameras } => {
            let Some(clean) = clean_area_name(&name) else {
                return Vec::new();
            };
            if state.area_name_taken(&clean, None) {
                return Vec::new();
            }
            let mut resolved = Vec::new();
            let mut to_remove: HashSet<DeviceId> = HashSet::new();
            let mut seen_canon: HashSet<DeviceId> = HashSet::new();
            for cam in cameras {
                if state.camera(&cam).is_none() {
                    continue;
                }
                let (canonical, members) = state.area_group(&cam);
                if seen_canon.insert(canonical.clone()) {
                    resolved.push(canonical);
                    to_remove.extend(members);
                }
            }
            for area in &mut state.settings.areas {
                area.cameras.retain(|c| !to_remove.contains(c));
            }
            state.settings.areas.push(Area {
                id: format!("area:{}", uuid::Uuid::new_v4()),
                name: clean,
                cameras: resolved,
                map_rect: None,
            });
            for cam in &to_remove {
                state.settings.map_cameras.remove(cam.as_str());
            }
            canonicalize_saved_areas(state);
            vec![Effect::SaveConfig]
        }
        other => unrouted(other),
    }
}

/// Collapses linked-twin entries in persisted areas onto each physical camera's canonical
/// `DeviceId` and enforces that every camera appears in at most one area. Device ids not
/// currently present in `state.cameras` (for example a cloud camera whose bridge has not yet
/// connected) are kept untouched so assignments survive offline bridges.
pub(super) fn canonicalize_saved_areas(state: &mut AppState) {
    let groups = state.physical_camera_groups();
    let mut member_to_canonical: HashMap<DeviceId, DeviceId> = HashMap::new();
    for g in &groups {
        if let Some(canon) = state.area_canonical(g) {
            for m in g {
                member_to_canonical.insert(m.clone(), canon.clone());
            }
        }
    }
    let mut seen: HashSet<DeviceId> = HashSet::new();
    for area in &mut state.settings.areas {
        let mut next = Vec::with_capacity(area.cameras.len());
        for id in area.cameras.drain(..) {
            let resolved = member_to_canonical.get(&id).cloned().unwrap_or(id);
            if seen.insert(resolved.clone()) {
                next.push(resolved);
            }
        }
        area.cameras = next;
    }
}
