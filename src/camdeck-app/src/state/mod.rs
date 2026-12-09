//! App state and effects.
//!
//! [`update`] is a pure reducer: it changes [`AppState`] and returns the [`Effect`]s the
//! composition root (`wiring::apply`) executes. It does no I/O. Secrets pass through
//! as effects only and are never stored in the state.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use camdeck_config::areas::{
    Area, AreaLayoutInput, AreaSuggestion, CameraSignalInput, MapPoint, ResolvedMapLayout,
    clean_area_name, compute_map_layout, private_subnet_key, sanitize_areas,
    suggest_areas_from_signals,
};
use camdeck_config::model::{
    CameraConfig, CameraPresetSchedule, Config, DetectionConfig, Layout, PresetArea,
};
use camdeck_config::paths::DataDir;
use camdeck_core::area::DetectionArea;
use camdeck_core::caps::{EventKind, QuickControl, StreamId};
use camdeck_core::ids::{AlarmId, DeviceId, PresetId};
use camdeck_core::traits::Preset;
use camdeck_media::path::{GpuAdapter, TileView};
use camdeck_media::session::StateKind;

use crate::detection_area::AreaMsg;

use crate::sync_flow::SyncFlow;

mod effect;
mod msg;

pub use effect::Effect;
pub use msg::Msg;

mod shell;

use shell::open;
pub use shell::{Banner, BannerKind, Dialog, Dialogs};

mod prefs;

pub use prefs::SettingsView;
use prefs::mcp_allow_after_migration;

mod bridges;

pub use bridges::AccountOp;
use bridges::bridge_display_label;

mod cameras;

use cameras::load_groups;
pub use cameras::{CameraView, GROUP_MAX_CHARS, clean_group};

mod live;

mod ptz;

pub(crate) use ptz::OWN_MOVE_WINDOW;
pub use ptz::{PtzCmd, PtzObservation};

mod recording;

pub use recording::RecordEvent;

mod sync;

mod app_update;

pub use app_update::UpdateStatus;

mod audio;

pub use audio::AudioState;

mod controls;

use controls::{area_effects, quick_effects};

mod playback;

use playback::day_events_request;
pub use playback::{PlaybackListError, PlaybackState, PlaybackStatus};

mod alarms;

use alarms::autoplay_alarm;
pub use alarms::{
    AlarmView, CLOCK_SKEW_TOLERANCE, HISTORY_WINDOW, NotificationCenter, STARTUP_SUMMARY_DELAY,
    ThumbFailure, ThumbPixels, ThumbState,
};

/// Read-only projection of one camera area for the UI and camera list (ADR-0060).
///
/// Linked twin cameras are collapsed to one canonical `DeviceId` (LAN preferred over cloud
/// bridge), and each physical camera appears in at most one area.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AreaSummary {
    pub id: String,
    pub name: String,
    pub cameras: Vec<DeviceId>,
}

/// How long after a preset goto before capturing a fresh thumbnail from the live stream,
/// giving the pan/tilt motor time to reach the target and the picture to settle (ADR-0056).
pub const PRESET_THUMB_GOTO_SETTLE: Duration = Duration::from_secs(4);
/// Shorter settle window after `PtzObserved` already confirmed arrival at a preset (ADR-0056).
pub const PRESET_THUMB_OBSERVED_SETTLE: Duration = Duration::from_millis(1500);

/// What local detection needs to know about where a camera looks (see
/// [`AppState::detect_view`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DetectView {
    /// The preset's detection area; `None` analyses the whole picture.
    pub area: Option<std::sync::Arc<DetectionArea>>,
    /// Counts the camera's moves; a change starts a settle time without detection.
    pub moves: u64,
    /// Peeper sent the camera to a preset and has not seen it arrive: detection waits, so the
    /// new preset's area is never applied to a picture that is still swinging.
    pub travelling: bool,
    /// The observer saw the camera resting on its active preset since the last move: the
    /// picture is still, so `area` applies at once, with no settle time.
    pub arrived: bool,
}

#[derive(Clone, Debug)]
pub struct AppState {
    pub cameras: Vec<CameraView>,
    /// The list group (room) of each camera that has one; saved as `[[camera]] group`. Kept
    /// apart from [`CameraView`] so editing a camera's connection never loses it.
    pub groups: HashMap<DeviceId, String>,
    pub layout: Layout,
    /// Current page of `layout.pages`.
    pub page: usize,
    /// Fullscreen slot on the current page.
    pub fullscreen: Option<usize>,
    pub banners: Vec<Banner>,
    /// The file behind each "saved" banner, for the toast's **Open folder** button (UX-45).
    pub saved_paths: crate::saved_folder::SavedPaths,
    pub tiles: HashMap<DeviceId, TileView>,
    /// Hardware GPUs found at startup (empty until [`Msg::GpuAdaptersFound`] arrives, and on
    /// machines without one). The Settings picker shows when there are two or more.
    pub gpu_adapters: Vec<GpuAdapter>,
    pub dialogs: Dialogs,
    pub settings: SettingsView,
    /// Last stream sent per device, so `StreamChosen` switches only on change.
    pub chosen: HashMap<DeviceId, StreamId>,
    /// PTZ presets per device, fetched when its tile goes live.
    pub presets: HashMap<DeviceId, Vec<Preset>>,
    /// Preset IDs per LAN device whose names were borrowed from a linked cloud twin (ADR-0059).
    pub cloud_named_presets: HashMap<DeviceId, HashSet<PresetId>>,
    /// Decoded preset preview thumbnails keyed by `(device, preset)` with a monotonic revision
    /// so the UI texture cache uploads refreshed frames cleanly (ADR-0056).
    pub preset_thumbs: HashMap<(DeviceId, PresetId), (u64, ThumbPixels)>,
    preset_thumb_rev: u64,
    /// Active playback view, if open.
    pub playback: Option<PlaybackState>,
    /// Whether the 2D area sketch map is open in the central pane (ADR-0060 addendum).
    pub map_open: bool,
    /// When each running recording started.
    pub recordings: HashMap<DeviceId, Instant>,
    pub audio: AudioState,
    /// Push-to-talk (ADR-0017).
    pub talk: crate::talk::TalkState,
    pub quick: crate::quick::QuickState,
    pub cam_settings: crate::cam_settings::CamSettingsState,
    pub area: crate::detection_area::AreaState,
    /// Pacing of preset-area pushes to the cameras (ADR-0027).
    pub area_sync: crate::area_sync::AreaSync,
    pub maint: crate::maintenance::MaintState,
    pub clip: crate::clip::ClipState,
    pub notifications: NotificationCenter,
    /// What running devices report about themselves, for [`AppState::display_name`].
    pub names: crate::names::NameBook,
    /// The update check shown in the About dialog.
    pub update: UpdateStatus,
    /// Sign-in and sync (ADR-0061).
    pub sync: SyncFlow,
    /// When the next record round runs by itself.
    pub sync_auto: crate::record_sync::schedule::AutoSync,
    /// How many AI agents are connected through `peeper-mcp` right now (ADR-0038). The app sets it each frame.
    pub mcp_agents: usize,
    /// How the HTTP helper is doing, for the connect panel. The app sets it each frame.
    pub mcp_http_status: crate::mcp_http::HttpStatus,
    /// Counts token replacements; the app restarts the HTTP listener when it changes.
    pub mcp_http_epoch: u64,
    /// Agent access was switched off once at startup because the saved config allowed agents
    /// before access meant an open loopback port (ADR-0047). The app shows a notice and clears it.
    pub mcp_migrated_off: bool,
    /// A developer build: updates are offered as a download link, never installed in place.
    pub dev_build: bool,
    /// An automatic check is running while an update is ready to install (ADR-0039).
    recheck: bool,
    /// The preset each camera was last sent to; cleared by a manual move, so a camera whose
    /// view is unknown has no entry.
    pub active_preset: HashMap<DeviceId, PresetId>,
    /// How many times each camera was moved; detection lets the picture settle after a change.
    pub ptz_moves: HashMap<DeviceId, u64>,
    ptz_activity: HashMap<DeviceId, Instant>,
    /// The camera's `ptz_moves` when its scheduled goto was sent: a late "reached" counts only
    /// when no other move came in between.
    pending_scheduled: HashMap<DeviceId, u64>,
    /// Cameras whose position is being polled: only there can a preset cleared by a scene jump
    /// be found again.
    pub(crate) ptz_observing: HashSet<DeviceId>,
    /// Preset moves on their way or seen arriving (only cameras whose position is polled, so
    /// the arrival can be seen); see [`DetectView::travelling`] and [`DetectView::arrived`].
    arrivals: crate::preset_arrival::Arrivals,
    /// Cameras whose PTZ commands fail right now; see [`crate::ptz_failure`].
    pub ptz_failures: crate::ptz_failure::PtzFailures,
    pub preset_undo: crate::preset_undo::PresetUndo,
    /// Pure scheduler for timed PTZ preset moves.
    pub preset_scheduler: crate::preset_schedule::PresetScheduler,
    playback_seq: u64,
    /// The alarm lists read for the playback timeline, per camera and day (ADR-0037).
    pub day_events: crate::day_events::DayEvents,
    /// The window is minimised, covered or unfocused (`eco::Window::away`).
    pub window_away: bool,
    /// When the app started. Alarms older than this go to the centre without a toast.
    pub started_at: std::time::SystemTime,
    /// The spatial site map (ADR-0064).
    pub sitemap: crate::sitemap::SitemapState,
}

