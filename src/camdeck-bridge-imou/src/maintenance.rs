//! `device.reboot` and `device.storage`: an action and a record list that do not fit
//! the single-value `settings.*` model. Both are gated on the camera's
//! `deviceSettings` flags.

use camdeck_bridge::proto::methods::{Empty, StorageCard, StorageResult, StorageState};
use camdeck_bridge_sdk::{RpcError, invalid_params, not_supported};

use crate::devices::serial_of;
use crate::session::{Accounts, rpc_err};

/// Restarts the camera; it drops off the cloud for about a minute.
pub async fn reboot(accounts: &Accounts, device_id: &str) -> Result<Empty, RpcError> {
    let device = accounts.device(device_id).await?;
    let ds = device.capabilities.controls.device_settings.as_ref();
    if !ds.is_some_and(|d| d.reboot) {
        return Err(not_supported("reboot"));
    }
    let serial = serial_of(device_id).ok_or_else(|| invalid_params("unknown deviceId"))?;
    accounts.reboot(serial).await.map_err(|e| rpc_err(&e))?;
    Ok(Empty {})
}

/// Reads the SD card state and size.
pub async fn storage(accounts: &Accounts, device_id: &str) -> Result<StorageResult, RpcError> {
    let device = accounts.device(device_id).await?;
    let ds = device.capabilities.controls.device_settings.as_ref();
    if !ds.is_some_and(|d| d.storage) {
        return Err(not_supported("storage"));
    }
    let serial = serial_of(device_id).ok_or_else(|| invalid_params("unknown deviceId"))?;
    let cards = accounts.storage(serial).await.map_err(|e| rpc_err(&e))?;
    Ok(StorageResult { cards })
}

/// Whether the camera has an SD card, from the cards a storage read returned: `Some(false)`
/// only when every card is absent, `Some(true)` for a card in any other state (including a
/// card in error or being recovered), `None` when nothing was read.
#[must_use]
pub fn sd_card_known(cards: &[StorageCard]) -> Option<bool> {
    if cards.is_empty() {
        return None;
    }
    Some(cards.iter().any(|card| card.state != StorageState::Absent))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(state: StorageState) -> StorageCard {
        StorageCard {
            index: 0,
            name: None,
            state,
            total_bytes: None,
            free_bytes: None,
            format_progress: None,
        }
    }

    #[test]
    fn sd_card_known_maps_each_state() {
        for (state, want) in [
            (StorageState::Normal, Some(true)),
            (StorageState::Formatting, Some(true)),
            (StorageState::Unformatted, Some(true)),
            (StorageState::Error, Some(true)),
            (StorageState::Absent, Some(false)),
        ] {
            assert_eq!(sd_card_known(&[card(state)]), want, "{state:?}");
        }
        assert_eq!(sd_card_known(&[]), None);
        assert_eq!(
            sd_card_known(&[card(StorageState::Absent), card(StorageState::Normal)]),
            Some(true)
        );
    }
}
