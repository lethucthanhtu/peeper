//! Effects: the side effects the reducer asks the runtime to perform.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use camdeck_config::import_done::ImportDone;
use camdeck_config::model::ScheduleTime;
use camdeck_core::caps::{CameraSettingKey, CameraSettingValue, QuickControl, StreamId};
use camdeck_core::ids::{AlarmId, DeviceId, PresetId};
use camdeck_core::secret::SecretString;

use crate::sync_flow::{Account, KeyAction};
use crate::update::Release;

use super::{AccountOp, PtzCmd};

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
    /// Saves the device ids the user has seen, so a device added while this PC is closed shows
    /// on the next start. Local only; nothing answers.
    SyncDevicesSave(Account, Vec<String>),
    /// Reads the account's recovery mode; answers with [`Msg::SyncModeReady`] carrying the same
    /// epoch. Costs server reads, so the reducer sends it once per sign-in and after a change.
    SyncMode(Account, u64),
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
    /// Rebuilds one preview-only speech analyzer after its per-camera setting changes.
    #[cfg(feature = "preview")]
    SyncAudioAnalyzer(DeviceId),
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
    /// several pages, at start-up or after a PC sleep, is counted once.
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
    /// Work of a PTZ panorama scan (ADR-0046); the only path by which a scan moves a camera.
    Scan(super::scan::ScanEffect),
    /// Work of a turning-range measurement (ADR-0074); the only path by which it moves a camera.
    PanMeasure(super::pan_measure::MeasureEffect),
}
