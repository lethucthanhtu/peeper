//! `device.reboot` and `device.storage`: an action and a record list that do not fit
//! the single-value `settings.*` model. Both are gated on the camera's
//! `deviceSettings` flags.

use camdeck_bridge::proto::methods::{Empty, StorageResult};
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
