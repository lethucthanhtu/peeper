//! The Imou bridge's view of every connected account's cameras.
//!
//! Maps cloud devices to camdeck-bridge/1 `WireDevice` instances and manages the
//! per-account camera registry (`DeviceBook`).

use std::collections::HashMap;
use std::time::Duration;

use camdeck_bridge::proto::methods::{
    AudioCaps, ControlCaps, DeviceCapabilities, DeviceLiveCaps, DeviceSettingsCaps, EventCaps,
    PlaybackCaps, PtzCaps, WireCodec, WireDevice, WireStream,
};
use tokio::time::Instant;

use crate::api::CloudDevice;

/// A cached device list is reused for this long before refreshing.
pub const FRESH_FOR: Duration = Duration::from_secs(30);
/// Background poll interval for refreshing device lists.
pub const POLL_EVERY: Duration = Duration::from_secs(120);

/// Prefix of every device ID this bridge produces.
pub const ID_PREFIX: &str = "imou:";

/// Formats a camera serial as a bridge device ID.
#[must_use]
pub fn device_id(serial: &str) -> String {
    format!("{ID_PREFIX}{serial}")
}

/// Extracts the camera serial from a bridge device ID.
#[must_use]
pub fn serial_of(device_id: &str) -> Option<&str> {
    device_id
        .strip_prefix(ID_PREFIX)
        .filter(|serial| !serial.is_empty())
}

/// Converts a cloud device to the wire representation.
#[must_use]
pub fn to_wire(account_id: &str, d: &CloudDevice) -> WireDevice {
    to_wire_with_sd_card(account_id, d, None)
}

/// Converts a cloud device to the wire representation with a known SD card state.
#[must_use]
pub fn to_wire_with_sd_card(
    account_id: &str,
    d: &CloudDevice,
    sd_card: Option<bool>,
) -> WireDevice {
    let mut tokens: Vec<String> = d
        .abilities
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    for ch in &d.channels {
        tokens.extend(
            ch.abilities
                .split(',')
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty()),
        );
    }
    let has_token = |kw: &str| tokens.iter().any(|t| t == kw);

    let has_ptz = has_token("pt") || has_token("ptz");
    let has_privacy = has_token("closecamera") || has_token("privacy");
    let has_siren = has_token("siren") || has_token("soundalarm");
    let has_light = has_token("whitelight") || has_token("alarmlight");
    let has_night = has_token("nvm")
        || has_token("nightvision")
        || has_token("fullcolor")
        || has_token("smartnight");
    // Imou Open Platform (pyimouapi / imouapi) does not expose a verified motion-detection
    // sensitivity write API, so detectionSensitivity stays false.
    let has_sensitivity = false;
    let has_human = has_token("headerdetect")
        || has_token("aihuman")
        || has_token("smdh")
        || has_token("smdhuman")
        || has_token("aihumancar");
    let has_vehicle = has_token("aicar")
        || has_token("smdv")
        || has_token("smdvehicle")
        || has_token("aihumancar");
    let has_tracking = has_token("smarttrack") || has_token("smarttracking") || has_token("track");
    let has_led = has_token("breathinglight") || has_token("statusled");
    // Motion-detection alarm ability (assumed name, docs/recon/detection-area.md): the
    // region grid behind getDeviceAlarmParam / setDeviceAlarmRegion.
    let has_area = has_token("alarmmd") || has_token("motiondetect");

    let ptz = if has_ptz {
        Some(PtzCaps {
            continuous: true,
            presets: true,
            preset_names: false,
            tap_to_point: false,
            absolute: false,
            relative: false,
        })
    } else {
        None
    };

    let night_vision_modes = if has_night {
        vec![
            "smart".to_string(),
            "color".to_string(),
            "ir".to_string(),
            "off".to_string(),
        ]
    } else {
        Vec::new()
    };

    let controls = ControlCaps {
        privacy: has_privacy,
        siren: has_siren,
        alarm_light: has_light,
        image_flip: has_token("framereverse"),
        night_vision: has_night,
        night_vision_modes,
        detection_sensitivity: has_sensitivity,
        human_detection: has_human,
        vehicle_detection: has_vehicle,
        defence_mode: false,
        tracking: has_tracking,
        // Every cloud camera accepts restartDevice; storage needs an SD slot.
        device_settings: Some(DeviceSettingsCaps {
            reboot: true,
            storage: has_token("localstorage"),
            status_led: has_led,
        }),
        clip_export: false,
        detection_area: has_area,
    };

    WireDevice {
        id: device_id(&d.serial),
        account_id: account_id.to_string(),
        name: d.name.clone(),
        manufacturer: Some("Imou".to_string()),
        model: d.model.clone(),
        firmware: d.firmware.clone(),
        serial: Some(d.serial.clone()),
        online: d.online,
        wifi_signal: None,
        capabilities: DeviceCapabilities {
            ptz,
            live: Some(DeviceLiveCaps {
                streams: vec![
                    WireStream {
                        name: "main".to_string(),
                        codec: WireCodec::H264,
                        width: None,
                        height: None,
                    },
                    WireStream {
                        name: "sub".to_string(),
                        codec: WireCodec::H264,
                        width: None,
                        height: None,
                    },
                ],
            }),
            snapshot: false,
            audio: Some(AudioCaps {
                listen: true,
                talk: false,
            }),
            // `CloudStorage` says the camera can record to the cloud; whether the plan is
            // active is only known when the list call answers.
            playback: Some(PlaybackCaps {
                sd: true,
                cloud: has_token("cloudstorage"),
                sd_card,
            }),
            events: Some(EventCaps {
                kinds: vec![
                    "motion".to_string(),
                    "person".to_string(),
                    "vehicle".to_string(),
                    "sound".to_string(),
                ],
            }),
            controls,
        },
    }
}

