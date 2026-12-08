//! The bridge's view of every connected account's cameras.
//!
//! The book keeps the last device list per account, in the order the accounts connected.
//! A camera shared with a second account (the same serial) is reported once, under the
//! account that connected first, so the core never sees duplicate device ids.
//!
//! The book is plain data: it does no I/O and takes no locks of its own. The account
//! manager wraps it in a mutex.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use camdeck_bridge::proto::methods::{
    AudioCaps, ControlCaps, DeviceCapabilities, DeviceLiveCaps, DeviceSettingsCaps, EventCaps,
    PlaybackCaps, PtzCaps, WireCodec, WireDevice, WireStream,
};
use tokio::time::Instant;

use crate::api::{ALARM_LIGHT, CloudControls, CloudDevice, PRIVACY, STATUS_LED, TRACKING, pick};
use crate::ids::device_id;

/// A cached device list is reused for this long.
pub const FRESH_FOR: Duration = Duration::from_secs(30);
/// How often every connected account's list is refreshed in the background.
pub const POLL_EVERY: Duration = Duration::from_secs(120);

/// A camera as the core sees it. Remote live (`main` and `sub`) and SD-card playback come
/// through the media helper; there is no snapshot (the cloud has no still-picture call).
/// Audio: the remote PS stream carries the camera's audio track, so `listen` is reported
/// for every camera; `talk` stays false (no two-way audio call in this bridge, and
/// `audio.talk.open` answers not supported).
/// Events: every camera reports the same alarm kinds this bridge classifies into
/// (`docs/recon/ezviz-alarms.md` §2); `events.subscribe` covers every device at once
/// (ADR-0016), so this list is informational for the core's filters, not a per-device
/// subscription knob.
pub fn to_wire(account_id: &str, d: &CloudDevice, sd_card: Option<bool>) -> WireDevice {
    WireDevice {
        id: device_id(&d.serial),
        account_id: account_id.to_string(),
        name: d.name.clone(),
        manufacturer: Some("EZVIZ".to_string()),
        model: d.model.clone(),
        firmware: d.firmware.clone(),
        serial: Some(d.serial.clone()),
        wifi_signal: d.wifi_signal,
        online: d.online,
        capabilities: DeviceCapabilities {
            ptz: d.ptz.then(|| PtzCaps {
                continuous: true,
                presets: d.presets,
                tap_to_point: d.tap_to_point,
                // The cloud list is read-only and on by default (ADR-0059, verified live).
                preset_names: true,
                ..PtzCaps::default()
            }),
            live: Some(DeviceLiveCaps {
                streams: ["main", "sub"]
                    .into_iter()
                    .map(|name| WireStream {
                        name: name.to_string(),
                        codec: WireCodec::H264,
                        width: None,
                        height: None,
                    })
                    .collect(),
            }),
            playback: Some(PlaybackCaps {
                sd: true,
                cloud: d.cloud_plan,
                sd_card,
            }),
            snapshot: false,
            audio: Some(AudioCaps {
                listen: true,
                talk: false,
            }),
            events: Some(EventCaps {
                kinds: ["motion", "person", "vehicle", "sound", "doorbell"]
                    .into_iter()
                    .map(str::to_string)
                    .collect(),
            }),
            controls: caps(&d.controls, sd_card),
        },
    }
}

/// The v2 control flags for a camera: every flag is gated on what the device reports.
#[must_use]
pub fn caps(c: &CloudControls, sd_card: Option<bool>) -> ControlCaps {
    let mut night_vision_modes = Vec::new();
    if c.night_vision_model {
        night_vision_modes.push("smart".to_string());
        night_vision_modes.push("color".to_string());
        night_vision_modes.push("ir".to_string());
        if c.night_vision_off {
            night_vision_modes.push("off".to_string());
        }
    } else if c.smart_fill_light {
        night_vision_modes.push("smart".to_string());
        night_vision_modes.push("ir".to_string());
    }
    ControlCaps {
        privacy: pick(&c.switches, &PRIVACY).is_some(),
        tracking: pick(&c.switches, &TRACKING).is_some(),
        alarm_light: c.alarm_light || pick(&c.switches, &ALARM_LIGHT).is_some(),
        siren: c.siren,
        image_flip: c.image_flip || c.image_flip_iot,
        night_vision: !night_vision_modes.is_empty(),
        night_vision_modes,
        detection_sensitivity: c.detection_sensitivity,
        human_detection: c.human_detection,
        vehicle_detection: c.vehicle_detection,
        // Every cloud camera takes `sysOper` and `queryStorageStatus`; a camera
        // without a card answers with an empty list.
        device_settings: Some(DeviceSettingsCaps {
            reboot: true,
            storage: true,
            status_led: pick(&c.switches, &STATUS_LED).is_some(),
        }),
        // SD playback is remuxed into a clip unless the camera is known to have no card.
        clip_export: sd_card != Some(false),
        detection_area: c.detection_area,
        ..ControlCaps::default()
    }
}

