//! App state and effects.
//!
//! [`update`] is a pure reducer: it changes [`AppState`] and returns the [`Effect`]s the
//! composition root (`wiring::apply`) executes. It does no I/O. Secrets pass through
//! as effects only and are never stored in the state.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use camdeck_config::areas::{
    Area, AreaLayoutInput, AreaSuggestion, CameraSignalInput, MapPoint, MapRect, ResolvedMapLayout,
    clean_area_name, compute_map_layout, private_subnet_key, sanitize_areas,
    suggest_areas_from_signals,
};
use camdeck_config::import_done::ImportDone;
use camdeck_config::model::{
    AccentPref, BridgeConfig, CameraConfig, CameraDetection, CameraPresetSchedule, Config,
    DetectionConfig, GamepadConfig, Grid, LanguagePref, Layout, ListMode, McpConfirmation,
    NotificationConfig, PopupRect, PresetArea, PresetViewMode, ScheduleTime, SharperZoom,
    ShortcutsConfig, ThemePref, UpdatesConfig,
};
use camdeck_config::paths::DataDir;
use camdeck_core::area::DetectionArea;
use camdeck_core::caps::{
    CameraSettingKey, CameraSettingValue, DecodeMode, EventKind, LiveQuality, QuickControl,
    StreamId,
};
use camdeck_core::ids::{AlarmId, DeviceId, PresetId, PresetKey, ProviderId};
use camdeck_core::secret::SecretString;
use camdeck_core::traits::{AlarmEvent, Image, Preset, PtzVelocity};
use camdeck_media::path::{GpuAdapter, TileView};
use camdeck_media::recorder::RecordError;
use camdeck_media::session::StateKind;

use crate::cam_settings::{CamSettingsMsg, CamSettingsOut};
use crate::clip::{ClipMsg, ClipOut};
use crate::detection_area::{AreaMsg, AreaOut};
use crate::maintenance::{MaintMsg, MaintOut};

use crate::quick::{QuickMsg, QuickOut};
use crate::sync_flow::{
    Account, KeyAction, KeyDone, KeyOutcome, KeyView, Preview, SyncError, SyncFlow, SyncReport,
};
use crate::update::{CheckOutcome, Release, UpdateError};

/// One camera as the UI sees it: the [`CameraConfig`] fields (none of them secret).
#[derive(Clone, Debug, PartialEq)]
pub struct CameraView {
    pub id: DeviceId,
    pub name: String,
    pub provider: ProviderId,
    pub preset: PresetKey,
    pub host: String,
    pub rtsp_port: u16,
    pub onvif_port: u16,
    pub username: Option<String>,
    pub main_path: Option<String>,
    pub sub_path: Option<String>,
    pub needs_secret: bool,
}

/// Longest group name kept, in characters.
pub const GROUP_MAX_CHARS: usize = 32;

/// How long after Peeper's own move a large scene change is taken as that move settling.
/// Matches the observer's fast-poll window.
pub(crate) const OWN_MOVE_WINDOW: Duration = Duration::from_secs(30);

/// A group name as saved: inner runs of blanks folded to one space, trimmed, at most
/// [`GROUP_MAX_CHARS`] characters. `None` when nothing is left (no group).
pub fn clean_group(raw: &str) -> Option<String> {
    let g: String = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(GROUP_MAX_CHARS)
        .collect();
    let g = g.trim_end().to_owned();
    (!g.is_empty()).then_some(g)
}

/// The group of each camera as loaded from the config. Names that differ only in
/// case join one group, spelt the way the first camera in config order spells it.
fn load_groups(cameras: &[CameraConfig]) -> HashMap<DeviceId, String> {
    let mut seen: Vec<String> = Vec::new();
    let mut groups = HashMap::new();
    for c in cameras {
        let Some(g) = clean_group(&c.group) else {
            continue;
        };
        let low = g.to_lowercase();
        let name = match seen.iter().find(|s| s.to_lowercase() == low) {
            Some(first) => first.clone(),
            None => {
                seen.push(g.clone());
                g
            }
        };
        groups.insert(c.id.clone(), name);
    }
    groups
}

impl From<CameraConfig> for CameraView {
    fn from(c: CameraConfig) -> Self {
        CameraView {
            id: c.id,
            name: c.name,
            provider: c.provider,
            preset: c.preset,
            host: c.host,
            rtsp_port: c.rtsp_port,
            onvif_port: c.onvif_port,
            username: c.username,
            main_path: c.main_path,
            sub_path: c.sub_path,
            needs_secret: c.needs_secret,
        }
    }
}

