//! Provider and session seams (arch section 3).
//!
//! The traits are object-safe: async methods return [`BoxFuture`] (core has no
//! `async-trait` dependency). Implementors write `Box::pin(async move { .. })`.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::broadcast;
use url::Url;

use crate::area::DetectionArea;
use crate::caps::{
    CameraSettingKey, CameraSettingValue, Capabilities, DeviceInfo, EventKind, QuickControl,
    StorageCard, StreamId,
};
use crate::error::Error;
use crate::ids::{AlarmId, DeviceId, PresetId, PresetKey, ProviderId, SessionId};
use crate::secret::SecretString;
use crate::source::SourceDescriptor;

/// A boxed `Send` future, the return type of every async seam method.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Upper bound of what any device of a provider can do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProviderCapabilities {
    pub discovery: bool,
    pub add_device: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderHealth {
    Running,
    /// The provider is coming up: a bridge has started but its accounts have not finished
    /// connecting. Tiles show "Connecting" and open once it turns `Running` (ADR-0023).
    Starting,
    Unavailable {
        reason: String,
    },
    Incompatible,
    Disabled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderEvent {
    DevicesChanged,
    DeviceUpdated(DeviceId),
    Health(ProviderHealth),
    /// A bridge's `stream.ended` and why; the tile runner reopens the session and the tile
    /// shows the reason while it retries.
    StreamEnded(SessionId, StreamEndReason),
    /// A bridge's `stream.ended` with `reason == "auth"`; the tile runner asks for a verification code.
    StreamAuthFailed(SessionId),
    /// A new alarm (ADR-0016). The notification centre appends it and decides whether to
    /// toast, based on the user's per-camera/per-kind settings.
    Alarm(AlarmEvent),
}

/// Why a bridge ended a stream (`stream.ended` `reason`, bridge protocol §7), as far as the
/// tile can tell the user. `auth` has its own event ([`ProviderEvent::StreamAuthFailed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamEndReason {
    /// `offline`: the camera did not answer (asleep, unplugged, no network).
    Offline,
    /// `kicked`: another client took the stream or the account logged in elsewhere.
    Kicked,
    /// `expired`, `error`, a missing or unknown reason.
    Other,
}

impl StreamEndReason {
    /// Reads the wire `reason`; anything unknown is [`StreamEndReason::Other`].
    pub fn from_wire(reason: Option<&str>) -> Self {
        match reason {
            Some("offline") => Self::Offline,
            Some("kicked") => Self::Kicked,
            _ => Self::Other,
        }
    }
}

/// One alarm as the app sees it, independent of brand (ADR-0016).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlarmEvent {
    pub id: AlarmId,
    pub device_id: DeviceId,
    pub kind: EventKind,
    pub at: std::time::SystemTime,
    pub has_picture: bool,
}

/// A device the user entered by hand (or edited). `Debug` never shows the secret.
#[derive(Clone, Debug)]
pub struct DeviceSpec {
    pub name: String,
    pub host: String,
    pub rtsp_port: u16,
    pub onvif_port: u16,
    pub username: Option<String>,
    pub preset: PresetKey,
    pub main_path: Option<String>,
    pub sub_path: Option<String>,
    /// New secret to store; `None` keeps the existing one.
    pub secret: Option<SecretString>,
}

pub trait Provider: Send + Sync {
    fn id(&self) -> &ProviderId;
    /// Upper bound of what any device of this provider can do.
    fn capabilities(&self) -> ProviderCapabilities;
    /// Devices this provider currently knows (config for `lan`, `devices.list` for bridges).
    fn devices(&self) -> BoxFuture<'_, Result<Vec<Arc<dyn Device>>, Error>>;
    /// Add a device the user entered by hand. Bridges return `NotSupported`.
    fn add_device(&self, spec: DeviceSpec) -> BoxFuture<'_, Result<Arc<dyn Device>, Error>>;
    /// Change non-secret fields (name, host, ports, preset, username) in place.
    fn update_device<'a>(
        &'a self,
        id: &'a DeviceId,
        spec: DeviceSpec,
    ) -> BoxFuture<'a, Result<(), Error>>;
    fn remove_device<'a>(&'a self, id: &'a DeviceId) -> BoxFuture<'a, Result<(), Error>>;
    fn discovery(&self) -> Option<&dyn Discovery> {
        None
    }
    /// Device and health changes. The channel never closes while the provider lives.
    fn subscribe(&self) -> broadcast::Receiver<ProviderEvent>;
}

