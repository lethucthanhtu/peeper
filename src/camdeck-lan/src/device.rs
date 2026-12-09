//! One LAN camera: ONVIF when it answers, the brand URL preset when not.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, SystemTime};

use camdeck_core::area::DetectionArea;
use camdeck_core::caps::{
    AudioCaps, Capabilities, CapabilityKind, Codec, ControlCaps, DeviceInfo, LiveCaps, PtzCaps,
    SnapshotCaps, StreamId, StreamInfo,
};
use camdeck_core::error::Error;
use camdeck_core::ids::{CredentialRef, DeviceId, PresetId, PresetKey, SessionId};
use camdeck_core::secret::{AuthSecret, RtspAuth, SecretError, SecretStore, SecretString};
use camdeck_core::source::{RtspUrl, SourceDescriptor};
use camdeck_core::sync::lock;
use camdeck_core::traits::{
    BoxFuture, DetectionAreas, Device, DeviceSpec, Image, LiveStream, Preset, Ptz, PtzPosition,
    PtzVelocity, Snapshot, StreamSession,
};
use url::Url;

use crate::onvif::device::is_fatal;
use crate::onvif::parse::Profile;
use crate::onvif::ptz::{PtzQueue, PtzTarget};
use crate::onvif::{DEFAULT_TIMEOUT, OnvifClient, SecretSource};
use crate::presets::{UrlPreset, preset, preset_url};

const GENERIC: &str = "generic";

/// The preset of a spec, else the generic one.
pub(crate) fn preset_of(key: &PresetKey) -> Option<&'static UrlPreset> {
    preset(key).or_else(|| preset(&PresetKey::from(GENERIC)))
}

/// Rejects hosts that would change the meaning of a URL. Errors never echo the host.
pub(crate) fn check_host(host: &str) -> Result<String, Error> {
    let host = host.trim();
    if host.is_empty()
        || host.contains(['@', '/', '?', '#', '\\'])
        || host.contains(char::is_whitespace)
    {
        return Err(Error::Protocol("invalid camera host".into()));
    }
    Ok(if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    })
}

struct Conn {
    /// Never holds the secret.
    spec: DeviceSpec,
    client: Result<Arc<OnvifClient>, Error>,
    profiles: Option<Vec<Profile>>,
    snapshot: Option<Url>,
}

struct Inner {
    id: DeviceId,
    uuid: String,
    store: Arc<dyn SecretStore>,
    conn: Mutex<Conn>,
    caps: Mutex<Capabilities>,
    info: Mutex<DeviceInfo>,
    /// Shared with the ONVIF secret source, which must not read the store while it is set.
    needs_secret: Arc<AtomicBool>,
    /// The last probe could not tell whether the camera has PTZ.
    ptz_probe_failed: AtomicBool,
    /// An ONVIF PTZ command was rejected by the camera this session.
    ptz_runtime_failed: AtomicBool,
    ptz: OnceLock<PtzQueue>,
}

/// A LAN camera. Cloning shares the device.
#[derive(Clone)]
pub struct LanDevice {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for LanDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LanDevice")
            .field("id", &self.inner.id)
            .finish_non_exhaustive()
    }
}

impl LanDevice {
    /// `uuid` is the stable part of the id (`lan:<uuid>`) and of the credential reference.
    pub fn new(uuid: &str, spec: DeviceSpec, store: Arc<dyn SecretStore>) -> Result<Self, Error> {
        let spec = DeviceSpec {
            secret: None,
            ..spec
        };
        let needs_secret = Arc::new(AtomicBool::new(false));
        let conn = connect(uuid, spec, &store, &needs_secret)?;
        let inner = Inner {
            id: DeviceId::lan(uuid),
            uuid: uuid.to_owned(),
            caps: Mutex::new(default_caps(&conn.spec)),
            info: Mutex::new(default_info(&conn.spec)),
            conn: Mutex::new(conn),
            store,
            needs_secret,
            ptz_probe_failed: AtomicBool::new(false),
            ptz_runtime_failed: AtomicBool::new(false),
            ptz: OnceLock::new(),
        };
        Ok(Self {
            inner: Arc::new(inner),
        })
    }

