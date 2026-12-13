//! Messages: every user or runtime input the reducer handles.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;

use camdeck_config::areas::{MapPoint, MapRect};
use camdeck_config::import_done::ImportDone;
use camdeck_config::model::{
    AccentPref, CameraConfig, CameraDetection, CameraPresetSchedule, DetectionConfig,
    GamepadConfig, Grid, LanguagePref, ListMode, McpConfirmation, NotificationConfig, PopupRect,
    PresetViewMode, ScheduleTime, SharperZoom, ShortcutsConfig, ThemePref,
};
use camdeck_core::area::DetectionArea;
use camdeck_core::caps::{DecodeMode, EventKind, LiveQuality, StreamId};
use camdeck_core::ids::{AlarmId, DeviceId, PresetId};
use camdeck_core::secret::SecretString;
use camdeck_core::traits::{AlarmEvent, Image, Preset};
use camdeck_media::path::{GpuAdapter, TileView};

use crate::clip::ClipMsg;
use crate::detection_area::AreaMsg;

use crate::sync_flow::{
    Account, KeyAction, KeyDone, KeyOutcome, KeyView, ModeRead, Preview, SyncError, SyncReport,
};
use crate::update::{CheckOutcome, UpdateError};

use super::{
    AccountOp, Banner, PlaybackListError, PtzCmd, PtzObservation, RecordEvent, ThumbFailure,
    ThumbPixels,
};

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
    /// The ids of the devices an earlier session saw, for the account (ADR-0077: a device added
    /// while this PC was closed still shows in the "devices changed" row).
    SyncDevicesSeen(Account, Vec<String>),
    /// The account's recovery mode was read (once per sign-in, see [`crate::sync_flow::ModeState`]);
    /// the number is the epoch of the read, and an answer from an older one is dropped.
    SyncModeReady(u64, Result<ModeRead, SyncError>),
    /// "Try again" after the mode could not be read.
    SyncModeRetry,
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
    /// The summary wait is over: show the "events while Peeper was closed" or "while the
    /// PC was asleep" summary.
    StartupSummaryDue,
    /// The PC woke from sleep, noticed at `woke_at`. Arms the catch-up for the events from
    /// the sleep.
    WokeFromSleep {
        woke_at: std::time::SystemTime,
    },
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
    /// Opens the Map screen in the central pane (ADR-0060 addendum, ADR-0070).
    OpenMap,
    /// Closes the Map screen and returns to the camera grid.
    CloseMap,
    /// Toggles the Map screen.
    ToggleMap,
    /// Moves an area's 2D sketch map region and shifts its member cameras' saved markers in lockstep.
    MoveArea {
        id: String,
        rect: MapRect,
    },
    /// Resizes an area's 2D sketch map region. Saved markers keep their side of the wall
    /// (`map_placement::follow_resize`): inside stays inside, on the wall follows it, outside stays.
    ResizeArea {
        id: String,
        rect: MapRect,
    },
    /// Moves a camera marker on the 2D sketch map and updates its area membership (`Some` or unassigned).
    /// The drop settles against the target area (`map_placement::settle_drop`): near the wall snaps
    /// onto it, inside keeps clear of the header, outside stays where it was dropped on the canvas.
    MoveCameraOnMap {
        camera: DeviceId,
        pos: MapPoint,
        area_id: Option<String>,
    },
    /// Moves a camera marker one key step: like [`Msg::MoveCameraOnMap`], but the point is only
    /// clamped to the map canvas, so repeated steps cross a wall instead of sticking to it.
    NudgeCameraOnMap {
        camera: DeviceId,
        pos: MapPoint,
        area_id: Option<String>,
    },
    /// Clears custom 2D map positions so all areas and cameras return to deterministic auto-layout.
    ResetMapLayout,
    /// Opens a camera from the Map screen: closes the map, places the camera if unplaced,
    /// switches to its page, and focuses it in fullscreen view.
    OpenCameraFromMap(DeviceId),
    /// The spatial site map (ADR-0064).
    Sitemap(crate::sitemap::SitemapMsg),
    /// PTZ panorama scan (ADR-0046).
    Scan(super::scan::ScanEvent),
    /// Measuring how far a PTZ camera can turn (ADR-0074).
    PanMeasure(super::pan_measure::MeasureMsg),
}