/// Most decoded preview pixels kept in memory across all cameras (8 MiB, about 35 pictures).
const PRESET_THUMB_MEM_CAP: usize = 8 * 1024 * 1024;

impl AppState {
    pub fn new(dir: &DataDir, config: &Config, layout: Layout) -> AppState {
        let mut s = AppState {
            cameras: config
                .camera
                .iter()
                .cloned()
                .map(CameraView::from)
                .collect(),
            groups: load_groups(&config.camera),
            layout,
            page: 0,
            fullscreen: None,
            banners: Vec::new(),
            saved_paths: Default::default(),
            tiles: HashMap::new(),
            gpu_adapters: Vec::new(),
            dialogs: Dialogs::default(),
            settings: SettingsView {
                language: config.ui.language,
                theme: config.ui.theme,
                accent: config.ui.accent,
                system_title_bar: config.ui.system_title_bar,
                popups_on_top: config.ui.popups_on_top,
                close_to_tray: config.ui.close_to_tray,
                start_minimized: config.ui.start_minimized,
                reduce_motion: config.ui.reduce_motion,
                list_mode: config.ui.list_mode,
                preset_view_mode: config.ui.preset_view_mode,
                decode: config.media.decode,
                decode_adapter: config.media.decode_adapter.clone(),
                mute_live_while_talking: config.media.mute_live_while_talking,
                sharper_zoom: config.media.sharper_zoom,
                snapshot_dir: config.snapshots.dir.clone(),
                record_dir: config.recordings.dir.clone(),
                clip_dir: config.recordings.clip_dir.clone(),
                videos_dir: crate::paths::videos_dir(),
                log_level: config.log_level.clone(),
                notifications: config.notifications.clone(),
                gamepad: config.gamepad.clone(),
                shortcuts: config.shortcuts.clone(),
                updates: config.updates.clone(),
                eco: config.performance.eco,
                mcp_allow: mcp_allow_after_migration(&config.mcp),
                mcp_control: config.mcp.control && mcp_allow_after_migration(&config.mcp),
                mcp_confirmation: config.mcp.confirmation,
                mcp_http_port: config.mcp.http_port,
                cloud_off: config.sync.cloud_off,
                run_on_startup: false,
                detection: config.detection.clone(),
                bridges: config.bridges.clone(),
                preset_names: config.preset_names.clone(),
                preset_areas: config.preset_areas.clone(),
                preset_area_sync: config.preset_area_sync.clone(),
                live_quality: config.live_quality.clone(),
                preset_schedules: config.preset_schedules.clone(),
                areas: sanitize_areas(config.areas.clone()),
                map_cameras: config
                    .map_cameras
                    .iter()
                    .filter_map(|(k, v)| v.sanitize().map(|p| (k.clone(), p)))
                    .collect(),
                snapshots_default: dir.snapshots_default(),
                recordings_default: dir.recordings_default(),
                detect_gpu_marker: dir.detect_gpu_marker(),
            },
            chosen: HashMap::new(),
            presets: HashMap::new(),
            cloud_named_presets: HashMap::new(),
            preset_thumbs: HashMap::new(),
            preset_thumb_rev: 0,
            active_preset: HashMap::new(),
            ptz_moves: HashMap::new(),
            ptz_activity: HashMap::new(),
            pending_scheduled: HashMap::new(),
            ptz_observing: HashSet::new(),
            arrivals: crate::preset_arrival::Arrivals::default(),
            ptz_failures: crate::ptz_failure::PtzFailures::default(),
            preset_undo: crate::preset_undo::PresetUndo::default(),
            playback: None,
            map_open: false,
            recordings: HashMap::new(),
            audio: AudioState::default(),
            talk: crate::talk::TalkState::default(),
            quick: crate::quick::QuickState::default(),
            cam_settings: crate::cam_settings::CamSettingsState::default(),
            area: crate::detection_area::AreaState::default(),
            area_sync: crate::area_sync::AreaSync::default(),
            maint: crate::maintenance::MaintState::default(),
            clip: crate::clip::ClipState::default(),
            notifications: NotificationCenter::default(),
            names: Default::default(),
            update: UpdateStatus::Idle,
            sync: SyncFlow::default(),
            sync_auto: Default::default(),
            mcp_agents: 0,
            mcp_http_status: crate::mcp_http::HttpStatus::Off,
            mcp_http_epoch: 0,
            mcp_migrated_off: config.mcp.allow && !mcp_allow_after_migration(&config.mcp),
            dev_build: false,
            recheck: false,
            preset_scheduler: crate::preset_schedule::PresetScheduler::new(),
            playback_seq: 0,
            day_events: Default::default(),
            window_away: false,
            started_at: std::time::SystemTime::now(),
            sitemap: Default::default(),
        };
        s.normalize_layout();
        if let Some((page, slot)) = s.layout.fullscreen
            && page < s.layout.pages.len()
        {
            s.page = page;
            s.fullscreen = Some(slot);
        }
        s
    }

    /// The config to save for `Effect::SaveConfig`.
    pub fn to_config(&self) -> Config {
        let mut c = Config {
            log_level: self.settings.log_level.clone(),
            camera: self
                .cameras
                .iter()
                .map(|v| {
                    let mut c = CameraConfig::from(v);
                    c.group = self.group(&v.id).unwrap_or_default().to_owned();
                    c
                })
                .collect(),
            bridges: self.settings.bridges.clone(),
            ..Config::default()
        };
        c.ui.language = self.settings.language;
        c.ui.theme = self.settings.theme;
        c.ui.accent = self.settings.accent;
        c.ui.list_mode = self.settings.list_mode;
        c.ui.preset_view_mode = self.settings.preset_view_mode;
        c.ui.system_title_bar = self.settings.system_title_bar;
        c.ui.popups_on_top = self.settings.popups_on_top;
        c.ui.close_to_tray = self.settings.close_to_tray;
        c.ui.start_minimized = self.settings.start_minimized;
        c.ui.reduce_motion = self.settings.reduce_motion;
        c.media.decode = self.settings.decode;
        c.media.decode_adapter = self.settings.decode_adapter.clone();
        c.media.mute_live_while_talking = self.settings.mute_live_while_talking;
        c.media.sharper_zoom = self.settings.sharper_zoom;
        c.snapshots.dir = self.settings.snapshot_dir.clone();
        c.recordings.dir = self.settings.record_dir.clone();
        c.recordings.clip_dir = self.settings.clip_dir.clone();
        c.notifications = self.settings.notifications.clone();
        c.gamepad = self.settings.gamepad.clone();
        c.shortcuts = self.settings.shortcuts.clone();
        c.updates = self.settings.updates.clone();
        c.performance.eco = self.settings.eco;
        c.mcp.allow = self.settings.mcp_allow;
        c.mcp.control = self.settings.mcp_control;
        c.mcp.confirmation = self.settings.mcp_confirmation;
        // `http` now records that access was granted knowing it opens a port (ADR-0047).
        c.mcp.http = self.settings.mcp_allow;
        c.mcp.http_port = self.settings.mcp_http_port;
        c.sync.cloud_off = self.settings.cloud_off;
        c.detection = self.settings.detection.clone();
        c.preset_names = self.settings.preset_names.clone();
        c.preset_areas = self.settings.preset_areas.clone();
        c.preset_area_sync = self.settings.preset_area_sync.clone();
        c.live_quality = self.settings.live_quality.clone();
        c.preset_schedules = self.settings.preset_schedules.clone();
        c.areas = self.settings.areas.clone();
        c.map_cameras = self.settings.map_cameras.clone();
        c
    }

    pub fn preset_names_for(&self, id: &DeviceId) -> Option<&BTreeMap<String, String>> {
        self.settings.preset_names.get(id.as_str())
    }