    pub fn uuid(&self) -> &str {
        &self.inner.uuid
    }

    pub fn credential_ref(&self) -> CredentialRef {
        CredentialRef::lan(&self.inner.uuid)
    }

    /// The configuration, without the secret.
    pub fn spec(&self) -> DeviceSpec {
        lock(&self.inner.conn).spec.clone()
    }

    pub fn needs_secret(&self) -> bool {
        self.inner.needs_secret.load(Ordering::Acquire)
    }

    pub fn set_needs_secret(&self, v: bool) {
        self.inner.needs_secret.store(v, Ordering::Release);
    }

    /// The last probe failed before it could tell whether the camera has PTZ.
    pub fn ptz_probe_failed(&self) -> bool {
        self.inner.ptz_probe_failed.load(Ordering::Acquire)
    }

    fn set_ptz_probe_failed(&self, v: bool) {
        self.inner.ptz_probe_failed.store(v, Ordering::Release);
    }

    /// The camera rejected an ONVIF PTZ command this session (a SOAP fault or an
    /// unusable reply, not a timeout). PTZ then routes to the cloud twin when there is
    /// one. Cleared by [`Self::update`].
    pub fn ptz_runtime_failed(&self) -> bool {
        self.inner.ptz_runtime_failed.load(Ordering::Acquire)
    }

    pub fn mark_ptz_runtime_failed(&self) {
        self.inner.ptz_runtime_failed.store(true, Ordering::Release);
    }

    /// New host, ports, paths or preset. The id and the stored secret stay.
    pub fn update(&self, spec: DeviceSpec) -> Result<(), Error> {
        let spec = DeviceSpec {
            secret: None,
            ..spec
        };
        let conn = connect(
            &self.inner.uuid,
            spec,
            &self.inner.store,
            &self.inner.needs_secret,
        )?;
        *lock(&self.inner.caps) = default_caps(&conn.spec);
        *lock(&self.inner.info) = default_info(&conn.spec);
        *lock(&self.inner.conn) = conn;
        self.set_ptz_probe_failed(false);
        self.inner
            .ptz_runtime_failed
            .store(false, Ordering::Release);
        Ok(())
    }

    fn client(&self) -> Result<Arc<OnvifClient>, Error> {
        lock(&self.inner.conn).client.clone()
    }

    async fn profiles(&self, client: &OnvifClient) -> Result<Vec<Profile>, Error> {
        if let Some(p) = lock(&self.inner.conn).profiles.clone() {
            return Ok(p);
        }
        let p = client.profiles().await?;
        lock(&self.inner.conn).profiles = Some(p.clone());
        Ok(p)
    }

    fn mark_offline(&self, spec: &DeviceSpec, step: &str, e: &Error) -> Capabilities {
        tracing::warn!(step, error = %e, "capability probe: camera unreachable");
        self.set_ptz_probe_failed(true);
        let caps = Capabilities {
            probed_at: Some(SystemTime::now()),
            ..default_caps(spec)
        };
        lock(&self.inner.info).online = false;
        *lock(&self.inner.caps) = caps.clone();
        caps
    }

    /// Probes the camera. Every failed step logs one WARN line (step and error only; errors
    /// never carry URLs or secrets) and a failure that hides PTZ sets [`Self::ptz_probe_failed`].
    async fn probe_logged(&self) -> Result<Capabilities, Error> {
        let r = self.do_probe().await;
        if let Err(e) = &r {
            tracing::warn!(error = %e, "capability probe failed");
            self.set_ptz_probe_failed(true);
        }
        r
    }

