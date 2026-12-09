//! An in-memory EZVIZ cloud for `--fake` mode and the tests.
//!
//! It never opens a socket. It records every call so tests can assert on what the bridge
//! asked the cloud to do (most importantly the PTZ start/stop sequence), and it can make
//! the session expire or the refresh fail on demand.
//!
//! Session ids are `fake-sid-NNNN`. Only the id issued last is valid, so
//! [`FakeApi::expire_session`] invalidates the current one and a refresh issues the next.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use camdeck_bridge::proto::methods::SecretValue;
use camdeck_bridge_sdk::lock;
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;

use super::wire::{motion_area_string, parse_motion_area};
use super::{
    AlarmPicture, ApiError, AreaEncoding, BoxFut, CaptchaImage, CloudAlarm, CloudApi, CloudArea,
    CloudControls, CloudDevice, CloudNightVision, CloudOptionals, CloudPreset, CloudStorage,
    CloudStorageState, CloudSwitch, CloudVideo, IotFeatureTarget, LoginOutcome, LoginRequest,
    PtzAction, PtzDirection, Session,
};

/// The verification code a fixture with `mfa: true` expects when it names none.
const DEFAULT_SMS_CODE: &str = "123456";
/// API host reported by fake sessions. Never contacted.
const FAKE_API_DOMAIN: &str = "fake-api.invalid";
/// A 4x2 grey PNG served as every fake image challenge.
pub const FAKE_CAPTCHA_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x02, 0x08, 0x02, 0x00, 0x00, 0x00, 0xF0, 0xCA, 0xEA,
    0x34, 0x00, 0x00, 0x00, 0x0E, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x70, 0x40, 0x02, 0x0C,
    0xC8, 0x1C, 0x00, 0x4E, 0x1A, 0x06, 0x01, 0x5E, 0x05, 0xCF, 0x52, 0x00, 0x00, 0x00, 0x00, 0x49,
    0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];
/// The same 4x2 grey PNG, served as every fake alarm picture (`events.picture`). A
/// different constant from [`FAKE_CAPTCHA_PNG`] only in name, so a test asserting on one
/// never accidentally also asserts on the other's bytes by coincidence.
pub const FAKE_ALARM_PICTURE_PNG: &[u8] = FAKE_CAPTCHA_PNG;

/// What a fixture file says the login form values are.
#[derive(Clone, Deserialize)]
pub struct FakeFields {
    /// Login name.
    pub account: String,
    /// Password.
    pub password: String,
    /// Region; empty means none.
    #[serde(default)]
    pub region: String,
}

/// A preset on a fake camera.
#[derive(Clone, Debug, Deserialize)]
pub struct FakePresetDef {
    /// Preset index.
    pub index: u32,
    /// Preset name.
    pub name: String,
}

/// A fake camera.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FakeDevice {
    /// Serial number.
    pub serial: String,
    /// Display name.
    pub name: String,
    /// Model.
    #[serde(default)]
    pub model: Option<String>,
    /// Firmware version.
    #[serde(default)]
    pub firmware: Option<String>,
    /// Online now.
    #[serde(default = "yes")]
    pub online: bool,
    /// Supports PTZ.
    #[serde(default)]
    pub ptz: bool,
    /// Supports tap-to-point PTZ (`None` defaults to `ptz`).
    #[serde(default)]
    pub tap_to_point: Option<bool>,
    /// Presets; a camera with any supports presets.
    #[serde(default)]
    pub presets: Vec<FakePresetDef>,
    /// The presets can only be listed, like the real cloud without the opt-in gate: the camera
    /// reports `presetNames` but not `presets`.
    #[serde(default)]
    pub presets_read_only: bool,
    /// Switch rows the cloud lists, with their starting state.
    #[serde(default)]
    pub switches: Vec<FakeSwitchDef>,
    /// Has a siren.
    #[serde(default)]
    pub siren: bool,
    /// Has an alarm light (in `supportExt`).
    #[serde(default)]
    pub alarm_light: bool,
    /// Can flip the picture.
    #[serde(default)]
    pub image_flip: bool,
    /// Starting motion sensitivity (`1..=6`), if supported.
    #[serde(default)]
    pub detection_sensitivity: Option<u8>,
    /// Starting motion area as `(width, height, row masks)`, if supported.
    #[serde(default)]
    pub motion_area: Option<(u8, u8, Vec<u32>)>,
    /// Starting human detection state, if supported.
    #[serde(default)]
    pub human_detection: Option<bool>,
    /// Starting vehicle detection state, if supported.
    #[serde(default)]
    pub vehicle_detection: Option<bool>,
    /// Starting `NightVision_Model` graphicType (`0` IR, `1` colour, `2` smart), if supported.
    #[serde(default)]
    pub night_vision_model: Option<u8>,
    /// Whether the camera can turn night-vision IR off.
    #[serde(default)]
    pub night_vision_off: bool,
    /// Starting IoT smart fill light state, if supported.
    #[serde(default)]
    pub smart_fill_light: Option<bool>,
    /// Starting IoT image flip state, if supported.
    #[serde(default)]
    pub image_flip_iot: Option<bool>,
    /// Custom IoT `(resource_id, local_index)` for `image_flip_iot`; defaults to `Video`/`1`.
    #[serde(default)]
    pub image_flip_iot_target: Option<IotFeatureTarget>,
    /// Wi-Fi signal in percent, if on Wi-Fi.
    #[serde(default)]
    pub wifi_signal: Option<u8>,
    /// Storage cards; empty means no card.
    #[serde(default)]
    pub storage: Vec<FakeStorageDef>,
    /// Cloud recordings as `[start, stop]` unix seconds; `None` means no cloud plan.
    #[serde(default)]
    pub cloud: Option<Vec<[i64; 2]>>,
}

/// A storage card on a fake camera.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FakeStorageDef {
    /// Vendor status: `0` normal, `2` unformatted, `3` formatting, other error.
    #[serde(default)]
    pub status: u8,
    /// Capacity in MiB.
    #[serde(default)]
    pub capacity_mib: Option<u64>,
    /// Free space in MiB.
    #[serde(default)]
    pub free_mib: Option<u64>,
}

/// A switch row on a fake camera.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct FakeSwitchDef {
    /// Vendor switch type.
    #[serde(rename = "type")]
    pub kind: u32,
    /// Starting state.
    #[serde(default)]
    pub on: bool,
}

fn fake_card((i, c): (usize, &FakeStorageDef)) -> CloudStorage {
    const MIB: u64 = 1024 * 1024;
    CloudStorage {
        index: u32::try_from(i).unwrap_or(u32::MAX),
        name: None,
        state: match c.status {
            0 => CloudStorageState::Normal,
            2 => CloudStorageState::Unformatted,
            3 => CloudStorageState::Formatting,
            _ => CloudStorageState::Error,
        },
        total_bytes: c.capacity_mib.map(|m| m.saturating_mul(MIB)),
        free_bytes: c.free_mib.map(|m| m.saturating_mul(MIB)),
        format_progress: None,
    }
}