pub trait Device: Send + Sync {
    fn id(&self) -> &DeviceId;
    fn info(&self) -> DeviceInfo;
    /// Last probed set; cheap, no I/O.
    fn capabilities(&self) -> Capabilities;
    /// Probe the device and store the result.
    fn probe(&self) -> BoxFuture<'_, Result<Capabilities, Error>>;
    fn live(&self) -> Option<&dyn LiveStream> {
        None
    }
    fn ptz(&self) -> Option<&dyn Ptz> {
        None
    }
    fn snapshot(&self) -> Option<&dyn Snapshot> {
        None
    }
    fn playback(&self) -> Option<&dyn Playback> {
        None
    }
    fn events(&self) -> Option<&dyn Events> {
        None
    }
    /// Present when the device flags at least one [`QuickControl`].
    fn quick_controls(&self) -> Option<&dyn QuickControls> {
        None
    }
    /// Present when the device flags at least one [`CameraSettingKey`].
    fn camera_settings(&self) -> Option<&dyn CameraSettings> {
        None
    }
    /// Present when the device flags `detection_area` in `ControlCaps`.
    fn detection_area(&self) -> Option<&dyn DetectionAreas> {
        None
    }
    /// Present when the device flags reboot or storage in `DeviceSettingsCaps`.
    fn maintenance(&self) -> Option<&dyn Maintenance> {
        None
    }
}

/// An open stream: where media pulls from. The provider never touches media bytes.
#[derive(Clone, Debug)]
pub struct StreamSession {
    pub id: SessionId,
    pub source: SourceDescriptor,
}

pub trait LiveStream: Send + Sync {
    fn open(&self, stream: StreamId) -> BoxFuture<'_, Result<StreamSession, Error>>;
    fn close<'a>(&'a self, session: &'a SessionId) -> BoxFuture<'a, Result<(), Error>>;
}

/// One recorded time span returned by `Playback::list`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaybackSegment {
    pub from: std::time::SystemTime,
    pub to: std::time::SystemTime,
}

/// Storage source for recorded video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackSource {
    Sd,
    Cloud,
}

pub trait Playback: Send + Sync {
    fn list(
        &self,
        from: std::time::SystemTime,
        to: std::time::SystemTime,
        source: PlaybackSource,
    ) -> BoxFuture<'_, Result<Vec<PlaybackSegment>, Error>>;
    fn open(
        &self,
        from: std::time::SystemTime,
        to: std::time::SystemTime,
        source: PlaybackSource,
    ) -> BoxFuture<'_, Result<StreamSession, Error>>;
    fn close<'a>(&'a self, session: &'a SessionId) -> BoxFuture<'a, Result<(), Error>>;
}

/// What a tile session holds instead of a fixed descriptor: it can ask for a fresh
/// source at any time. The app builds one per tile; media never sees Provider or Device.
pub trait SourceOpener: Send + Sync {
    fn open(&self) -> BoxFuture<'_, Result<StreamSession, Error>>;
    /// Best effort; errors are logged by the implementor.
    fn close<'a>(&'a self, session: &'a SessionId) -> BoxFuture<'a, ()>;

    /// Whether the provider currently lists the camera as online. `None` when it cannot say
    /// (a LAN camera has no such status). A tile does not retry a camera that is `Some(false)`
    /// on a timer; it waits for the list to say `Some(true)` or for the user to retry.
    fn device_online(&self) -> BoxFuture<'_, Option<bool>> {
        Box::pin(async { None })
    }
}

/// Continuous PTZ velocity, each axis in `-1.0..=1.0`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PtzVelocity {
    pub pan: f32,
    pub tilt: f32,
    pub zoom: f32,
}

impl PtzVelocity {
    /// Clamps each axis to `-1.0..=1.0`; NaN becomes 0 (no movement).
    pub fn clamped(pan: f32, tilt: f32, zoom: f32) -> Self {
        fn c(v: f32) -> f32 {
            if v.is_nan() { 0.0 } else { v.clamp(-1.0, 1.0) }
        }
        Self {
            pan: c(pan),
            tilt: c(tilt),
            zoom: c(zoom),
        }
    }
}