/// Changes detected for an account between refreshes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Delta {
    pub account_id: String,
    pub added: Vec<WireDevice>,
    pub updated: Vec<WireDevice>,
    pub removed: Vec<String>,
}

struct Entry {
    fetched: Instant,
    devices: Vec<CloudDevice>,
}

/// Registry of devices across connected accounts.
#[derive(Default)]
pub struct DeviceBook {
    order: Vec<String>,
    by_account: HashMap<String, Entry>,
    sd_card: HashMap<String, Option<bool>>,
}

impl DeviceBook {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether an account's device list needs refreshing.
    #[must_use]
    pub fn is_stale(&self, account_id: &str) -> bool {
        self.by_account
            .get(account_id)
            .is_none_or(|e| e.fetched.elapsed() >= FRESH_FOR)
    }

    /// Records accounts in order of connection.
    pub fn connect(&mut self, account_id: &str) {
        if !self.order.iter().any(|id| id == account_id) {
            self.order.push(account_id.to_string());
        }
    }

    /// Drops an account on disconnect.
    pub fn disconnect(&mut self, account_id: &str) -> Option<Delta> {
        self.order.retain(|id| id != account_id);
        let entry = self.by_account.remove(account_id)?;
        let removed: Vec<String> = entry
            .devices
            .into_iter()
            .map(|d| device_id(&d.serial))
            .collect();
        self.prune_sd_cards();
        Some(Delta {
            account_id: account_id.to_string(),
            added: Vec::new(),
            updated: Vec::new(),
            removed,
        })
    }

    /// Updates devices for an account and computes the delta.
    pub fn update(&mut self, account_id: &str, fresh: Vec<CloudDevice>) -> Delta {
        self.connect(account_id);
        let previous = self
            .by_account
            .insert(
                account_id.to_string(),
                Entry {
                    fetched: Instant::now(),
                    devices: fresh.clone(),
                },
            )
            .map(|e| e.devices)
            .unwrap_or_default();
        self.prune_sd_cards();

        let old_map: HashMap<String, CloudDevice> = previous
            .into_iter()
            .map(|d| (d.serial.clone(), d))
            .collect();

        let mut added = Vec::new();
        let mut updated = Vec::new();
        let mut seen = HashMap::new();

        for d in fresh {
            seen.insert(d.serial.clone(), ());
            match old_map.get(&d.serial) {
                None => added.push(self.wire_of(account_id, &d)),
                Some(old) if old != &d => updated.push(self.wire_of(account_id, &d)),
                Some(_) => {}
            }
        }

        let removed = old_map
            .into_keys()
            .filter(|serial| !seen.contains_key(serial))
            .map(|serial| device_id(&serial))
            .collect();

        Delta {
            account_id: account_id.to_string(),
            added,
            updated,
            removed,
        }
    }

    fn prune_sd_cards(&mut self) {
        let held: std::collections::HashSet<&str> = self
            .by_account
            .values()
            .flat_map(|e| e.devices.iter().map(|d| d.serial.as_str()))
            .collect();
        self.sd_card
            .retain(|serial, _| held.contains(serial.as_str()));
    }

    fn wire_of(&self, account_id: &str, d: &CloudDevice) -> WireDevice {
        let sd_card = self.sd_card.get(&d.serial).copied().flatten();
        to_wire_with_sd_card(account_id, d, sd_card)
    }

    /// Records whether a camera has an SD card; returns one delta per account listing the
    /// camera when the value changed, and nothing otherwise.
    pub fn set_sd_card(&mut self, serial: &str, sd_card: Option<bool>) -> Vec<Delta> {
        let known = self
            .by_account
            .values()
            .any(|entry| entry.devices.iter().any(|d| d.serial == serial));
        if !known {
            return Vec::new();
        }
        let previous = self.sd_card.get(serial).copied().flatten();
        if previous == sd_card {
            return Vec::new();
        }
        match sd_card {
            Some(_) => {
                self.sd_card.insert(serial.to_string(), sd_card);
            }
            None => {
                self.sd_card.remove(serial);
            }
        }
        let mut deltas = Vec::new();
        for account_id in &self.order {
            let Some(entry) = self.by_account.get(account_id) else {
                continue;
            };
            if let Some(device) = entry.devices.iter().find(|d| d.serial == serial) {
                deltas.push(Delta {
                    account_id: account_id.clone(),
                    added: Vec::new(),
                    updated: vec![self.wire_of(account_id, device)],
                    removed: Vec::new(),
                });
            }
        }
        deltas
    }

