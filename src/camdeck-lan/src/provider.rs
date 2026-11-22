//! Owner: T14. LAN provider (RTSP and ONVIF).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use camdeck_core::error::Error;
use camdeck_core::ids::{CredentialRef, DeviceId, ProviderId};
use camdeck_core::secret::{SecretError, SecretStore, SecretString};
use camdeck_core::traits::{
    BoxFuture, Device, DeviceSpec, Discovery, Provider, ProviderCapabilities, ProviderEvent,
};
use tokio::sync::broadcast;

use crate::device::LanDevice;

const EVENT_CAPACITY: usize = 64;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the app persists for one LAN device. `spec.secret` is always `None`.
#[derive(Clone, Debug)]
pub struct LanDeviceConfig {
    pub id: DeviceId,
    pub spec: DeviceSpec,
    /// The secret could not be stored; the user has to enter it again.
    pub needs_secret: bool,
}

pub struct LanProvider {
    id: ProviderId,
    store: Arc<dyn SecretStore>,
    discovery: Option<Arc<dyn Discovery>>,
    devices: Mutex<Vec<Arc<LanDevice>>>,
    tx: broadcast::Sender<ProviderEvent>,
}

impl std::fmt::Debug for LanProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LanProvider")
            .field("devices", &lock(&self.devices).len())
            .finish_non_exhaustive()
    }
}

enum Stored {
    Ok,
    NeedsSecret,
}

impl LanProvider {
    pub fn new(store: Arc<dyn SecretStore>, discovery: Option<Arc<dyn Discovery>>) -> Self {
        let (tx, _) = broadcast::channel(EVENT_CAPACITY);
        Self {
            id: ProviderId::new("lan"),
            store,
            discovery,
            devices: Mutex::new(Vec::new()),
            tx,
        }
    }

    /// Restores persisted devices. Entries with a bad id or host are skipped with a warning.
    pub fn load(&self, configs: impl IntoIterator<Item = LanDeviceConfig>) {
        let mut loaded = Vec::new();
        for c in configs {
            let Some(uuid) = c.id.as_str().strip_prefix("lan:") else {
                tracing::warn!("skipping a LAN device with a foreign id");
                continue;
            };
            match LanDevice::new(uuid, c.spec, self.store.clone()) {
                Ok(d) => {
                    d.set_needs_secret(c.needs_secret);
                    loaded.push(Arc::new(d));
                }
                Err(e) => tracing::warn!(error = %e, "skipping an invalid LAN device"),
            }
        }
        *lock(&self.devices) = loaded;
        self.emit(ProviderEvent::DevicesChanged);
    }

    /// The configuration to persist, without secrets.
    pub fn configs(&self) -> Vec<LanDeviceConfig> {
        lock(&self.devices)
            .iter()
            .map(|d| LanDeviceConfig {
                id: d.id().clone(),
                spec: d.spec(),
                needs_secret: d.needs_secret(),
            })
            .collect()
    }

    pub fn device(&self, id: &DeviceId) -> Option<Arc<LanDevice>> {
        lock(&self.devices).iter().find(|d| d.id() == id).cloned()
    }

    fn emit(&self, ev: ProviderEvent) {
        // No subscriber is fine.
        let _ = self.tx.send(ev);
    }

    async fn store_secret(&self, r: CredentialRef, s: SecretString) -> Result<Stored, Error> {
        let store = self.store.clone();
        let res = tokio::task::spawn_blocking(move || store.set(&r, &s))
            .await
            .unwrap_or_else(|_| Err(SecretError::Unavailable("secret store task failed".into())));
        match res {
            Ok(()) => Ok(Stored::Ok),
            Err(SecretError::Unavailable(m)) => {
                tracing::warn!(reason = %m, "secret store unavailable; device needs its secret again");
                Ok(Stored::NeedsSecret)
            }
            Err(SecretError::NotFound) => Ok(Stored::NeedsSecret),
            Err(SecretError::TooLarge) => Err(Error::Protocol("secret is too large".into())),
        }
    }

    async fn apply_secret(
        &self,
        dev: &LanDevice,
        secret: Option<SecretString>,
    ) -> Result<(), Error> {
        let Some(secret) = secret else {
            return Ok(());
        };
        match self.store_secret(dev.credential_ref(), secret).await? {
            Stored::Ok => dev.set_needs_secret(false),
            Stored::NeedsSecret => dev.set_needs_secret(true),
        }
        Ok(())
    }
}

