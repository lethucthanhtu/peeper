//! Alarm ingestion from bridges and composition layer notification routing.

use camdeck_bridge::host::provider::BridgeProvider;
use camdeck_core::traits::{Provider, ProviderEvent};
use std::sync::Arc;
use tokio::sync::broadcast;

use super::runtime::Notifier;
use crate::state::Msg;

mod wake;

/// Listens for `ProviderEvent::Alarm` events from a bridge provider and posts them to `Notifier`.
///
/// Runs until the provider's broadcast channel closes or the task is aborted.
pub(super) async fn watch_alarms(
    bridge_id: String,
    provider: Arc<BridgeProvider>,
    notifier: Notifier,
) {
    let mut events = provider.subscribe();
    loop {
        match events.recv().await {
            Ok(ProviderEvent::Alarm(alarm)) => {
                // No device or alarm id: device ids carry camera serials.
                tracing::debug!(
                    bridge = %bridge_id,
                    kind = %alarm.kind.as_str(),
                    "alarm received from bridge"
                );
                notifier.send(Msg::AlarmReceived(alarm));
            }
            Ok(_) => {}
            Err(broadcast::error::RecvError::Lagged(n)) => {
                tracing::warn!(bridge = %bridge_id, missed = n, "alarm listener lagged");
            }
            Err(broadcast::error::RecvError::Closed) => return,
        }
    }
}