    /// Returns all known devices, deduplicated by serial across accounts.
    #[must_use]
    pub fn list(&self, account_filter: Option<&str>) -> Vec<WireDevice> {
        let mut out = Vec::new();
        let mut seen_serials = HashMap::new();

        let accounts: Vec<&str> = match account_filter {
            Some(target) => self
                .order
                .iter()
                .filter(|id| id.as_str() == target)
                .map(String::as_str)
                .collect(),
            None => self.order.iter().map(String::as_str).collect(),
        };

        for acc in accounts {
            if let Some(entry) = self.by_account.get(acc) {
                for d in &entry.devices {
                    if seen_serials.insert(d.serial.clone(), ()).is_none() {
                        out.push(self.wire_of(acc, d));
                    }
                }
            }
        }

        out
    }

    /// Looks up one device by ID.
    #[must_use]
    pub fn find(&self, target_id: &str) -> Option<WireDevice> {
        self.list(None).into_iter().find(|d| d.id == target_id)
    }

    /// Looks up the local IP address for a serial, if known.
    #[must_use]
    pub fn local_ip_of(&self, serial: &str) -> Option<String> {
        for entry in self.by_account.values() {
            for d in &entry.devices {
                if d.serial == serial {
                    return d.local_ip.clone();
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera(serial: &str) -> CloudDevice {
        CloudDevice {
            serial: serial.to_string(),
            name: "Fake".to_string(),
            model: Some("FAKE-MODEL".to_string()),
            firmware: Some("V1".to_string()),
            online: true,
            abilities: "LocalStorage".to_string(),
            channels: Vec::new(),
            local_ip: None,
        }
    }

    fn sd_card_of(book: &DeviceBook, serial: &str) -> Option<bool> {
        book.find(&device_id(serial))
            .and_then(|device| device.capabilities.playback)
            .and_then(|playback| playback.sd_card)
    }

    #[test]
    fn set_sd_card_changes_the_wire_caps_and_returns_a_delta() {
        let mut book = DeviceBook::new();
        book.update("imo-fake", vec![camera("FAKE0001")]);
        assert_eq!(sd_card_of(&book, "FAKE0001"), None);

        let deltas = book.set_sd_card("FAKE0001", Some(false));
        assert_eq!(deltas.len(), 1);
        assert_eq!(deltas[0].account_id, "imo-fake");
        assert_eq!(deltas[0].updated.len(), 1);
        assert_eq!(
            deltas[0].updated[0]
                .capabilities
                .playback
                .as_ref()
                .and_then(|playback| playback.sd_card),
            Some(false)
        );
        assert_eq!(sd_card_of(&book, "FAKE0001"), Some(false));
        assert!(book.set_sd_card("FAKE0001", Some(false)).is_empty());
        assert_eq!(book.set_sd_card("FAKE0001", None).len(), 1);
        assert_eq!(sd_card_of(&book, "FAKE0001"), None);
    }

    #[test]
    fn set_sd_card_ignores_an_unknown_serial() {
        let mut book = DeviceBook::new();
        book.update("imo-fake", vec![camera("FAKE0001")]);
        assert!(book.set_sd_card("FAKE9999", Some(true)).is_empty());
    }

    #[test]
    fn a_camera_dropped_by_a_refresh_forgets_its_card_state() {
        let mut book = DeviceBook::new();
        book.update("imo-fake", vec![camera("FAKE0001"), camera("FAKE0002")]);
        book.set_sd_card("FAKE0001", Some(false));
        book.set_sd_card("FAKE0002", Some(true));
        book.update("imo-fake", vec![camera("FAKE0002")]);
        book.update("imo-fake", vec![camera("FAKE0001"), camera("FAKE0002")]);
        assert_eq!(sd_card_of(&book, "FAKE0001"), None);
        assert_eq!(sd_card_of(&book, "FAKE0002"), Some(true));
    }

    #[test]
    fn the_cached_value_survives_a_refresh_and_drops_on_disconnect() {
        let mut book = DeviceBook::new();
        book.update("imo-fake", vec![camera("FAKE0001")]);
        book.set_sd_card("FAKE0001", Some(true));
        book.update("imo-fake", vec![camera("FAKE0001")]);
        assert_eq!(sd_card_of(&book, "FAKE0001"), Some(true));
        book.disconnect("imo-fake");
        book.update("imo-fake", vec![camera("FAKE0001")]);
        assert_eq!(sd_card_of(&book, "FAKE0001"), None);
    }
}