fn yes() -> bool {
    true
}

/// A scripted alarm for `--fake --fixture <path>` and the tests.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FakeAlarm {
    /// Vendor message id.
    pub id: String,
    /// Camera serial.
    pub serial: String,
    /// Vendor sub-type/alert hint (recon `ezviz-alarms.md` §2).
    pub raw_kind: String,
    /// RFC 3339 alarm time.
    pub at: String,
    /// Whether this alarm has a fixture picture (always [`FAKE_ALARM_PICTURE_PNG`]).
    #[serde(default)]
    pub has_picture: bool,
}

/// A fixture file for `--fake --fixture <path>`.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FakeFixture {
    /// The account id the conformance runner expects (informational; the bridge derives
    /// it from the login name).
    #[serde(default)]
    pub account_id: String,
    /// Login form values the fake accepts.
    pub fields: FakeFields,
    /// Ask for a verification code after the password.
    #[serde(default)]
    pub mfa: bool,
    /// The verification code accepted; defaults to `123456`.
    #[serde(default)]
    pub sms_code: Option<String>,
    /// When set, sending the verification code needs this answer to an image challenge.
    #[serde(default)]
    pub captcha: Option<String>,
    /// Cameras; two defaults when absent.
    #[serde(default)]
    pub devices: Option<Vec<FakeDevice>>,
    /// Prefix of issued session ids (`fake-sid-` when absent). Lets a test plant a
    /// recognisable sentinel and prove it never leaks.
    #[serde(default)]
    pub session_id_prefix: Option<String>,
    /// Alarms the fake cloud reports, oldest first (the fake reverses them to serve
    /// `alarms()` newest first, as the real `unifiedmsg/list` does).
    #[serde(default)]
    pub alarms: Vec<FakeAlarm>,
    /// Most alarms one `alarms()` page holds; every one after the cursor when absent.
    #[serde(default)]
    pub alarm_page_size: Option<usize>,
}

impl FakeFixture {
    /// `fake-user` / `FAKE-PASSWORD`, no verification code, default cameras.
    pub fn standard() -> Self {
        FakeFixture {
            account_id: super::account_id_for("fake-user"),
            fields: FakeFields {
                account: "fake-user".into(),
                password: "FAKE-PASSWORD".into(),
                region: String::new(),
            },
            mfa: false,
            sms_code: None,
            captcha: None,
            devices: None,
            session_id_prefix: None,
            alarms: Vec::new(),
            alarm_page_size: None,
        }
    }

    /// Like [`FakeFixture::standard`], but asks for the code `123456`.
    pub fn with_mfa() -> Self {
        FakeFixture {
            mfa: true,
            ..Self::standard()
        }
    }

    /// Parses a fixture file.
    pub fn from_json(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| format!("bad fixture: {e}"))
    }
}

/// The cameras used when a fixture lists none: one PTZ camera with two presets and one
/// fixed camera.
pub fn default_devices() -> Vec<FakeDevice> {
    vec![
        FakeDevice {
            serial: "FAKE0000001".into(),
            name: "Phòng khách".into(),
            model: Some("CS-H8c".into()),
            firmware: Some("V5.3.0".into()),
            online: true,
            ptz: true,
            tap_to_point: None,
            presets: vec![
                FakePresetDef {
                    index: 1,
                    name: "Cửa".into(),
                },
                FakePresetDef {
                    index: 2,
                    name: "Sân".into(),
                },
            ],
            presets_read_only: false,
            switches: vec![
                FakeSwitchDef { kind: 7, on: false },
                FakeSwitchDef {
                    kind: 650,
                    on: true,
                },
                FakeSwitchDef {
                    kind: 303,
                    on: false,
                },
                FakeSwitchDef { kind: 10, on: true },
                FakeSwitchDef { kind: 3, on: true },
            ],
            siren: true,
            alarm_light: true,
            image_flip: true,
            detection_sensitivity: Some(3),
            motion_area: Some((22, 18, vec![(1 << 22) - 1; 18])),
            human_detection: Some(true),
            vehicle_detection: None,
            night_vision_model: Some(2),
            night_vision_off: true,
            smart_fill_light: None,
            image_flip_iot: None,
            image_flip_iot_target: None,
            wifi_signal: Some(78),
            storage: vec![FakeStorageDef {
                status: 0,
                capacity_mib: Some(29_808),
                free_mib: Some(3_532),
            }],
            // 2025-01-01 00:10:00Z-00:10:30Z and 00:40:00Z-00:41:00Z.
            cloud: Some(vec![
                [1_735_690_200, 1_735_690_230],
                [1_735_692_000, 1_735_692_060],
            ]),
        },
        FakeDevice {
            serial: "FAKE0000002".into(),
            name: "Cổng".into(),
            model: Some("CS-C6N".into()),
            firmware: None,
            online: true,
            ptz: false,
            tap_to_point: None,
            presets: Vec::new(),
            presets_read_only: false,
            switches: vec![FakeSwitchDef {
                kind: 21,
                on: false,
            }],
            siren: false,
            alarm_light: false,
            image_flip: false,
            detection_sensitivity: None,
            motion_area: None,
            human_detection: None,
            vehicle_detection: None,
            night_vision_model: None,
            night_vision_off: false,
            smart_fill_light: None,
            image_flip_iot: None,
            image_flip_iot_target: None,
            wifi_signal: None,
            storage: Vec::new(),
            cloud: None,
        },
    ]
}

