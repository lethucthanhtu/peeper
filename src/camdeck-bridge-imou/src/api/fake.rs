//! In-memory stand-in for the Imou cloud API used in `--fake` mode and unit tests.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use camdeck_bridge::proto::methods::{
    AreaKind, DetectionAreaValue, SettingKey, SettingValue, StorageCard, StorageState,
};
use camdeck_bridge_sdk::lock;
use secrecy::SecretString;
use serde::Deserialize;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::{
    AlarmPicture, ApiError, BoxFut, CloudAlarm, CloudApi, CloudChannel, CloudDevice, CloudPreset,
    CloudRecord, DEFAULT_API_HOST, Session, account_id_for,
};

/// The fake account fixture format.
#[derive(Clone, Debug, Deserialize)]
pub struct FakeFixture {
    #[serde(default)]
    pub account_id: Option<String>,
    pub fields: HashMap<String, String>,
}

impl FakeFixture {
    /// Loads from JSON text.
    pub fn from_json(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|e| format!("invalid fake fixture JSON: {e}"))
    }

    /// Built-in standard test fixture.
    #[must_use]
    pub fn standard() -> Self {
        let mut fields = HashMap::new();
        fields.insert("appId".into(), "fake-imou-app-id".into());
        fields.insert("appSecret".into(), "fake-imou-app-secret".into());
        fields.insert("password".into(), "fake-password".into());
        Self {
            account_id: Some("imo-fake-test".into()),
            fields,
        }
    }
}

struct CameraSettingsState {
    privacy: bool,
    siren: bool,
    alarm_light: bool,
    image_flip: bool,
    night_vision: String,
    human_detection: bool,
    vehicle_detection: bool,
    status_led: bool,
    tracking: bool,
    area: DetectionAreaValue,
}

impl Default for CameraSettingsState {
    fn default() -> Self {
        Self {
            privacy: false,
            siren: false,
            alarm_light: false,
            image_flip: false,
            night_vision: "smart".into(),
            human_detection: true,
            vehicle_detection: false,
            status_led: true,
            tracking: false,
            // 18 rows of 22 cells, all watched.
            area: DetectionAreaValue::from_row_masks(
                AreaKind::Motion,
                18,
                22,
                &[(1 << 22) - 1; 18],
            )
            .unwrap_or_else(|| unreachable!("a valid grid")),
        }
    }
}

/// Simulated in-memory cloud API.
pub struct FakeApi {
    pub fixture: FakeFixture,
    settings: Mutex<HashMap<String, CameraSettingsState>>,
    collections: Mutex<HashMap<String, Vec<CloudPreset>>>,
    alarms: Mutex<Vec<CloudAlarm>>,
    reboots: Mutex<Vec<String>>,
    /// The `appId` of the session behind each reboot, in the same order as `reboots`.
    reboot_apps: Mutex<Vec<String>>,
    /// Per `appId`, the only serials that account lists (an account not in here lists all).
    devices_by_app: Mutex<HashMap<String, Vec<String>>>,
    /// How many times the device list was requested.
    devices_calls: AtomicU32,
    /// When set, listing devices fails with an offline error.
    fail_devices: AtomicBool,
    /// How long listing devices takes, in milliseconds, so calls can overlap.
    devices_delay_ms: AtomicU32,
    /// `region` strings sent to the alarm region write, in order.
    area_writes: Mutex<Vec<String>>,
    /// When set, area writes succeed but the camera keeps its old area.
    ignore_area_writes: AtomicBool,
    /// When set, reading the area fails.
    fail_area_reads: AtomicBool,
    /// Area writes still allowed before they fail; `u32::MAX` means no limit.
    area_write_budget: AtomicU32,
}

