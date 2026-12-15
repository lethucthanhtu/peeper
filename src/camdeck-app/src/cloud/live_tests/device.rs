//! One simulated device on the live stack: its own session, key store, device id and clock.

use std::sync::Arc;

use camdeck_core::secret::InMemorySecretStore;
use camdeck_sync::keys::{DeviceId, KeyService};
use camdeck_sync::memory::MemoryKeyStore;
use camdeck_sync::records::envelope::{Binding, seal_record, seal_tombstone};
use camdeck_sync::records::open::{Opened, open_rows};
use camdeck_sync::records::{Hlc, HlcClock, Row};
use camdeck_sync::{Keyring, RecordKind};

use super::Step;
use super::stack::PlainHttp;
use crate::cloud::auth::Tokens;
use crate::cloud::directory::SupabaseDirectory;
use crate::cloud::records::{RecordTransport, SupabaseRecords};
use crate::cloud::session::Sessions;

/// One device on the shared account.
pub struct Device {
    pub sessions: Arc<Sessions>,
    pub dir: Arc<SupabaseDirectory>,
    pub records: SupabaseRecords,
    keys: MemoryKeyStore,
    id: String,
    clock: HlcClock,
}

impl Device {
    pub fn new(http: &Arc<PlainHttp>, tokens: Tokens) -> Step<Device> {
        let sessions = Arc::new(Sessions::new(
            http.clone(),
            Arc::new(InMemorySecretStore::new()),
        ));
        sessions.begin(tokens).map_err(|_| "session not stored")?;
        let id = uuid::Uuid::new_v4().to_string();
        Ok(Device {
            dir: Arc::new(SupabaseDirectory::new(sessions.clone())),
            records: SupabaseRecords::new(sessions.clone()),
            sessions,
            keys: MemoryKeyStore::new(),
            clock: HlcClock::new(&id, None).map_err(|e| format!("clock: {e:?}"))?,
            id,
        })
    }

    pub fn keys(&self) -> KeyService<'_> {
        KeyService::new(
            &*self.dir,
            &self.keys,
            DeviceId(self.id.clone()),
            format!("live-{}", &self.id[..8]),
        )
    }

    fn user(&self) -> Step<String> {
        self.records.user_id().ok_or_else(|| "no user".to_owned())
    }

    /// Seals a camera `payload` (or a tombstone for `None`) under a fresh stamp and writes it.
    pub fn write(
        &mut self,
        ring: &Keyring,
        id: &str,
        payload: Option<&[u8]>,
    ) -> Step<(Hlc, usize)> {
        self.write_kind(RecordKind::Camera, ring, id, payload)
    }

    /// Seals a `kind` record `payload` (or a tombstone for `None`) under a fresh stamp and
    /// writes it.
    pub fn write_kind(
        &mut self,
        kind: RecordKind,
        ring: &Keyring,
        id: &str,
        payload: Option<&[u8]>,
    ) -> Step<(Hlc, usize)> {
        let hlc = self.clock.stamp(now_ms());
        let stored = self.seal_put(kind, ring, id, &hlc, payload)?;
        Ok((hlc, stored))
    }

    /// Writes `payload` under an existing stamp; returns how many rows the server kept.
    pub fn put_at(&self, ring: &Keyring, id: &str, hlc: &Hlc, payload: &[u8]) -> Step<usize> {
        self.seal_put(RecordKind::Camera, ring, id, hlc, Some(payload))
    }

    fn seal_put(
        &self,
        kind: RecordKind,
        ring: &Keyring,
        id: &str,
        hlc: &Hlc,
        payload: Option<&[u8]>,
    ) -> Step<usize> {
        let user = self.user()?;
        let binding = Binding {
            kind,
            record_id: id,
            user_id: &user,
            hlc,
        };
        let sealed = match payload {
            Some(p) => seal_record(ring, binding, p),
            None => seal_tombstone(ring, binding),
        };
        let row = Row {
            record_id: id.to_owned(),
            kind: kind.as_str().to_owned(),
            hlc: hlc.to_string(),
            deleted: payload.is_none(),
            envelope: Some(sealed.map_err(|e| format!("seal: {e:?}"))?),
        };
        self.records.put(&[row]).map_err(|e| format!("put: {e:?}"))
    }

    /// Lists camera rows newer than `since`, fetches them and opens them with `ring`.
    pub fn pull(&mut self, ring: &Keyring, since: Option<&Hlc>) -> Step<Opened> {
        self.pull_kind(RecordKind::Camera, ring, since)
    }

    /// Lists rows newer than `since`, fetches them and opens those of `kind` with `ring`.
    pub fn pull_kind(
        &mut self,
        kind: RecordKind,
        ring: &Keyring,
        since: Option<&Hlc>,
    ) -> Step<Opened> {
        let since = since.map(ToString::to_string);
        let listed = self
            .records
            .list(since.as_deref())
            .map_err(|e| format!("list: {e:?}"))?;
        let ids: Vec<String> = listed.into_iter().map(|r| r.record_id).collect();
        let rows = self
            .records
            .fetch(&ids)
            .map_err(|e| format!("fetch: {e:?}"))?;
        let opened = open_rows(ring, &self.user()?, &rows, &[kind]);
        if let Some(max) = &opened.max_hlc {
            self.clock
                .observe(max, now_ms())
                .map_err(|e| format!("clock: {e:?}"))?;
        }
        Ok(opened)
    }
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

pub fn payload(name: &str) -> Vec<u8> {
    serde_json::json!({ "name": name, "group": "Outside" })
        .to_string()
        .into_bytes()
}
