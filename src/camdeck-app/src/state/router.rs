//! The top-level reducer: routes each message to the feature that owns it.

use super::{
    AppState, Effect, Msg, alarms, app_update, areas, audio, bridges, cameras, controls, detection,
    live, map, pan_measure, playback, prefs, presets, ptz, recording, scan, schedule, shell, sync,
};

/// Applies `msg` to `state` and returns the effects to run. A PTZ command that any feature
/// sends goes through the takeover checks of the measurement and the scan here, so no sender
/// can skip them.
pub fn update(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    let fx = route(state, msg);
    let fx = pan_measure::take_over(state, fx);
    scan::take_over(state, fx)
}

/// Each feature module owns the messages it handles; this only routes them.
fn route(state: &mut AppState, msg: Msg) -> Vec<Effect> {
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
        m @ (Msg::PresetsLoaded(..)
        | Msg::PresetCloudNames(..)
        | Msg::OpenSavePreset { .. }
        | Msg::OpenRenamePreset { .. }
        | Msg::RenamePreset { .. }
        | Msg::PresetRenamed { .. }
        | Msg::PresetThumbReady { .. }
        | Msg::PresetThumbsRestored { .. }
        | Msg::PresetThumbSettleDue { .. }
        | Msg::SavePreset { .. }
        | Msg::PresetSaved { .. }
        | Msg::DeletePreset { .. }
        | Msg::PresetDeleted { .. }
        | Msg::UndoDeletePreset(..)
        | Msg::CommitPresetDelete(..)
        | Msg::PresetUndoAnnounced(..)) => presets::reduce(state, m),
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
        | Msg::SetSyncPasswords(..)
        | Msg::SyncSignIn(..)
        | Msg::SyncCancelSignIn
        | Msg::SyncSignedIn(..)
        | Msg::SyncNow
        | Msg::SyncFinished(..)
        | Msg::SyncPulled(..)
        | Msg::SyncTick
        | Msg::SyncSoon
        | Msg::BridgeSignInsUnsynced(..)
        | Msg::SyncInventory(..)
        | Msg::BridgeSignInSettled(..)
        | Msg::SyncKeysReady(..)
        | Msg::SyncRecoverySaved
        | Msg::SyncCheckApproval
        | Msg::SyncKeyAction(..)
        | Msg::SyncKeyDone(..)
        | Msg::SyncDeviceNoticeSeen
        | Msg::SyncKeyView(..)
        | Msg::SyncDevicesSeen(..)
        | Msg::SyncModeReady(..)
        | Msg::SyncModeRetry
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
        #[cfg(feature = "preview")]
        Msg::AnalyzerSnapshot(id, snapshot) => {
            super::speech::store(state, id, snapshot.status.into());
            Vec::new()
        }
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
        | Msg::WokeFromSleep { .. }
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
        m @ (Msg::SetDetectionConfig(..)
        | Msg::SetCameraDetection(..)
        | Msg::SetCameraAudio(..)
        | Msg::SetCamerasDetection(..)
        | Msg::SetPresetArea { .. }
        | Msg::SetPresetAreaSync(..)
        | Msg::AreaSyncDue { .. }
        | Msg::AreaSynced(..)) => detection::reduce(state, m),
        m @ (Msg::OpenPresetSchedule(..)
        | Msg::SavePresetSchedule { .. }
        | Msg::PresetScheduleTick(..)
        | Msg::ScheduledPresetReached(..)
        | Msg::PresetScheduleFailed { .. }) => schedule::reduce(state, m),
        m @ (Msg::CreateArea { .. }
        | Msg::RenameArea { .. }
        | Msg::DeleteArea { .. }
        | Msg::AssignCameraToArea { .. }
        | Msg::ReorderCameraInArea { .. }
        | Msg::AcceptAreaSuggestion { .. }) => areas::reduce(state, m),
        m @ (Msg::OpenMap
        | Msg::CloseMap
        | Msg::ToggleMap
        | Msg::SetMapConfig(..)
        | Msg::Sitemap(..)
        | Msg::OpenCameraFromMap(..)) => map::reduce(state, m),
        m @ Msg::Scan(..) => scan::reduce(state, m),
        m @ Msg::PanMeasure(..) => pan_measure::reduce(state, m),
    }
}
