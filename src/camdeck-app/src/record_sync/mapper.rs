//! The allowlist between the local config and record payloads (ADR-0063, "Never synced").
//!
//! Only the fields named in [`CameraPayload`], [`PrefsPayload`] and [`BridgeAccountPayload`]
//! ever leave the device; a new config field is not synced until someone adds it here on purpose.
//! Payloads are JSON with a `schema` number; a payload this build cannot use (newer schema, bad
//! values) is left alone.

use camdeck_config::model::{
    AccentPref, CameraAccount, CameraConfig, Config, DetectionConfig, DndSchedule, LanguagePref,
    ListMode, PresetViewMode, ThemePref,
};
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId, ProviderKind};
use camdeck_sync::RecordKind;
use camdeck_sync::records::merge::{Change, Codec, LocalItem};
use serde::{Deserialize, Serialize};

use super::bridge_account::{self, BridgeAccountPayload};

/// Payload schema this build writes and reads.
pub const SCHEMA: u32 = 1;

/// Whether camera addresses (host, ports, user name, stream paths) sync. Passwords sync apart,
/// as [`RecordKind::Secret`] (see [`secret`](super::secret)).
pub const SYNC_CAMERA_ADDRESSES: bool = true;

/// Local id of the one `prefs` item.
pub const PREFS_ID: &str = "prefs";

/// The config kinds this build syncs. Camera passwords add [`RecordKind::Secret`] when they sync.
pub const KINDS: &[RecordKind] = &[
    RecordKind::Camera,
    RecordKind::Prefs,
    RecordKind::BridgeAccount,
];

/// Longest text field a payload may carry; longer values are refused as unusable.
const MAX_TEXT: usize = 512;

/// Most notification kinds a payload may list.
const MAX_KINDS: usize = 64;

/// A camera as it syncs. `needs_secret` is not here: whether a password is stored is a fact about
/// each device's credential store.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraPayload {
    pub schema: u32,
    pub device_id: String,
    pub name: String,
    pub provider: ProviderId,
    pub preset: PresetKey,
    #[serde(default)]
    pub group: String,
    /// Present while [`SYNC_CAMERA_ADDRESSES`] is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<Address>,
    /// The cloud account of a bridge camera (ADR-0084). Older builds ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<CameraAccount>,
}

/// Where a camera is reached. Never holds a password.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Address {
    pub host: String,
    pub rtsp_port: u16,
    pub onvif_port: u16,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub main_path: Option<String>,
    #[serde(default)]
    pub sub_path: Option<String>,
}

/// The app preferences that follow the account.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrefsPayload {
    pub schema: u32,
    pub ui: UiPrefs,
    pub notifications: NotificationPrefs,
    pub detection: DetectionPrefs,
}

/// Synced part of `[ui]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiPrefs {
    pub language: LanguagePref,
    pub theme: ThemePref,
    pub accent: AccentPref,
    pub list_mode: ListMode,
    pub preset_view_mode: PresetViewMode,
}

/// Synced part of `[notifications]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationPrefs {
    pub kinds: Vec<String>,
    pub off_kinds: Vec<String>,
    #[serde(default)]
    pub dnd: Option<DndSchedule>,
}

/// Synced part of `[detection]`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DetectionPrefs {
    pub fps: f32,
    pub motion_sensitivity: f32,
    pub notify: bool,
    pub highlight_border: bool,
}

fn text_ok(s: &str) -> bool {
    s.len() <= MAX_TEXT
}

fn opt_ok(s: &Option<String>) -> bool {
    s.as_deref().is_none_or(text_ok)
}

/// Whether `id` has the shape `provider` gives its cameras: `lan:<uuid>` for LAN (letters,
/// digits, `-` and `_` only, as it names a stored password) and `bridge:<bridge>:<vendor id>`
/// for that bridge. A record cannot claim one provider with the id of another.
pub(super) fn id_fits(id: &DeviceId, provider: &ProviderId) -> bool {
    let Some(kind) = provider.kind() else {
        return false;
    };
    match kind {
        ProviderKind::Lan => id.as_str().strip_prefix("lan:").is_some_and(|u| {
            !u.is_empty()
                && u.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        }),
        bridge => {
            id.kind().as_ref() == Some(&bridge)
                && id
                    .bridge_parts()
                    .is_some_and(|(_, vendor)| !vendor.is_empty())
        }
    }
}

