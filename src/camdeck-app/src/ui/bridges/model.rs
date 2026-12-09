//! Bridge rows: cloud snapshot types and account-link rules.

use super::*;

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloudRowState {
    Addable,
    InGrid,
    /// Matched to an existing LAN camera by serial, so its video stays on the LAN tile.
    MatchesLan(DeviceId),
}

/// A device that is the same camera as a LAN camera (same serial) never gets its own tile;
/// else one that has a tile already is on the grid; else it can be added.
pub fn cloud_row_state(serial: Option<&str>, in_grid: bool, lan: &[LanCamera]) -> CloudRowState {
    let twin = serial.and_then(|s| {
        lan.iter()
            .find(|c| c.serial.as_deref().is_some_and(|l| serials_match(l, s)))
    });
    match twin {
        Some(c) => CloudRowState::MatchesLan(c.id.clone()),
        None if in_grid => CloudRowState::InGrid,
        None => CloudRowState::Addable,
    }
}

/// What the dialog can tell about an account's link to its bridge. There is no per-account flag
/// in the UI state, so it comes from the bridge's state and whether the bridge lists cameras.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountLink {
    /// The bridge is not running, so it cannot connect or disconnect anything.
    BridgeDown,
    /// The bridge runs and lists cameras: the account is connected.
    Connected,
    /// The bridge runs and lists none: the account is not connected (or has no cameras yet).
    NotConnected,
}

pub fn account_link(bridge: Option<BridgeState>, lists_cameras: bool) -> AccountLink {
    match bridge {
        Some(BridgeState::Running) if lists_cameras => AccountLink::Connected,
        Some(BridgeState::Running) => AccountLink::NotConnected,
        _ => AccountLink::BridgeDown,
    }
}

/// The actions an account offers, in button order: only the ones that make sense now. "Connect"
/// is hidden for a connected account and "Disconnect" for one that is not; with the bridge down
/// neither can work. "Sign out" is always there so an account can be removed.
pub fn account_actions(link: AccountLink) -> Vec<AccountOp> {
    match link {
        AccountLink::BridgeDown => vec![AccountOp::Logout],
        AccountLink::Connected => vec![AccountOp::Disconnect, AccountOp::Logout],
        AccountLink::NotConnected => vec![AccountOp::Connect, AccountOp::Logout],
    }
}

/// The camera that the cloud "Add" button adds: provider `bridge:<bridge>`, no host.
pub(super) fn cloud_camera(d: &CloudDeviceView) -> CameraConfig {
    CameraConfig::new(
        d.id.clone(),
        d.name.clone(),
        ProviderId::bridge(&d.bridge_id),
        PresetKey::from("generic"),
        "",
    )
}