    /// Whether `preset`'s current display name on LAN device `id` was borrowed from its EZVIZ
    /// cloud twin (ADR-0059 addendum).
    pub fn is_cloud_named_preset(&self, id: &DeviceId, preset: &PresetId) -> bool {
        self.cloud_named_presets
            .get(id)
            .is_some_and(|set| set.contains(preset))
    }

    /// Keeps decoded preview pixels in memory, newest revision wins; the oldest pictures go first
    /// once the total passes [PRESET_THUMB_MEM_CAP] (they reload from disk when shown again).
    fn store_preset_thumb(&mut self, device: DeviceId, preset: PresetId, pixels: ThumbPixels) {
        if pixels.rgba.len() > PRESET_THUMB_MEM_CAP {
            return;
        }
        self.preset_thumb_rev = self.preset_thumb_rev.wrapping_add(1).max(1);
        self.preset_thumbs
            .insert((device, preset), (self.preset_thumb_rev, pixels));
        let mut total: usize = self.preset_thumbs.values().map(|(_, p)| p.rgba.len()).sum();
        while total > PRESET_THUMB_MEM_CAP {
            let Some(oldest) = self
                .preset_thumbs
                .iter()
                .min_by_key(|(_, (rev, _))| *rev)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some((_, gone)) = self.preset_thumbs.remove(&oldest) {
                total = total.saturating_sub(gone.rgba.len());
            }
        }
    }

    /// Cached preview thumbnail pixels and revision for `(id, preset)`, if available.
    pub fn preset_thumb(&self, id: &DeviceId, preset: &PresetId) -> Option<(u64, &ThumbPixels)> {
        self.preset_thumbs
            .get(&(id.clone(), preset.clone()))
            .map(|(rev, px)| (*rev, px))
    }

    /// The local detection area saved for preset `preset` of camera `id`.
    pub fn preset_area(&self, id: &DeviceId, preset: &PresetId) -> Option<DetectionArea> {
        self.settings
            .preset_areas
            .get(id.as_str())?
            .get(preset.as_str())?
            .to_area()
    }

    /// Where camera `id` looks, for local detection: the area of its active preset (none when
    /// the preset has no area, the view is unknown after a manual move, or the camera tracks
    /// on its own) and how many times it was moved.
    pub fn detect_view(&self, id: &DeviceId) -> DetectView {
        let tracking = self.quick.get(id, QuickControl::Tracking) == Some(true);
        let area = if tracking {
            None
        } else {
            self.active_preset
                .get(id)
                .and_then(|p| self.preset_area(id, p))
                .map(std::sync::Arc::new)
        };
        DetectView {
            area,
            moves: self.ptz_moves.get(id).copied().unwrap_or(0),
            travelling: self.travelling(id),
            arrived: self.arrivals.arrived(id),
        }
    }

    /// Read-only slice of persisted camera areas in saved order (ADR-0060).
    pub fn areas(&self) -> &[Area] {
        &self.settings.areas
    }

    /// Whether an area name is already in use (case-insensitively), optionally excluding one
    /// area id (for inline rename validation).
    pub fn area_name_taken(&self, raw_name: &str, ignore_id: Option<&str>) -> bool {
        let Some(clean) = clean_area_name(raw_name) else {
            return false;
        };
        let lower = clean.to_lowercase();
        self.settings
            .areas
            .iter()
            .any(|a| ignore_id != Some(a.id.as_str()) && a.name.to_lowercase() == lower)
    }

    /// The area that owns `id` (or any of its linked twins), if any.
    /// First area in saved order wins when twins were previously stored separately.
    pub fn area_of(&self, id: &DeviceId) -> Option<&Area> {
        let (_, members) = self.area_group(id);
        self.settings
            .areas
            .iter()
            .find(|a| a.cameras.iter().any(|c| members.contains(c)))
    }

    /// Read-only list of areas with their currently configured canonical cameras in order
    /// (ADR-0060). Linked twins count as one camera, and every physical camera appears in at
    /// most one area.
    pub fn area_groups(&self) -> Vec<AreaSummary> {
        let groups = self.physical_camera_groups();
        let mut member_to_canonical: HashMap<DeviceId, DeviceId> = HashMap::new();
        for g in &groups {
            if let Some(canon) = self.area_canonical(g) {
                for m in g {
                    member_to_canonical.insert(m.clone(), canon.clone());
                }
            }
        }
        let mut claimed: HashSet<DeviceId> = HashSet::new();
        self.settings
            .areas
            .iter()
            .map(|area| {
                let mut cameras = Vec::new();
                for id in &area.cameras {
                    if let Some(canon) = member_to_canonical.get(id)
                        && claimed.insert(canon.clone())
                    {
                        cameras.push(canon.clone());
                    }
                }
                AreaSummary {
                    id: area.id.clone(),
                    name: area.name.clone(),
                    cameras,
                }
            })
            .collect()
    }

    /// Currently configured canonical cameras not assigned to any area, in list order.
    pub fn unassigned_cameras(&self) -> Vec<DeviceId> {
        let assigned: HashSet<DeviceId> = self
            .area_groups()
            .into_iter()
            .flat_map(|g| g.cameras)
            .collect();
        self.canonical_cameras()
            .into_iter()
            .filter(|id| !assigned.contains(id))
            .collect()
    }

    /// Multi-signal local area suggestions for currently unassigned canonical cameras
    /// (legacy saved groups, shared camera names, private LAN subnet, shared cloud account).
    /// Pure local heuristics: no cloud calls, no image comparison, never applied silently.
    pub fn area_suggestions(&self) -> Vec<AreaSuggestion> {
        let unassigned = self.unassigned_cameras();
        let inputs: Vec<CameraSignalInput> = unassigned
            .into_iter()
            .map(|id| {
                let (_, members) = self.area_group(&id);
                let name = self.display_name(&id);
                let legacy_group = members
                    .iter()
                    .find_map(|m| self.group(m).map(ToOwned::to_owned));
                let network_key = members.iter().find_map(|m| {
                    let cam = self.camera(m)?;
                    if cam.id.is_bridge() {
                        return None;
                    }
                    private_subnet_key(&cam.host)
                });
                let (account_key, account_label) = members
                    .iter()
                    .find_map(|m| {
                        let cam = self.camera(m)?;
                        if !cam.id.is_bridge() {
                            return None;
                        }
                        let provider = cam.provider.as_str();
                        let bridge = self.settings.bridges.get(provider)?;
                        let prov_label = bridge_display_label(provider);
                        match bridge.accounts.as_slice() {
                            [] => None,
                            [only] => Some((
                                Some(format!("{provider}:{}", only.account_id)),
                                Some(format!("{prov_label} home")),
                            )),
                            many => {
                                let dev_ref =
                                    format!("device-key/{}", cam.id.as_str().replace(':', "/"));
                                let mut matches = many.iter().enumerate().filter(|(_, acc)| {
                                    acc.credential_refs.iter().any(|r| r == &dev_ref)
                                        || cam
                                            .username
                                            .as_deref()
                                            .is_some_and(|u| u == acc.account_id)
                                });
                                let (idx, acc) = matches.next()?;
                                if matches.next().is_some() {
                                    return None;
                                }
                                Some((
                                    Some(format!("{provider}:{}", acc.account_id)),
                                    Some(format!("{prov_label} account {}", idx + 1)),
                                ))
                            }
                        }
                    })
                    .unwrap_or((None, None));
                CameraSignalInput {
                    id,
                    name,
                    legacy_group,
                    network_key,
                    account_key,
                    account_label,
                }
            })
            .collect();
        suggest_areas_from_signals(&inputs, &self.settings.areas)
    }

    /// Computes the deterministic 2D sketch map layout for all current areas and canonical cameras,
    /// respecting saved area rectangles and camera marker positions (including across linked twins).
    pub fn map_layout(&self) -> ResolvedMapLayout {
        let summaries = self.area_groups();
        let unassigned = self.unassigned_cameras();
        let mut canonical_saved: BTreeMap<String, MapPoint> = BTreeMap::new();
        for canon in self.canonical_cameras() {
            let (_, members) = self.area_group(&canon);
            let pos = self
                .settings
                .map_cameras
                .get(canon.as_str())
                .copied()
                .or_else(|| {
                    members
                        .iter()
                        .find_map(|m| self.settings.map_cameras.get(m.as_str()).copied())
                });
            if let Some(p) = pos.and_then(MapPoint::sanitize) {
                canonical_saved.insert(canon.as_str().to_owned(), p);
            }
        }
        let inputs: Vec<AreaLayoutInput<'_>> = summaries
            .iter()
            .map(|s| {
                let saved_rect = self
                    .settings
                    .areas
                    .iter()
                    .find(|a| a.id == s.id)
                    .and_then(|a| a.map_rect);
                AreaLayoutInput {
                    id: s.id.as_str(),
                    cameras: s.cameras.as_slice(),
                    saved_rect,
                }
            })
            .collect();
        compute_map_layout(&inputs, &unassigned, &canonical_saved)
    }