/// What changed for one account between two states of the book.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Delta {
    /// The account the change is reported under.
    pub account_id: String,
    /// Cameras that appeared.
    pub added: Vec<WireDevice>,
    /// Cameras whose data changed.
    pub updated: Vec<WireDevice>,
    /// Ids of cameras that went away.
    pub removed: Vec<String>,
}

struct Entry {
    fetched: Instant,
    devices: Vec<CloudDevice>,
}

/// Per-account device lists.
#[derive(Default)]
pub struct DeviceBook {
    /// Account ids in connection order.
    order: Vec<String>,
    cache: HashMap<String, Entry>,
    sd_cards: HashMap<String, Option<bool>>,
}

impl DeviceBook {
    /// An empty book.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a connected account. Reconnecting keeps its place in the order but drops
    /// its cached list.
    pub fn connect(&mut self, account_id: &str) {
        if !self.order.iter().any(|a| a == account_id) {
            self.order.push(account_id.to_string());
        }
        self.cache.remove(account_id);
        self.prune_sd_cards();
    }

    /// Whether the account is registered.
    pub fn knows(&self, account_id: &str) -> bool {
        self.order.iter().any(|a| a == account_id)
    }

    /// Forgets an account and returns what disappeared (or moved to another account).
    pub fn remove_account(&mut self, account_id: &str) -> Vec<Delta> {
        let before = self.visible();
        self.order.retain(|a| a != account_id);
        self.cache.remove(account_id);
        self.prune_sd_cards();
        diff(&before, &self.visible())
    }

    /// Whether the account's list is younger than `max_age`.
    pub fn is_fresh(&self, account_id: &str, max_age: Duration) -> bool {
        self.cache
            .get(account_id)
            .is_some_and(|e| e.fetched.elapsed() < max_age)
    }

    /// Stores a fresh list and returns what changed in the deduplicated view. An account
    /// that is not registered is ignored (it disconnected while the fetch was running).
    pub fn update(&mut self, account_id: &str, devices: Vec<CloudDevice>) -> Vec<Delta> {
        if !self.knows(account_id) {
            return Vec::new();
        }
        let before = self.visible();
        self.cache.insert(
            account_id.to_string(),
            Entry {
                fetched: Instant::now(),
                devices,
            },
        );
        self.prune_sd_cards();
        diff(&before, &self.visible())
    }

    /// Records whether a camera has an SD card (`None`: unknown) and returns what changed
    /// in the deduplicated view.
    pub fn set_sd_card(&mut self, serial: &str, sd_card: Option<bool>) -> Vec<Delta> {
        if self.sd_card_of(serial) == sd_card || self.owner(serial).is_none() {
            return Vec::new();
        }
        let before = self.visible();
        self.sd_cards.insert(serial.to_string(), sd_card);
        diff(&before, &self.visible())
    }

    /// The deduplicated devices, optionally of one account only.
    pub fn list(&self, account_id: Option<&str>) -> Vec<WireDevice> {
        self.visible_ordered()
            .into_iter()
            .filter(|d| account_id.is_none_or(|a| d.account_id == a))
            .collect()
    }

    /// The account a serial is reported under.
    pub fn owner(&self, serial: &str) -> Option<String> {
        self.order.iter().find_map(|a| {
            self.cache
                .get(a)?
                .devices
                .iter()
                .any(|d| d.serial == serial)
                .then(|| a.clone())
        })
    }

    /// The cached cloud controls of a camera from the owning account.
    pub fn controls_of(&self, serial: &str) -> Option<CloudControls> {
        self.order.iter().find_map(|a| {
            self.cache
                .get(a)?
                .devices
                .iter()
                .find(|d| d.serial == serial)
                .map(|d| d.controls.clone())
        })
    }

    fn prune_sd_cards(&mut self) {
        let held: std::collections::HashSet<&str> = self
            .cache
            .values()
            .flat_map(|e| e.devices.iter().map(|d| d.serial.as_str()))
            .collect();
        self.sd_cards
            .retain(|serial, _| held.contains(serial.as_str()));
    }