    async fn do_probe(&self) -> Result<Capabilities, Error> {
        let client = self.client()?;
        let spec = self.spec();
        let unreachable = |e: &Error| matches!(e, Error::Offline { .. } | Error::Timeout);
        let mut ptz_failed = false;

        let info = match client.get_device_information().await {
            Ok(i) => Some(i),
            Err(e) if unreachable(&e) => {
                return Ok(self.mark_offline(&spec, "device information", &e));
            }
            Err(e) if is_fatal(&e) => return Err(e),
            Err(e) => {
                tracing::warn!(step = "device information", error = %e, "capability probe step failed");
                None
            }
        };
        let profiles = match client.profiles().await {
            Ok(p) => p,
            Err(e) if unreachable(&e) => return Ok(self.mark_offline(&spec, "profiles", &e)),
            Err(e) if is_fatal(&e) => return Err(e),
            Err(e) => {
                tracing::warn!(step = "profiles", error = %e, "capability probe step failed");
                ptz_failed = true;
                Vec::new()
            }
        };
        lock(&self.inner.conn).profiles = Some(profiles.clone());

        let streams = if profiles.is_empty() {
            preset_streams(&spec)
        } else {
            [StreamId::Main, StreamId::Sub]
                .into_iter()
                .zip(&profiles)
                .map(|(id, p)| StreamInfo {
                    id,
                    codec: p.codec,
                    width: p.width,
                    height: p.height,
                })
                .collect()
        };

        let (has_ptz_service, has_analytics_service) = match client.services().await {
            Ok(s) => (s.ptz.is_some(), s.analytics.is_some()),
            Err(e) => {
                tracing::warn!(step = "services", error = %e, "capability probe step failed");
                ptz_failed = true;
                (false, false)
            }
        };
        let ptz_profile = profiles.iter().find(|p| p.has_ptz);
        if has_ptz_service && ptz_profile.is_none() && !profiles.is_empty() {
            tracing::warn!(
                step = "profiles",
                count = profiles.len(),
                "capability probe: the camera has a PTZ service but no profile has a PTZ configuration"
            );
            ptz_failed = true;
        }
        let ptz = match ptz_profile {
            Some(p) if has_ptz_service => {
                let presets = match client.get_presets(&p.token).await {
                    Ok(_) => true,
                    Err(e) => {
                        tracing::warn!(step = "presets", error = %e, "capability probe step failed");
                        false
                    }
                };
                Some(PtzCaps {
                    continuous: true,
                    presets,
                    ..PtzCaps::default()
                })
            }
            _ => None,
        };

        let snapshot_url = match profiles.first() {
            Some(p) => match client.snapshot_uri(&p.token).await {
                Ok(u) => u,
                Err(e) => {
                    tracing::warn!(step = "snapshot", error = %e, "capability probe step failed");
                    None
                }
            },
            None => None,
        };
        let snapshot = snapshot_url
            .is_some()
            .then_some(SnapshotCaps { device_side: true });
        lock(&self.inner.conn).snapshot = snapshot_url;

        // The cell motion area is only flagged when it actually reads back.
        let detection_area = match analytics_token(&profiles) {
            Some(token) if has_analytics_service => match client.cell_motion_area(&token).await {
                Ok(_) => true,
                Err(e) => {
                    tracing::warn!(step = "detection area", error = %e, "capability probe step failed");
                    false
                }
            },
            _ => false,
        };

        let caps = Capabilities {
            live: Some(LiveCaps { streams }),
            ptz,
            snapshot,
            audio: audio_caps(&profiles),
            controls: ControlCaps {
                detection_area,
                detection_area_read_only: detection_area,
                ..ControlCaps::default()
            },
            probed_at: Some(SystemTime::now()),
            ..Capabilities::default()
        };
        {
            let non_empty = |s: String| Some(s).filter(|s| !s.trim().is_empty());
            let mut i = lock(&self.inner.info);
            i.online = true;
            if let Some(info) = info {
                i.manufacturer = non_empty(info.manufacturer);
                i.model = non_empty(info.model);
                i.firmware = non_empty(info.firmware);
                i.serial = Some(info.serial.trim().to_owned()).filter(|s| !s.is_empty());
            }
        }
        *lock(&self.inner.caps) = caps.clone();
        self.set_ptz_probe_failed(ptz_failed);
        Ok(caps)
    }