/// One call the bridge made, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FakeCall {
    /// `login`.
    Login,
    /// `send_mfa_code`.
    SendMfaCode,
    /// `captcha`.
    Captcha,
    /// `refresh`.
    Refresh,
    /// `logout`.
    Logout,
    /// `devices`.
    Devices,
    /// `reboot`.
    Reboot {
        /// Camera serial.
        serial: String,
    },
    /// `storage`.
    Storage {
        /// Camera serial.
        serial: String,
    },
    /// `cloud_videos`.
    CloudVideos {
        /// Camera serial.
        serial: String,
    },
    /// `ptz`.
    Ptz {
        /// Camera serial.
        serial: String,
        /// Direction.
        dir: PtzDirection,
        /// Start or stop.
        action: PtzAction,
        /// Speed sent.
        speed: u8,
    },
    /// `presets`.
    Presets {
        /// Camera serial.
        serial: String,
    },
    /// `goto_preset`.
    GotoPreset {
        /// Camera serial.
        serial: String,
        /// Preset index.
        index: u32,
    },
    /// `set_preset`.
    SetPreset {
        /// Camera serial.
        serial: String,
        /// Optional preset name.
        name: Option<String>,
    },
    /// `rename_preset`.
    RenamePreset {
        /// Camera serial.
        serial: String,
        /// Preset index.
        index: u32,
        /// New preset name.
        name: String,
    },
    /// `remove_preset`.
    RemovePreset {
        /// Camera serial.
        serial: String,
        /// Preset index.
        index: u32,
    },
    /// `alarms`.
    Alarms {
        /// Day asked for (`YYYYMMDD`).
        date: String,
        /// `endTime` cursor passed, if any.
        end_time: Option<String>,
    },
    /// `alarm_picture`.
    AlarmPicture,
    /// `switches`.
    Switches {
        /// Camera serial.
        serial: String,
    },
    /// `set_switch`.
    SetSwitch {
        /// Camera serial.
        serial: String,
        /// Switch type.
        kind: u32,
        /// New state.
        on: bool,
    },
    /// `siren`.
    Siren {
        /// Camera serial.
        serial: String,
        /// Start (true) or stop.
        on: bool,
    },
    /// `flip`.
    Flip {
        /// Camera serial.
        serial: String,
    },
    /// `sensitivity`.
    Sensitivity {
        /// Camera serial.
        serial: String,
    },
    /// `set_sensitivity`.
    SetSensitivity {
        /// Camera serial.
        serial: String,
        /// Level 1..=6.
        level: u8,
    },
    /// `motion_area`.
    MotionArea {
        /// Camera serial.
        serial: String,
    },
    /// `set_motion_area`.
    SetMotionArea {
        /// Camera serial.
        serial: String,
        /// The `area` form value.
        area: String,
    },
    /// `optionals`.
    Optionals {
        /// Camera serial.
        serial: String,
    },
    /// `set_key_value`.
    SetKeyValue {
        /// Camera serial.
        serial: String,
        /// Key name.
        key: String,
        /// Value payload.
        value: String,
    },
    /// `set_smart_fill_light`.
    SetSmartFillLight {
        /// Camera serial.
        serial: String,
        /// Enabled.
        enabled: bool,
    },
    /// `set_image_flip_iot`.
    SetImageFlipIot {
        /// Camera serial.
        serial: String,
        /// Enabled.
        enabled: bool,
        /// Discovered IoT feature target.
        target: IotFeatureTarget,
    },
}

struct State {
    calls: Vec<FakeCall>,
    seq: u32,
    valid_sid: String,
    valid_refresh: String,
    reject_refresh: bool,
    /// Current presets per serial (for cameras that support presets).
    presets: HashMap<String, Vec<CloudPreset>>,
    /// Current switch state per (serial, type).
    switches: HashMap<(String, u32), bool>,
    /// Current motion sensitivity per serial.
    sensitivity: HashMap<String, u8>,
    /// Current motion area per serial.
    motion_area: HashMap<String, CloudArea>,
    /// When set, the fake accepts motion area writes but keeps the old area.
    ignore_area_writes: bool,
    /// When set, only this many more motion area writes go through; later ones fail.
    area_write_budget: Option<u32>,
    /// When set, only this many more motion area reads go through; later ones fail with
    /// the vendor code.
    area_read_budget: Option<(u32, String)>,
    /// Current `NightVision_Model` config per serial.
    night_vision: HashMap<String, CloudNightVision>,
    /// Current `Alarm_DetectHumanCar.type` per serial.
    human_detect: HashMap<String, i64>,
    /// Current `Alarm_AdvancedDetect.type` per serial.
    vehicle_detect: HashMap<String, i64>,
    /// Current IoT smart fill light per serial.
    smart_fill_light: HashMap<String, bool>,
    /// Current IoT image flip per serial.
    image_flip_iot: HashMap<String, bool>,
    /// Vendor code every control call fails with, when set.
    fail_controls: Option<String>,
    fail_image_flip_iot: Option<String>,
    image_flip_styles: Vec<Option<String>>,
    /// Makes storage() answer with an unreadable reply (ApiError::Protocol).
    unreadable_storage: bool,
    /// Vendor code the next `optionals()` call fails with (consumed once), when set.
    fail_optionals_once: Option<String>,
    /// How many more `alarms()` pages are served before the cloud throttles
    /// (`RateLimited`); unlimited when absent.
    alarm_budget: Option<u32>,
    /// Tap-to-point PTZ calls recorded as `(serial, x, y)`.
    ptz_points: Vec<(String, f64, f64)>,
}

/// The in-memory cloud.
pub struct FakeApi {
    fixture: FakeFixture,
    devices: Vec<FakeDevice>,
    state: Mutex<State>,
}

impl FakeApi {
    /// Builds the fake from a fixture.
    pub fn from_fixture(fixture: FakeFixture) -> Self {
        let devices = fixture.devices.clone().unwrap_or_else(default_devices);
        let presets = devices
            .iter()
            .filter(|d| !d.presets.is_empty())
            .map(|d| {
                (
                    d.serial.clone(),
                    d.presets
                        .iter()
                        .map(|p| CloudPreset {
                            index: p.index,
                            name: p.name.clone(),
                        })
                        .collect(),
                )
            })
            .collect();
        let switches = devices
            .iter()
            .flat_map(|d| {
                d.switches
                    .iter()
                    .map(|w| ((d.serial.clone(), w.kind), w.on))
            })
            .collect();
        let sensitivity = devices
            .iter()
            .filter_map(|d| d.detection_sensitivity.map(|v| (d.serial.clone(), v)))
            .collect();
        let motion_area = devices
            .iter()
            .filter_map(|d| {
                d.motion_area.as_ref().map(|(w, h, rows)| {
                    (
                        d.serial.clone(),
                        CloudArea {
                            width: *w,
                            height: *h,
                            rows: rows.clone(),
                            encoding: AreaEncoding::Decimal,
                        },
                    )
                })
            })
            .collect();
        let night_vision = devices
            .iter()
            .filter_map(|d| {
                d.night_vision_model.map(|gt| {
                    (
                        d.serial.clone(),
                        CloudNightVision {
                            graphic_type: gt,
                            ..CloudNightVision::default()
                        },
                    )
                })
            })
            .collect();
        let human_detect = devices
            .iter()
            .filter_map(|d| {
                d.human_detection
                    .map(|on| (d.serial.clone(), if on { 1 } else { 3 }))
            })
            .collect();
        let vehicle_detect = devices
            .iter()
            .filter_map(|d| {
                d.vehicle_detection
                    .map(|on| (d.serial.clone(), if on { 2 } else { 0 }))
            })
            .collect();
        let smart_fill_light = devices
            .iter()
            .filter_map(|d| d.smart_fill_light.map(|on| (d.serial.clone(), on)))
            .collect();
        let image_flip_iot = devices
            .iter()
            .filter_map(|d| d.image_flip_iot.map(|on| (d.serial.clone(), on)))
            .collect();
        FakeApi {
            fixture,
            devices,
            state: Mutex::new(State {
                calls: Vec::new(),
                seq: 0,
                valid_sid: String::new(),
                valid_refresh: String::new(),
                reject_refresh: false,
                presets,
                switches,
                sensitivity,
                motion_area,
                ignore_area_writes: false,
                area_read_budget: None,
                area_write_budget: None,
                night_vision,
                human_detect,
                vehicle_detect,
                smart_fill_light,
                image_flip_iot,
                fail_controls: None,
                fail_image_flip_iot: None,
                image_flip_styles: Vec::new(),
                unreadable_storage: false,
                fail_optionals_once: None,
                alarm_budget: None,
                ptz_points: Vec::new(),
            }),
        }
    }

