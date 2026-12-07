//! `device.reboot` and `device.storage`: actions and records that do not fit the
//! single-value `settings.*` model. Both are gated on the camera's
//! `deviceSettings` flags.

use camdeck_bridge::proto::methods::{self as m, ControlCaps, StorageCard, StorageResult};
use camdeck_bridge_sdk::{RpcError, not_supported};

use crate::api::{ApiError, CloudStorage, CloudStorageState};
use crate::errors::rpc_err;
use crate::session::Accounts;

/// Restarts the camera. The camera drops off the cloud for about a minute.
pub async fn reboot(accounts: &Accounts, serial: &str, caps: &ControlCaps) -> Result<(), RpcError> {
    if !caps.device_settings.as_ref().is_some_and(|d| d.reboot) {
        return Err(not_supported("reboot"));
    }
    accounts
        .on_camera(serial, |api, s, serial| {
            Box::pin(async move { api.reboot(&s, &serial).await })
        })
        .await
        .map_err(|e| rpc_err(&e))
}

/// Reads the camera's storage cards; an empty list means no card. A reply that does
/// not say (`ApiError::Protocol`) leaves the SD state unknown and is an error, never an
/// empty list: the app would show it as "No card".
pub async fn storage(
    accounts: &Accounts,
    serial: &str,
    caps: &ControlCaps,
) -> Result<StorageResult, RpcError> {
    if !caps.device_settings.as_ref().is_some_and(|d| d.storage) {
        return Err(not_supported("storage"));
    }
    let read = accounts
        .on_camera(serial, |api, s, serial| {
            Box::pin(async move { api.storage(&s, &serial).await })
        })
        .await;
    let cards = match read {
        Ok(cards) => {
            accounts.set_sd_card(serial, Some(!cards.is_empty())).await;
            cards
        }
        Err(error @ ApiError::Protocol(_)) => {
            accounts.set_sd_card(serial, None).await;
            return Err(rpc_err(&error));
        }
        Err(error) => return Err(rpc_err(&error)),
    };
    Ok(StorageResult {
        cards: cards.into_iter().map(to_wire).collect(),
    })
}

fn to_wire(c: CloudStorage) -> StorageCard {
    StorageCard {
        index: c.index,
        name: c.name,
        state: match c.state {
            CloudStorageState::Normal => m::StorageState::Normal,
            CloudStorageState::Unformatted => m::StorageState::Unformatted,
            CloudStorageState::Formatting => m::StorageState::Formatting,
            CloudStorageState::Error => m::StorageState::Error,
        },
        total_bytes: c.total_bytes,
        free_bytes: c.free_bytes,
        format_progress: c.format_progress,
    }
}