/// A device-reported PTZ position in ONVIF generic position space: `pan` and `tilt` in
/// `-1.0..=1.0`, `zoom` in `0.0..=1.0` when the lens reports it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PtzPosition {
    pub pan: f32,
    pub tilt: f32,
    pub zoom: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub id: PresetId,
    pub name: String,
    /// Where the preset points, when the device reports it.
    pub position: Option<PtzPosition>,
}

pub trait Ptz: Send + Sync {
    /// Starts a continuous move at `v` and returns once the device has taken it.
    ///
    /// `timeout` is the safety net: the longest the camera may keep moving with no further
    /// command. An adapter hands it to the device (ONVIF `Timeout`, a bridge's `timeout_ms`) or,
    /// when the device has no such field, ends the move itself once it has passed, so a lost
    /// `stop` cannot leave the camera turning. Callers send `stop` when they are done and pick
    /// a `timeout` only a little longer than the move they want. A caller may leave its `stop`
    /// out only when a newer command has taken the camera over; the timeout then ends the move.
    fn continuous_move(
        &self,
        v: PtzVelocity,
        timeout: Duration,
    ) -> BoxFuture<'_, Result<(), Error>>;
    fn stop(&self) -> BoxFuture<'_, Result<(), Error>>;
    /// `NotSupported` unless the device's `PtzCaps::presets`.
    fn presets(&self) -> BoxFuture<'_, Result<Vec<Preset>, Error>>;
    fn goto_preset<'a>(&'a self, id: &'a PresetId) -> BoxFuture<'a, Result<(), Error>>;
    /// Saves the current position as a new preset and returns its token.
    fn set_preset<'a>(&'a self, _name: Option<&'a str>) -> BoxFuture<'a, Result<PresetId, Error>> {
        Box::pin(async {
            Err(Error::NotSupported {
                capability: crate::caps::CapabilityKind::Ptz,
            })
        })
    }
    /// The current pan/tilt/zoom position. `NotSupported` when the device does not report
    /// a usable position.
    fn position(&self) -> BoxFuture<'_, Result<PtzPosition, Error>> {
        Box::pin(async {
            Err(Error::NotSupported {
                capability: crate::caps::CapabilityKind::Ptz,
            })
        })
    }
    /// Removes an existing preset from the device.
    fn remove_preset<'a>(&'a self, _id: &'a PresetId) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async {
            Err(Error::NotSupported {
                capability: crate::caps::CapabilityKind::Ptz,
            })
        })
    }
    /// Renames an existing preset on the camera or cloud without moving it, when supported.
    /// Providers whose protocol cannot rename without overwriting the saved position (such as
    /// ONVIF `SetPreset`) leave the default `NotSupported`, so the app keeps the name locally.
    fn rename_preset<'a>(
        &'a self,
        _id: &'a PresetId,
        _name: &'a str,
    ) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async {
            Err(Error::NotSupported {
                capability: crate::caps::CapabilityKind::Ptz,
            })
        })
    }
    /// Centres the camera on normalized video coordinates (`x`, `y` in `0.0..=1.0`,
    /// `(0, 0)` top-left and `(1, 1)` bottom-right). `NotSupported` unless
    /// `PtzCaps::tap_to_point`.
    fn point(&self, _x: f32, _y: f32) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async {
            Err(Error::NotSupported {
                capability: crate::caps::CapabilityKind::Ptz,
            })
        })
    }
}

/// An encoded image. `Debug` shows only the type and size.
#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Image")
            .field("mime", &self.mime)
            .field("len", &self.bytes.len())
            .finish()
    }
}

pub trait Snapshot: Send + Sync {
    /// Device-side snapshot (ONVIF GetSnapshotUri, bridge `snapshot.get`). Optional:
    /// the default snapshot path encodes a decoded frame.
    fn snapshot(&self, max_width: Option<u32>) -> BoxFuture<'_, Result<Image, Error>>;
}