    /// The ONVIF stream URL of profile `idx`, moved onto the configured host and RTSP port.
    async fn onvif_stream(
        &self,
        idx: usize,
        spec: &DeviceSpec,
    ) -> Result<Option<OnvifStream>, Error> {
        let client = self.client()?;
        let profiles = self.profiles(&client).await?;
        let Some(profile) = profiles.get(idx) else {
            return Ok(None);
        };
        let (url, user) = client.stream_uri(&profile.token).await?;
        let mut url: Url = url.as_url().clone();
        let bad_host = || Error::Protocol("invalid camera host".into());
        let host = check_host(&spec.host)?;
        url.set_host(Some(&host)).map_err(|_| bad_host())?;
        url.set_port(Some(spec.rtsp_port)).map_err(|_| bad_host())?;
        Ok(Some(OnvifStream {
            url: RtspUrl::parse(url.as_str())?,
            user,
            codec: profile.codec,
        }))
    }

    async fn open_stream(&self, stream: StreamId) -> Result<StreamSession, Error> {
        let not_live = || Error::NotSupported {
            capability: CapabilityKind::Live,
        };
        let spec = self.spec();
        let (idx, override_path) = match &stream {
            StreamId::Main => (0, spec.main_path.clone()),
            StreamId::Sub => (1, spec.sub_path.clone()),
            StreamId::Other(_) => return Err(not_live()),
        };
        let preset = preset_of(&spec.preset).ok_or_else(not_live)?;
        let override_path = override_path.filter(|p| !p.trim().is_empty());

        let onvif = match override_path {
            Some(_) => None,
            None => match self.onvif_stream(idx, &spec).await {
                Ok(found) => found,
                Err(Error::Offline { .. } | Error::Timeout | Error::NotSupported { .. }) => None,
                Err(e) => return Err(e),
            },
        };
        let found = match onvif {
            Some(found) => found,
            None => {
                let template = match stream {
                    StreamId::Main => Some(preset.main.as_str()),
                    _ => preset.sub.as_deref(),
                };
                let has_path =
                    override_path.is_some() || template.is_some_and(|t| !t.trim().is_empty());
                if !has_path {
                    return Err(not_live());
                }
                OnvifStream {
                    url: preset_url(
                        preset,
                        &spec.host,
                        spec.rtsp_port,
                        &stream,
                        override_path.as_deref(),
                    )?,
                    user: None,
                    codec: None,
                }
            }
        };
        let username = spec
            .username
            .clone()
            .filter(|u| !u.is_empty())
            .or(found.user)
            .or_else(|| preset.default_user.clone());
        // While a new password is asked for, the stored one belongs to an old target: the stream
        // must not name it. An empty session secret opens as "no password" (and an ephemeral
        // secret typed by the user still overrides it).
        let secret = if self.needs_secret() {
            AuthSecret::Ephemeral(SecretString::from(String::new()))
        } else {
            AuthSecret::Ref(self.credential_ref())
        };
        Ok(StreamSession {
            id: SessionId::new(uuid::Uuid::new_v4().to_string()),
            source: SourceDescriptor::Rtsp {
                url: found.url,
                auth: Some(RtspAuth { username, secret }),
                codec_hint: found.codec,
                quirks: preset.quirks,
                expires_at: None,
            },
        })
    }

    fn ptz_queue(&self) -> Result<&PtzQueue, Error> {
        if let Some(q) = self.inner.ptz.get() {
            return Ok(q);
        }
        let weak: Weak<Inner> = Arc::downgrade(&self.inner);
        let target: PtzTarget = Arc::new(move || {
            let weak = weak.clone();
            Box::pin(async move {
                let inner = weak
                    .upgrade()
                    .ok_or_else(|| Error::Internal("device removed".into()))?;
                LanDevice { inner }.ptz_target().await
            })
        });
        let _ = self.inner.ptz.set(PtzQueue::spawn(target)?);
        self.inner
            .ptz
            .get()
            .ok_or_else(|| Error::Internal("PTZ queue".into()))
    }

    /// The client and the first PTZ-capable profile.
    async fn ptz_target(&self) -> Result<(Arc<OnvifClient>, String), Error> {
        let client = self.client()?;
        let token = self
            .profiles(&client)
            .await?
            .into_iter()
            .find(|p| p.has_ptz)
            .map(|p| p.token)
            .ok_or(Error::NotSupported {
                capability: CapabilityKind::Ptz,
            })?;
        Ok((client, token))
    }
}