    /// Whether any area or camera has a custom saved 2D map position.
    pub fn has_custom_map_positions(&self) -> bool {
        self.settings.areas.iter().any(|a| a.map_rect.is_some())
            || !self.settings.map_cameras.is_empty()
    }

    /// The schedule of one physical camera group. The canonical device's saved schedule comes
    /// first, and rows saved on linked twins that it does not already hold are appended, so two
    /// twins with different schedules lose nothing: the dialog shows every row and the next save
    /// stores them all on the canonical device. When the twins' master switches agree it is kept
    /// as is; when they differ the merged master is on and rows from a switched-off schedule are
    /// switched off one by one, so nothing that would run is lost and nothing that was off starts.
    pub fn group_preset_schedule(
        &self,
        canonical: &DeviceId,
        members: &[DeviceId],
    ) -> CameraPresetSchedule {
        let saved: Vec<&CameraPresetSchedule> = std::iter::once(canonical)
            .chain(members.iter().filter(|m| *m != canonical))
            .filter_map(|m| self.settings.preset_schedules.get(m.as_str()))
            .collect();
        let Some(first) = saved.first() else {
            return CameraPresetSchedule::default();
        };
        if saved.iter().all(|s| s.enabled == first.enabled) {
            let mut out = (*first).clone();
            for s in &saved[1..] {
                for e in &s.entries {
                    if !out.entries.contains(e) {
                        out.entries.push(e.clone());
                    }
                }
            }
            return out;
        }
        let mut out = CameraPresetSchedule {
            enabled: true,
            entries: Vec::new(),
        };
        for s in &saved {
            for e in &s.entries {
                let mut e = e.clone();
                e.enabled &= s.enabled;
                if !out.entries.contains(&e) {
                    out.entries.push(e);
                }
            }
        }
        out
    }

    /// The preset schedule of the physical camera `id` belongs to (merged across linked twins),
    /// or an empty enabled schedule when none is saved.
    pub fn preset_schedule_for(&self, id: &DeviceId) -> CameraPresetSchedule {
        let (canonical, members) = self.schedule_group(id);
        self.group_preset_schedule(&canonical, &members)
    }

    /// Effective preset schedules deduplicated to at most one entry per physical camera group,
    /// keyed by the group's [`Self::schedule_canonical`] device, so the background ticker never
    /// fires two schedules for the same physical device. A schedule saved on a linked twin (e.g.
    /// a cloud twin saved before the LAN camera appeared) runs on the canonical device.
    pub fn effective_preset_schedules(&self) -> BTreeMap<String, CameraPresetSchedule> {
        let mut out = BTreeMap::new();
        for group in self.physical_camera_groups() {
            if !group
                .iter()
                .any(|m| self.settings.preset_schedules.contains_key(m.as_str()))
            {
                continue;
            }
            let Some(canonical) = self.schedule_canonical(&group) else {
                continue;
            };
            let sched = self.group_preset_schedule(&canonical, &group);
            out.insert(canonical.as_str().to_owned(), sched);
        }
        out
    }

    /// Whether any camera has a schedule that can move it (master switch on and a row on).
    /// The background ticker stays idle while this is false.
    pub fn has_enabled_preset_schedule(&self) -> bool {
        self.settings
            .preset_schedules
            .values()
            .any(|s| s.enabled && s.entries.iter().any(|e| e.enabled))
    }
}

/// Keeps (or with `None` drops) the local detection area of one preset. A grid with every
/// cell on masks nothing, so it is dropped too. Saves the config when something changed.
fn set_preset_area(
    state: &mut AppState,
    device: &DeviceId,
    preset: &PresetId,
    area: Option<DetectionArea>,
) -> Vec<Effect> {
    let area = area.filter(|a| a.active_count() < usize::from(a.rows()) * usize::from(a.cols()));
    let changed = match area {
        Some(a) => {
            let entry = PresetArea::from_area(&a);
            let per_dev = state
                .settings
                .preset_areas
                .entry(device.as_str().to_owned())
                .or_default();
            per_dev.insert(preset.as_str().to_owned(), entry.clone()) != Some(entry)
        }
        None => clear_preset_name(&mut state.settings.preset_areas, device, preset),
    };
    if !changed {
        return Vec::new();
    }
    let mut fx = vec![Effect::SaveConfig];
    if state.active_preset.get(device) == Some(preset) {
        fx.extend(area_sync_schedule(state, device));
    }
    fx
}

/// The area to push to camera `id`: its active preset's saved area, when the camera follows
/// preset areas and does not track on its own.
fn area_sync_target(state: &AppState, id: &DeviceId) -> Option<DetectionArea> {
    if !state.settings.preset_area_sync.contains(id.as_str())
        || state.camera(id).is_none()
        || state.quick.get(id, QuickControl::Tracking) == Some(true)
    {
        return None;
    }
    state
        .active_preset
        .get(id)
        .and_then(|p| state.preset_area(id, p))
}

/// Schedules a preset-area push to camera `id` once it has settled on its preset.
fn area_sync_schedule(state: &AppState, id: &DeviceId) -> Vec<Effect> {
    if area_sync_target(state, id).is_none() {
        return Vec::new();
    }
    let moves = state.ptz_moves.get(id).copied().unwrap_or(0);
    let delay = crate::area_sync::delay(state.arrivals.arrived(id), state.travelling(id));
    vec![Effect::AreaSyncAfter(id.clone(), moves, delay)]
}

/// The fallback of every feature reducer. [`update`] routes each message to the one
/// reducer that handles it, so this only runs after a routing mistake: it fails debug
/// builds and logs in release builds. It never logs the message, which may hold a secret.
fn unrouted(_msg: Msg) -> Vec<Effect> {
    debug_assert!(false, "a message reached a reducer that does not handle it");
    tracing::error!("state: a message reached a reducer that does not handle it");
    Vec::new()
}