    fn st(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// Every call made so far.
    pub fn calls(&self) -> Vec<FakeCall> {
        self.st().calls.clone()
    }

    /// The PTZ calls made so far as `(action, direction, speed)`.
    pub fn ptz_calls(&self) -> Vec<(PtzAction, PtzDirection, u8)> {
        self.st()
            .calls
            .iter()
            .filter_map(|c| match c {
                FakeCall::Ptz {
                    dir, action, speed, ..
                } => Some((*action, *dir, *speed)),
                _ => None,
            })
            .collect()
    }

    /// The tap-to-point PTZ calls made so far as `(serial, x, y)`.
    pub fn ptz_points(&self) -> Vec<(String, f64, f64)> {
        self.st().ptz_points.clone()
    }

    /// Makes the current session id invalid: the next authorised call gets
    /// `SessionExpired` until the bridge refreshes.
    pub fn expire_session(&self) {
        self.st().valid_sid.clear();
    }

    /// Makes every later quick-control call (switch, siren, flip) fail with this
    /// vendor code.
    pub fn fail_controls(&self, code: &str) {
        self.st().fail_controls = Some(code.to_string());
    }

    /// Makes every later IoT image flip write fail with this vendor code, while the legacy
    /// `flip` keeps working (the real H8c answers the IoT write with `400`).
    pub fn fail_image_flip_iot(&self, code: &str) {
        self.st().fail_image_flip_iot = Some(code.to_string());
    }

    /// The `imageFlipStyle` of every styled IoT image flip write so far, in order.
    pub fn image_flip_styles(&self) -> Vec<Option<String>> {
        self.st().image_flip_styles.clone()
    }

    /// Makes storage() answer with a reply that does not say whether there is a card.
    pub fn make_storage_unreadable(&self) {
        self.st().unreadable_storage = true;
    }

    /// Makes the next `optionals()` call fail once with this vendor code (simulating a
    /// transient pagelist error).
    pub fn fail_optionals_once(&self, code: &str) {
        self.st().fail_optionals_once = Some(code.to_string());
    }

    /// Removes IoT `image_flip_iot` state for `serial` so subsequent `optionals()` and
    /// `devices()` reads report no IoT `ImageFlip` entry.
    pub fn clear_image_flip_iot(&self, serial: &str) {
        self.st().image_flip_iot.remove(serial);
    }

    /// Lets only the next `n` alarm pages through; later ones fail with `RateLimited`.
    pub fn throttle_alarms_after(&self, n: u32) {
        self.st().alarm_budget = Some(n);
    }

    /// Makes motion area writes succeed without changing the stored area.
    pub fn ignore_area_writes(&self) {
        self.st().ignore_area_writes = true;
    }

    /// Lets only the next `n` motion area writes through; later ones fail with a vendor code.
    pub fn fail_area_writes_after(&self, n: u32) {
        self.st().area_write_budget = Some(n);
    }

    /// Lets only the next `n` motion area reads through; later ones fail with `code`.
    pub fn fail_area_reads_after(&self, n: u32, code: &str) {
        self.st().area_read_budget = Some((n, code.to_string()));
    }

    /// Makes a camera keep its motion area as base64 words, one 4-byte big-endian word per row
    /// with the left column in bit 0, as newer cameras do. A write in any other form is
    /// refused, as such a camera would.
    pub fn pack_motion_area(&self, serial: &str) {
        if let Some(a) = self.st().motion_area.get_mut(serial) {
            a.encoding = AreaEncoding::Packed;
        }
    }

    /// Replaces the rows of a camera's motion area, keeping its grid and form.
    pub fn set_motion_area_rows(&self, serial: &str, rows: Vec<u32>) {
        if let Some(a) = self.st().motion_area.get_mut(serial) {
            a.rows = rows;
        }
    }

    /// The current motion area of a camera, if it has one.
    pub fn motion_area_state(&self, serial: &str) -> Option<CloudArea> {
        self.st().motion_area.get(serial).cloned()
    }

    /// The current state of one switch, if the camera has it.
    pub fn switch_state(&self, serial: &str, kind: u32) -> Option<bool> {
        self.st().switches.get(&(serial.to_string(), kind)).copied()
    }

    /// Session, camera, support, online and failure checks shared by the control calls.
    fn control(
        &self,
        st: &State,
        s: &Session,
        serial: &str,
        supported: impl Fn(&FakeDevice) -> bool,
    ) -> Result<(), ApiError> {
        self.check(st, s)?;
        let d = self.device(serial)?;
        if !supported(d) {
            return Err(ApiError::NotSupported);
        }
        if !d.online {
            return Err(ApiError::DeviceOffline);
        }
        if let Some(code) = &st.fail_controls {
            return Err(ApiError::Vendor { code: code.clone() });
        }
        Ok(())
    }

    fn switches_of(st: &State, d: &FakeDevice) -> Vec<CloudSwitch> {
        d.switches
            .iter()
            .map(|w| CloudSwitch {
                kind: w.kind,
                on: st
                    .switches
                    .get(&(d.serial.clone(), w.kind))
                    .copied()
                    .unwrap_or(w.on),
            })
            .collect()
    }

    /// Makes every later `refresh` fail with `Auth` (the refresh token was revoked).
    pub fn reject_refresh(&self) {
        self.st().reject_refresh = true;
    }

    fn issue(&self, st: &mut State, feature_code: &str) -> Session {
        st.seq += 1;
        let prefix = self
            .fixture
            .session_id_prefix
            .as_deref()
            .unwrap_or("fake-sid-");
        st.valid_sid = format!("{prefix}{:04}", st.seq);
        st.valid_refresh = format!("fake-rsid-{:04}", st.seq);
        Session {
            session_id: SecretString::from(st.valid_sid.clone()),
            refresh_session_id: SecretString::from(st.valid_refresh.clone()),
            api_domain: FAKE_API_DOMAIN.to_string(),
            feature_code: feature_code.to_string(),
        }
    }

    fn check(&self, st: &State, s: &Session) -> Result<(), ApiError> {
        if !st.valid_sid.is_empty() && s.session_id.expose_secret() == st.valid_sid {
            Ok(())
        } else {
            Err(ApiError::SessionExpired)
        }
    }

    fn device(&self, serial: &str) -> Result<&FakeDevice, ApiError> {
        self.devices
            .iter()
            .find(|d| d.serial == serial)
            .ok_or_else(|| ApiError::Vendor {
                code: "2003".into(),
            })
    }

    fn login_sync(&self, req: &LoginRequest) -> Result<LoginOutcome, ApiError> {
        let mut st = self.st();
        st.calls.push(FakeCall::Login);
        let f = &self.fixture.fields;
        let same_account = req.account.trim().eq_ignore_ascii_case(f.account.trim());
        if !same_account || req.password.expose_secret() != f.password {
            return Err(ApiError::Auth);
        }
        if self.fixture.mfa {
            let want = self.fixture.sms_code.as_deref().unwrap_or(DEFAULT_SMS_CODE);
            match &req.sms_code {
                None => return Ok(LoginOutcome::MfaRequired),
                Some(code) if code.expose_secret() != want => return Err(ApiError::MfaWrong),
                Some(_) => {}
            }
        }
        Ok(LoginOutcome::Session(
            self.issue(&mut st, &req.feature_code),
        ))
    }

    fn devices_sync(&self, s: &Session) -> Result<Vec<CloudDevice>, ApiError> {
        let mut st = self.st();
        st.calls.push(FakeCall::Devices);
        self.check(&st, s)?;
        Ok(self
            .devices
            .iter()
            .map(|d| CloudDevice {
                serial: d.serial.clone(),
                name: d.name.clone(),
                model: d.model.clone(),
                firmware: d.firmware.clone(),
                online: d.online,
                ptz: d.ptz,
                tap_to_point: d.tap_to_point.unwrap_or(d.ptz),
                presets: !d.presets.is_empty() && !d.presets_read_only,
                local_ip: None,
                wifi_signal: d.wifi_signal,
                cloud_plan: d.cloud.is_some(),
                controls: CloudControls {
                    switches: Self::switches_of(&st, d),
                    siren: d.siren,
                    alarm_light: d.alarm_light,
                    image_flip: d.image_flip,
                    detection_sensitivity: d.detection_sensitivity.is_some(),
                    detection_area: d.motion_area.is_some(),
                    human_detection: d.human_detection.is_some(),
                    vehicle_detection: d.vehicle_detection.is_some(),
                    night_vision_model: d.night_vision_model.is_some(),
                    night_vision_off: d.night_vision_off,
                    smart_fill_light: d.smart_fill_light.is_some(),
                    image_flip_iot: d.image_flip_iot.is_some(),
                    image_flip_iot_target: d
                        .image_flip_iot
                        .map(|_| d.image_flip_iot_target.clone().unwrap_or_default()),
                    defence_mode: false, // Not supported in fake yet
                },
            })
            .collect())
    }
}

impl CloudApi for FakeApi {
    fn login<'a>(&'a self, req: &'a LoginRequest) -> BoxFut<'a, Result<LoginOutcome, ApiError>> {
        Box::pin(async move { self.login_sync(req) })
    }