impl From<&CameraView> for CameraConfig {
    fn from(v: &CameraView) -> Self {
        CameraConfig {
            id: v.id.clone(),
            name: v.name.clone(),
            provider: v.provider.clone(),
            preset: v.preset.clone(),
            host: v.host.clone(),
            rtsp_port: v.rtsp_port,
            onvif_port: v.onvif_port,
            username: v.username.clone(),
            main_path: v.main_path.clone(),
            sub_path: v.sub_path.clone(),
            needs_secret: v.needs_secret,
            // A view does not carry the group; `AppState::to_config` fills it in.
            group: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerKind {
    Info,
    /// Something the user asked for is done (saved, copied, signed in).
    Success,
    Warning,
    Error,
}

/// A message across the top of the window (config backup, read-only config, FFmpeg missing…).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Banner {
    pub kind: BannerKind,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dialog {
    Settings,
    About,
    /// The update dialog (ADR-0039): release notes, progress, "Install and restart".
    Update,
    AddCamera,
    Import,
    Bridges,
    VerifyCode(DeviceId),
    SavePreset {
        device: DeviceId,
        default_index: usize,
    },
    RenamePreset {
        device: DeviceId,
        preset: PresetId,
        initial: String,
    },
    PresetSchedule(DeviceId),
    /// The list group (room) of one camera.
    CameraGroup(DeviceId),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dialogs {
    pub open: Option<Dialog>,
    /// The bridge whose card Accounts & bridges scrolls to and focuses when it opens, set by a
    /// bridge row in the sidebar. `None` focuses the first card.
    pub bridge_focus: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaybackListError {
    Unsupported,
    Message(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaybackStatus {
    Unsupported,
    Loading,
    Ready,
    Failed(String),
}

/// Tile audio (ADR-0015): at most one tile plays, every tile starts muted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioState {
    /// The one unmuted tile: the user's choice, kept while a talk overrides it (ADR-0054).
    pub on: Option<DeviceId>,
    /// Volume per tile in `0.0..=1.0`, for this session only.
    volumes: HashMap<DeviceId, f32>,
    /// The talking tile the user muted during the current talk; cleared when a talk starts.
    talk_muted: Option<DeviceId>,
}

impl AudioState {
    pub fn plays(&self, id: &DeviceId) -> bool {
        self.on.as_ref() == Some(id)
    }

    pub fn volume(&self, id: &DeviceId) -> f32 {
        self.volumes.get(id).copied().unwrap_or(1.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaybackState {
    pub device: DeviceId,
    /// Local calendar day (year, month 1..=12, day 1..=31).
    pub day: (i32, u8, u8),
    /// Start of `day` in UTC unix seconds.
    pub day_start_unix: i64,
    pub status: PlaybackStatus,
    /// Recorded segments as `(from_unix, to_unix)`, sorted.
    pub segments: Vec<(i64, i64)>,
    /// Currently playing range `(from_unix, to_unix)`.
    pub playing: Option<(i64, i64)>,
    /// Monotonic id to ignore stale list replies.
    pub request_id: u64,
    /// Cloud recordings of the day as `(from_unix, to_unix)`, sorted. Empty without a
    /// cloud plan.
    pub cloud_segments: Vec<(i64, i64)>,
    /// The alarm playback was opened from, for the default clip range.
    pub alarm_unix: Option<i64>,
    /// Position (unix seconds) where the user paused; the stream is closed while paused and
    /// `playing` keeps the range for resume.
    pub paused: Option<i64>,
    /// Clip range dragged on the timeline `(from_unix, to_unix)`, inside one recording.
    pub selection: Option<(i64, i64)>,
    /// Counts `playback.open`s, so the play clock starts over when the same range reopens.
    pub open_gen: u64,
}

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

/// Settings that are saved to `config.toml`, plus the default snapshot folder.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsView {
    pub language: LanguagePref,
    pub theme: ThemePref,
    pub accent: AccentPref,
    pub system_title_bar: bool,
    /// Keep floating popups above every window (strict mode), not only on arrival.
    pub popups_on_top: bool,
    /// Closing the window hides Peeper to the Windows tray instead of quitting.
    pub close_to_tray: bool,
    /// Launch Peeper minimised to the tray when Windows start-up runs it.
    pub start_minimized: bool,
    /// Calmer motion: no fades or spinners (`[ui] reduce_motion`).
    pub reduce_motion: bool,
    /// Camera sidebar display mode: rows or cards with a preview (ADR-0058).
    pub list_mode: ListMode,
    /// PTZ preset picker display mode: thumbnail cards, compact list, or table.
    pub preset_view_mode: PresetViewMode,
    pub decode: DecodeMode,
    /// The GPU that decodes (`GpuAdapter::id`); `None` is the system default. Used by Auto and GPU.
    pub decode_adapter: Option<String>,
    /// Mute the talking tile's live audio while talk is on (half duplex, ADR-0054).
    pub mute_live_while_talking: bool,
    /// Sharper digital zoom (ADR-0053).
    pub sharper_zoom: SharperZoom,
    pub snapshot_dir: Option<PathBuf>,
    /// `None` means the snapshot folder.
    pub record_dir: Option<PathBuf>,
    /// The last folder a clip was exported to.
    pub clip_dir: Option<PathBuf>,
    /// The user's Videos folder, the default for clips when allowed.
    pub videos_dir: Option<PathBuf>,
    pub log_level: Option<String>,
    pub notifications: NotificationConfig,
    pub gamepad: GamepadConfig,
    /// Keyboard shortcut overrides (see `crate::actions`).
    pub shortcuts: ShortcutsConfig,
    pub updates: UpdatesConfig,
    /// Eco mode (ADR-0034): the lowest resource use that still raises alarms.
    pub eco: bool,
    /// AI agents may read status, cameras, snapshots and alarms over loopback HTTP on
    /// `127.0.0.1:mcp_http_port` (ADR-0047). The listener runs only while this is on.
    pub mcp_allow: bool,
    /// AI agents may also change things (focus, layout, recording, Eco, detection, PTZ). Needs
    /// mcp_allow.
    pub mcp_control: bool,
    pub mcp_confirmation: McpConfirmation,
    /// The HTTP port; `0` until agents are first allowed, then kept (never changed silently).
    pub mcp_http_port: u16,
    /// "Turn off cloud sync completely": the client never calls the sync backend and the account
    /// UI is hidden (local mode). Offered only while signed out.
    pub cloud_off: bool,
    /// Whether the Windows Run key starts Peeper at sign-in. Read from the registry, not saved
    /// to config.toml.
    pub run_on_startup: bool,
    /// Local motion and object detection (ADR-0025).
    pub detection: DetectionConfig,
    pub bridges: BTreeMap<String, BridgeConfig>,
    /// User-assigned PTZ preset names: `device_id -> (preset_id -> name)`.
    pub preset_names: BTreeMap<String, BTreeMap<String, String>>,
    /// Local detection areas per PTZ preset: `device_id -> (preset_id -> area)`.
    pub preset_areas: BTreeMap<String, BTreeMap<String, PresetArea>>,
    /// Cameras whose own detection area follows the active preset's area (ADR-0027, opt-in).
    pub preset_area_sync: BTreeSet<String>,
    /// Per-camera live quality; a camera without an entry plays on `Auto`.
    pub live_quality: BTreeMap<String, LiveQuality>,
    /// Per-camera scheduled PTZ presets: `device_id -> schedule`.
    pub preset_schedules: BTreeMap<String, CameraPresetSchedule>,
    /// User-defined camera areas (ADR-0060). Each physical camera belongs to at most one area.
    pub areas: Vec<Area>,
    /// Saved 2D sketch map marker positions (`device_id` -> logical map point, ADR-0060 addendum).
    pub map_cameras: BTreeMap<String, MapPoint>,
    /// `DataDir::snapshots_default()`, used when `snapshot_dir` is `None`.
    pub snapshots_default: PathBuf,
    /// `DataDir::recordings_default()`, used when `record_dir` is `None`.
    pub recordings_default: PathBuf,
    /// `DataDir::detect_gpu_marker()`: the GPU crash marker of the detection worker.
    pub detect_gpu_marker: PathBuf,
}

/// How long after a preset goto before capturing a fresh thumbnail from the live stream,
/// giving the pan/tilt motor time to reach the target and the picture to settle (ADR-0056).
pub const PRESET_THUMB_GOTO_SETTLE: Duration = Duration::from_secs(4);
/// Shorter settle window after `PtzObserved` already confirmed arrival at a preset (ADR-0056).
pub const PRESET_THUMB_OBSERVED_SETTLE: Duration = Duration::from_millis(1500);

#[derive(Clone, Debug, PartialEq)]
pub enum PtzCmd {
    Move(PtzVelocity),
    Stop,
    /// Centre the camera on normalized frame coordinates `(x, y)` in `0.0..=1.0`.
    Point {
        x: f32,
        y: f32,
    },
    Goto(PresetId),
    SavePreset(Option<String>),
    RenamePreset {
        preset: PresetId,
        name: String,
    },
    DeletePreset(PresetId),
}

/// What the composition root reports about a tile's recording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordEvent {
    Started(Instant),
    /// Finished; the last file written, `None` when nothing was written.
    Saved(Option<PathBuf>),
    Failed(RecordError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountOp {
    Connect,
    Disconnect,
    Logout,
}

/// One alarm entry in the notification history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlarmView {
    pub id: AlarmId,
    pub device_id: DeviceId,
    pub camera_name: String,
    pub kind: EventKind,
    pub at: std::time::SystemTime,
    pub has_picture: bool,
    pub read: bool,
    /// Optional local status detail (e.g. a failed scheduled preset move).
    pub detail: Option<String>,
}

/// A downscaled alarm preview: straight-alpha RGBA8, shared so a message can be cloned cheaply.
#[derive(Clone, PartialEq, Eq)]
pub struct ThumbPixels {
    pub size: [usize; 2],
    pub rgba: std::sync::Arc<[u8]>,
}

impl std::fmt::Debug for ThumbPixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThumbPixels")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// Why a preview could not be produced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbFailure {
    /// The picture is encrypted and the camera's verification code is missing or wrong.
    Locked,
    /// Anything else: offline, no such picture, undecodable.
    Failed,
}

/// Where a list preview stands. An entry is dropped once the UI has uploaded its pixels
/// (`Ready` is transient), so the state never holds more than a few decoded previews.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThumbState {
    Loading,
    Ready(ThumbPixels),
    Locked,
    Failed,
}

/// In-app notification centre state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotificationCenter {
    pub open: bool,
    pub alarms: Vec<AlarmView>,
    pub unread: usize,
    /// UI-only filter by camera
    pub filter_camera: Option<DeviceId>,
    /// UI-only filter by event kind
    pub filter_kind: Option<EventKind>,
    /// Active picture viewer popup: device, alarm, decoded image (`None` while loading or on
    /// error) and the alarm's index among that device's picture-bearing alarms (for prev/next).
    pub viewing_picture: Option<(DeviceId, AlarmId, Option<Image>, Option<usize>)>,
    /// List previews that are loading, waiting for upload, or known to be unavailable.
    pub thumbs: HashMap<(DeviceId, AlarmId), ThumbState>,
    /// The last-seen marker read at start-up (when Peeper last ran). `None` on the first
    /// run, and then nothing counts as missed.
    pub seen_before: Option<std::time::SystemTime>,
    /// Old events stamped after `seen_before` that would have toasted.
    pub missed: usize,
    /// Whether the start-up summary wait has been scheduled.
    pub summary_scheduled: bool,
    /// Per camera, when its history batch opened: the arrival of its first event stamped
    /// before start-up. History is classified by this batch, not only by the camera clock.
    pub history_since: HashMap<DeviceId, std::time::SystemTime>,
}

impl NotificationCenter {
    pub const MAX_ALARMS: usize = 500;
    /// Preview fetches that may run at once; each one holds a full-size picture while decoding.
    pub const MAX_THUMBS_IN_FLIGHT: usize = 3;

    /// Whether another preview fetch may start.
    pub fn can_request_thumb(&self) -> bool {
        self.thumbs
            .values()
            .filter(|t| matches!(t, ThumbState::Loading))
            .count()
            < Self::MAX_THUMBS_IN_FLIGHT
    }

    pub fn mark_all_read(&mut self) {
        for a in &mut self.alarms {
            a.read = true;
        }
        self.unread = 0;
    }

    pub fn mark_read(&mut self, alarm_id: &AlarmId) {
        if let Some(a) = self.alarms.iter_mut().find(|a| &a.id == alarm_id)
            && !a.read
        {
            a.read = true;
            self.unread = self.unread.saturating_sub(1);
        }
    }

    /// Adds an alarm newest first, by time. Returns `false` and changes nothing when the
    /// centre already holds this id (the bridge resends history after a restart).
    pub fn push(&mut self, alarm: AlarmView) -> bool {
        if self.alarms.iter().any(|a| a.id == alarm.id) {
            return false;
        }
        let at = self
            .alarms
            .iter()
            .position(|a| a.at <= alarm.at)
            .unwrap_or(self.alarms.len());
        self.alarms.insert(at, alarm);
        if self.alarms.len() > Self::MAX_ALARMS {
            self.alarms.truncate(Self::MAX_ALARMS);
        }
        self.unread = self.alarms.iter().filter(|a| !a.read).count();
        true
    }
}

/// Every v1 user or runtime input.
#[derive(Debug)]
pub enum Msg {
    /// The vendor names, models and serials of the running devices changed.
    NamesUpdated(crate::names::NameBook),
    AddCamera(CameraConfig),
    EditCamera(CameraConfig),
    /// Changes only a camera's display name; the stream keeps running.
    RenameCamera {
        device: DeviceId,
        name: String,
    },
    RemoveCamera(DeviceId),
    /// Opens the small dialog that files a camera under a list group.
    OpenCameraGroup(DeviceId),
    /// Files a camera under a list group; a blank name takes it out of every group. Closes the
    /// group dialog.
    SetCameraGroup(DeviceId, String),
    ImportCameras(Vec<CameraConfig>, ImportDone),
    /// Skip on the import dialog: remembers it so the offer does not come back.
    SkipImport(ImportDone),
    SetGrid(Grid),
    AssignTile {
        page: usize,
        slot: usize,
        device: Option<DeviceId>,
    },
    ToggleFullscreen(usize),
    NextPage,
    PrevPage,
    TileUpdate(DeviceId, TileView),
    /// PTZ presets fetched for a device after its tile went live.
    PresetsLoaded(DeviceId, Vec<Preset>),
    StreamChosen(DeviceId, StreamId),
    /// The user picked a live quality for one camera.
    SetLiveQuality(DeviceId, LiveQuality),
    Retry(DeviceId),
    EphemeralSecret(DeviceId, SecretString),
    Ptz(DeviceId, PtzCmd),
    PtzObserved(DeviceId, PtzObservation),
    /// Whether the camera's position is being polled (after a first good read) or no longer is.
    PtzObserverActive(DeviceId, bool),
    SceneJumped(DeviceId),
    Snapshot(DeviceId),
    /// Snapshots of these cameras taken together, then one Windows toast with the count: tray
    /// "Snapshot all" while the window is hidden, when no in-app toast can be seen.
    SnapshotBatch(Vec<DeviceId>),
    /// Starts or stops recording a live tile.
    ToggleRecord(DeviceId),
    /// Unmutes a tile (muting the one that played) or mutes it.
    ToggleAudio(DeviceId),
    /// Volume of a tile's audio, `0.0..=1.0`.
    SetVolume(DeviceId, f32),
    /// The tile was hidden or paused: its audio stops and stays muted.
    StopAudio(DeviceId),
    /// The tile the user holds push-to-talk on this frame, sent only when it changes.
    TalkHold(Option<DeviceId>),
    /// Status of talk number `u64` on a device.
    TalkUpdate(DeviceId, u64, crate::talk::TalkUpdate),
    /// Quick controls of a tile (privacy, tracking, siren, ...).
    Quick(crate::quick::QuickMsg),
    /// Detection and night vision settings of a tile.
    CamSettings(crate::cam_settings::CamSettingsMsg),
    /// The detection area overlay and editor of a tile.
    Area(AreaMsg),
    /// The device sheet of a tile: storage and restart.
    Maint(crate::maintenance::MaintMsg),
    Recording(DeviceId, RecordEvent),
    OpenSettings,
    OpenAbout,
    /// Turn start-at-sign-in on or off.
    SetRunOnStartup(bool),
    /// What the registry says now (the answer to [`Effect::ReadRunOnStartup`] and `SetRunOnStartup`).
    RunOnStartupIs(bool),
    SetAutoUpdates(bool),
    /// Turn the background download of a found update on or off.
    SetAutoDownload(bool),
    /// The app is up: asks the sync service for a signed-in account (ADR-0061).
    SyncStart,
    /// The service answered [`Msg::SyncStart`]: whether this build has sync, and the account a
    /// previous run left signed in. A left-over account syncs at once.
    SyncRestored {
        available: bool,
        account: Option<Account>,
    },
    /// "Sign in with Google": opens the browser and waits for the user there.
    SyncSignIn,
    /// "Cancel" while the browser sign-in runs.
    SyncCancelSignIn,
    /// Sign-in finished: the account and what the first sync will bring down.
    SyncSignedIn(Result<(Account, Preview), SyncError>),
    /// "Sync now" or "Try again".
    SyncNow,
    /// A sync finished.
    SyncFinished(Result<SyncReport, SyncError>),
    /// Phase one of a record round answered (ADR-0063).
    SyncPulled(Result<crate::record_sync::apply::Pulled, SyncError>),
    /// The sync timer ticked ([`crate::record_sync::schedule::TICK_SECS`]).
    SyncTick,
    /// A synced field changed here: send it soon.
    SyncSoon,
    /// The key step finished (ADR-0051): ready, a new recovery code to show once, or a code to
    /// approve on another device.
    SyncKeysReady(Result<KeyOutcome, SyncError>),
    /// "I saved my recovery code". The code is dropped from memory.
    SyncRecoverySaved,
    /// "Check again" while this PC waits to be approved.
    SyncCheckApproval,
    /// The user approved, denied or removed a device, regenerated the recovery code, or entered
    /// it.
    SyncKeyAction(KeyAction),
    /// A [`Msg::SyncKeyAction`] finished.
    SyncKeyDone(Result<KeyDone, SyncError>),
    /// The device list arrived.
    SyncKeyView(Result<KeyView, SyncError>),
    /// The user dismissed the "devices changed" notice.
    SyncDeviceNoticeSeen,
    /// "Check again" on a new device's request: fetch the device list again, so the code shows
    /// once that device has shown it.
    SyncRefreshDevices,
    /// The user signed out. Local cameras and settings stay as they are. With `forget_data` this
    /// PC's sync keys, device id and device secret are deleted too. Without an account (signed
    /// out, or cloud sync turned off) only `forget_data` does anything: the local cleanup, which
    /// sends no request.
    SyncSignOut {
        forget_data: bool,
    },
    /// The "Turn off cloud sync completely" switch (local mode). Refused while signed in.
    SetCloudOff(bool),
    /// The user pressed "Check for updates".
    CheckForUpdates,
    /// The update ticker (at start and every 30 minutes) with the current unix time: runs the
    /// check when it is due.
    AutoUpdateTick(i64),
    /// A check finished. `now` is the unix time it finished at; `metered` is whether the
    /// connection was metered then.
    UpdateChecked {
        manual: bool,
        now: i64,
        metered: bool,
        result: Result<CheckOutcome, UpdateError>,
    },
    /// The user pressed "Download and install" (or "Install and restart" before the download
    /// finished).
    DownloadUpdate,
    /// Bytes of the MSI on disk so far.
    UpdateProgress(u64),
    UpdateDownloaded(Result<crate::update::VerifiedMsi, UpdateError>),
    /// Opens the update dialog (the rail badge, the About button, the toast).
    OpenUpdate,
    /// The user pressed "Install and restart" on a downloaded update.
    InstallUpdate,
    /// The user pressed "Skip this version": automatic checks stay quiet about it.
    SkipUpdate,
    /// Starting the installer failed.
    UpdateInstallFailed(UpdateError),
    /// What the update helper left from the last install, read at start.
    UpdateInstalled(crate::update::InstallReport),
    OpenNotices,
    OpenAddCamera,
    OpenImport,
    OpenBridges,
    /// Opens Accounts & bridges on one bridge's card (a bridge row in the sidebar).
    OpenBridge(String),
    CloseDialog,
    SetLanguage(LanguagePref),
    SetTheme(ThemePref),
    SetAccent(AccentPref),
    /// Camera sidebar display mode, from the two toggles in the list header (ADR-0058).
    SetListMode(ListMode),
    /// PTZ preset picker display mode, shared between the tile picker and schedule picker.
    SetPresetViewMode(PresetViewMode),
    /// Records which preset IDs of a LAN device borrowed their name from a cloud twin (ADR-0059).
    PresetCloudNames(DeviceId, HashSet<PresetId>),
    SetSystemTitleBar(bool),
    SetPopupsOnTop(bool),
    SetCloseToTray(bool),
    /// Calm the interface (`[ui] reduce_motion`): no fades or spinners.
    SetReduceMotion(bool),
    SetStartMinimized(bool),
    /// Turn Eco mode on or off (ADR-0034). Takes effect at once.
    SetEco(bool),
    /// Allow or forbid AI agents (read-only tools), which opens or closes the loopback HTTP
    /// listener. Turning it off also turns control off. The first time on, a port is chosen and
    /// kept.
    SetMcpAllow(bool),
    /// Allow or forbid AI agents to change things. Only has an effect while agents are allowed.
    SetMcpControl(bool),
    SetMcpConfirmation(McpConfirmation),
    /// Pick another HTTP port, after the saved one turned out to be taken.
    McpHttpNewPort,
    /// Replace the HTTP token; the old one stops working at once.
    McpHttpRegenerate,
    SetDecodeMode(DecodeMode),
    /// Settings > Advanced > Decoding > GPU: `None` is the system default adapter.
    SetDecodeAdapter(Option<String>),
    /// The hardware GPUs found by the one-off DXGI enumeration at startup.
    GpuAdaptersFound(Vec<GpuAdapter>),
    /// Mute the talking tile's live audio while talk is on (ADR-0054).
    SetMuteLiveWhileTalking(bool),
    /// Settings > Advanced > Sharper zoom (ADR-0053).
    SetSharperZoom(SharperZoom),
    SetSnapshotDir(Option<PathBuf>),
    SetRecordDir(Option<PathBuf>),
    SetLogLevel(Option<String>),
    OpenSavePreset {
        device: DeviceId,
        default_index: usize,
    },
    OpenRenamePreset {
        device: DeviceId,
        preset: PresetId,
        initial: String,
    },
    RenamePreset {
        device: DeviceId,
        preset: PresetId,
        name: String,
    },
    SavePreset {
        device: DeviceId,
        name: Option<String>,
    },
    PresetSaved {
        device: DeviceId,
        preset: PresetId,
        name: Option<String>,
        list: Option<Vec<Preset>>,
    },
    DeletePreset {
        device: DeviceId,
        preset: PresetId,
    },
    PresetDeleted {
        device: DeviceId,
        preset: PresetId,
        list: Option<Vec<Preset>>,
    },
    /// A vendor-side preset rename completed; refreshes the camera's preset list when available.
    PresetRenamed {
        device: DeviceId,
        list: Option<Vec<Preset>>,
    },
    /// A preset preview thumbnail was captured or loaded from disk (ADR-0056).
    PresetThumbReady {
        device: DeviceId,
        preset: PresetId,
        pixels: ThumbPixels,
    },
    /// Thumbnails read back from disk after a preset list arrived. Unlike `PresetThumbReady`
    /// these never replace a picture that is already shown, which is at least as new.
    PresetThumbsRestored {
        device: DeviceId,
        thumbs: Vec<(PresetId, ThumbPixels)>,
    },
    /// The settle window after moving to `preset` elapsed; captures a thumbnail if no newer
    /// PTZ move happened (`moves` still matches `ptz_moves`).
    PresetThumbSettleDue {
        device: DeviceId,
        preset: PresetId,
        moves: u64,
    },
    BridgeEnable(String, bool),
    BridgeLoginStart(String),
    BridgeLoginSubmit(String, BTreeMap<String, SecretString>),
    BridgeLoginCancel(String),
    BridgeAccount(String, String, AccountOp),
    BridgeRetry(String),
    Banner(Banner),
    /// A file was saved: raises the success banner and keeps the path for **Open folder**.
    FileSaved(String, PathBuf),
    /// Opens the folder of this file (or the folder itself, when the path is one).
    OpenFolderOf(PathBuf),
    /// Index into `AppState::banners`.
    DismissBanner(usize),
    ShellActivate,
    Resumed,
    OpenPlayback {
        device: DeviceId,
        day: (i32, u8, u8),
        day_start_unix: i64,
    },
    ClosePlayback,
    PlaybackSelectDay {
        day: (i32, u8, u8),
        day_start_unix: i64,
    },
    PlaybackSegmentsLoaded {
        request_id: u64,
        result: Result<Vec<(i64, i64)>, PlaybackListError>,
    },
    PlaybackPlay {
        from_unix: i64,
        to_unix: i64,
    },
    PlaybackRetry,
    /// Pause at this unix position: the stream closes, the last frame stays.
    PlaybackPause(i64),
    /// Resume from the paused position.
    PlaybackResume,
    /// Set or clear the clip range dragged on the timeline.
    PlaybackSelect(Option<(i64, i64)>),
    /// Cloud recordings of list `request_id`; empty when there are none or listing failed.
    PlaybackCloudLoaded {
        request_id: u64,
        segments: Vec<(i64, i64)>,
    },
    /// Playback was opened from an alarm at this unix time.
    PlaybackAlarm(i64),
    /// The camera's alarm list for a day (ADR-0037). `None` is a failure: the timeline
    /// keeps the in-app history and nothing is shown to the user.
    DayEventsLoaded {
        device: DeviceId,
        day_start_unix: i64,
        /// The end of that day (the next local midnight), unix seconds.
        day_end_unix: i64,
        /// When the list was read, unix seconds.
        fetched_unix: i64,
        events: Option<Vec<(i64, EventKind)>>,
    },
    /// The window is away (minimised, covered or unfocused) or back. Eco holds the day-events
    /// fetch while it is away (ADR-0034, ADR-0037).
    WindowAway(bool),
    /// Save the playing frame as a picture.
    PlaybackSnapshot,
    /// Open the clip export dialog with the default range.
    OpenClipExport,
    Clip(ClipMsg),
    OpenVerifyCode(DeviceId),
    SubmitVerificationCode(DeviceId, SecretString),

    // Notifications (V3)
    AlarmReceived(AlarmEvent),
    /// An alarm from local detection, with the analysed frame for the toast picture.
    LocalAlarm(AlarmEvent, Option<crate::notify_toast::Preview>),
    /// The start-up wait is over: show the "events while Peeper was closed" summary.
    StartupSummaryDue,
    ToggleNotificationCenter,
    /// Opens the centre and leaves it open (the startup summary toast was clicked).
    OpenNotificationCenter,
    CloseNotificationCenter,
    MarkAllAlarmsRead,
    MarkAlarmRead(AlarmId),
    FilterAlarmsCamera(Option<DeviceId>),
    FilterAlarmsKind(Option<EventKind>),
    FetchAlarmPicture(DeviceId, AlarmId, Option<usize>),
    FetchPrevPicture(DeviceId, AlarmId),
    FetchNextPicture(DeviceId, AlarmId),
    /// Opens playback at the alarm's timestamp (also fetches its picture first).
    OpenPlaybackAt(DeviceId, AlarmId, i64),
    AlarmPictureLoaded(DeviceId, AlarmId, Result<Image, String>, Option<usize>),
    CloseAlarmPicture,
    /// A list row wants the preview of this alarm (ignored when known or too many are loading).
    RequestAlarmThumb(DeviceId, AlarmId),
    AlarmThumbLoaded(DeviceId, AlarmId, Result<ThumbPixels, ThumbFailure>),
    /// The UI uploaded the preview's pixels to a texture; the state can drop them.
    AlarmThumbTaken(DeviceId, AlarmId),
    NotificationClick(DeviceId, AlarmId),
    ToastActivated(DeviceId),
    /// A per-event toast was clicked: restore the window and open that event.
    ToastEventActivated(DeviceId, AlarmId),
    SetNotificationConfig(NotificationConfig),
    SetGamepadConfig(GamepadConfig),
    /// The keyboard shortcut overrides changed (Settings > Shortcuts).
    SetShortcuts(ShortcutsConfig),
    /// The global detection settings changed; per-camera entries are kept from the state.
    SetDetectionConfig(DetectionConfig),
    /// One camera's detection mode or classes changed.
    SetCameraDetection(DeviceId, CameraDetection),
    /// Several cameras' detection settings at once (one save, one LAN sync), e.g. "Objects for
    /// all cameras".
    SetCamerasDetection(Vec<(DeviceId, CameraDetection)>),
    /// Persists the remembered position and size of a floating popup window in `layout.toml`.
    RememberPopupRect(String, PopupRect),
    /// Opens the per-camera preset schedule editor dialog.
    OpenPresetSchedule(DeviceId),
    /// Saves the edited preset schedule for one camera.
    SavePresetSchedule {
        device: DeviceId,
        schedule: CameraPresetSchedule,
    },
    /// Periodic local-clock tick for scheduled PTZ presets.
    PresetScheduleTick(time::OffsetDateTime),
    /// A scheduled preset move reached the camera.
    ScheduledPresetReached(DeviceId, PresetId),
    /// A manual preset goto did not reach the camera, so where it looks is unknown.
    PtzGotoFailed(DeviceId, PresetId),
    /// A PTZ command did not work: marks the pad failing; the tile tells the user once (UX-04).
    PtzFailed(DeviceId, PtzCmd, crate::ptz_failure::PtzFailReason),
    /// A PTZ command worked, so the pad is no longer failing.
    PtzOk(DeviceId),
    /// The tile showed the toast for the camera's PTZ failure, so it is not shown again.
    PtzFailureAnnounced(DeviceId),
    /// Sends the last failed PTZ command again (the toast's and the pad's Retry).
    RetryPtz(DeviceId),
    /// Drops the camera's held preset delete and puts the preset back in the list (UX-05).
    UndoDeletePreset(DeviceId),
    /// The Undo toast is gone: sends the camera's held preset delete.
    CommitPresetDelete(DeviceId),
    /// The tile showed the Undo toast for the camera's last deleted preset.
    PresetUndoAnnounced(DeviceId),
    /// Saves (`Some`) or removes (`None`) the local detection area of a camera's preset.
    SetPresetArea {
        device: DeviceId,
        preset: PresetId,
        area: Option<DetectionArea>,
    },
    /// A scheduled preset move failed; recorded in the notification centre.
    PresetScheduleFailed {
        device: DeviceId,
        preset: u16,
        scheduled: ScheduleTime,
        error: camdeck_core::error::Error,
        at: std::time::SystemTime,
    },
    /// Turns on or off pushing the preset areas of a camera to the camera itself.
    SetPresetAreaSync(DeviceId, bool),
    /// A camera's preset-area push is due; `moves` is its `ptz_moves` when it was scheduled.
    AreaSyncDue {
        device: DeviceId,
        moves: u64,
        at: Instant,
    },
    /// The camera's area after push `u64`, or why the push failed.
    AreaSynced(
        DeviceId,
        u64,
        Result<DetectionArea, camdeck_core::error::Error>,
    ),
    /// Creates a new camera area (ADR-0060). Blank or duplicate names are ignored.
    CreateArea {
        name: String,
    },
    /// Renames an existing camera area. Blank or duplicate names are ignored.
    RenameArea {
        id: String,
        name: String,
    },
    /// Deletes a camera area; its cameras stay in Peeper as unassigned.
    DeleteArea {
        id: String,
    },
    /// Assigns a camera (and its linked twins) to `Some(area_id)`, or unassigns it (`None`).
    AssignCameraToArea {
        camera: DeviceId,
        area_id: Option<String>,
    },
    /// Moves a camera up (`delta < 0`) or down (`delta > 0`) within its area's camera order.
    ReorderCameraInArea {
        area_id: String,
        camera: DeviceId,
        delta: isize,
    },
    /// Accepts an area suggestion: creates the area and assigns its canonical cameras.
    AcceptAreaSuggestion {
        name: String,
        cameras: Vec<DeviceId>,
    },
    /// Opens the 2D area sketch map in the central pane (ADR-0060 addendum).
    OpenMap,
    /// Closes the 2D area sketch map and returns to the camera grid.
    CloseMap,
    /// Toggles the 2D area sketch map view.
    ToggleMap,
    /// Moves an area's 2D sketch map region and shifts its member cameras' saved markers in lockstep.
    MoveArea {
        id: String,
        rect: MapRect,
    },
    /// Resizes an area's 2D sketch map region and clamps its member cameras' saved markers inside it.
    ResizeArea {
        id: String,
        rect: MapRect,
    },
    /// Moves a camera marker on the 2D sketch map and updates its area membership (`Some` or unassigned).
    MoveCameraOnMap {
        camera: DeviceId,
        pos: MapPoint,
        area_id: Option<String>,
    },
    /// Clears custom 2D map positions so all areas and cameras return to deterministic auto-layout.
    ResetMapLayout,
    /// Opens a camera from the 2D sketch map: closes the map, places the camera if unplaced,
    /// switches to its page, and focuses it in fullscreen view.
    OpenCameraFromMap(DeviceId),
    /// The spatial site map (ADR-0064).
    Sitemap(crate::sitemap::SitemapMsg),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PtzObservation {
    Preset(PresetId),
    Elsewhere,
    Unknown,
}

/// Work for the composition root. Not `PartialEq`: it can carry secrets.
#[derive(Debug)]
pub enum Effect {
    /// Asks the sync service for a left-over session; answers with [`Msg::SyncRestored`].
    SyncRestore,
    /// Signs in through the browser and previews; answers with [`Msg::SyncSignedIn`].
    SyncSignIn,
    /// Stops the running browser sign-in, which then answers with `Cancelled`.
    SyncCancelSignIn,
    /// Makes the account key usable on this PC; answers with [`Msg::SyncKeysReady`].
    SyncKeys(Account),
    /// Phase one of a record round; answers with [`Msg::SyncPulled`].
    SyncRun(Account),
    /// Phase two with the config as it is now; answers with [`Msg::SyncFinished`].
    SyncPushRecords,
    /// Fetches the device list; answers with [`Msg::SyncKeyView`].
    SyncKeyView(Account),
    /// Runs a key action; answers with [`Msg::SyncKeyDone`].
    SyncKeyAction(Account, KeyAction),
    /// Forgets the session and this PC's copy of the keys; with `forget_data` also the device id
    /// and the device secret, so nothing of the account stays on this PC.
    SyncSignOut {
        forget_data: bool,
    },
    /// Deletes this PC's sync keys, device id and device secret without an account. Sends no
    /// request, so it also runs while cloud sync is turned off.
    SyncForgetLocal,
    /// Deletes a LAN camera's stored password before anything after it runs (a pulled new
    /// address: the old password must not reach the new target).
    ForgetLanSecret(DeviceId),
    SaveConfig,
    SaveLayout,
    WriteImportDone(ImportDone),
    StartTile(DeviceId),
    /// The decode mode or adapter changed: recreate the GPU device when the adapter changed and
    /// reopen the running tiles so the choice takes effect now. A tile that is recording or
    /// talking is skipped and keeps its old decoder until it stops or reopens; a session-typed
    /// password survives the reopen.
    ApplyDecoder,
    StopTile(DeviceId),
    /// Fetch the PTZ presets of a device that just went live.
    FetchPresets(DeviceId),
    /// Capture a preset preview thumbnail from the live decoded frame and save it under
    /// `<DataDir>\preset-thumbs\` (ADR-0056). Never calls the vendor cloud or snapshot API.
    CapturePresetThumb {
        device: DeviceId,
        preset: PresetId,
    },
    /// Wait `delay` and then send [`Msg::PresetThumbSettleDue`] for move generation `moves`.
    CapturePresetThumbAfter {
        device: DeviceId,
        preset: PresetId,
        moves: u64,
        delay: Duration,
    },
    /// Remove the cached preview thumbnail for one deleted preset.
    DeletePresetThumb {
        device: DeviceId,
        preset: PresetId,
    },
    /// Remove all cached preset thumbnails for a removed camera.
    DeleteCameraPresetThumbs(DeviceId),
    /// Remove the per-camera verification code when the camera is forgotten.
    DeleteDeviceKey(DeviceId),
    /// Prune orphaned thumbnail files for `device` and load existing thumbnails for `keep`.
    SyncPresetThumbs {
        device: DeviceId,
        keep: Vec<PresetId>,
    },
    SwitchStream(DeviceId, StreamId),
    RetryTile(DeviceId),
    SetEphemeral(DeviceId, SecretString),
    Ptz(DeviceId, PtzCmd),
    /// Move a camera to a scheduled preset through its provider. The runtime fetches the camera's
    /// preset list and resolves `preset_number` itself (never a guessed id); failures, including
    /// a missing preset, report back via [`Msg::PresetScheduleFailed`].
    ScheduledGotoPreset {
        device: DeviceId,
        preset_number: u16,
        scheduled: ScheduleTime,
    },
    /// Device and the snapshot folder.
    Snapshot(DeviceId, PathBuf),
    /// Devices and the snapshot folder; ends with one Windows toast (see `Msg::SnapshotBatch`).
    SnapshotBatch(Vec<DeviceId>, PathBuf),
    /// Device, camera name (for the file name) and the recording folder.
    StartRecording(DeviceId, String, PathBuf),
    StopRecording(DeviceId),
    /// Open the microphone and talk to the device; the `u64` tags its status updates.
    StartTalk(DeviceId, u64),
    StopTalk(DeviceId),
    /// Read one quick control of a device, or every one it offers.
    QuickRead(DeviceId, Option<QuickControl>),
    /// Set a quick control; the `u64` tags the result.
    QuickSet(DeviceId, QuickControl, bool, u64),
    /// Schedule a siren auto-stop check for change `u64` after `Duration`.
    QuickWatchSiren(DeviceId, u64, Duration),
    /// Read every offered detection & night-vision setting of a device.
    CamSettingsRead(DeviceId),
    /// Set a detection or night-vision setting; `u64` tags the result.
    CamSettingsSet(DeviceId, CameraSettingKey, CameraSettingValue, u64),
    /// Read the detection area of a device.
    AreaRead(DeviceId),
    /// Write a whole detection area; `u64` tags the result.
    AreaSet(DeviceId, camdeck_core::area::DetectionArea, u64),
    /// Send [`Msg::AreaSyncDue`] for the camera's move count `u64` after `Duration`.
    AreaSyncAfter(DeviceId, u64, Duration),
    /// Make the camera's own detection area equal to this one; `u64` tags the reply
    /// ([`Msg::AreaSynced`]). Writes nothing when the camera already has it.
    AreaSyncPush(DeviceId, camdeck_core::area::DetectionArea, u64),
    /// Read the storage cards of a device.
    MaintStorage(DeviceId),
    /// Restart a device.
    MaintReboot(DeviceId),
    /// Send reconnect tick `u64` of a restarting device after `Duration`.
    MaintSchedule(DeviceId, u64, Duration),
    ResumeAll,
    ActivateWindow,
    /// Reads the Run key and answers with [`Msg::RunOnStartupIs`].
    ReadRunOnStartup,
    SetRunOnStartup(bool),
    /// Asks GitHub for the latest release; `bool` is whether the user asked.
    CheckUpdate(bool),
    /// Downloads the release into staging and verifies it; answers with
    /// [`Msg::UpdateProgress`] and [`Msg::UpdateDownloaded`].
    DownloadUpdate(Release),
    /// Checks the MSI again, starts the update helper and quits.
    InstallUpdate(crate::update::VerifiedMsi),
    /// "Peeper <version> is ready to install" as a Windows toast that opens the update dialog.
    UpdateReadyToast(String),
    /// Opens THIRD_PARTY_NOTICES.md from the install folder.
    OpenNotices,
    BridgeEnable(String, bool),
    BridgeLoginStart(String),
    BridgeLoginSubmit(String, BTreeMap<String, SecretString>),
    BridgeLoginCancel(String),
    BridgeAccount(String, String, AccountOp),
    BridgeRetry(String),
    PlaybackList {
        device: DeviceId,
        from_unix: i64,
        to_unix: i64,
        request_id: u64,
    },
    PlaybackOpen {
        device: DeviceId,
        from_unix: i64,
        to_unix: i64,
    },
    PlaybackStop,
    PlaybackRetry,
    /// Read the camera's alarm list for the day starting at `day_start_unix` through its
    /// provider; answered with [`Msg::DayEventsLoaded`].
    DayEventsFetch {
        device: DeviceId,
        day_start_unix: i64,
    },
    /// Save the playing frame of the playback tile into the folder.
    PlaybackSnapshot(PathBuf),
    /// Reopen playback for the range and save it as `<camera>_<time>.mp4` in `dir`.
    ClipStart {
        seq: u64,
        device: DeviceId,
        camera: String,
        from_unix: i64,
        to_unix: i64,
        dir: PathBuf,
    },
    /// Stop export `u64` and delete its partial file.
    ClipCancel(u64),
    /// Show a folder in the file manager.
    OpenFolder(PathBuf),
    SetVerificationCode(DeviceId, SecretString),

    // Notifications (V3)
    ShowToast {
        camera_name: String,
        kind_label: String,
        time_label: String,
        picture_path: Option<PathBuf>,
        device_id: DeviceId,
        /// The alarm the toast is about; a click opens that event. None for non-event toasts.
        alarm_id: Option<AlarmId>,
    },
    /// Fetches an alarm's picture, decodes and saves it under the toast image cache, then
    /// shows the toast with that file as its image (or without one, if the fetch fails).
    FetchToastPicture {
        device_id: DeviceId,
        alarm_id: AlarmId,
        camera_name: String,
        kind_label: String,
        time_label: String,
    },
    /// Saves a local frame preview under the toast image cache and shows the toast with
    /// it (or without a picture if saving fails).
    ShowPreviewToast {
        device_id: DeviceId,
        alarm_id: AlarmId,
        preview: crate::notify_toast::Preview,
        camera_name: String,
        kind_label: String,
        time_label: String,
    },
    /// Sends [`Msg::StartupSummaryDue`] after the wait, so history that arrives in
    /// several pages is counted once.
    StartupSummaryAfter(std::time::Duration),
    FetchAlarmPicture(DeviceId, AlarmId, Option<usize>),
    /// Fetches and downscales an alarm's list preview.
    FetchAlarmThumb(DeviceId, AlarmId),
    FetchPrevPicture(DeviceId, AlarmId),
    FetchNextPicture(DeviceId, AlarmId),
    /// `i64` is the alarm's unix timestamp.
    OpenPlaybackAt(DeviceId, AlarmId, i64),
    FocusCamera(DeviceId),
    /// Opens an event the way a click on its notification card does (playback at its time,
    /// else its picture, else the camera). Resolved in composition, which knows capabilities.
    OpenEvent(DeviceId, AlarmId),
    /// Work of the spatial site map (ADR-0064); none of it moves a camera.
    Sitemap(crate::sitemap::SitemapEffect),
}

/// Where the update check stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate,
    NoReleases,
    Available(Release),
    /// `done` is the bytes on disk; `install` is whether to install right after (the user
    /// asked) or only stage it (a background download).
    Downloading {
        release: Release,
        done: u64,
        install: bool,
    },
    /// Downloaded and verified, waiting for "Install and restart".
    Ready(Release, crate::update::VerifiedMsi),
    /// The update helper is starting and Peeper is about to quit.
    Installing,
    Failed(UpdateError),
}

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
    /// The talk that overrides the user's audio choice now, and whether it is full duplex
    /// (ADR-0054). A full-duplex talk takes over only once it is talking, so a talk that
    /// fails while connecting does not blip the audio; a half-duplex talk mutes its tile
    /// from the start, as in ADR-0017.
    fn talk_override(&self) -> Option<(&DeviceId, bool)> {
        let t = self.talk.active()?;
        if self.settings.mute_live_while_talking {
            Some((t, false))
        } else if self.talk.phase(t) == Some(crate::talk::TalkPhase::Talking) {
            Some((t, true))
        } else {
            None
        }
    }

    /// Whether `id`'s live audio plays now. Derived every frame from the user's choice and
    /// the talk, so the end of a talk brings the choice back as it was (ADR-0054):
    /// - full duplex (default): the talking tile plays, unless muted for this talk, and is
    ///   the only output;
    /// - half duplex (`mute_live_while_talking`): the talking tile is muted (ADR-0017).
    pub fn live_audio_plays(&self, id: &DeviceId) -> bool {
        match self.talk_override() {
            Some((t, true)) => t == id && self.audio.talk_muted.as_ref() != Some(id),
            Some((t, false)) if t == id => false,
            _ => self.audio.plays(id),
        }
    }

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

    /// The list group of a camera, if it has one.
    pub fn group(&self, id: &DeviceId) -> Option<&str> {
        self.groups.get(id).map(String::as_str)
    }

    /// Every group in use, each once, sorted for the group picker.
    pub fn group_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.groups.values().cloned().collect();
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup();
        names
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

    /// The live quality chosen for `id`.
    pub fn live_quality(&self, id: &DeviceId) -> LiveQuality {
        self.settings
            .live_quality
            .get(id.as_str())
            .copied()
            .unwrap_or_default()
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

    /// Whether Peeper moved camera `id` within the observer's fast-poll window.
    fn recent_own_move(&self, id: &DeviceId) -> bool {
        self.ptz_activity
            .get(id)
            .is_some_and(|at| at.elapsed() < OWN_MOVE_WINDOW)
    }

    /// Whether camera `id` is on an own trip to a preset, not seen there yet. Bounded by the
    /// fast-poll window, so a goto the camera never completes cannot hold the camera forever.
    fn travelling(&self, id: &DeviceId) -> bool {
        self.arrivals.travelling(id) && self.recent_own_move(id)
    }

    /// Camera `id` starts a trip to `preset`, when the observer can confirm the arrival: it polls
    /// the camera and the preset's position is stored. Otherwise waiting would stall detection.
    fn depart(&mut self, id: &DeviceId, preset: &PresetId) {
        let stored = |l: &Vec<Preset>| l.iter().any(|p| &p.id == preset && p.position.is_some());
        if self.ptz_observing.contains(id) && self.presets.get(id).is_some_and(stored) {
            self.arrivals.depart(id);
        }
    }

    /// Records that camera `id` moved, to `preset` or (with `None`) somewhere unknown.
    fn note_move(&mut self, id: &DeviceId, preset: Option<PresetId>) {
        self.arrivals.forget(id);
        *self.ptz_moves.entry(id.clone()).or_default() += 1;
        match preset {
            Some(p) => self.active_preset.insert(id.clone(), p),
            None => self.active_preset.remove(id),
        };
    }

    /// When Peeper last moved camera `id` by hand (move, point or goto), if it did.
    pub fn last_own_move(&self, id: &DeviceId) -> Option<Instant> {
        self.ptz_activity.get(id).copied()
    }

    /// Physical camera groups across `self.cameras` matched unambiguously via `self.names`
    /// serials. Cameras without a known serial stay in their own singleton group.
    pub fn physical_camera_groups(&self) -> Vec<Vec<DeviceId>> {
        let entries: Vec<(DeviceId, Option<String>)> = self
            .cameras
            .iter()
            .map(|c| {
                let serial = self
                    .names
                    .get(&c.id)
                    .and_then(|v| crate::wiring::normalize_serial(v.serial.as_deref()));
                (c.id.clone(), serial)
            })
            .collect();
        crate::wiring::group_by_serial(&entries)
    }

    /// Other configured devices linked to the same physical camera as `id` (via `self.names`).
    pub fn linked_twins(&self, id: &DeviceId) -> Vec<DeviceId> {
        self.physical_camera_groups()
            .into_iter()
            .find(|g| g.contains(id))
            .map(|g| g.into_iter().filter(|d| d != id).collect())
            .unwrap_or_default()
    }

    /// The one canonical device of a physical camera group, shared by the schedule dialog, the
    /// ticker, the PTZ observer and save-time cleanup so they never disagree on which twin owns
    /// the schedule. Ranks, highest first:
    /// 1. a member with loaded presets (the device "Run now" and the ticker move),
    /// 2. a LAN camera over a cloud bridge device,
    /// 3. a member that already holds a saved schedule,
    /// 4. list order.
    pub fn schedule_canonical(&self, members: &[DeviceId]) -> Option<DeviceId> {
        members
            .iter()
            .enumerate()
            .max_by_key(|(idx, id)| {
                (
                    self.presets.get(*id).is_some_and(|p| !p.is_empty()),
                    !id.is_bridge(),
                    self.settings.preset_schedules.contains_key(id.as_str()),
                    std::cmp::Reverse(*idx),
                )
            })
            .map(|(_, id)| id.clone())
    }

    /// The physical camera group holding `id` (just `id` when it has no linked twin) and its
    /// canonical device.
    pub fn schedule_group(&self, id: &DeviceId) -> (DeviceId, Vec<DeviceId>) {
        let members = self
            .physical_camera_groups()
            .into_iter()
            .find(|g| g.contains(id))
            .unwrap_or_else(|| vec![id.clone()]);
        let canonical = self
            .schedule_canonical(&members)
            .unwrap_or_else(|| id.clone());
        (canonical, members)
    }

    /// The canonical device id for a physical camera group when grouping into areas (ADR-0060):
    /// prefers a LAN (non-bridge) camera over its cloud bridge twin, then earliest list order.
    pub fn area_canonical(&self, members: &[DeviceId]) -> Option<DeviceId> {
        members
            .iter()
            .enumerate()
            .max_by_key(|(idx, id)| (!id.is_bridge(), std::cmp::Reverse(*idx)))
            .map(|(_, id)| id.clone())
    }

    /// The physical camera group holding `id` (just `id` when it has no linked twin) and its
    /// canonical device id for areas.
    pub fn area_group(&self, id: &DeviceId) -> (DeviceId, Vec<DeviceId>) {
        let members = self
            .physical_camera_groups()
            .into_iter()
            .find(|g| g.contains(id))
            .unwrap_or_else(|| vec![id.clone()]);
        let canonical = self.area_canonical(&members).unwrap_or_else(|| id.clone());
        (canonical, members)
    }

    /// One canonical `DeviceId` per physical camera currently configured, in list order.
    /// Linked twin cameras (e.g. LAN + cloud bridge sharing a hardware serial) appear once.
    pub fn canonical_cameras(&self) -> Vec<DeviceId> {
        self.physical_camera_groups()
            .into_iter()
            .filter_map(|g| self.area_canonical(&g))
            .collect()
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

    pub fn camera(&self, id: &DeviceId) -> Option<&CameraView> {
        self.cameras.iter().find(|c| &c.id == id)
    }

    /// The name shown for `id` everywhere: see [`crate::names::display_name`].
    pub fn display_name(&self, id: &DeviceId) -> String {
        let alias = self.camera(id).map(|c| c.name.as_str());
        crate::names::display_name(id, alias, &self.names)
    }

    /// Devices on the current page, by slot.
    pub fn page_slots(&self) -> &[Option<DeviceId>] {
        self.layout.pages.get(self.page).map_or(&[], Vec::as_slice)
    }

    pub fn snapshot_dir(&self) -> PathBuf {
        self.settings
            .snapshot_dir
            .clone()
            .unwrap_or_else(|| self.settings.snapshots_default.clone())
    }

    /// The recording folder: the setting, else `<data folder>\recordings`.
    pub fn record_dir(&self) -> PathBuf {
        self.settings
            .record_dir
            .clone()
            .unwrap_or_else(|| self.settings.recordings_default.clone())
    }

    /// The folder offered for a new clip: the last one, else Videos, else the recording
    /// folder.
    pub fn clip_dir(&self) -> PathBuf {
        crate::clip::default_dir(
            self.settings.clip_dir.as_deref(),
            self.settings.videos_dir.as_deref(),
            &self.record_dir(),
        )
    }

    /// Every page has exactly `grid.tiles()` slots and there is at least one page.
    /// Unknown devices are dropped from the layout.
    fn normalize_layout(&mut self) {
        let n = self.layout.grid.tiles();
        let known: Vec<DeviceId> = self.cameras.iter().map(|c| c.id.clone()).collect();
        for page in &mut self.layout.pages {
            page.resize(n, None);
            for slot in page.iter_mut() {
                if slot.as_ref().is_some_and(|d| !known.contains(d)) {
                    *slot = None;
                }
            }
        }
        if self.layout.pages.is_empty() {
            self.layout.pages.push(vec![None; n]);
        }
        self.page = self.page.min(self.layout.pages.len() - 1);
    }

    /// Puts `id` into the first empty slot, adding a page when all are full.
    fn place(&mut self, id: DeviceId) {
        if self
            .layout
            .pages
            .iter()
            .flatten()
            .flatten()
            .any(|d| d == &id)
        {
            return;
        }
        let n = self.layout.grid.tiles();
        for page in &mut self.layout.pages {
            if let Some(slot) = page.iter_mut().find(|s| s.is_none()) {
                *slot = Some(id);
                return;
            }
        }
        let mut page = vec![None; n];
        page[0] = Some(id);
        self.layout.pages.push(page);
    }

    fn set_fullscreen(&mut self, slot: Option<usize>) {
        self.fullscreen = slot;
        self.layout.fullscreen = slot.map(|s| (self.page, s));
    }

    fn reflow(&mut self, grid: Grid) {
        let n = grid.tiles();
        let devices: Vec<DeviceId> = self
            .layout
            .pages
            .iter()
            .flatten()
            .flatten()
            .cloned()
            .collect();
        let mut pages: Vec<Vec<Option<DeviceId>>> = devices
            .chunks(n)
            .map(|c| {
                let mut p: Vec<Option<DeviceId>> = c.iter().cloned().map(Some).collect();
                p.resize(n, None);
                p
            })
            .collect();
        if pages.is_empty() {
            pages.push(vec![None; n]);
        }
        self.layout.grid = grid;
        self.layout.pages = pages;
        self.page = self.page.min(self.layout.pages.len() - 1);
        self.set_fullscreen(None);
    }
}

/// Turns what the quick-controls state asks for into effects (a failure becomes a banner).
fn quick_effects(state: &mut AppState, out: Vec<QuickOut>) -> Vec<Effect> {
    let mut fx = Vec::new();
    for o in out {
        match o {
            QuickOut::Read(id, c) => fx.push(Effect::QuickRead(id, c)),
            QuickOut::Set(id, c, on, seq) => fx.push(Effect::QuickSet(id, c, on, seq)),
            QuickOut::WatchSiren(id, seq, d) => fx.push(Effect::QuickWatchSiren(id, seq, d)),
            QuickOut::Retry(id) => fx.push(Effect::RetryTile(id)),
            QuickOut::Failed => push_quick_failed_banner(state),
        }
    }
    fx
}

fn cam_settings_effects(state: &mut AppState, out: Vec<CamSettingsOut>) -> Vec<Effect> {
    let mut fx = Vec::new();
    for o in out {
        match o {
            CamSettingsOut::Read(id) => fx.push(Effect::CamSettingsRead(id)),
            CamSettingsOut::Set(id, key, val, seq) => {
                fx.push(Effect::CamSettingsSet(id, key, val, seq));
            }
            CamSettingsOut::Failed => push_quick_failed_banner(state),
        }
    }
    fx
}

fn area_effects(state: &mut AppState, out: Vec<AreaOut>) -> Vec<Effect> {
    let mut fx = Vec::new();
    for o in out {
        match o {
            AreaOut::Read(id) => fx.push(Effect::AreaRead(id)),
            AreaOut::Set(id, area, seq) => fx.push(Effect::AreaSet(id, area, seq)),
            AreaOut::SetPreset(id, preset, area) => {
                fx.extend(set_preset_area(state, &id, &preset, Some(area)));
            }
        }
    }
    fx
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

fn maint_effects(state: &mut AppState, out: Vec<MaintOut>) -> Vec<Effect> {
    let mut fx = Vec::new();
    for o in out {
        match o {
            MaintOut::ReadStorage(id) => fx.push(Effect::MaintStorage(id)),
            MaintOut::Reboot(id) => fx.push(Effect::MaintReboot(id)),
            MaintOut::Schedule(id, seq, d) => fx.push(Effect::MaintSchedule(id, seq, d)),
            MaintOut::RetryTile(id) => fx.push(Effect::RetryTile(id)),
            MaintOut::Failed => push_quick_failed_banner(state),
        }
    }
    fx
}

fn clip_effects(state: &mut AppState, out: Vec<ClipOut>) -> Vec<Effect> {
    let mut fx = Vec::new();
    for o in out {
        match o {
            ClipOut::Start {
                seq,
                device,
                from_unix,
                to_unix,
                dir,
            } => {
                let camera = state.display_name(&device);
                if let Some(pb) = state.playback.as_mut().filter(|p| p.device == device) {
                    pb.playing = Some((from_unix, to_unix));
                    pb.paused = None;
                }
                fx.push(Effect::ClipStart {
                    seq,
                    device,
                    camera,
                    from_unix,
                    to_unix,
                    dir,
                });
            }
            ClipOut::Cancel(seq) => fx.push(Effect::ClipCancel(seq)),
            ClipOut::RememberDir(dir) => {
                if state.settings.clip_dir.as_ref() != Some(&dir) {
                    state.settings.clip_dir = Some(dir);
                    fx.push(Effect::SaveConfig);
                }
            }
            ClipOut::Saved(_) => {}
            ClipOut::OpenFolder(dir) => fx.push(Effect::OpenFolder(dir)),
            ClipOut::Failed(f) => state.banners.push(Banner {
                kind: BannerKind::Error,
                text: crate::i18n::clip_failed(f).to_owned(),
            }),
        }
    }
    fx
}

/// Cancels a running clip export and closes its dialog; playback is about to change.
fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

/// Asks for the shown day's alarm list when it is not cached and fresh. Eco with the window
/// away parks the ask until the window is back; there is never more than one fetch per ask.
fn day_events_request(state: &mut AppState) -> Vec<Effect> {
    let Some(pb) = &state.playback else {
        return Vec::new();
    };
    let key = (pb.device.clone(), pb.day_start_unix);
    let gated = state.settings.eco && state.window_away;
    if state.day_events.request(&key, unix_now(), gated) {
        vec![Effect::DayEventsFetch {
            device: key.0,
            day_start_unix: key.1,
        }]
    } else {
        Vec::new()
    }
}

fn cancel_clip(state: &mut AppState) -> Vec<Effect> {
    state.clip.dialog = None;
    state
        .clip
        .update(ClipMsg::Cancel)
        .into_iter()
        .filter_map(|o| match o {
            ClipOut::Cancel(seq) => Some(Effect::ClipCancel(seq)),
            _ => None,
        })
        .collect()
}

fn push_quick_failed_banner(state: &mut AppState) {
    let b = Banner {
        kind: BannerKind::Error,
        text: crate::i18n::quick_failed().to_owned(),
    };
    if !state.banners.contains(&b) {
        state.banners.push(b);
    }
}

/// Starts the recording around the alarm once both the day's segments and the alarm time are
/// known, so opening a notification plays right away. Does nothing when something already plays,
/// the list is not ready, or no recording is at (or within five minutes of) the alarm.
fn autoplay_alarm(state: &mut AppState) -> Vec<Effect> {
    let Some(pb) = &state.playback else {
        return Vec::new();
    };
    if pb.status != PlaybackStatus::Ready || pb.playing.is_some() {
        return Vec::new();
    }
    let Some((from_unix, to_unix)) = pb
        .alarm_unix
        .and_then(|t| crate::ui::playback::event_target(&pb.segments, t))
    else {
        return Vec::new();
    };
    update(state, Msg::PlaybackPlay { from_unix, to_unix })
}

/// How long after the first missed event the start-up summary shows; history comes in
/// pages, so this lets the count settle.
pub const STARTUP_SUMMARY_DELAY: std::time::Duration = std::time::Duration::from_secs(10);

/// How long a camera's history batch stays open after its first old event arrives. The
/// batch opens whenever that first old event comes (a slow login with MFA or a captcha
/// still gets its summary); old events after the batch closes (a reconnect replaying
/// history) are not counted, so a reconnect never raises another summary.
pub const HISTORY_WINDOW: std::time::Duration = std::time::Duration::from_secs(120);

/// A camera clock may run this far ahead of the PC: inside an open history batch, an
/// event stamped in the future, by less than this, still counts as history, not as live.
pub const CLOCK_SKEW_TOLERANCE: std::time::Duration = std::time::Duration::from_secs(300);

/// Whether the Do Not Disturb schedule covers the current local time.
fn dnd_active(cfg: &camdeck_config::model::NotificationConfig) -> bool {
    cfg.dnd.is_some_and(|dnd| {
        let now =
            time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
        dnd.is_active_at(now.hour(), now.minute())
    })
}

/// Files an alarm in the notification centre and decides on its toast.
///
/// An alarm stamped before start-up (`started_at`), or one in the same camera's open
/// history batch stamped in the future by less than [`CLOCK_SKEW_TOLERANCE`] (a camera
/// clock running ahead), is *old*: it never toasts on its own.
/// If it is newer than the last-seen marker and would have toasted, it is counted for the
/// start-up summary instead. `preview` is the local frame for alarms from detection.
/// Opens or closes the notification centre. Opening is a fresh chance for previews that failed
/// or were locked (the verification code may have been entered since).
fn set_notification_center(state: &mut AppState, open: bool) {
    let n = &mut state.notifications;
    n.open = open;
    if open {
        n.thumbs
            .retain(|_, t| !matches!(t, ThumbState::Locked | ThumbState::Failed));
    }
}

fn receive_alarm(
    state: &mut AppState,
    alarm: AlarmEvent,
    preview: Option<crate::notify_toast::Preview>,
) -> Vec<Effect> {
    let cam_name = state.display_name(&alarm.device_id);
    let alarm_view = AlarmView {
        id: alarm.id.clone(),
        device_id: alarm.device_id.clone(),
        camera_name: cam_name.clone(),
        kind: alarm.kind.clone(),
        at: alarm.at,
        has_picture: alarm.has_picture,
        read: false,
        detail: None,
    };
    if !state.notifications.push(alarm_view) {
        return Vec::new();
    }

    let cfg = &state.settings.notifications;
    let camera_on = cfg
        .cameras
        .get(alarm.device_id.as_str())
        .copied()
        .unwrap_or(true);
    let wanted = cfg.enabled && camera_on && cfg.kind_enabled(alarm.kind.filter_key());
    if !wanted {
        return Vec::new();
    }

    let now = std::time::SystemTime::now();
    let n = &mut state.notifications;
    let batch_open = |since: &std::time::SystemTime| {
        now.duration_since(*since)
            .map_or(true, |age| age < HISTORY_WINDOW)
    };
    let in_batch = if alarm.at < state.started_at {
        // Truly old by the camera clock: opens this camera's batch on first arrival.
        let since = *n
            .history_since
            .entry(alarm.device_id.clone())
            .or_insert(now);
        batch_open(&since)
    } else {
        // A camera clock running ahead stamps history after start-up. Inside the batch, an
        // event stamped later than it arrived (impossible for a correct clock) by a small
        // lead still counts as history; one stamped by now is live. No batch: live.
        let skewed = alarm.at > now && alarm.at < now + CLOCK_SKEW_TOLERANCE;
        skewed
            && n.history_since
                .get(&alarm.device_id)
                .is_some_and(batch_open)
    };
    let old = alarm.at < state.started_at || in_batch;
    if old {
        let missed = n.seen_before.is_some_and(|seen| alarm.at > seen);
        if !missed || !in_batch || cfg.at_startup != camdeck_config::model::StartupNotify::Summary {
            return Vec::new();
        }
        n.missed += 1;
        if n.summary_scheduled {
            return Vec::new();
        }
        n.summary_scheduled = true;
        return vec![Effect::StartupSummaryAfter(STARTUP_SUMMARY_DELAY)];
    }

    if dnd_active(cfg) {
        return Vec::new();
    }

    let kind_label = crate::i18n::event_kind_label(&alarm.kind).to_owned();
    let time_label = crate::i18n::format_relative_time(alarm.at);

    if let Some(preview) = preview {
        vec![Effect::ShowPreviewToast {
            device_id: alarm.device_id,
            alarm_id: alarm.id,
            preview,
            camera_name: cam_name,
            kind_label,
            time_label,
        }]
    } else if alarm.has_picture {
        // Fetch the picture for the toast image (separate from the picture viewer's own
        // fetch so showing a toast never opens the viewer).
        vec![Effect::FetchToastPicture {
            device_id: alarm.device_id,
            alarm_id: alarm.id,
            camera_name: cam_name,
            kind_label,
            time_label,
        }]
    } else {
        vec![Effect::ShowToast {
            camera_name: cam_name,
            kind_label,
            time_label,
            picture_path: None,
            device_id: alarm.device_id,
            alarm_id: Some(alarm.id),
        }]
    }
}

/// Agent access as loaded. Before ADR-0047's addendum, access meant a same-user pipe and HTTP was a
/// second switch; now access opens a loopback port. A config that allowed agents without HTTP
/// never agreed to a port, so access starts off (once: the next save records `http = allow`).
/// Agent access stays on only for a config that agreed to HTTP and has a port: a stdio-era file
/// (`http = false`) or one without a port (`http_port = 0`) starts with access off, so the switch
/// never shows on while nothing listens, and turning it on again picks a port.
fn mcp_allow_after_migration(mcp: &camdeck_config::model::McpConfig) -> bool {
    mcp.allow && mcp.http && mcp.http_port != 0
}

/// The step after the sync flow handed back `account`: the keys first when they are not usable
/// yet on this PC, else the sync itself.
fn sync_next(sync: &SyncFlow, account: Option<Account>) -> Vec<Effect> {
    match account {
        Some(a) if sync.needs_keys() => vec![Effect::SyncKeys(a)],
        Some(a) => vec![Effect::SyncRun(a)],
        None => Vec::new(),
    }
}

/// Fetches the device list again when the keys are usable here.
fn refresh_key_view(sync: &SyncFlow) -> Vec<Effect> {
    match &sync.account {
        Some(a) if !sync.needs_keys() => vec![Effect::SyncKeyView(a.clone())],
        _ => Vec::new(),
    }
}

pub fn update(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::AddCamera(cam) => {
            let id = cam.id.clone();
            let existed = state.camera(&id).is_some();
            if let Some(g) = clean_group(&cam.group) {
                state.groups.insert(id.clone(), g);
            }
            state.cameras.retain(|c| c.id != id);
            state.cameras.push(cam.into());
            state.place(id.clone());
            let mut fx = vec![Effect::SaveConfig, Effect::SaveLayout];
            if existed {
                state.talk.forget(&id);
                state.quick.forget(&id);
                state.cam_settings.forget(&id);
                state.area.forget(&id);
                state.maint.forget(&id);
                fx.push(Effect::StopTile(id.clone()));
            }
            fx.push(Effect::StartTile(id));
            fx
        }
        Msg::EditCamera(cam) => {
            let id = cam.id.clone();
            let Some(slot) = state.cameras.iter_mut().find(|c| c.id == id) else {
                return Vec::new();
            };
            *slot = cam.into();
            state.chosen.remove(&id);
            state.presets.remove(&id);
            state.cloud_named_presets.remove(&id);
            state.preset_thumbs.retain(|(d, _), _| d != &id);
            state.talk.forget(&id);
            state.quick.forget(&id);
            state.cam_settings.forget(&id);
            state.area.forget(&id);
            state.maint.forget(&id);
            vec![
                Effect::SaveConfig,
                Effect::StopTile(id.clone()),
                Effect::StartTile(id),
            ]
        }
        Msg::RenameCamera { device, name } => rename::rename(state, &device, &name),
        Msg::OpenCameraGroup(id) => {
            if state.camera(&id).is_none() {
                return Vec::new();
            }
            state.notifications.open = false;
            open(state, Dialog::CameraGroup(id))
        }
        Msg::SetCameraGroup(id, group) => {
            if matches!(state.dialogs.open, Some(Dialog::CameraGroup(_))) {
                state.dialogs.open = None;
            }
            if state.camera(&id).is_none() {
                return Vec::new();
            }
            // A group already in use under another case is joined as it is spelt.
            let group = clean_group(&group).map(|g| {
                let low = g.to_lowercase();
                state
                    .groups
                    .iter()
                    .find(|(other, name)| **other != id && name.to_lowercase() == low)
                    .map_or(g, |(_, name)| name.clone())
            });
            if state.groups.get(&id) == group.as_ref() {
                return Vec::new();
            }
            match group {
                Some(g) => state.groups.insert(id, g),
                None => state.groups.remove(&id),
            };
            vec![Effect::SaveConfig]
        }
        Msg::RemoveCamera(id) => {
            if state.camera(&id).is_none() {
                return Vec::new();
            }
            // If this camera has a surviving linked twin (for example removing a LAN camera whose
            // cloud twin stays configured), hand the area membership to the surviving twin so the
            // physical camera does not become unassigned.
            let surviving_twins = state.linked_twins(&id);
            let area_replacement = state.area_canonical(&surviving_twins);
            state.cameras.retain(|c| c.id != id);
            state.groups.remove(&id);
            for area in &mut state.settings.areas {
                if let Some(ref rep) = area_replacement {
                    if area.cameras.contains(rep) {
                        area.cameras.retain(|d| d != &id);
                    } else {
                        for slot in &mut area.cameras {
                            if slot == &id {
                                *slot = rep.clone();
                            }
                        }
                    }
                } else {
                    area.cameras.retain(|d| d != &id);
                }
            }
            if let Some(saved_pos) = state.settings.map_cameras.remove(id.as_str())
                && let Some(ref rep) = area_replacement
            {
                state
                    .settings
                    .map_cameras
                    .entry(rep.as_str().to_owned())
                    .or_insert(saved_pos);
            }
            for slot in state.layout.pages.iter_mut().flatten() {
                if slot.as_ref() == Some(&id) {
                    *slot = None;
                }
            }
            if state
                .fullscreen
                .is_some_and(|s| state.page_slots().get(s).is_some_and(Option::is_none))
            {
                state.set_fullscreen(None);
            }
            state.tiles.remove(&id);
            state.chosen.remove(&id);
            state.presets.remove(&id);
            state.cloud_named_presets.remove(&id);
            state.preset_thumbs.retain(|(d, _), _| d != &id);
            state.settings.preset_names.remove(id.as_str());
            state.settings.preset_areas.remove(id.as_str());
            state.settings.preset_area_sync.remove(id.as_str());
            state.area_sync.forget(&id);
            state.active_preset.remove(&id);
            state.ptz_moves.remove(&id);
            state.ptz_activity.remove(&id);
            state.pending_scheduled.remove(&id);
            state.ptz_observing.remove(&id);
            state.arrivals.forget(&id);
            state.settings.live_quality.remove(id.as_str());
            state.settings.preset_schedules.remove(id.as_str());
            state.preset_scheduler.forget(&id);
            if matches!(
                &state.dialogs.open,
                Some(Dialog::PresetSchedule(d) | Dialog::CameraGroup(d)) if d == &id
            ) {
                state.dialogs.open = None;
            }
            state.recordings.remove(&id);
            state.audio.volumes.remove(&id);
            if state.audio.plays(&id) {
                state.audio.on = None;
            }
            if state.audio.talk_muted.as_ref() == Some(&id) {
                state.audio.talk_muted = None;
            }
            state.talk.forget(&id);
            state.quick.forget(&id);
            state.cam_settings.forget(&id);
            state.area.forget(&id);
            state.maint.forget(&id);
            state.day_events.forget_device(&id);
            let mut fx = vec![
                Effect::StopTile(id.clone()),
                Effect::DeleteCameraPresetThumbs(id.clone()),
                Effect::DeleteDeviceKey(id.clone()),
                Effect::SaveConfig,
                Effect::SaveLayout,
            ];
            if state.playback.as_ref().is_some_and(|p| p.device == id) {
                state.playback = None;
                // As ClosePlayback: no panel is left to fill, so drop a parked fetch.
                state.day_events.forget_deferred();
                fx.push(Effect::PlaybackStop);
            }
            fx
        }
        Msg::ImportCameras(cams, done) => {
            let mut fx = Vec::new();
            for cam in cams {
                if state.camera(&cam.id).is_some() {
                    continue;
                }
                let id = cam.id.clone();
                if let Some(g) = clean_group(&cam.group) {
                    state.groups.insert(id.clone(), g);
                }
                state.cameras.push(cam.into());
                state.place(id.clone());
                fx.push(Effect::StartTile(id));
            }
            let mut out = vec![
                Effect::SaveConfig,
                Effect::SaveLayout,
                Effect::WriteImportDone(done),
            ];
            out.extend(fx);
            out
        }
        Msg::SkipImport(done) => vec![Effect::WriteImportDone(done)],
        Msg::SetGrid(grid) => {
            if grid == state.layout.grid {
                return Vec::new();
            }
            state.reflow(grid);
            vec![Effect::SaveLayout]
        }
        Msg::AssignTile { page, slot, device } => {
            let n = state.layout.grid.tiles();
            if slot >= n || page > state.layout.pages.len() {
                return Vec::new();
            }
            if device.as_ref().is_some_and(|d| state.camera(d).is_none()) {
                return Vec::new();
            }
            if page == state.layout.pages.len() {
                state.layout.pages.push(vec![None; n]);
            }
            if let Some(d) = &device {
                for s in state.layout.pages.iter_mut().flatten() {
                    if s.as_ref() == Some(d) {
                        *s = None;
                    }
                }
            }
            state.layout.pages[page][slot] = device;
            vec![Effect::SaveLayout]
        }
        Msg::ToggleFullscreen(slot) => {
            if slot >= state.layout.grid.tiles() {
                return Vec::new();
            }
            let next = (state.fullscreen != Some(slot)).then_some(slot);
            state.set_fullscreen(next);
            vec![Effect::SaveLayout]
        }
        Msg::NextPage => {
            if state.page + 1 < state.layout.pages.len() {
                state.page += 1;
                state.set_fullscreen(None);
            }
            Vec::new()
        }
        Msg::PrevPage => {
            if state.page > 0 {
                state.page -= 1;
                state.set_fullscreen(None);
            }
            Vec::new()
        }
        Msg::TileUpdate(id, view) => {
            if state.camera(&id).is_none() {
                return Vec::new();
            }
            let was_live = state
                .tiles
                .get(&id)
                .is_some_and(|v| v.state == StateKind::Live);
            let live = view.state == StateKind::Live;
            let failed = matches!(
                view.state,
                StateKind::Reconnecting | StateKind::DeviceLost | StateKind::ProviderUnavailable
            );
            state.tiles.insert(id.clone(), view);
            state.maint.stream_changed(&id, live);
            let out = state.quick.stream_changed(&id, live, failed);
            let mut fx = quick_effects(state, out);
            if live && !was_live {
                fx.push(Effect::FetchPresets(id));
            }
            fx
        }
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
        Msg::StreamChosen(id, stream) => {
            if state.chosen.get(&id) == Some(&stream) {
                return Vec::new();
            }
            tracing::info!(
                stream = ?stream,
                quality = ?state.live_quality(&id),
                eco = state.settings.eco,
                "live stream chosen"
            );
            state.chosen.insert(id.clone(), stream.clone());
            vec![Effect::SwitchStream(id, stream)]
        }
        Msg::SetLiveQuality(id, quality) => {
            if state.camera(&id).is_none() || state.live_quality(&id) == quality {
                return Vec::new();
            }
            if quality == LiveQuality::Auto {
                state.settings.live_quality.remove(id.as_str());
            } else {
                state
                    .settings
                    .live_quality
                    .insert(id.as_str().to_owned(), quality);
            }
            vec![Effect::SaveConfig]
        }
        Msg::Retry(id) => vec![Effect::RetryTile(id)],
        Msg::EphemeralSecret(id, secret) => vec![Effect::SetEphemeral(id, secret)],
        Msg::Ptz(id, cmd) => {
            // A manual move, pointer-aim or preset goto holds this camera's scheduled moves back.
            if matches!(
                cmd,
                PtzCmd::Move(_) | PtzCmd::Point { .. } | PtzCmd::Goto(_)
            ) {
                state.preset_scheduler.note_manual(&id);
                for twin in state.linked_twins(&id) {
                    state.preset_scheduler.note_manual(&twin);
                }
                state.ptz_activity.insert(id.clone(), Instant::now());
            }
            let mut settle_thumb = None;
            match &cmd {
                PtzCmd::Goto(p) => {
                    state.note_move(&id, Some(p.clone()));
                    state.depart(&id, p);
                    let moves = state.ptz_moves.get(&id).copied().unwrap_or(0);
                    settle_thumb = Some(Effect::CapturePresetThumbAfter {
                        device: id.clone(),
                        preset: p.clone(),
                        moves,
                        delay: PRESET_THUMB_GOTO_SETTLE,
                    });
                }
                PtzCmd::Move(_) | PtzCmd::Point { .. } => state.note_move(&id, None),
                PtzCmd::Stop
                | PtzCmd::SavePreset(_)
                | PtzCmd::RenamePreset { .. }
                | PtzCmd::DeletePreset(_) => {}
            }
            let mut fx = area_sync_schedule(state, &id);
            fx.push(Effect::Ptz(id, cmd));
            if let Some(thumb) = settle_thumb {
                fx.push(thumb);
            }
            fx
        }
        Msg::PtzObserved(id, observed) => {
            // Repeats of what is already known change nothing, so they bump no counter and
            // schedule no area sync.
            match observed {
                // A newer own move is on its way: this read is from before it, or the camera
                // passing another preset, and must never overwrite the newer target.
                PtzObservation::Preset(preset) if state.active_preset.get(&id) != Some(&preset) => {
                    if state.travelling(&id) {
                        return Vec::new();
                    }
                    state.note_move(&id, Some(preset.clone()));
                    // Two equal reads on the preset: the camera already rests there.
                    state.arrivals.arrive(&id);
                    let moves = state.ptz_moves.get(&id).copied().unwrap_or(0);
                    let mut fx = area_sync_schedule(state, &id);
                    fx.push(Effect::CapturePresetThumbAfter {
                        device: id,
                        preset,
                        moves,
                        delay: PRESET_THUMB_OBSERVED_SETTLE,
                    });
                    fx
                }
                // Off the preset while an own trip travels is the trip itself, not news.
                PtzObservation::Elsewhere
                    if state.active_preset.contains_key(&id) && !state.travelling(&id) =>
                {
                    state.note_move(&id, None);
                    area_sync_schedule(state, &id)
                }
                PtzObservation::Preset(_) => {
                    // On the preset it was sent to: detection starts again, a trip's end pushes the
                    // area. Not while a scheduled goto is still being sent: it has not left yet.
                    if state.pending_scheduled.contains_key(&id) || !state.arrivals.arrive(&id) {
                        return Vec::new();
                    }
                    area_sync_schedule(state, &id)
                }
                PtzObservation::Elsewhere | PtzObservation::Unknown => Vec::new(),
            }
        }
        Msg::PtzObserverActive(id, on) => {
            if on {
                state.ptz_observing.insert(id);
            } else {
                state.ptz_observing.remove(&id);
                state.arrivals.forget(&id);
            }
            Vec::new()
        }
        Msg::SceneJumped(id) => {
            // A large frame change may be a vendor-app move, but also an IR switch, an exposure
            // change or a slow camera still turning after Peeper's own goto. Clear the preset
            // only where polling can find it again, and not while an own move is still on its way.
            if state.ptz_observing.contains(&id)
                && (state.arrivals.arrived(&id) || !state.recent_own_move(&id))
                && !state.pending_scheduled.contains_key(&id)
            {
                state.note_move(&id, None);
            }
            Vec::new()
        }
        Msg::Snapshot(id) => vec![Effect::Snapshot(id, state.snapshot_dir())],
        Msg::SnapshotBatch(ids) => vec![Effect::SnapshotBatch(ids, state.snapshot_dir())],
        Msg::ToggleRecord(id) => {
            if state.recordings.remove(&id).is_some() {
                return vec![Effect::StopRecording(id)];
            }
            let live = state
                .tiles
                .get(&id)
                .is_some_and(|v| matches!(v.state, StateKind::Live | StateKind::Refreshing));
            if live && state.camera(&id).is_some() {
                let name = state.display_name(&id);
                vec![Effect::StartRecording(id, name, state.record_dir())]
            } else {
                Vec::new()
            }
        }
        Msg::Recording(id, event) => {
            let banner = match event {
                RecordEvent::Started(at) => {
                    if state.camera(&id).is_some() {
                        state.recordings.insert(id, at);
                    }
                    None
                }
                RecordEvent::Saved(path) => {
                    state.recordings.remove(&id);
                    path.map(|p| {
                        let text = crate::i18n::recording_saved(&p);
                        state.saved_paths.remember(text.clone(), p);
                        (BannerKind::Success, text)
                    })
                }
                RecordEvent::Failed(e) => {
                    state.recordings.remove(&id);
                    Some((BannerKind::Error, crate::i18n::recording_failed(e)))
                }
            };
            if let Some((kind, text)) = banner {
                let b = Banner { kind, text };
                if !state.banners.contains(&b) {
                    state.banners.push(b);
                }
            }
            Vec::new()
        }
        Msg::OpenSettings => {
            state.notifications.open = false;
            let mut fx = open(state, Dialog::Settings);
            fx.push(Effect::ReadRunOnStartup);
            fx
        }
        Msg::OpenAbout => {
            state.notifications.open = false;
            open(state, Dialog::About)
        }
        Msg::SetRunOnStartup(on) => {
            if state.settings.run_on_startup == on {
                return Vec::new();
            }
            state.settings.run_on_startup = on;
            vec![Effect::SetRunOnStartup(on)]
        }
        Msg::RunOnStartupIs(on) => {
            state.settings.run_on_startup = on;
            Vec::new()
        }
        Msg::SetAutoUpdates(on) => {
            if state.settings.updates.auto_check == on {
                return Vec::new();
            }
            state.settings.updates.auto_check = on;
            vec![Effect::SaveConfig]
        }
        Msg::SetAutoDownload(on) => {
            if state.settings.updates.auto_download == on {
                return Vec::new();
            }
            state.settings.updates.auto_download = on;
            vec![Effect::SaveConfig]
        }
        // Local mode: no session restore, even when a token is stored.
        Msg::SyncStart if state.settings.cloud_off => Vec::new(),
        Msg::SyncStart => vec![Effect::SyncRestore],
        Msg::SyncRestored { available, account } => {
            // Local mode never has an account, whatever a service answers.
            let account = account.filter(|_| !state.settings.cloud_off);
            let next = state.sync.restored(available, account);
            sync_next(&state.sync, next)
        }
        Msg::SetCloudOff(on) => {
            let refused = on && (state.sync.account.is_some() || state.sync.busy());
            if state.settings.cloud_off == on || refused {
                return Vec::new();
            }
            state.settings.cloud_off = on;
            if on {
                vec![Effect::SaveConfig]
            } else {
                // Sync is back on: ask the service who is signed in, like at start-up.
                vec![Effect::SaveConfig, Effect::SyncRestore]
            }
        }
        Msg::SyncSignIn if state.settings.cloud_off => Vec::new(),
        Msg::SyncSignIn => {
            if state.sync.begin_sign_in() {
                vec![Effect::SyncSignIn]
            } else {
                Vec::new()
            }
        }
        Msg::SyncCancelSignIn => {
            if state.sync.status == crate::sync_flow::SyncStatus::SigningIn {
                vec![Effect::SyncCancelSignIn]
            } else {
                Vec::new()
            }
        }
        // Signing in is followed by the keys and the first sync without another click.
        Msg::SyncSignedIn(result) => {
            let next = state.sync.signed_in(result);
            sync_next(&state.sync, next)
        }
        Msg::SyncNow => {
            let next = state.sync.begin_sync();
            sync_next(&state.sync, next)
        }
        Msg::SyncFinished(result) => {
            crate::record_sync::apply::round_finished(state, result);
            refresh_key_view(&state.sync)
        }
        Msg::SyncPulled(result) => crate::record_sync::apply::pulled(state, result),
        Msg::SyncTick => crate::record_sync::apply::tick(state).into_iter().collect(),
        Msg::SyncSoon => {
            state.sync_auto.soon();
            Vec::new()
        }
        Msg::SyncKeysReady(result) => match state.sync.keys_ready(result) {
            Some(a) => vec![Effect::SyncRun(a.clone()), Effect::SyncKeyView(a)],
            None => Vec::new(),
        },
        Msg::SyncRecoverySaved => {
            let next = state.sync.recovery_saved();
            sync_next(&state.sync, next)
        }
        Msg::SyncCheckApproval => {
            let next = state.sync.check_approval();
            sync_next(&state.sync, next)
        }
        Msg::SyncKeyAction(action) => match state.sync.account.clone() {
            Some(a) if state.sync.begin_key_action() => vec![Effect::SyncKeyAction(a, action)],
            _ => Vec::new(),
        },
        Msg::SyncKeyDone(result) => {
            let confirmed = matches!(result, Ok(KeyDone::PairingConfirmed));
            match state.sync.key_done(result) {
                Some(a) => vec![Effect::SyncRun(a.clone()), Effect::SyncKeyView(a)],
                // Confirmed: the other device may have approved already, so look at once.
                None if confirmed => {
                    let next = state.sync.check_approval();
                    sync_next(&state.sync, next)
                }
                None => refresh_key_view(&state.sync),
            }
        }
        Msg::SyncDeviceNoticeSeen => {
            state.sync.device_notice_seen();
            Vec::new()
        }
        Msg::SyncKeyView(result) => {
            state.sync.key_view_ready(result);
            Vec::new()
        }
        Msg::SyncRefreshDevices => refresh_key_view(&state.sync),
        Msg::SyncSignOut { forget_data } => {
            if state.sync.account.is_none() {
                return if forget_data {
                    vec![Effect::SyncForgetLocal]
                } else {
                    Vec::new()
                };
            }
            state.sync.sign_out();
            state.sync_auto.stop();
            vec![Effect::SyncSignOut { forget_data }]
        }
        Msg::CheckForUpdates => {
            if busy(&state.update) {
                return Vec::new();
            }
            state.update = UpdateStatus::Checking;
            vec![Effect::CheckUpdate(true)]
        }
        Msg::AutoUpdateTick(now) => {
            let u = &state.settings.updates;
            if !u.auto_check || !crate::update::check_due(u.last_check, now) || busy(&state.update)
            {
                return Vec::new();
            }
            // A staged update stays ready while the check looks for a newer one.
            if matches!(state.update, UpdateStatus::Ready(..)) {
                if state.recheck {
                    return Vec::new();
                }
                state.recheck = true;
                return vec![Effect::CheckUpdate(false)];
            }
            state.update = UpdateStatus::Checking;
            vec![Effect::CheckUpdate(false)]
        }
        Msg::UpdateChecked {
            manual,
            now,
            metered,
            result,
        } => update_checked(state, manual, now, metered, result),
        // A developer build never installs itself; the dialog offers the release page.
        Msg::DownloadUpdate | Msg::InstallUpdate if state.dev_build => Vec::new(),
        Msg::DownloadUpdate => match &mut state.update {
            UpdateStatus::Available(r) => {
                let r = r.clone();
                state.update = UpdateStatus::Downloading {
                    release: r.clone(),
                    done: 0,
                    install: true,
                };
                vec![Effect::DownloadUpdate(r)]
            }
            // A background download is running: install as soon as it ends.
            UpdateStatus::Downloading { install, .. } => {
                *install = true;
                Vec::new()
            }
            UpdateStatus::Ready(..) => update(state, Msg::InstallUpdate),
            _ => Vec::new(),
        },
        Msg::UpdateProgress(n) => {
            if let UpdateStatus::Downloading { done, .. } = &mut state.update {
                *done = n;
            }
            Vec::new()
        }
        Msg::UpdateDownloaded(result) => {
            let UpdateStatus::Downloading {
                release, install, ..
            } = &state.update
            else {
                return Vec::new();
            };
            let (release, install) = (release.clone(), *install);
            match result {
                Ok(msi) if install => {
                    state.update = UpdateStatus::Installing;
                    vec![Effect::InstallUpdate(msi)]
                }
                Ok(msi) => {
                    let version = release.version.to_string();
                    push_banner(state, BannerKind::Info, crate::i18n::update_ready(&version));
                    state.update = UpdateStatus::Ready(release, msi);
                    vec![Effect::UpdateReadyToast(version)]
                }
                Err(e) if install => {
                    state.update = UpdateStatus::Failed(e);
                    Vec::new()
                }
                // A signature refusal is final (ADR-0057): the user sees why, and the update
                // dialog links the release page instead of offering the same MSI again.
                Err(e) if e.is_signature_refusal() => {
                    push_banner(state, BannerKind::Warning, crate::i18n::update_failed(&e));
                    state.update = UpdateStatus::Failed(e);
                    Vec::new()
                }
                // Any other failed background download stays an offer; the user can retry.
                Err(_) => {
                    state.update = UpdateStatus::Available(release);
                    Vec::new()
                }
            }
        }
        Msg::OpenUpdate => {
            state.notifications.open = false;
            open(state, Dialog::Update);
            vec![Effect::ActivateWindow]
        }
        Msg::InstallUpdate => match &state.update {
            UpdateStatus::Ready(_, msi) => {
                let msi = msi.clone();
                state.update = UpdateStatus::Installing;
                vec![Effect::InstallUpdate(msi)]
            }
            _ => Vec::new(),
        },
        Msg::SkipUpdate => {
            let release = match &state.update {
                UpdateStatus::Available(r)
                | UpdateStatus::Downloading { release: r, .. }
                | UpdateStatus::Ready(r, _) => r,
                _ => return Vec::new(),
            };
            let version = release.version.to_string();
            let banners = [
                crate::i18n::update_banner(&version),
                crate::i18n::update_ready(&version),
            ];
            state.banners.retain(|b| !banners.contains(&b.text));
            state.settings.updates.skipped = Some(version);
            // A background download still running ends unheard: the status is no longer
            // `Downloading`.
            state.update = UpdateStatus::Idle;
            state.dialogs.open = None;
            vec![Effect::SaveConfig]
        }
        Msg::UpdateInstallFailed(e) => {
            state.update = UpdateStatus::Failed(e);
            Vec::new()
        }
        Msg::UpdateInstalled(report) => {
            let (kind, text) =
                crate::i18n::update_installed(&report, crate::update::Version::current());
            push_banner(state, kind, text);
            Vec::new()
        }
        Msg::OpenNotices => vec![Effect::OpenNotices],
        Msg::OpenAddCamera => {
            state.notifications.open = false;
            open(state, Dialog::AddCamera)
        }
        Msg::OpenImport => {
            state.notifications.open = false;
            open(state, Dialog::Import)
        }
        Msg::OpenBridges => {
            state.notifications.open = false;
            state.dialogs.bridge_focus = None;
            open(state, Dialog::Bridges)
        }
        Msg::OpenBridge(id) => {
            state.notifications.open = false;
            state.dialogs.bridge_focus = Some(id);
            open(state, Dialog::Bridges)
        }
        Msg::CloseDialog => {
            state.dialogs.open = None;
            // A sidebar row's target lasts one opening; the next one starts on the first card.
            state.dialogs.bridge_focus = None;
            Vec::new()
        }
        Msg::SetLanguage(language) => {
            state.settings.language = language;
            crate::i18n::sync_lang(language);
            vec![Effect::SaveConfig]
        }
        Msg::SetTheme(theme) => {
            state.settings.theme = theme;
            vec![Effect::SaveConfig]
        }
        Msg::SetAccent(accent) => {
            state.settings.accent = accent;
            vec![Effect::SaveConfig]
        }
        Msg::SetListMode(mode) => {
            if state.settings.list_mode == mode {
                return Vec::new();
            }
            state.settings.list_mode = mode;
            vec![Effect::SaveConfig]
        }
        Msg::SetPresetViewMode(mode) => {
            if state.settings.preset_view_mode == mode {
                return Vec::new();
            }
            state.settings.preset_view_mode = mode;
            vec![Effect::SaveConfig]
        }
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
        Msg::SetSystemTitleBar(use_system) => {
            state.settings.system_title_bar = use_system;
            vec![Effect::SaveConfig]
        }
        Msg::SetPopupsOnTop(on_top) => {
            state.settings.popups_on_top = on_top;
            vec![Effect::SaveConfig]
        }
        Msg::SetCloseToTray(on) => {
            if state.settings.close_to_tray == on {
                return Vec::new();
            }
            state.settings.close_to_tray = on;
            vec![Effect::SaveConfig]
        }
        Msg::SetReduceMotion(on) => {
            if state.settings.reduce_motion == on {
                return Vec::new();
            }
            state.settings.reduce_motion = on;
            vec![Effect::SaveConfig]
        }
        Msg::SetStartMinimized(on) => {
            if state.settings.start_minimized == on {
                return Vec::new();
            }
            state.settings.start_minimized = on;
            let mut fx = vec![Effect::SaveConfig];
            if state.settings.run_on_startup {
                fx.push(Effect::SetRunOnStartup(true));
            }
            fx
        }
        Msg::SetEco(on) => {
            if state.settings.eco == on {
                return Vec::new();
            }
            state.settings.eco = on;
            let mut fx = vec![Effect::SaveConfig];
            // Eco off lifts the gate: a fetch it held back goes out now, once.
            if !on && state.day_events.take_deferred() {
                fx.extend(day_events_request(state));
            }
            fx
        }
        Msg::SetMcpAllow(on) => {
            // Without agent access there is nothing to control, so control goes off with it.
            let control = state.settings.mcp_control && on;
            if state.settings.mcp_allow == on && state.settings.mcp_control == control {
                return Vec::new();
            }
            state.settings.mcp_allow = on;
            state.settings.mcp_control = control;
            if on && state.settings.mcp_http_port == 0 {
                state.settings.mcp_http_port = crate::mcp_http::random_port(0);
            }
            vec![Effect::SaveConfig]
        }
        Msg::McpHttpNewPort => {
            if !state.settings.mcp_allow {
                return Vec::new();
            }
            state.settings.mcp_http_port =
                crate::mcp_http::random_port(state.settings.mcp_http_port);
            vec![Effect::SaveConfig]
        }
        Msg::McpHttpRegenerate => {
            if !state.settings.mcp_allow {
                return Vec::new();
            }
            state.mcp_http_epoch += 1;
            Vec::new()
        }
        Msg::SetMcpControl(on) => {
            if state.settings.mcp_control == on || (on && !state.settings.mcp_allow) {
                return Vec::new();
            }
            state.settings.mcp_control = on;
            vec![Effect::SaveConfig]
        }
        Msg::SetMcpConfirmation(mode) => {
            let changed = std::mem::replace(&mut state.settings.mcp_confirmation, mode) != mode;
            changed.then_some(Effect::SaveConfig).into_iter().collect()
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
        Msg::SetDecodeMode(mode) => {
            if state.settings.decode == mode {
                return Vec::new();
            }
            state.settings.decode = mode;
            // The running tiles keep their decoder until reopened, so apply it now.
            vec![Effect::SaveConfig, Effect::ApplyDecoder]
        }
        Msg::SetDecodeAdapter(adapter) => {
            if state.settings.decode_adapter == adapter {
                return Vec::new();
            }
            state.settings.decode_adapter = adapter;
            let mut fx = vec![Effect::SaveConfig];
            // In CPU mode the adapter is not used, so nothing needs to restart.
            if state.settings.decode != DecodeMode::Cpu {
                fx.push(Effect::ApplyDecoder);
            }
            fx
        }
        Msg::GpuAdaptersFound(adapters) => {
            state.gpu_adapters = adapters;
            Vec::new()
        }
        Msg::SetSharperZoom(mode) => {
            if state.settings.sharper_zoom == mode {
                return Vec::new();
            }
            state.settings.sharper_zoom = mode;
            vec![Effect::SaveConfig]
        }
        Msg::SetMuteLiveWhileTalking(on) => {
            if state.settings.mute_live_while_talking == on {
                return Vec::new();
            }
            state.settings.mute_live_while_talking = on;
            vec![Effect::SaveConfig]
        }
        Msg::SetSnapshotDir(dir) => {
            state.settings.snapshot_dir = dir;
            vec![Effect::SaveConfig]
        }
        Msg::SetRecordDir(dir) => {
            state.settings.record_dir = dir;
            vec![Effect::SaveConfig]
        }
        Msg::SetLogLevel(level) => {
            state.settings.log_level = level;
            vec![Effect::SaveConfig]
        }
        Msg::BridgeEnable(bridge, on) => {
            state
                .settings
                .bridges
                .entry(bridge.clone())
                .or_default()
                .enabled = on;
            vec![Effect::SaveConfig, Effect::BridgeEnable(bridge, on)]
        }
        Msg::BridgeLoginStart(b) => vec![Effect::BridgeLoginStart(b)],
        Msg::BridgeLoginSubmit(b, fields) => vec![Effect::BridgeLoginSubmit(b, fields)],
        Msg::BridgeLoginCancel(b) => vec![Effect::BridgeLoginCancel(b)],
        Msg::BridgeAccount(b, account, op) => vec![Effect::BridgeAccount(b, account, op)],
        Msg::BridgeRetry(b) => vec![Effect::BridgeRetry(b)],
        Msg::Banner(b) => {
            if !state.banners.contains(&b) {
                state.banners.push(b);
            }
            Vec::new()
        }
        Msg::FileSaved(text, path) => {
            state.saved_paths.remember(text.clone(), path);
            push_banner(state, BannerKind::Success, text);
            Vec::new()
        }
        Msg::OpenFolderOf(path) => crate::saved_folder::folder_effects(&path),
        Msg::DismissBanner(i) => {
            if i < state.banners.len() {
                state.banners.remove(i);
            }
            Vec::new()
        }
        Msg::ToggleAudio(id) => {
            // Every speaker click (tile button, fullscreen, shortcut) lands here, so this is
            // where a talk's override is honoured (ADR-0054). A click changes only what the
            // button shows now; the saved choice never flips out of sight.
            if state.camera(&id).is_none() {
                return Vec::new();
            }
            match state.talk_override() {
                // Full duplex: the talker's button mutes this talk only.
                Some((t, true)) if *t == id => {
                    state.audio.talk_muted = match state.audio.talk_muted {
                        Some(_) => None,
                        None => Some(id),
                    };
                }
                // Full duplex: every other tile is silenced by the talk; ignore the click.
                // Half duplex: the talker is muted by the talk; ignore the click.
                Some((_, true)) => {}
                Some((t, false)) if *t == id => {}
                _ => {
                    state.audio.on = if state.audio.plays(&id) {
                        None
                    } else {
                        Some(id)
                    };
                }
            }
            Vec::new()
        }
        Msg::SetVolume(id, v) => {
            if state.camera(&id).is_some() && v.is_finite() {
                state.audio.volumes.insert(id, v.clamp(0.0, 1.0));
            }
            Vec::new()
        }
        Msg::StopAudio(id) => {
            if state.audio.plays(&id) {
                state.audio.on = None;
            }
            Vec::new()
        }
        Msg::TalkHold(held) => {
            let held = held.filter(|id| state.camera(id).is_some() && state.playback.is_none());
            state
                .talk
                .hold(held)
                .into_iter()
                .map(|cmd| match cmd {
                    crate::talk::TalkCmd::Start(id, seq) => {
                        state.audio.talk_muted = None;
                        Effect::StartTalk(id, seq)
                    }
                    crate::talk::TalkCmd::Stop(id) => Effect::StopTalk(id),
                })
                .collect()
        }
        Msg::TalkUpdate(id, seq, up) => {
            if let Some(why) = state.talk.update(&id, seq, up) {
                let b = Banner {
                    kind: BannerKind::Error,
                    text: crate::i18n::talk_failed(why).to_owned(),
                };
                if !state.banners.contains(&b) {
                    state.banners.push(b);
                }
            }
            Vec::new()
        }
        Msg::Quick(m) => {
            let known = match &m {
                QuickMsg::Open(id)
                | QuickMsg::Read(id, ..)
                | QuickMsg::Set(id, ..)
                | QuickMsg::Done(id, ..)
                | QuickMsg::SirenElapsed(id, ..) => state.camera(id).is_some(),
                QuickMsg::ConfirmSiren | QuickMsg::CancelSiren => true,
            };
            if !known {
                return Vec::new();
            }
            let out = state.quick.update(m);
            quick_effects(state, out)
        }
        Msg::CamSettings(m) => {
            let known = match &m {
                CamSettingsMsg::Open(id)
                | CamSettingsMsg::Read(id, ..)
                | CamSettingsMsg::Set(id, ..)
                | CamSettingsMsg::Done(id, ..) => state.camera(id).is_some(),
            };
            if !known {
                return Vec::new();
            }
            let out = state.cam_settings.update(m);
            cam_settings_effects(state, out)
        }
        Msg::Area(m) => {
            let known = match &m {
                AreaMsg::Toggle(id)
                | AreaMsg::Read(id, _)
                | AreaMsg::Edit(id)
                | AreaMsg::EditPreset { id, .. }
                | AreaMsg::Saved(id, ..) => state.camera(id).is_some(),
                AreaMsg::Paint { .. }
                | AreaMsg::Fill(_)
                | AreaMsg::Save
                | AreaMsg::Close
                | AreaMsg::Discard
                | AreaMsg::KeepEditing => true,
            };
            if !known {
                return Vec::new();
            }
            // The saved area of a preset comes from the config, not from the sender.
            let m = match m {
                AreaMsg::EditPreset { id, preset, .. } => {
                    let saved = state.preset_area(&id, &preset);
                    AreaMsg::EditPreset { id, preset, saved }
                }
                m => m,
            };
            let out = state.area.update(m);
            area_effects(state, out)
        }
        Msg::Maint(m) => {
            let known = match &m {
                MaintMsg::Open(id)
                | MaintMsg::Storage(id, _)
                | MaintMsg::RebootDone(id, _)
                | MaintMsg::Tick(id, _) => state.camera(id).is_some(),
                MaintMsg::Close
                | MaintMsg::AskReboot
                | MaintMsg::CancelReboot
                | MaintMsg::ConfirmReboot => true,
            };
            if !known {
                return Vec::new();
            }
            let out = state.maint.update(m);
            maint_effects(state, out)
        }
        Msg::ShellActivate => vec![Effect::ActivateWindow],
        Msg::Resumed => vec![Effect::ResumeAll],
        Msg::OpenPlayback {
            device,
            day,
            day_start_unix,
        } => {
            if state.camera(&device).is_none() {
                return Vec::new();
            }
            // Playback hides every live tile, so their audio stops.
            state.map_open = false;
            state.audio.on = None;
            state.playback_seq += 1;
            let request_id = state.playback_seq;
            state.playback = Some(PlaybackState {
                device: device.clone(),
                day,
                day_start_unix,
                status: PlaybackStatus::Loading,
                segments: Vec::new(),
                playing: None,
                request_id,
                cloud_segments: Vec::new(),
                alarm_unix: None,
                paused: None,
                selection: None,
                open_gen: 0,
            });
            let mut fx = cancel_clip(state);
            fx.extend([
                Effect::PlaybackStop,
                Effect::PlaybackList {
                    device,
                    from_unix: day_start_unix,
                    to_unix: day_start_unix + 86_400,
                    request_id,
                },
            ]);
            fx.extend(day_events_request(state));
            fx
        }
        Msg::ClosePlayback => {
            if state.playback.take().is_some() {
                state.day_events.forget_deferred();
                let mut fx = cancel_clip(state);
                fx.push(Effect::PlaybackStop);
                fx
            } else {
                Vec::new()
            }
        }
        Msg::PlaybackSelectDay {
            day,
            day_start_unix,
        } => {
            let Some(pb) = &mut state.playback else {
                return Vec::new();
            };
            state.playback_seq += 1;
            let request_id = state.playback_seq;
            pb.day = day;
            pb.day_start_unix = day_start_unix;
            pb.status = PlaybackStatus::Loading;
            pb.segments.clear();
            pb.cloud_segments.clear();
            pb.alarm_unix = None;
            pb.playing = None;
            pb.paused = None;
            pb.selection = None;
            pb.request_id = request_id;
            let device = pb.device.clone();
            let mut fx = cancel_clip(state);
            fx.extend([
                Effect::PlaybackStop,
                Effect::PlaybackList {
                    device,
                    from_unix: day_start_unix,
                    to_unix: day_start_unix + 86_400,
                    request_id,
                },
            ]);
            fx.extend(day_events_request(state));
            fx
        }
        Msg::DayEventsLoaded {
            device,
            day_start_unix,
            day_end_unix,
            fetched_unix,
            events,
        } => {
            // A reply that lands after the camera was removed is dropped, not cached.
            if state.camera(&device).is_none() {
                return Vec::new();
            }
            state
                .day_events
                .loaded((device, day_start_unix), day_end_unix, fetched_unix, events);
            Vec::new()
        }
        Msg::WindowAway(away) => {
            if state.window_away == away {
                return Vec::new();
            }
            state.window_away = away;
            // Back from away: make the fetch Eco held back, once.
            if !away && state.day_events.take_deferred() {
                return day_events_request(state);
            }
            Vec::new()
        }
        Msg::PlaybackSegmentsLoaded { request_id, result } => {
            let Some(pb) = &mut state.playback else {
                return Vec::new();
            };
            if pb.request_id != request_id {
                return Vec::new();
            }
            match result {
                Ok(mut segs) => {
                    segs.sort_unstable();
                    pb.segments = segs;
                    pb.status = PlaybackStatus::Ready;
                    return autoplay_alarm(state);
                }
                Err(PlaybackListError::Unsupported) => {
                    pb.segments.clear();
                    pb.status = PlaybackStatus::Unsupported;
                }
                Err(PlaybackListError::Message(msg)) => {
                    pb.segments.clear();
                    pb.status = PlaybackStatus::Failed(msg);
                }
            }
            Vec::new()
        }
        Msg::PlaybackPlay { from_unix, to_unix } => {
            if from_unix >= to_unix {
                return Vec::new();
            }
            let Some(pb) = &mut state.playback else {
                return Vec::new();
            };
            pb.playing = Some((from_unix, to_unix));
            pb.paused = None;
            pb.open_gen += 1;
            let device = pb.device.clone();
            let mut fx = cancel_clip(state);
            fx.push(Effect::PlaybackOpen {
                device,
                from_unix,
                to_unix,
            });
            fx
        }
        Msg::PlaybackPause(at) => {
            let Some(pb) = &mut state.playback else {
                return Vec::new();
            };
            let Some((from, to)) = pb.playing else {
                return Vec::new();
            };
            if pb.paused.is_some() || state.clip.busy() {
                return Vec::new();
            }
            pb.paused = Some(at.clamp(from, to));
            vec![Effect::PlaybackStop]
        }
        Msg::PlaybackResume => {
            let Some(pb) = &state.playback else {
                return Vec::new();
            };
            match (pb.paused, pb.playing) {
                (Some(at), Some((_, to))) if at < to => update(
                    state,
                    Msg::PlaybackPlay {
                        from_unix: at,
                        to_unix: to,
                    },
                ),
                (Some(_), Some((from, to))) => update(
                    state,
                    Msg::PlaybackPlay {
                        from_unix: from,
                        to_unix: to,
                    },
                ),
                _ => Vec::new(),
            }
        }
        Msg::PlaybackSelect(sel) => {
            if let Some(pb) = state.playback.as_mut() {
                pb.selection = sel.filter(|(a, b)| a < b);
            }
            Vec::new()
        }
        Msg::PlaybackCloudLoaded {
            request_id,
            mut segments,
        } => {
            if let Some(pb) = state
                .playback
                .as_mut()
                .filter(|p| p.request_id == request_id)
            {
                segments.retain(|(a, b)| a < b);
                segments.sort_unstable();
                pb.cloud_segments = segments;
            }
            Vec::new()
        }
        Msg::PlaybackAlarm(t) => {
            if let Some(pb) = state.playback.as_mut() {
                pb.alarm_unix = Some(t);
            }
            // The segments may have arrived first.
            autoplay_alarm(state)
        }
        Msg::PlaybackSnapshot => {
            if state
                .playback
                .as_ref()
                .is_some_and(|p| p.playing.is_some() && p.paused.is_none())
            {
                vec![Effect::PlaybackSnapshot(state.snapshot_dir())]
            } else {
                Vec::new()
            }
        }
        Msg::OpenClipExport => {
            let Some(pb) = &state.playback else {
                return Vec::new();
            };
            let (from_unix, to_unix) = pb.selection.unwrap_or_else(|| {
                crate::clip::default_range(
                    pb.alarm_unix,
                    pb.playing.map(|p| p.0),
                    pb.segments.last().copied(),
                    pb.day_start_unix,
                )
            });
            let msg = ClipMsg::Open {
                device: pb.device.clone(),
                day_start_unix: pb.day_start_unix,
                from_unix,
                to_unix,
                dir: state.clip_dir(),
            };
            let out = state.clip.update(msg);
            clip_effects(state, out)
        }
        Msg::Clip(m) => {
            if let ClipMsg::Open { device, .. } = &m
                && state.camera(device).is_none()
            {
                return Vec::new();
            }
            // The export plays the range on the playback tile, so playback must be open on
            // the dialog's device.
            if matches!(m, ClipMsg::Confirm)
                && state.playback.as_ref().map(|p| &p.device)
                    != state.clip.dialog.as_ref().map(|d| &d.device)
            {
                state.clip.dialog = None;
                return Vec::new();
            }
            let out = state.clip.update(m);
            clip_effects(state, out)
        }
        Msg::PlaybackRetry => {
            let Some(pb) = &mut state.playback else {
                return Vec::new();
            };
            if matches!(pb.status, PlaybackStatus::Failed(_)) {
                state.playback_seq += 1;
                let request_id = state.playback_seq;
                pb.request_id = request_id;
                pb.status = PlaybackStatus::Loading;
                vec![Effect::PlaybackList {
                    device: pb.device.clone(),
                    from_unix: pb.day_start_unix,
                    to_unix: pb.day_start_unix + 86_400,
                    request_id,
                }]
            } else if pb.playing.is_some() {
                vec![Effect::PlaybackRetry]
            } else {
                Vec::new()
            }
        }
        Msg::OpenVerifyCode(id) => open(state, Dialog::VerifyCode(id)),
        Msg::SubmitVerificationCode(id, secret) => {
            state.dialogs.open = None;
            vec![Effect::SetVerificationCode(id, secret)]
        }
        Msg::NamesUpdated(book) => {
            state.names = book;
            Vec::new()
        }
        Msg::AlarmReceived(alarm) => receive_alarm(state, alarm, None),
        Msg::LocalAlarm(alarm, preview) => receive_alarm(state, alarm, preview),
        Msg::StartupSummaryDue => {
            // History that arrives after this (a slow second login) gets its own summary.
            state.notifications.summary_scheduled = false;
            let n = std::mem::take(&mut state.notifications.missed);
            let cfg = &state.settings.notifications;
            if n == 0
                || !cfg.enabled
                || cfg.at_startup != camdeck_config::model::StartupNotify::Summary
                || dnd_active(cfg)
            {
                return Vec::new();
            }
            vec![Effect::ShowToast {
                camera_name: crate::brand::APP_NAME.to_owned(),
                kind_label: crate::i18n::t(crate::i18n::Key::NotifyStartupSummary)
                    .replace("{n}", &n.to_string())
                    .replace("{app}", crate::brand::APP_NAME),
                time_label: String::new(),
                picture_path: None,
                // Clicking it runs the Notifications action instead of focusing a camera.
                device_id: DeviceId::new(crate::actions::toast_launch(
                    crate::actions::ActionId::Notifications,
                )),
                alarm_id: None,
            }]
        }
        Msg::ToggleNotificationCenter => {
            let open = !state.notifications.open;
            set_notification_center(state, open);
            Vec::new()
        }
        Msg::OpenNotificationCenter => {
            set_notification_center(state, true);
            Vec::new()
        }
        Msg::CloseNotificationCenter => {
            state.notifications.open = false;
            Vec::new()
        }
        Msg::MarkAllAlarmsRead => {
            state.notifications.mark_all_read();
            Vec::new()
        }
        Msg::MarkAlarmRead(id) => {
            state.notifications.mark_read(&id);
            Vec::new()
        }
        Msg::FilterAlarmsCamera(id) => {
            state.notifications.filter_camera = id;
            Vec::new()
        }
        Msg::FilterAlarmsKind(kind) => {
            state.notifications.filter_kind = kind;
            Vec::new()
        }
        Msg::FetchAlarmPicture(dev_id, alarm_id, index) => {
            vec![Effect::FetchAlarmPicture(dev_id, alarm_id, index)]
        }
        Msg::FetchPrevPicture(dev_id, alarm_id) => {
            vec![Effect::FetchPrevPicture(dev_id, alarm_id)]
        }
        Msg::FetchNextPicture(dev_id, alarm_id) => {
            vec![Effect::FetchNextPicture(dev_id, alarm_id)]
        }
        Msg::OpenPlaybackAt(dev_id, alarm_id, alarm_unix) => {
            state.notifications.open = false;
            vec![Effect::OpenPlaybackAt(dev_id, alarm_id, alarm_unix)]
        }
        Msg::AlarmPictureLoaded(dev_id, alarm_id, res, index) => {
            match res {
                Ok(img) => {
                    // Cache thumbnail for list/toast
                    // The picture cache itself is populated by the UI layer, which has
                    // access to the live `egui::Context` needed to allocate a texture.
                    state.notifications.viewing_picture =
                        Some((dev_id, alarm_id, Some(img), index));
                }
                Err(e) => {
                    tracing::warn!(error = %e, "failed to load alarm picture");
                    state.notifications.viewing_picture = Some((dev_id, alarm_id, None, index));
                }
            }
            Vec::new()
        }
        Msg::CloseAlarmPicture => {
            state.notifications.viewing_picture = None;
            Vec::new()
        }
        Msg::RequestAlarmThumb(dev_id, alarm_id) => {
            let n = &mut state.notifications;
            let key = (dev_id, alarm_id);
            if n.thumbs.contains_key(&key) || !n.can_request_thumb() {
                return Vec::new();
            }
            n.thumbs.insert(key.clone(), ThumbState::Loading);
            vec![Effect::FetchAlarmThumb(key.0, key.1)]
        }
        Msg::AlarmThumbLoaded(dev_id, alarm_id, res) => {
            if let Some(slot) = state.notifications.thumbs.get_mut(&(dev_id, alarm_id))
                && matches!(slot, ThumbState::Loading)
            {
                *slot = match res {
                    Ok(px) => ThumbState::Ready(px),
                    Err(ThumbFailure::Locked) => ThumbState::Locked,
                    Err(ThumbFailure::Failed) => ThumbState::Failed,
                };
            }
            Vec::new()
        }
        Msg::AlarmThumbTaken(dev_id, alarm_id) => {
            let key = (dev_id, alarm_id);
            if matches!(
                state.notifications.thumbs.get(&key),
                Some(ThumbState::Ready(_))
            ) {
                state.notifications.thumbs.remove(&key);
            }
            Vec::new()
        }
        Msg::NotificationClick(dev_id, alarm_id) => {
            state.notifications.mark_read(&alarm_id);
            // If the device has picture and playback is not triggered, fetch picture
            // Click action from UI will handle opening playback if capable, or dispatching this
            let index = state
                .notifications
                .alarms
                .iter()
                .filter(|a| a.device_id == dev_id && a.has_picture)
                .position(|a| a.id == alarm_id);
            vec![Effect::FetchAlarmPicture(dev_id, alarm_id, index)]
        }
        Msg::ToastEventActivated(dev_id, alarm_id) => {
            // Only an alarm we filed for that camera opens; a stale or forged id focuses the camera.
            let known = state
                .notifications
                .alarms
                .iter()
                .any(|a| a.id == alarm_id && a.device_id == dev_id);
            if known {
                vec![Effect::ActivateWindow, Effect::OpenEvent(dev_id, alarm_id)]
            } else {
                vec![Effect::ActivateWindow, Effect::FocusCamera(dev_id)]
            }
        }
        Msg::ToastActivated(dev_id) => {
            vec![Effect::ActivateWindow, Effect::FocusCamera(dev_id)]
        }
        Msg::SetNotificationConfig(cfg) => {
            state.settings.notifications = cfg;
            vec![Effect::SaveConfig]
        }
        Msg::SetGamepadConfig(cfg) => {
            if state.settings.gamepad == cfg {
                return vec![];
            }
            state.settings.gamepad = cfg;
            vec![Effect::SaveConfig]
        }
        Msg::SetShortcuts(cfg) => {
            if state.settings.shortcuts == cfg {
                return vec![];
            }
            state.settings.shortcuts = cfg;
            vec![Effect::SaveConfig]
        }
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
        Msg::RememberPopupRect(kind, rect) => {
            if kind.is_empty() || rect.width == 0 || rect.height == 0 {
                return vec![];
            }
            if state.layout.popups.get(&kind) == Some(&rect) {
                return vec![];
            }
            state.layout.popups.insert(kind, rect);
            vec![Effect::SaveLayout]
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
        Msg::PtzGotoFailed(device, preset) => {
            // The goto was noted as reached when it was sent; a newer move keeps its preset.
            if state.active_preset.get(&device) == Some(&preset) {
                state.active_preset.remove(&device);
            }
            state.arrivals.forget(&device);
            *state.ptz_moves.entry(device).or_default() += 1;
            Vec::new()
        }
        Msg::PtzFailed(device, cmd, reason) => {
            crate::ptz_failure::failed(state, device, cmd, reason)
        }
        Msg::PtzOk(device) => crate::ptz_failure::succeeded(state, &device),
        Msg::PtzFailureAnnounced(device) => crate::ptz_failure::announced(state, &device),
        Msg::RetryPtz(device) => crate::ptz_failure::retry(state, device),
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

/// Human-friendly, non-sensitive display label for a cloud bridge provider id.
fn bridge_display_label(provider: &str) -> String {
    match provider.to_ascii_lowercase().as_str() {
        "ezviz" => "EZVIZ".to_owned(),
        "imou" => "Imou".to_owned(),
        "dahua" => "Dahua".to_owned(),
        "hikvision" => "Hikvision".to_owned(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => crate::i18n::t(crate::i18n::Key::SourceCloud).to_owned(),
            }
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

fn busy(s: &UpdateStatus) -> bool {
    matches!(
        s,
        UpdateStatus::Checking | UpdateStatus::Downloading { .. } | UpdateStatus::Installing
    )
}

/// Adds a banner unless the same one is already showing.
fn push_banner(state: &mut AppState, kind: BannerKind, text: String) {
    let b = Banner { kind, text };
    if !state.banners.contains(&b) {
        state.banners.push(b);
    }
}

/// Records a finished check. A manual check shows every outcome; an automatic one only an
/// available release and stays silent on errors. An automatic check that finds a release
/// downloads it in the background when that is on, Eco mode is off and the connection is not
/// metered and this is not a developer build (ADR-0039); otherwise it offers the release with
/// a banner. An automatic check stays quiet about a release the user skipped.
fn update_checked(
    state: &mut AppState,
    manual: bool,
    now: i64,
    metered: bool,
    result: Result<CheckOutcome, UpdateError>,
) -> Vec<Effect> {
    let recheck = !manual && std::mem::take(&mut state.recheck);
    if let UpdateStatus::Ready(staged, _) = &state.update {
        return if recheck {
            recheck_ready(state, staged.version, now, metered, result)
        } else {
            Vec::new()
        };
    }
    if state.update != UpdateStatus::Checking {
        return Vec::new();
    }
    let mut fx = Vec::new();
    match result {
        Ok(outcome) => {
            state.settings.updates.last_check = Some(now);
            fx.push(Effect::SaveConfig);
            let background = state.settings.updates.auto_download
                && !state.settings.eco
                && !metered
                && !state.dev_build;
            state.update = match outcome {
                CheckOutcome::UpToDate => UpdateStatus::UpToDate,
                CheckOutcome::NoReleases => UpdateStatus::NoReleases,
                CheckOutcome::Available(r) if manual => UpdateStatus::Available(r),
                CheckOutcome::Available(r) if skipped(&state.settings.updates, &r) => {
                    UpdateStatus::Idle
                }
                CheckOutcome::Available(r) if background => {
                    fx.push(Effect::DownloadUpdate(r.clone()));
                    UpdateStatus::Downloading {
                        release: r,
                        done: 0,
                        install: false,
                    }
                }
                CheckOutcome::Available(r) => {
                    let text = crate::i18n::update_banner(&r.version.to_string());
                    push_banner(state, BannerKind::Info, text);
                    UpdateStatus::Available(r)
                }
            };
        }
        Err(e) if manual => state.update = UpdateStatus::Failed(e),
        Err(_) => state.update = UpdateStatus::Idle,
    }
    fx
}

/// Records an automatic check made while an update is staged. A newer release that was not
/// skipped replaces the staged one: it downloads in the background when allowed, else it is
/// offered with a banner. Anything else, errors included, keeps the staged update.
fn recheck_ready(
    state: &mut AppState,
    staged: crate::update::Version,
    now: i64,
    metered: bool,
    result: Result<CheckOutcome, UpdateError>,
) -> Vec<Effect> {
    let Ok(outcome) = result else {
        return Vec::new();
    };
    state.settings.updates.last_check = Some(now);
    let mut fx = vec![Effect::SaveConfig];
    let CheckOutcome::Available(r) = outcome else {
        return fx;
    };
    if r.version <= staged || skipped(&state.settings.updates, &r) {
        return fx;
    }
    let background = state.settings.updates.auto_download && !state.settings.eco && !metered;
    state.update = if background {
        fx.push(Effect::DownloadUpdate(r.clone()));
        UpdateStatus::Downloading {
            release: r,
            done: 0,
            install: false,
        }
    } else {
        let text = crate::i18n::update_banner(&r.version.to_string());
        push_banner(state, BannerKind::Info, text);
        UpdateStatus::Available(r)
    };
    fx
}

/// `true` when the user skipped `release` or a newer one, so an automatic check stays quiet.
fn skipped(updates: &UpdatesConfig, release: &crate::update::Release) -> bool {
    updates
        .skipped
        .as_deref()
        .and_then(crate::update::Version::parse)
        .is_some_and(|(v, _)| release.version <= v)
}

fn open(state: &mut AppState, d: Dialog) -> Vec<Effect> {
    state.dialogs.open = Some(d);
    Vec::new()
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