impl Provider for LanProvider {
    fn id(&self) -> &ProviderId {
        &self.id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            discovery: self.discovery.is_some(),
            add_device: true,
        }
    }

    fn devices(&self) -> BoxFuture<'_, Result<Vec<Arc<dyn Device>>, Error>> {
        Box::pin(async move {
            Ok(lock(&self.devices)
                .iter()
                .map(|d| d.clone() as Arc<dyn Device>)
                .collect())
        })
    }

    fn add_device(&self, spec: DeviceSpec) -> BoxFuture<'_, Result<Arc<dyn Device>, Error>> {
        Box::pin(async move {
            let uuid = uuid::Uuid::new_v4().to_string();
            let secret = spec.secret.clone();
            let dev = Arc::new(LanDevice::new(&uuid, spec, self.store.clone())?);
            self.apply_secret(&dev, secret).await?;
            lock(&self.devices).push(dev.clone());
            self.emit(ProviderEvent::DevicesChanged);
            if dev.needs_secret() {
                self.emit(ProviderEvent::DeviceUpdated(dev.id().clone()));
            }
            Ok(dev as Arc<dyn Device>)
        })
    }

    fn update_device<'a>(
        &'a self,
        id: &'a DeviceId,
        spec: DeviceSpec,
    ) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async move {
            let dev = self
                .device(id)
                .ok_or_else(|| Error::Protocol("unknown device".into()))?;
            let secret = spec.secret.clone();
            let previous = dev.spec();
            dev.update(spec)?;
            if let Err(e) = self.apply_secret(&dev, secret).await {
                // The secret was refused, so the store is untouched; keep the old settings too.
                if let Err(restore) = dev.update(previous) {
                    tracing::warn!(error = %restore, "could not restore the device settings");
                }
                return Err(e);
            }
            self.emit(ProviderEvent::DeviceUpdated(id.clone()));
            Ok(())
        })
    }

    fn remove_device<'a>(&'a self, id: &'a DeviceId) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async move {
            let removed = {
                let mut devices = lock(&self.devices);
                let before = devices.len();
                let mut gone = None;
                devices.retain(|d| {
                    let keep = d.id() != id;
                    if !keep {
                        gone = Some(d.clone());
                    }
                    keep
                });
                debug_assert!(devices.len() + usize::from(gone.is_some()) == before);
                gone
            };
            let Some(dev) = removed else {
                return Ok(());
            };
            let store = self.store.clone();
            let r = dev.credential_ref();
            let res = tokio::task::spawn_blocking(move || store.delete(&r)).await;
            match res {
                Ok(Ok(()) | Err(SecretError::NotFound)) => {}
                Ok(Err(e)) => tracing::warn!(error = %e, "could not delete the device secret"),
                Err(_) => tracing::warn!("could not delete the device secret"),
            }
            self.emit(ProviderEvent::DevicesChanged);
            Ok(())
        })
    }

    fn discovery(&self) -> Option<&dyn Discovery> {
        self.discovery.as_deref()
    }

    fn subscribe(&self) -> broadcast::Receiver<ProviderEvent> {
        self.tx.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use camdeck_core::ids::PresetKey;
    use camdeck_core::secret::InMemorySecretStore;
    use secrecy::ExposeSecret;

    use super::*;

    fn spec(host: &str, secret: Option<SecretString>) -> DeviceSpec {
        DeviceSpec {
            name: "Test".into(),
            host: host.into(),
            rtsp_port: 554,
            onvif_port: 80,
            username: Some("admin".into()),
            preset: PresetKey::new("ezviz-h8c"),
            main_path: None,
            sub_path: None,
            secret,
        }
    }

    #[tokio::test]
    async fn failed_secret_store_leaves_device_unchanged() {
        let store = Arc::new(InMemorySecretStore::new());
        let provider = LanProvider::new(store.clone(), None);
        let dev = provider
            .add_device(spec("192.168.1.20", Some(SecretString::from("FAKE-CODE"))))
            .await
            .unwrap();
        let id = dev.id().clone();
        let mut events = provider.subscribe();

        let too_big = SecretString::from("x".repeat(2561));
        let res = provider
            .update_device(&id, spec("192.168.1.99", Some(too_big)))
            .await;

        assert!(res.is_err());
        let lan = provider.device(&id).unwrap();
        assert_eq!(lan.spec().host, "192.168.1.20");
        let stored = store.get(&lan.credential_ref()).unwrap();
        assert_eq!(stored.expose_secret(), "FAKE-CODE");
        assert!(events.try_recv().is_err(), "no event for a failed update");
    }
}