impl CameraPayload {
    /// The payload of a configured camera.
    pub fn of(c: &CameraConfig) -> CameraPayload {
        CameraPayload {
            schema: SCHEMA,
            device_id: c.id.as_str().to_owned(),
            name: c.name.clone(),
            provider: c.provider.clone(),
            preset: c.preset.clone(),
            group: c.group.clone(),
            address: SYNC_CAMERA_ADDRESSES.then(|| Address {
                host: c.host.clone(),
                rtsp_port: c.rtsp_port,
                onvif_port: c.onvif_port,
                username: c.username.clone(),
                main_path: c.main_path.clone(),
                sub_path: c.sub_path.clone(),
            }),
            account: None,
        }
    }

    fn usable(&self) -> bool {
        self.schema == SCHEMA
            && id_fits(&DeviceId::new(self.device_id.as_str()), &self.provider)
            && [&self.device_id, &self.name, &self.group]
                .iter()
                .all(|s| text_ok(s))
            && text_ok(self.provider.as_str())
            && text_ok(self.preset.as_str())
            && self.address.as_ref().is_none_or(|a| {
                text_ok(&a.host)
                    && opt_ok(&a.username)
                    && opt_ok(&a.main_path)
                    && opt_ok(&a.sub_path)
            })
    }

    /// Write this payload over `local`, or make a new camera when there is none, under `id`:
    /// the camera the merge chose, whatever id the payload names. A new camera
    /// asks for its password, and so does one whose host, ports or user name changed: the
    /// password stored here belongs to the old target and must not be sent to the new one.
    /// Otherwise the password switch is kept as it is here. Without an address the local one
    /// is kept.
    pub fn into_camera(self, id: &DeviceId, local: Option<&CameraConfig>) -> CameraConfig {
        let id = id.clone();
        let mut c = match local {
            Some(l) => l.clone(),
            None => {
                let mut c = CameraConfig::new(
                    id.clone(),
                    "",
                    self.provider.clone(),
                    self.preset.clone(),
                    "",
                );
                c.needs_secret = self.provider.is_lan();
                c
            }
        };
        c.id = id;
        c.name = self.name;
        c.provider = self.provider;
        c.preset = self.preset;
        // Tidied the way the app tidies a typed group, so the marker expects what is kept.
        c.group = crate::state::clean_group(&self.group).unwrap_or_default();
        if let Some(a) = self.address {
            c.host = a.host;
            c.rtsp_port = a.rtsp_port;
            c.onvif_port = a.onvif_port;
            c.username = a.username;
            c.main_path = a.main_path;
            c.sub_path = a.sub_path;
        }
        // A camera that now reaches another login must not reuse the password of the old one.
        // Only a LAN camera waits for a password; a cloud one signs in through its account
        // (ADR-0084).
        if !c.provider.is_lan() {
            c.needs_secret = false;
        } else if local.is_some_and(|l| !same_login(l, &c)) {
            c.needs_secret = true;
        }
        c
    }
}

/// Whether `a` and `b` reach one login: provider, preset, host, ports and user name. A stored
/// password is only good for the login it was typed for.
pub(super) fn same_login(a: &CameraConfig, b: &CameraConfig) -> bool {
    a.provider == b.provider
        && a.preset == b.preset
        && a.host == b.host
        && a.rtsp_port == b.rtsp_port
        && a.onvif_port == b.onvif_port
        && a.username == b.username
}