impl FakeApi {
    /// Builds from a fixture.
    #[must_use]
    pub fn from_fixture(fixture: FakeFixture) -> Self {
        let mut collections = HashMap::new();
        collections.insert(
            "9H03FA9PAZ5E821".to_string(),
            vec![
                CloudPreset {
                    index: 1,
                    name: "Front Gate".into(),
                },
                CloudPreset {
                    index: 2,
                    name: "Driveway".into(),
                },
            ],
        );

        let now = OffsetDateTime::now_utc();
        let t1 = now.format(&Rfc3339).unwrap_or_default();
        let t2 = (now - time::Duration::seconds(120))
            .format(&Rfc3339)
            .unwrap_or_default();

        let alarms = vec![
            CloudAlarm {
                id: "alm-fake-002".into(),
                serial: "9H03FA9PAZ5E821".into(),
                raw_kind: "human".into(),
                at: t1,
                pic_url: Some("http://fake.local/pic2.jpg".into()),
            },
            CloudAlarm {
                id: "alm-fake-001".into(),
                serial: "9H03FA9PAZ5E821".into(),
                raw_kind: "motion".into(),
                at: t2,
                pic_url: Some("http://fake.local/pic1.jpg".into()),
            },
        ];

        Self {
            fixture,
            settings: Mutex::new(HashMap::new()),
            collections: Mutex::new(collections),
            alarms: Mutex::new(alarms),
            reboots: Mutex::new(Vec::new()),
            reboot_apps: Mutex::new(Vec::new()),
            devices_by_app: Mutex::new(HashMap::new()),
            devices_calls: AtomicU32::new(0),
            fail_devices: AtomicBool::new(false),
            devices_delay_ms: AtomicU32::new(0),
            area_writes: Mutex::new(Vec::new()),
            ignore_area_writes: AtomicBool::new(false),
            fail_area_reads: AtomicBool::new(false),
            area_write_budget: AtomicU32::new(u32::MAX),
        }
    }

    /// `region` strings written to the alarm region, oldest first.
    #[must_use]
    pub fn area_writes(&self) -> Vec<String> {
        lock(&self.area_writes).clone()
    }

    /// Makes area writes succeed without changing the area, like a camera that ignores them.
    pub fn ignore_area_writes(&self) {
        self.ignore_area_writes.store(true, Ordering::SeqCst);
    }

    /// Lets only the next `n` area writes through; later ones fail with a vendor error and
    /// are not recorded.
    pub fn fail_area_writes_after(&self, n: u32) {
        self.area_write_budget.store(n, Ordering::SeqCst);
    }

    /// Makes area reads fail with a vendor error.
    pub fn fail_area_reads(&self) {
        self.fail_area_reads.store(true, Ordering::SeqCst);
    }

    /// Serials that received a reboot, oldest first.
    #[must_use]
    pub fn reboots(&self) -> Vec<String> {
        lock(&self.reboots).clone()
    }

    /// `appId`s of the sessions that sent a reboot, oldest first (pairs with
    /// [`FakeApi::reboots`]).
    #[must_use]
    pub fn reboot_apps(&self) -> Vec<String> {
        lock(&self.reboot_apps).clone()
    }

    /// Makes the account that logged in with `app_id` list only `serials`, so a test can
    /// give two accounts different cameras.
    pub fn list_only(&self, app_id: &str, serials: &[&str]) {
        lock(&self.devices_by_app).insert(
            app_id.to_string(),
            serials.iter().map(|s| (*s).to_string()).collect(),
        );
    }

    /// How many times the device list was requested, failed calls included.
    #[must_use]
    pub fn devices_calls(&self) -> u32 {
        self.devices_calls.load(Ordering::SeqCst)
    }

    /// Makes listing devices fail with an offline error (or work again).
    pub fn fail_devices(&self, fail: bool) {
        self.fail_devices.store(fail, Ordering::SeqCst);
    }

    /// Makes every device listing take `ms` milliseconds, so concurrent calls overlap.
    pub fn delay_devices(&self, ms: u32) {
        self.devices_delay_ms.store(ms, Ordering::SeqCst);
    }

    /// Builds with the standard test fixture.
    #[must_use]
    pub fn standard() -> Self {
        Self::from_fixture(FakeFixture::standard())
    }
}