    fn send_mfa_code<'a>(&'a self, req: &'a LoginRequest) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            self.st().calls.push(FakeCall::SendMfaCode);
            match (&self.fixture.captcha, &req.image_code) {
                (Some(want), Some(got)) if got.expose_secret().eq_ignore_ascii_case(want) => Ok(()),
                (Some(_), _) => Err(ApiError::CaptchaRequired),
                (None, _) => Ok(()),
            }
        })
    }

    fn captcha<'a>(&'a self, _req: &'a LoginRequest) -> BoxFut<'a, Result<CaptchaImage, ApiError>> {
        Box::pin(async move {
            self.st().calls.push(FakeCall::Captcha);
            Ok(CaptchaImage {
                mime: "image/png",
                bytes: FAKE_CAPTCHA_PNG.to_vec(),
            })
        })
    }

    fn refresh<'a>(&'a self, s: &'a Session) -> BoxFut<'a, Result<Session, ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::Refresh);
            if st.reject_refresh || s.refresh_session_id.expose_secret() != st.valid_refresh {
                return Err(ApiError::Auth);
            }
            Ok(self.issue(&mut st, &s.feature_code))
        })
    }

    fn logout<'a>(&'a self, s: &'a Session) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::Logout);
            self.check(&st, s)?;
            st.valid_sid.clear();
            Ok(())
        })
    }

    fn devices<'a>(&'a self, s: &'a Session) -> BoxFut<'a, Result<Vec<CloudDevice>, ApiError>> {
        Box::pin(async move { self.devices_sync(s) })
    }

    fn ptz<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        dir: PtzDirection,
        action: PtzAction,
        speed: u8,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            self.check(&st, s)?;
            let d = self.device(serial)?;
            if !d.ptz {
                return Err(ApiError::NotSupported);
            }
            if !d.online {
                return Err(ApiError::DeviceOffline);
            }
            st.calls.push(FakeCall::Ptz {
                serial: serial.to_string(),
                dir,
                action,
                speed,
            });
            Ok(())
        })
    }

    fn ptz_point<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        x: f64,
        y: f64,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            if !x.is_finite()
                || !y.is_finite()
                || !(0.0..=1.0).contains(&x)
                || !(0.0..=1.0).contains(&y)
            {
                return Err(ApiError::Protocol(
                    "point coordinates must be in 0..=1".into(),
                ));
            }
            let mut st = self.st();
            self.control(&st, s, serial, |d| d.tap_to_point.unwrap_or(d.ptz))?;
            st.ptz_points.push((serial.to_string(), x, y));
            Ok(())
        })
    }

    fn presets<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<Vec<CloudPreset>, ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::Presets {
                serial: serial.to_string(),
            });
            self.check(&st, s)?;
            let d = self.device(serial)?;
            if d.presets.is_empty() {
                return Err(ApiError::NotSupported);
            }
            Ok(st.presets.get(serial).cloned().unwrap_or_default())
        })
    }

    fn goto_preset<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        index: u32,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::GotoPreset {
                serial: serial.to_string(),
                index,
            });
            self.check(&st, s)?;
            let d = self.device(serial)?;
            if d.presets.is_empty()
                || !st
                    .presets
                    .get(serial)
                    .is_some_and(|list| list.iter().any(|p| p.index == index))
            {
                return Err(ApiError::NotSupported);
            }
            if !d.online {
                return Err(ApiError::DeviceOffline);
            }
            Ok(())
        })
    }

    fn set_preset<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        name: Option<&'a str>,
    ) -> BoxFut<'a, Result<u32, ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::SetPreset {
                serial: serial.to_string(),
                name: name.map(str::to_string),
            });
            self.check(&st, s)?;
            let d = self.device(serial)?;
            if d.presets.is_empty() {
                return Err(ApiError::NotSupported);
            }
            if !d.online {
                return Err(ApiError::DeviceOffline);
            }
            let list = st.presets.entry(serial.to_string()).or_default();
            let next_index = list
                .iter()
                .map(|p| p.index)
                .max()
                .unwrap_or(0)
                .saturating_add(1);
            let preset_name = name
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("Preset {next_index}"));
            list.push(CloudPreset {
                index: next_index,
                name: preset_name,
            });
            Ok(next_index)
        })
    }

    fn rename_preset<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        index: u32,
        name: &'a str,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::RenamePreset {
                serial: serial.to_string(),
                index,
                name: name.to_string(),
            });
            self.check(&st, s)?;
            let d = self.device(serial)?;
            if d.presets.is_empty() {
                return Err(ApiError::NotSupported);
            }
            if !d.online {
                return Err(ApiError::DeviceOffline);
            }
            let preset = st
                .presets
                .get_mut(serial)
                .and_then(|list| list.iter_mut().find(|p| p.index == index))
                .ok_or(ApiError::NotSupported)?;
            preset.name = name.to_string();
            Ok(())
        })
    }

    fn remove_preset<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        index: u32,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::RemovePreset {
                serial: serial.to_string(),
                index,
            });
            self.check(&st, s)?;
            let d = self.device(serial)?;
            if d.presets.is_empty() {
                return Err(ApiError::NotSupported);
            }
            if !d.online {
                return Err(ApiError::DeviceOffline);
            }
            let list = st.presets.get_mut(serial).ok_or(ApiError::NotSupported)?;
            let before = list.len();
            list.retain(|p| p.index != index);
            if list.len() == before {
                return Err(ApiError::NotSupported);
            }
            Ok(())
        })
    }

    /// Scripted alarms, newest first, continued after `end_time` (the id of the last alarm
    /// of the previous page). An unknown id is treated as "from the newest" so a test
    /// never gets stuck. Pages hold `alarm_page_size` alarms (all when unset).
    fn alarms<'a>(
        &'a self,
        s: &'a Session,
        date: &'a str,
        end_time: Option<&'a str>,
    ) -> BoxFut<'a, Result<Vec<CloudAlarm>, ApiError>> {
        // The day is recorded, not filtered on: fixture alarms carry fixed dates.
        let cursor = end_time;
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::Alarms {
                date: date.to_string(),
                end_time: end_time.map(str::to_string),
            });
            self.check(&st, s)?;
            if let Some(left) = st.alarm_budget.as_mut() {
                if *left == 0 {
                    return Err(ApiError::RateLimited);
                }
                *left -= 1;
            }
            let newest_first: Vec<&FakeAlarm> = self.fixture.alarms.iter().rev().collect();
            let start = match cursor {
                None => 0,
                Some(id) => newest_first
                    .iter()
                    .position(|a| a.id == id)
                    .map(|i| i + 1)
                    .unwrap_or(0),
            };
            let page = self.fixture.alarm_page_size.unwrap_or(usize::MAX);
            Ok(newest_first[start.min(newest_first.len())..]
                .iter()
                .take(page)
                .map(|a| CloudAlarm {
                    id: a.id.clone(),
                    serial: a.serial.clone(),
                    raw_kind: a.raw_kind.clone(),
                    title: None,
                    at: a.at.clone(),
                    pic_url: a.has_picture.then(|| format!("fake:///alarm/{}", a.id)),
                })
                .collect())
        })
    }

    /// Any `fake:///alarm/<id>` url serves [`FAKE_ALARM_PICTURE_PNG`]; anything else is
    /// `NotSupported` (no fixture picture for that alarm).
    fn alarm_picture<'a>(
        &'a self,
        s: &'a Session,
        url: &'a str,
        _key: Option<SecretValue>,
    ) -> BoxFut<'a, Result<AlarmPicture, ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::AlarmPicture);
            self.check(&st, s)?;
            if url.starts_with("fake:///alarm/") {
                Ok(AlarmPicture {
                    mime: "image/png",
                    bytes: FAKE_ALARM_PICTURE_PNG.to_vec(),
                })
            } else {
                Err(ApiError::NotSupported)
            }
        })
    }

    fn switches<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<Vec<CloudSwitch>, ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::Switches {
                serial: serial.to_string(),
            });
            self.check(&st, s)?;
            let d = self.device(serial)?;
            Ok(Self::switches_of(&st, d))
        })
    }

    fn set_switch<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        kind: u32,
        on: bool,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::SetSwitch {
                serial: serial.to_string(),
                kind,
                on,
            });
            self.control(&st, s, serial, |d| {
                d.switches.iter().any(|w| w.kind == kind)
            })?;
            st.switches.insert((serial.to_string(), kind), on);
            Ok(())
        })
    }

    fn siren<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        on: bool,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::Siren {
                serial: serial.to_string(),
                on,
            });
            self.control(&st, s, serial, |d| d.siren)
        })
    }

    fn reboot<'a>(&'a self, s: &'a Session, serial: &'a str) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::Reboot {
                serial: serial.to_string(),
            });
            self.control(&st, s, serial, |_| true)
        })
    }

    fn storage<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<Vec<CloudStorage>, ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::Storage {
                serial: serial.to_string(),
            });
            self.control(&st, s, serial, |_| true)?;
            if st.unreadable_storage {
                return Err(ApiError::Protocol(
                    "storage list missing or unreadable".into(),
                ));
            }
            let d = self.device(serial)?;
            Ok(d.storage.iter().enumerate().map(fake_card).collect())
        })
    }

    fn cloud_videos<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<Vec<CloudVideo>, ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::CloudVideos {
                serial: serial.to_string(),
            });
            self.check(&st, s)?;
            // No plan: the camera has no cloud recordings to list.
            let list = self
                .device(serial)?
                .cloud
                .as_ref()
                .ok_or(ApiError::NotSupported)?;
            Ok(list
                .iter()
                .map(|&[start_unix, stop_unix]| CloudVideo {
                    start_unix,
                    stop_unix,
                })
                .collect())
        })
    }

    fn flip<'a>(&'a self, s: &'a Session, serial: &'a str) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::Flip {
                serial: serial.to_string(),
            });
            self.control(&st, s, serial, |d| d.image_flip)
        })
    }

    fn sensitivity<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<u8, ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::Sensitivity {
                serial: serial.to_string(),
            });
            self.control(&st, s, serial, |d| d.detection_sensitivity.is_some())?;
            st.sensitivity
                .get(serial)
                .copied()
                .ok_or(ApiError::NotSupported)
        })
    }

    fn set_sensitivity<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        level: u8,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::SetSensitivity {
                serial: serial.to_string(),
                level,
            });
            self.control(&st, s, serial, |d| d.detection_sensitivity.is_some())?;
            if !(1..=6).contains(&level) {
                return Err(ApiError::Protocol("sensitivity must be 1..=6".into()));
            }
            st.sensitivity.insert(serial.to_string(), level);
            Ok(())
        })
    }

    fn motion_area<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<CloudArea, ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::MotionArea {
                serial: serial.to_string(),
            });
            self.control(&st, s, serial, |d| d.motion_area.is_some())?;
            if let Some((left, code)) = st.area_read_budget.as_mut() {
                if *left == 0 {
                    return Err(ApiError::Vendor { code: code.clone() });
                }
                *left -= 1;
            }
            st.motion_area
                .get(serial)
                .cloned()
                .ok_or(ApiError::NotSupported)
        })
    }

    fn set_motion_area<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        area: &'a str,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::SetMotionArea {
                serial: serial.to_string(),
                area: area.to_string(),
            });
            self.control(&st, s, serial, |d| d.motion_area.is_some())?;
            if let Some(left) = st.area_write_budget.as_mut() {
                if *left == 0 {
                    return Err(ApiError::Vendor {
                        code: "2009".into(),
                    });
                }
                *left -= 1;
            }
            if st.ignore_area_writes {
                return Ok(());
            }
            let Some(cur) = st.motion_area.get(serial).cloned() else {
                return Err(ApiError::NotSupported);
            };
            let body = serde_json::json!({
                "data": {"width": cur.width, "height": cur.height, "area": area}
            });
            let mut new = parse_motion_area(&body)
                .map_err(|_| ApiError::Protocol("bad motion area".into()))?;
            if cur.encoding == AreaEncoding::Packed {
                if motion_area_string(&new.rows, new.width, cur.encoding) != area {
                    return Err(ApiError::Protocol("bad motion area".into()));
                }
                new.encoding = cur.encoding;
            }
            st.motion_area.insert(serial.to_string(), new);
            Ok(())
        })
    }

    fn optionals<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<CloudOptionals, ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::Optionals {
                serial: serial.to_string(),
            });
            self.check(&st, s)?;
            if let Some(code) = st.fail_optionals_once.take() {
                return Err(ApiError::Vendor { code });
            }
            let d = self.device(serial)?;
            Ok(CloudOptionals {
                night_vision: st.night_vision.get(serial).copied(),
                human_detect_type: st.human_detect.get(serial).copied(),
                vehicle_detect_type: st.vehicle_detect.get(serial).copied(),
                smart_fill_light: st.smart_fill_light.get(serial).copied(),
                image_flip_iot: st.image_flip_iot.get(serial).copied(),
                image_flip_iot_target: st
                    .image_flip_iot
                    .get(serial)
                    .map(|_| d.image_flip_iot_target.clone().unwrap_or_default()),
                image_flip_style: None,
                switches: Self::switches_of(&st, d),
            })
        })
    }

    fn set_key_value<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        key: &'a str,
        value: &'a str,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::SetKeyValue {
                serial: serial.to_string(),
                key: key.to_string(),
                value: value.to_string(),
            });
            self.control(&st, s, serial, |_| true)?;
            let parsed: serde_json::Value = serde_json::from_str(value)
                .map_err(|_| ApiError::Protocol("invalid keyValue JSON".into()))?;
            match key {
                "Alarm_DetectHumanCar" => {
                    let t = parsed
                        .get("type")
                        .and_then(serde_json::Value::as_i64)
                        .ok_or_else(|| ApiError::Protocol("missing type".into()))?;
                    st.human_detect.insert(serial.to_string(), t);
                }
                "Alarm_AdvancedDetect" => {
                    let t = parsed
                        .get("type")
                        .and_then(serde_json::Value::as_i64)
                        .ok_or_else(|| ApiError::Protocol("missing type".into()))?;
                    st.vehicle_detect.insert(serial.to_string(), t);
                }
                "NightVision_Model" => {
                    let gt = parsed
                        .get("graphicType")
                        .and_then(serde_json::Value::as_u64)
                        .and_then(|n| u8::try_from(n).ok())
                        .ok_or_else(|| ApiError::Protocol("missing graphicType".into()))?;
                    let entry = st.night_vision.entry(serial.to_string()).or_default();
                    entry.graphic_type = gt;
                    if let Some(lum) = parsed
                        .get("luminance")
                        .and_then(serde_json::Value::as_u64)
                        .and_then(|n| u32::try_from(n).ok())
                    {
                        entry.luminance = lum;
                    }
                    if let Some(dur) = parsed
                        .get("duration")
                        .and_then(serde_json::Value::as_u64)
                        .and_then(|n| u32::try_from(n).ok())
                    {
                        entry.duration = dur;
                    }
                }
                _ => return Err(ApiError::NotSupported),
            }
            Ok(())
        })
    }

    fn set_smart_fill_light<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        enabled: bool,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::SetSmartFillLight {
                serial: serial.to_string(),
                enabled,
            });
            self.control(&st, s, serial, |d| d.smart_fill_light.is_some())?;
            st.smart_fill_light.insert(serial.to_string(), enabled);
            Ok(())
        })
    }

    fn set_image_flip_iot<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        enabled: bool,
        target: Option<&'a IotFeatureTarget>,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let mut st = self.st();
            st.calls.push(FakeCall::SetImageFlipIot {
                serial: serial.to_string(),
                enabled,
                target: target.cloned().unwrap_or_default(),
            });
            self.control(&st, s, serial, |d| d.image_flip_iot.is_some())?;
            if let Some(code) = &st.fail_image_flip_iot {
                return Err(ApiError::Vendor { code: code.clone() });
            }
            st.image_flip_iot.insert(serial.to_string(), enabled);
            Ok(())
        })
    }

    fn set_image_flip_iot_styled<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        enabled: bool,
        target: Option<&'a IotFeatureTarget>,
        style: Option<&'a str>,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        self.st().image_flip_styles.push(style.map(str::to_string));
        self.set_image_flip_iot(s, serial, enabled, target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(password: &str, sms: Option<&str>) -> LoginRequest {
        LoginRequest {
            account: "fake-user".into(),
            password: SecretString::from(password.to_string()),
            region: None,
            sms_code: sms.map(|c| SecretString::from(c.to_string())),
            image_code: None,
            feature_code: "feature-code".into(),
        }
    }

    async fn signed_in(api: &FakeApi) -> Session {
        match api.login(&req("FAKE-PASSWORD", None)).await.unwrap() {
            LoginOutcome::Session(s) => s,
            LoginOutcome::MfaRequired => panic!("unexpected MFA"),
        }
    }

    #[tokio::test]
    async fn wrong_password_is_auth() {
        let api = FakeApi::from_fixture(FakeFixture::standard());
        assert!(matches!(
            api.login(&req("nope", None)).await,
            Err(ApiError::Auth)
        ));
    }

    #[tokio::test]
    async fn mfa_flow_asks_then_checks_the_code() {
        let api = FakeApi::from_fixture(FakeFixture::with_mfa());
        assert!(matches!(
            api.login(&req("FAKE-PASSWORD", None)).await,
            Ok(LoginOutcome::MfaRequired)
        ));
        assert!(matches!(
            api.login(&req("FAKE-PASSWORD", Some("000000"))).await,
            Err(ApiError::MfaWrong)
        ));
        assert!(matches!(
            api.login(&req("FAKE-PASSWORD", Some("123456"))).await,
            Ok(LoginOutcome::Session(_))
        ));
    }

    #[tokio::test]
    async fn expired_session_needs_a_refresh() {
        let api = FakeApi::from_fixture(FakeFixture::standard());
        let s = signed_in(&api).await;
        assert_eq!(api.devices(&s).await.unwrap().len(), 2);
        api.expire_session();
        assert!(matches!(
            api.devices(&s).await,
            Err(ApiError::SessionExpired)
        ));
        let fresh = api.refresh(&s).await.unwrap();
        assert!(api.devices(&fresh).await.is_ok());
        assert_ne!(
            fresh.session_id.expose_secret(),
            s.session_id.expose_secret()
        );
    }

    #[tokio::test]
    async fn rejected_refresh_is_auth() {
        let api = FakeApi::from_fixture(FakeFixture::standard());
        let s = signed_in(&api).await;
        api.reject_refresh();
        assert!(matches!(api.refresh(&s).await, Err(ApiError::Auth)));
    }

    #[tokio::test]
    async fn ptz_is_recorded_and_checked() {
        let api = FakeApi::from_fixture(FakeFixture::standard());
        let s = signed_in(&api).await;
        api.ptz(&s, "FAKE0000001", PtzDirection::Left, PtzAction::Start, 4)
            .await
            .unwrap();
        assert_eq!(
            api.ptz_calls(),
            vec![(PtzAction::Start, PtzDirection::Left, 4)]
        );
        assert!(matches!(
            api.ptz(&s, "FAKE0000002", PtzDirection::Up, PtzAction::Start, 1)
                .await,
            Err(ApiError::NotSupported)
        ));
        assert_eq!(api.ptz_calls().len(), 1);
    }

    #[tokio::test]
    async fn controls_are_recorded_checked_and_can_fail() {
        let api = FakeApi::from_fixture(FakeFixture::standard());
        let s = signed_in(&api).await;
        api.set_switch(&s, "FAKE0000001", 7, true).await.unwrap();
        assert_eq!(api.switch_state("FAKE0000001", 7), Some(true));
        let rows = api.switches(&s, "FAKE0000001").await.unwrap();
        assert!(rows.contains(&CloudSwitch { kind: 7, on: true }));
        assert!(matches!(
            api.set_switch(&s, "FAKE0000002", 7, true).await,
            Err(ApiError::NotSupported)
        ));
        assert!(matches!(
            api.siren(&s, "FAKE0000002", true).await,
            Err(ApiError::NotSupported)
        ));
        api.siren(&s, "FAKE0000001", true).await.unwrap();
        api.flip(&s, "FAKE0000001").await.unwrap();
        api.fail_controls("2009");
        assert!(matches!(
            api.set_switch(&s, "FAKE0000001", 7, false).await,
            Err(ApiError::Vendor { .. })
        ));
        assert_eq!(api.switch_state("FAKE0000001", 7), Some(true));
    }

    #[tokio::test]
    async fn presets_list_and_goto() {
        let api = FakeApi::from_fixture(FakeFixture::standard());
        let s = signed_in(&api).await;
        let presets = api.presets(&s, "FAKE0000001").await.unwrap();
        assert_eq!(presets.len(), 2);
        assert!(api.goto_preset(&s, "FAKE0000001", 2).await.is_ok());
        assert!(matches!(
            api.goto_preset(&s, "FAKE0000001", 9).await,
            Err(ApiError::NotSupported)
        ));
        assert!(matches!(
            api.presets(&s, "FAKE0000002").await,
            Err(ApiError::NotSupported)
        ));
    }

    #[tokio::test]
    async fn captcha_fixture_gates_the_code_on_the_image_answer() {
        let api = FakeApi::from_fixture(FakeFixture {
            captcha: Some("ab12".into()),
            ..FakeFixture::with_mfa()
        });
        let mut r = req("FAKE-PASSWORD", None);
        assert!(matches!(
            api.send_mfa_code(&r).await,
            Err(ApiError::CaptchaRequired)
        ));
        let image = api.captcha(&r).await.unwrap();
        assert_eq!(image.mime, "image/png");
        assert!(image.bytes.starts_with(b"\x89PNG"));
        r.image_code = Some(SecretString::from("zzzz".to_string()));
        assert!(matches!(
            api.send_mfa_code(&r).await,
            Err(ApiError::CaptchaRequired)
        ));
        r.image_code = Some(SecretString::from("AB12".to_string()));
        assert!(api.send_mfa_code(&r).await.is_ok());
    }

    fn alarm(id: &str, serial: &str, raw_kind: &str, at: &str, has_picture: bool) -> FakeAlarm {
        FakeAlarm {
            id: id.into(),
            serial: serial.into(),
            raw_kind: raw_kind.into(),
            at: at.into(),
            has_picture,
        }
    }

    #[tokio::test]
    async fn alarms_are_served_newest_first_and_paged_by_cursor() {
        let api = FakeApi::from_fixture(FakeFixture {
            alarms: vec![
                alarm("a1", "FAKE0000001", "motion", "2026-11-24T08:00:00Z", false),
                alarm("a2", "FAKE0000001", "human", "2026-11-24T08:05:00Z", true),
                alarm(
                    "a3",
                    "FAKE0000002",
                    "visitor",
                    "2026-11-24T08:10:00Z",
                    false,
                ),
            ],
            ..FakeFixture::standard()
        });
        let s = signed_in(&api).await;
        let all = api.alarms(&s, "20261124", None).await.unwrap();
        assert_eq!(
            all.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
            ["a3", "a2", "a1"]
        );
        assert!(all[1].pic_url.is_some());
        assert!(all[0].pic_url.is_none());

        let rest = api.alarms(&s, "20261124", Some("a3")).await.unwrap();
        assert_eq!(
            rest.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
            ["a2", "a1"]
        );

        let unknown_cursor = api.alarms(&s, "20261124", Some("nope")).await.unwrap();
        assert_eq!(unknown_cursor.len(), 3, "an unrecognised cursor restarts");
    }

    #[tokio::test]
    async fn alarm_picture_serves_the_fixture_png_for_a_fake_url_only() {
        let api = FakeApi::from_fixture(FakeFixture {
            alarms: vec![alarm(
                "a1",
                "FAKE0000001",
                "motion",
                "2026-11-24T08:00:00Z",
                true,
            )],
            ..FakeFixture::standard()
        });
        let s = signed_in(&api).await;
        let alarms = api.alarms(&s, "20261124", None).await.unwrap();
        let url = alarms[0].pic_url.as_deref().unwrap();
        let pic = api.alarm_picture(&s, url, None).await.unwrap();
        assert_eq!(pic.mime, "image/png");
        assert_eq!(pic.bytes, FAKE_ALARM_PICTURE_PNG);
        assert!(matches!(
            api.alarm_picture(&s, "https://example.com/x.png", None)
                .await,
            Err(ApiError::NotSupported)
        ));
    }

    #[test]
    fn fixture_file_parses() {
        let f = FakeFixture::from_json(
            r#"{"accountId":"ezv-12b2ace6cd5e","fields":{"account":"fake-user","password":"FAKE-PASSWORD","region":""}}"#,
        )
        .unwrap();
        assert!(!f.mfa);
        assert!(f.devices.is_none());
        assert_eq!(f.fields.account, "fake-user");
    }
}
