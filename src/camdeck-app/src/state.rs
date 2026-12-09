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
    RemoveCamera(DeviceId),
    /// Opens the small dialog that files a camera under a list group.
    OpenCameraGroup(DeviceId),
    /// Files a camera under a list group; a blank name takes it out of every group. Closes the
    /// group dialog.
    SetCameraGroup(DeviceId, String),
    ImportCameras(Vec<CameraConfig>, ImportDone),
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
    /// Syncs the account; answers with [`Msg::SyncFinished`].
    SyncRun(Account),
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
    /// Cameras sent to a preset by Peeper that have not been seen there yet (only cameras whose
    /// position is polled, so the arrival can be seen); see [`DetectView::travelling`].
    travelling: HashSet<DeviceId>,
    /// Pure scheduler for timed PTZ preset moves.
    pub preset_scheduler: crate::preset_schedule::PresetScheduler,
    playback_seq: u64,
    /// The alarm lists read for the playback timeline, per camera and day (ADR-0037).
    pub day_events: crate::day_events::DayEvents,
    /// The window is minimised, covered or unfocused (`eco::Window::away`).
    pub window_away: bool,
    /// When the app started. Alarms older than this go to the centre without a toast.
    pub started_at: std::time::SystemTime,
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
            travelling: HashSet::new(),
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
        let travelling = self.travelling.contains(id)
            && self
                .ptz_activity
                .get(id)
                .is_some_and(|at| at.elapsed() < OWN_MOVE_WINDOW);
        DetectView {
            area,
            moves: self.ptz_moves.get(id).copied().unwrap_or(0),
            travelling,
        }
    }

    /// Whether the observer can confirm an arrival at `preset`: its position is stored. Without
    /// one the observer never reports the preset, so waiting for it would stall detection.
    fn observable_preset(&self, id: &DeviceId, preset: &PresetId) -> bool {
        self.presets
            .get(id)
            .is_some_and(|l| l.iter().any(|p| &p.id == preset && p.position.is_some()))
    }

    /// Records that camera `id` moved, to `preset` or (with `None`) somewhere unknown.
    fn note_move(&mut self, id: &DeviceId, preset: Option<PresetId>) {
        self.travelling.remove(id);
        *self.ptz_moves.entry(id.clone()).or_default() += 1;
        match preset {
            Some(p) => {
                self.active_preset.insert(id.clone(), p);
            }
            None => {
                self.active_preset.remove(id);
            }
        }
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

    /// The recording folder: the setting, else the snapshot folder.
    pub fn record_dir(&self) -> PathBuf {
        self.settings
            .record_dir
            .clone()
            .unwrap_or_else(|| self.snapshot_dir())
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
    vec![Effect::AreaSyncAfter(
        id.clone(),
        moves,
        crate::area_sync::SETTLE,
    )]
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
            state.travelling.remove(&id);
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
                    if state.ptz_observing.contains(&id) && state.observable_preset(&id, p) {
                        state.travelling.insert(id.clone());
                    }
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
                PtzObservation::Preset(preset) if state.active_preset.get(&id) != Some(&preset) => {
                    state.note_move(&id, Some(preset.clone()));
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
                PtzObservation::Elsewhere if state.active_preset.contains_key(&id) => {
                    state.note_move(&id, None);
                    area_sync_schedule(state, &id)
                }
                PtzObservation::Preset(_) => {
                    // The camera is on the preset it was sent to: detection starts again.
                    state.travelling.remove(&id);
                    Vec::new()
                }
                PtzObservation::Elsewhere | PtzObservation::Unknown => Vec::new(),
            }
        }
        Msg::PtzObserverActive(id, on) => {
            if on {
                state.ptz_observing.insert(id);
            } else {
                state.ptz_observing.remove(&id);
                state.travelling.remove(&id);
            }
            Vec::new()
        }
        Msg::SceneJumped(id) => {
            // A large frame change may be a vendor-app move, but also an IR switch, an exposure
            // change or a slow camera still turning after Peeper's own goto. Clear the preset
            // only where polling can find it again, and never while our own move settles.
            let recent_move = state
                .ptz_activity
                .get(&id)
                .is_some_and(|at| at.elapsed() < OWN_MOVE_WINDOW);
            if state.ptz_observing.contains(&id)
                && !recent_move
                && !state.pending_scheduled.contains_key(&id)
            {
                state.note_move(&id, None);
            }
            Vec::new()
        }
        Msg::Snapshot(id) => vec![Effect::Snapshot(id, state.snapshot_dir())],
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
                    path.map(|p| (BannerKind::Success, crate::i18n::recording_saved(&p)))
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
            state.sync.finished(result);
            refresh_key_view(&state.sync)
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
            if state.settings.mcp_control == on {
                return Vec::new();
            }
            state.settings.mcp_control = on;
            vec![Effect::SaveConfig]
        }
        Msg::SetMcpConfirmation(mode) => {
            if state.settings.mcp_confirmation == mode {
                return Vec::new();
            }
            state.settings.mcp_confirmation = mode;
            vec![Effect::SaveConfig]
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
                state.presets.insert(device, list);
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
            let mut fx = Vec::new();
            if save_config {
                fx.push(Effect::SaveConfig);
            }
            if live {
                fx.push(Effect::CapturePresetThumb { device, preset });
            }
            fx
        }
        Msg::DeletePreset { device, preset } => {
            if state.camera(&device).is_none() {
                return Vec::new();
            }
            vec![Effect::Ptz(device, PtzCmd::DeletePreset(preset))]
        }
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
                AreaMsg::Paint { .. } | AreaMsg::Fill(_) | AreaMsg::Save | AreaMsg::Close => true,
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
                if state.ptz_observing.contains(&due.device)
                    && state.observable_preset(&due.device, &PresetId::new(due.preset.to_string()))
                {
                    state.travelling.insert(due.device.clone());
                }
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
            state.travelling.remove(&device);
            *state.ptz_moves.entry(device).or_default() += 1;
            Vec::new()
        }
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
            match state.area_sync.due(&device, at) {
                crate::area_sync::Due::Wait(d) => vec![Effect::AreaSyncAfter(device, moves, d)],
                crate::area_sync::Due::Push(seq) => vec![Effect::AreaSyncPush(device, area, seq)],
            }
        }
        Msg::AreaSynced(device, seq, result) => {
            if !state.area_sync.done(&device, seq) || state.camera(&device).is_none() {
                return Vec::new();
            }
            match result {
                Ok(a) => {
                    let out = state.area.update(AreaMsg::Read(device, Ok(a)));
                    area_effects(state, out)
                }
                Err(camdeck_core::error::Error::NotSupported { .. }) => Vec::new(),
                Err(e) => {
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
                    Vec::new()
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
                None => "Cloud".to_owned(),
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

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use camdeck_config::model::DndSchedule;

    fn state_with(id: &DeviceId) -> AppState {
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            id.clone(),
            "Front",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        AppState::new(&dir, &cfg, Layout::default())
    }

    fn plain_state() -> AppState {
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        AppState::new(&dir, &Config::default(), Layout::default())
    }

    fn sync_account() -> Account {
        Account {
            email: "a@b.c".into(),
        }
    }

    /// Signed in, keys ready, first sync running.
    fn signed_in_state() -> AppState {
        let mut st = plain_state();
        update(
            &mut st,
            Msg::SyncRestored {
                available: true,
                account: Some(sync_account()),
            },
        );
        update(&mut st, Msg::SyncKeysReady(Ok(KeyOutcome::Ready)));
        st
    }

    #[test]
    fn the_app_start_asks_the_service_and_a_left_over_account_syncs_at_once() {
        let mut st = plain_state();
        assert!(matches!(
            update(&mut st, Msg::SyncStart).as_slice(),
            [Effect::SyncRestore]
        ));
        let fx = update(
            &mut st,
            Msg::SyncRestored {
                available: true,
                account: Some(sync_account()),
            },
        );
        assert!(
            matches!(fx.as_slice(), [Effect::SyncKeys(a)] if *a == sync_account()),
            "the keys come first"
        );
        assert_eq!(st.sync.status, crate::sync_flow::SyncStatus::Syncing);
        let fx = update(&mut st, Msg::SyncKeysReady(Ok(KeyOutcome::Ready)));
        assert!(matches!(
            fx.as_slice(),
            [Effect::SyncRun(a), Effect::SyncKeyView(b)] if *a == sync_account() && *b == sync_account()
        ));
    }

    #[test]
    fn a_build_without_sync_does_nothing_on_start() {
        let mut st = plain_state();
        let fx = update(
            &mut st,
            Msg::SyncRestored {
                available: false,
                account: None,
            },
        );
        assert!(fx.is_empty());
        assert!(!st.sync.available);
    }

    #[test]
    fn cloud_off_is_saved_and_turning_it_back_on_asks_the_service() {
        let mut st = plain_state();
        assert!(!st.settings.cloud_off);
        let fx = update(&mut st, Msg::SetCloudOff(true));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(st.settings.cloud_off);
        assert!(st.to_config().sync.cloud_off);
        assert!(
            update(&mut st, Msg::SetCloudOff(true)).is_empty(),
            "no change"
        );
        let fx = update(&mut st, Msg::SetCloudOff(false));
        assert!(matches!(
            fx.as_slice(),
            [Effect::SaveConfig, Effect::SyncRestore]
        ));
        assert!(!st.to_config().sync.cloud_off);
    }

    #[test]
    fn cloud_off_is_refused_while_signed_in() {
        let mut st = signed_in_state();
        assert!(update(&mut st, Msg::SetCloudOff(true)).is_empty());
        assert!(!st.settings.cloud_off);
    }

    #[test]
    fn with_cloud_off_nothing_asks_the_service() {
        let mut st = plain_state();
        update(&mut st, Msg::SetCloudOff(true));
        assert!(
            update(&mut st, Msg::SyncStart).is_empty(),
            "no session restore"
        );
        assert!(update(&mut st, Msg::SyncSignIn).is_empty(), "no sign-in");
        // Even a service that answers with an account does not sign anyone in.
        let fx = update(
            &mut st,
            Msg::SyncRestored {
                available: true,
                account: Some(sync_account()),
            },
        );
        assert!(fx.is_empty());
        assert!(st.sync.account.is_none());
        assert!(update(&mut st, Msg::SyncNow).is_empty());
    }

    #[test]
    fn signing_in_syncs_without_another_click() {
        let mut st = plain_state();
        update(
            &mut st,
            Msg::SyncRestored {
                available: true,
                account: None,
            },
        );
        let fx = update(&mut st, Msg::SyncSignIn);
        assert!(matches!(fx.as_slice(), [Effect::SyncSignIn]));
        assert_eq!(st.sync.status, crate::sync_flow::SyncStatus::SigningIn);
        assert!(matches!(
            update(&mut st, Msg::SyncCancelSignIn).as_slice(),
            [Effect::SyncCancelSignIn]
        ));
        assert_eq!(
            st.sync.status,
            crate::sync_flow::SyncStatus::SigningIn,
            "the running sign-in answers Cancelled by itself"
        );
        let preview = Preview {
            cameras: 2,
            accounts: 1,
            preferences: 6,
        };
        let fx = update(&mut st, Msg::SyncSignedIn(Ok((sync_account(), preview))));
        assert!(matches!(fx.as_slice(), [Effect::SyncKeys(_)]));
        assert_eq!(st.sync.preview, Some(preview));
        let fx = update(&mut st, Msg::SyncKeysReady(Ok(KeyOutcome::Ready)));
        assert!(matches!(
            fx.as_slice(),
            [Effect::SyncRun(_), Effect::SyncKeyView(_)]
        ));
        let fx = update(&mut st, Msg::SyncFinished(Ok(SyncReport::KeysOnly)));
        assert!(
            matches!(fx.as_slice(), [Effect::SyncKeyView(_)]),
            "the device list is refreshed after each sync"
        );
        assert!(matches!(
            st.sync.status,
            crate::sync_flow::SyncStatus::UpToDate(_)
        ));
    }

    #[test]
    fn a_second_sign_in_while_busy_or_signed_in_is_ignored() {
        let mut st = signed_in_state();
        assert!(update(&mut st, Msg::SyncSignIn).is_empty());
        assert!(
            update(&mut st, Msg::SyncCancelSignIn).is_empty(),
            "nothing to cancel once signed in"
        );
    }

    #[test]
    fn a_failed_sync_is_retried_with_sync_now_and_never_twice_at_once() {
        let mut st = signed_in_state();
        update(&mut st, Msg::SyncFinished(Err(SyncError::Network)));
        assert_eq!(
            st.sync.status,
            crate::sync_flow::SyncStatus::Failed(SyncError::Network)
        );
        assert!(matches!(
            update(&mut st, Msg::SyncNow).as_slice(),
            [Effect::SyncRun(_)]
        ));
        assert!(update(&mut st, Msg::SyncNow).is_empty(), "already syncing");
    }

    #[test]
    fn signing_out_forgets_the_account_and_a_late_result_is_dropped() {
        let mut st = signed_in_state();
        assert!(matches!(
            update(&mut st, Msg::SyncSignOut { forget_data: false }).as_slice(),
            [Effect::SyncSignOut { forget_data: false }]
        ));
        assert!(update(&mut st, Msg::SyncSignOut { forget_data: false }).is_empty());
        assert!(
            matches!(
                update(&mut st, Msg::SyncSignOut { forget_data: true }).as_slice(),
                [Effect::SyncForgetLocal]
            ),
            "signed out, forget only cleans up this PC"
        );
        update(&mut st, Msg::SyncFinished(Ok(SyncReport::KeysOnly)));
        assert_eq!(st.sync.status, crate::sync_flow::SyncStatus::SignedOut);
        assert!(update(&mut st, Msg::SyncNow).is_empty());
    }

    /// Signed in and stopped at the key step with `outcome`.
    fn keys_waiting(outcome: KeyOutcome) -> AppState {
        let mut st = plain_state();
        update(
            &mut st,
            Msg::SyncRestored {
                available: true,
                account: Some(sync_account()),
            },
        );
        assert!(update(&mut st, Msg::SyncKeysReady(Ok(outcome))).is_empty());
        st
    }

    #[test]
    fn the_first_sync_waits_until_the_recovery_code_is_saved() {
        use crate::sync_flow::RecoveryText;
        let mut st = keys_waiting(KeyOutcome::NewRecovery(RecoveryText::new("C".into())));
        assert!(update(&mut st, Msg::SyncNow).is_empty());
        assert!(matches!(
            update(&mut st, Msg::SyncRecoverySaved).as_slice(),
            [Effect::SyncRun(_)]
        ));
        assert_eq!(st.sync.keys, crate::sync_flow::KeyPhase::Ready);
    }

    #[test]
    fn checking_for_approval_runs_the_key_step_again() {
        let mut st = keys_waiting(KeyOutcome::AwaitingApproval {
            code: Some("A".into()),
            confirmed: false,
        });
        assert!(matches!(
            update(&mut st, Msg::SyncCheckApproval).as_slice(),
            [Effect::SyncKeys(_)]
        ));
    }

    #[test]
    fn confirming_the_codes_checks_for_the_approval_at_once() {
        let mut st = keys_waiting(KeyOutcome::AwaitingApproval {
            code: Some("A".into()),
            confirmed: false,
        });
        assert!(matches!(
            update(&mut st, Msg::SyncKeyAction(KeyAction::ConfirmPairing)).as_slice(),
            [Effect::SyncKeyAction(_, KeyAction::ConfirmPairing)]
        ));
        assert!(matches!(
            update(&mut st, Msg::SyncKeyDone(Ok(KeyDone::PairingConfirmed))).as_slice(),
            [Effect::SyncKeys(_)]
        ));
        assert_eq!(
            st.sync.keys,
            crate::sync_flow::KeyPhase::AwaitingApproval {
                code: Some("A".into()),
                confirmed: true
            }
        );
    }

    #[test]
    fn a_recovery_code_unlocks_then_syncs_and_lists_the_devices() {
        let mut st = keys_waiting(KeyOutcome::AwaitingApproval {
            code: Some("A".into()),
            confirmed: false,
        });
        let fx = update(
            &mut st,
            Msg::SyncKeyAction(KeyAction::Recover(SecretString::from("x".to_owned()))),
        );
        assert!(matches!(
            fx.as_slice(),
            [Effect::SyncKeyAction(a, KeyAction::Recover(_))] if *a == sync_account()
        ));
        assert!(
            update(&mut st, Msg::SyncKeyAction(KeyAction::RegenerateRecovery)).is_empty(),
            "one key action at a time"
        );
        let fx = update(&mut st, Msg::SyncKeyDone(Ok(KeyDone::Recovered)));
        assert!(matches!(
            fx.as_slice(),
            [Effect::SyncRun(_), Effect::SyncKeyView(_)]
        ));
    }

    #[test]
    fn a_device_action_refreshes_the_device_list() {
        let mut st = signed_in_state();
        update(&mut st, Msg::SyncKeyAction(KeyAction::Approve("d2".into())));
        assert!(matches!(
            update(&mut st, Msg::SyncKeyDone(Ok(KeyDone::Approved))).as_slice(),
            [Effect::SyncKeyView(_)]
        ));
        update(&mut st, Msg::SyncKeyAction(KeyAction::Remove("d1".into())));
        update(&mut st, Msg::SyncKeyDone(Err(SyncError::LastDevice)));
        assert_eq!(st.sync.key_error, Some(SyncError::LastDevice));
    }

    #[test]
    fn check_again_on_a_request_refetches_the_device_list() {
        let mut st = signed_in_state();
        assert!(matches!(
            update(&mut st, Msg::SyncRefreshDevices).as_slice(),
            [Effect::SyncKeyView(a)] if *a == sync_account()
        ));
    }

    #[test]
    fn no_key_action_runs_when_signed_out() {
        let mut st = plain_state();
        assert!(update(&mut st, Msg::SyncKeyAction(KeyAction::RegenerateRecovery)).is_empty());
        assert!(update(&mut st, Msg::SyncRecoverySaved).is_empty());
        assert!(update(&mut st, Msg::SyncCheckApproval).is_empty());
    }

    fn schedule_at_07(id: &DeviceId, st: &mut AppState) {
        use camdeck_config::model::{
            CameraPresetSchedule, PresetScheduleEntry, ScheduleTime, Weekday,
        };
        st.settings.preset_schedules.insert(
            id.as_str().to_owned(),
            CameraPresetSchedule {
                enabled: true,
                entries: vec![PresetScheduleEntry {
                    time: ScheduleTime::new(7, 0).unwrap(),
                    days: Weekday::ALL.to_vec(),
                    preset: 1,
                    enabled: true,
                }],
            },
        );
    }

    fn scheduled_gotos(fx: &[Effect]) -> usize {
        fx.iter()
            .filter(|e| matches!(e, Effect::ScheduledGotoPreset { .. }))
            .count()
    }

    fn failed(id: &DeviceId, preset: u16, hour: u8, at: u64) -> Msg {
        Msg::PresetScheduleFailed {
            device: id.clone(),
            preset,
            scheduled: camdeck_config::model::ScheduleTime::new(hour, 0).unwrap(),
            error: camdeck_core::error::Error::Offline { device: None },
            at: std::time::UNIX_EPOCH + std::time::Duration::from_secs(at),
        }
    }

    #[test]
    fn repeated_schedule_failures_coalesce_per_device_and_entry() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        // The same entry failing day after day keeps one notification, refreshed and unread.
        let _ = update(&mut st, failed(&id, 1, 7, 1_000));
        st.notifications.mark_all_read();
        let _ = update(&mut st, failed(&id, 1, 7, 90_000));
        let _ = update(&mut st, failed(&id, 1, 7, 180_000));
        assert_eq!(st.notifications.alarms.len(), 1);
        assert_eq!(
            st.notifications.alarms[0].at,
            std::time::UNIX_EPOCH + std::time::Duration::from_secs(180_000)
        );
        assert_eq!(st.notifications.unread, 1);
        // Another entry (different time or preset) is its own notification.
        let _ = update(&mut st, failed(&id, 1, 17, 180_100));
        let _ = update(&mut st, failed(&id, 2, 7, 180_200));
        assert_eq!(st.notifications.alarms.len(), 3);
        assert_eq!(st.notifications.unread, 3);
    }

    /// Regression: a "reached" that arrived after a manual move set the scheduled preset (and
    /// its detection area) although the camera had been moved away.
    #[test]
    fn a_late_scheduled_reached_does_not_undo_a_newer_manual_move() {
        use time::macros::datetime;
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        schedule_at_07(&id, &mut st);
        let p1 = PresetId::new("1");
        let _ = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-04 06:59:58 +07:00)),
        );
        let fx = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-04 07:00:05 +07:00)),
        );
        assert_eq!(scheduled_gotos(&fx), 1, "{fx:?}");
        update(
            &mut st,
            Msg::Ptz(
                id.clone(),
                PtzCmd::Move(PtzVelocity::clamped(0.5, 0.0, 0.0)),
            ),
        );
        update(&mut st, Msg::ScheduledPresetReached(id.clone(), p1.clone()));
        assert_eq!(st.active_preset.get(&id), None);
        assert_eq!(st.detect_view(&id).moves, 1, "the late reply is not a move");
        assert!(st.pending_scheduled.is_empty());

        // Without a move in between, the reply sets the preset.
        let _ = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-05 06:59:58 +07:00)),
        );
        let fx = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-05 07:00:05 +07:00)),
        );
        assert_eq!(scheduled_gotos(&fx), 1, "{fx:?}");
        update(&mut st, Msg::ScheduledPresetReached(id.clone(), p1.clone()));
        assert_eq!(st.active_preset.get(&id), Some(&p1));

        // A failure clears the record too.
        let _ = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-06 06:59:58 +07:00)),
        );
        update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-06 07:00:05 +07:00)),
        );
        assert_eq!(st.pending_scheduled.len(), 1);
        update(&mut st, failed(&id, 1, 7, 1_000));
        assert!(st.pending_scheduled.is_empty());
    }

    #[test]
    fn manual_ptz_defers_the_scheduled_goto_for_that_camera_only() {
        use time::macros::datetime;
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        schedule_at_07(&id, &mut st);

        let _ = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-04 06:59:50 +07:00)),
        );
        let manual = Msg::Ptz(
            id.clone(),
            PtzCmd::Move(PtzVelocity::clamped(0.5, 0.0, 0.0)),
        );
        assert!(matches!(
            update(&mut st, manual).as_slice(),
            [Effect::Ptz(..)]
        ));
        // 07:00 is crossed in the tick that saw the manual move: the manual choice wins.
        let fx = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-04 07:00:05 +07:00)),
        );
        assert_eq!(scheduled_gotos(&fx), 0, "{fx:?}");
        // Nothing moves the camera back later (the old 5 minute mark, or hours on).
        for at in [
            datetime!(2026-12-04 07:05:10 +07:00),
            datetime!(2026-12-04 13:00:00 +07:00),
        ] {
            let fx = update(&mut st, Msg::PresetScheduleTick(at));
            assert_eq!(scheduled_gotos(&fx), 0, "{at}: {fx:?}");
        }
        // The next day's 07:00 is the next transition and fires again.
        let _ = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-05 06:59:58 +07:00)),
        );
        let fx = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-05 07:00:03 +07:00)),
        );
        assert_eq!(scheduled_gotos(&fx), 1, "{fx:?}");
    }

    #[test]
    fn an_invalid_schedule_is_not_saved_and_keeps_the_dialog_open() {
        use camdeck_config::model::{PresetScheduleEntry, ScheduleTime, Weekday};
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        let _ = update(&mut st, Msg::OpenPresetSchedule(id.clone()));
        for bad in [0u16, 256] {
            let fx = update(
                &mut st,
                Msg::SavePresetSchedule {
                    device: id.clone(),
                    schedule: CameraPresetSchedule {
                        enabled: true,
                        entries: vec![PresetScheduleEntry {
                            time: ScheduleTime::new(7, 0).unwrap(),
                            days: vec![Weekday::Mon],
                            preset: bad,
                            enabled: true,
                        }],
                    },
                },
            );
            assert!(fx.is_empty(), "preset {bad}");
            assert!(st.settings.preset_schedules.is_empty());
            assert!(matches!(&st.dialogs.open, Some(Dialog::PresetSchedule(_))));
        }
    }

    #[test]
    fn saving_dedupes_days_and_saving_for_a_missing_camera_closes_the_dialog() {
        use camdeck_config::model::{PresetScheduleEntry, ScheduleTime, Weekday};
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        let schedule = CameraPresetSchedule {
            enabled: true,
            entries: vec![PresetScheduleEntry {
                time: ScheduleTime::new(7, 0).unwrap(),
                days: vec![Weekday::Wed, Weekday::Mon, Weekday::Wed],
                preset: 3,
                enabled: true,
            }],
        };
        let _ = update(&mut st, Msg::OpenPresetSchedule(id.clone()));
        let fx = update(
            &mut st,
            Msg::SavePresetSchedule {
                device: id.clone(),
                schedule: schedule.clone(),
            },
        );
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(st.dialogs.open.is_none());
        let saved = &st.settings.preset_schedules[id.as_str()];
        assert_eq!(saved.entries[0].days, vec![Weekday::Mon, Weekday::Wed]);

        let gone = DeviceId::lan("gone");
        st.dialogs.open = Some(Dialog::PresetSchedule(gone.clone()));
        let fx = update(
            &mut st,
            Msg::SavePresetSchedule {
                device: gone,
                schedule,
            },
        );
        assert!(fx.is_empty());
        assert!(st.dialogs.open.is_none());
    }

    #[test]
    fn saving_an_empty_schedule_keeps_a_switched_off_master_flag() {
        use camdeck_config::model::CameraPresetSchedule;
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        schedule_at_07(&id, &mut st);
        let save = |enabled| Msg::SavePresetSchedule {
            device: id.clone(),
            schedule: CameraPresetSchedule {
                enabled,
                entries: Vec::new(),
            },
        };
        let _ = update(&mut st, save(false));
        let kept = st.settings.preset_schedules.get(id.as_str());
        assert!(kept.is_some_and(|s| !s.enabled && s.entries.is_empty()));
        // Enabled and empty is the default state: nothing to remember.
        let _ = update(&mut st, save(true));
        assert!(!st.settings.preset_schedules.contains_key(id.as_str()));
    }

    /// A LAN camera and its EZVIZ cloud twin (serials link them), with presets loaded on LAN.
    fn linked_twins_state(lan_serial: &str, cloud_serial: &str) -> (AppState, DeviceId, DeviceId) {
        use crate::names::VendorInfo;
        let lan = DeviceId::lan("gate");
        let cloud = DeviceId::bridge("ezviz", "CLOUD1");
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let mut cfg = Config::default();
        for (id, provider) in [
            (&lan, ProviderId::lan()),
            (&cloud, ProviderId::bridge("ezviz")),
        ] {
            cfg.camera.push(CameraConfig::new(
                id.clone(),
                "Gate",
                provider,
                PresetKey::new("generic"),
                "192.0.2.10",
            ));
        }
        let mut st = AppState::new(&dir, &cfg, Layout::default());
        for (id, serial) in [(&lan, lan_serial), (&cloud, cloud_serial)] {
            st.names.insert(
                id.clone(),
                VendorInfo {
                    serial: Some(serial.to_owned()),
                    ..VendorInfo::default()
                },
            );
        }
        st.presets.insert(
            lan.clone(),
            vec![Preset {
                id: PresetId::new("1"),
                name: "Gate".into(),
                position: None,
            }],
        );
        (st, lan, cloud)
    }

    #[test]
    fn schedule_saved_on_cloud_twin_follows_the_canonical_lan_camera_without_duplicates() {
        let (mut st, lan, cloud) = linked_twins_state("CS-H8c-R100-AB12CD34", "ab12cd34");
        schedule_at_07(&cloud, &mut st);
        // The editor for the LAN camera sees the schedule saved earlier on the cloud twin.
        assert_eq!(st.preset_schedule_for(&lan).entries.len(), 1);
        // The ticker runs it once, keyed by the canonical (preset-holding LAN) camera.
        let effective = st.effective_preset_schedules();
        assert_eq!(
            effective.keys().cloned().collect::<Vec<_>>(),
            vec![lan.as_str().to_owned()]
        );
        // Both twins holding a schedule still yield one schedule per physical camera.
        schedule_at_07(&lan, &mut st);
        assert_eq!(st.effective_preset_schedules().len(), 1);
        // Saving on the canonical id migrates: the stale twin entry is removed.
        let schedule = st.preset_schedule_for(&lan);
        let _ = update(
            &mut st,
            Msg::SavePresetSchedule {
                device: lan.clone(),
                schedule,
            },
        );
        assert!(st.settings.preset_schedules.contains_key(lan.as_str()));
        assert!(!st.settings.preset_schedules.contains_key(cloud.as_str()));
    }

    #[test]
    fn twins_with_different_schedules_merge_instead_of_losing_one_on_save() {
        let (mut st, lan, cloud) = linked_twins_state("CS-H8c-R100-AB12CD34", "ab12cd34");
        schedule_at_07(&lan, &mut st);
        schedule_at_07(&cloud, &mut st);
        // The cloud twin's copy differs: it also holds an 18:00 row for preset 2.
        {
            use camdeck_config::model::ScheduleTime;
            let cloud_sched = st
                .settings
                .preset_schedules
                .get_mut(cloud.as_str())
                .unwrap();
            let mut evening = cloud_sched.entries[0].clone();
            evening.time = ScheduleTime::new(18, 0).unwrap();
            evening.preset = 2;
            cloud_sched.entries.push(evening);
        }
        let merged = st.preset_schedule_for(&cloud);
        assert_eq!(
            merged.entries.len(),
            2,
            "identical rows dedupe, distinct rows are kept"
        );
        assert_eq!(
            merged.entries[0].preset, 1,
            "the canonical camera's rows come first"
        );
        assert_eq!(merged.entries[1].preset, 2);
        assert_eq!(st.effective_preset_schedules()[lan.as_str()], merged);
        // Saving what the editor shows keeps every row before the twin entry is removed.
        let _ = update(
            &mut st,
            Msg::SavePresetSchedule {
                device: lan.clone(),
                schedule: merged.clone(),
            },
        );
        assert_eq!(st.settings.preset_schedules[lan.as_str()], merged);
        assert!(!st.settings.preset_schedules.contains_key(cloud.as_str()));
    }

    #[test]
    fn saving_from_a_stale_twin_id_writes_the_canonical_camera_and_clears_every_twin() {
        // The LAN camera has loaded presets, so it is canonical; the dialog still submits the
        // cloud twin's id (a dirty editor keeps the id it opened with).
        let (mut st, lan, cloud) = linked_twins_state("CS-H8c-R100-AB12CD34", "ab12cd34");
        schedule_at_07(&lan, &mut st);
        schedule_at_07(&cloud, &mut st);
        let mut edited = st.preset_schedule_for(&cloud);
        edited.entries[0].preset = 3;
        let _ = update(
            &mut st,
            Msg::SavePresetSchedule {
                device: cloud.clone(),
                schedule: edited.clone(),
            },
        );
        assert_eq!(
            st.settings.preset_schedules.get(lan.as_str()),
            Some(&edited),
            "the save lands on the canonical camera"
        );
        assert!(
            !st.settings.preset_schedules.contains_key(cloud.as_str()),
            "the stale twin's copy is removed"
        );
        assert_eq!(st.effective_preset_schedules()[lan.as_str()], edited);
    }

    #[test]
    fn a_switched_off_canonical_schedule_does_not_switch_off_an_enabled_twin_when_merged() {
        let (mut st, lan, cloud) = linked_twins_state("CS-H8c-R100-AB12CD34", "ab12cd34");
        schedule_at_07(&lan, &mut st);
        schedule_at_07(&cloud, &mut st);
        st.settings
            .preset_schedules
            .get_mut(lan.as_str())
            .unwrap()
            .enabled = false;
        {
            use camdeck_config::model::ScheduleTime;
            let cloud_sched = st
                .settings
                .preset_schedules
                .get_mut(cloud.as_str())
                .unwrap();
            cloud_sched.entries[0].time = ScheduleTime::new(18, 0).unwrap();
            cloud_sched.entries[0].preset = 2;
        }
        let merged = st.preset_schedule_for(&lan);
        assert!(merged.enabled, "an enabled twin keeps the merged master on");
        assert_eq!(merged.entries.len(), 2);
        assert!(
            !merged.entries[0].enabled,
            "the switched-off canonical row stays off"
        );
        assert!(
            merged.entries[1].enabled && merged.entries[1].preset == 2,
            "the enabled twin's row still runs"
        );
        assert!(st.has_enabled_preset_schedule());
        // Both switched off: the merge stays off as a whole and keeps the rows as they were.
        st.settings
            .preset_schedules
            .get_mut(cloud.as_str())
            .unwrap()
            .enabled = false;
        let off = st.preset_schedule_for(&lan);
        assert!(!off.enabled);
        assert!(off.entries.iter().all(|e| e.enabled));
    }

    #[test]
    fn blank_serials_never_link_cameras_for_schedules() {
        let (mut st, lan, cloud) = linked_twins_state("  ", "");
        assert!(st.linked_twins(&lan).is_empty());
        schedule_at_07(&cloud, &mut st);
        assert!(st.preset_schedule_for(&lan).entries.is_empty());
        assert_eq!(
            st.effective_preset_schedules()
                .keys()
                .cloned()
                .collect::<Vec<_>>(),
            vec![cloud.as_str().to_owned()]
        );
    }

    #[test]
    fn has_enabled_preset_schedule_needs_the_master_switch_and_an_enabled_row() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        assert!(!st.has_enabled_preset_schedule());
        schedule_at_07(&id, &mut st);
        assert!(st.has_enabled_preset_schedule());
        let sched = st.settings.preset_schedules.get_mut(id.as_str()).unwrap();
        sched.entries[0].enabled = false;
        assert!(!st.has_enabled_preset_schedule(), "row off");
        let sched = st.settings.preset_schedules.get_mut(id.as_str()).unwrap();
        sched.entries[0].enabled = true;
        sched.enabled = false;
        assert!(!st.has_enabled_preset_schedule(), "master switch off");
    }

    #[test]
    fn enabling_the_first_schedule_after_an_idle_period_only_anchors_the_next_tick() {
        use time::macros::datetime;
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        // The ticker ran at 06:00, then idled (no schedule) until the user saved one at 07:01.
        let _ = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-04 06:00:00 +07:00)),
        );
        let mut schedule = CameraPresetSchedule::default();
        schedule_at_07(&id, &mut st);
        schedule.entries = st
            .settings
            .preset_schedules
            .remove(id.as_str())
            .unwrap()
            .entries;
        let _ = update(
            &mut st,
            Msg::SavePresetSchedule {
                device: id.clone(),
                schedule,
            },
        );
        assert!(st.has_enabled_preset_schedule());
        // The 07:00 boundary lies before the first tick after the save: it is not replayed.
        let fx = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-04 07:01:05 +07:00)),
        );
        assert_eq!(scheduled_gotos(&fx), 0, "{fx:?}");
        let fx = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-05 07:00:03 +07:00)),
        );
        assert_eq!(scheduled_gotos(&fx), 1, "{fx:?}");
    }

    #[test]
    fn resuming_from_sleep_never_replays_a_stale_scheduled_goto() {
        use time::macros::datetime;
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        schedule_at_07(&id, &mut st);

        let _ = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-04 06:55:00 +07:00)),
        );
        // The machine slept through 07:00 and wakes at 08:00: the resume message must not make
        // the next tick burst the missed move (the scheduler's last tick stays the 06:55 anchor).
        let fx = update(&mut st, Msg::Resumed);
        assert!(matches!(fx.as_slice(), [Effect::ResumeAll]));
        let fx = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-04 08:00:00 +07:00)),
        );
        assert_eq!(scheduled_gotos(&fx), 0, "{fx:?}");
        // The next day's boundary still fires normally.
        let _ = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-05 06:59:55 +07:00)),
        );
        let fx = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-05 07:00:05 +07:00)),
        );
        assert_eq!(scheduled_gotos(&fx), 1, "{fx:?}");
    }

    #[test]
    fn a_stop_does_not_count_as_manual_ptz() {
        use time::macros::datetime;
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        schedule_at_07(&id, &mut st);

        let _ = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-04 06:59:50 +07:00)),
        );
        let _ = update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Stop));
        let fx = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-04 07:00:05 +07:00)),
        );
        assert_eq!(scheduled_gotos(&fx), 1, "{fx:?}");
    }

    #[test]
    fn gamepad_settings_save_and_survive_a_reload() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        let mut cfg = st.settings.gamepad.clone();
        cfg.deadzone = 0.3;
        cfg.bindings.insert("snapshot".into(), "south".into());
        let fx = update(&mut st, Msg::SetGamepadConfig(cfg.clone()));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(update(&mut st, Msg::SetGamepadConfig(cfg.clone())).is_empty());
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let reloaded = AppState::new(&dir, &st.to_config(), Layout::default());
        assert_eq!(reloaded.settings.gamepad, cfg);
    }

    #[test]
    fn shortcut_overrides_save_and_survive_a_reload() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        let mut cfg = st.settings.shortcuts.clone();
        cfg.bindings
            .insert("camera.snapshot".into(), vec!["Ctrl+S".into()]);
        let fx = update(&mut st, Msg::SetShortcuts(cfg.clone()));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(update(&mut st, Msg::SetShortcuts(cfg.clone())).is_empty());
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let reloaded = AppState::new(&dir, &st.to_config(), Layout::default());
        assert_eq!(reloaded.settings.shortcuts, cfg);
    }

    #[test]
    fn detection_settings_save_and_survive_a_reload() {
        use camdeck_config::model::DetectMode;
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        assert!(!st.settings.detection.enabled);
        let cam = CameraDetection {
            mode: DetectMode::Objects,
            vehicle: false,
            ..CameraDetection::default()
        };
        let fx = update(&mut st, Msg::SetCameraDetection(id.clone(), cam));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(update(&mut st, Msg::SetCameraDetection(id.clone(), cam)).is_empty());
        // A batch saves once, and not at all when nothing differs.
        let other = CameraDetection {
            mode: DetectMode::Motion,
            ..CameraDetection::default()
        };
        let batch = vec![(id.clone(), cam), (DeviceId::lan("b"), other)];
        let fx = update(&mut st, Msg::SetCamerasDetection(batch.clone()));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(update(&mut st, Msg::SetCamerasDetection(batch)).is_empty());
        st.settings
            .detection
            .set_camera(&DeviceId::lan("b"), CameraDetection::default());
        // The global section does not carry the per-camera map; it must not wipe it.
        let global = DetectionConfig {
            enabled: true,
            motion_sensitivity: 0.8,
            ..DetectionConfig::default()
        };
        let fx = update(&mut st, Msg::SetDetectionConfig(global.clone()));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(update(&mut st, Msg::SetDetectionConfig(global)).is_empty());
        assert_eq!(st.settings.detection.camera(&id), cam);
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let reloaded = AppState::new(&dir, &st.to_config(), Layout::default());
        assert_eq!(reloaded.settings.detection, st.settings.detection);
        assert!(reloaded.settings.detection.enabled);
        assert_eq!(
            reloaded.settings.detection.camera(&id).mode,
            DetectMode::Objects
        );
    }

    #[test]
    fn only_one_tile_plays_audio_at_a_time() {
        let a = DeviceId::lan("a");
        let b = DeviceId::lan("b");
        let mut st = state_with(&a);
        st.cameras.push(CameraView {
            id: b.clone(),
            ..st.cameras[0].clone()
        });
        assert_eq!(st.audio.on, None, "every tile starts muted");

        assert!(update(&mut st, Msg::ToggleAudio(a.clone())).is_empty());
        assert!(st.audio.plays(&a));
        // Unmuting another tile mutes the first.
        update(&mut st, Msg::ToggleAudio(b.clone()));
        assert!(st.audio.plays(&b) && !st.audio.plays(&a));
        // Toggling the playing tile mutes it.
        update(&mut st, Msg::ToggleAudio(b.clone()));
        assert_eq!(st.audio.on, None);
        // Unknown tiles are ignored.
        update(&mut st, Msg::ToggleAudio(DeviceId::lan("missing")));
        assert_eq!(st.audio.on, None);
    }

    #[test]
    fn hidden_removed_or_playback_mutes_the_playing_tile() {
        let a = DeviceId::lan("a");
        let b = DeviceId::lan("b");
        let mut st = state_with(&a);

        update(&mut st, Msg::ToggleAudio(a.clone()));
        // Another tile hiding changes nothing.
        update(&mut st, Msg::StopAudio(b));
        assert!(st.audio.plays(&a));
        update(&mut st, Msg::StopAudio(a.clone()));
        assert_eq!(st.audio.on, None, "a hidden tile stays muted");

        update(&mut st, Msg::ToggleAudio(a.clone()));
        update(
            &mut st,
            Msg::OpenPlayback {
                device: a.clone(),
                day: (2026, 11, 24),
                day_start_unix: 1_700_000_000,
            },
        );
        assert_eq!(st.audio.on, None, "playback hides the live tiles");

        update(&mut st, Msg::ToggleAudio(a.clone()));
        update(&mut st, Msg::SetVolume(a.clone(), 0.4));
        update(&mut st, Msg::RemoveCamera(a.clone()));
        assert_eq!(st.audio.on, None);
        assert_eq!(st.audio.volume(&a), 1.0, "volume is forgotten too");
    }

    #[test]
    fn talk_hold_starts_stops_and_reports_failures() {
        use crate::talk::{TalkFailure, TalkUpdate};
        let a = DeviceId::lan("a");
        let mut st = state_with(&a);
        assert!(update(&mut st, Msg::TalkHold(Some(DeviceId::lan("missing")))).is_empty());
        let fx = update(&mut st, Msg::TalkHold(Some(a.clone())));
        assert!(matches!(&fx[..], [Effect::StartTalk(id, 1)] if *id == a));
        let fx = update(&mut st, Msg::TalkHold(None));
        assert!(matches!(&fx[..], [Effect::StopTalk(id)] if *id == a));

        update(&mut st, Msg::TalkHold(Some(a.clone())));
        update(
            &mut st,
            Msg::TalkUpdate(a.clone(), 2, TalkUpdate::Failed(TalkFailure::MicMissing)),
        );
        assert!(!st.talk.is_on(&a));
        assert!(
            st.banners
                .iter()
                .any(|b| b.kind == BannerKind::Error && b.text.contains("micro"))
        );
        let fx = update(&mut st, Msg::TalkHold(None));
        assert!(fx.is_empty(), "a failed talk has nothing to stop");
        let fx = update(&mut st, Msg::TalkHold(Some(a.clone())));
        assert!(fx.is_empty(), "a press right after a failure waits");

        let mut st = state_with(&a);
        update(&mut st, Msg::TalkHold(Some(a.clone())));
        update(&mut st, Msg::RemoveCamera(a.clone()));
        assert!(!st.talk.is_on(&a), "the tile teardown ends the talk");
    }

    #[test]
    fn volume_is_per_tile_and_clamped() {
        let a = DeviceId::lan("a");
        let mut st = state_with(&a);
        assert_eq!(st.audio.volume(&a), 1.0);
        update(&mut st, Msg::SetVolume(a.clone(), 0.25));
        assert_eq!(st.audio.volume(&a), 0.25);
        update(&mut st, Msg::SetVolume(a.clone(), 3.0));
        assert_eq!(st.audio.volume(&a), 1.0);
        update(&mut st, Msg::SetVolume(a.clone(), f32::NAN));
        assert_eq!(st.audio.volume(&a), 1.0);
        update(&mut st, Msg::SetVolume(DeviceId::lan("missing"), 0.1));
        assert_eq!(st.audio.volume(&DeviceId::lan("missing")), 1.0);
    }

    #[test]
    fn playback_open_load_play_and_close() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);

        // Unknown camera is ignored.
        assert!(
            update(
                &mut st,
                Msg::OpenPlayback {
                    device: DeviceId::lan("missing"),
                    day: (2026, 11, 24),
                    day_start_unix: 1_700_000_000,
                }
            )
            .is_empty()
        );
        assert!(st.playback.is_none());

        // Open starts loading and requests list for 24h window.
        let fx = update(
            &mut st,
            Msg::OpenPlayback {
                device: id.clone(),
                day: (2026, 11, 24),
                day_start_unix: 1_700_000_000,
            },
        );
        assert!(matches!(
            fx.as_slice(),
            [
                Effect::PlaybackStop,
                Effect::PlaybackList {
                    device,
                    from_unix: 1_700_000_000,
                    to_unix: 1_700_086_400,
                    request_id: 1
                },
                Effect::DayEventsFetch {
                    day_start_unix: 1_700_000_000,
                    ..
                }
            ] if device == &id
        ));
        assert_eq!(
            st.playback.as_ref().unwrap().status,
            PlaybackStatus::Loading
        );

        // Stale reply is ignored.
        update(
            &mut st,
            Msg::PlaybackSegmentsLoaded {
                request_id: 99,
                result: Ok(vec![(1_700_001_000, 1_700_002_000)]),
            },
        );
        assert_eq!(
            st.playback.as_ref().unwrap().status,
            PlaybackStatus::Loading
        );

        // Matching reply sorts segments and marks Ready.
        update(
            &mut st,
            Msg::PlaybackSegmentsLoaded {
                request_id: 1,
                result: Ok(vec![
                    (1_700_003_000, 1_700_004_000),
                    (1_700_001_000, 1_700_002_000),
                ]),
            },
        );
        let pb = st.playback.as_ref().unwrap();
        assert_eq!(pb.status, PlaybackStatus::Ready);
        assert_eq!(
            pb.segments,
            vec![
                (1_700_001_000, 1_700_002_000),
                (1_700_003_000, 1_700_004_000)
            ]
        );

        // Invalid range is ignored.
        assert!(
            update(
                &mut st,
                Msg::PlaybackPlay {
                    from_unix: 100,
                    to_unix: 100
                }
            )
            .is_empty()
        );

        // Valid range opens playback.
        let fx = update(
            &mut st,
            Msg::PlaybackPlay {
                from_unix: 1_700_001_000,
                to_unix: 1_700_002_000,
            },
        );
        assert!(matches!(
            fx.as_slice(),
            [Effect::PlaybackOpen {
                device,
                from_unix: 1_700_001_000,
                to_unix: 1_700_002_000
            }] if device == &id
        ));
        assert_eq!(
            st.playback.as_ref().unwrap().playing,
            Some((1_700_001_000, 1_700_002_000))
        );

        // Retry while playing retries the stream.
        let fx = update(&mut st, Msg::PlaybackRetry);
        assert!(matches!(fx.as_slice(), [Effect::PlaybackRetry]));

        // Selecting another day stops playback and bumps request_id.
        let fx = update(
            &mut st,
            Msg::PlaybackSelectDay {
                day: (2026, 11, 23),
                day_start_unix: 1_699_913_600,
            },
        );
        assert!(matches!(
            fx.as_slice(),
            [
                Effect::PlaybackStop,
                Effect::PlaybackList {
                    request_id: 2,
                    from_unix: 1_699_913_600,
                    to_unix: 1_700_000_000,
                    ..
                },
                Effect::DayEventsFetch {
                    day_start_unix: 1_699_913_600,
                    ..
                }
            ]
        ));
        assert!(st.playback.as_ref().unwrap().playing.is_none());
        assert!(st.playback.as_ref().unwrap().segments.is_empty());

        // List failure then retry re-lists.
        update(
            &mut st,
            Msg::PlaybackSegmentsLoaded {
                request_id: 2,
                result: Err(PlaybackListError::Message("boom".into())),
            },
        );
        assert_eq!(
            st.playback.as_ref().unwrap().status,
            PlaybackStatus::Failed("boom".into())
        );
        let fx = update(&mut st, Msg::PlaybackRetry);
        assert!(matches!(
            fx.as_slice(),
            [Effect::PlaybackList { request_id: 3, .. }]
        ));

        // Unsupported reply.
        update(
            &mut st,
            Msg::PlaybackSegmentsLoaded {
                request_id: 3,
                result: Err(PlaybackListError::Unsupported),
            },
        );
        assert_eq!(
            st.playback.as_ref().unwrap().status,
            PlaybackStatus::Unsupported
        );

        // Close stops playback once.
        let fx = update(&mut st, Msg::ClosePlayback);
        assert!(matches!(fx.as_slice(), [Effect::PlaybackStop]));
        assert!(st.playback.is_none());
        assert!(update(&mut st, Msg::ClosePlayback).is_empty());
    }

    fn open_day(st: &mut AppState, id: &DeviceId, day_start_unix: i64) -> Vec<Effect> {
        update(
            st,
            Msg::OpenPlayback {
                device: id.clone(),
                day: (2026, 11, 24),
                day_start_unix,
            },
        )
    }

    fn fetches(fx: &[Effect]) -> usize {
        fx.iter()
            .filter(|e| matches!(e, Effect::DayEventsFetch { .. }))
            .count()
    }

    #[test]
    fn opening_playback_fetches_the_day_once_and_a_reply_fills_the_cache() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        let day = 1_700_000_000;
        let fx = open_day(&mut st, &id, day);
        assert_eq!(fetches(&fx), 1);
        assert_eq!(
            st.day_events.load(&id, day),
            crate::day_events::Load::Loading
        );

        // Day change and back while the first fetch runs: no second request for that key.
        let fx = open_day(&mut st, &id, day);
        assert_eq!(fetches(&fx), 0, "one fetch per open, never a loop");

        update(
            &mut st,
            Msg::DayEventsLoaded {
                device: id.clone(),
                day_start_unix: day,
                day_end_unix: day + 86_400,
                fetched_unix: day + 100,
                events: Some(vec![(day + 50, EventKind::Person)]),
            },
        );
        assert_eq!(st.day_events.get(&id, day), [(day + 50, EventKind::Person)]);
    }

    #[test]
    fn a_past_day_is_cached_and_not_fetched_again_but_a_new_day_is() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        let day = 1_700_000_000; // long past: "now" is after it ended
        open_day(&mut st, &id, day);
        update(
            &mut st,
            Msg::DayEventsLoaded {
                device: id.clone(),
                day_start_unix: day,
                day_end_unix: day + 86_400,
                fetched_unix: unix_now(),
                events: Some(Vec::new()),
            },
        );
        assert_eq!(fetches(&open_day(&mut st, &id, day)), 0, "cached");
        let fx = update(
            &mut st,
            Msg::PlaybackSelectDay {
                day: (2026, 11, 23),
                day_start_unix: day - 86_400,
            },
        );
        assert_eq!(fetches(&fx), 1, "another day is another key");
    }

    #[test]
    fn a_failed_fetch_leaves_the_history_alone_and_shows_nothing_to_the_user() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        let day = 1_700_000_000;
        open_day(&mut st, &id, day);
        let banners = st.banners.len();
        let fx = update(
            &mut st,
            Msg::DayEventsLoaded {
                device: id.clone(),
                day_start_unix: day,
                day_end_unix: day + 86_400,
                fetched_unix: unix_now(),
                events: None,
            },
        );
        assert!(fx.is_empty());
        assert_eq!(st.banners.len(), banners, "no popup, no banner");
        assert!(st.day_events.get(&id, day).is_empty());
        assert_eq!(st.day_events.load(&id, day), crate::day_events::Load::Idle);
        // The next open tries again.
        assert_eq!(fetches(&open_day(&mut st, &id, day)), 1);
    }

    #[test]
    fn eco_with_the_window_away_never_fetches_and_the_return_fetches_once() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        st.settings.eco = true;
        update(&mut st, Msg::WindowAway(true));
        let day = 1_700_000_000;
        let fx = open_day(&mut st, &id, day);
        assert_eq!(fetches(&fx), 0, "away under Eco: nothing is fetched");
        assert_eq!(st.day_events.load(&id, day), crate::day_events::Load::Idle);

        // Still away: still nothing.
        assert!(update(&mut st, Msg::WindowAway(true)).is_empty());
        // Back: the held-back fetch goes out, exactly once.
        let fx = update(&mut st, Msg::WindowAway(false));
        assert_eq!(fetches(&fx), 1);
        assert!(update(&mut st, Msg::WindowAway(true)).is_empty());
        assert!(update(&mut st, Msg::WindowAway(false)).is_empty());
    }

    #[test]
    fn without_eco_an_away_window_still_fetches() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        st.settings.eco = false;
        update(&mut st, Msg::WindowAway(true));
        assert_eq!(fetches(&open_day(&mut st, &id, 1_700_000_000)), 1);
    }

    #[test]
    fn closing_playback_drops_a_held_back_fetch() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        st.settings.eco = true;
        update(&mut st, Msg::WindowAway(true));
        open_day(&mut st, &id, 1_700_000_000);
        update(&mut st, Msg::ClosePlayback);
        let fx = update(&mut st, Msg::WindowAway(false));
        assert_eq!(fetches(&fx), 0, "the panel is closed: nothing to fill");
    }

    #[test]
    fn turning_eco_off_sends_the_held_back_fetch_right_away() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        st.settings.eco = true;
        update(&mut st, Msg::WindowAway(true));
        open_day(&mut st, &id, 1_700_000_000);
        let fx = update(&mut st, Msg::SetEco(false));
        assert_eq!(
            fetches(&fx),
            1,
            "the gate is gone, the window need not return"
        );
        assert!(
            update(&mut st, Msg::WindowAway(false)).is_empty(),
            "and only once"
        );

        // Nothing parked: switching Eco off fetches nothing.
        let mut st = state_with(&id);
        st.settings.eco = true;
        open_day(&mut st, &id, 1_700_000_000);
        assert_eq!(fetches(&update(&mut st, Msg::SetEco(false))), 0);
    }

    #[test]
    fn removing_a_camera_forgets_its_day_lists_and_a_parked_fetch() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        let day = 1_700_000_000;
        open_day(&mut st, &id, day);
        update(
            &mut st,
            Msg::DayEventsLoaded {
                device: id.clone(),
                day_start_unix: day,
                day_end_unix: day + 86_400,
                fetched_unix: unix_now(),
                events: Some(vec![(day + 5, EventKind::Motion)]),
            },
        );
        assert!(!st.day_events.get(&id, day).is_empty());
        update(&mut st, Msg::RemoveCamera(id.clone()));
        assert!(st.day_events.get(&id, day).is_empty(), "no leak");
        assert_eq!(st.day_events.load(&id, day), crate::day_events::Load::Idle);

        // A late reply for the removed camera is not cached again.
        update(
            &mut st,
            Msg::DayEventsLoaded {
                device: id.clone(),
                day_start_unix: day,
                day_end_unix: day + 86_400,
                fetched_unix: unix_now(),
                events: Some(vec![(day + 5, EventKind::Motion)]),
            },
        );
        assert!(st.day_events.get(&id, day).is_empty());

        // A fetch parked by Eco does not outlive the playback the removal closed.
        let mut st = state_with(&id);
        st.settings.eco = true;
        update(&mut st, Msg::WindowAway(true));
        open_day(&mut st, &id, day);
        update(&mut st, Msg::RemoveCamera(id.clone()));
        assert!(!st.day_events.take_deferred());
    }

    #[test]
    fn a_group_name_is_trimmed_folded_and_capped_and_blank_means_none() {
        assert_eq!(clean_group("  Trong   nhà 	"), Some("Trong nhà".into()));
        assert_eq!(clean_group(" 	 "), None);
        assert_eq!(clean_group(""), None);
        let long = "x".repeat(GROUP_MAX_CHARS + 5);
        assert_eq!(clean_group(&long).unwrap().chars().count(), GROUP_MAX_CHARS);
    }

    #[test]
    fn set_camera_group_saves_survives_edit_and_is_dropped_with_the_camera() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        assert_eq!(st.group(&id), None);

        let fx = update(
            &mut st,
            Msg::SetCameraGroup(id.clone(), " Ngoài trời ".into()),
        );
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(st.group(&id), Some("Ngoài trời"));
        // The same group again changes nothing and saves nothing.
        assert!(
            update(
                &mut st,
                Msg::SetCameraGroup(id.clone(), "Ngoài trời".into())
            )
            .is_empty()
        );
        // An unknown camera is ignored.
        assert!(
            update(
                &mut st,
                Msg::SetCameraGroup(DeviceId::lan("zz"), "X".into())
            )
            .is_empty()
        );

        // Saved with the camera, and read back.
        let cfg = st.to_config();
        assert_eq!(cfg.camera[0].group, "Ngoài trời");
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let back = AppState::new(&dir, &cfg, Layout::default());
        assert_eq!(back.group(&id), Some("Ngoài trời"));

        // Editing the connection (the form has no group) keeps the group.
        let mut edited = CameraConfig::from(st.camera(&id).unwrap());
        edited.host = "192.0.2.11".into();
        update(&mut st, Msg::EditCamera(edited));
        assert_eq!(st.group(&id), Some("Ngoài trời"));

        // A blank name takes the camera out of its group.
        let fx = update(&mut st, Msg::SetCameraGroup(id.clone(), "  ".into()));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(st.group(&id), None);
        assert_eq!(st.to_config().camera[0].group, "");

        update(&mut st, Msg::SetCameraGroup(id.clone(), "Sân".into()));
        update(&mut st, Msg::RemoveCamera(id.clone()));
        assert!(st.groups.is_empty());
    }

    #[test]
    fn group_names_lists_each_group_once_in_order() {
        let (a, b, c) = (DeviceId::lan("a"), DeviceId::lan("b"), DeviceId::lan("c"));
        let mut st = state_with(&a);
        for id in [&b, &c] {
            st.cameras.push(st.cameras[0].clone());
            st.cameras.last_mut().unwrap().id = id.clone();
        }
        update(&mut st, Msg::SetCameraGroup(a, "Trong nhà".into()));
        update(&mut st, Msg::SetCameraGroup(b, "Ngoài trời".into()));
        // Another case of a group in use joins that group, spelt as it already is.
        update(&mut st, Msg::SetCameraGroup(c.clone(), "trong NHÀ".into()));
        assert_eq!(st.group(&c), Some("Trong nhà"));
        assert_eq!(
            st.group_names(),
            vec!["Ngoài trời".to_owned(), "Trong nhà".to_owned()]
        );
    }

    #[test]
    fn groups_differing_only_in_case_join_on_load_spelt_as_first_seen() {
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let mut cfg = Config::default();
        for (i, group) in ["Trong nh\u{e0}", "trong NH\u{c0}", "Garden", "garden"]
            .into_iter()
            .enumerate()
        {
            let mut cam = CameraConfig::new(
                DeviceId::lan(&format!("c{i}")),
                "Cam",
                ProviderId::lan(),
                PresetKey::new("generic"),
                "192.0.2.10",
            );
            cam.group = group.into();
            cfg.camera.push(cam);
        }
        let st = AppState::new(&dir, &cfg, Layout::default());
        assert_eq!(st.group(&DeviceId::lan("c1")), Some("Trong nh\u{e0}"));
        assert_eq!(st.group(&DeviceId::lan("c3")), Some("Garden"));
        assert_eq!(
            st.group_names(),
            vec!["Garden".to_owned(), "Trong nh\u{e0}".to_owned()]
        );
    }

    #[test]
    fn the_group_dialog_opens_for_a_known_camera_and_closes_on_save_or_removal() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        update(&mut st, Msg::OpenCameraGroup(DeviceId::lan("zz")));
        assert_eq!(st.dialogs.open, None);

        update(&mut st, Msg::OpenCameraGroup(id.clone()));
        assert_eq!(st.dialogs.open, Some(Dialog::CameraGroup(id.clone())));
        // Saving the same (empty) group still closes the dialog, with nothing to save.
        assert!(update(&mut st, Msg::SetCameraGroup(id.clone(), String::new())).is_empty());
        assert_eq!(st.dialogs.open, None);

        update(&mut st, Msg::OpenCameraGroup(id.clone()));
        update(&mut st, Msg::RemoveCamera(id));
        assert_eq!(st.dialogs.open, None);
    }

    #[test]
    fn remove_camera_closes_its_playback_and_verify_code_dialog() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        update(
            &mut st,
            Msg::OpenPlayback {
                device: id.clone(),
                day: (2026, 11, 24),
                day_start_unix: 1_700_000_000,
            },
        );
        let fx = update(&mut st, Msg::RemoveCamera(id.clone()));
        assert!(st.playback.is_none());
        assert!(fx.iter().any(|e| matches!(e, Effect::PlaybackStop)));

        update(&mut st, Msg::OpenVerifyCode(id.clone()));
        assert_eq!(st.dialogs.open, Some(Dialog::VerifyCode(id.clone())));
        let fx = update(
            &mut st,
            Msg::SubmitVerificationCode(id.clone(), SecretString::from("FAKE-CODE")),
        );
        assert_eq!(st.dialogs.open, None);
        assert!(matches!(
            fx.as_slice(),
            [Effect::SetVerificationCode(d, _)] if d == &id
        ));
    }

    fn live(id: &DeviceId, st: &mut AppState, state: StateKind) {
        let view = TileView {
            state,
            path: None,
            decoder: None,
            hint: None,
            stream: StreamId::Main,
            retry: None,
        };
        update(st, Msg::TileUpdate(id.clone(), view));
    }

    #[test]
    fn a_quick_control_change_is_sent_and_rolled_back_with_a_banner() {
        let a = DeviceId::lan("a");
        let mut st = state_with(&a);
        let fx = update(&mut st, Msg::Quick(QuickMsg::Open(a.clone())));
        assert!(matches!(&fx[..], [Effect::QuickRead(id, None)] if *id == a));
        update(
            &mut st,
            Msg::Quick(QuickMsg::Read(
                a.clone(),
                QuickControl::Tracking,
                Some(false),
            )),
        );
        let fx = update(
            &mut st,
            Msg::Quick(QuickMsg::Set(a.clone(), QuickControl::Tracking, true)),
        );
        let [Effect::QuickSet(id, QuickControl::Tracking, true, seq)] = &fx[..] else {
            panic!("{fx:?}");
        };
        assert_eq!(*id, a);
        assert_eq!(st.quick.get(&a, QuickControl::Tracking), Some(true));
        update(
            &mut st,
            Msg::Quick(QuickMsg::Done(
                a.clone(),
                QuickControl::Tracking,
                *seq,
                None,
            )),
        );
        assert_eq!(st.quick.get(&a, QuickControl::Tracking), Some(false));
        assert!(
            st.banners
                .iter()
                .any(|b| b.text == crate::i18n::quick_failed())
        );
        // Unknown cameras are ignored.
        let missing = DeviceId::lan("missing");
        assert!(update(&mut st, Msg::Quick(QuickMsg::Open(missing))).is_empty());
    }

    #[test]
    fn a_failing_stream_reads_privacy_and_privacy_off_restarts_it() {
        let a = DeviceId::lan("a");
        let mut st = state_with(&a);
        let view = TileView {
            state: StateKind::DeviceLost,
            path: None,
            decoder: None,
            hint: None,
            stream: StreamId::Main,
            retry: None,
        };
        let fx = update(&mut st, Msg::TileUpdate(a.clone(), view));
        assert!(
            fx.iter().any(
                |e| matches!(e, Effect::QuickRead(id, Some(QuickControl::Privacy)) if *id == a)
            )
        );
        update(
            &mut st,
            Msg::Quick(QuickMsg::Read(a.clone(), QuickControl::Privacy, Some(true))),
        );
        assert!(st.quick.privacy_on(&a));
        let fx = update(
            &mut st,
            Msg::Quick(QuickMsg::Set(a.clone(), QuickControl::Privacy, false)),
        );
        let [Effect::QuickSet(_, _, false, seq)] = &fx[..] else {
            panic!("{fx:?}");
        };
        let fx = update(
            &mut st,
            Msg::Quick(QuickMsg::Done(
                a.clone(),
                QuickControl::Privacy,
                *seq,
                Some(false),
            )),
        );
        assert!(matches!(&fx[..], [Effect::RetryTile(id)] if *id == a));
    }

    #[test]
    fn toggle_record_starts_only_when_live_and_second_click_stops() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        assert!(update(&mut st, Msg::ToggleRecord(id.clone())).is_empty());
        assert!(update(&mut st, Msg::ToggleRecord(DeviceId::lan("missing"))).is_empty());

        live(&id, &mut st, StateKind::Live);
        let fx = update(&mut st, Msg::ToggleRecord(id.clone()));
        // No recording folder set: it falls back to the snapshot folder.
        let snap = st.snapshot_dir();
        assert!(matches!(
            fx.as_slice(),
            [Effect::StartRecording(d, name, dir)] if d == &id && name == "Front" && dir == &snap
        ));
        assert!(
            st.recordings.is_empty(),
            "shown only once the recorder runs"
        );

        update(
            &mut st,
            Msg::Recording(id.clone(), RecordEvent::Started(Instant::now())),
        );
        assert!(st.recordings.contains_key(&id));
        let fx = update(&mut st, Msg::ToggleRecord(id.clone()));
        assert!(matches!(fx.as_slice(), [Effect::StopRecording(d)] if d == &id));
        assert!(st.recordings.is_empty());
    }

    #[test]
    fn record_dir_setting_saves_and_round_trips() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        let dir = PathBuf::from(r"E:\Videos");
        let fx = update(&mut st, Msg::SetRecordDir(Some(dir.clone())));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(st.record_dir(), dir);
        assert_eq!(st.to_config().recordings.dir, Some(dir.clone()));

        live(&id, &mut st, StateKind::Refreshing);
        let fx = update(&mut st, Msg::ToggleRecord(id.clone()));
        assert!(matches!(fx.as_slice(), [Effect::StartRecording(_, _, d)] if d == &dir));

        update(&mut st, Msg::SetRecordDir(None));
        assert_eq!(st.record_dir(), st.snapshot_dir());
        assert_eq!(st.to_config().recordings.dir, None);
    }

    #[test]
    fn recording_outcome_clears_indicator_and_shows_banner() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        // Started for an unknown camera is ignored.
        update(
            &mut st,
            Msg::Recording(DeviceId::lan("x"), RecordEvent::Started(Instant::now())),
        );
        assert!(st.recordings.is_empty());

        update(
            &mut st,
            Msg::Recording(id.clone(), RecordEvent::Started(Instant::now())),
        );
        let saved = PathBuf::from(r"E:\Videos\Front_2026-11-24_10-00-00.mp4");
        update(
            &mut st,
            Msg::Recording(id.clone(), RecordEvent::Saved(Some(saved.clone()))),
        );
        assert!(st.recordings.is_empty());
        assert!(
            st.banners.iter().any(|b| b.kind == BannerKind::Success
                && b.text.contains("Front_2026-11-24_10-00-00.mp4"))
        );

        update(
            &mut st,
            Msg::Recording(id.clone(), RecordEvent::Started(Instant::now())),
        );
        update(
            &mut st,
            Msg::Recording(id.clone(), RecordEvent::Failed(RecordError::DiskFull)),
        );
        update(
            &mut st,
            Msg::Recording(id.clone(), RecordEvent::Failed(RecordError::DiskFull)),
        );
        assert!(st.recordings.is_empty());
        let full: Vec<_> = st
            .banners
            .iter()
            .filter(|b| b.kind == BannerKind::Error && b.text.contains("ổ đĩa đầy"))
            .collect();
        assert_eq!(full.len(), 1, "the disk-full hint is shown once");

        // Saved without a file (no keyframe ever arrived) adds no banner.
        let before = st.banners.len();
        update(
            &mut st,
            Msg::Recording(id.clone(), RecordEvent::Saved(None)),
        );
        assert_eq!(st.banners.len(), before);
    }

    #[test]
    fn removing_a_camera_drops_its_recording_indicator() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        update(
            &mut st,
            Msg::Recording(id.clone(), RecordEvent::Started(Instant::now())),
        );
        update(&mut st, Msg::RemoveCamera(id.clone()));
        assert!(st.recordings.is_empty());
    }

    #[test]
    fn lan_tile_named_by_its_id_takes_the_cloud_twins_name_from_the_book() {
        use crate::names::{NameBook, VendorInfo};
        let lan = DeviceId::lan("0f8e2c4a");
        let mut st = state_with(&lan);
        st.cameras[0].name = lan.as_str().to_owned();
        assert!(!st.display_name(&lan).contains("0f8e2c4a"));
        let mut book = NameBook::default();
        let serial = Some("BD1234567".to_owned());
        let lan_info = VendorInfo {
            serial: serial.clone(),
            ..VendorInfo::default()
        };
        book.insert(lan.clone(), lan_info);
        let cloud_info = VendorInfo {
            name: Some("Garage".into()),
            model: None,
            serial,
        };
        book.insert(DeviceId::bridge("ezviz", "BD1234567"), cloud_info);
        update(&mut st, Msg::NamesUpdated(book));
        assert_eq!(st.display_name(&lan), "Garage");
        update(
            &mut st,
            Msg::AlarmReceived(AlarmEvent {
                id: AlarmId::new("alm-1"),
                device_id: lan.clone(),
                kind: EventKind::Motion,
                at: std::time::SystemTime::now(),
                has_picture: false,
            }),
        );
        assert_eq!(st.notifications.alarms[0].camera_name, "Garage");
    }

    #[test]
    fn alarm_received_increments_unread_and_updates_history() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let mut st = state_with(&dev);
        let alarm1 = AlarmEvent {
            id: AlarmId::new("alm-1"),
            device_id: dev.clone(),
            kind: EventKind::Motion,
            at: std::time::SystemTime::now(),
            has_picture: true,
        };
        let fx = update(&mut st, Msg::AlarmReceived(alarm1));
        assert_eq!(st.notifications.alarms.len(), 1);
        assert_eq!(st.notifications.unread, 1);
        assert_eq!(st.notifications.alarms[0].id.as_str(), "alm-1");
        assert!(!st.notifications.alarms[0].read);
        // With has_picture=true, we fetch the picture first for the toast image
        assert!(matches!(fx.as_slice(), [Effect::FetchToastPicture { .. }]));

        let alarm2 = AlarmEvent {
            id: AlarmId::new("alm-2"),
            device_id: dev.clone(),
            kind: EventKind::Person,
            at: std::time::SystemTime::now(),
            has_picture: false,
        };
        let fx = update(&mut st, Msg::AlarmReceived(alarm2));
        assert_eq!(st.notifications.alarms.len(), 2);
        assert_eq!(st.notifications.unread, 2);
        // With has_picture=false, toast is shown immediately
        assert!(matches!(fx.as_slice(), [Effect::ShowToast { .. }]));

        // Mark one read
        update(&mut st, Msg::MarkAlarmRead(AlarmId::new("alm-2")));
        assert_eq!(st.notifications.unread, 1);
        assert!(st.notifications.alarms[0].read);
        assert!(!st.notifications.alarms[1].read);

        // Mark all read
        update(&mut st, Msg::MarkAllAlarmsRead);
        assert_eq!(st.notifications.unread, 0);
        assert!(st.notifications.alarms.iter().all(|a| a.read));
    }

    #[test]
    fn past_alarms_fill_the_centre_without_toast_and_dedupe_by_id() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let mut st = state_with(&dev);
        let hour = std::time::Duration::from_secs(3600);
        let alarm = |id: &str, at: std::time::SystemTime| AlarmEvent {
            id: AlarmId::new(id),
            device_id: dev.clone(),
            kind: EventKind::Motion,
            at,
            has_picture: false,
        };
        let started = st.started_at;
        // History from before the app started: kept, no toast.
        let fx = update(&mut st, Msg::AlarmReceived(alarm("old-2", started - hour)));
        assert!(fx.is_empty());
        let fx = update(
            &mut st,
            Msg::AlarmReceived(alarm("old-1", started - hour * 3)),
        );
        assert!(fx.is_empty());
        // A new alarm toasts.
        let now = std::time::SystemTime::now();
        let fx = update(&mut st, Msg::AlarmReceived(alarm("new", now)));
        assert!(matches!(fx.as_slice(), [Effect::ShowToast { .. }]));
        // The same id again (the bridge resent it) changes nothing and never toasts.
        let fx = update(&mut st, Msg::AlarmReceived(alarm("new", now)));
        assert!(fx.is_empty());
        let ids: Vec<_> = st
            .notifications
            .alarms
            .iter()
            .map(|a| a.id.as_str())
            .collect();
        assert_eq!(ids, ["new", "old-2", "old-1"], "newest first by time");
        assert_eq!(st.notifications.unread, 3);
    }

    fn startup_alarm(dev: &DeviceId, id: &str, at: std::time::SystemTime) -> AlarmEvent {
        AlarmEvent {
            id: AlarmId::new(id),
            device_id: dev.clone(),
            kind: EventKind::Motion,
            at,
            has_picture: true,
        }
    }

    #[test]
    fn events_missed_while_closed_become_one_summary_toast() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let mut st = state_with(&dev);
        let min = std::time::Duration::from_secs(60);
        let started = st.started_at;
        st.notifications.seen_before = Some(started - min * 30);
        // Two events after the marker: missed. The first schedules the summary once.
        let fx = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&dev, "a", started - min * 10)),
        );
        assert!(matches!(
            fx.as_slice(),
            [Effect::StartupSummaryAfter(d)] if *d == STARTUP_SUMMARY_DELAY
        ));
        let fx = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&dev, "b", started - min * 5)),
        );
        assert!(fx.is_empty(), "old events never toast on their own");
        // Before the marker: Peeper was running then, so not missed.
        let fx = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&dev, "c", started - min * 60)),
        );
        assert!(fx.is_empty());
        assert_eq!(
            st.notifications.alarms.len(),
            3,
            "the centre still gets them all"
        );
        let fx = update(&mut st, Msg::StartupSummaryDue);
        let [
            Effect::ShowToast {
                kind_label,
                picture_path: None,
                ..
            },
        ] = fx.as_slice()
        else {
            panic!("expected one summary toast, got {fx:?}");
        };
        assert!(kind_label.starts_with("2 "), "{kind_label}");
        let [Effect::ShowToast { device_id, .. }] = fx.as_slice() else {
            unreachable!()
        };
        assert_eq!(
            device_id.as_str(),
            crate::actions::toast_launch(crate::actions::ActionId::Notifications),
            "a click on the summary opens the notification centre"
        );
        // The count is consumed: a second due shows nothing.
        assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
    }

    #[test]
    fn no_missed_events_or_no_marker_means_no_summary() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let mut st = state_with(&dev);
        let started = st.started_at;
        let min = std::time::Duration::from_secs(60);
        // No marker (first run): nothing counts as missed.
        assert_eq!(st.notifications.seen_before, None);
        let fx = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&dev, "a", started - min)),
        );
        assert!(fx.is_empty());
        assert!(
            update(&mut st, Msg::StartupSummaryDue).is_empty(),
            "N = 0 shows nothing"
        );
        // A muted kind is not missed either.
        st.notifications.seen_before = Some(started - min * 30);
        st.settings
            .notifications
            .set_kind_enabled(EventKind::Motion.filter_key(), false);
        let fx = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&dev, "b", started - min)),
        );
        assert!(fx.is_empty());
        assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
    }

    fn summary_count(fx: &[Effect]) -> Option<String> {
        match fx {
            [Effect::ShowToast { kind_label, .. }] => Some(kind_label.clone()),
            _ => None,
        }
    }

    /// A Do Not Disturb range that covers the current local minute.
    fn dnd_covering_now() -> camdeck_config::model::DndSchedule {
        let now =
            time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
        let mins = now.hour() as u16 * 60 + now.minute() as u16;
        let at = |m: u16| (((m % 1440) / 60) as u8, ((m % 1440) % 60) as u8);
        camdeck_config::model::DndSchedule {
            start: at(mins + 1440 - 1),
            end: at(mins + 2),
        }
    }

    #[test]
    fn history_after_a_slow_login_still_gets_a_summary_but_a_reconnect_does_not() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let mut st = state_with(&dev);
        let min = std::time::Duration::from_secs(60);
        // The login took 10 minutes (MFA, captcha): history arrives long after start-up.
        st.started_at -= min * 10;
        let started = st.started_at;
        st.notifications.seen_before = Some(started - min * 30);
        let first = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&dev, "a", started - min * 10)),
        );
        assert!(matches!(first.as_slice(), [Effect::StartupSummaryAfter(_)]));
        let fx = update(&mut st, Msg::StartupSummaryDue);
        assert!(
            summary_count(&fx).is_some_and(|l| l.starts_with("1 ")),
            "{fx:?}"
        );
        // A later page of the same batch, after the first summary: its own summary.
        let late = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&dev, "b", started - min * 5)),
        );
        assert!(matches!(late.as_slice(), [Effect::StartupSummaryAfter(_)]));
        assert_eq!(update(&mut st, Msg::StartupSummaryDue).len(), 1);
        // Once the batch has closed, a reconnect replaying history raises nothing.
        let since = st.notifications.history_since[&dev];
        st.notifications
            .history_since
            .insert(dev.clone(), since - HISTORY_WINDOW - min);
        let replay = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&dev, "c", started - min * 4)),
        );
        assert!(replay.is_empty());
        assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
    }

    #[test]
    fn a_camera_clock_running_ahead_does_not_toast_its_history_one_by_one() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let other = DeviceId::bridge("ezviz", "cam2");
        let mut st = state_with(&dev);
        let min = std::time::Duration::from_secs(60);
        let started = st.started_at;
        st.notifications.seen_before = Some(started - min * 30);
        update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&dev, "a", started - min * 10)),
        );
        // Same history batch, stamped in the future by a clock 2 minutes ahead.
        let ahead = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&dev, "b", started + min * 2)),
        );
        assert!(ahead.is_empty(), "skewed history must not toast: {ahead:?}");
        let fx = update(&mut st, Msg::StartupSummaryDue);
        assert!(
            summary_count(&fx).is_some_and(|l| l.starts_with("2 ")),
            "{fx:?}"
        );
        // An event stamped by now, inside the batch, is a real live alarm: it toasts.
        let now_live = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&dev, "e", std::time::SystemTime::now())),
        );
        assert!(
            !now_live.is_empty(),
            "a live alarm after history still toasts"
        );
        // A camera without a history batch is live: the same timestamp toasts.
        let live = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&other, "c", started + min * 2)),
        );
        assert!(
            matches!(
                live.as_slice(),
                [Effect::ShowToast { .. } | Effect::FetchToastPicture { .. }]
            ),
            "{live:?}"
        );
        // Far beyond the tolerance it is live even inside the batch.
        let far = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(
                &dev,
                "d",
                std::time::SystemTime::now() + CLOCK_SKEW_TOLERANCE + min,
            )),
        );
        assert!(!far.is_empty());
    }

    fn near(a: std::time::SystemTime, b: std::time::SystemTime) -> bool {
        let d = a.duration_since(b).unwrap_or_else(|e| e.duration());
        d < std::time::Duration::from_secs(5)
    }

    #[test]
    fn bridge_history_at_start_up_never_toasts_when_at_startup_is_nothing() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let mut st = state_with(&dev);
        st.settings.notifications.at_startup = camdeck_config::model::StartupNotify::Nothing;
        let min = std::time::Duration::from_secs(60);
        let started = st.started_at;
        st.notifications.seen_before = Some(started - min * 30);
        // The bridge sends its history ~2 s after start, newest first.
        for (id, age) in [("a", 2), ("b", 10), ("c", 20), ("d", 40)] {
            let fx = update(
                &mut st,
                Msg::AlarmReceived(startup_alarm(&dev, id, started - min * age)),
            );
            assert!(fx.is_empty(), "history {id} must not toast: {fx:?}");
        }
        assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
        // The centre keeps them, at their real time.
        assert_eq!(st.notifications.alarms.len(), 4);
        let a = &st.notifications.alarms[0];
        assert_eq!(a.id.as_str(), "a");
        assert!(near(a.at, started - min * 2), "{:?} vs {:?}", a.at, started);
    }

    #[test]
    fn bridge_history_at_start_up_becomes_one_summary_when_at_startup_is_summary() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let mut st = state_with(&dev);
        let min = std::time::Duration::from_secs(60);
        let started = st.started_at;
        st.notifications.seen_before = Some(started - min * 30);
        let mut fxs = Vec::new();
        for (id, age) in [("a", 2), ("b", 10), ("c", 20), ("d", 40)] {
            fxs.push(update(
                &mut st,
                Msg::AlarmReceived(startup_alarm(&dev, id, started - min * age)),
            ));
        }
        assert!(
            matches!(fxs[0].as_slice(), [Effect::StartupSummaryAfter(_)]),
            "{fxs:?}"
        );
        assert!(fxs[1..].iter().all(Vec::is_empty), "{fxs:?}");
        // Three are newer than the last-seen marker; the 40-minute-old one was seen.
        let fx = update(&mut st, Msg::StartupSummaryDue);
        assert!(
            summary_count(&fx).is_some_and(|l| l.starts_with("3 ")),
            "{fx:?}"
        );
    }

    #[test]
    fn a_live_bridge_alarm_still_toasts_and_is_filed_at_its_real_time() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let mut st = state_with(&dev);
        let min = std::time::Duration::from_secs(60);
        let started = st.started_at;
        st.notifications.seen_before = Some(started - min * 30);
        update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&dev, "old", started - min * 5)),
        );
        let now = std::time::SystemTime::now();
        let fx = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&dev, "live", now)),
        );
        assert!(
            matches!(fx.as_slice(), [Effect::FetchToastPicture { .. }]),
            "{fx:?}"
        );
        let live = st
            .notifications
            .alarms
            .iter()
            .find(|a| a.id.as_str() == "live")
            .unwrap();
        assert!(near(live.at, now));
    }

    #[test]
    fn a_slow_second_account_with_history_gets_its_own_summary() {
        let fast = DeviceId::bridge("ezviz", "cam1");
        let slow = DeviceId::bridge("imou", "cam2");
        let mut st = state_with(&fast);
        let min = std::time::Duration::from_secs(60);
        // The second account's login took 10 minutes (captcha): start-up was 10 min ago.
        st.started_at -= min * 10;
        let started = st.started_at;
        st.notifications.seen_before = Some(started - min * 30);
        // The fast account's batch was summarised earlier; it has since closed.
        st.notifications.history_since.insert(
            fast.clone(),
            std::time::SystemTime::now() - HISTORY_WINDOW - min,
        );
        // Now the slow account's history arrives.
        let first = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&slow, "s1", started - min * 3)),
        );
        assert!(
            matches!(first.as_slice(), [Effect::StartupSummaryAfter(_)]),
            "{first:?}"
        );
        let second = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&slow, "s2", started - min * 8)),
        );
        assert!(second.is_empty(), "{second:?}");
        // A replay from the fast account (closed batch) adds nothing and never toasts.
        let replay = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&fast, "f1", started - min * 4)),
        );
        assert!(replay.is_empty(), "{replay:?}");
        let fx = update(&mut st, Msg::StartupSummaryDue);
        assert!(
            summary_count(&fx).is_some_and(|l| l.starts_with("2 ")),
            "{fx:?}"
        );
    }

    #[test]
    fn local_detection_alarms_toast_live_during_the_start_up_batch_in_both_modes() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let lan = DeviceId::lan("cam-lan");
        for mode in [
            camdeck_config::model::StartupNotify::Summary,
            camdeck_config::model::StartupNotify::Nothing,
        ] {
            let mut st = state_with(&dev);
            st.settings.notifications.at_startup = mode;
            let min = std::time::Duration::from_secs(60);
            let started = st.started_at;
            st.notifications.seen_before = Some(started - min * 30);
            update(
                &mut st,
                Msg::AlarmReceived(startup_alarm(&dev, "h", started - min * 5)),
            );
            // Local detection on a LAN camera, stamped by the PC clock.
            let now = std::time::SystemTime::now();
            let mut local = startup_alarm(&lan, "lan-1", now);
            local.has_picture = false;
            let fx = update(&mut st, Msg::LocalAlarm(local, None));
            assert!(
                matches!(fx.as_slice(), [Effect::ShowToast { .. }]),
                "{mode:?}: {fx:?}"
            );
            let filed = st
                .notifications
                .alarms
                .iter()
                .find(|a| a.id.as_str() == "lan-1")
                .unwrap();
            assert_eq!(filed.at, now);
            let expect = usize::from(mode == camdeck_config::model::StartupNotify::Summary);
            assert_eq!(
                update(&mut st, Msg::StartupSummaryDue).len(),
                expect,
                "{mode:?}"
            );
        }
    }

    #[test]
    fn the_summary_is_dropped_when_dnd_or_notifications_turn_on_or_off_before_it_is_due() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let min = std::time::Duration::from_secs(60);
        let setup = || {
            let mut st = state_with(&dev);
            let started = st.started_at;
            st.notifications.seen_before = Some(started - min * 30);
            let fx = update(
                &mut st,
                Msg::AlarmReceived(startup_alarm(&dev, "a", started - min)),
            );
            assert_eq!(fx.len(), 1, "the summary is scheduled");
            st
        };
        // Control: unchanged settings show the summary.
        assert_eq!(update(&mut setup(), Msg::StartupSummaryDue).len(), 1);
        // Do Not Disturb starts covering now after the events arrived.
        let mut st = setup();
        st.settings.notifications.dnd = Some(dnd_covering_now());
        assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
        // Notifications are switched off after the events arrived.
        let mut st = setup();
        st.settings.notifications.enabled = false;
        assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
    }

    #[test]
    fn a_camera_turned_off_is_not_counted_in_the_summary() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let other = DeviceId::bridge("ezviz", "cam2");
        let mut st = state_with(&dev);
        let min = std::time::Duration::from_secs(60);
        let started = st.started_at;
        st.notifications.seen_before = Some(started - min * 30);
        st.settings
            .notifications
            .cameras
            .insert(dev.as_str().to_owned(), false);
        let off = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&dev, "a", started - min)),
        );
        assert!(off.is_empty());
        assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
        update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&other, "b", started - min)),
        );
        let fx = update(&mut st, Msg::StartupSummaryDue);
        assert!(
            summary_count(&fx).is_some_and(|l| l.starts_with("1 ")),
            "{fx:?}"
        );
    }

    #[test]
    fn at_startup_nothing_shows_no_summary() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let mut st = state_with(&dev);
        let started = st.started_at;
        let min = std::time::Duration::from_secs(60);
        st.notifications.seen_before = Some(started - min * 30);
        st.settings.notifications.at_startup = camdeck_config::model::StartupNotify::Nothing;
        let fx = update(
            &mut st,
            Msg::AlarmReceived(startup_alarm(&dev, "a", started - min)),
        );
        assert!(fx.is_empty());
        assert!(update(&mut st, Msg::StartupSummaryDue).is_empty());
        assert_eq!(st.notifications.alarms.len(), 1);
    }

    #[test]
    fn a_local_alarm_with_a_frame_shows_the_preview_toast_and_without_one_the_text_toast() {
        let dev = DeviceId::lan("a");
        let mut st = state_with(&dev);
        let now = std::time::SystemTime::now();
        let mut ev = startup_alarm(&dev, "peeper-local-1", now);
        ev.has_picture = false;
        let preview = crate::notify_toast::Preview(std::sync::Arc::new(image::RgbImage::new(4, 2)));
        let fx = update(&mut st, Msg::LocalAlarm(ev.clone(), Some(preview.clone())));
        assert!(
            matches!(fx.as_slice(), [Effect::ShowPreviewToast { preview: p, .. }] if *p == preview),
            "{fx:?}"
        );
        ev.id = AlarmId::new("peeper-local-2");
        let fx = update(&mut st, Msg::LocalAlarm(ev, None));
        assert!(
            matches!(
                fx.as_slice(),
                [Effect::ShowToast {
                    picture_path: None,
                    ..
                }]
            ),
            "{fx:?}"
        );
    }

    #[test]
    fn alarm_settings_gate_toast_but_not_history() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let mut st = state_with(&dev);

        // 1. Globally disabled
        st.settings.notifications.enabled = false;
        let alarm = AlarmEvent {
            id: AlarmId::new("alm-1"),
            device_id: dev.clone(),
            kind: EventKind::Motion,
            at: std::time::SystemTime::now(),
            has_picture: false,
        };
        let fx = update(&mut st, Msg::AlarmReceived(alarm));
        assert!(fx.is_empty(), "suppressed when globally disabled");
        assert_eq!(st.notifications.alarms.len(), 1);
        assert_eq!(st.notifications.unread, 1);

        // 2. Camera disabled
        st.settings.notifications.enabled = true;
        st.settings
            .notifications
            .cameras
            .insert(dev.as_str().to_string(), false);
        let alarm2 = AlarmEvent {
            id: AlarmId::new("alm-2"),
            device_id: dev.clone(),
            kind: EventKind::Motion,
            at: std::time::SystemTime::now(),
            has_picture: false,
        };
        let fx = update(&mut st, Msg::AlarmReceived(alarm2));
        assert!(fx.is_empty(), "suppressed when camera disabled");
        assert_eq!(st.notifications.alarms.len(), 2);

        // 3. Kind disabled
        st.settings
            .notifications
            .cameras
            .insert(dev.as_str().to_string(), true);
        st.settings.notifications.kinds = vec!["person".into()]; // motion is not enabled
        let alarm3 = AlarmEvent {
            id: AlarmId::new("alm-3"),
            device_id: dev.clone(),
            kind: EventKind::Motion,
            at: std::time::SystemTime::now(),
            has_picture: false,
        };
        let fx = update(&mut st, Msg::AlarmReceived(alarm3));
        assert!(fx.is_empty(), "suppressed when kind disabled");
        assert_eq!(st.notifications.alarms.len(), 3);

        // When kind is enabled:
        let alarm4 = AlarmEvent {
            id: AlarmId::new("alm-4"),
            device_id: dev.clone(),
            kind: EventKind::Person,
            at: std::time::SystemTime::now(),
            has_picture: false,
        };
        let fx = update(&mut st, Msg::AlarmReceived(alarm4));
        assert!(matches!(fx.as_slice(), [Effect::ShowToast { .. }]));
        assert_eq!(st.notifications.alarms.len(), 4);
    }

    #[test]
    fn dnd_schedule_active_check() {
        let dnd_normal = DndSchedule {
            start: (13, 0),
            end: (14, 30),
        };
        assert!(!dnd_normal.is_active_at(12, 59));
        assert!(dnd_normal.is_active_at(13, 0));
        assert!(dnd_normal.is_active_at(14, 29));
        assert!(!dnd_normal.is_active_at(14, 30));

        let dnd_overnight = DndSchedule {
            start: (22, 0),
            end: (7, 0),
        };
        assert!(dnd_overnight.is_active_at(22, 0));
        assert!(dnd_overnight.is_active_at(23, 59));
        assert!(dnd_overnight.is_active_at(0, 0));
        assert!(dnd_overnight.is_active_at(6, 59));
        assert!(!dnd_overnight.is_active_at(7, 0));
        assert!(!dnd_overnight.is_active_at(12, 0));
    }

    #[test]
    fn live_quality_is_stored_per_camera_and_saved() {
        let a = DeviceId::lan("cam-1");
        let b = DeviceId::lan("cam-2");
        let mut st = state_with(&a);
        assert_eq!(st.live_quality(&a), LiveQuality::Auto);
        // An unknown camera is ignored.
        assert!(update(&mut st, Msg::SetLiveQuality(b.clone(), LiveQuality::High)).is_empty());
        let fx = update(&mut st, Msg::SetLiveQuality(a.clone(), LiveQuality::Smooth));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(st.live_quality(&a), LiveQuality::Smooth);
        assert_eq!(
            st.to_config().live_quality.get(a.as_str()),
            Some(&LiveQuality::Smooth)
        );
        // The same value again changes nothing.
        assert!(update(&mut st, Msg::SetLiveQuality(a.clone(), LiveQuality::Smooth)).is_empty());
        // Auto removes the entry so the config stays small.
        update(&mut st, Msg::SetLiveQuality(a.clone(), LiveQuality::Auto));
        assert!(st.settings.live_quality.is_empty());
    }

    #[test]
    fn high_quality_switches_a_smooth_camera_back_to_the_main_stream() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        update(
            &mut st,
            Msg::SetLiveQuality(id.clone(), LiveQuality::Smooth),
        );
        let fx = update(&mut st, Msg::StreamChosen(id.clone(), StreamId::Sub));
        assert!(matches!(
            fx.as_slice(),
            [Effect::SwitchStream(_, StreamId::Sub)]
        ));
        update(&mut st, Msg::SetLiveQuality(id.clone(), LiveQuality::High));
        let fx = update(&mut st, Msg::StreamChosen(id.clone(), StreamId::Main));
        assert!(matches!(
            fx.as_slice(),
            [Effect::SwitchStream(_, StreamId::Main)]
        ));
        assert!(update(&mut st, Msg::StreamChosen(id.clone(), StreamId::Main)).is_empty());
        assert_eq!(st.chosen.get(&id), Some(&StreamId::Main));
    }
    #[test]
    fn preset_names_rename_save_delete_and_roundtrip_config() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        let p1 = PresetId::new("1");
        let p2 = PresetId::new("2");

        // Rename persists via SaveConfig and forwards to provider/bridge, surviving config round-trip.
        let fx = update(
            &mut st,
            Msg::RenamePreset {
                device: id.clone(),
                preset: p1.clone(),
                name: "  Cổng chính  ".into(),
            },
        );
        assert!(
            matches!(
                fx.as_slice(),
                [
                    Effect::Ptz(d, PtzCmd::RenamePreset { preset, name }),
                    Effect::SaveConfig,
                ] if d == &id && preset == &p1 && name == "Cổng chính"
            ),
            "unexpected effects: {fx:?}"
        );
        assert_eq!(
            st.preset_names_for(&id)
                .and_then(|m| m.get(p1.as_str()))
                .map(String::as_str),
            Some("Cổng chính")
        );
        let cfg = st.to_config();
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let reloaded = AppState::new(&dir, &cfg, Layout::default());
        assert_eq!(
            reloaded
                .preset_names_for(&id)
                .and_then(|m| m.get(p1.as_str()))
                .map(String::as_str),
            Some("Cổng chính")
        );

        // Save preset emits Ptz(SavePreset) and PresetSaved records the optional name.
        let fx = update(
            &mut st,
            Msg::SavePreset {
                device: id.clone(),
                name: Some("Sân sau".into()),
            },
        );
        assert!(matches!(
            fx.as_slice(),
            [Effect::Ptz(d, PtzCmd::SavePreset(Some(n)))] if d == &id && n == "Sân sau"
        ));
        let fx = update(
            &mut st,
            Msg::PresetSaved {
                device: id.clone(),
                preset: p2.clone(),
                name: Some("Sân sau".into()),
                list: None,
            },
        );
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(
            st.preset_names_for(&id)
                .and_then(|m| m.get(p2.as_str()))
                .map(String::as_str),
            Some("Sân sau")
        );

        // Deleting a preset clears its stored name, deletes its thumbnail, and persists via SaveConfig.
        let fx = update(
            &mut st,
            Msg::PresetDeleted {
                device: id.clone(),
                preset: p2.clone(),
                list: None,
            },
        );
        assert!(
            matches!(
                fx.as_slice(),
                [
                    Effect::DeletePresetThumb { device, preset },
                    Effect::SaveConfig,
                ] if device == &id && preset == &p2
            ),
            "unexpected effects: {fx:?}"
        );
        assert!(
            st.preset_names_for(&id)
                .and_then(|m| m.get(p2.as_str()))
                .is_none(),
            "deleting a preset must clear its name"
        );

        // Blank rename clears custom name; removing camera drops remaining names.
        update(
            &mut st,
            Msg::RenamePreset {
                device: id.clone(),
                preset: p1.clone(),
                name: "   ".into(),
            },
        );
        assert!(st.preset_names_for(&id).is_none());

        update(
            &mut st,
            Msg::RenamePreset {
                device: id.clone(),
                preset: p1,
                name: "Gate".into(),
            },
        );
        let fx = update(&mut st, Msg::RemoveCamera(id.clone()));
        assert!(st.preset_names_for(&id).is_none());
        assert!(
            fx.iter()
                .any(|e| matches!(e, Effect::DeleteCameraPresetThumbs(d) if d == &id))
        );
        assert!(
            fx.iter()
                .any(|e| matches!(e, Effect::DeleteDeviceKey(d) if d == &id))
        );
    }

    #[test]
    fn preset_thumb_captured_on_save_when_live_and_skipped_when_offline() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        let p1 = PresetId::new("1");

        // Offline tile: saving a preset does not request a live-frame capture.
        let fx = update(
            &mut st,
            Msg::PresetSaved {
                device: id.clone(),
                preset: p1.clone(),
                name: Some("Gate".into()),
                list: None,
            },
        );
        assert!(
            !fx.iter()
                .any(|e| matches!(e, Effect::CapturePresetThumb { .. }))
        );

        // Live tile: saving a preset captures a thumbnail immediately from the live frame.
        st.tiles.insert(
            id.clone(),
            TileView {
                state: StateKind::Live,
                path: None,
                decoder: None,
                hint: None,
                stream: StreamId::Main,
                retry: None,
            },
        );
        let p2 = PresetId::new("2");
        let fx = update(
            &mut st,
            Msg::PresetSaved {
                device: id.clone(),
                preset: p2.clone(),
                name: Some("Yard".into()),
                list: None,
            },
        );
        assert!(
            fx.iter()
                .any(|e| matches!(e, Effect::CapturePresetThumb { device, preset } if device == &id && preset == &p2)),
            "expected immediate live thumbnail capture on save, got {fx:?}"
        );
    }

    #[test]
    fn preset_thumb_settle_after_goto_cancels_on_newer_move_or_failure() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        let p1 = PresetId::new("1");
        let p2 = PresetId::new("2");
        st.tiles.insert(
            id.clone(),
            TileView {
                state: StateKind::Live,
                path: None,
                decoder: None,
                hint: None,
                stream: StreamId::Main,
                retry: None,
            },
        );
        let sync_fx = update(
            &mut st,
            Msg::PresetsLoaded(
                id.clone(),
                vec![
                    Preset {
                        id: p1.clone(),
                        name: "Gate".into(),
                        position: None,
                    },
                    Preset {
                        id: p2.clone(),
                        name: "Yard".into(),
                        position: None,
                    },
                ],
            ),
        );
        assert!(matches!(
            sync_fx.as_slice(),
            [Effect::SyncPresetThumbs { device, keep }] if device == &id && keep == &[p1.clone(), p2.clone()]
        ));

        // Goto schedules a settle capture for its move generation.
        let fx = update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
        let moves = fx
            .iter()
            .find_map(|e| match e {
                Effect::CapturePresetThumbAfter {
                    device,
                    preset,
                    moves,
                    delay,
                } if device == &id && preset == &p1 && *delay == PRESET_THUMB_GOTO_SETTLE => {
                    Some(*moves)
                }
                _ => None,
            })
            .expect("CapturePresetThumbAfter scheduled");

        // When the settle timer fires with matching move generation, capture runs.
        let fx = update(
            &mut st,
            Msg::PresetThumbSettleDue {
                device: id.clone(),
                preset: p1.clone(),
                moves,
            },
        );
        assert!(matches!(
            fx.as_slice(),
            [Effect::CapturePresetThumb { device, preset }] if device == &id && preset == &p1
        ));

        // A newer manual move cancels a stale settle timer.
        let fx2 = update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p2.clone())));
        let moves2 = fx2
            .iter()
            .find_map(|e| match e {
                Effect::CapturePresetThumbAfter { moves, .. } => Some(*moves),
                _ => None,
            })
            .expect("second settle scheduled");
        update(
            &mut st,
            Msg::Ptz(
                id.clone(),
                PtzCmd::Move(camdeck_core::traits::PtzVelocity {
                    pan: 0.5,
                    tilt: 0.0,
                    zoom: 0.0,
                }),
            ),
        );
        let stale = update(
            &mut st,
            Msg::PresetThumbSettleDue {
                device: id.clone(),
                preset: p2.clone(),
                moves: moves2,
            },
        );
        assert!(stale.is_empty(), "manual move must cancel stale settle");

        // A failed goto cancels its settle timer too.
        let fx3 = update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
        let moves3 = fx3
            .iter()
            .find_map(|e| match e {
                Effect::CapturePresetThumbAfter { moves, .. } => Some(*moves),
                _ => None,
            })
            .expect("third settle scheduled");
        update(&mut st, Msg::PtzGotoFailed(id.clone(), p1.clone()));
        let after_fail = update(
            &mut st,
            Msg::PresetThumbSettleDue {
                device: id.clone(),
                preset: p1.clone(),
                moves: moves3,
            },
        );
        assert!(after_fail.is_empty(), "failed goto must cancel settle");
    }

    #[test]
    fn preset_thumb_ready_updates_revision_and_cleans_up_on_delete_or_prune() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        let p1 = PresetId::new("1");
        let p2 = PresetId::new("2");
        update(
            &mut st,
            Msg::PresetsLoaded(
                id.clone(),
                vec![
                    Preset {
                        id: p1.clone(),
                        name: "Gate".into(),
                        position: None,
                    },
                    Preset {
                        id: p2.clone(),
                        name: "Yard".into(),
                        position: None,
                    },
                ],
            ),
        );
        let px = ThumbPixels {
            size: [2, 2],
            rgba: std::sync::Arc::from([255u8; 16]),
        };
        update(
            &mut st,
            Msg::PresetThumbReady {
                device: id.clone(),
                preset: p1.clone(),
                pixels: px.clone(),
            },
        );
        let rev1 = st.preset_thumb(&id, &p1).expect("thumb stored").0;
        update(
            &mut st,
            Msg::PresetThumbReady {
                device: id.clone(),
                preset: p1.clone(),
                pixels: px.clone(),
            },
        );
        let rev2 = st.preset_thumb(&id, &p1).expect("thumb refreshed").0;
        assert!(rev2 > rev1, "refresh must bump revision");

        update(
            &mut st,
            Msg::PresetThumbReady {
                device: id.clone(),
                preset: p2.clone(),
                pixels: px,
            },
        );
        // Deleting p1 drops only p1's thumbnail.
        update(
            &mut st,
            Msg::PresetDeleted {
                device: id.clone(),
                preset: p1.clone(),
                list: None,
            },
        );
        assert!(st.preset_thumb(&id, &p1).is_none());
        assert!(st.preset_thumb(&id, &p2).is_some());

        // An empty list (failed or route-uncertain read) neither prunes memory nor disk.
        let fx = update(&mut st, Msg::PresetsLoaded(id.clone(), Vec::new()));
        assert!(fx.is_empty(), "{fx:?}");
        assert!(st.preset_thumb(&id, &p2).is_some());

        // A list without p2 prunes it from memory and disk.
        let only_p1 = vec![Preset {
            id: p1.clone(),
            name: "Gate".into(),
            position: None,
        }];
        let fx = update(&mut st, Msg::PresetsLoaded(id.clone(), only_p1));
        assert!(matches!(fx.as_slice(), [Effect::SyncPresetThumbs { .. }]));
        assert!(st.preset_thumb(&id, &p2).is_none());

        // Pictures read back from disk never replace a newer one already shown.
        let newer = ThumbPixels {
            size: [2, 2],
            rgba: std::sync::Arc::from(vec![9u8; 16]),
        };
        update(
            &mut st,
            Msg::PresetThumbReady {
                device: id.clone(),
                preset: p1.clone(),
                pixels: newer.clone(),
            },
        );
        update(
            &mut st,
            Msg::PresetThumbsRestored {
                device: id.clone(),
                thumbs: vec![(p1.clone(), thumb_px())],
            },
        );
        assert_eq!(st.preset_thumb(&id, &p1).unwrap().1.size, newer.size);
    }

    #[test]
    fn decoded_preset_pictures_in_memory_stay_under_the_cap_and_drop_the_oldest() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        let big = |b: u8| ThumbPixels {
            size: [1024, 1024],
            rgba: std::sync::Arc::from(vec![b; 1024 * 1024 * 4]),
        };
        let ids: Vec<PresetId> = (1..=4).map(|n| PresetId::new(n.to_string())).collect();
        let list = ids
            .iter()
            .map(|p| Preset {
                id: p.clone(),
                name: p.as_str().into(),
                position: None,
            })
            .collect();
        update(&mut st, Msg::PresetsLoaded(id.clone(), list));
        for p in &ids {
            update(
                &mut st,
                Msg::PresetThumbReady {
                    device: id.clone(),
                    preset: p.clone(),
                    pixels: big(1),
                },
            );
        }
        // Four 4 MiB pictures do not fit in 8 MiB: the two oldest are gone.
        assert!(st.preset_thumb(&id, &ids[0]).is_none());
        assert!(st.preset_thumb(&id, &ids[1]).is_none());
        assert!(st.preset_thumb(&id, &ids[2]).is_some());
        assert!(st.preset_thumb(&id, &ids[3]).is_some());
    }

    fn left_half() -> DetectionArea {
        use camdeck_core::area::DetectionZone;
        DetectionArea::from_cells(DetectionZone::Motion, 1, 2, "10").unwrap()
    }

    fn set_area(st: &mut AppState, id: &DeviceId, preset: &PresetId) -> Vec<Effect> {
        update(
            st,
            Msg::SetPresetArea {
                device: id.clone(),
                preset: preset.clone(),
                area: Some(left_half()),
            },
        )
    }

    #[test]
    fn a_preset_area_is_saved_and_survives_a_config_round_trip() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        let p1 = PresetId::new("1");
        assert!(matches!(
            set_area(&mut st, &id, &p1).as_slice(),
            [Effect::SaveConfig]
        ));
        assert!(
            set_area(&mut st, &id, &p1).is_empty(),
            "same area: nothing to save"
        );
        assert_eq!(st.preset_area(&id, &p1), Some(left_half()));
        let cfg = st.to_config();
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let reloaded = AppState::new(&dir, &cfg, Layout::default());
        assert_eq!(reloaded.preset_area(&id, &p1), Some(left_half()));
        let fx = update(
            &mut st,
            Msg::SetPresetArea {
                device: id.clone(),
                preset: p1.clone(),
                area: None,
            },
        );
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(st.settings.preset_areas.is_empty());
    }

    #[test]
    fn the_active_preset_follows_gotos_and_a_manual_move_forgets_it() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        let (p1, p2) = (PresetId::new("1"), PresetId::new("2"));
        set_area(&mut st, &id, &p1);
        assert_eq!(st.detect_view(&id), DetectView::default());

        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
        let v = st.detect_view(&id);
        assert_eq!(v.area.as_deref(), Some(&left_half()));
        assert_eq!(v.moves, 1);

        // A preset without an area analyses the whole picture.
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p2.clone())));
        assert_eq!(st.active_preset.get(&id), Some(&p2));
        assert_eq!(st.detect_view(&id).area, None);
        assert_eq!(st.detect_view(&id).moves, 2);

        // The scheduler's move counts too.
        st.pending_scheduled.insert(id.clone(), 2);
        update(&mut st, Msg::ScheduledPresetReached(id.clone(), p1.clone()));
        assert!(st.detect_view(&id).area.is_some());
        assert_eq!(st.detect_view(&id).moves, 3);

        // Stop keeps the view; a manual move makes it unknown.
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Stop));
        assert_eq!(st.detect_view(&id).moves, 3);
        update(
            &mut st,
            Msg::Ptz(
                id.clone(),
                PtzCmd::Move(PtzVelocity::clamped(0.5, 0.0, 0.0)),
            ),
        );
        assert_eq!(st.active_preset.get(&id), None);
        assert_eq!(st.detect_view(&id).area, None);
        assert_eq!(st.detect_view(&id).moves, 4);
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
        update(
            &mut st,
            Msg::Ptz(id.clone(), PtzCmd::Point { x: 0.2, y: 0.3 }),
        );
        assert_eq!(st.detect_view(&id).area, None);
    }

    #[test]
    fn stable_position_observation_switches_the_active_area_only_on_change() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        let (p1, p2) = (PresetId::new("1"), PresetId::new("2"));
        set_area(&mut st, &id, &p1);
        set_area(&mut st, &id, &p2);
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
        let before = st.detect_view(&id).moves;

        update(
            &mut st,
            Msg::PtzObserved(id.clone(), PtzObservation::Preset(p1.clone())),
        );
        assert_eq!(st.detect_view(&id).moves, before);
        update(
            &mut st,
            Msg::PtzObserved(id.clone(), PtzObservation::Preset(p2.clone())),
        );
        assert_eq!(st.active_preset.get(&id), Some(&p2));
        assert_eq!(st.detect_view(&id).area.as_deref(), Some(&left_half()));
        assert_eq!(st.detect_view(&id).moves, before + 1);
    }

    #[test]
    fn elsewhere_clears_the_mask_and_unknown_observation_changes_nothing() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        let p1 = PresetId::new("1");
        set_area(&mut st, &id, &p1);
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
        let before = st.detect_view(&id).moves;
        update(
            &mut st,
            Msg::PtzObserved(id.clone(), PtzObservation::Unknown),
        );
        assert_eq!(st.active_preset.get(&id), Some(&p1));
        assert_eq!(st.detect_view(&id).moves, before);
        update(
            &mut st,
            Msg::PtzObserved(id.clone(), PtzObservation::Elsewhere),
        );
        assert!(!st.active_preset.contains_key(&id));
        assert_eq!(st.detect_view(&id).area, None);
        assert_eq!(st.detect_view(&id).moves, before + 1);
        // Repeats are idempotent: no active preset left, so Elsewhere is not a move.
        update(
            &mut st,
            Msg::PtzObserved(id.clone(), PtzObservation::Elsewhere),
        );
        assert_eq!(st.detect_view(&id).moves, before + 1);
    }

    #[test]
    fn observed_preset_change_schedules_area_sync() {
        let id = DeviceId::lan("cam-1");
        let (mut st, p1) = syncing(&id);
        let p2 = PresetId::new("2");
        set_area(&mut st, &id, &p2);
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1)));
        let moves = st.detect_view(&id).moves;

        let fx = no_thumbs(update(
            &mut st,
            Msg::PtzObserved(id.clone(), PtzObservation::Preset(p2.clone())),
        ));
        assert!(
            matches!(
                fx.as_slice(),
                [Effect::AreaSyncAfter(d, m, delay)]
                    if d == &id && *m == moves + 1 && *delay == crate::area_sync::SETTLE
            ),
            "{fx:?}"
        );
        // The same observation again changes nothing, so nothing is scheduled.
        let fx = update(
            &mut st,
            Msg::PtzObserved(id.clone(), PtzObservation::Preset(p2)),
        );
        assert!(fx.is_empty(), "{fx:?}");
    }

    #[test]
    fn scene_jump_during_scheduled_goto_is_ignored() {
        use time::macros::datetime;
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        schedule_at_07(&id, &mut st);
        update(&mut st, Msg::PtzObserverActive(id.clone(), true));
        let p1 = PresetId::new("1");
        let _ = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-04 06:59:58 +07:00)),
        );
        let fx = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-04 07:00:05 +07:00)),
        );
        assert_eq!(scheduled_gotos(&fx), 1, "{fx:?}");
        // The goto counts as the camera's own move: the ticker speeds up, and the scheduler is
        // not told a human moved it.
        assert!(st.last_own_move(&id).is_some());

        // The camera travels to the scheduled preset: the picture jumps, which is no news.
        update(&mut st, Msg::SceneJumped(id.clone()));
        assert_eq!(st.detect_view(&id).moves, 0);
        // Still ignored while the goto is pending, even past the short window.
        st.ptz_activity.remove(&id);
        update(&mut st, Msg::SceneJumped(id.clone()));
        assert_eq!(st.detect_view(&id).moves, 0);

        update(&mut st, Msg::ScheduledPresetReached(id.clone(), p1.clone()));
        assert_eq!(st.active_preset.get(&id), Some(&p1));
    }

    /// Gives preset `p` stored coordinates, so the observer can confirm an arrival there.
    fn give_position(st: &mut AppState, id: &DeviceId, p: &PresetId) {
        st.presets.insert(
            id.clone(),
            vec![Preset {
                id: p.clone(),
                name: p.as_str().to_owned(),
                position: Some(camdeck_core::traits::PtzPosition {
                    pan: 0.1,
                    tilt: 0.0,
                    zoom: None,
                }),
            }],
        );
    }

    /// Moves the camera's last own move into the past, beyond any settle window.
    fn age_own_move(st: &mut AppState, id: &DeviceId, by: Duration) {
        let at = Instant::now()
            .checked_sub(by)
            .expect("the clock is past the boot");
        st.ptz_activity.insert(id.clone(), at);
    }

    /// Owner bug (2026-12-08): the new preset's area must not be applied while the camera is
    /// still turning, and must be applied as soon as it is seen on the preset.
    #[test]
    fn a_preset_without_coordinates_never_holds_detection_back() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        let p1 = PresetId::new("1");
        st.presets.insert(
            id.clone(),
            vec![Preset {
                id: p1.clone(),
                name: "1".into(),
                position: None,
            }],
        );
        update(&mut st, Msg::PtzObserverActive(id.clone(), true));
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1)));
        assert!(!st.detect_view(&id).travelling);
    }

    #[test]
    fn detection_waits_while_a_polled_camera_travels_and_resumes_on_arrival() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        let p1 = PresetId::new("1");
        give_position(&mut st, &id, &p1);
        set_area(&mut st, &id, &p1);
        update(&mut st, Msg::PtzObserverActive(id.clone(), true));
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
        assert!(st.detect_view(&id).travelling, "sent, not seen there yet");
        // The same observation again is the arrival.
        update(
            &mut st,
            Msg::PtzObserved(id.clone(), PtzObservation::Preset(p1)),
        );
        assert!(!st.detect_view(&id).travelling);
    }

    #[test]
    fn detection_does_not_wait_for_a_camera_whose_position_is_not_polled() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        let p1 = PresetId::new("1");
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1)));
        assert!(
            !st.detect_view(&id).travelling,
            "nothing could end the wait"
        );
    }

    #[test]
    fn the_travel_wait_ends_with_the_own_move_window_and_with_a_failed_goto() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        let p1 = PresetId::new("1");
        give_position(&mut st, &id, &p1);
        update(&mut st, Msg::PtzObserverActive(id.clone(), true));
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
        age_own_move(&mut st, &id, OWN_MOVE_WINDOW + Duration::from_secs(1));
        assert!(!st.detect_view(&id).travelling, "never wait for ever");
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
        assert!(st.detect_view(&id).travelling);
        update(&mut st, Msg::PtzGotoFailed(id.clone(), p1));
        assert!(!st.detect_view(&id).travelling);
        // A manual move elsewhere or the observer stopping also ends it.
        update(
            &mut st,
            Msg::Ptz(id.clone(), PtzCmd::Goto(PresetId::new("2"))),
        );
        update(&mut st, Msg::PtzObserverActive(id.clone(), false));
        assert!(!st.detect_view(&id).travelling);
    }

    #[test]
    fn scene_jump_clears_stale_preset_but_not_after_a_recent_own_move() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        update(&mut st, Msg::PtzObserverActive(id.clone(), true));
        let p1 = PresetId::new("1");
        set_area(&mut st, &id, &p1);
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
        let before = st.detect_view(&id).moves;
        update(&mut st, Msg::SceneJumped(id.clone()));
        assert_eq!(st.active_preset.get(&id), Some(&p1));
        assert_eq!(st.detect_view(&id).moves, before);

        st.ptz_activity.remove(&id);
        update(&mut st, Msg::SceneJumped(id.clone()));
        assert!(!st.active_preset.contains_key(&id));
        assert_eq!(st.detect_view(&id).moves, before + 1);
    }

    /// Regression (QC P2): an IR switch or lightning on a camera whose position nobody polls
    /// dropped the real preset's area until the next manual goto.
    #[test]
    fn scene_jump_without_a_running_observer_keeps_the_preset() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        let p1 = PresetId::new("1");
        set_area(&mut st, &id, &p1);
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
        st.ptz_activity.remove(&id);
        let before = st.detect_view(&id).moves;

        update(&mut st, Msg::SceneJumped(id.clone()));
        assert_eq!(st.active_preset.get(&id), Some(&p1));
        assert!(st.detect_view(&id).area.is_some());
        assert_eq!(st.detect_view(&id).moves, before);

        // An observer that stopped (gave up, tile offline) cannot restore it either.
        update(&mut st, Msg::PtzObserverActive(id.clone(), true));
        update(&mut st, Msg::PtzObserverActive(id.clone(), false));
        update(&mut st, Msg::SceneJumped(id.clone()));
        assert_eq!(st.active_preset.get(&id), Some(&p1));
    }

    /// Regression (QC P2): a slow camera still turning after a goto, past the old 3 s guard.
    #[test]
    fn scene_jump_after_a_slow_or_scheduled_goto_is_ignored() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        update(&mut st, Msg::PtzObserverActive(id.clone(), true));
        let p1 = PresetId::new("1");
        set_area(&mut st, &id, &p1);
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
        age_own_move(&mut st, &id, Duration::from_secs(10));
        update(&mut st, Msg::SceneJumped(id.clone()));
        assert_eq!(st.active_preset.get(&id), Some(&p1), "manual goto");

        // A scheduled goto that was reached: the camera may still settle.
        st.pending_scheduled.insert(id.clone(), st.ptz_moves[&id]);
        update(&mut st, Msg::ScheduledPresetReached(id.clone(), p1.clone()));
        age_own_move(&mut st, &id, Duration::from_secs(10));
        update(&mut st, Msg::SceneJumped(id.clone()));
        assert_eq!(st.active_preset.get(&id), Some(&p1), "scheduled goto");

        // Once the settle window is over, the jump is news again.
        age_own_move(&mut st, &id, OWN_MOVE_WINDOW + Duration::from_secs(1));
        update(&mut st, Msg::SceneJumped(id.clone()));
        assert!(!st.active_preset.contains_key(&id));
    }

    #[test]
    fn removing_a_camera_forgets_its_observer() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        update(&mut st, Msg::PtzObserverActive(id.clone(), true));
        assert!(st.ptz_observing.contains(&id));
        update(&mut st, Msg::RemoveCamera(id.clone()));
        assert!(!st.ptz_observing.contains(&id));
    }

    /// Regression: a manual goto that failed left its preset active, so the preset's area was
    /// used on a picture that never got there.
    #[test]
    fn a_failed_goto_forgets_its_preset_but_not_a_newer_one() {
        let id = DeviceId::lan("cam-1");
        let other = DeviceId::lan("cam-2");
        let mut st = state_with(&id);
        let (p1, p2) = (PresetId::new("1"), PresetId::new("2"));
        set_area(&mut st, &id, &p1);
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
        update(&mut st, Msg::Ptz(other.clone(), PtzCmd::Goto(p1.clone())));
        assert_eq!(st.detect_view(&id).moves, 1);

        let fx = update(&mut st, Msg::PtzGotoFailed(id.clone(), p1.clone()));
        assert!(fx.is_empty());
        assert_eq!(st.active_preset.get(&id), None);
        assert_eq!(st.detect_view(&id).area, None);
        assert_eq!(
            st.detect_view(&id).moves,
            2,
            "where it looks is unknown now"
        );
        assert_eq!(
            st.active_preset.get(&other),
            Some(&p1),
            "other cameras keep theirs"
        );

        // A late failure of an older goto does not undo a newer one.
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p2.clone())));
        update(&mut st, Msg::PtzGotoFailed(id.clone(), p1));
        assert_eq!(st.active_preset.get(&id), Some(&p2));
        assert_eq!(st.detect_view(&id).moves, 4);
    }

    /// A camera with preset 1's area saved and preset-area sync on.
    fn syncing(id: &DeviceId) -> (AppState, PresetId) {
        let mut st = state_with(id);
        let p1 = PresetId::new("1");
        set_area(&mut st, id, &p1);
        let fx = update(&mut st, Msg::SetPresetAreaSync(id.clone(), true));
        assert!(
            matches!(fx.as_slice(), [Effect::SaveConfig]),
            "no active preset yet: only the flag is saved"
        );
        (st, p1)
    }

    /// Drops the preset-thumbnail effects so the area-sync tests assert only on their own effects.
    fn no_thumbs(fx: Vec<Effect>) -> Vec<Effect> {
        fx.into_iter()
            .filter(|e| {
                !matches!(
                    e,
                    Effect::CapturePresetThumb { .. }
                        | Effect::CapturePresetThumbAfter { .. }
                        | Effect::DeletePresetThumb { .. }
                )
            })
            .collect()
    }

    fn sync_due(st: &mut AppState, id: &DeviceId, at: Instant) -> Vec<Effect> {
        let moves = st.ptz_moves.get(id).copied().unwrap_or(0);
        update(
            st,
            Msg::AreaSyncDue {
                device: id.clone(),
                moves,
                at,
            },
        )
    }

    #[test]
    fn preset_area_sync_is_off_unless_turned_on_and_survives_a_round_trip() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        let p1 = PresetId::new("1");
        set_area(&mut st, &id, &p1);
        let fx = no_thumbs(update(
            &mut st,
            Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())),
        ));
        assert!(matches!(fx.as_slice(), [Effect::Ptz(..)]), "off: no push");
        assert!(sync_due(&mut st, &id, Instant::now()).is_empty());

        let fx = update(&mut st, Msg::SetPresetAreaSync(id.clone(), true));
        assert!(matches!(
            fx.as_slice(),
            [Effect::SaveConfig, Effect::AreaSyncAfter(d, 1, _)] if d == &id
        ));
        assert!(update(&mut st, Msg::SetPresetAreaSync(id.clone(), true)).is_empty());
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let reloaded = AppState::new(&dir, &st.to_config(), Layout::default());
        assert!(reloaded.settings.preset_area_sync.contains(id.as_str()));

        let fx = update(&mut st, Msg::SetPresetAreaSync(id.clone(), false));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(st.settings.preset_area_sync.is_empty());
        // An unknown camera is ignored.
        let ghost = DeviceId::lan("ghost");
        assert!(update(&mut st, Msg::SetPresetAreaSync(ghost, true)).is_empty());
    }

    #[test]
    fn a_goto_pushes_the_preset_area_after_it_settles() {
        let id = DeviceId::lan("cam-1");
        let (mut st, p1) = syncing(&id);
        let fx = no_thumbs(update(
            &mut st,
            Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())),
        ));
        assert!(matches!(
            fx.as_slice(),
            [Effect::AreaSyncAfter(d, 1, delay), Effect::Ptz(..)]
                if d == &id && *delay == crate::area_sync::SETTLE
        ));
        let fx = sync_due(&mut st, &id, Instant::now());
        let [Effect::AreaSyncPush(d, area, seq)] = fx.as_slice() else {
            panic!("expected a push, got {fx:?}");
        };
        assert_eq!((d, area), (&id, &left_half()));

        // The camera's reply updates the overlay and ends the push.
        let seq = *seq;
        update(&mut st, Msg::AreaSynced(id.clone(), seq, Ok(left_half())));
        assert!(
            update(&mut st, Msg::AreaSynced(id.clone(), seq, Ok(left_half()))).is_empty(),
            "a reply counts once"
        );
    }

    #[test]
    fn a_push_is_dropped_when_the_camera_moved_again_or_has_no_area() {
        let id = DeviceId::lan("cam-1");
        let (mut st, p1) = syncing(&id);
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
        let stale = st.ptz_moves[&id];
        update(
            &mut st,
            Msg::Ptz(
                id.clone(),
                PtzCmd::Move(PtzVelocity::clamped(0.5, 0.0, 0.0)),
            ),
        );
        let fx = update(
            &mut st,
            Msg::AreaSyncDue {
                device: id.clone(),
                moves: stale,
                at: Instant::now(),
            },
        );
        assert!(fx.is_empty(), "moved since: stale");
        // A manual move leaves no active preset, so nothing to push even when current.
        assert!(sync_due(&mut st, &id, Instant::now()).is_empty());
        // A preset without a saved area pushes nothing.
        let fx = no_thumbs(update(
            &mut st,
            Msg::Ptz(id.clone(), PtzCmd::Goto(PresetId::new("2"))),
        ));
        assert!(matches!(fx.as_slice(), [Effect::Ptz(..)]));
        assert!(sync_due(&mut st, &id, Instant::now()).is_empty());
    }

    #[test]
    fn pushes_wait_for_the_cooldown_and_tracking_stops_them() {
        let id = DeviceId::lan("cam-1");
        let (mut st, p1) = syncing(&id);
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
        let t = Instant::now();
        let fx = sync_due(&mut st, &id, t);
        let [Effect::AreaSyncPush(_, _, seq)] = fx.as_slice() else {
            panic!("expected a push, got {fx:?}");
        };
        let seq = *seq;
        update(&mut st, Msg::AreaSynced(id.clone(), seq, Ok(left_half())));
        let fx = sync_due(&mut st, &id, t + Duration::from_secs(5));
        assert!(matches!(
            fx.as_slice(),
            [Effect::AreaSyncAfter(_, 1, d)] if *d == Duration::from_secs(25)
        ));
        update(
            &mut st,
            Msg::Quick(QuickMsg::Read(
                id.clone(),
                QuickControl::Tracking,
                Some(true),
            )),
        );
        assert!(sync_due(&mut st, &id, t + Duration::from_secs(60)).is_empty());
    }

    #[test]
    fn a_failed_push_is_one_notification_and_not_supported_is_silent() {
        let id = DeviceId::lan("cam-1");
        let (mut st, p1) = syncing(&id);
        let push = |st: &mut AppState, at: Instant| -> u64 {
            update(st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
            match sync_due(st, &id, at).as_slice() {
                [Effect::AreaSyncPush(_, _, seq)] => *seq,
                other => panic!("expected a push, got {other:?}"),
            }
        };
        let t = Instant::now();
        let seq = push(&mut st, t);
        let not_supported = camdeck_core::error::Error::NotSupported {
            capability: camdeck_core::caps::CapabilityKind::Other,
        };
        update(
            &mut st,
            Msg::AreaSynced(id.clone(), seq, Err(not_supported)),
        );
        assert!(st.notifications.alarms.is_empty());

        for i in 1..=2u64 {
            let seq = push(
                &mut st,
                t + crate::area_sync::COOLDOWN * u32::try_from(i).unwrap(),
            );
            update(
                &mut st,
                Msg::AreaSynced(
                    id.clone(),
                    seq,
                    Err(camdeck_core::error::Error::Offline { device: None }),
                ),
            );
        }
        assert_eq!(
            st.notifications.alarms.len(),
            1,
            "a repeat replaces the row"
        );
        assert_eq!(
            st.notifications.alarms[0].kind,
            EventKind::Other(crate::area_sync::EVENT_KIND.into())
        );
    }

    #[test]
    fn changing_the_active_presets_area_pushes_it_again() {
        let id = DeviceId::lan("cam-1");
        let (mut st, p1) = syncing(&id);
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
        let mut top = left_half();
        top.fill(false);
        top.set(0, 1, true);
        let fx = update(
            &mut st,
            Msg::SetPresetArea {
                device: id.clone(),
                preset: p1.clone(),
                area: Some(top),
            },
        );
        assert!(matches!(
            fx.as_slice(),
            [Effect::SaveConfig, Effect::AreaSyncAfter(d, 1, _)] if d == &id
        ));
    }

    #[test]
    fn auto_tracking_turns_the_preset_area_off() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        let p1 = PresetId::new("1");
        set_area(&mut st, &id, &p1);
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1)));
        assert!(st.detect_view(&id).area.is_some());
        update(
            &mut st,
            Msg::Quick(QuickMsg::Read(
                id.clone(),
                QuickControl::Tracking,
                Some(true),
            )),
        );
        assert_eq!(st.detect_view(&id).area, None);
        update(
            &mut st,
            Msg::Quick(QuickMsg::Read(
                id.clone(),
                QuickControl::Tracking,
                Some(false),
            )),
        );
        assert!(st.detect_view(&id).area.is_some());
    }

    #[test]
    fn deleting_a_preset_or_camera_drops_its_area() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        let (p1, p2) = (PresetId::new("1"), PresetId::new("2"));
        set_area(&mut st, &id, &p1);
        set_area(&mut st, &id, &p2);
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
        let fx = no_thumbs(update(
            &mut st,
            Msg::PresetDeleted {
                device: id.clone(),
                preset: p1.clone(),
                list: None,
            },
        ));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(st.preset_area(&id, &p1), None);
        assert_eq!(st.active_preset.get(&id), None);
        assert!(st.preset_area(&id, &p2).is_some());
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p2)));
        assert!(st.last_own_move(&id).is_some());
        update(&mut st, Msg::RemoveCamera(id.clone()));
        assert!(st.settings.preset_areas.is_empty());
        assert!(st.active_preset.is_empty());
        assert!(st.ptz_moves.is_empty());
        assert!(
            st.last_own_move(&id).is_none(),
            "the activity stamp goes too"
        );
    }

    #[test]
    fn the_editor_keeps_a_preset_area_in_the_config_and_a_full_grid_drops_it() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        let p1 = PresetId::new("1");
        set_area(&mut st, &id, &p1);
        // The sender cannot pick the saved area: the reducer reads it from the config.
        let fx = update(
            &mut st,
            Msg::Area(AreaMsg::EditPreset {
                id: id.clone(),
                preset: p1.clone(),
                saved: None,
            }),
        );
        assert!(fx.is_empty(), "nothing goes to the camera");
        assert_eq!(st.area.editor().unwrap().draft, Some(left_half()));
        update(
            &mut st,
            Msg::Area(AreaMsg::Paint {
                row: 0,
                col: 1,
                on: true,
            }),
        );
        let fx = update(&mut st, Msg::Area(AreaMsg::Save));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]), "{fx:?}");
        assert_eq!(
            st.preset_area(&id, &p1),
            None,
            "every cell on masks nothing"
        );
        update(&mut st, Msg::Area(AreaMsg::Fill(false)));
        let fx = update(&mut st, Msg::Area(AreaMsg::Save));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(st.preset_area(&id, &p1).unwrap().active_count(), 0);
        // Deleting the preset closes its editor.
        update(
            &mut st,
            Msg::PresetDeleted {
                device: id.clone(),
                preset: p1,
                list: None,
            },
        );
        assert!(st.area.editor().is_none());
        // Unknown cameras are dropped.
        let gone = DeviceId::lan("gone");
        let msg = AreaMsg::EditPreset {
            id: gone,
            preset: PresetId::new("1"),
            saved: None,
        };
        assert!(update(&mut st, Msg::Area(msg)).is_empty());
        assert!(st.area.editor().is_none());
    }

    fn release(version: &str) -> Release {
        let asset = |name: String| crate::update::Asset {
            url: format!(
                "https://github.com/lethucthanhtu/peeper/releases/download/v{version}/{name}"
            ),
            name,
            size: 10,
        };
        Release {
            version: crate::update::Version::parse(version).unwrap().0,
            notes: "notes".into(),
            page_url: format!("https://github.com/lethucthanhtu/peeper/releases/tag/v{version}"),
            msi: asset(format!("Peeper-{version}-x64.msi")),
            sha256: asset(format!("Peeper-{version}-x64.msi.sha256")),
        }
    }

    #[test]
    fn run_on_startup_is_read_when_settings_open_and_follows_the_registry() {
        let mut st = state_with(&DeviceId::lan("a"));
        assert!(!st.settings.run_on_startup);
        let fx = update(&mut st, Msg::OpenSettings);
        assert!(fx.iter().any(|e| matches!(e, Effect::ReadRunOnStartup)));
        assert!(update(&mut st, Msg::RunOnStartupIs(true)).is_empty());
        assert!(st.settings.run_on_startup);

        let fx = update(&mut st, Msg::SetRunOnStartup(false));
        assert!(matches!(fx.as_slice(), [Effect::SetRunOnStartup(false)]));
        assert!(!st.settings.run_on_startup);
        // No change, no registry write.
        assert!(update(&mut st, Msg::SetRunOnStartup(false)).is_empty());
        // The setting is never written to config.toml.
        let toml = serde_json::to_string(&st.to_config()).unwrap();
        assert!(!toml.contains("run_on_startup"), "{toml}");
    }

    #[test]
    fn mute_live_while_talking_defaults_off_and_roundtrips() {
        let mut st = state_with(&DeviceId::lan("a"));
        assert!(
            !st.settings.mute_live_while_talking,
            "full duplex by default"
        );
        let fx = update(&mut st, Msg::SetMuteLiveWhileTalking(true));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(update(&mut st, Msg::SetMuteLiveWhileTalking(true)).is_empty());

        let cfg = st.to_config();
        assert!(cfg.media.mute_live_while_talking);
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        assert!(
            AppState::new(&dir, &cfg, Layout::default())
                .settings
                .mute_live_while_talking
        );
    }

    #[test]
    fn sharper_zoom_defaults_to_auto_and_is_saved() {
        let mut st = state_with(&DeviceId::lan("a"));
        assert_eq!(st.settings.sharper_zoom, SharperZoom::Auto);
        let fx = update(&mut st, Msg::SetSharperZoom(SharperZoom::Off));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(update(&mut st, Msg::SetSharperZoom(SharperZoom::Off)).is_empty());

        let cfg = st.to_config();
        assert_eq!(cfg.media.sharper_zoom, SharperZoom::Off);
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        assert_eq!(
            AppState::new(&dir, &cfg, Layout::default())
                .settings
                .sharper_zoom,
            SharperZoom::Off
        );
    }

    #[test]
    fn removing_the_talking_camera_clears_its_talk_mute() {
        let a = DeviceId::lan("a");
        let mut st = state_with(&a);
        update(&mut st, Msg::TalkHold(Some(a.clone())));
        update(
            &mut st,
            Msg::TalkUpdate(a.clone(), 1, crate::talk::TalkUpdate::Talking),
        );
        update(&mut st, Msg::ToggleAudio(a.clone()));
        assert_eq!(st.audio.talk_muted, Some(a.clone()));
        update(&mut st, Msg::RemoveCamera(a));
        assert_eq!(st.audio.talk_muted, None);
    }

    #[test]
    fn tray_settings_default_to_off_roundtrip_and_sync_autostart() {
        let mut st = state_with(&DeviceId::lan("a"));
        assert!(!st.settings.close_to_tray);
        assert!(!st.settings.start_minimized);

        let fx = update(&mut st, Msg::SetCloseToTray(true));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(update(&mut st, Msg::SetCloseToTray(true)).is_empty());

        // Changing start_minimized while run_on_startup is off only saves config.
        let fx = update(&mut st, Msg::SetStartMinimized(true));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(update(&mut st, Msg::SetStartMinimized(true)).is_empty());

        // Round-trip through Config.
        let cfg = st.to_config();
        assert!(cfg.ui.close_to_tray);
        assert!(cfg.ui.start_minimized);
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let again = AppState::new(&dir, &cfg, Layout::default());
        assert!(again.settings.close_to_tray);
        assert!(again.settings.start_minimized);

        // Changing start_minimized while run_on_startup is on also rewrites the Run key.
        st.settings.run_on_startup = true;
        let fx = update(&mut st, Msg::SetStartMinimized(false));
        assert!(matches!(
            fx.as_slice(),
            [Effect::SaveConfig, Effect::SetRunOnStartup(true)]
        ));
    }

    #[test]
    fn auto_update_setting_saves_and_roundtrips() {
        let mut st = state_with(&DeviceId::lan("a"));
        assert!(st.settings.updates.auto_check);
        let fx = update(&mut st, Msg::SetAutoUpdates(false));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(!st.to_config().updates.auto_check);
        assert!(update(&mut st, Msg::SetAutoUpdates(false)).is_empty());
    }

    #[test]
    fn the_daily_check_runs_only_when_enabled_and_due() {
        let mut st = state_with(&DeviceId::lan("a"));
        let now = 2_000_000_000;
        let fx = update(&mut st, Msg::AutoUpdateTick(now));
        assert!(matches!(fx.as_slice(), [Effect::CheckUpdate(false)]));
        assert_eq!(st.update, UpdateStatus::Checking);
        // Already checking.
        assert!(update(&mut st, Msg::AutoUpdateTick(now)).is_empty());

        let mut st = state_with(&DeviceId::lan("a"));
        st.settings.updates.last_check = Some(now - 60);
        assert!(update(&mut st, Msg::AutoUpdateTick(now)).is_empty());
        st.settings.updates.last_check = Some(now - 90_000);
        assert!(!update(&mut st, Msg::AutoUpdateTick(now)).is_empty());

        let mut st = state_with(&DeviceId::lan("a"));
        st.settings.updates.auto_check = false;
        assert!(update(&mut st, Msg::AutoUpdateTick(now)).is_empty());
        assert_eq!(st.update, UpdateStatus::Idle);
    }

    #[test]
    fn a_ready_update_is_rechecked_and_replaced_only_by_a_newer_release() {
        let now = 2_000_000_000;
        let ready = || UpdateStatus::Ready(release("9.9.9"), staged("9.9.9"));
        let mut st = state_with(&DeviceId::lan("a"));
        st.update = ready();
        // The tick checks without dropping the staged update, once at a time.
        let fx = update(&mut st, Msg::AutoUpdateTick(now));
        assert!(matches!(fx.as_slice(), [Effect::CheckUpdate(false)]));
        assert_eq!(st.update, ready());
        assert!(update(&mut st, Msg::AutoUpdateTick(now)).is_empty());

        // The same release, an older one, up to date or an error: still ready.
        for result in [
            Err(UpdateError::Offline),
            Ok(CheckOutcome::Available(release("9.9.9"))),
            Ok(CheckOutcome::Available(release("9.9.1"))),
            Ok(CheckOutcome::UpToDate),
        ] {
            st.settings.updates.last_check = None;
            update(&mut st, Msg::AutoUpdateTick(now));
            assert!(st.recheck);
            update(&mut st, checked(false, now, result));
            assert!(!st.recheck);
            assert_eq!(st.update, ready());
        }
        assert_eq!(st.settings.updates.last_check, Some(now));
        // A result nobody asked for changes nothing.
        let stray = checked(false, now, Ok(CheckOutcome::Available(release("10.0.0"))));
        assert!(update(&mut st, stray).is_empty());
        assert_eq!(st.update, ready());

        // A newer release replaces the staged one in the background.
        st.settings.updates.last_check = None;
        update(&mut st, Msg::AutoUpdateTick(now));
        let fx = update(
            &mut st,
            checked(false, now, Ok(CheckOutcome::Available(release("10.0.0")))),
        );
        assert!(matches!(
            fx.as_slice(),
            [Effect::SaveConfig, Effect::DownloadUpdate(r)] if r.version.to_string() == "10.0.0"
        ));
        assert!(matches!(
            &st.update,
            UpdateStatus::Downloading { release, install: false, .. }
                if release.version.to_string() == "10.0.0"
        ));

        // Without background downloads it is offered instead; a skipped one is not.
        let mut st = state_with(&DeviceId::lan("a"));
        st.settings.updates.auto_download = false;
        st.update = ready();
        update(&mut st, Msg::AutoUpdateTick(now));
        update(
            &mut st,
            checked(false, now, Ok(CheckOutcome::Available(release("10.0.0")))),
        );
        assert!(matches!(st.update, UpdateStatus::Available(_)));
        assert!(!st.banners.is_empty());

        let mut st = state_with(&DeviceId::lan("a"));
        st.settings.updates.skipped = Some("10.0.0".into());
        st.update = ready();
        update(&mut st, Msg::AutoUpdateTick(now));
        update(
            &mut st,
            checked(false, now, Ok(CheckOutcome::Available(release("10.0.0")))),
        );
        assert_eq!(st.update, ready());
    }

    fn checked(manual: bool, now: i64, result: Result<CheckOutcome, UpdateError>) -> Msg {
        Msg::UpdateChecked {
            manual,
            now,
            metered: false,
            result,
        }
    }

    fn staged(version: &str) -> crate::update::VerifiedMsi {
        crate::update::VerifiedMsi {
            path: PathBuf::from(format!(r"E:\data\updates\Peeper-{version}-x64.msi")),
            size: 3,
            sha256: "ab".repeat(32),
        }
    }

    #[test]
    fn a_manual_check_shows_every_outcome_and_remembers_the_time() {
        let mut st = state_with(&DeviceId::lan("a"));
        let fx = update(&mut st, Msg::CheckForUpdates);
        assert!(matches!(fx.as_slice(), [Effect::CheckUpdate(true)]));
        assert!(update(&mut st, Msg::CheckForUpdates).is_empty());
        let fx = update(&mut st, checked(true, 42, Ok(CheckOutcome::UpToDate)));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(st.update, UpdateStatus::UpToDate);
        assert_eq!(st.settings.updates.last_check, Some(42));

        update(&mut st, Msg::CheckForUpdates);
        update(&mut st, checked(true, 42, Ok(CheckOutcome::NoReleases)));
        assert_eq!(st.update, UpdateStatus::NoReleases);

        // A manual check that finds a release offers it and downloads nothing yet.
        update(&mut st, Msg::CheckForUpdates);
        let fx = update(
            &mut st,
            checked(true, 42, Ok(CheckOutcome::Available(release("9.9.9")))),
        );
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(matches!(st.update, UpdateStatus::Available(_)));

        // A failure shows, and does not count as a check.
        st.update = UpdateStatus::Idle;
        st.settings.updates.last_check = None;
        update(&mut st, Msg::CheckForUpdates);
        let fx = update(&mut st, checked(true, 42, Err(UpdateError::RateLimited)));
        assert!(fx.is_empty());
        assert_eq!(st.update, UpdateStatus::Failed(UpdateError::RateLimited));
        assert_eq!(st.settings.updates.last_check, None);
        // A manual check may start again after a failure.
        assert!(!update(&mut st, Msg::CheckForUpdates).is_empty());
    }

    #[test]
    fn an_automatic_check_downloads_a_release_in_the_background() {
        let mut st = state_with(&DeviceId::lan("a"));
        assert!(st.settings.updates.auto_download);
        update(&mut st, Msg::AutoUpdateTick(7));
        update(&mut st, checked(false, 7, Err(UpdateError::Offline)));
        assert_eq!(st.update, UpdateStatus::Idle);
        assert!(st.banners.is_empty());

        update(&mut st, Msg::AutoUpdateTick(7));
        let fx = update(
            &mut st,
            checked(false, 7, Ok(CheckOutcome::Available(release("9.9.9")))),
        );
        assert!(matches!(
            fx.as_slice(),
            [Effect::SaveConfig, Effect::DownloadUpdate(r)] if r.version.to_string() == "9.9.9"
        ));
        assert!(matches!(
            st.update,
            UpdateStatus::Downloading {
                install: false,
                done: 0,
                ..
            }
        ));
        // Silent until the file is ready.
        assert!(st.banners.is_empty());
        update(&mut st, Msg::UpdateProgress(5));
        assert!(matches!(
            st.update,
            UpdateStatus::Downloading { done: 5, .. }
        ));

        let fx = update(&mut st, Msg::UpdateDownloaded(Ok(staged("9.9.9"))));
        assert!(matches!(fx.as_slice(), [Effect::UpdateReadyToast(v)] if v == "9.9.9"));
        assert!(matches!(st.update, UpdateStatus::Ready(..)));
        assert_eq!(st.banners.len(), 1);
        assert!(st.banners[0].text.contains("9.9.9"));
        // While an update waits, the ticker still checks (once at a time) and keeps it staged.
        st.settings.updates.last_check = None;
        let fx = update(&mut st, Msg::AutoUpdateTick(99_999_999));
        assert!(matches!(fx.as_slice(), [Effect::CheckUpdate(false)]));
        assert!(matches!(st.update, UpdateStatus::Ready(..)));
        assert!(update(&mut st, Msg::AutoUpdateTick(99_999_999)).is_empty());
    }

    #[test]
    fn eco_mode_a_metered_link_or_the_switch_keep_the_download_for_later() {
        let found = |st: &mut AppState, metered: bool| {
            update(st, Msg::AutoUpdateTick(7));
            update(
                st,
                Msg::UpdateChecked {
                    manual: false,
                    now: 7,
                    metered,
                    result: Ok(CheckOutcome::Available(release("9.9.9"))),
                },
            )
        };
        let mut eco = state_with(&DeviceId::lan("a"));
        eco.settings.eco = true;
        let mut off = state_with(&DeviceId::lan("a"));
        off.settings.updates.auto_download = false;
        let mut metered = state_with(&DeviceId::lan("a"));
        for (st, m) in [(&mut eco, false), (&mut off, false), (&mut metered, true)] {
            let fx = found(st, m);
            assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
            assert!(matches!(st.update, UpdateStatus::Available(_)));
            assert_eq!(st.banners.len(), 1);
            assert!(st.banners[0].text.contains("9.9.9"));
        }
    }

    #[test]
    fn a_failed_background_download_stays_an_offer() {
        let mut st = state_with(&DeviceId::lan("a"));
        st.update = UpdateStatus::Downloading {
            release: release("9.9.9"),
            done: 4,
            install: false,
        };
        assert!(update(&mut st, Msg::UpdateDownloaded(Err(UpdateError::Offline))).is_empty());
        assert!(matches!(st.update, UpdateStatus::Available(_)));
        assert!(st.banners.is_empty());
    }

    #[test]
    fn a_background_download_refused_for_its_signature_is_not_offered_again() {
        for e in [
            UpdateError::BadSignature,
            UpdateError::MissingSignature,
            UpdateError::NoReleaseKey,
        ] {
            let mut st = state_with(&DeviceId::lan("a"));
            st.update = UpdateStatus::Downloading {
                release: release("9.9.9"),
                done: 4,
                install: false,
            };
            assert!(update(&mut st, Msg::UpdateDownloaded(Err(e.clone()))).is_empty());
            // The refusal stays visible with its reason; the dialog links the release page.
            assert_eq!(st.update, UpdateStatus::Failed(e.clone()));
            assert_eq!(st.banners.len(), 1);
            assert_eq!(st.banners[0].kind, BannerKind::Warning);
            assert_eq!(st.banners[0].text, crate::i18n::update_failed(&e));
        }
    }

    #[test]
    fn a_stray_check_result_is_ignored() {
        let mut st = state_with(&DeviceId::lan("a"));
        let fx = update(&mut st, checked(true, 1, Ok(CheckOutcome::UpToDate)));
        assert!(fx.is_empty());
        assert_eq!(st.update, UpdateStatus::Idle);
    }

    #[test]
    fn download_then_install_walks_the_states_and_stops_on_failure() {
        let mut st = state_with(&DeviceId::lan("a"));
        // Nothing to download yet.
        assert!(update(&mut st, Msg::DownloadUpdate).is_empty());
        st.update = UpdateStatus::Available(release("9.9.9"));
        let fx = update(&mut st, Msg::DownloadUpdate);
        assert!(
            matches!(fx.as_slice(), [Effect::DownloadUpdate(r)] if r.msi.name.contains("9.9.9"))
        );
        assert!(matches!(
            st.update,
            UpdateStatus::Downloading { install: true, .. }
        ));
        // A second press while downloading does nothing.
        assert!(update(&mut st, Msg::DownloadUpdate).is_empty());

        let msi = staged("9.9.9");
        let fx = update(&mut st, Msg::UpdateDownloaded(Ok(msi.clone())));
        assert!(matches!(fx.as_slice(), [Effect::InstallUpdate(m)] if *m == msi));
        assert_eq!(st.update, UpdateStatus::Installing);

        let mut st = state_with(&DeviceId::lan("a"));
        st.update = UpdateStatus::Downloading {
            release: release("9.9.9"),
            done: 0,
            install: true,
        };
        let fx = update(
            &mut st,
            Msg::UpdateDownloaded(Err(UpdateError::HashMismatch)),
        );
        assert!(fx.is_empty());
        assert_eq!(st.update, UpdateStatus::Failed(UpdateError::HashMismatch));
        // A download that nobody asked for never installs.
        assert!(update(&mut st, Msg::UpdateDownloaded(Ok(msi))).is_empty());
        assert_eq!(st.update, UpdateStatus::Failed(UpdateError::HashMismatch));
    }

    #[test]
    fn install_during_a_background_download_installs_when_it_ends() {
        let mut st = state_with(&DeviceId::lan("a"));
        st.update = UpdateStatus::Downloading {
            release: release("9.9.9"),
            done: 1,
            install: false,
        };
        assert!(update(&mut st, Msg::DownloadUpdate).is_empty());
        let fx = update(&mut st, Msg::UpdateDownloaded(Ok(staged("9.9.9"))));
        assert!(matches!(fx.as_slice(), [Effect::InstallUpdate(_)]));
        assert_eq!(st.update, UpdateStatus::Installing);
    }

    #[test]
    fn install_and_restart_starts_a_ready_update_once() {
        let mut st = state_with(&DeviceId::lan("a"));
        // Nothing staged: nothing happens.
        assert!(update(&mut st, Msg::InstallUpdate).is_empty());
        st.update = UpdateStatus::Ready(release("9.9.9"), staged("9.9.9"));
        let fx = update(&mut st, Msg::InstallUpdate);
        assert!(matches!(fx.as_slice(), [Effect::InstallUpdate(m)] if *m == staged("9.9.9")));
        assert_eq!(st.update, UpdateStatus::Installing);
        assert!(update(&mut st, Msg::InstallUpdate).is_empty());
        // "Download and install" on a ready update installs it too.
        st.update = UpdateStatus::Ready(release("9.9.9"), staged("9.9.9"));
        assert!(matches!(
            update(&mut st, Msg::DownloadUpdate).as_slice(),
            [Effect::InstallUpdate(_)]
        ));
    }

    #[test]
    fn skip_this_version_persists_and_only_a_newer_release_is_offered_again() {
        let mut st = state_with(&DeviceId::lan("a"));
        // Nothing offered: nothing to skip.
        assert!(update(&mut st, Msg::SkipUpdate).is_empty());

        st.update = UpdateStatus::Ready(release("9.9.9"), staged("9.9.9"));
        st.banners.push(Banner {
            kind: BannerKind::Info,
            text: crate::i18n::update_ready("9.9.9"),
        });
        st.dialogs.open = Some(Dialog::Update);
        let fx = update(&mut st, Msg::SkipUpdate);
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(st.update, UpdateStatus::Idle);
        assert_eq!(st.dialogs.open, None);
        assert!(st.banners.is_empty());
        assert_eq!(st.to_config().updates.skipped.as_deref(), Some("9.9.9"));

        let auto = |st: &mut AppState, version: &str| {
            st.settings.updates.last_check = None;
            update(st, Msg::AutoUpdateTick(7));
            update(
                st,
                checked(false, 7, Ok(CheckOutcome::Available(release(version)))),
            )
        };
        // The skipped release (or an older one) stays quiet: no download, no banner.
        for v in ["9.9.9", "9.9.8"] {
            let fx = auto(&mut st, v);
            assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
            assert_eq!(st.update, UpdateStatus::Idle);
            assert!(st.banners.is_empty());
        }
        // A manual check still shows it.
        update(&mut st, Msg::CheckForUpdates);
        update(
            &mut st,
            checked(true, 8, Ok(CheckOutcome::Available(release("9.9.9")))),
        );
        assert!(matches!(st.update, UpdateStatus::Available(_)));
        // A newer release is offered again.
        st.update = UpdateStatus::Idle;
        let fx = auto(&mut st, "9.10.0");
        assert!(matches!(
            fx.as_slice(),
            [Effect::SaveConfig, Effect::DownloadUpdate(_)]
        ));

        // Skipping during a background download drops its result.
        let fx = update(&mut st, Msg::SkipUpdate);
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(st.settings.updates.skipped.as_deref(), Some("9.10.0"));
        assert!(update(&mut st, Msg::UpdateDownloaded(Ok(staged("9.10.0")))).is_empty());
        assert_eq!(st.update, UpdateStatus::Idle);
    }

    #[test]
    fn a_dev_build_never_downloads_or_installs_an_update() {
        let mut st = state_with(&DeviceId::lan("a"));
        st.dev_build = true;
        update(&mut st, Msg::AutoUpdateTick(7));
        let fx = update(
            &mut st,
            checked(false, 7, Ok(CheckOutcome::Available(release("9.9.9")))),
        );
        // Offered with a banner, not fetched in the background.
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(matches!(st.update, UpdateStatus::Available(_)));
        assert!(update(&mut st, Msg::DownloadUpdate).is_empty());
        assert!(matches!(st.update, UpdateStatus::Available(_)));
        st.update = UpdateStatus::Ready(release("9.9.9"), staged("9.9.9"));
        assert!(update(&mut st, Msg::InstallUpdate).is_empty());
        assert!(update(&mut st, Msg::DownloadUpdate).is_empty());
        assert!(matches!(st.update, UpdateStatus::Ready(..)));
    }

    #[test]
    fn the_update_dialog_opens_from_the_toast_and_brings_the_window_up() {
        let mut st = state_with(&DeviceId::lan("a"));
        st.notifications.open = true;
        let fx = update(&mut st, Msg::OpenUpdate);
        assert!(matches!(fx.as_slice(), [Effect::ActivateWindow]));
        assert_eq!(st.dialogs.open, Some(Dialog::Update));
        assert!(!st.notifications.open);
    }

    #[test]
    fn background_download_setting_saves_and_roundtrips() {
        let mut st = state_with(&DeviceId::lan("a"));
        let fx = update(&mut st, Msg::SetAutoDownload(false));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(!st.to_config().updates.auto_download);
        assert!(update(&mut st, Msg::SetAutoDownload(false)).is_empty());
    }

    #[test]
    fn the_install_report_shows_once_as_a_banner() {
        use crate::update::{InstallReport, InstallResult, Version};
        let report = |version: Version, result| InstallReport {
            version,
            result,
            log: PathBuf::from(r"E:\data\logs\update.log"),
            error: None,
        };
        let mut st = state_with(&DeviceId::lan("a"));
        let ok = report(Version::current(), InstallResult::Installed);
        update(&mut st, Msg::UpdateInstalled(ok.clone()));
        update(&mut st, Msg::UpdateInstalled(ok));
        assert_eq!(st.banners.len(), 1);
        assert_eq!(st.banners[0].kind, BannerKind::Success);

        let mut st = state_with(&DeviceId::lan("a"));
        update(
            &mut st,
            Msg::UpdateInstalled(report(Version::current(), InstallResult::Failed(1603))),
        );
        assert_eq!(st.banners[0].kind, BannerKind::Error);
        assert!(st.banners[0].text.contains("1603"));
        assert!(st.banners[0].text.contains("update.log"));

        // Exit code 3010: installed, but Windows must restart; not shown as plain "Updated".
        let mut st = state_with(&DeviceId::lan("a"));
        let restart = report(Version::current(), InstallResult::RestartNeeded);
        update(&mut st, Msg::UpdateInstalled(restart));
        assert_eq!(st.banners[0].kind, BannerKind::Warning);
        assert!(st.banners[0].text.contains("Windows"));
        assert!(st.banners[0].text.contains(&Version::current().to_string()));

        for (result, kind) in [
            (InstallResult::FolderBusy, BannerKind::Warning),
            (InstallResult::Unverified, BannerKind::Error),
        ] {
            let mut st = state_with(&DeviceId::lan("a"));
            update(
                &mut st,
                Msg::UpdateInstalled(report(Version::current(), result)),
            );
            assert_eq!(st.banners[0].kind, kind);
        }
    }

    #[test]
    fn a_sidebar_bridge_opens_accounts_and_bridges_on_its_card() {
        let mut st = state_with(&DeviceId::lan("a"));
        st.notifications.open = true;
        assert!(update(&mut st, Msg::OpenBridge("ezviz".into())).is_empty());
        assert_eq!(st.dialogs.open, Some(Dialog::Bridges));
        assert_eq!(st.dialogs.bridge_focus.as_deref(), Some("ezviz"));
        assert!(!st.notifications.open);
        // The plain entry points focus the first card again.
        update(&mut st, Msg::OpenBridges);
        assert_eq!(st.dialogs.bridge_focus, None);
        // Closing the dialog forgets the target too.
        update(&mut st, Msg::OpenBridge("imou".into()));
        update(&mut st, Msg::CloseDialog);
        assert_eq!(st.dialogs.open, None);
        assert_eq!(st.dialogs.bridge_focus, None);
    }

    #[test]
    fn about_opens_as_a_dialog() {
        let mut st = state_with(&DeviceId::lan("a"));
        update(&mut st, Msg::OpenAbout);
        assert_eq!(st.dialogs.open, Some(Dialog::About));
        assert!(matches!(
            update(&mut st, Msg::OpenNotices).as_slice(),
            [Effect::OpenNotices]
        ));
    }
    #[test]
    fn system_title_bar_setting_saves_and_roundtrips() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        assert!(!st.settings.system_title_bar);
        let fx = update(&mut st, Msg::SetSystemTitleBar(true));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(st.settings.system_title_bar);
        assert!(st.to_config().ui.system_title_bar);
    }

    #[test]
    fn popups_on_top_defaults_to_off_saves_and_roundtrips() {
        let mut st = state_with(&DeviceId::lan("a"));
        assert!(
            !st.settings.popups_on_top,
            "default is raise-on-arrival only"
        );
        assert!(!st.to_config().ui.popups_on_top);
        let fx = update(&mut st, Msg::SetPopupsOnTop(true));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(st.settings.popups_on_top);
        assert!(st.to_config().ui.popups_on_top);
        // The saved config loads back with the setting on.
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let again = AppState::new(&dir, &st.to_config(), Layout::default());
        assert!(again.settings.popups_on_top);
    }

    #[test]
    fn eco_defaults_to_off_saves_and_roundtrips() {
        let mut st = state_with(&DeviceId::lan("a"));
        assert!(!st.settings.eco, "eco is opt-in");
        assert!(!st.to_config().performance.eco);
        let fx = update(&mut st, Msg::SetEco(true));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(st.settings.eco);
        assert!(st.to_config().performance.eco);
        // Setting the same value again saves nothing.
        assert!(update(&mut st, Msg::SetEco(true)).is_empty());
        // The saved config loads back with eco on.
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let again = AppState::new(&dir, &st.to_config(), Layout::default());
        assert!(again.settings.eco);
        let fx = update(&mut st, Msg::SetEco(false));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(!st.to_config().performance.eco);
    }

    #[test]
    fn mcp_switches_default_to_off_save_and_roundtrip() {
        let mut st = state_with(&DeviceId::lan("a"));
        assert!(!st.settings.mcp_allow && !st.settings.mcp_control, "opt-in");
        assert!(!st.to_config().mcp.allow && !st.to_config().mcp.control);
        let fx = update(&mut st, Msg::SetMcpAllow(true));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(update(&mut st, Msg::SetMcpAllow(true)).is_empty());
        let fx = update(&mut st, Msg::SetMcpControl(true));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(update(&mut st, Msg::SetMcpControl(true)).is_empty());
        let cfg = st.to_config();
        assert!(cfg.mcp.allow && cfg.mcp.control);
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let again = AppState::new(&dir, &cfg, Layout::default());
        assert!(again.settings.mcp_allow && again.settings.mcp_control);
    }

    #[test]
    fn mcp_confirmation_saves_and_survives_reload() {
        let mut st = state_with(&DeviceId::lan("a"));
        assert_eq!(st.settings.mcp_confirmation, McpConfirmation::Control);
        assert!(matches!(
            update(&mut st, Msg::SetMcpConfirmation(McpConfirmation::All)).as_slice(),
            [Effect::SaveConfig]
        ));
        assert!(update(&mut st, Msg::SetMcpConfirmation(McpConfirmation::All)).is_empty());

        let cfg = st.to_config();
        assert_eq!(cfg.mcp.confirmation, McpConfirmation::All);
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let again = AppState::new(&dir, &cfg, Layout::default());
        assert_eq!(again.settings.mcp_confirmation, McpConfirmation::All);
    }

    #[test]
    fn allowing_agents_chooses_a_port_once_and_keeps_it() {
        let mut st = state_with(&DeviceId::lan("a"));
        assert_eq!(
            st.settings.mcp_http_port, 0,
            "no port until agents are allowed"
        );
        let fx = update(&mut st, Msg::SetMcpAllow(true));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        let port = st.settings.mcp_http_port;
        assert!(port >= 49152, "chosen once from the dynamic range: {port}");
        update(&mut st, Msg::SetMcpAllow(false));
        update(&mut st, Msg::SetMcpAllow(true));
        assert_eq!(st.settings.mcp_http_port, port, "never changed silently");

        let cfg = st.to_config();
        assert!(cfg.mcp.allow && cfg.mcp.http && cfg.mcp.http_port == port);
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let again = AppState::new(&dir, &cfg, Layout::default());
        assert!(again.settings.mcp_allow && again.settings.mcp_http_port == port);
        assert!(!again.mcp_migrated_off);
    }

    #[test]
    fn an_old_config_that_allowed_agents_without_http_starts_with_access_off_once() {
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let mut old = Config::default();
        old.mcp.allow = true;
        old.mcp.control = true;
        old.mcp.http = false;
        let st = AppState::new(&dir, &old, Layout::default());
        assert!(
            !st.settings.mcp_allow && !st.settings.mcp_control,
            "no port by surprise"
        );
        assert!(st.mcp_migrated_off, "the user is told why");
        let saved = st.to_config();
        assert!(!saved.mcp.allow && !saved.mcp.http);
        let next = AppState::new(&dir, &saved, Layout::default());
        assert!(!next.mcp_migrated_off, "told once");

        old.mcp.http = true;
        old.mcp.http_port = 51_234;
        let kept = AppState::new(&dir, &old, Layout::default());
        assert!(kept.settings.mcp_allow && kept.settings.mcp_control);
        assert!(!kept.mcp_migrated_off, "HTTP was already agreed to");
    }

    #[test]
    fn a_config_that_allows_agents_without_a_port_counts_as_off() {
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let mut odd = Config::default();
        odd.mcp.allow = true;
        odd.mcp.control = true;
        odd.mcp.http = true;
        odd.mcp.http_port = 0;
        let mut st = AppState::new(&dir, &odd, Layout::default());
        assert!(
            !st.settings.mcp_allow && !st.settings.mcp_control,
            "the switch never shows on while nothing listens"
        );
        assert!(st.mcp_migrated_off, "the user is told access is off");
        let saved = st.to_config();
        assert!(!saved.mcp.allow && !saved.mcp.control);
        update(&mut st, Msg::SetMcpAllow(true));
        assert!(
            st.settings.mcp_http_port >= 49152,
            "turning it on picks a port"
        );
    }

    #[test]
    fn a_new_port_is_offered_on_request_and_differs() {
        let mut st = state_with(&DeviceId::lan("a"));
        assert!(
            update(&mut st, Msg::McpHttpNewPort).is_empty(),
            "agents are not allowed"
        );
        update(&mut st, Msg::SetMcpAllow(true));
        let old = st.settings.mcp_http_port;
        let fx = update(&mut st, Msg::McpHttpNewPort);
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_ne!(st.settings.mcp_http_port, old);
    }

    #[test]
    fn regenerating_the_token_bumps_the_epoch_only_while_agents_are_allowed() {
        let mut st = state_with(&DeviceId::lan("a"));
        update(&mut st, Msg::McpHttpRegenerate);
        assert_eq!(st.mcp_http_epoch, 0);
        update(&mut st, Msg::SetMcpAllow(true));
        update(&mut st, Msg::McpHttpRegenerate);
        assert_eq!(st.mcp_http_epoch, 1);
    }

    #[test]
    fn turning_agent_access_off_also_turns_control_off() {
        let mut st = state_with(&DeviceId::lan("a"));
        update(&mut st, Msg::SetMcpAllow(true));
        update(&mut st, Msg::SetMcpControl(true));
        let fx = update(&mut st, Msg::SetMcpAllow(false));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(!st.settings.mcp_allow && !st.settings.mcp_control);
        // Turning access on again does not bring control back.
        update(&mut st, Msg::SetMcpAllow(true));
        assert!(!st.settings.mcp_control);
    }

    #[test]
    fn list_mode_defaults_to_list_saves_once_and_roundtrips() {
        let mut st = state_with(&DeviceId::lan("a"));
        assert_eq!(st.settings.list_mode, ListMode::List);
        // Picking the mode already on screen saves nothing.
        assert!(update(&mut st, Msg::SetListMode(ListMode::List)).is_empty());
        let fx = update(&mut st, Msg::SetListMode(ListMode::Cards));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(st.settings.list_mode, ListMode::Cards);
        assert_eq!(st.to_config().ui.list_mode, ListMode::Cards);
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let back = AppState::new(&dir, &st.to_config(), Layout::default());
        assert_eq!(back.settings.list_mode, ListMode::Cards);
    }

    #[test]
    fn preset_view_mode_defaults_to_cards_saves_once_and_roundtrips() {
        let mut st = state_with(&DeviceId::lan("a"));
        assert_eq!(st.settings.preset_view_mode, PresetViewMode::Cards);
        // Picking the mode already on screen saves nothing.
        assert!(update(&mut st, Msg::SetPresetViewMode(PresetViewMode::Cards)).is_empty());
        for mode in [PresetViewMode::List, PresetViewMode::Table] {
            let fx = update(&mut st, Msg::SetPresetViewMode(mode));
            assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
            assert_eq!(st.settings.preset_view_mode, mode);
            assert_eq!(st.to_config().ui.preset_view_mode, mode);
            let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
            let back = AppState::new(&dir, &st.to_config(), Layout::default());
            assert_eq!(back.settings.preset_view_mode, mode);
        }
    }

    #[test]
    fn accent_setting_defaults_to_blue_saves_and_roundtrips() {
        let mut st = state_with(&DeviceId::lan("a"));
        assert_eq!(st.settings.accent, AccentPref::Blue);
        let fx = update(&mut st, Msg::SetAccent(AccentPref::Rose));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(st.settings.accent, AccentPref::Rose);
        assert_eq!(st.to_config().ui.accent, AccentPref::Rose);
    }

    #[test]
    fn area_messages_reach_the_editor_and_drop_unknown_cameras() {
        use camdeck_core::area::{DetectionArea, DetectionZone};

        let id = DeviceId::lan("cam-area");
        let mut st = state_with(&id);
        let fx = update(&mut st, Msg::Area(AreaMsg::Edit(id.clone())));
        assert!(matches!(fx.as_slice(), [Effect::AreaRead(d)] if d == &id));
        let area = DetectionArea::new(DetectionZone::Motion, 2, 2).unwrap();
        update(&mut st, Msg::Area(AreaMsg::Read(id.clone(), Ok(area))));
        update(&mut st, Msg::Area(AreaMsg::Fill(true)));
        let fx = update(&mut st, Msg::Area(AreaMsg::Save));
        assert!(
            matches!(fx.as_slice(), [Effect::AreaSet(d, a, 1)] if d == &id && a.active_count() == 4)
        );
        // Removing the camera closes its editor.
        update(&mut st, Msg::RemoveCamera(id.clone()));
        assert!(st.area.editor().is_none());
        let gone = DeviceId::lan("gone");
        assert!(update(&mut st, Msg::Area(AreaMsg::Toggle(gone.clone()))).is_empty());
        assert!(!st.area.shown(&gone));
    }

    #[test]
    fn cam_settings_optimistic_set_rollback_and_banner() {
        use camdeck_core::caps::{CameraSettingKey, CameraSettingValue, NightVisionMode};

        let id = DeviceId::lan("cam-det");
        let mut st = state_with(&id);

        let fx = update(&mut st, Msg::CamSettings(CamSettingsMsg::Open(id.clone())));
        assert!(matches!(fx.as_slice(), [Effect::CamSettingsRead(d)] if d == &id));

        update(
            &mut st,
            Msg::CamSettings(CamSettingsMsg::Read(
                id.clone(),
                CameraSettingKey::NightVision,
                Some(CameraSettingValue::NightVision(NightVisionMode::Smart)),
            )),
        );
        let fx = update(
            &mut st,
            Msg::CamSettings(CamSettingsMsg::Set(
                id.clone(),
                CameraSettingKey::NightVision,
                CameraSettingValue::NightVision(NightVisionMode::Color),
            )),
        );
        let seq = match fx.as_slice() {
            [
                Effect::CamSettingsSet(
                    d,
                    CameraSettingKey::NightVision,
                    CameraSettingValue::NightVision(NightVisionMode::Color),
                    seq,
                ),
            ] if d == &id => *seq,
            other => panic!("unexpected effects: {other:?}"),
        };
        assert_eq!(
            st.cam_settings.night_vision(&id),
            Some(NightVisionMode::Color)
        );

        // Failure rolls back to Smart and pushes one error banner.
        update(
            &mut st,
            Msg::CamSettings(CamSettingsMsg::Done(
                id.clone(),
                CameraSettingKey::NightVision,
                seq,
                None,
            )),
        );
        assert_eq!(
            st.cam_settings.night_vision(&id),
            Some(NightVisionMode::Smart)
        );
        assert!(
            st.banners.iter().any(|b| b.kind == BannerKind::Error),
            "rollback must surface an error banner"
        );
    }

    #[test]
    fn siren_confirm_watches_expiry_and_clears_indicator() {
        use camdeck_core::caps::QuickControl;

        let id = DeviceId::lan("cam-siren");
        let mut st = state_with(&id);

        update(
            &mut st,
            Msg::Quick(QuickMsg::Set(id.clone(), QuickControl::Siren, true)),
        );
        let fx = update(&mut st, Msg::Quick(QuickMsg::ConfirmSiren));
        let set_seq = fx
            .iter()
            .find_map(|e| match e {
                Effect::QuickSet(d, QuickControl::Siren, true, seq) if d == &id => Some(*seq),
                _ => None,
            })
            .expect("ConfirmSiren emits QuickSet");
        assert!(st.quick.siren_on(&id));

        let fx = update(
            &mut st,
            Msg::Quick(QuickMsg::Done(
                id.clone(),
                QuickControl::Siren,
                set_seq,
                Some(true),
            )),
        );
        let watch_seq = fx
            .iter()
            .find_map(|e| match e {
                Effect::QuickWatchSiren(d, seq, delay) if d == &id && !delay.is_zero() => {
                    Some(*seq)
                }
                _ => None,
            })
            .expect("Done(Siren, true) emits QuickWatchSiren");
        assert_eq!(set_seq, watch_seq);
        assert!(st.quick.siren_on(&id));

        update(
            &mut st,
            Msg::Quick(QuickMsg::SirenElapsed(id.clone(), watch_seq)),
        );
        assert!(!st.quick.siren_on(&id));
    }

    fn open_playback_on(st: &mut AppState, id: &DeviceId) {
        update(
            st,
            Msg::OpenPlayback {
                device: id.clone(),
                day: (2026, 11, 24),
                day_start_unix: 1_700_000_000,
            },
        );
        update(
            st,
            Msg::PlaybackSegmentsLoaded {
                request_id: 1,
                result: Ok(vec![(1_700_001_000, 1_700_002_000)]),
            },
        );
    }

    fn open_unlisted(st: &mut AppState, id: &DeviceId) {
        update(
            st,
            Msg::OpenPlayback {
                device: id.clone(),
                day: (2026, 11, 24),
                day_start_unix: 1_700_000_000,
            },
        );
    }

    fn loaded(request_id: u64, segs: Vec<(i64, i64)>) -> Msg {
        Msg::PlaybackSegmentsLoaded {
            request_id,
            result: Ok(segs),
        }
    }

    #[test]
    fn an_alarm_opened_before_the_list_plays_when_the_list_arrives() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        open_unlisted(&mut st, &id);
        update(&mut st, Msg::PlaybackAlarm(1_700_001_200));
        assert!(st.playback.as_ref().unwrap().playing.is_none());
        let fx = update(&mut st, loaded(1, vec![(1_700_001_000, 1_700_002_000)]));
        assert!(matches!(
            fx.last(),
            Some(Effect::PlaybackOpen {
                from_unix: 1_700_001_195,
                to_unix: 1_700_002_000,
                ..
            })
        ));
        assert_eq!(
            st.playback.as_ref().unwrap().playing,
            Some((1_700_001_195, 1_700_002_000))
        );
    }

    #[test]
    fn an_event_plays_from_a_few_seconds_before_but_never_before_its_recording() {
        use crate::ui::playback::event_target;
        let segs = [(1_700_001_000, 1_700_002_000)];
        assert_eq!(
            event_target(&segs, 1_700_001_200),
            Some((1_700_001_195, 1_700_002_000))
        );
        // Two seconds into the recording: the pre-roll stops at its start.
        assert_eq!(
            event_target(&segs, 1_700_001_002),
            Some((1_700_001_000, 1_700_002_000))
        );
        assert_eq!(event_target(&segs, 1_700_090_000), None);
    }

    #[test]
    fn the_lead_in_reaches_back_into_an_adjacent_or_overlapping_segment_only() {
        use crate::ui::playback::event_target;
        // Touching, 1 s apart and overlapping segments are one recording.
        for (segs, end) in [
            ([(1000, 2000), (2000, 3000)], 3000),
            ([(1000, 2000), (2001, 3000)], 3000),
            // Overlap: the first segment holding the event gives the end.
            ([(1000, 2100), (2000, 3000)], 2100),
        ] {
            assert_eq!(event_target(&segs, 2002), Some((1997, end)), "{segs:?}");
        }
        // A gap larger than the tolerance stops the lead-in at the event's own segment.
        let far = [(1000, 2000), (2100, 3000)];
        assert_eq!(event_target(&far, 2102), Some((2100, 3000)));
        // A chain of adjacent segments is one recording, but the lead-in is still 5 s.
        let chain = [(1000, 1003), (1003, 1006), (1006, 1100)];
        assert_eq!(event_target(&chain, 1007), Some((1002, 1100)));
    }

    #[test]
    fn an_alarm_arriving_after_the_list_plays_at_once() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        open_playback_on(&mut st, &id);
        assert!(st.playback.as_ref().unwrap().playing.is_none());
        let fx = update(&mut st, Msg::PlaybackAlarm(1_700_001_200));
        assert!(matches!(fx.last(), Some(Effect::PlaybackOpen { .. })));
        // A second alarm message does not restart what already plays.
        assert!(update(&mut st, Msg::PlaybackAlarm(1_700_001_300)).is_empty());
    }

    #[test]
    fn an_alarm_between_recordings_snaps_forward_and_far_ones_do_not_play() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        open_unlisted(&mut st, &id);
        update(&mut st, Msg::PlaybackAlarm(1_700_000_900));
        update(&mut st, loaded(1, vec![(1_700_001_000, 1_700_002_000)]));
        assert_eq!(
            st.playback.as_ref().unwrap().playing,
            Some((1_700_001_000, 1_700_002_000))
        );

        open_unlisted(&mut st, &id);
        update(&mut st, Msg::PlaybackAlarm(1_700_050_000));
        let fx = update(&mut st, loaded(2, vec![(1_700_001_000, 1_700_002_000)]));
        assert!(fx.is_empty());
        assert!(st.playback.as_ref().unwrap().playing.is_none());
    }

    #[test]
    fn no_alarm_means_no_autoplay() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        open_unlisted(&mut st, &id);
        let fx = update(&mut st, loaded(1, vec![(1_700_001_000, 1_700_002_000)]));
        assert!(fx.is_empty());
        assert!(st.playback.as_ref().unwrap().playing.is_none());
    }

    #[test]
    fn cloud_recordings_merge_into_the_day_and_reset_with_it() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        open_playback_on(&mut st, &id);
        // A stale reply is ignored.
        update(
            &mut st,
            Msg::PlaybackCloudLoaded {
                request_id: 9,
                segments: vec![(1_700_005_000, 1_700_006_000)],
            },
        );
        assert!(st.playback.as_ref().unwrap().cloud_segments.is_empty());
        update(
            &mut st,
            Msg::PlaybackCloudLoaded {
                request_id: 1,
                segments: vec![
                    (1_700_009_000, 1_700_009_500),
                    (1_700_005_000, 1_700_005_000),
                    (1_700_001_500, 1_700_003_000),
                ],
            },
        );
        let pb = st.playback.as_ref().unwrap();
        // SD stays as listed; cloud is sorted and empty ranges dropped.
        assert_eq!(pb.segments, vec![(1_700_001_000, 1_700_002_000)]);
        assert_eq!(
            pb.cloud_segments,
            vec![
                (1_700_001_500, 1_700_003_000),
                (1_700_009_000, 1_700_009_500)
            ]
        );
        update(
            &mut st,
            Msg::PlaybackSelectDay {
                day: (2026, 11, 25),
                day_start_unix: 1_700_086_400,
            },
        );
        assert!(st.playback.as_ref().unwrap().cloud_segments.is_empty());
    }

    #[test]
    fn playback_snapshot_needs_a_playing_range() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        open_playback_on(&mut st, &id);
        assert!(update(&mut st, Msg::PlaybackSnapshot).is_empty());
        update(
            &mut st,
            Msg::PlaybackPlay {
                from_unix: 1_700_001_000,
                to_unix: 1_700_002_000,
            },
        );
        assert!(matches!(
            update(&mut st, Msg::PlaybackSnapshot).as_slice(),
            [Effect::PlaybackSnapshot(_)]
        ));
    }

    #[test]
    fn playback_pause_closes_the_stream_and_resume_reopens_at_the_position() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        open_playback_on(&mut st, &id);
        // Nothing playing: pause and resume do nothing.
        assert!(update(&mut st, Msg::PlaybackPause(1_700_001_100)).is_empty());
        assert!(update(&mut st, Msg::PlaybackResume).is_empty());
        update(
            &mut st,
            Msg::PlaybackPlay {
                from_unix: 1_700_001_000,
                to_unix: 1_700_002_000,
            },
        );
        let fx = update(&mut st, Msg::PlaybackPause(1_700_001_100));
        assert!(matches!(fx.as_slice(), [Effect::PlaybackStop]));
        let pb = st.playback.as_ref().unwrap();
        assert_eq!(pb.paused, Some(1_700_001_100));
        assert_eq!(pb.playing, Some((1_700_001_000, 1_700_002_000)), "kept");
        // A second pause and a snapshot while paused do nothing.
        assert!(update(&mut st, Msg::PlaybackPause(1_700_001_200)).is_empty());
        assert!(update(&mut st, Msg::PlaybackSnapshot).is_empty());

        let fx = update(&mut st, Msg::PlaybackResume);
        assert!(matches!(
            fx.as_slice(),
            [Effect::PlaybackOpen {
                from_unix: 1_700_001_100,
                to_unix: 1_700_002_000,
                ..
            }]
        ));
        let pb = st.playback.as_ref().unwrap();
        assert_eq!(pb.paused, None);
        assert_eq!(pb.playing, Some((1_700_001_100, 1_700_002_000)));

        // A pause past the end is clamped; resume then starts the range over.
        update(&mut st, Msg::PlaybackPause(1_800_000_000));
        assert_eq!(st.playback.as_ref().unwrap().paused, Some(1_700_002_000));
        assert!(matches!(
            update(&mut st, Msg::PlaybackResume).as_slice(),
            [Effect::PlaybackOpen {
                from_unix: 1_700_001_100,
                to_unix: 1_700_002_000,
                ..
            }]
        ));

        // Another day clears the pause.
        update(&mut st, Msg::PlaybackPause(1_700_001_500));
        update(
            &mut st,
            Msg::PlaybackSelectDay {
                day: (2026, 11, 25),
                day_start_unix: 1_700_086_400,
            },
        );
        assert_eq!(st.playback.as_ref().unwrap().paused, None);
    }

    #[test]
    fn reopening_the_same_range_starts_the_play_clock_over() {
        use crate::ui::playback::{PlayClock, skip_back};
        const FROM: i64 = 1_700_001_000;
        const TO: i64 = 1_700_002_000;
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        open_playback_on(&mut st, &id);
        let mut clock = PlayClock::default();
        let mut now = 0.0;
        // Plays `secs` of frames and returns the readout.
        let mut play = |st: &AppState, clock: &mut PlayClock, secs: f64| {
            let pb = st.playback.as_ref().unwrap();
            clock.on_open(pb);
            for _ in 0..=(secs as usize) {
                clock.on_frame(now);
                now += 1.0;
            }
            now += 30.0; // Time passes between steps, paused or not.
            clock.position(st.playback.as_ref().unwrap())
        };
        let open = |st: &mut AppState, from_unix, to_unix| {
            update(st, Msg::PlaybackPlay { from_unix, to_unix });
        };

        // A: paused at the start of the range; resume reopens that same range.
        open(&mut st, FROM, TO);
        assert_eq!(play(&st, &mut clock, 0.0), Some(FROM));
        update(&mut st, Msg::PlaybackPause(FROM));
        update(&mut st, Msg::PlaybackResume);
        assert_eq!(st.playback.as_ref().unwrap().playing, Some((FROM, TO)));
        assert_eq!(play(&st, &mut clock, 0.0), Some(FROM));

        // B: paused at the end; resume plays the range from its start, so does the readout.
        open(&mut st, FROM, TO);
        assert_eq!(play(&st, &mut clock, 2_000.0), Some(TO));
        update(&mut st, Msg::PlaybackPause(TO));
        update(&mut st, Msg::PlaybackResume);
        assert_eq!(play(&st, &mut clock, 3.0), Some(FROM + 3));

        // C: back 10 s from 5 s into the recording reopens the whole recording.
        open(&mut st, FROM, TO);
        assert_eq!(play(&st, &mut clock, 5.0), Some(FROM + 5));
        let (from_unix, to_unix) = skip_back(&[(FROM, TO)], FROM + 5).unwrap();
        assert_eq!((from_unix, to_unix), (FROM, TO), "the same range");
        open(&mut st, from_unix, to_unix);
        assert_eq!(play(&st, &mut clock, 0.0), Some(FROM));
    }

    #[test]
    fn clip_export_uses_the_timeline_selection() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        open_playback_on(&mut st, &id);
        update(&mut st, Msg::PlaybackAlarm(1_700_001_200));
        // An empty range is no selection.
        update(
            &mut st,
            Msg::PlaybackSelect(Some((1_700_001_300, 1_700_001_300))),
        );
        assert_eq!(st.playback.as_ref().unwrap().selection, None);
        update(
            &mut st,
            Msg::PlaybackSelect(Some((1_700_001_300, 1_700_001_360))),
        );
        update(&mut st, Msg::OpenClipExport);
        let d = st.clip.dialog.clone().expect("dialog");
        assert_eq!((d.from.as_str(), d.to.as_str()), ("00:21:40", "00:22:40"));
        update(&mut st, Msg::PlaybackSelect(None));
        assert_eq!(st.playback.as_ref().unwrap().selection, None);
        // Another day clears the selection.
        update(
            &mut st,
            Msg::PlaybackSelect(Some((1_700_001_300, 1_700_001_360))),
        );
        update(
            &mut st,
            Msg::PlaybackSelectDay {
                day: (2026, 11, 25),
                day_start_unix: 1_700_086_400,
            },
        );
        assert_eq!(st.playback.as_ref().unwrap().selection, None);
    }

    #[test]
    fn clip_export_defaults_to_the_alarm_and_remembers_the_folder() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        assert!(
            update(&mut st, Msg::OpenClipExport).is_empty(),
            "no playback"
        );
        open_playback_on(&mut st, &id);
        update(&mut st, Msg::PlaybackAlarm(1_700_001_200));
        update(&mut st, Msg::OpenClipExport);
        let d = st.clip.dialog.clone().expect("dialog");
        assert_eq!((d.from.as_str(), d.to.as_str()), ("00:19:45", "00:20:15"));

        update(&mut st, Msg::Clip(ClipMsg::SetDir(r"E:\Clips".into())));
        let fx = update(&mut st, Msg::Clip(ClipMsg::Confirm));
        assert!(matches!(
            fx.as_slice(),
            [
                Effect::SaveConfig,
                Effect::ClipStart { device, camera, from_unix: 1_700_001_185, to_unix: 1_700_001_215, dir, .. }
            ] if device == &id && camera == "Front" && dir == Path::new(r"E:\Clips")
        ));
        assert_eq!(
            st.settings.clip_dir.as_deref(),
            Some(Path::new(r"E:\Clips"))
        );
        assert_eq!(
            st.to_config().recordings.clip_dir.as_deref(),
            Some(Path::new(r"E:\Clips"))
        );
        assert!(st.clip.busy());
        assert_eq!(
            st.playback.as_ref().unwrap().playing,
            Some((1_700_001_185, 1_700_001_215)),
            "the timeline shows the exported range"
        );

        // Closing playback cancels the export.
        let fx = update(&mut st, Msg::ClosePlayback);
        assert!(matches!(
            fx.as_slice(),
            [Effect::ClipCancel(_), Effect::PlaybackStop]
        ));
        assert!(!st.clip.busy());
    }

    #[test]
    fn clip_confirm_without_playback_on_its_device_closes_the_dialog() {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        open_playback_on(&mut st, &id);
        update(&mut st, Msg::OpenClipExport);
        st.playback = None;
        assert!(update(&mut st, Msg::Clip(ClipMsg::Confirm)).is_empty());
        assert!(st.clip.dialog.is_none() && !st.clip.busy());
    }

    fn thumb_px() -> ThumbPixels {
        ThumbPixels {
            size: [1, 1],
            rgba: std::sync::Arc::from(vec![1u8, 2, 3, 255]),
        }
    }

    #[test]
    fn requesting_a_thumbnail_marks_it_loading_and_fetches_once() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let mut st = state_with(&dev);
        let req = || Msg::RequestAlarmThumb(dev.clone(), AlarmId::new("a1"));
        let fx = update(&mut st, req());
        assert!(
            matches!(&fx[..], [Effect::FetchAlarmThumb(d, a)] if *d == dev && a.as_str() == "a1")
        );
        assert_eq!(
            st.notifications
                .thumbs
                .get(&(dev.clone(), AlarmId::new("a1"))),
            Some(&ThumbState::Loading)
        );
        assert!(
            update(&mut st, req()).is_empty(),
            "a second request must not refetch"
        );
    }

    #[test]
    fn thumbnail_fetches_in_flight_are_bounded() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let mut st = state_with(&dev);
        for i in 0..NotificationCenter::MAX_THUMBS_IN_FLIGHT {
            let fx = update(
                &mut st,
                Msg::RequestAlarmThumb(dev.clone(), AlarmId::new(format!("a{i}"))),
            );
            assert_eq!(fx.len(), 1);
        }
        assert!(!st.notifications.can_request_thumb());
        let extra = AlarmId::new("extra");
        assert!(update(&mut st, Msg::RequestAlarmThumb(dev.clone(), extra.clone())).is_empty());
        assert!(
            !st.notifications
                .thumbs
                .contains_key(&(dev.clone(), extra.clone()))
        );
        // A finished fetch frees a slot.
        update(
            &mut st,
            Msg::AlarmThumbLoaded(dev.clone(), AlarmId::new("a0"), Ok(thumb_px())),
        );
        assert!(st.notifications.can_request_thumb());
        assert_eq!(update(&mut st, Msg::RequestAlarmThumb(dev, extra)).len(), 1);
    }

    #[test]
    fn a_loaded_thumbnail_is_ready_until_the_ui_takes_it() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let id = AlarmId::new("a1");
        let key = (dev.clone(), id.clone());
        let mut st = state_with(&dev);
        update(&mut st, Msg::RequestAlarmThumb(dev.clone(), id.clone()));
        update(
            &mut st,
            Msg::AlarmThumbLoaded(dev.clone(), id.clone(), Ok(thumb_px())),
        );
        assert!(matches!(
            st.notifications.thumbs.get(&key),
            Some(ThumbState::Ready(_))
        ));
        update(&mut st, Msg::AlarmThumbTaken(dev, id));
        assert!(
            !st.notifications.thumbs.contains_key(&key),
            "pixels are dropped once uploaded"
        );
    }

    #[test]
    fn a_missing_or_wrong_code_locks_the_thumbnail_and_other_errors_fail_it() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let mut st = state_with(&dev);
        for (id, why) in [("a1", ThumbFailure::Locked), ("a2", ThumbFailure::Failed)] {
            let id = AlarmId::new(id);
            update(&mut st, Msg::RequestAlarmThumb(dev.clone(), id.clone()));
            update(&mut st, Msg::AlarmThumbLoaded(dev.clone(), id, Err(why)));
        }
        let get = |st: &AppState, id: &str| {
            st.notifications
                .thumbs
                .get(&(dev.clone(), AlarmId::new(id)))
                .cloned()
        };
        assert_eq!(get(&st, "a1"), Some(ThumbState::Locked));
        assert_eq!(get(&st, "a2"), Some(ThumbState::Failed));
        // Neither is retried on its own ...
        assert!(
            update(
                &mut st,
                Msg::RequestAlarmThumb(dev.clone(), AlarmId::new("a1"))
            )
            .is_empty()
        );
        // ... but reopening the panel gives them another try (the code may have been entered).
        update(&mut st, Msg::ToggleNotificationCenter);
        assert!(get(&st, "a1").is_none() && get(&st, "a2").is_none());
    }

    #[test]
    fn opening_the_notification_centre_never_closes_it() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let mut st = state_with(&dev);
        assert!(update(&mut st, Msg::OpenNotificationCenter).is_empty());
        assert!(st.notifications.open);
        // A second click on the summary toast leaves it open; the bell still toggles.
        update(&mut st, Msg::OpenNotificationCenter);
        assert!(st.notifications.open);
        update(&mut st, Msg::ToggleNotificationCenter);
        assert!(!st.notifications.open);
    }

    #[test]
    fn a_late_thumbnail_for_a_forgotten_request_is_ignored() {
        let dev = DeviceId::bridge("ezviz", "cam1");
        let mut st = state_with(&dev);
        update(
            &mut st,
            Msg::AlarmThumbLoaded(dev.clone(), AlarmId::new("zz"), Ok(thumb_px())),
        );
        assert!(st.notifications.thumbs.is_empty());
    }

    #[test]
    fn remember_popup_rect_persists_layout_and_ignores_duplicates_or_zero_size() {
        let mut st = state_with(&DeviceId::lan("c1"));
        let rect = PopupRect {
            x: 200,
            y: 120,
            width: 720,
            height: 540,
        };
        let fx = update(&mut st, Msg::RememberPopupRect("settings".into(), rect));
        assert!(matches!(fx.as_slice(), [Effect::SaveLayout]));
        assert_eq!(st.layout.popups.get("settings"), Some(&rect));

        // Identical rect emits no redundant save.
        let fx2 = update(&mut st, Msg::RememberPopupRect("settings".into(), rect));
        assert!(fx2.is_empty());

        // Zero-size or empty kind is ignored.
        let bad = PopupRect {
            x: 0,
            y: 0,
            width: 0,
            height: 400,
        };
        assert!(update(&mut st, Msg::RememberPopupRect("settings".into(), bad)).is_empty());
        assert!(update(&mut st, Msg::RememberPopupRect(String::new(), rect)).is_empty());
    }

    fn area_cam(id: &DeviceId, name: &str) -> CameraConfig {
        let provider = if id.is_bridge() {
            ProviderId::new("ezviz")
        } else {
            ProviderId::lan()
        };
        CameraConfig::new(
            id.clone(),
            name,
            provider,
            PresetKey::new("generic"),
            "192.0.2.10",
        )
    }

    #[test]
    fn areas_crud_assignment_reordering_and_config_roundtrip() {
        let a = DeviceId::lan("cam-a");
        let b = DeviceId::lan("cam-b");
        let c = DeviceId::lan("cam-c");
        let cfg = Config {
            camera: vec![
                area_cam(&a, "Garden 1"),
                area_cam(&b, "Garden 2"),
                area_cam(&c, "Front Gate"),
            ],
            ..Config::default()
        };
        let dir = DataDir::resolve(
            Some("E:\\test-camdeck".into()),
            Path::new("E:\\test-camdeck"),
        );
        let mut st = AppState::new(&dir, &cfg, Layout::default());

        assert!(st.areas().is_empty());
        assert_eq!(
            st.unassigned_cameras(),
            vec![a.clone(), b.clone(), c.clone()]
        );

        // Suggestions propose Garden from Garden 1 + Garden 2.
        let sugg = st.area_suggestions();
        assert_eq!(sugg.len(), 1);
        assert_eq!(sugg[0].name, "Garden");
        assert_eq!(sugg[0].cameras, vec![a.clone(), b.clone()]);

        // Accept suggestion creates the area and assigns both cameras in order.
        let fx = update(
            &mut st,
            Msg::AcceptAreaSuggestion {
                name: sugg[0].name.clone(),
                cameras: sugg[0].cameras.clone(),
            },
        );
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(st.areas().len(), 1);
        let garden_id = st.areas()[0].id.clone();
        assert_eq!(st.area_groups()[0].cameras, vec![a.clone(), b.clone()]);
        assert_eq!(st.unassigned_cameras(), vec![c.clone()]);
        assert!(st.area_suggestions().is_empty());

        // Duplicate name (case-insensitive) and blank name are ignored.
        assert!(
            update(
                &mut st,
                Msg::CreateArea {
                    name: "garden".into()
                }
            )
            .is_empty()
        );
        assert!(update(&mut st, Msg::CreateArea { name: "   ".into() }).is_empty());

        // Create second area and move cam-b from Garden to Front (enforces at most one area).
        let fx = update(
            &mut st,
            Msg::CreateArea {
                name: "Front".into(),
            },
        );
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        let front_id = st.areas()[1].id.clone();

        let fx = update(
            &mut st,
            Msg::AssignCameraToArea {
                camera: b.clone(),
                area_id: Some(front_id.clone()),
            },
        );
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(
            st.area_of(&a).map(|ar| ar.id.as_str()),
            Some(garden_id.as_str())
        );
        assert_eq!(
            st.area_of(&b).map(|ar| ar.id.as_str()),
            Some(front_id.as_str())
        );

        // Assign cam-c to Front, then reorder cam-c above cam-b.
        update(
            &mut st,
            Msg::AssignCameraToArea {
                camera: c.clone(),
                area_id: Some(front_id.clone()),
            },
        );
        assert_eq!(st.area_groups()[1].cameras, vec![b.clone(), c.clone()]);
        let fx = update(
            &mut st,
            Msg::ReorderCameraInArea {
                area_id: front_id.clone(),
                camera: c.clone(),
                delta: -1,
            },
        );
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(st.area_groups()[1].cameras, vec![c.clone(), b.clone()]);

        // Rename Front -> Porch; round-trip through Config.
        let fx = update(
            &mut st,
            Msg::RenameArea {
                id: front_id.clone(),
                name: "Porch".into(),
            },
        );
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        let saved = st.to_config();
        let reloaded = AppState::new(&dir, &saved, Layout::default());
        assert_eq!(reloaded.areas().len(), 2);
        assert_eq!(reloaded.areas()[1].name, "Porch");
        assert_eq!(reloaded.areas()[1].cameras, vec![c.clone(), b.clone()]);

        // Delete Porch makes its cameras unassigned again.
        let fx = update(&mut st, Msg::DeleteArea { id: front_id });
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(st.areas().len(), 1);
        assert_eq!(st.unassigned_cameras(), vec![b, c]);
    }

    #[test]
    fn areas_treat_linked_twin_cameras_as_one_canonical_camera() {
        let lan = DeviceId::lan("lan-garden");
        let cloud = DeviceId::bridge("ezviz", "SERIAL9999");
        let other = DeviceId::lan("lan-garden-2");
        // Pre-existing config stored the cloud twin id in an area before serials linked them.
        let cfg = Config {
            camera: vec![
                area_cam(&lan, "Garden 1"),
                area_cam(&cloud, "Garden 1"),
                area_cam(&other, "Garden 2"),
            ],
            areas: vec![Area {
                id: "area:1".into(),
                name: "Garden".into(),
                cameras: vec![cloud.clone()],
                map_rect: None,
            }],
            ..Config::default()
        };
        let dir = DataDir::resolve(
            Some("E:\\test-camdeck".into()),
            Path::new("E:\\test-camdeck"),
        );
        let mut st = AppState::new(&dir, &cfg, Layout::default());

        // Link LAN and cloud twins via unambiguous hardware serial.
        let mut book = crate::names::NameBook::default();
        book.insert(
            lan.clone(),
            crate::names::VendorInfo {
                name: None,
                model: Some("CS-H8c".into()),
                serial: Some("CS-H8c-R100-SERIAL9999".into()),
            },
        );
        book.insert(
            cloud.clone(),
            crate::names::VendorInfo {
                name: None,
                model: Some("CS-H8c".into()),
                serial: Some("SERIAL9999".into()),
            },
        );
        update(&mut st, Msg::NamesUpdated(book));

        // Canonical camera list collapses the twin pair to the LAN camera.
        assert_eq!(st.canonical_cameras(), vec![lan.clone(), other.clone()]);
        // Both twins resolve to the same area, and area_groups counts them as 1 camera (LAN).
        assert_eq!(st.area_of(&lan).map(|a| a.name.as_str()), Some("Garden"));
        assert_eq!(st.area_of(&cloud).map(|a| a.name.as_str()), Some("Garden"));
        let groups = st.area_groups();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].cameras, vec![lan.clone()]);
        assert_eq!(st.unassigned_cameras(), vec![other.clone()]);

        // Assigning the cloud twin to a new area moves the physical camera and canonicalizes to LAN.
        update(
            &mut st,
            Msg::CreateArea {
                name: "Yard".into(),
            },
        );
        let yard_id = st.areas()[1].id.clone();
        update(
            &mut st,
            Msg::AssignCameraToArea {
                camera: cloud.clone(),
                area_id: Some(yard_id.clone()),
            },
        );
        assert!(st.area_groups()[0].cameras.is_empty());
        assert_eq!(st.area_groups()[1].cameras, vec![lan.clone()]);
        assert_eq!(st.areas()[1].cameras, vec![lan.clone()]);

        // Removing the LAN camera hands its area membership to its surviving linked cloud twin
        // instead of leaving the physical camera unassigned.
        update(&mut st, Msg::RemoveCamera(lan));
        assert_eq!(st.area_groups()[1].cameras, vec![cloud.clone()]);
        assert_eq!(st.areas()[1].cameras, vec![cloud.clone()]);
        assert_eq!(st.area_of(&cloud).map(|a| a.name.as_str()), Some("Yard"));

        // Removing the last remaining twin clears it from the area.
        update(&mut st, Msg::RemoveCamera(cloud));
        assert!(st.areas()[1].cameras.is_empty());
    }

    #[test]
    fn multi_signal_area_suggestions_use_local_network_and_shared_account() {
        use camdeck_config::areas::SuggestionReason;
        use camdeck_config::model::AccountMeta;

        let dir = DataDir::resolve(
            Some("E:\\test-camdeck".into()),
            Path::new("E:\\test-camdeck"),
        );
        let mut cfg = Config::default();
        // Two LAN cameras on the same private /24 subnet with unrelated names.
        cfg.camera.push(CameraConfig::new(
            DeviceId::lan("net-1"),
            "Gate",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.168.1.20",
        ));
        cfg.camera.push(CameraConfig::new(
            DeviceId::lan("net-2"),
            "Kitchen",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.168.1.35",
        ));
        // Two cloud cameras on the same EZVIZ account with unrelated names.
        cfg.camera.push(CameraConfig::new(
            DeviceId::bridge("ezviz", "SER0001"),
            "Balcony",
            ProviderId::new("ezviz"),
            PresetKey::new("generic"),
            "",
        ));
        cfg.camera.push(CameraConfig::new(
            DeviceId::bridge("ezviz", "SER0002"),
            "Roof",
            ProviderId::new("ezviz"),
            PresetKey::new("generic"),
            "",
        ));
        cfg.bridges.insert(
            "ezviz".into(),
            BridgeConfig {
                enabled: true,
                accounts: vec![AccountMeta {
                    account_id: "acc-home".into(),
                    display_name: Some("owner@example.test".into()),
                    credential_refs: vec![],
                }],
            },
        );

        let st = AppState::new(&dir, &cfg, Layout::default());
        let sugg = st.area_suggestions();
        assert_eq!(sugg.len(), 2, "{sugg:?}");
        assert_eq!(sugg[0].name, "Local network");
        assert_eq!(sugg[0].reason, SuggestionReason::LocalNetwork);
        assert_eq!(
            sugg[0].cameras,
            vec![DeviceId::lan("net-1"), DeviceId::lan("net-2")]
        );
        assert_eq!(sugg[1].name, "EZVIZ home");
        assert_eq!(sugg[1].reason, SuggestionReason::SharedAccount);
        assert_eq!(
            sugg[1].cameras,
            vec![
                DeviceId::bridge("ezviz", "SER0001"),
                DeviceId::bridge("ezviz", "SER0002"),
            ]
        );
        // Never leak raw IPs or email addresses in suggested names.
        for s in &sugg {
            assert!(!s.name.contains("192.168") && !s.name.contains("@"));
        }
    }

    #[test]
    fn multi_account_bridges_suggest_separate_neutral_account_groups() {
        use camdeck_config::areas::SuggestionReason;
        use camdeck_config::model::AccountMeta;

        let dir = DataDir::resolve(
            Some("E:\\test-camdeck".into()),
            Path::new("E:\\test-camdeck"),
        );
        let mut cfg = Config::default();
        for (ser, name) in [
            ("SERA1", "Balcony"),
            ("SERA2", "Roof"),
            ("SERB1", "Garage"),
            ("SERB2", "Patio"),
            ("SERUNK1", "Lobby"),
            ("SERUNK2", "Attic"),
        ] {
            cfg.camera.push(CameraConfig::new(
                DeviceId::bridge("ezviz", ser),
                name,
                ProviderId::new("ezviz"),
                PresetKey::new("generic"),
                "",
            ));
        }
        cfg.bridges.insert(
            "ezviz".into(),
            BridgeConfig {
                enabled: true,
                accounts: vec![
                    AccountMeta {
                        account_id: "acc-alpha".into(),
                        display_name: Some("alice@example.test".into()),
                        credential_refs: vec![
                            "device-key/bridge/ezviz/SERA1".into(),
                            "device-key/bridge/ezviz/SERA2".into(),
                        ],
                    },
                    AccountMeta {
                        account_id: "acc-beta".into(),
                        display_name: Some("bob@example.test".into()),
                        credential_refs: vec![
                            "device-key/bridge/ezviz/SERB1".into(),
                            "device-key/bridge/ezviz/SERB2".into(),
                        ],
                    },
                ],
            },
        );

        let st = AppState::new(&dir, &cfg, Layout::default());
        let sugg = st.area_suggestions();
        assert_eq!(
            sugg.len(),
            2,
            "must not merge multi-account cameras: {sugg:?}"
        );
        assert_eq!(sugg[0].name, "EZVIZ account 1");
        assert_eq!(sugg[0].reason, SuggestionReason::SharedAccount);
        assert_eq!(
            sugg[0].cameras,
            vec![
                DeviceId::bridge("ezviz", "SERA1"),
                DeviceId::bridge("ezviz", "SERA2"),
            ]
        );
        assert_eq!(sugg[1].name, "EZVIZ account 2");
        assert_eq!(sugg[1].reason, SuggestionReason::SharedAccount);
        assert_eq!(
            sugg[1].cameras,
            vec![
                DeviceId::bridge("ezviz", "SERB1"),
                DeviceId::bridge("ezviz", "SERB2"),
            ]
        );
        for s in &sugg {
            assert!(
                !s.name.contains('@')
                    && !s.name.contains("alice")
                    && !s.name.contains("bob")
                    && !s.name.contains("acc-"),
                "suggested name must stay neutral and secret-free: {}",
                s.name
            );
        }
    }

    #[test]
    fn map2d_drag_move_resize_persistence_and_open_camera_work() {
        let a = DeviceId::lan("cam-a");
        let b = DeviceId::lan("cam-b");
        let dir = DataDir::resolve(
            Some("E:\\test-camdeck".into()),
            Path::new("E:\\test-camdeck"),
        );
        let cfg = Config {
            camera: vec![area_cam(&a, "Garden 1"), area_cam(&b, "Porch")],
            areas: vec![
                Area {
                    id: "area:garden".into(),
                    name: "Garden".into(),
                    cameras: vec![a.clone()],
                    map_rect: None,
                },
                Area {
                    id: "area:front".into(),
                    name: "Front".into(),
                    cameras: vec![],
                    map_rect: None,
                },
            ],
            ..Config::default()
        };
        let mut st = AppState::new(&dir, &cfg, Layout::default());

        // Move camera b onto Front area with an explicit map point -> assigns + persists.
        let fx = update(
            &mut st,
            Msg::MoveCameraOnMap {
                camera: b.clone(),
                pos: MapPoint { x: 640.0, y: 180.0 },
                area_id: Some("area:front".into()),
            },
        );
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(st.area_of(&b).map(|ar| ar.id.as_str()), Some("area:front"));
        assert_eq!(
            st.settings.map_cameras.get(b.as_str()),
            Some(&MapPoint { x: 640.0, y: 180.0 })
        );

        // Move Front area -> shifts member camera b by the same delta.
        let before_front = st
            .map_layout()
            .areas
            .into_iter()
            .find(|ar| ar.id == "area:front")
            .unwrap()
            .rect;
        let moved_rect = MapRect {
            x: before_front.x + 20.0,
            y: before_front.y + 10.0,
            w: before_front.w,
            h: before_front.h,
        };
        let fx = update(
            &mut st,
            Msg::MoveArea {
                id: "area:front".into(),
                rect: moved_rect,
            },
        );
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(st.areas()[1].map_rect, Some(moved_rect));
        let shifted = st.settings.map_cameras[b.as_str()];
        assert!(
            moved_rect.contains(shifted),
            "shifted camera stays inside area"
        );

        // Resize Front area -> clamps camera inside resized rect.
        let smaller = MapRect {
            x: moved_rect.x,
            y: moved_rect.y,
            w: 180.0,
            h: 130.0,
        };
        update(
            &mut st,
            Msg::ResizeArea {
                id: "area:front".into(),
                rect: smaller,
            },
        );
        assert_eq!(st.areas()[1].map_rect, Some(smaller));
        assert!(smaller.contains(st.settings.map_cameras[b.as_str()]));

        // Round-trip through Config preserves map_rect and map_cameras.
        let saved = st.to_config();
        let reloaded = AppState::new(&dir, &saved, Layout::default());
        assert_eq!(reloaded.areas()[1].map_rect, Some(smaller));
        assert_eq!(
            reloaded.settings.map_cameras.get(b.as_str()),
            st.settings.map_cameras.get(b.as_str())
        );

        // OpenCameraFromMap closes map, places unplaced camera, starts tile, and focuses it.
        update(&mut st, Msg::OpenMap);
        assert!(st.map_open);
        let fx = update(&mut st, Msg::OpenCameraFromMap(b.clone()));
        assert!(!st.map_open);
        assert!(st.fullscreen.is_some());
        assert!(
            fx.iter()
                .any(|e| matches!(e, Effect::StartTile(d) if d == &b))
        );
        assert!(fx.iter().any(|e| matches!(e, Effect::SaveLayout)));

        // ResetMapLayout clears custom positions.
        let fx = update(&mut st, Msg::ResetMapLayout);
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert!(!st.has_custom_map_positions());

        // MoveCameraOnMap clamps out-of-bounds coordinates strictly inside the target area.
        let front_rect = st
            .map_layout()
            .areas
            .into_iter()
            .find(|ar| ar.id == "area:front")
            .unwrap()
            .rect;
        update(
            &mut st,
            Msg::MoveCameraOnMap {
                camera: b.clone(),
                pos: MapPoint { x: 10.0, y: 10.0 },
                area_id: Some("area:front".into()),
            },
        );
        let clamped = st.settings.map_cameras[b.as_str()];
        assert!(
            front_rect.contains(clamped),
            "camera moved into area:front must be clamped inside {:?}, got {:?}",
            front_rect,
            clamped
        );
        assert!(
            clamped.y >= front_rect.y + camdeck_config::areas::MAP_AREA_HEADER_H - 1.0,
            "clamped camera must sit below area header"
        );
    }

    fn adapter(id: &str) -> GpuAdapter {
        GpuAdapter {
            id: id.into(),
            name: format!("GPU {id}"),
            vendor_id: 0x10de,
        }
    }

    #[test]
    fn a_decode_mode_change_saves_and_reopens_the_tiles() {
        let mut st = plain_state();
        assert_eq!(st.settings.decode, DecodeMode::Auto);
        let fx = update(&mut st, Msg::SetDecodeMode(DecodeMode::Gpu));
        assert_eq!(st.settings.decode, DecodeMode::Gpu);
        assert!(matches!(
            fx.as_slice(),
            [Effect::SaveConfig, Effect::ApplyDecoder]
        ));
        assert!(
            update(&mut st, Msg::SetDecodeMode(DecodeMode::Gpu)).is_empty(),
            "same mode: nothing to do"
        );
    }

    #[test]
    fn a_decode_adapter_change_saves_and_reopens_the_tiles() {
        let mut st = plain_state();
        assert_eq!(st.settings.decode_adapter, None);
        let id = "10de-2484-146b1458-a1".to_owned();
        let fx = update(&mut st, Msg::SetDecodeAdapter(Some(id.clone())));
        assert_eq!(st.settings.decode_adapter.as_deref(), Some(id.as_str()));
        assert!(matches!(
            fx.as_slice(),
            [Effect::SaveConfig, Effect::ApplyDecoder]
        ));
        assert_eq!(st.to_config().media.decode_adapter, Some(id.clone()));
        assert!(update(&mut st, Msg::SetDecodeAdapter(Some(id))).is_empty());
        let fx = update(&mut st, Msg::SetDecodeAdapter(None));
        assert!(matches!(
            fx.as_slice(),
            [Effect::SaveConfig, Effect::ApplyDecoder]
        ));
        assert_eq!(st.to_config().media.decode_adapter, None);
    }

    #[test]
    fn in_cpu_mode_an_adapter_change_only_saves() {
        let mut st = plain_state();
        update(&mut st, Msg::SetDecodeMode(DecodeMode::Cpu));
        let fx = update(
            &mut st,
            Msg::SetDecodeAdapter(Some("8086-9a49-00000000-01".into())),
        );
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    }

    #[test]
    fn found_gpus_land_in_the_state_and_the_saved_choice_loads() {
        let mut st = plain_state();
        assert!(st.gpu_adapters.is_empty());
        let list = vec![
            adapter("10de-2484-146b1458-a1"),
            adapter("8086-9a49-00000000-01"),
        ];
        assert!(update(&mut st, Msg::GpuAdaptersFound(list.clone())).is_empty());
        assert_eq!(st.gpu_adapters, list);

        let mut cfg = Config::default();
        cfg.media.decode = DecodeMode::Gpu;
        cfg.media.decode_adapter = Some("8086-9a49-00000000-01".into());
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let st = AppState::new(&dir, &cfg, Layout::default());
        assert_eq!(st.settings.decode, DecodeMode::Gpu);
        assert_eq!(
            st.settings.decode_adapter.as_deref(),
            Some("8086-9a49-00000000-01")
        );
    }
}