impl CloudApi for FakeApi {
    fn login<'a>(
        &'a self,
        app_id: &'a str,
        app_secret: &'a SecretString,
    ) -> BoxFut<'a, Result<Session, ApiError>> {
        Box::pin(async move {
            let account_id = self
                .fixture
                .account_id
                .clone()
                .unwrap_or_else(|| account_id_for(app_id));
            let now = OffsetDateTime::now_utc().unix_timestamp();

            Ok(Session {
                account_id,
                app_id: app_id.to_string(),
                app_secret: app_secret.clone(),
                access_token: SecretString::from("fake-token-simulated"),
                token_expires_at: now + 604800,
                api_domain: DEFAULT_API_HOST.to_string(),
                daily_token_requests: Arc::new(AtomicU32::new(1)),
                daily_token_reset_date: Arc::new(Mutex::new("2026-11-25".into())),
            })
        })
    }

    fn refresh_token<'a>(&'a self, s: &'a Session) -> BoxFut<'a, Result<Session, ApiError>> {
        Box::pin(async move {
            let now = OffsetDateTime::now_utc().unix_timestamp();
            Ok(Session {
                account_id: s.account_id.clone(),
                app_id: s.app_id.clone(),
                app_secret: s.app_secret.clone(),
                access_token: SecretString::from("fake-token-renewed"),
                token_expires_at: now + 604800,
                api_domain: s.api_domain.clone(),
                daily_token_requests: s.daily_token_requests.clone(),
                daily_token_reset_date: s.daily_token_reset_date.clone(),
            })
        })
    }

    fn devices<'a>(&'a self, s: &'a Session) -> BoxFut<'a, Result<Vec<CloudDevice>, ApiError>> {
        Box::pin(async move {
            self.devices_calls.fetch_add(1, Ordering::SeqCst);
            let delay = self.devices_delay_ms.load(Ordering::SeqCst);
            if delay > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(u64::from(delay))).await;
            }
            if self.fail_devices.load(Ordering::SeqCst) {
                return Err(ApiError::Offline("fake device list failure".into()));
            }
            let d1 = CloudDevice {
                serial: "9H03FA9PAZ5E821".into(),
                name: "Living Room Cruiser".into(),
                model: Some("IPC-A42P-L".into()),
                firmware: Some("V2.680.0000000.1.R".into()),
                online: true,
                abilities: "PT,PTZ,CloseCamera,Siren,WhiteLight,FrameReverse,BreathingLight,NVM,MotionDetect,HeaderDetect,AiCar,SmartTracking,Audio,LocalStorage,CloudStorage,Alarm".into(),
                channels: vec![CloudChannel {
                    channel_id: "0".into(),
                    name: "Cruiser".into(),
                    online: true,
                    abilities: "PTZ,AlarmLight,WhiteLight".into(),
                }],
                local_ip: Some("192.168.1.100".into()),
            };

            let d2 = CloudDevice {
                serial: "9H03FA9PAZ5E822".into(),
                name: "Front Door Cue".into(),
                model: Some("IPC-C22E".into()),
                firmware: Some("V2.600.0000000.1.R".into()),
                online: true,
                abilities: "CloseCamera,Siren,BreathingLight,Audio,LocalStorage,Alarm".into(),
                channels: vec![CloudChannel {
                    channel_id: "0".into(),
                    name: "Cue".into(),
                    online: true,
                    abilities: "".into(),
                }],
                local_ip: Some("192.168.1.101".into()),
            };

            let mut all = vec![d1, d2];
            if let Some(only) = lock(&self.devices_by_app).get(&s.app_id) {
                all.retain(|d| only.contains(&d.serial));
            }
            Ok(all)
        })
    }

    fn ptz_move<'a>(
        &'a self,
        _s: &'a Session,
        _serial: &'a str,
        _operation: u8,
        _duration_ms: u32,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move { Ok(()) })
    }

    fn collections<'a>(
        &'a self,
        _s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<Vec<CloudPreset>, ApiError>> {
        Box::pin(async move {
            let guard = lock(&self.collections);
            let presets = guard.get(serial).cloned().unwrap_or_default();
            Ok(presets)
        })
    }

    fn turn_collection<'a>(
        &'a self,
        _s: &'a Session,
        serial: &'a str,
        collection_id: u32,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let guard = lock(&self.collections);
            if guard
                .get(serial)
                .is_some_and(|list| list.iter().any(|p| p.index == collection_id))
            {
                return Ok(());
            }
            Err(ApiError::Vendor {
                code: "DV1002".into(),
                msg: "collection point not found".into(),
            })
        })
    }

    fn set_collection<'a>(
        &'a self,
        _s: &'a Session,
        serial: &'a str,
        name: &'a str,
    ) -> BoxFut<'a, Result<u32, ApiError>> {
        Box::pin(async move {
            let mut guard = lock(&self.collections);
            let list = guard.get_mut(serial).ok_or_else(|| ApiError::Vendor {
                code: "DV1002".into(),
                msg: "collection point not found".into(),
            })?;
            if list.iter().any(|p| p.name == name) {
                return Err(ApiError::Vendor {
                    code: "PRESET_AMBIGUOUS".into(),
                    msg: "several preset points share this name, so the cloud cannot address one"
                        .into(),
                });
            }
            let next_id = list
                .iter()
                .map(|p| p.index)
                .max()
                .unwrap_or(0)
                .saturating_add(1);
            list.push(CloudPreset {
                index: next_id,
                name: name.to_string(),
            });
            Ok(next_id)
        })
    }

    fn rename_collection<'a>(
        &'a self,
        _s: &'a Session,
        serial: &'a str,
        id: u32,
        name: &'a str,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let mut guard = lock(&self.collections);
            let preset = guard
                .get_mut(serial)
                .and_then(|list| list.iter_mut().find(|p| p.index == id))
                .ok_or_else(|| ApiError::Vendor {
                    code: "DV1002".into(),
                    msg: "collection point not found".into(),
                })?;
            preset.name = name.to_string();
            Ok(())
        })
    }

    fn delete_collection<'a>(
        &'a self,
        _s: &'a Session,
        serial: &'a str,
        id: u32,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let mut guard = lock(&self.collections);
            let list = guard.get_mut(serial).ok_or_else(|| ApiError::Vendor {
                code: "DV1002".into(),
                msg: "collection point not found".into(),
            })?;
            let before = list.len();
            list.retain(|p| p.index != id);
            if list.len() == before {
                return Err(ApiError::Vendor {
                    code: "DV1002".into(),
                    msg: "collection point not found".into(),
                });
            }
            Ok(())
        })
    }

    fn get_setting<'a>(
        &'a self,
        _s: &'a Session,
        serial: &'a str,
        key: SettingKey,
    ) -> BoxFut<'a, Result<SettingValue, ApiError>> {
        Box::pin(async move {
            let mut guard = lock(&self.settings);
            let state = guard.entry(serial.to_string()).or_default();
            match key {
                SettingKey::Privacy => Ok(SettingValue::Switch(state.privacy)),
                SettingKey::Siren => Ok(SettingValue::Switch(state.siren)),
                SettingKey::AlarmLight => Ok(SettingValue::Switch(state.alarm_light)),
                SettingKey::ImageFlip => Ok(SettingValue::Switch(state.image_flip)),
                SettingKey::NightVision => Ok(SettingValue::Mode(state.night_vision.clone())),
                SettingKey::HumanDetection => Ok(SettingValue::Switch(state.human_detection)),
                SettingKey::VehicleDetection => Ok(SettingValue::Switch(state.vehicle_detection)),
                SettingKey::StatusLed => Ok(SettingValue::Switch(state.status_led)),
                SettingKey::Tracking => Ok(SettingValue::Switch(state.tracking)),
                SettingKey::DetectionArea if self.fail_area_reads.load(Ordering::SeqCst) => {
                    Err(ApiError::Vendor {
                        code: "OP1009".into(),
                        msg: "fake read failure".into(),
                    })
                }
                SettingKey::DetectionArea => Ok(SettingValue::Area(state.area.clone())),
                _ => Err(ApiError::NotSupported),
            }
        })
    }

    fn set_setting<'a>(
        &'a self,
        _s: &'a Session,
        serial: &'a str,
        key: SettingKey,
        value: &'a SettingValue,
    ) -> BoxFut<'a, Result<SettingValue, ApiError>> {
        Box::pin(async move {
            let mut guard = lock(&self.settings);
            let state = guard.entry(serial.to_string()).or_default();
            match (key, value) {
                (SettingKey::Privacy, SettingValue::Switch(v)) => {
                    state.privacy = *v;
                    Ok(SettingValue::Switch(*v))
                }
                (SettingKey::Siren, SettingValue::Switch(v)) => {
                    state.siren = *v;
                    Ok(SettingValue::Switch(*v))
                }
                (SettingKey::AlarmLight, SettingValue::Switch(v)) => {
                    state.alarm_light = *v;
                    Ok(SettingValue::Switch(*v))
                }
                (SettingKey::ImageFlip, SettingValue::Switch(v)) => {
                    state.image_flip = *v;
                    Ok(SettingValue::Switch(*v))
                }
                (SettingKey::NightVision, SettingValue::Mode(m)) => {
                    let canonical = super::vendor::canonical_night_vision(m)
                        .ok_or_else(|| ApiError::Protocol("unknown night vision mode".into()))?;
                    state.night_vision = canonical.to_string();
                    Ok(SettingValue::Mode(canonical.to_string()))
                }
                (SettingKey::HumanDetection, SettingValue::Switch(v)) => {
                    state.human_detection = *v;
                    Ok(SettingValue::Switch(*v))
                }
                (SettingKey::VehicleDetection, SettingValue::Switch(v)) => {
                    state.vehicle_detection = *v;
                    Ok(SettingValue::Switch(*v))
                }
                (SettingKey::StatusLed, SettingValue::Switch(v)) => {
                    state.status_led = *v;
                    Ok(SettingValue::Switch(*v))
                }
                (SettingKey::Tracking, SettingValue::Switch(v)) => {
                    state.tracking = *v;
                    Ok(SettingValue::Switch(*v))
                }
                (SettingKey::DetectionArea, SettingValue::Area(a)) => {
                    let region = super::vendor::region_string(a)
                        .ok_or_else(|| ApiError::Protocol("alarm region is too wide".into()))?;
                    let left = self.area_write_budget.load(Ordering::SeqCst);
                    if left == 0 {
                        return Err(ApiError::Vendor {
                            code: "OP1009".into(),
                            msg: "fake area write failure".into(),
                        });
                    }
                    if left != u32::MAX {
                        self.area_write_budget.store(left - 1, Ordering::SeqCst);
                    }
                    lock(&self.area_writes).push(region);
                    if !self.ignore_area_writes.load(Ordering::SeqCst) {
                        state.area = a.clone();
                    }
                    Ok(SettingValue::Area(a.clone()))
                }
                _ => Err(ApiError::NotSupported),
            }
        })
    }

    fn alarms<'a>(
        &'a self,
        _s: &'a Session,
        serial: Option<&'a str>,
        _cursor_time: Option<i64>,
    ) -> BoxFut<'a, Result<Vec<CloudAlarm>, ApiError>> {
        Box::pin(async move {
            let guard = lock(&self.alarms);
            let filtered: Vec<CloudAlarm> = match serial {
                Some(ser) => guard.iter().filter(|a| a.serial == ser).cloned().collect(),
                None => guard.clone(),
            };
            Ok(filtered)
        })
    }

    fn alarm_picture<'a>(
        &'a self,
        _s: &'a Session,
        _url: &'a str,
    ) -> BoxFut<'a, Result<AlarmPicture, ApiError>> {
        Box::pin(async move {
            // Small 1x1 GIF bytes
            const TINY_GIF: &[u8] = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\xff\xff\xff\x00\x00\x00!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";
            Ok(AlarmPicture {
                mime: "image/gif",
                bytes: TINY_GIF.to_vec(),
            })
        })
    }

    fn reboot<'a>(&'a self, s: &'a Session, serial: &'a str) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            lock(&self.reboots).push(serial.to_string());
            lock(&self.reboot_apps).push(s.app_id.clone());
            Ok(())
        })
    }

    /// The cruiser has a 29 GiB card; every other camera reports an empty slot.
    fn storage<'a>(
        &'a self,
        _s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<Vec<StorageCard>, ApiError>> {
        Box::pin(async move {
            let card = if serial == "9H03FA9PAZ5E821" {
                StorageCard {
                    index: 0,
                    name: None,
                    state: StorageState::Normal,
                    total_bytes: Some(31_254_904_832),
                    free_bytes: Some(3_701_145_600),
                    format_progress: None,
                }
            } else {
                StorageCard {
                    index: 0,
                    name: None,
                    state: StorageState::Absent,
                    total_bytes: None,
                    free_bytes: None,
                    format_progress: None,
                }
            };
            Ok(vec![card])
        })
    }

    /// The cruiser has a cloud plan with three recordings (2025-01-01 00:10, 00:40 and
    /// 03:13 UTC); every other camera has none.
    fn cloud_records<'a>(
        &'a self,
        _s: &'a Session,
        serial: &'a str,
        _begin: i64,
        _end: i64,
    ) -> BoxFut<'a, Result<Vec<CloudRecord>, ApiError>> {
        Box::pin(async move {
            if serial != "9H03FA9PAZ5E821" {
                return Err(ApiError::NotSupported);
            }
            Ok([
                (1_735_690_200, 1_735_690_230),
                (1_735_692_000, 1_735_692_060),
                (1_735_700_000, 1_735_700_100),
            ]
            .into_iter()
            .map(|(start_unix, stop_unix)| CloudRecord {
                start_unix,
                stop_unix,
            })
            .collect())
        })
    }
}