    fn sd_card_of(&self, serial: &str) -> Option<bool> {
        self.sd_cards.get(serial).copied().flatten()
    }

    /// Every serial the book knows, with the owning account.
    fn visible_ordered(&self) -> Vec<WireDevice> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for account in &self.order {
            let Some(entry) = self.cache.get(account) else {
                continue;
            };
            for d in &entry.devices {
                if seen.insert(d.serial.clone()) {
                    out.push(to_wire(account, d, self.sd_card_of(&d.serial)));
                }
            }
        }
        out
    }

    fn visible(&self) -> BTreeMap<String, WireDevice> {
        self.visible_ordered()
            .into_iter()
            .map(|d| (d.id.clone(), d))
            .collect()
    }
}

fn slot<'a>(per: &'a mut BTreeMap<String, Delta>, account: &str) -> &'a mut Delta {
    per.entry(account.to_string()).or_insert_with(|| Delta {
        account_id: account.to_string(),
        ..Delta::default()
    })
}

/// The per-account changes that turn `before` into `after`. Accounts with no change are
/// left out; the result is sorted by account id.
fn diff(before: &BTreeMap<String, WireDevice>, after: &BTreeMap<String, WireDevice>) -> Vec<Delta> {
    let mut per: BTreeMap<String, Delta> = BTreeMap::new();
    for (id, now) in after {
        match before.get(id) {
            None => slot(&mut per, &now.account_id).added.push(now.clone()),
            Some(was) if was != now => slot(&mut per, &now.account_id).updated.push(now.clone()),
            Some(_) => {}
        }
    }
    for (id, was) in before {
        if !after.contains_key(id) {
            slot(&mut per, &was.account_id).removed.push(id.clone());
        }
    }
    per.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::CloudSwitch;

    fn sw(kind: u32, on: bool) -> CloudSwitch {
        CloudSwitch { kind, on }
    }

    fn cam(serial: &str, name: &str) -> CloudDevice {
        CloudDevice {
            serial: serial.into(),
            name: name.into(),
            model: Some("CS-H8c".into()),
            firmware: None,
            online: true,
            ptz: true,
            tap_to_point: true,
            presets: true,
            local_ip: None,
            controls: CloudControls::default(),
            wifi_signal: Some(64),
            cloud_plan: false,
        }
    }

    fn fixed(serial: &str) -> CloudDevice {
        CloudDevice {
            ptz: false,
            tap_to_point: false,
            presets: false,
            ..cam(serial, "fixed")
        }
    }

    #[test]
    fn wire_device_fields() {
        let w = to_wire("ezv-1", &cam("S1", "Hall"), None);
        assert_eq!(w.id, "ezviz:S1");
        assert_eq!(w.account_id, "ezv-1");
        assert_eq!(w.manufacturer.as_deref(), Some("EZVIZ"));
        assert_eq!(w.serial.as_deref(), Some("S1"));
        assert_eq!(w.wifi_signal, Some(64));
        let ptz = w.capabilities.ptz.expect("ptz caps");
        assert!(ptz.continuous && ptz.presets && ptz.tap_to_point);
        assert!(ptz.preset_names, "the read-only name list is on by default");
        assert!(!w.capabilities.snapshot);
        let live = w.capabilities.live.expect("live caps");
        let names: Vec<&str> = live.streams.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["main", "sub"]);
        let pb = w.capabilities.playback.expect("playback caps");
        assert!(pb.sd && !pb.cloud);
        assert_eq!(pb.sd_card, None);
        assert!(w.capabilities.controls.clip_export);
        let planned = CloudDevice {
            cloud_plan: true,
            ..cam("S3", "planned")
        };
        let pb = to_wire("ezv-1", &planned, None)
            .capabilities
            .playback
            .expect("playback");
        assert!(pb.sd && pb.cloud);
        let fixed = to_wire("ezv-1", &fixed("S2"), None);
        assert!(fixed.capabilities.ptz.is_none());
    }

    #[test]
    fn every_camera_reports_listen_but_not_talk() {
        for d in [cam("S1", "Hall"), fixed("S2")] {
            let audio = to_wire("ezv-1", &d, None)
                .capabilities
                .audio
                .expect("audio caps");
            assert!(audio.listen, "the remote stream carries audio");
            assert!(!audio.talk, "no push-to-talk");
        }
    }

    #[test]
    fn every_camera_reports_every_alarm_kind() {
        for d in [cam("S1", "Hall"), fixed("S2")] {
            let events = to_wire("ezv-1", &d, None)
                .capabilities
                .events
                .expect("event caps");
            assert_eq!(
                events.kinds,
                ["motion", "person", "vehicle", "sound", "doorbell"]
            );
        }
    }

    #[test]
    fn controls_become_v2_flags() {
        let bare = to_wire("a", &cam("S1", "x"), None).capabilities.controls;
        assert!(!bare.privacy && !bare.siren && !bare.tracking);
        let dev = bare.device_settings.expect("device settings");
        assert!(dev.reboot && dev.storage && !dev.status_led);
        let d = CloudDevice {
            controls: CloudControls {
                switches: vec![CloudSwitch { kind: 7, on: true }],
                siren: true,
                ..CloudControls::default()
            },
            ..cam("S1", "x")
        };
        let c = to_wire("a", &d, None).capabilities.controls;
        assert!(c.privacy && c.siren && !c.tracking && !c.image_flip);
    }

    #[test]
    fn ptz_without_presets() {
        let d = CloudDevice {
            presets: false,
            ..cam("S1", "x")
        };
        let ptz = to_wire("a", &d, None).capabilities.ptz.unwrap();
        assert!(ptz.continuous && !ptz.presets);
        assert!(
            ptz.preset_names,
            "names stay readable when writes are gated"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn freshness_expires() {
        let mut book = DeviceBook::new();
        book.connect("a");
        assert!(!book.is_fresh("a", FRESH_FOR));
        book.update("a", vec![cam("S1", "x")]);
        assert!(book.is_fresh("a", FRESH_FOR));
        tokio::time::advance(Duration::from_secs(31)).await;
        assert!(!book.is_fresh("a", FRESH_FOR));
    }

    #[tokio::test]
    async fn a_serial_under_two_accounts_is_listed_once_under_the_first() {
        let mut book = DeviceBook::new();
        book.connect("first");
        book.connect("second");
        book.update("second", vec![cam("S1", "x"), cam("S2", "y")]);
        book.update("first", vec![cam("S1", "x")]);
        let all = book.list(None);
        assert_eq!(all.len(), 2);
        let s1 = all.iter().find(|d| d.id == "ezviz:S1").unwrap();
        assert_eq!(s1.account_id, "first");
        assert_eq!(book.list(Some("second")).len(), 1);
        assert_eq!(book.owner("S1").as_deref(), Some("first"));
        assert_eq!(book.owner("S2").as_deref(), Some("second"));
        assert_eq!(book.owner("S9"), None);
    }

    #[tokio::test]
    async fn update_reports_added_updated_removed() {
        let mut book = DeviceBook::new();
        book.connect("a");
        let d = book.update("a", vec![cam("S1", "x"), cam("S2", "y")]);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].added.len(), 2);

        // Same data again: nothing.
        assert!(
            book.update("a", vec![cam("S1", "x"), cam("S2", "y")])
                .is_empty()
        );

        // S1 renamed, S2 gone, S3 new.
        let d = book.update("a", vec![cam("S1", "renamed"), cam("S3", "z")]);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].account_id, "a");
        assert_eq!(
            d[0].added.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(),
            ["ezviz:S3"]
        );
        assert_eq!(
            d[0].updated
                .iter()
                .map(|w| w.name.as_str())
                .collect::<Vec<_>>(),
            ["renamed"]
        );
        assert_eq!(d[0].removed, vec!["ezviz:S2".to_string()]);
    }

    #[tokio::test]
    async fn playback_sd_follows_storage() {
        let mut book = DeviceBook::new();
        book.connect("a");
        book.update("a", vec![cam("S1", "x")]);
        let sd_state = |deltas: &[Delta]| {
            let wire = deltas[0].updated.first().expect("updated device");
            (
                wire.capabilities
                    .playback
                    .as_ref()
                    .expect("playback")
                    .sd_card,
                wire.capabilities.controls.clip_export,
            )
        };
        let d = book.set_sd_card("S1", Some(true));
        assert_eq!(d.len(), 1);
        assert_eq!(sd_state(&d), (Some(true), true));
        assert!(book.set_sd_card("S1", Some(true)).is_empty());
        let d = book.set_sd_card("S1", Some(false));
        assert_eq!(sd_state(&d), (Some(false), false));
        assert_eq!(
            book.list(None)[0]
                .capabilities
                .playback
                .as_ref()
                .unwrap()
                .sd_card,
            Some(false)
        );
        let d = book.set_sd_card("S1", None);
        assert_eq!(sd_state(&d), (None, true));
        assert!(book.set_sd_card("S9", None).is_empty());
    }

    #[tokio::test]
    async fn a_camera_dropped_by_a_refresh_forgets_its_card_state() {
        let mut book = DeviceBook::new();
        book.connect("a");
        book.update("a", vec![cam("S1", "x"), cam("S2", "y")]);
        book.set_sd_card("S1", Some(false));
        book.set_sd_card("S2", Some(true));
        book.update("a", vec![cam("S2", "y")]);
        book.update("a", vec![cam("S1", "x"), cam("S2", "y")]);
        let cards: Vec<Option<bool>> = book
            .list(None)
            .iter()
            .map(|d| d.capabilities.playback.as_ref().unwrap().sd_card)
            .collect();
        assert_eq!(cards, vec![None, Some(true)]);
    }

    #[tokio::test]
    async fn the_card_state_drops_with_its_account() {
        let mut book = DeviceBook::new();
        book.connect("a");
        book.update("a", vec![cam("S1", "x")]);
        book.set_sd_card("S1", Some(false));
        book.remove_account("a");
        book.connect("a");
        book.update("a", vec![cam("S1", "x")]);
        let caps = &book.list(None)[0].capabilities;
        assert_eq!(caps.playback.as_ref().unwrap().sd_card, None);
    }

    #[tokio::test]
    async fn removing_the_first_account_hands_a_shared_camera_to_the_second() {
        let mut book = DeviceBook::new();
        book.connect("first");
        book.connect("second");
        book.update("first", vec![cam("S1", "x")]);
        book.update("second", vec![cam("S1", "x")]);
        let d = book.remove_account("first");
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].account_id, "second");
        assert_eq!(d[0].updated.len(), 1);
        assert!(d[0].removed.is_empty());
        assert_eq!(book.list(None)[0].account_id, "second");
    }

    #[tokio::test]
    async fn removing_the_last_account_removes_its_cameras() {
        let mut book = DeviceBook::new();
        book.connect("a");
        book.update("a", vec![cam("S1", "x")]);
        let d = book.remove_account("a");
        assert_eq!(d[0].removed, vec!["ezviz:S1".to_string()]);
        assert!(book.list(None).is_empty());
        assert!(!book.knows("a"));
    }

    #[tokio::test]
    async fn update_for_an_unknown_account_is_ignored() {
        let mut book = DeviceBook::new();
        assert!(book.update("ghost", vec![cam("S1", "x")]).is_empty());
        assert!(book.list(None).is_empty());
    }

    #[test]
    fn flags_follow_switch_rows_and_support_ext() {
        assert_eq!(
            caps(&CloudControls::default(), None),
            ControlCaps {
                device_settings: Some(DeviceSettingsCaps {
                    reboot: true,
                    storage: true,
                    status_led: false,
                }),
                clip_export: true,
                ..ControlCaps::default()
            }
        );
        let led = caps(
            &CloudControls {
                switches: vec![sw(3, true)],
                ..CloudControls::default()
            },
            None,
        );
        assert!(led.device_settings.is_some_and(|d| d.status_led));
        let c = caps(
            &CloudControls {
                switches: vec![sw(21, false), sw(25, true)],
                siren: true,
                alarm_light: false,
                image_flip: false,
                detection_sensitivity: true,
                human_detection: true,
                vehicle_detection: false,
                night_vision_model: true,
                night_vision_off: false,
                smart_fill_light: false,
                image_flip_iot: false,
                image_flip_iot_target: None,
                defence_mode: false,
                detection_area: true,
            },
            None,
        );
        assert!(c.privacy && c.tracking && c.siren);
        assert!(c.detection_area);
        assert!(!c.alarm_light && !c.image_flip);
        assert!(c.detection_sensitivity && c.human_detection && !c.vehicle_detection);
        assert!(c.night_vision);
        assert_eq!(c.night_vision_modes, ["smart", "color", "ir"]);

        let c = caps(
            &CloudControls {
                switches: vec![sw(303, false)],
                smart_fill_light: true,
                defence_mode: false,
                ..CloudControls::default()
            },
            None,
        );
        assert!(c.alarm_light && !c.privacy && !c.tracking);
        assert!(c.night_vision);
        assert_eq!(c.night_vision_modes, ["smart", "ir"]);
    }
}