impl Address {
    /// The key two devices match one camera by when their ids differ. It names every field that
    /// picks the stream (provider, preset, host, ports, user, stream paths), so the channels of
    /// one NVR, which share a host and port, keep apart. It is only compared on this device and
    /// never sent anywhere.
    fn natural_key(&self, provider: &ProviderId, preset: &PresetKey) -> String {
        format!(
            "addr:{}|{}|{}|{}|{}|{}|{}|{}",
            provider.as_str(),
            self.host,
            self.rtsp_port,
            self.onvif_port,
            self.username.as_deref().unwrap_or(""),
            preset.as_str(),
            self.main_path.as_deref().unwrap_or(""),
            self.sub_path.as_deref().unwrap_or(""),
        )
    }
}

impl PrefsPayload {
    /// The synced preferences of `cfg`.
    pub fn of(cfg: &Config) -> PrefsPayload {
        PrefsPayload {
            schema: SCHEMA,
            ui: UiPrefs {
                language: cfg.ui.language,
                theme: cfg.ui.theme,
                accent: cfg.ui.accent,
                list_mode: cfg.ui.list_mode,
                preset_view_mode: cfg.ui.preset_view_mode,
            },
            notifications: NotificationPrefs {
                kinds: cfg.notifications.kinds.clone(),
                off_kinds: cfg.notifications.off_kinds.clone(),
                dnd: cfg.notifications.dnd,
            },
            detection: DetectionPrefs {
                fps: cfg.detection.fps,
                motion_sensitivity: cfg.detection.motion_sensitivity,
                notify: cfg.detection.notify,
                highlight_border: cfg.detection.highlight_border,
            },
        }
    }

    fn usable(&self) -> bool {
        let n = &self.notifications;
        let d = &self.detection;
        let time_ok = |(h, m): (u8, u8)| h < 24 && m < 60;
        self.schema == SCHEMA
            && n.kinds.len() <= MAX_KINDS
            && n.off_kinds.len() <= MAX_KINDS
            && n.kinds.iter().chain(&n.off_kinds).all(|k| text_ok(k))
            && n.dnd.is_none_or(|s| time_ok(s.start) && time_ok(s.end))
            && d.fps.is_finite()
            && DetectionConfig::FPS.contains(&d.fps)
            && d.motion_sensitivity.is_finite()
            && (0.0..=1.0).contains(&d.motion_sensitivity)
    }

    /// Write these preferences into `cfg`; every other field stays.
    pub fn apply_to(self, cfg: &mut Config) {
        cfg.ui.language = self.ui.language;
        cfg.ui.theme = self.ui.theme;
        cfg.ui.accent = self.ui.accent;
        cfg.ui.list_mode = self.ui.list_mode;
        cfg.ui.preset_view_mode = self.ui.preset_view_mode;
        cfg.notifications.kinds = self.notifications.kinds;
        cfg.notifications.off_kinds = self.notifications.off_kinds;
        cfg.notifications.dnd = self.notifications.dnd;
        cfg.detection.fps = self.detection.fps;
        cfg.detection.motion_sensitivity = self.detection.motion_sensitivity;
        cfg.detection.notify = self.detection.notify;
        cfg.detection.highlight_border = self.detection.highlight_border;
    }
}

/// A payload read back, when this build can use it.
#[derive(Clone, Debug, PartialEq)]
pub enum Decoded {
    Camera(CameraPayload),
    Prefs(PrefsPayload),
    BridgeAccount(BridgeAccountPayload),
}

/// Read a payload of `kind`. `None` when it is malformed, of another schema or out of range.
pub fn decode(kind: RecordKind, payload: &[u8]) -> Option<Decoded> {
    match kind {
        RecordKind::Camera => serde_json::from_slice::<CameraPayload>(payload)
            .ok()
            .filter(CameraPayload::usable)
            .map(Decoded::Camera),
        RecordKind::Prefs => serde_json::from_slice::<PrefsPayload>(payload)
            .ok()
            .filter(PrefsPayload::usable)
            .map(Decoded::Prefs),
        RecordKind::BridgeAccount => bridge_account::decode(payload).map(Decoded::BridgeAccount),
        _ => None,
    }
}

fn encode(value: &impl Serialize) -> Vec<u8> {
    // These payloads are plain structs of strings, numbers and enums; serialising cannot fail.
    serde_json::to_vec(value).unwrap_or_default()
}