/// Applies `msg` to `state` and returns the effects to run. Each feature module owns the
/// messages it handles; this only routes them.
pub fn update(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
        m @ (Msg::AddCamera(..)
        | Msg::EditCamera(..)
        | Msg::RenameCamera { .. }
        | Msg::OpenCameraGroup(..)
        | Msg::SetCameraGroup(..)
        | Msg::RemoveCamera(..)
        | Msg::ImportCameras(..)
        | Msg::SkipImport(..)) => cameras::reduce(state, m),
        m @ (Msg::SetGrid(..)
        | Msg::AssignTile { .. }
        | Msg::ToggleFullscreen(..)
        | Msg::NextPage
        | Msg::PrevPage
        | Msg::TileUpdate(..)
        | Msg::StreamChosen(..)
        | Msg::SetLiveQuality(..)
        | Msg::Retry(..)
        | Msg::EphemeralSecret(..)) => live::reduce(state, m),
        Msg::PresetsLoaded(id, list) => {
            if state.camera(&id).is_some() {
                let keep: Vec<PresetId> = list.iter().map(|p| p.id.clone()).collect();
                state.presets.insert(id.clone(), list);
                crate::preset_undo::hide_held(state, &id);
                // An empty list is never trusted to prune pictures: a read that went to the
                // wrong route or failed looks the same. Deleting a preset removes its picture.
                if keep.is_empty() {
                    return Vec::new();
                }
                state
                    .preset_thumbs
                    .retain(|(d, p), _| d != &id || keep.iter().any(|k| k == p));
                return vec![Effect::SyncPresetThumbs { device: id, keep }];
            }
            Vec::new()
        }
        m @ (Msg::Ptz(..)
        | Msg::PtzObserved(..)
        | Msg::PtzObserverActive(..)
        | Msg::SceneJumped(..)
        | Msg::PtzGotoFailed(..)
        | Msg::PtzFailed(..)
        | Msg::PtzOk(..)
        | Msg::PtzFailureAnnounced(..)
        | Msg::RetryPtz(..)) => ptz::reduce(state, m),
        m @ (Msg::Snapshot(..)
        | Msg::SnapshotBatch(..)
        | Msg::ToggleRecord(..)
        | Msg::Recording(..)) => recording::reduce(state, m),
        m @ (Msg::OpenSettings
        | Msg::OpenAbout
        | Msg::OpenNotices
        | Msg::OpenAddCamera
        | Msg::OpenImport
        | Msg::OpenBridges
        | Msg::OpenBridge(..)
        | Msg::CloseDialog
        | Msg::Banner(..)
        | Msg::FileSaved(..)
        | Msg::OpenFolderOf(..)
        | Msg::DismissBanner(..)
        | Msg::ShellActivate
        | Msg::Resumed
        | Msg::OpenVerifyCode(..)
        | Msg::SubmitVerificationCode(..)
        | Msg::NamesUpdated(..)) => shell::reduce(state, m),
        m @ (Msg::SetRunOnStartup(..)
        | Msg::RunOnStartupIs(..)
        | Msg::SetAutoUpdates(..)
        | Msg::SetAutoDownload(..)
        | Msg::SetLanguage(..)
        | Msg::SetTheme(..)
        | Msg::SetAccent(..)
        | Msg::SetListMode(..)
        | Msg::SetPresetViewMode(..)
        | Msg::SetSystemTitleBar(..)
        | Msg::SetPopupsOnTop(..)
        | Msg::SetCloseToTray(..)
        | Msg::SetReduceMotion(..)
        | Msg::SetStartMinimized(..)
        | Msg::SetEco(..)
        | Msg::SetMcpAllow(..)
        | Msg::McpHttpNewPort
        | Msg::McpHttpRegenerate
        | Msg::SetMcpControl(..)
        | Msg::SetMcpConfirmation(..)
        | Msg::SetDecodeMode(..)
        | Msg::SetDecodeAdapter(..)
        | Msg::GpuAdaptersFound(..)
        | Msg::SetSharperZoom(..)
        | Msg::SetMuteLiveWhileTalking(..)
        | Msg::SetSnapshotDir(..)
        | Msg::SetRecordDir(..)
        | Msg::SetLogLevel(..)
        | Msg::SetNotificationConfig(..)
        | Msg::SetGamepadConfig(..)
        | Msg::SetShortcuts(..)
        | Msg::RememberPopupRect(..)) => prefs::reduce(state, m),
        m @ (Msg::SyncStart
        | Msg::SyncRestored { .. }
        | Msg::SetCloudOff(..)
        | Msg::SyncSignIn
        | Msg::SyncCancelSignIn
        | Msg::SyncSignedIn(..)
        | Msg::SyncNow
        | Msg::SyncFinished(..)
        | Msg::SyncPulled(..)
        | Msg::SyncTick
        | Msg::SyncSoon
        | Msg::SyncKeysReady(..)
        | Msg::SyncRecoverySaved
        | Msg::SyncCheckApproval
        | Msg::SyncKeyAction(..)
        | Msg::SyncKeyDone(..)
        | Msg::SyncDeviceNoticeSeen
        | Msg::SyncKeyView(..)
        | Msg::SyncRefreshDevices
        | Msg::SyncSignOut { .. }) => sync::reduce(state, m),
        m @ (Msg::CheckForUpdates
        | Msg::AutoUpdateTick(..)
        | Msg::UpdateChecked { .. }
        | Msg::DownloadUpdate
        | Msg::InstallUpdate
        | Msg::UpdateProgress(..)
        | Msg::UpdateDownloaded(..)
        | Msg::OpenUpdate
        | Msg::SkipUpdate
        | Msg::UpdateInstallFailed(..)
        | Msg::UpdateInstalled(..)) => app_update::reduce(state, m),
        Msg::PresetCloudNames(id, cloud_ids) => {
            if state.camera(&id).is_some() {
                if cloud_ids.is_empty() {
                    state.cloud_named_presets.remove(&id);
                } else {
                    state.cloud_named_presets.insert(id, cloud_ids);
                }
            }
            Vec::new()
        }
        Msg::OpenSavePreset {
            device,
            default_index,
        } => {
            if state.camera(&device).is_none() {
                return Vec::new();
            }
            state.notifications.open = false;
            open(
                state,
                Dialog::SavePreset {
                    device,
                    default_index,
                },
            )
        }
        Msg::OpenRenamePreset {
            device,
            preset,
            initial,
        } => {
            if state.camera(&device).is_none() {
                return Vec::new();
            }
            state.notifications.open = false;
            open(
                state,
                Dialog::RenamePreset {
                    device,
                    preset,
                    initial,
                },
            )
        }
        Msg::RenamePreset {
            device,
            preset,
            name,
        } => {
            if state.camera(&device).is_none() {
                return Vec::new();
            }
            let trimmed = name.trim();
            let mut fx = Vec::new();
            if trimmed.is_empty() {
                clear_preset_name(&mut state.settings.preset_names, &device, &preset);
            } else {
                state
                    .settings
                    .preset_names
                    .entry(device.as_str().to_owned())
                    .or_default()
                    .insert(preset.as_str().to_owned(), trimmed.to_owned());
                fx.push(Effect::Ptz(
                    device,
                    PtzCmd::RenamePreset {
                        preset,
                        name: trimmed.to_owned(),
                    },
                ));
            }
            if matches!(state.dialogs.open, Some(Dialog::RenamePreset { .. })) {
                state.dialogs.open = None;
            }
            fx.push(Effect::SaveConfig);
            fx
        }
        Msg::PresetRenamed { device, list } => {
            if let Some(list) = list
                && state.camera(&device).is_some()
            {
                state.presets.insert(device.clone(), list);
                crate::preset_undo::hide_held(state, &device);
            }
            Vec::new()
        }
        Msg::PresetThumbReady {
            device,
            preset,
            pixels,
        } => {
            let known_preset = state
                .presets
                .get(&device)
                .is_some_and(|list| list.iter().any(|p| p.id == preset))
                || state.active_preset.get(&device) == Some(&preset);
            if state.camera(&device).is_some() && known_preset {
                state.store_preset_thumb(device, preset, pixels);
            }
            Vec::new()
        }
        Msg::PresetThumbsRestored { device, thumbs } => {
            if state.camera(&device).is_some() {
                for (preset, pixels) in thumbs {
                    let known = state
                        .presets
                        .get(&device)
                        .is_some_and(|list| list.iter().any(|p| p.id == preset));
                    let key = (device.clone(), preset);
                    if known && !state.preset_thumbs.contains_key(&key) {
                        state.store_preset_thumb(key.0, key.1, pixels);
                    }
                }
            }
            Vec::new()
        }
        Msg::PresetThumbSettleDue {
            device,
            preset,
            moves,
        } => {
            let still_at_move = state.ptz_moves.get(&device).copied() == Some(moves);
            let still_active = state.active_preset.get(&device) == Some(&preset);
            let live = state
                .tiles
                .get(&device)
                .is_some_and(|t| t.state == StateKind::Live);
            let known = state
                .presets
                .get(&device)
                .is_some_and(|list| list.iter().any(|p| p.id == preset));
            if still_at_move && still_active && live && known {
                vec![Effect::CapturePresetThumb { device, preset }]
            } else {
                Vec::new()
            }
        }
        Msg::SavePreset { device, name } => {
            if state.camera(&device).is_none() {
                return Vec::new();
            }
            let clean = name.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
            if matches!(state.dialogs.open, Some(Dialog::SavePreset { .. })) {
                state.dialogs.open = None;
            }
            vec![Effect::Ptz(device, PtzCmd::SavePreset(clean))]
        }
        Msg::PresetSaved {
            device,
            preset,
            name,
            list,
        } => {
            if state.camera(&device).is_none() {
                return Vec::new();
            }
            let clean = name.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
            let mut save_config = false;
            if let Some(ref custom) = clean {
                state
                    .settings
                    .preset_names
                    .entry(device.as_str().to_owned())
                    .or_default()
                    .insert(preset.as_str().to_owned(), custom.clone());
                save_config = true;
            }
            let live = state
                .tiles
                .get(&device)
                .is_some_and(|t| t.state == StateKind::Live);
            match list {
                Some(list) => {
                    state.presets.insert(device.clone(), list);
                }
                None => {
                    let entry = state.presets.entry(device.clone()).or_default();
                    if !entry.iter().any(|p| p.id == preset) {
                        entry.push(Preset {
                            id: preset.clone(),
                            name: clean.unwrap_or_default(),
                            position: None,
                        });
                    }
                }
            }
            crate::preset_undo::saved(state, &device, &preset);
            let mut fx = Vec::new();
            if save_config {
                fx.push(Effect::SaveConfig);
            }
            if live {
                fx.push(Effect::CapturePresetThumb { device, preset });
            }
            fx
        }
        Msg::DeletePreset { device, preset } => crate::preset_undo::hold(state, device, preset),
        Msg::PresetDeleted {
            device,
            preset,
            list,
        } => {
            let had_name = clear_preset_name(&mut state.settings.preset_names, &device, &preset);
            let had_area = clear_preset_name(&mut state.settings.preset_areas, &device, &preset);
            state.area.forget_preset(&device, &preset);
            if state.active_preset.get(&device) == Some(&preset) {
                state.active_preset.remove(&device);
            }
            state
                .preset_thumbs
                .remove(&(device.clone(), preset.clone()));
            if let Some(set) = state.cloud_named_presets.get_mut(&device) {
                set.remove(&preset);
            }
            match list {
                Some(list) => {
                    state.presets.insert(device.clone(), list);
                }
                None => {
                    if let Some(entry) = state.presets.get_mut(&device) {
                        entry.retain(|p| p.id != preset);
                    }
                }
            }
            let mut fx = vec![Effect::DeletePresetThumb { device, preset }];
            if had_name || had_area {
                fx.push(Effect::SaveConfig);
            }
            fx
        }
        m @ (Msg::BridgeEnable(..)
        | Msg::BridgeLoginStart(..)
        | Msg::BridgeLoginSubmit(..)
        | Msg::BridgeLoginCancel(..)
        | Msg::BridgeAccount(..)
        | Msg::BridgeRetry(..)) => bridges::reduce(state, m),
        m @ (Msg::ToggleAudio(..)
        | Msg::SetVolume(..)
        | Msg::StopAudio(..)
        | Msg::TalkHold(..)
        | Msg::TalkUpdate(..)) => audio::reduce(state, m),
        m @ (Msg::Quick(..) | Msg::CamSettings(..) | Msg::Area(..) | Msg::Maint(..)) => {
            controls::reduce(state, m)
        }
        m @ (Msg::OpenPlayback { .. }
        | Msg::ClosePlayback
        | Msg::PlaybackSelectDay { .. }
        | Msg::DayEventsLoaded { .. }
        | Msg::WindowAway(..)
        | Msg::PlaybackSegmentsLoaded { .. }
        | Msg::PlaybackPlay { .. }
        | Msg::PlaybackPause(..)
        | Msg::PlaybackResume
        | Msg::PlaybackSelect(..)
        | Msg::PlaybackCloudLoaded { .. }
        | Msg::PlaybackAlarm(..)
        | Msg::PlaybackSnapshot
        | Msg::OpenClipExport
        | Msg::Clip(..)
        | Msg::PlaybackRetry
        | Msg::OpenPlaybackAt(..)) => playback::reduce(state, m),
        m @ (Msg::AlarmReceived(..)
        | Msg::LocalAlarm(..)
        | Msg::StartupSummaryDue
        | Msg::ToggleNotificationCenter
        | Msg::OpenNotificationCenter
        | Msg::CloseNotificationCenter
        | Msg::MarkAllAlarmsRead
        | Msg::MarkAlarmRead(..)
        | Msg::FilterAlarmsCamera(..)
        | Msg::FilterAlarmsKind(..)
        | Msg::FetchAlarmPicture(..)
        | Msg::FetchPrevPicture(..)
        | Msg::FetchNextPicture(..)
        | Msg::AlarmPictureLoaded(..)
        | Msg::CloseAlarmPicture
        | Msg::RequestAlarmThumb(..)
        | Msg::AlarmThumbLoaded(..)
        | Msg::AlarmThumbTaken(..)
        | Msg::NotificationClick(..)
        | Msg::ToastEventActivated(..)
        | Msg::ToastActivated(..)) => alarms::reduce(state, m),
        Msg::SetDetectionConfig(cfg) => {
            let cameras = state.settings.detection.cameras.clone();
            let next = DetectionConfig { cameras, ..cfg };
            if state.settings.detection == next {
                return vec![];
            }
            state.settings.detection = next;
            vec![Effect::SaveConfig]
        }
        Msg::SetCameraDetection(id, cam) => {
            if state.settings.detection.camera(&id) == cam {
                return vec![];
            }
            state.settings.detection.set_camera(&id, cam);
            vec![Effect::SaveConfig]
        }
        Msg::SetCamerasDetection(list) => {
            let mut changed = false;
            for (id, cam) in list {
                if state.settings.detection.camera(&id) != cam {
                    state.settings.detection.set_camera(&id, cam);
                    changed = true;
                }
            }
            if changed {
                vec![Effect::SaveConfig]
            } else {
                vec![]
            }
        }
        Msg::OpenPresetSchedule(id) => {
            if state.camera(&id).is_some() {
                open(state, Dialog::PresetSchedule(id))
            } else {
                Vec::new()
            }
        }
        Msg::SavePresetSchedule {
            device,
            mut schedule,
        } => {
            if state.camera(&device).is_none() {
                state.dialogs.open = None;
                return Vec::new();
            }
            // Invalid data (preset 0 or above 255, an entry with no day) never reaches the config
            // and the dialog stays open so the user can fix it.
            if !crate::preset_schedule::normalize_schedule(&mut schedule) {
                return Vec::new();
            }
            state.dialogs.open = None;
            let was_active = state.has_enabled_preset_schedule();
            // The schedule always belongs to the group's canonical device, whichever twin the
            // dialog submitted (a dirty editor keeps its former id while canonical selection
            // moves). Every other twin's copy is removed so one physical camera never ends up
            // with two competing schedules.
            let (owner, members) = state.schedule_group(&device);
            for twin in members.iter().filter(|m| **m != owner) {
                state.settings.preset_schedules.remove(twin.as_str());
                state.preset_scheduler.forget(twin);
            }
            // An empty list in the default state (enabled) carries nothing: drop it. A switched-off
            // master flag is a choice the user made and is kept even with no rows.
            if schedule.entries.is_empty() && schedule.enabled {
                state.settings.preset_schedules.remove(owner.as_str());
            } else {
                state
                    .settings
                    .preset_schedules
                    .insert(owner.as_str().to_owned(), schedule);
            }
            // The ticker is idle while no schedule is enabled; it resumes at the next tick, which
            // only anchors (no move for time that passed before the schedule existed).
            if !was_active && state.has_enabled_preset_schedule() {
                state.preset_scheduler.reanchor();
            }
            vec![Effect::SaveConfig]
        }
        Msg::PresetScheduleTick(now) => {
            let effective = state.effective_preset_schedules();
            let out = state.preset_scheduler.tick(now, &effective);
            for skip in &out.skipped {
                // Never log device ids: bridge device ids carry camera serials.
                tracing::info!(
                    preset = skip.preset,
                    scheduled = %skip.time,
                    late_secs = skip.late_secs,
                    reason = ?skip.reason,
                    "scheduled PTZ preset skipped"
                );
            }
            let mut fx = Vec::new();
            for due in out.due {
                if state.camera(&due.device).is_none() {
                    continue;
                }
                let moves = state.ptz_moves.get(&due.device).copied().unwrap_or(0);
                state.pending_scheduled.insert(due.device.clone(), moves);
                // The scheduled travel is Peeper's own move: it must not read as a vendor-app one.
                // The scheduler's manual hold is `note_manual`, so this does not pause it.
                state
                    .ptz_activity
                    .insert(due.device.clone(), Instant::now());
                state.depart(&due.device, &PresetId::new(due.preset.to_string()));
                fx.push(Effect::ScheduledGotoPreset {
                    device: due.device,
                    preset_number: due.preset,
                    scheduled: due.time,
                });
            }
            fx
        }
        Msg::ScheduledPresetReached(device, preset) => {
            // A manual move after the goto was sent wins: the camera may no longer be there.
            let sent_at = state.pending_scheduled.remove(&device);
            let moves = state.ptz_moves.get(&device).copied().unwrap_or(0);
            if sent_at == Some(moves) {
                state.note_move(&device, Some(preset.clone()));
                // The camera accepted the goto and starts to turn: wait to see it arrive.
                state.depart(&device, &preset);
                let new_moves = state.ptz_moves.get(&device).copied().unwrap_or(0);
                let mut fx = area_sync_schedule(state, &device);
                fx.push(Effect::CapturePresetThumbAfter {
                    device,
                    preset,
                    moves: new_moves,
                    delay: PRESET_THUMB_GOTO_SETTLE,
                });
                return fx;
            }
            Vec::new()
        }
        Msg::UndoDeletePreset(device) => crate::preset_undo::undo(state, &device),
        Msg::CommitPresetDelete(device) => crate::preset_undo::commit(state, &device),
        Msg::PresetUndoAnnounced(device) => crate::preset_undo::announced(state, &device),
        Msg::SetPresetArea {
            device,
            preset,
            area,
        } => set_preset_area(state, &device, &preset, area),
        Msg::SetPresetAreaSync(device, on) => {
            if state.camera(&device).is_none() {
                return Vec::new();
            }
            let key = device.as_str().to_owned();
            let changed = if on {
                state.settings.preset_area_sync.insert(key)
            } else {
                state.settings.preset_area_sync.remove(&key)
            };
            if !changed {
                return Vec::new();
            }
            let mut fx = vec![Effect::SaveConfig];
            fx.extend(area_sync_schedule(state, &device));
            fx
        }
        Msg::AreaSyncDue { device, moves, at } => {
            if state.ptz_moves.get(&device).copied().unwrap_or(0) != moves {
                return Vec::new();
            }
            let Some(area) = area_sync_target(state, &device) else {
                return Vec::new();
            };
            match state.area_sync.due(&device, &area, at) {
                crate::area_sync::Due::Wait(d) => vec![Effect::AreaSyncAfter(device, moves, d)],
                crate::area_sync::Due::Push(seq) => vec![Effect::AreaSyncPush(device, area, seq)],
                crate::area_sync::Due::Skip => Vec::new(),
            }
        }
        Msg::AreaSynced(device, seq, result) => {
            let ours = state.area_sync.done(&device, seq, result.is_ok());
            if !ours || state.camera(&device).is_none() {
                return Vec::new();
            }
            match result {
                Ok(a) => {
                    let out = state.area.update(AreaMsg::Read(device, Ok(a)));
                    area_effects(state, out)
                }
                Err(camdeck_core::error::Error::NotSupported { .. }) => Vec::new(),
                Err(e) => {
                    let moves = state.ptz_moves.get(&device).copied().unwrap_or(0);
                    let retry = state.area_sync.retry(&device, moves);
                    let fx = retry.map(|d| Effect::AreaSyncAfter(device.clone(), moves, d));
                    let id = AlarmId::new(format!("preset-area-sync-fail-{}", device.as_str()));
                    state.notifications.alarms.retain(|a| a.id != id);
                    let cam_name = state.display_name(&device);
                    state.notifications.push(AlarmView {
                        id,
                        device_id: device,
                        camera_name: cam_name,
                        kind: EventKind::Other(crate::area_sync::EVENT_KIND.into()),
                        at: std::time::SystemTime::now(),
                        has_picture: false,
                        read: false,
                        detail: Some(crate::i18n::preset_area_sync_failed(&e)),
                    });
                    fx.into_iter().collect()
                }
            }
        }
        Msg::PresetScheduleFailed {
            device,
            preset,
            scheduled,
            error,
            at,
        } => {
            state.pending_scheduled.remove(&device);
            state.arrivals.forget(&device);
            // One notification per (camera, schedule entry): a failing entry would otherwise add
            // a new row every day. A repeat replaces the older row, refreshed and unread.
            let id = AlarmId::new(format!(
                "preset-schedule-fail-{}-{scheduled}-{preset}",
                device.as_str()
            ));
            state.notifications.alarms.retain(|a| a.id != id);
            let cam_name = state.display_name(&device);
            let detail = crate::i18n::preset_schedule_failed(preset, scheduled, &error);
            state.notifications.push(AlarmView {
                id,
                device_id: device,
                camera_name: cam_name,
                kind: EventKind::Other(crate::preset_schedule::EVENT_KIND.into()),
                at,
                has_picture: false,
                read: false,
                detail: Some(detail),
            });
            Vec::new()
        }
        Msg::CreateArea { name } => {
            let Some(clean) = clean_area_name(&name) else {
                return Vec::new();
            };
            if state.area_name_taken(&clean, None) {
                return Vec::new();
            }
            canonicalize_saved_areas(state);
            state.settings.areas.push(Area {
                id: format!("area:{}", uuid::Uuid::new_v4()),
                name: clean,
                cameras: Vec::new(),
                map_rect: None,
            });
            vec![Effect::SaveConfig]
        }
        Msg::RenameArea { id, name } => {
            let Some(clean) = clean_area_name(&name) else {
                return Vec::new();
            };
            if state.area_name_taken(&clean, Some(&id)) {
                return Vec::new();
            }
            let Some(area) = state.settings.areas.iter_mut().find(|a| a.id == id) else {
                return Vec::new();
            };
            if area.name == clean {
                return Vec::new();
            }
            area.name = clean;
            canonicalize_saved_areas(state);
            vec![Effect::SaveConfig]
        }
        Msg::DeleteArea { id } => {
            let before = state.settings.areas.len();
            let orphaned: Vec<DeviceId> = state
                .settings
                .areas
                .iter()
                .find(|a| a.id == id)
                .map(|a| a.cameras.clone())
                .unwrap_or_default();
            state.settings.areas.retain(|a| a.id != id);
            if state.settings.areas.len() == before {
                return Vec::new();
            }
            for cam in orphaned {
                let (_, members) = state.area_group(&cam);
                for m in members {
                    state.settings.map_cameras.remove(m.as_str());
                }
            }
            canonicalize_saved_areas(state);
            vec![Effect::SaveConfig]
        }
        Msg::AssignCameraToArea { camera, area_id } => {
            if state.camera(&camera).is_none() {
                return Vec::new();
            }
            if let Some(ref target_id) = area_id
                && !state.settings.areas.iter().any(|a| a.id == *target_id)
            {
                return Vec::new();
            }
            let (canonical, members) = state.area_group(&camera);
            if let Some(target_id) = area_id {
                let already_in_target = state
                    .settings
                    .areas
                    .iter()
                    .find(|a| a.id == target_id)
                    .is_some_and(|a| a.cameras.iter().any(|c| members.contains(c)));
                if already_in_target {
                    for area in &mut state.settings.areas {
                        if area.id == target_id {
                            let mut kept = false;
                            let mut next = Vec::with_capacity(area.cameras.len());
                            for c in area.cameras.drain(..) {
                                if members.contains(&c) {
                                    if !kept {
                                        next.push(canonical.clone());
                                        kept = true;
                                    }
                                } else {
                                    next.push(c);
                                }
                            }
                            area.cameras = next;
                        } else {
                            area.cameras.retain(|c| !members.contains(c));
                        }
                    }
                } else {
                    for area in &mut state.settings.areas {
                        area.cameras.retain(|c| !members.contains(c));
                    }
                    if let Some(target) =
                        state.settings.areas.iter_mut().find(|a| a.id == target_id)
                    {
                        target.cameras.push(canonical);
                    }
                    // Moving to a different area via Settings/sidebar resets custom map coordinates
                    // so the camera auto-places cleanly inside its new area.
                    for m in &members {
                        state.settings.map_cameras.remove(m.as_str());
                    }
                }
            } else {
                let mut removed = false;
                for area in &mut state.settings.areas {
                    let before = area.cameras.len();
                    area.cameras.retain(|c| !members.contains(c));
                    if area.cameras.len() != before {
                        removed = true;
                    }
                }
                if !removed {
                    return Vec::new();
                }
                for m in &members {
                    state.settings.map_cameras.remove(m.as_str());
                }
            }
            canonicalize_saved_areas(state);
            vec![Effect::SaveConfig]
        }
        Msg::ReorderCameraInArea {
            area_id,
            camera,
            delta,
        } => {
            if delta == 0 {
                return Vec::new();
            }
            canonicalize_saved_areas(state);
            let (canonical, _) = state.area_group(&camera);
            let configured: HashSet<DeviceId> =
                state.cameras.iter().map(|c| c.id.clone()).collect();
            let Some(area) = state.settings.areas.iter_mut().find(|a| a.id == area_id) else {
                return Vec::new();
            };
            let visible_positions: Vec<usize> = area
                .cameras
                .iter()
                .enumerate()
                .filter(|(_, id)| configured.contains(*id))
                .map(|(i, _)| i)
                .collect();
            let Some(vis_idx) = visible_positions
                .iter()
                .position(|&i| area.cameras[i] == canonical)
            else {
                return Vec::new();
            };
            let target_vis = if delta < 0 {
                vis_idx.checked_sub(delta.unsigned_abs())
            } else {
                vis_idx
                    .checked_add(delta.unsigned_abs())
                    .filter(|&t| t < visible_positions.len())
            };
            let Some(target_vis) = target_vis else {
                return Vec::new();
            };
            area.cameras
                .swap(visible_positions[vis_idx], visible_positions[target_vis]);
            vec![Effect::SaveConfig]
        }
        Msg::AcceptAreaSuggestion { name, cameras } => {
            let Some(clean) = clean_area_name(&name) else {
                return Vec::new();
            };
            if state.area_name_taken(&clean, None) {
                return Vec::new();
            }
            let mut resolved = Vec::new();
            let mut to_remove: HashSet<DeviceId> = HashSet::new();
            let mut seen_canon: HashSet<DeviceId> = HashSet::new();
            for cam in cameras {
                if state.camera(&cam).is_none() {
                    continue;
                }
                let (canonical, members) = state.area_group(&cam);
                if seen_canon.insert(canonical.clone()) {
                    resolved.push(canonical);
                    to_remove.extend(members);
                }
            }
            for area in &mut state.settings.areas {
                area.cameras.retain(|c| !to_remove.contains(c));
            }
            state.settings.areas.push(Area {
                id: format!("area:{}", uuid::Uuid::new_v4()),
                name: clean,
                cameras: resolved,
                map_rect: None,
            });
            for cam in &to_remove {
                state.settings.map_cameras.remove(cam.as_str());
            }
            canonicalize_saved_areas(state);
            vec![Effect::SaveConfig]
        }
        Msg::OpenMap => {
            state.map_open = true;
            state.dialogs.open = None;
            if state.playback.take().is_some() {
                state.audio.on = None;
                return vec![Effect::PlaybackStop];
            }
            state.audio.on = None;
            Vec::new()
        }
        Msg::CloseMap => {
            state.map_open = false;
            Vec::new()
        }
        Msg::ToggleMap => {
            if state.map_open {
                state.map_open = false;
                Vec::new()
            } else {
                state.map_open = true;
                state.dialogs.open = None;
                state.audio.on = None;
                if state.playback.take().is_some() {
                    vec![Effect::PlaybackStop]
                } else {
                    Vec::new()
                }
            }
        }
        Msg::MoveArea { id, rect } => {
            let Some(next) = rect.sanitize() else {
                return Vec::new();
            };
            let layout = state.map_layout();
            let Some(prev) = layout.areas.iter().find(|a| a.id == id).map(|a| a.rect) else {
                return Vec::new();
            };
            let Some(area) = state.settings.areas.iter_mut().find(|a| a.id == id) else {
                return Vec::new();
            };
            let dx = next.x - prev.x;
            let dy = next.y - prev.y;
            area.map_rect = Some(next);
            let area_cams: Vec<DeviceId> = area.cameras.clone();
            for cam in area_cams {
                let (canonical, members) = state.area_group(&cam);
                let existing = members
                    .iter()
                    .find_map(|m| state.settings.map_cameras.get(m.as_str()).copied());
                if let Some(pos) = existing {
                    for m in &members {
                        state.settings.map_cameras.remove(m.as_str());
                    }
                    let moved = next.clamp_point_inside(pos.translated(dx, dy));
                    state
                        .settings
                        .map_cameras
                        .insert(canonical.as_str().to_owned(), moved);
                }
            }
            canonicalize_saved_areas(state);
            vec![Effect::SaveConfig]
        }
        Msg::ResizeArea { id, rect } => {
            let Some(next) = rect.sanitize() else {
                return Vec::new();
            };
            let Some(area) = state.settings.areas.iter_mut().find(|a| a.id == id) else {
                return Vec::new();
            };
            area.map_rect = Some(next);
            let area_cams: Vec<DeviceId> = area.cameras.clone();
            for cam in area_cams {
                let (canonical, members) = state.area_group(&cam);
                let existing = members
                    .iter()
                    .find_map(|m| state.settings.map_cameras.get(m.as_str()).copied());
                if let Some(pos) = existing {
                    for m in &members {
                        state.settings.map_cameras.remove(m.as_str());
                    }
                    let clamped = next.clamp_point_inside(pos);
                    state
                        .settings
                        .map_cameras
                        .insert(canonical.as_str().to_owned(), clamped);
                }
            }
            canonicalize_saved_areas(state);
            vec![Effect::SaveConfig]
        }
        Msg::MoveCameraOnMap {
            camera,
            pos,
            area_id,
        } => {
            if state.camera(&camera).is_none() {
                return Vec::new();
            }
            let Some(clean_pos) = pos.sanitize() else {
                return Vec::new();
            };
            if let Some(ref target_id) = area_id
                && !state.settings.areas.iter().any(|a| a.id == *target_id)
            {
                return Vec::new();
            }
            let (canonical, members) = state.area_group(&camera);
            if let Some(ref target_id) = area_id {
                let already_in_target = state
                    .settings
                    .areas
                    .iter()
                    .find(|a| a.id == *target_id)
                    .is_some_and(|a| a.cameras.iter().any(|c| members.contains(c)));
                if !already_in_target {
                    for area in &mut state.settings.areas {
                        area.cameras.retain(|c| !members.contains(c));
                    }
                    if let Some(target) =
                        state.settings.areas.iter_mut().find(|a| a.id == *target_id)
                    {
                        target.cameras.push(canonical.clone());
                    }
                }
            } else {
                for area in &mut state.settings.areas {
                    area.cameras.retain(|c| !members.contains(c));
                }
            }
            let final_pos = if let Some(ref target_id) = area_id {
                state
                    .map_layout()
                    .areas
                    .into_iter()
                    .find(|a| a.id == *target_id)
                    .map(|a| a.rect.clamp_point_inside(clean_pos))
                    .unwrap_or(clean_pos)
            } else {
                clean_pos
            };
            for m in &members {
                state.settings.map_cameras.remove(m.as_str());
            }
            state
                .settings
                .map_cameras
                .insert(canonical.as_str().to_owned(), final_pos);
            canonicalize_saved_areas(state);
            vec![Effect::SaveConfig]
        }
        Msg::ResetMapLayout => {
            if !state.has_custom_map_positions() {
                return Vec::new();
            }
            for area in &mut state.settings.areas {
                area.map_rect = None;
            }
            state.settings.map_cameras.clear();
            vec![Effect::SaveConfig]
        }
        Msg::Sitemap(m) => crate::sitemap::update(state, m),
        Msg::OpenCameraFromMap(id) => {
            if state.camera(&id).is_none() {
                return Vec::new();
            }
            let (canonical, members) = state.area_group(&id);
            let mut fx = Vec::new();
            if state.playback.take().is_some() {
                fx.push(Effect::PlaybackStop);
            }
            let mut found: Option<(usize, usize)> = None;
            'search: for (pi, page) in state.layout.pages.iter().enumerate() {
                for (si, slot) in page.iter().enumerate() {
                    if slot.as_ref().is_some_and(|d| members.contains(d)) {
                        found = Some((pi, si));
                        break 'search;
                    }
                }
            }
            if found.is_none() {
                state.place(canonical.clone());
                fx.push(Effect::StartTile(canonical.clone()));
                'after: for (pi, page) in state.layout.pages.iter().enumerate() {
                    for (si, slot) in page.iter().enumerate() {
                        if slot.as_ref() == Some(&canonical) {
                            found = Some((pi, si));
                            break 'after;
                        }
                    }
                }
            }
            state.map_open = false;
            if let Some((page, slot)) = found {
                state.page = page;
                state.set_fullscreen(Some(slot));
                fx.push(Effect::SaveLayout);
            }
            fx
        }
    }
}