/// On/off quick controls (privacy, tracking, siren, alarm light, picture flip). Each call
/// is `NotSupported` unless the device's `ControlCaps` flags the control.
pub trait QuickControls: Send + Sync {
    /// The current state.
    fn get(&self, control: QuickControl) -> BoxFuture<'_, Result<bool, Error>>;
    /// Turns the control on or off and returns the state now in effect.
    fn set(&self, control: QuickControl, on: bool) -> BoxFuture<'_, Result<bool, Error>>;
}

/// Detection and night vision camera settings. Each call is `NotSupported` unless the
/// device's `ControlCaps` flags the setting.
pub trait CameraSettings: Send + Sync {
    /// Reads the current setting value.
    fn get(&self, key: CameraSettingKey) -> BoxFuture<'_, Result<CameraSettingValue, Error>>;
    /// Updates the setting and returns the value now in effect.
    fn set(
        &self,
        key: CameraSettingKey,
        value: CameraSettingValue,
    ) -> BoxFuture<'_, Result<CameraSettingValue, Error>>;
}

/// The alert detection area (ADR-0027). Each call is `NotSupported` unless the device's
/// `ControlCaps` flags `detection_area`.
pub trait DetectionAreas: Send + Sync {
    /// Reads the area the camera uses now.
    fn get(&self) -> BoxFuture<'_, Result<DetectionArea, Error>>;
    /// Writes the whole area and returns the area now in effect. The grid size must match
    /// the one [`Self::get`] returned; on any error the camera keeps its previous area.
    fn set(&self, area: DetectionArea) -> BoxFuture<'_, Result<DetectionArea, Error>>;
}

/// Device housekeeping: remote reboot and storage status. Each call is `NotSupported`
/// unless the device's `DeviceSettingsCaps` flags it.
pub trait Maintenance: Send + Sync {
    /// Asks the device to restart. Returns once the cloud accepted the request; the
    /// device then drops offline for a while.
    fn reboot(&self) -> BoxFuture<'_, Result<(), Error>>;
    /// The state of each storage card. Empty when the device reports no slot.
    fn storage(&self) -> BoxFuture<'_, Result<Vec<StorageCard>, Error>>;
}

/// A device's alarm history (ADR-0016). New alarms arrive as `ProviderEvent::Alarm`;
/// `list`/`picture` are for the notification centre's history panel and are pull-based.
pub trait Events: Send + Sync {
    /// Up to `limit` alarms strictly older than `before` (or the newest if `before` is
    /// `None`), newest first.
    fn list(
        &self,
        limit: u32,
        before: Option<std::time::SystemTime>,
    ) -> BoxFuture<'_, Result<Vec<AlarmEvent>, Error>>;
    /// Alarms with `from <= at < to`, newest first, at most `limit` (ADR-0037). The
    /// default asks [`Events::list`] for the alarms before `to` and filters, which only
    /// reaches as far back as that list does; a provider that can read the vendor's own
    /// alarm list for a range overrides it, so alarms from before the app started appear.
    fn range(
        &self,
        from: std::time::SystemTime,
        to: std::time::SystemTime,
        limit: u32,
    ) -> BoxFuture<'_, Result<Vec<AlarmEvent>, Error>> {
        Box::pin(async move {
            let all = self.list(limit, Some(to)).await?;
            Ok(all
                .into_iter()
                .filter(|a| from <= a.at && a.at < to)
                .collect())
        })
    }
    /// The still picture for one alarm. `NotSupported` if `AlarmEvent::has_picture` was false.
    fn picture<'a>(&'a self, id: &'a AlarmId) -> BoxFuture<'a, Result<Image, Error>>;
}

pub trait Discovery: Send + Sync {
    /// One scan round; results are candidates, not devices, until the user adds them.
    fn scan(&self, timeout: Duration) -> BoxFuture<'_, Result<Vec<DiscoveredDevice>, Error>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredDevice {
    /// ONVIF XAddr.
    pub endpoint: Url,
    pub manufacturer: Option<String>,
    pub model: Option<String>,
    pub name: Option<String>,
    /// From GetDeviceInformation; used by the importer match.
    pub serial: Option<String>,
    /// Chosen from the manufacturer.
    pub suggested_preset: Option<PresetKey>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caps::CapabilityKind;