/// The synced items of `cfg`: one per camera, one `prefs` and one per cloud account.
pub fn items(cfg: &Config) -> Vec<LocalItem> {
    let mut items = user_items(cfg, |c| bridge_account::account_of(cfg, c));
    items.extend(bridge_account::items(cfg));
    items
}

/// The items the user edits in the app: cameras without their account link, and `prefs`. Links
/// and accounts live in the config file, not in the app state, so the guard against edits made
/// during a pull compares these.
pub fn edit_items(cfg: &Config) -> Vec<LocalItem> {
    user_items(cfg, |_| None)
}

fn user_items(
    cfg: &Config,
    account: impl Fn(&CameraConfig) -> Option<CameraAccount>,
) -> Vec<LocalItem> {
    let cameras = cfg.camera.iter().map(|c| LocalItem {
        kind: RecordKind::Camera,
        local_id: c.id.as_str().to_owned(),
        payload: encode(&CameraPayload {
            account: account(c),
            ..CameraPayload::of(c)
        }),
    });
    let prefs = LocalItem {
        kind: RecordKind::Prefs,
        local_id: PREFS_ID.to_owned(),
        payload: encode(&PrefsPayload::of(cfg)),
    };
    cameras.chain(std::iter::once(prefs)).collect()
}

/// Apply merged changes to `cfg`. A change this build cannot read is skipped. Returns how many
/// were applied, with the account list and camera links [`bridge_account::apply`] changed.
pub fn apply(cfg: &mut Config, changes: &[Change]) -> usize {
    let mut done = 0;
    for change in changes {
        match change {
            Change::Upsert {
                kind,
                local_id,
                payload,
            } => match decode(*kind, payload) {
                Some(Decoded::Camera(p)) => {
                    // The merge chose the target; the id inside the payload is not trusted
                    // to pick which camera is overwritten.
                    let id = DeviceId::new(local_id.as_str());
                    if !id_fits(&id, &p.provider) {
                        continue;
                    }
                    let at = cfg.camera.iter().position(|c| c.id == id);
                    let next = p.into_camera(&id, at.map(|i| &cfg.camera[i]));
                    match at {
                        Some(i) => cfg.camera[i] = next,
                        None => cfg.camera.push(next),
                    }
                    done += 1;
                }
                Some(Decoded::Prefs(p)) => {
                    p.apply_to(cfg);
                    done += 1;
                }
                Some(Decoded::BridgeAccount(_)) | None => {}
            },
            Change::Delete {
                kind: RecordKind::Camera,
                local_id,
            } => {
                let before = cfg.camera.len();
                cfg.camera.retain(|c| c.id.as_str() != local_id);
                done += usize::from(cfg.camera.len() != before);
            }
            // The preferences are never deleted, only replaced.
            Change::Delete { .. } => {}
        }
    }
    done + bridge_account::apply(cfg, changes)
}

/// The [`Codec`] of the synced config kinds.
pub struct ConfigCodec;

impl Codec for ConfigCodec {
    fn match_keys(&self, kind: RecordKind, payload: &[u8]) -> Vec<String> {
        match decode(kind, payload) {
            Some(Decoded::Camera(p)) => {
                let mut keys = vec![format!("id:{}", p.device_id)];
                if let Some(a) = p.address.filter(|a| !a.host.is_empty()) {
                    keys.push(a.natural_key(&p.provider, &p.preset));
                }
                keys
            }
            Some(Decoded::Prefs(_)) => vec![PREFS_ID.to_owned()],
            Some(Decoded::BridgeAccount(p)) => vec![p.local_id()],
            None => Vec::new(),
        }
    }

    fn local_id(&self, kind: RecordKind, payload: &[u8]) -> Option<String> {
        match decode(kind, payload)? {
            Decoded::Camera(p) => Some(p.device_id),
            Decoded::Prefs(_) => Some(PREFS_ID.to_owned()),
            Decoded::BridgeAccount(p) => Some(p.local_id()),
        }
    }
}

#[cfg(test)]
#[path = "mapper_tests.rs"]
mod tests;
