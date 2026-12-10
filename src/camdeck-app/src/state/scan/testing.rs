//! Test support shared by every test that starts a scan: the start checks want a live stream
//! and presets the app holds, which a bare test state does not have.

use camdeck_core::caps::StreamId;
use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::traits::Preset;
use camdeck_media::path::TileView;
use camdeck_media::session::StateKind;

use crate::state::AppState;

/// Makes `device` pass the start checks: a live tile and, unless the test set its own, four
/// presets ("1" to "4"). Set directly so no other reducer runs.
pub(crate) fn make_scannable(state: &mut AppState, device: &DeviceId) {
    state.tiles.insert(
        device.clone(),
        TileView {
            state: StateKind::Live,
            path: None,
            decoder: None,
            hint: None,
            stream: StreamId::Main,
            retry: None,
        },
    );
    state.presets.entry(device.clone()).or_insert_with(|| {
        (1..=4)
            .map(|i| Preset {
                id: PresetId::new(i.to_string()),
                name: format!("P{i}"),
                position: None,
            })
            .collect()
    });
}