    #[test]
    fn ptz_velocity_clamps() {
        let v = PtzVelocity::clamped(2.0, -3.0, 0.5);
        assert_eq!(v.pan, 1.0);
        assert_eq!(v.tilt, -1.0);
        assert_eq!(v.zoom, 0.5);
        assert_eq!(PtzVelocity::clamped(f32::NAN, 0.0, 0.0).pan, 0.0);
    }

    struct BarePtz;

    impl Ptz for BarePtz {
        fn continuous_move(
            &self,
            _v: PtzVelocity,
            _timeout: Duration,
        ) -> BoxFuture<'_, Result<(), Error>> {
            Box::pin(async { Ok(()) })
        }
        fn stop(&self) -> BoxFuture<'_, Result<(), Error>> {
            Box::pin(async { Ok(()) })
        }
        fn presets(&self) -> BoxFuture<'_, Result<Vec<Preset>, Error>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn goto_preset<'a>(&'a self, _id: &'a PresetId) -> BoxFuture<'a, Result<(), Error>> {
            Box::pin(async { Ok(()) })
        }
    }

    #[tokio::test]
    async fn position_defaults_to_not_supported() {
        assert!(matches!(
            BarePtz.position().await,
            Err(Error::NotSupported {
                capability: CapabilityKind::Ptz
            })
        ));
    }

    #[tokio::test]
    async fn rename_preset_defaults_to_not_supported() {
        assert!(matches!(
            BarePtz.rename_preset(&PresetId::from("1"), "Gate").await,
            Err(Error::NotSupported {
                capability: CapabilityKind::Ptz
            })
        ));
    }

    fn spec(secret: Option<&str>) -> DeviceSpec {
        DeviceSpec {
            name: "Cổng trước".into(),
            host: "192.168.1.20".into(),
            rtsp_port: 554,
            onvif_port: 80,
            username: Some("admin".into()),
            preset: PresetKey::from("ezviz-h8c"),
            main_path: None,
            sub_path: None,
            secret: secret.map(SecretString::from),
        }
    }

    #[test]
    fn device_spec_debug_hides_secret() {
        assert!(!format!("{:?}", spec(Some("FAKE-CODE-123"))).contains("FAKE-CODE-123"));
    }

    struct NullProvider {
        id: ProviderId,
        tx: broadcast::Sender<ProviderEvent>,
    }

    impl Provider for NullProvider {
        fn id(&self) -> &ProviderId {
            &self.id
        }
        fn capabilities(&self) -> ProviderCapabilities {
            ProviderCapabilities::default()
        }
        fn devices(&self) -> BoxFuture<'_, Result<Vec<Arc<dyn Device>>, Error>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn add_device(&self, _spec: DeviceSpec) -> BoxFuture<'_, Result<Arc<dyn Device>, Error>> {
            Box::pin(async {
                Err(Error::NotSupported {
                    capability: CapabilityKind::Other,
                })
            })
        }
        fn update_device<'a>(
            &'a self,
            id: &'a DeviceId,
            _spec: DeviceSpec,
        ) -> BoxFuture<'a, Result<(), Error>> {
            Box::pin(async move {
                let _ = self.tx.send(ProviderEvent::DeviceUpdated(id.clone()));
                Ok(())
            })
        }
        fn remove_device<'a>(&'a self, _id: &'a DeviceId) -> BoxFuture<'a, Result<(), Error>> {
            Box::pin(async { Ok(()) })
        }
        fn subscribe(&self) -> broadcast::Receiver<ProviderEvent> {
            self.tx.subscribe()
        }
    }

    #[tokio::test]
    async fn provider_is_object_safe_and_broadcasts() {
        let (tx, _) = broadcast::channel(8);
        let p: Arc<dyn Provider> = Arc::new(NullProvider {
            id: ProviderId::from("lan"),
            tx,
        });
        let mut rx = p.subscribe();
        assert!(p.devices().await.unwrap().is_empty());
        assert!(p.discovery().is_none());
        assert!(p.add_device(spec(None)).await.is_err());
        let id = DeviceId::lan("u1");
        p.update_device(&id, spec(None)).await.unwrap();
        assert_eq!(rx.recv().await.unwrap(), ProviderEvent::DeviceUpdated(id));
    }
}