struct OnvifStream {
    url: RtspUrl,
    user: Option<String>,
    codec: Option<Codec>,
}

/// Reads the stored password of a camera for the ONVIF client, per call. While `locked` is set
/// the stored password belongs to an old target, so it reads as missing.
fn stored_secret(
    store: &Arc<dyn SecretStore>,
    cref: CredentialRef,
    locked: &Arc<AtomicBool>,
) -> SecretSource {
    let store = store.clone();
    let locked = locked.clone();
    Arc::new(move || {
        let store = store.clone();
        let cref = cref.clone();
        let locked = locked.clone();
        Box::pin(async move {
            if locked.load(Ordering::Acquire) {
                return Err(SecretError::NotFound);
            }
            tokio::task::spawn_blocking(move || store.get(&cref))
                .await
                .unwrap_or_else(|_| {
                    Err(SecretError::Unavailable("secret store task failed".into()))
                })
        })
    })
}

/// Builds the ONVIF client of a spec. The secret is read from the store per call.
fn connect(
    uuid: &str,
    spec: DeviceSpec,
    store: &Arc<dyn SecretStore>,
    locked: &Arc<AtomicBool>,
) -> Result<Conn, Error> {
    let host = check_host(&spec.host)?;
    let user = spec
        .username
        .clone()
        .filter(|u| !u.is_empty())
        .or_else(|| preset_of(&spec.preset).and_then(|p| p.default_user.clone()));
    let secret = stored_secret(store, CredentialRef::lan(uuid), locked);
    let client = Url::parse(&format!(
        "http://{host}:{}/onvif/device_service",
        spec.onvif_port
    ))
    .map_err(|_| Error::Protocol("invalid camera host".into()))
    .and_then(|url| OnvifClient::new(url, user, secret, DEFAULT_TIMEOUT))
    .map(Arc::new);
    Ok(Conn {
        spec,
        client,
        profiles: None,
        snapshot: None,
    })
}

fn preset_streams(spec: &DeviceSpec) -> Vec<StreamInfo> {
    let Some(p) = preset_of(&spec.preset) else {
        return Vec::new();
    };
    let has = |path: &Option<String>, template: Option<&str>| {
        path.as_deref().is_some_and(|s| !s.trim().is_empty())
            || template.is_some_and(|t| !t.trim().is_empty())
    };
    let info = |id| StreamInfo {
        id,
        codec: None,
        width: None,
        height: None,
    };
    let mut streams = Vec::new();
    if has(&spec.main_path, Some(&p.main)) {
        streams.push(info(StreamId::Main));
    }
    if has(&spec.sub_path, p.sub.as_deref()) {
        streams.push(info(StreamId::Sub));
    }
    streams
}

/// Listen is offered when any ONVIF profile carries an audio configuration. Push-to-talk is
/// not shipped, so `talk` stays false.
fn audio_caps(profiles: &[Profile]) -> Option<AudioCaps> {
    profiles.iter().any(|p| p.has_audio).then_some(AudioCaps {
        listen: true,
        talk: false,
    })
}

/// The first profile's video analytics configuration token.
fn analytics_token(profiles: &[Profile]) -> Option<String> {
    profiles.iter().find_map(|p| p.analytics.clone())
}

fn default_caps(spec: &DeviceSpec) -> Capabilities {
    Capabilities {
        live: Some(LiveCaps {
            streams: preset_streams(spec),
        }),
        ..Capabilities::default()
    }
}

fn default_info(spec: &DeviceSpec) -> DeviceInfo {
    DeviceInfo {
        name: spec.name.clone(),
        manufacturer: None,
        model: None,
        firmware: None,
        serial: None,
        wifi_signal: None,
        online: false,
    }
}

impl Device for LanDevice {
    fn id(&self) -> &DeviceId {
        &self.inner.id
    }

    fn info(&self) -> DeviceInfo {
        lock(&self.inner.info).clone()
    }

    fn capabilities(&self) -> Capabilities {
        lock(&self.inner.caps).clone()
    }