/// Collapses linked-twin entries in persisted areas onto each physical camera's canonical
/// `DeviceId` and enforces that every camera appears in at most one area. Device ids not
/// currently present in `state.cameras` (for example a cloud camera whose bridge has not yet
/// connected) are kept untouched so assignments survive offline bridges.
fn canonicalize_saved_areas(state: &mut AppState) {
    let groups = state.physical_camera_groups();
    let mut member_to_canonical: HashMap<DeviceId, DeviceId> = HashMap::new();
    for g in &groups {
        if let Some(canon) = state.area_canonical(g) {
            for m in g {
                member_to_canonical.insert(m.clone(), canon.clone());
            }
        }
    }
    let mut seen: HashSet<DeviceId> = HashSet::new();
    for area in &mut state.settings.areas {
        let mut next = Vec::with_capacity(area.cameras.len());
        for id in area.cameras.drain(..) {
            let resolved = member_to_canonical.get(&id).cloned().unwrap_or(id);
            if seen.insert(resolved.clone()) {
                next.push(resolved);
            }
        }
        area.cameras = next;
    }
}

fn clear_preset_name<V>(
    map: &mut BTreeMap<String, BTreeMap<String, V>>,
    device: &DeviceId,
    preset: &PresetId,
) -> bool {
    let Some(per_dev) = map.get_mut(device.as_str()) else {
        return false;
    };
    let removed = per_dev.remove(preset.as_str()).is_some();
    if per_dev.is_empty() {
        map.remove(device.as_str());
    }
    removed
}

mod rename;

#[cfg(test)]
mod tests;
