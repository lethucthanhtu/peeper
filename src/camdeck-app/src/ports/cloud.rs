//! The bridges' devices and the LAN cameras they are matched against.

use std::sync::Arc;

use camdeck_bridge::host::supervisor::BridgeState;
use camdeck_core::ids::DeviceId;

/// Looks up the live supervisor state of a bridge by id.
pub type StateLookup = Arc<dyn Fn(&str) -> Option<BridgeState> + Send + Sync>;

/// A device a bridge lists, as the dialog shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudDeviceView {
    pub bridge_id: String,
    /// `bridge:<bridge>:<vendor id>`.
    pub id: DeviceId,
    pub name: String,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub online: bool,
    pub ptz: bool,
}

/// A running LAN camera, for matching cloud devices against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanCamera {
    pub id: DeviceId,
    pub name: String,
    pub serial: Option<String>,
}

/// What the bridges dialog shows besides the bridge rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudSnapshot {
    pub devices: Vec<CloudDeviceView>,
    pub lan: Vec<LanCamera>,
}