    fn probe(&self) -> BoxFuture<'_, Result<Capabilities, Error>> {
        Box::pin(self.probe_logged())
    }

    fn live(&self) -> Option<&dyn LiveStream> {
        Some(self)
    }

    fn ptz(&self) -> Option<&dyn Ptz> {
        let has = lock(&self.inner.caps).ptz.is_some();
        has.then_some(self as &dyn Ptz)
    }

    fn snapshot(&self) -> Option<&dyn Snapshot> {
        let has = lock(&self.inner.caps)
            .snapshot
            .is_some_and(|s| s.device_side);
        has.then_some(self as &dyn Snapshot)
    }

    fn detection_area(&self) -> Option<&dyn DetectionAreas> {
        let has = lock(&self.inner.caps).controls.detection_area;
        has.then_some(self as &dyn DetectionAreas)
    }
}

/// ONVIF cell motion: read only. Writing needs `ModifyRules` with the whole rule, which
/// is not done here (see `docs/recon/detection-area.md`).
impl DetectionAreas for LanDevice {
    fn get(&self) -> BoxFuture<'_, Result<DetectionArea, Error>> {
        Box::pin(async move {
            let client = self.client()?;
            let profiles = self.profiles(&client).await?;
            let token = analytics_token(&profiles).ok_or(Error::NotSupported {
                capability: CapabilityKind::Other,
            })?;
            client.cell_motion_area(&token).await
        })
    }

    fn set(&self, _area: DetectionArea) -> BoxFuture<'_, Result<DetectionArea, Error>> {
        Box::pin(async {
            Err(Error::NotSupported {
                capability: CapabilityKind::Other,
            })
        })
    }
}

impl LiveStream for LanDevice {
    fn open(&self, stream: StreamId) -> BoxFuture<'_, Result<StreamSession, Error>> {
        Box::pin(self.open_stream(stream))
    }

    fn close<'a>(&'a self, _session: &'a SessionId) -> BoxFuture<'a, Result<(), Error>> {
        // RTSP sessions belong to the media pipeline; nothing to release here.
        Box::pin(async { Ok(()) })
    }
}

impl Ptz for LanDevice {
    fn continuous_move(
        &self,
        v: PtzVelocity,
        timeout: Duration,
    ) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async move { self.ptz_queue()?.continuous_move(v, timeout).await })
    }

    fn stop(&self) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async move { self.ptz_queue()?.stop().await })
    }

    fn presets(&self) -> BoxFuture<'_, Result<Vec<Preset>, Error>> {
        Box::pin(async move {
            let (client, token) = self.ptz_target().await?;
            client.get_presets(&token).await
        })
    }

    fn goto_preset<'a>(&'a self, id: &'a PresetId) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async move {
            let (client, token) = self.ptz_target().await?;
            client.goto_preset(&token, id).await
        })
    }

    fn set_preset<'a>(&'a self, name: Option<&'a str>) -> BoxFuture<'a, Result<PresetId, Error>> {
        Box::pin(async move {
            let (client, token) = self.ptz_target().await?;
            client.set_preset(&token, name).await
        })
    }

    fn position(&self) -> BoxFuture<'_, Result<PtzPosition, Error>> {
        Box::pin(async move {
            let (client, token) = self.ptz_target().await?;
            client.ptz_position(&token).await
        })
    }

    fn remove_preset<'a>(&'a self, id: &'a PresetId) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async move {
            let (client, token) = self.ptz_target().await?;
            client.remove_preset(&token, id).await
        })
    }
}

