//! Which cameras the app already knows are offline when Build map starts (owner decision Q-36).

use camdeck_media::session::StateKind;
use camdeck_sitemap::CameraKey;

use crate::state::AppState;

/// The cameras among `cams` that are offline now.
///
/// This is the live state the tiles and the agent tools already show: a physical camera is
/// offline when every one of its twin sources has a state and all of them say the device is
/// offline. A source the app has no state for yet is not known to be offline, so the camera
/// still gets a try like before.
pub(super) fn cameras(state: &AppState, cams: &[CameraKey]) -> Vec<CameraKey> {
    cams.iter()
        .filter(|cam| is_offline(state, cam))
        .cloned()
        .collect()
}

fn is_offline(state: &AppState, cam: &CameraKey) -> bool {
    let id = camdeck_core::ids::DeviceId::new(cam.0.clone());
    let (_, members) = state.area_group(&id);
    members.iter().all(|m| {
        state
            .tiles
            .get(m)
            .is_some_and(|v| v.state == StateKind::DeviceOffline)
    })
}