impl Snapshot for LanDevice {
    /// `max_width` is ignored: the device picks the size and core scales when needed.
    fn snapshot(&self, _max_width: Option<u32>) -> BoxFuture<'_, Result<Image, Error>> {
        Box::pin(async move {
            let url = lock(&self.inner.conn)
                .snapshot
                .clone()
                .ok_or(Error::NotSupported {
                    capability: CapabilityKind::Snapshot,
                })?;
            self.client()?.fetch_snapshot(&url).await
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use camdeck_core::caps::StreamId;
    use camdeck_core::ids::{CredentialRef, PresetKey};
    use camdeck_core::secret::{
        AuthSecret, InMemorySecretStore, SecretError, SecretStore, SecretString,
    };
    use camdeck_core::source::SourceDescriptor;
    use camdeck_core::traits::{Device, DeviceSpec};
    use secrecy::ExposeSecret;

    use super::{LanDevice, analytics_token, audio_caps, check_host, stored_secret};
    use crate::onvif::parse::Profile;

    fn profile(has_audio: bool) -> Profile {
        Profile {
            token: "P".to_owned(),
            width: None,
            height: None,
            codec: None,
            has_ptz: false,
            has_audio,
            analytics: None,
        }
    }

    #[test]
    fn analytics_token_is_the_first_profile_with_one() {
        assert_eq!(analytics_token(&[profile(false)]), None);
        let mut with = profile(false);
        with.analytics = Some("VA1".to_owned());
        assert_eq!(
            analytics_token(&[profile(true), with]).as_deref(),
            Some("VA1")
        );
    }

    #[test]
    fn audio_caps_follow_the_profiles() {
        assert_eq!(audio_caps(&[]), None);
        assert_eq!(audio_caps(&[profile(false), profile(false)]), None);
        let caps = audio_caps(&[profile(false), profile(true)]).unwrap();
        assert!(caps.listen);
        assert!(!caps.talk);
    }

    #[test]
    fn hosts_are_checked_and_ipv6_bracketed() {
        assert_eq!(check_host(" 192.168.1.20 ").unwrap(), "192.168.1.20");
        assert_eq!(check_host("fe80::1").unwrap(), "[fe80::1]");
        for bad in ["", "a@b", "a/b", "a?b", "a#b", "a b"] {
            assert!(check_host(bad).is_err(), "{bad}");
        }
    }

    fn spec() -> DeviceSpec {
        DeviceSpec {
            name: "Test".into(),
            host: "192.0.2.10".into(),
            rtsp_port: 554,
            onvif_port: 80,
            username: Some("admin".into()),
            preset: PresetKey::new("ezviz-h8c"),
            // An explicit path keeps `open_stream` off the network.
            main_path: Some("/live".into()),
            sub_path: None,
            secret: None,
        }
    }

    fn device_with_secret() -> (LanDevice, Arc<InMemorySecretStore>) {
        let store = Arc::new(InMemorySecretStore::new());
        let dev = LanDevice::new("u1", spec(), store.clone()).expect("device");
        store
            .set(&dev.credential_ref(), &SecretString::from("OLD-FAKE"))
            .expect("set");
        (dev, store)
    }

    async fn rtsp_secret(dev: &LanDevice) -> AuthSecret {
        let session = dev.open_stream(StreamId::Main).await.expect("session");
        match session.source {
            SourceDescriptor::Rtsp { auth, .. } => auth.expect("auth").secret,
            other => panic!("not RTSP: {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_stream_does_not_name_the_stored_password_while_a_new_one_is_asked_for() {
        let (dev, _store) = device_with_secret();
        assert!(matches!(rtsp_secret(&dev).await, AuthSecret::Ref(_)));
        dev.set_needs_secret(true);
        match rtsp_secret(&dev).await {
            AuthSecret::Ephemeral(s) => assert!(s.expose_secret().is_empty()),
            AuthSecret::Ref(r) => panic!("the stored password is named: {r:?}"),
        }
        dev.set_needs_secret(false);
        assert!(matches!(rtsp_secret(&dev).await, AuthSecret::Ref(_)));
    }

    #[tokio::test]
    async fn the_onvif_client_does_not_read_the_stored_password_while_one_is_asked_for() {
        let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
        let cref = CredentialRef::lan("u1");
        store
            .set(&cref, &SecretString::from("OLD-FAKE"))
            .expect("set");
        let locked = Arc::new(AtomicBool::new(false));
        let source = stored_secret(&store, cref, &locked);
        assert_eq!(source().await.expect("read").expose_secret(), "OLD-FAKE");
        locked.store(true, Ordering::Release);
        assert_eq!(source().await.err(), Some(SecretError::NotFound));
    }
}
