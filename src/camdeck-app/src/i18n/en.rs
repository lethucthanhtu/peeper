//! English UI string table.

use super::Key;

pub fn lookup(key: Key) -> &'static str {
    match key {
        // Tile status & hints
        Key::TileHintEncryptionKey => "Missing or wrong verification code",
        Key::TileHintImageEncryption => {
            "Video is encrypted — enter the verification code or check the camera's LAN video (RTSP) settings"
        }
        Key::TileHintFfmpegMissing => "FFmpeg missing",
        Key::TileHintEnterPassword => "Re-enter password / verification code",
        Key::TileHintSecretStoreUnavailable => "Credential store unavailable",
        Key::TileHintProviderUnavailable => "Bridge unavailable",
        Key::TileHintLiveNotSupported => "This bridge does not support live video",
        Key::TileStateOpening => "Connecting",
        Key::TileStateReconnecting => "Reconnecting",
        Key::TileStatePaused => "Paused",
        Key::TileStateClosed => "Offline",
        Key::TileReasonOffline => "Camera offline",
        Key::TileWaking => "Waking the camera",
        Key::TileWakingDetail => "This can take up to a minute",
        Key::TileDeviceOfflineDetail => {
            "The cloud reports this camera offline. It reconnects when it is back online, or press Retry."
        }
        Key::TileReasonCloud => "Cloud error",
        Key::TileReasonStream => "Stream error",
        Key::TileReasonKicked => "Opened elsewhere",
        Key::TileCantConnect => "Can't connect. Try again.",
        Key::ImageEncryptionDetail => {
            "Check the camera verification code or its LAN video (RTSP) encryption settings, then retry."
        }
        Key::EncryptionKeyDetail => {
            "Image encryption is on. Enter the verification code on the camera label."
        }
        Key::AuthFailedDetail => "Wrong password or verification code. Update it and retry.",
        Key::SecretStoreDetail => "Enter password for this session; it will not be saved.",
        Key::ProviderDetail => "Check your account and bridge, then retry.",
        Key::LiveNotSupportedDetail => {
            "This bridge has no live stream. Add the camera over LAN if it is on your network."
        }
        Key::FfmpegMissingDetail => "Reinstall Peeper to restore FFmpeg.",
        Key::OfflineDetail => "Camera not responding. Check power and network.",
        Key::WaitingForPicture => "Waiting for video…",
        Key::EnterVerificationCode => "Enter code",
        Key::OpenBridges => "Open Bridges",
        Key::AddLanCamera => "Add LAN camera",
        Key::AssignCamera => "Assign camera",
        Key::NotInGrid => "Not in grid",
        Key::TilePasswordHint => "Session password",
        Key::TileSubmit => "Confirm",
        Key::PtzProbeFailed => "PTZ unavailable",
        Key::PtzViaCloud => "PTZ via {brand} cloud",

        // Error kinds
        Key::ErrNotSupported => "not supported",
        Key::ErrAuth => "authentication failed",
        Key::ErrOffline => "offline",
        Key::ErrTimeout => "timed out",
        Key::ErrRateLimited => "rate limited",
        Key::ErrVendor => "vendor error",
        Key::ErrIncompatible => "incompatible",
        Key::ErrProtocol => "protocol error",
        Key::ErrSecretStoreUnavailable => "credential store unavailable",
        Key::ErrMedia => "media error",
        Key::ErrIo => "I/O error",
        Key::ErrInternal => "internal error",
        Key::ErrWhyNotSupported => "This camera or bridge can't do that. Try another option.",
        Key::ErrWhyAuth => "The password or code was not accepted. Check it and try again.",
        Key::ErrWhyOffline => "Can't reach the camera or service. Check the network and try again.",
        Key::ErrWhyTimeout => "No answer in time. Check the network and try again.",
        Key::ErrWhyRateLimited => "Too many tries in a short time. Wait a minute and try again.",
        Key::ErrWhyVendor => "The camera maker's service reported a problem. Try again later.",
        Key::ErrWhyIncompatible => {
            "This version does not work with Peeper. Update the bridge and try again."
        }
        Key::ErrWhyProtocol => {
            "The reply could not be understood. Restart the camera and try again."
        }
        Key::ErrWhySecretStore => {
            "Peeper can't open the password store. Restart Peeper and try again."
        }
        Key::ErrWhyMedia => {
            "The video could not be opened. Check the camera's stream settings and try again."
        }
        Key::ErrWhyIo => {
            "Peeper could not read or write a file. Check the free disk space and try again."
        }
        Key::ErrWhyInternal => "Something went wrong inside Peeper. Try again, or restart Peeper.",

        // Banners & toasts
        Key::SnapshotSaved => "Snapshot saved: {path}",
        Key::SnapshotFailed => "Could not take the snapshot. {error}",
        Key::RecordingSaved => "Video saved: {path}",
        Key::RecordingDiskFull => {
            "Recording stopped: disk full. Free space or pick another folder in Settings."
        }
        Key::RecordingIoFailed => {
            "Recording stopped because the file could not be written. Check the recording folder in Settings."
        }
        Key::SettingsSaveFailed => "Could not save settings.",
        Key::LayoutSaveFailed => "Could not save layout.",
        Key::BridgeNotRunning => "Bridge {id} is not running.",
        Key::BridgeNotInstalled => "Bridge {id} is not installed.",
        Key::LoginExpired => "Sign-in session expired. Please start again.",
        Key::LoginCheckFields => "Sign-in failed. Check your details and try again.",
        Key::LoginDone => "Signed in to {id}.",
        Key::LoginFailed => "Sign-in to {id} failed. {error}",
        Key::LoginRetry => "Sign-in to {id} was not sent. {error}",
        Key::AccountActionFailed => "Account action failed. {error}",
        Key::VerifyCodeSaved => "Verification code saved; reconnecting.",
        Key::VerifyCodeEphemeral => {
            "Using verification code for this session only (credential store unavailable)."
        }
        Key::PlaybackListFailed => "Could not load recordings. {error}",

        // Startup errors
        Key::DataDirError => "Cannot write to data folder:",
        Key::StartupFailed => {
            "Peeper could not start. If it is still listed in Task Manager, close it there and open Peeper again.\n\nDetails: {error}"
        }

        // Common actions & shell chrome
        Key::AddCamera => "Add camera",
        Key::AccountsAndBridges => "Accounts & bridges",
        Key::Settings => "Settings",
        Key::Cameras => "Cameras",
        Key::Snapshot => "Snapshot",
        Key::SnapshotNeedsLive => "Available only while live",
        Key::SnapshotSelectTile => "Snapshot (select a live tile first)",
        Key::Record => "Record",
        Key::RecordStop => "Stop recording",
        Key::RecordNeedsLive => "Available only while live",
        Key::RecordSelectTile => "Record (select a live tile first)",
        Key::RecordDir => "Recordings",
        Key::Playback => "Playback",
        Key::PlaybackSoon => "Playback (coming soon)",
        Key::PlaybackSelectTile => "Playback (select a camera first)",
        Key::PlaybackBackToLive => "Back to live",
        Key::ToggleSidebar => "Toggle camera list",
        Key::GridLayout => "{cells}-tile grid",
        Key::PageOf => "Page {page}/{pages}",
        Key::PrevPage => "Previous page",
        Key::NextPage => "Next page",
        Key::Fullscreen => "Fullscreen (double-click)",
        Key::ExitFullscreen => "Exit fullscreen (Esc)",
        Key::RemoveFromGrid => "Remove from grid",
        Key::AudioUnmute => "Unmute",
        Key::AudioMute => "Mute",
        Key::AudioFailed => "Can't play sound — check the speakers",
        Key::TalkHold => "Hold to talk",
        Key::Talking => "Talking",
        Key::TalkMicMissing => "No microphone found",
        Key::TalkMicDenied => {
            "Windows blocks the microphone — allow it in Settings › Privacy › Microphone"
        }
        Key::TalkUnsupported => "This camera can't take talk",
        Key::TalkAuth => "Wrong camera password — can't talk",
        Key::TalkProtocol => "The camera answered in an unexpected way",
        Key::TalkReset => "The camera closed the connection — try again in a moment",
        Key::TalkFailed => "Can't talk to the camera",
        Key::TileMore => "More",
        Key::QuickPrivacy => "Privacy",
        Key::QuickPrivacyTip => "Close the lens and stop the video",
        Key::QuickTracking => "Tracking",
        Key::QuickTrackingTip => "Turn to follow moving people",
        Key::QuickAlarmLight => "Light",
        Key::QuickAlarmLightTip => "Alarm light",
        Key::QuickFlip => "Flip",
        Key::QuickFlipTip => "Turn the picture upside down",
        Key::QuickSiren => "Siren",
        Key::QuickSirenTip => "Sound the siren",
        Key::QuickStatusLed => "LED",
        Key::QuickStatusLedTip => "Status light on the camera",
        Key::DeviceSheet => "Device",
        Key::DeviceModel => "Model",
        Key::DeviceFirmware => "Firmware",
        Key::DeviceSerial => "Serial",
        Key::DeviceWifi => "Wi-Fi",
        Key::DeviceUnknown => "Unknown",
        Key::StorageTitle => "Storage",
        Key::StorageLoading => "Reading…",
        Key::StorageReadFailed => "Couldn't read storage",
        Key::StorageNoCard => "No card",
        Key::StorageCardN => "Card {n}",
        Key::StorageNormal => "OK",
        Key::StorageUnformatted => "Not formatted",
        Key::StorageFormatting => "Formatting",
        Key::StorageError => "Card error",
        Key::StorageFree => "{free} free of {total}",
        Key::RebootButton => "Restart",
        Key::RebootConfirm => "Restart the camera? It goes offline for about a minute.",
        Key::TileRestarting => "Restarting…",
        Key::SirenConfirm => "Sound the siren?",
        Key::SirenStart => "Sound",
        Key::SirenOn => "Siren on",
        Key::SirenStop => "Stop siren",
        Key::PrivacyOn => "Privacy on",
        Key::QuickFailed => "Couldn't change the setting",
        Key::DetectionGroup => "Detection",
        Key::DetectionSensitivity => "Sensitivity",
        Key::DetectionSensitivityUp => "Increase sensitivity",
        Key::DetectionSensitivityDown => "Decrease sensitivity",
        Key::DetectionHuman => "Human",
        Key::DetectionVehicle => "Vehicle",
        Key::NightVisionGroup => "Night vision",
        Key::NightVisionSmart => "Smart",
        Key::NightVisionColor => "Colour",
        Key::NightVisionIr => "IR",
        Key::NightVisionOff => "Off",
        // Defence mode
        Key::DefenceModeHome => "Home",
        Key::DefenceModeAway => "Away",
        Key::DefenceModeSleep => "Sleep",
        Key::DefenceModeOff => "Off",
        Key::DefenceModeCurrent => "Current mode: {mode}",
        Key::DefenceScheduleTitle => "Defence schedule",
        Key::LiveQualityTitle => "Live quality",
        Key::LiveQualityAuto => "Auto",
        Key::LiveQualitySmooth => "Smooth",
        Key::LiveQualityHigh => "HD",
        Key::DefenceScheduleReadOnly => "Read-only (API shape not confirmed)",
        Key::AudioVolume => "Volume",
        Key::Dismiss => "Dismiss",
        Key::CloseDialog => "Close (Esc)",
        Key::Cancel => "Cancel",
        Key::Retry => "Retry",
        Key::RetryNow => "Retry now",
        Key::TileRetryingIn => "Retrying in {secs} s",
        Key::Save => "Save",
        Key::Close => "Close",
        Key::Apply => "Apply",
        Key::ResetDefault => "Reset",
        Key::Delete => "Delete",
        Key::Confirm => "Confirm",
        Key::Edit => "Edit",
        Key::Refresh => "Refresh",
        Key::Skip => "Skip",
        Key::Submit => "Submit",
        Key::EmptyTitle => "No cameras yet",
        Key::EmptyDetail => {
            "Add a LAN camera, import from EZVIZ Studio, or sign in to view cloud cameras."
        }
        Key::SignInTo => "Sign in to {brand}",
        Key::SignInCloud => "Sign in to a cloud account",

        // PTZ
        Key::PtzZoomIn => "Zoom in (+)",
        Key::PtzZoomOut => "Zoom out (−)",
        Key::PtzPad => "Pan/tilt: hold to move, or use arrow keys",
        Key::PtzSpeed => "PTZ speed: {label} (click to change)",
        Key::PtzSpeedSlow => "Slow",
        Key::PtzSpeedMedium => "Medium",
        Key::PtzSpeedFast => "Fast",
        Key::PtzPointMode => "Tap to point",
        Key::PtzPointTip => "Click video to centre camera",
        Key::ZoomResetTip => "Reset zoom (double-click)",
        Key::ZoomMenuReset => "Reset zoom",
        Key::SharpChipOn => "Sharp",
        Key::SharpChipOnTip => {
            "Sharper zoom is on: the zoomed picture is upscaled and sharpened. Click to turn it off; turn it on again in Settings."
        }
        Key::SharpChipDecodeOnly => "Sharp: decode only",
        Key::SharpChipDecodeOnlyTip => {
            "The sharpening shader is not available on this graphics card, so only the zoomed part is decoded at full detail. Click to turn Sharper zoom off; turn it on again in Settings."
        }
        Key::SharpChipUnavailable => "Sharp unavailable",
        Key::SharpChipUnavailableTip => {
            "The sharpening shader is not available on this graphics card and detection needs the full picture, so the zoom is not sharpened. Click to turn Sharper zoom off; turn it on again in Settings."
        }
        Key::PtzPreset => "Presets",
        Key::PtzPresetNumbered => "Position {n}",
        Key::PtzNoPresets => "No presets",
        Key::PtzPresetSave => "Save position",
        Key::PtzPresetSaveTitle => "Save position",
        Key::PtzPresetRename => "Rename",
        Key::PtzPresetRenameTitle => "Rename position",
        Key::PtzPresetDelete => "Delete position",
        Key::PtzPresetNameHint => "Position name (optional)",
        Key::PtzPresetSaveFailed => "Could not save the position. {error}",
        Key::PtzPresetDeleteFailed => "Could not delete the position. {error}",
        Key::PtzPresetNoPreview => "No preview yet",
        Key::PtzPresetRenameFailed => {
            "The camera did not take the new name, so it is saved only in Peeper. {error}"
        }
        Key::PtzPresetRenameLocalOnly => {
            "This camera cannot store preset names, so the name is saved only in Peeper."
        }
        Key::PtzPresetViewCards => "Preset cards",
        Key::PtzPresetViewList => "Preset list",
        Key::PtzPresetViewTable => "Preset table",
        Key::PtzPresetGo => "Go to position",
        Key::PtzPresetSelect => "Select position",
        Key::PtzPresetColIndex => "#",
        Key::PtzPresetColName => "Name",
        Key::PtzPresetColSource => "Source",
        Key::PtzPresetColSchedule => "Schedule",
        Key::PtzPresetColActions => "Actions",
        Key::PtzPresetSourceCamera => "Camera",
        Key::PtzPresetSourceCloud => "Cloud",
        Key::PtzPresetSourceLocal => "Peeper",
        Key::PtzPresetSourceNone => "Default",
        Key::PtzPresetSourceCameraTip => "Name reported by the camera",
        Key::PtzPresetSourceCloudTip => "Name from the cloud account",
        Key::PtzPresetSourceLocalTip => "Name saved locally in Peeper",
        Key::PtzPresetSourceNoneTip => "No custom name; numbered by position",
        Key::PtzPresetSchedulePaused => "Paused",
        Key::PtzPresetScheduleNone => "None",

        // Window chrome
        Key::WindowMinimize => "Minimize",
        Key::WindowMaximize => "Maximize",
        Key::WindowRestore => "Restore",
        Key::WindowClose => "Close",

        // Playback
        Key::PlaybackSdBadge => "SD card",
        Key::PlaybackViaCloudBadge => "SD card · Cloud",
        Key::PlaybackPrevDay => "Previous day",
        Key::PlaybackNextDay => "Next day",
        Key::PlaybackToday => "Today",
        Key::PlaybackRefresh => "Reload recordings",
        Key::PlaybackLoading => "Loading recordings…",
        Key::PlaybackUnsupportedTitle => "Playback unavailable",
        Key::PlaybackUnsupportedDetail => {
            "LAN cameras do not support playback yet. Sign in to a cloud account to view SD card recordings."
        }
        Key::PlaybackEmptyTitle => "No recordings for this day",
        Key::PlaybackEmptyDetail => "Choose another date above to check.",
        Key::PlaybackNoCardTitle => "No SD card in this camera",
        Key::PlaybackFailedTitle => "Could not load recordings",
        Key::PlaybackPickSegment => "Select a segment on the timeline below to play",
        Key::PlaybackPlayLatest => "Play latest",
        Key::PlaybackSegmentsCount => "{count} segments",
        Key::PlaybackCloudLegend => "Cloud",
        Key::PlaybackCloudNotPlayable => "Cloud recordings can't play in Peeper yet",
        Key::PlaybackJumpToEvent => "Jump to event",
        Key::PlaybackEventsLoading => "Loading events…",
        Key::PlaybackLegendRecorded => "Recorded",
        Key::PlaybackLegendPerson => "Person",
        Key::PlaybackLegendOther => "Motion, other",
        Key::PlaybackSnapshot => "Save picture",
        Key::ClipExport => "Save clip",
        Key::PlaybackPause => "Pause",
        Key::PlaybackResume => "Resume",
        Key::PlaybackBack10 => "Back 10 seconds",
        Key::PlaybackForward10 => "Forward 10 seconds",
        Key::PlaybackSpeedUnsupported => "This camera's recordings can't change playback speed",
        Key::PlaybackPlaySelection => "Play from start of selection",
        Key::PlaybackClearSelection => "Clear selection (Esc)",
        Key::PlaybackSelectHint => "Drag on the timeline to select a stretch",
        Key::PlaybackPaused => "Paused",
        Key::PlaybackSpeedHalf => "0.5×",
        Key::PlaybackSpeedGroup => "Playback speed",
        Key::ClipFrom => "Start",
        Key::ClipTo => "End",
        Key::ClipFolder => "Folder",
        Key::ClipHint => "Time as HH:MM:SS, up to 10 minutes.",
        Key::ClipSave => "Save",
        Key::ClipBadTime => "Enter time as HH:MM:SS.",
        Key::ClipOrder => "End must be after start.",
        Key::ClipTooLong => "A clip can be at most 10 minutes.",
        Key::ClipSaving => "Saving clip… {percent}%",
        Key::ClipSaved => "Clip saved: {path}",
        Key::ClipOpenFolder => "Open folder",
        Key::ClipNoVideo => "No video in this range.",
        Key::ClipDiskFull => "Disk is full. Clip not saved.",
        Key::ClipIoFailed => "Could not save the clip.",

        // Verify code dialog
        Key::VerifyCodeTitle => "Verification code",
        Key::VerifyCodeDetail => "Enter the 6-character code on the camera label.",
        Key::VerifyCodeTooltip => "Or the custom code set in the EZVIZ app.",
        Key::VerifyCodeHint => "Verification code",

        // Settings dialog
        Key::SettingsAppearance => "Appearance",
        Key::SettingsLanguage => "Language",
        Key::SettingsTheme => "Theme",
        Key::SettingsAccent => "Accent colour",
        Key::SettingsAccentHint => "Highlights, selected items and buttons.",
        Key::SettingsSystemTitleBar => "Use system title bar",
        Key::SettingsPopupsOnTop => "Keep popups on top of other windows",
        Key::SettingsPopupsOnTopHint => {
            "On: popups stay above other apps, even after you switch away. Off: they move with Peeper and go behind other apps on Alt+Tab."
        }
        Key::SettingsStorage => "Storage",
        Key::SettingsAdvanced => "Advanced",
        Key::SettingsAccounts => "Accounts & bridges",
        Key::SettingsBrowse => "Browse…",
        Key::CameraLabelChannel => "Ch",
        Key::SettingsGamepad => "Gamepad",
        Key::PadEnable => "Use a gamepad",
        Key::DetectTitle => "Detection",
        Key::DetectModeOff => "Off",
        Key::DetectModeMotion => "Motion",
        Key::DetectModeObjects => "Objects",
        Key::DetectPerson => "Person",
        Key::DetectVehicle => "Vehicle",
        Key::DetectAnimal => "Animal",
        Key::DetectMotion => "Motion",
        Key::SettingsDetection => "Local detection",
        Key::DetectEnable => "Detect people, vehicles and motion on this computer",
        Key::DetectDevice => "Detection device",
        Key::DetectDeviceNote => {
            "Auto uses the graphics card when it works and the processor otherwise. Eco mode runs Auto on the processor to save memory."
        }
        Key::DetectDeviceAuto => "Auto",
        Key::DetectDeviceGpu => "GPU",
        Key::DetectDeviceCpu => "CPU",
        Key::DetectSpeed => "Detection speed",
        Key::DetectSpeedNote => {
            "Higher speed follows moving objects more closely but uses more CPU or GPU."
        }
        Key::DetectSpeedSaver => "Saver",
        Key::DetectSpeedBalanced => "Balanced",
        Key::DetectSpeedRealtime => "Real-time",
        Key::DetectBackendGpu => "GPU (DirectML)",
        Key::DetectBackendCpu => "CPU",
        Key::DetectBackendCpuFallback => "CPU (GPU unavailable)",
        Key::DetectBackendCpuEco => "CPU (Eco)",
        Key::DetectStatusDevice => "Device:",
        Key::DetectMaxCameras => "Cameras at once",
        Key::DetectSensitivity => "Motion sensitivity",
        Key::DetectBorder => "Highlight the tile border",
        Key::DetectNotify => "Add detections to notifications",
        Key::DetectStatusOff => "Local detection is off.",
        Key::DetectStatusNoCameraAdded => {
            "Detection is on. Add a camera first, then set it to Motion or Objects."
        }
        Key::DetectStatusNoCamera => {
            "Detection is on, but no camera uses it yet. Set a camera to Motion or Objects."
        }
        Key::DetectStatusWorkerFailed => "Detection could not start; see the log.",
        Key::DetectStatusStarting => "Waiting for the first picture.",
        Key::DetectStatusRunning => "Detection is running.",
        Key::DetectStatusNoFrames => {
            "No picture was analysed lately. Cameras set to Motion or Objects must be visible in the grid."
        }
        Key::DetectModelMissing => {
            "Objects is unavailable: the model file is missing. Motion still works; reinstall Peeper to get Objects back."
        }
        Key::DetectModelFailed => {
            "Objects is unavailable: the model could not be loaded (see the log). Motion still works."
        }
        Key::DetectPerCameraHint => "Choose the mode per camera in its More menu.",
        Key::DetectAllCameras => "Turn on Objects for all cameras",
        Key::DetectTileModel => "Objects: model unavailable",
        Key::DetectTileWorkerFailed => "Detection could not start",
        Key::DetectTileLimit => "Not analysed: limit of {n} reached",
        Key::DetectLimitNote => {
            "{on} cameras are set to Motion or Objects, but only {n} are analysed at once. Raise \"Cameras at once\" to include the rest."
        }
        Key::PadNone => "No controller found",
        Key::PadKindXbox => "Xbox style",
        Key::PadKindPlayStation => "PlayStation style",
        Key::PadKindGeneric => "Other controller",
        Key::PadDeadzone => "Deadzone",
        Key::PadSpeed => "PTZ speed",
        Key::PadInvertY => "Invert Y",
        Key::PadBackground => "Work in the background",
        Key::PadButtons => "Buttons",
        Key::PadPressButton => "Press a button…",
        Key::PadBindTip => "Click, then press a pad button",
        Key::PadTest => "Test",
        Key::PadReset => "Reset to default",
        Key::PadSticks => {
            "Left stick pans and tilts, right stick moves the zoom, LT/RT (L2/R2) zoom."
        }
        Key::PadPresetHint => "Hold {button} + D-pad: preset 1–4",
        Key::PadConnected => "{name} connected",
        Key::PadDisconnected => "{name} disconnected",
        Key::PadNoPtz => "This camera can't pan or tilt",
        Key::PadNoPreset => "No preset {n}",
        Key::PadActFullscreen => "Fullscreen",
        Key::PadActBack => "Back",
        Key::PadActSnapshot => "Snapshot",
        Key::PadActAudio => "Mute",
        Key::PadActMore => "More menu",
        Key::PadActLayout => "Cycle grid",
        Key::PadActPrev => "Previous",
        Key::PadActNext => "Next",
        Key::PadActUp => "Up",
        Key::PadActDown => "Down",
        Key::PadActLeft => "Left",
        Key::PadActRight => "Right",
        Key::SettingsShortcuts => "Shortcuts",
        Key::ShortcutsIntro => {
            "Keys that work in the main window. They pause while you type in a text field."
        }
        Key::ShortcutCatView => "View",
        Key::ShortcutCatLayout => "Layout",
        Key::ShortcutCatCamera => "Camera",
        Key::ShortcutCatPtz => "Camera movement",
        Key::ShortcutCatApp => "App",
        Key::ShortcutChange => "Change",
        Key::ShortcutResetAll => "Reset all shortcuts",
        Key::ShortcutPress => "Press a key for “{action}”. Esc cancels.",
        Key::ShortcutUnbound => "Not set",
        Key::ShortcutReserved => "{key} is reserved and can't be used.",
        Key::ShortcutUsedBy => "Conflict: {key} is used by “{action}”.",
        Key::ShortcutHoldHint => "Hold the key",
        Key::ShortcutPressKey => "Press a key…",
        Key::ShortcutUseHere => "Use {key} here",
        Key::ShortcutConflictUnset => "“{action}” will become Not set.",
        Key::ShortcutConflictLose => "“{action}” will lose {key}.",
        Key::ShortcutResetAllAsk => "Reset all shortcuts?",
        Key::ShortcutKeyCtrl => "Control",
        Key::ShortcutKeyShift => "Shift",
        Key::ShortcutKeyAlt => "Alt",
        Key::ShortcutKeyJoin => " plus ",
        Key::ShortcutKeyUp => "Up arrow",
        Key::ShortcutKeyDown => "Down arrow",
        Key::ShortcutKeyLeft => "Left arrow",
        Key::ShortcutKeyRight => "Right arrow",
        Key::ShortcutKeyComma => "Comma",
        Key::ShortcutKeyPeriod => "Period",
        Key::ShortcutKeyMinus => "Minus",
        Key::ShortcutKeyPlus => "Plus",
        Key::ShortcutKeyEquals => "Equals",
        Key::ShortcutKeySpace => "Space",
        Key::ActFullscreen => "Fullscreen the focused camera",
        Key::ActFocusNext => "Focus the next camera",
        Key::ActFocusPrev => "Focus the previous camera",
        Key::ActSearch => "Search cameras",
        Key::ActLayout1 => "1 camera layout",
        Key::ActLayout4 => "4 camera layout",
        Key::ActLayout9 => "9 camera layout",
        Key::ActLayout16 => "16 camera layout",
        Key::ActSnapshot => "Take a snapshot",
        Key::ActRecord => "Start or stop recording",
        Key::ActMute => "Sound on or off",
        Key::ActTalk => "Hold to talk",
        Key::ActPtzUp => "Tilt up",
        Key::ActPtzDown => "Tilt down",
        Key::ActPtzLeft => "Pan left",
        Key::ActPtzRight => "Pan right",
        Key::ActPtzZoomIn => "Zoom in",
        Key::ActPtzZoomOut => "Zoom out",
        Key::ActEco => "Eco mode on or off",
        Key::ActSettings => "Open settings",
        Key::ActNotifications => "Show or hide notifications",
        Key::ActQuickPrivacy => "Privacy mode on or off",
        Key::ActQuickTracking => "Auto tracking on or off",
        Key::ActQuickAlarmLight => "Alarm light on or off",
        Key::ActQuickImageFlip => "Flip the picture",
        Key::ActQuickStatusLed => "Status light on or off",
        Key::ActQuickSiren => "Sound the siren",
        Key::ActPresetSchedule => "Open the preset schedule",
        Key::ActDeviceSheet => "Open the device sheet",
        Key::PinSection => "Pin to the hover bar",
        Key::PinSound => "Sound",
        Key::PinAction => "Pin {name} to the bar",
        Key::UnpinFromBar => "Unpin from the bar",
        Key::AudioVolumeAt => "Volume {pct}%",
        Key::LangSystem => "System",
        Key::LangVi => "Tiếng Việt",
        Key::LangEn => "English",
        Key::ThemeSystem => "System",
        Key::ThemeLight => "Light",
        Key::ThemeDark => "Dark",
        Key::AccentBlue => "Blue",
        Key::AccentTeal => "Teal",
        Key::AccentGreen => "Green",
        Key::AccentAmber => "Amber",
        Key::AccentRose => "Rose",
        Key::AccentViolet => "Violet",
        Key::AccentGraphite => "Graphite",
        Key::AccentWindows => "Follow Windows accent",
        Key::SettingsSnapshotsDir => "Snapshots",
        Key::SettingsDirTooltip => {
            "Enter a full path, then click Apply. Drive C: works, but a different drive is recommended."
        }
        Key::SettingsEco => "Eco mode",
        Key::SettingsEcoHint => {
            "Uses as little CPU and power as possible. Alarms still arrive. Auto quality plays the sub stream, redraws are capped, local detection runs at the Saver speed, and cameras without detection stop while the window is hidden or not in focus."
        }
        Key::SettingsMcpAllow => "Allow AI agents (MCP)",
        Key::SettingsMcpAllowHint => {
            "Lets an AI app you run on this PC, such as Claude, read the camera list, snapshots, recent alarms and the update status. It connects to a web address on this PC only (127.0.0.1) and needs a secret token. Other programs and users on this PC can reach that address, and only the token stops them, so keep this off on a shared Windows account. Off by default."
        }
        Key::SettingsMcpControl => "Let AI agents control Peeper",
        Key::SettingsMcpControlHint => {
            "Also lets them open a camera, change the layout, start or stop recording, switch Eco mode and detection, and move PTZ cameras. Needs the switch above."
        }
        Key::McpConfirmation => "Ask before AI actions",
        Key::McpConfirmationHint => {
            "Control asks before an AI app changes something. All also asks before it reads. A prompt you do not answer in 60 seconds is denied."
        }
        Key::McpConfirmNever => "Never",
        Key::McpConfirmControl => "Control",
        Key::McpConfirmAll => "All",
        Key::McpPromptTitle => "AI agent request",
        Key::McpPromptWants => "wants to:",
        Key::McpAllowOnce => "Allow once",
        Key::McpAllowSession => "Allow for this session",
        Key::McpAllowSessionHint => {
            "Applies to this agent connection until it closes or the rules change."
        }
        Key::McpDeny => "Deny",
        Key::McpActHello => "Introduce itself",
        Key::McpActAppStatus => "Read the app status",
        Key::McpActListCameras => "List the cameras",
        Key::McpActSnapshot => "Take a snapshot from {camera}",
        Key::McpActAlarms => "Read the {n} newest alarms",
        Key::McpActAlarmsPictures => "Read the {n} newest alarms with their pictures",
        Key::McpActGetEco => "Read Eco mode",
        Key::McpActUpdateStatus => "Check the update status",
        Key::McpActFocus => "Show {camera} in the main window",
        Key::McpActLayoutNone => "Change the layout",
        Key::McpActLayoutGrid => "Show {grid} tiles per page",
        Key::McpActLayoutPage => "Go to page {page}",
        Key::McpActLayoutGridPage => "Show {grid} tiles per page and go to page {page}",
        Key::McpActRecordOn => "Start recording {camera}",
        Key::McpActRecordOff => "Stop recording {camera}",
        Key::McpActEcoOn => "Turn Eco mode on",
        Key::McpActEcoOff => "Turn Eco mode off",
        Key::McpActDetectOn => "Turn detection on for {camera}",
        Key::McpActDetectOff => "Turn detection off for {camera}",
        Key::McpActPtzMove => "Move {camera}: {direction}, for {ms} ms",
        Key::McpActPtzGoto => "Move {camera} to the preset {preset}",
        Key::McpCameraFallback => "a camera",
        Key::McpDirLeft => "left",
        Key::McpDirRight => "right",
        Key::McpDirUp => "up",
        Key::McpDirDown => "down",
        Key::McpDirZoomIn => "zoom in",
        Key::McpDirZoomOut => "zoom out",
        Key::SettingsMcpConnected => "An AI agent is connected.",
        Key::SettingsMcpConnectTitle => "Connect an AI app",
        Key::SettingsMcpConnectHint => {
            "Peeper must be running. Pick your AI app and copy its setup. The token is not in the copies: set it as shown, or paste it from Copy token."
        }
        Key::SettingsMcpCopy => "Copy",
        Key::SettingsMcpCopyWhat => "Copy: {what}",
        Key::SettingsMcpCopied => "Copied",
        Key::McpHttpTitle => "Local connection",
        Key::McpHttpStatusRunning => "The HTTP server is running.",
        Key::McpHttpStatusPortBusy => "Another program is using this port. Choose another port.",
        Key::McpHttpStatusFailed => {
            "The HTTP server could not start or stopped too often. Turn Allow AI agents off and on to try again."
        }
        Key::McpHttpStatusNoToken => {
            "Windows would not store the token, so the HTTP server is off."
        }
        Key::McpHttpStatusBroken => {
            "An AI agent request failed inside Peeper, so agent access is off. Restart Peeper to turn it back on."
        }
        Key::McpHttpUrl => "Address",
        Key::McpHttpPort => "Port: {port}",
        Key::McpHttpNewPort => "Choose another port",
        Key::McpHttpToken => "Token (keep it secret)",
        Key::McpHttpReveal => "Reveal",
        Key::McpHttpHide => "Hide",
        Key::McpHttpCopyToken => "Copy token",
        Key::McpHttpRegenerate => "Regenerate",
        Key::McpHttpRegenerateAsk => {
            "Make a new token? Connected AI apps will disconnect until you give them the new token."
        }
        Key::McpHttpRegenerated => {
            "New token made. The old one no longer works; update your AI apps."
        }
        Key::McpAccessMigratedOff => {
            "AI agent access is off. Agents now connect over a local HTTP port, so turn it on again in Settings > MCP if you want that."
        }
        Key::McpHttpRegenerateFailed => {
            "Windows would not store the new token. The HTTP server is off; the old token is unchanged."
        }
        Key::McpHttpClaudeCode => {
            "Claude Code: run this in a terminal (set the PEEPER_MCP_TOKEN environment variable to the token first)"
        }
        Key::McpHttpClaudeCodeJson => {
            "Claude Code: .mcp.json (set the PEEPER_MCP_TOKEN environment variable to the token first)"
        }
        Key::McpHttpVsCode => "VS Code: mcp.json (it asks for the token once)",
        Key::McpHttpCursor => {
            "Cursor: mcp.json (set the PEEPER_MCP_TOKEN environment variable to the token first)"
        }
        Key::McpCodex => {
            "Codex: run this in a terminal (set the PEEPER_MCP_TOKEN environment variable to the token first)"
        }
        Key::McpGemini => {
            "Gemini CLI: settings.json (replace <token> with the token; use Copy token above)"
        }
        Key::McpOrca => {
            "Orca: Settings > MCP servers > Add a server, paste this (replace <token> with the token; use Copy token above). A bare URL does not work"
        }
        Key::McpDesktopTitle => "Claude Desktop",
        Key::McpDesktopInstall => "Install in Claude Desktop",
        Key::McpDesktopStep1 => {
            "1. Claude Desktop opens and asks to install the Peeper extension. Approve it."
        }
        Key::McpDesktopStep2 => {
            "2. When it asks, enter the port {port} and paste the token (use Copy token above)."
        }
        Key::McpDesktopMissing => {
            "The Claude Desktop extension (peeper.mcpb) is not next to peeper.exe in this build."
        }
        Key::McpDesktopOpenFailed => "Could not open the extension. Is Claude Desktop installed?",
        Key::McpHttpCopyHint => {
            "The token is secret. Paste it only into your AI app. A copied token is excluded from clipboard history and cloud sync, then cleared after 30 seconds if unchanged."
        }
        Key::McpHttpCopyFailed => {
            "The token could not be copied securely. Check clipboard access and try again."
        }
        Key::McpEcoStopped => {
            "Eco mode has stopped this camera's stream because the Peeper window is not in view, so there is no picture. Turn Eco mode off (set_eco_mode) or bring the window back, then try again."
        }
        Key::SettingsDecode => "Decoding",
        Key::SettingsDecodeAuto => "Auto",
        Key::SettingsDecodeCpu => "CPU",
        Key::SettingsDecodeTooltip => {
            "Auto uses the GPU when it can, otherwise the CPU. GPU always tries the GPU. CPU never uses it."
        }
        Key::SettingsDecodeGpu => "GPU",
        Key::SettingsDecodeAdapter => "Graphics card for video",
        Key::SettingsDecodeAdapterDefault => "System default",
        Key::SettingsDecodeAdapterMissing => "Chosen GPU not found, using {name}",
        Key::DecodeNowGpuAll => "Now: GPU ({adapter}) on all {n} cameras",
        Key::DecodeNowGpuOne => "Now: GPU ({adapter}) on 1 camera",
        Key::DecodeNowMixed => {
            "Now: GPU ({adapter}) on {gpu} of {total} cameras; {cpu} on CPU: {reason}"
        }
        Key::DecodeNowCpu => "Now: CPU ({reason})",
        Key::DecodeNowNone => "Now: no camera is playing",
        Key::DecodeReasonModeCpu => "Decoding is set to CPU",
        Key::DecodeReasonEnvOverride => "forced by CAMDECK_DECODE",
        Key::DecodeReasonNoHardwareGpu => "no hardware GPU found",
        Key::DecodeReasonSoftwareAdapter => "the graphics adapter is software only",
        Key::DecodeReasonUnsupported => "{what} not supported by this GPU",
        Key::DecodeReasonOpenFailed => "the GPU could not start playing video",
        Key::DecodeReasonNoFirstFrame => "the GPU showed no picture",
        Key::DecodeReasonDeviceLost => "the GPU stopped responding",
        Key::SettingsSharperZoom => "Sharper zoom",
        Key::SettingsSharperZoomAuto => "Auto",
        Key::SettingsSharperZoomOff => "Off",
        Key::SettingsSharperZoomTooltip => {
            "Sharpens a zoomed-in camera. Off uses the plain picture and the least CPU."
        }
        Key::SettingsMuteWhileTalking => "Mute live audio while talking (reduces echo)",
        Key::SettingsMuteWhileTalkingHint => {
            "Off: you hear the camera while you talk. Turn on if the camera hears itself and echoes."
        }
        Key::SettingsLogLevel => "Log level",
        Key::SettingsLogDefault => "Default",
        Key::SettingsLogRestartTip => "Applies after restart.",
        Key::SettingsDataDir => "Data folder",
        Key::DirRejectedNotAbsolute => "Enter a full path (e.g. E:\\Peeper).",

        // Notification settings
        Key::SettingsNotifications => "Notifications",
        Key::SettingsNotificationsEnabled => "Enable system notifications",
        Key::SettingsNotificationsDnd => "Do Not Disturb",
        Key::SettingsNotificationsCameras => "Notify for cameras",
        Key::SettingsNotificationsKinds => "Event kinds",

        // Notification centre & events
        Key::NotificationsTitle => "Notifications",
        Key::NotificationsBellTooltip => "Notifications",
        Key::NotificationsMarkAllRead => "Mark all read",
        Key::NotificationsFilterAllCameras => "All cameras",
        Key::NotificationsFilterAllKinds => "All kinds",
        Key::NotificationsFilterCamera => "Camera",
        Key::NotificationsFilterKind => "Kind",
        Key::NotificationsViewPicture => "View picture",
        Key::NotificationsViewPlayback => "Playback",
        Key::NotificationsPictureError => "Could not display image.",
        Key::NotificationsPictureLoading => "Loading image…",
        Key::NotificationsPrevPicture => "Previous picture",
        Key::NotificationsNextPicture => "Next picture",
        Key::NotificationsPlaybackAt => "Playback at this time",
        Key::NotificationsEnlargePicture => "Enlarge picture",
        Key::NotificationsPreviewUnavailable => {
            "Preview unavailable. Click to try opening the picture."
        }
        Key::ErrorEventsNotSupported => "Device does not support event pictures.",
        Key::ErrorDeviceNotFound => "Device not found.",
        Key::EventKindMotion => "Motion detected",
        Key::EventKindPerson => "Person detected",
        Key::EventKindVehicle => "Vehicle detected",
        Key::EventKindPet => "Pet detected",
        Key::EventKindFace => "Face detected",
        Key::EventKindLineCrossing => "Line crossing",
        Key::EventKindIntrusion => "Area intrusion",
        Key::EventKindPir => "PIR alarm",
        Key::EventKindSound => "Sound detected",
        Key::EventKindBabyCry => "Baby crying",
        Key::EventKindDoorbell => "Doorbell",
        Key::EventKindTamper => "Lens blocked",
        Key::EventKindSceneChange => "Scene changed",
        Key::EventKindVideoLoss => "Video lost",
        Key::EventKindDoorContact => "Door sensor",
        Key::EventKindEmergency => "Emergency",
        Key::EventKindSmoke => "Smoke",
        Key::EventKindGas => "Gas leak",
        Key::EventKindWaterLeak => "Water leak",
        Key::EventKindLowBattery => "Low battery",
        Key::EventKindStorage => "Storage error",
        Key::EventKindOffline => "Went offline",
        Key::EventKindOnline => "Back online",
        Key::EventKindPrivacy => "Privacy changed",
        Key::EventKindDefence => "Defence changed",
        Key::EventKindOther => "Alert",
        Key::EventKindRawCode => "Vendor code: {code}",
        Key::CameraGeneric => "Camera",
        Key::TimeJustNow => "Just now",
        Key::TimeMinutesAgo => "{n}m ago",
        Key::TimeHoursAgo => "{n}h ago",
        Key::TimeYesterday => "Yesterday",
        Key::TimeDaysAgo => "{n}d ago",

        // Add / Edit camera dialog
        Key::AddCamSavedHeading => "LAN cameras",
        Key::AddCamScanHeading => "On network",
        Key::AddCamRescan => "Rescan",
        Key::AddCamScanning => "Scanning…",
        Key::AddCamScanFailed => {
            "The scan could not finish. Check that this PC is on the same network as the cameras, then scan again."
        }
        Key::AddCamScanEmpty => "No cameras found. Enter details below.",
        Key::AddCamUse => "Use",
        Key::AddCamDetailsHeading => "Camera details",
        Key::AddCamEditHeading => "Edit camera",
        Key::AddCamName => "Name",
        Key::AddCamIp => "IP address",
        Key::AddCamBrand => "Brand",
        Key::AddCamPassword => "Password",
        Key::AddCamPasswordOptional => "Optional",
        Key::AddCamAdvanced => "Advanced",
        Key::AddCamUsername => "Username",
        Key::AddCamRtspPort => "Video port (RTSP)",
        Key::AddCamOnvifPort => "Control port (ONVIF)",
        Key::AddCamMainPath => "Main path",
        Key::AddCamSubPath => "Sub path",
        Key::AddCamPresetHintEzviz => {
            "Turn on LAN video streaming (RTSP) in the EZVIZ app. Password is the 6-character code on the camera label."
        }
        Key::AddCamPresetHintImou => {
            "Password is the Safety Code on the camera label, or your custom device password."
        }
        Key::AddCamPresetHintGeneric => "Enter the video path (RTSP) from your camera manual.",
        Key::AddCamTest => "Test",
        Key::AddCamTesting => "Testing connection…",
        Key::AddCamTestOk => "Connected. {summary}",
        Key::AddCamTestFailed => {
            "Could not connect. Check the address, port and password, then test again."
        }
        Key::AddCamAdd => "Add",
        Key::AddCamPasswordSection => "Password",
        Key::AddCamNewPasswordHint => "New password",
        Key::AddCamClearPassword => "Clear password",
        Key::AddCamPasswordSaved => "Password saved.",
        Key::AddCamPasswordCleared => "Saved password cleared.",
        Key::AddCamErrMissingName => "Enter a camera name.",
        Key::AddCamErrMissingHost => "Enter an IP address or host.",
        Key::AddCamErrBadHost => "Invalid address. Enter only an IP or hostname.",
        Key::AddCamErrBadPort => "Port must be 1–65535.",
        Key::AddCamErrEmptySecret => "Enter a new password first.",
        Key::AddCamErrStore => "Could not save password. Check Windows Credential Manager.",
        Key::CapLive => "Live video",
        Key::CapLiveStreams => "Live video ({streams})",
        Key::CapSnapshot => "Snapshot",
        Key::CapAudio => "Audio",
        Key::CapNone => "No capabilities detected",

        // Bridges dialog
        Key::BridgesHelper => "Enable a bridge and sign in for cloud cameras.",
        Key::BridgesNone => "No bridges installed.",
        Key::BridgeStateNotRunning => "Stopped",
        Key::BridgeStateStarting => "Starting",
        Key::BridgeStateRunning => "Running",
        Key::BridgeStateIncompatible => "Incompatible",
        Key::BridgeStateCrashed => "Crashed",
        Key::BridgeStateBackoff => "Retry in {secs} s",
        Key::BridgeStateDisabled => "Disabled",
        Key::BridgeDisabledHint => "Disabled after repeated errors.",
        Key::BridgeLogTooltip => "Log: {path}",
        Key::BridgeConnect => "Connect",
        Key::BridgeDisconnect => "Disconnect",
        Key::BridgeSignOut => "Sign out",
        Key::BridgeSignIn => "Sign in",
        Key::BridgeAddAccount => "Add account",
        Key::CloudOnline => "Online",
        Key::CloudOffline => "Offline",
        Key::CloudHasPtz => "PTZ",
        Key::CloudAdd => "Add",
        Key::CloudAddTooltip => "Add to grid",
        Key::CloudInGrid => "In grid",
        Key::CloudMatchesLan => "Linked: \"{name}\"",
        Key::CloudMatchesLanTooltip => "Uses LAN video; cloud PTZ when needed.",
        Key::CaptchaRefresh => "New code",
        Key::CaptchaUnreadable => "Could not display image. Click New code.",
        Key::CaptchaAlt => "Verification image",

        // Import dialog
        Key::ImportDialogTitle => "Import from EZVIZ Studio",
        Key::ImportHelper => "Check IPs, then click Import. Passwords come later.",
        Key::ImportNoScanner => "Network scan unavailable. Enter IPs manually.",
        Key::ImportLoadFailed => {
            "Could not read the EZVIZ Studio data. Close EZVIZ Studio and try again."
        }
        Key::ImportNotFound => "EZVIZ Studio data not found.",
        Key::ImportStudioDirHint => {
            "To import from another folder, set CAMDECK_STUDIO_DIR to it and restart Peeper."
        }
        Key::ImportEmpty => "No cameras found in EZVIZ Studio.",
        Key::ImportColName => "Name",
        Key::ImportColSerial => "Serial",
        Key::ImportColIp => "IP",
        Key::ImportIpLabel => "IP address",
        Key::ImportIpFoundTip => "Found on network",
        Key::ImportIpInvalid => "Invalid IP",
        Key::ImportScanning => "Scanning…",
        Key::ImportScanFailed => {
            "The network scan failed. Check the network, or enter the camera IPs by hand."
        }
        Key::ImportFoundDevices => "Found {count} on the network",
        Key::Details => "Details",
        Key::ImportCamerasHeading => "Cameras to import",
        Key::BridgesAccountsHeading => "Accounts",
        Key::BridgesCloudHeading => "Cloud cameras",
        Key::ImportSource => "Source: {path}",
        Key::ImportPrevious => "Previously imported at {at}. Importing again adds new cameras.",
        Key::ImportLayout => "Studio layout: {cells} tiles, {assigned} cameras",
        Key::ImportPhotoAccepted => "Snapshot folder: {path}",
        Key::ImportPhotoSkipped => "Skipped snapshot folder {path} ({reason}).",
        Key::ImportSkipReasonRelative => "not a full path",
        Key::ImportActionCount => "Import ({count})",
        Key::ImportNeedIpTip => "Enter at least one IP address.",

        // Start-up and updates (settings), About
        Key::SettingsStartup => "Start-up and updates",
        Key::SettingsRunOnStartup => "Start Peeper when I sign in to Windows",
        Key::SettingsRunOnStartupFailed => "Could not change the Windows start-up setting.",
        Key::SettingsStartMinimized => "Start minimised to tray",
        Key::SettingsStartMinimizedHint => {
            "Opens hidden in the notification area when Windows starts."
        }
        Key::SettingsCloseToTray => "Close button keeps Peeper running in the tray",
        Key::SettingsCloseToTrayHint => {
            "Hides the window instead of quitting so detection, schedules and MCP keep running."
        }
        Key::TrayOpen => "Open Peeper",
        Key::TrayQuit => "Quit",
        Key::SettingsAutoUpdates => "Check for updates automatically",
        Key::SettingsAutoDownload => "Download updates in the background",
        Key::SettingsAbout => "About Peeper...",
        Key::AboutTitle => "About Peeper",
        Key::AboutVersion => "Version {version}",
        Key::AboutMadeBy => "Made by Le Thuc Thanh Tu",
        Key::AboutLicense => "Licence: MIT OR Apache-2.0",
        Key::AboutNotices => "Third-party licences",
        Key::AboutNoticesFailed => "Could not open THIRD_PARTY_NOTICES.md.",
        Key::UpdateCheck => "Check for updates",
        Key::UpdateChecking => "Checking for updates...",
        Key::UpdateUpToDate => "Peeper is up to date.",
        Key::UpdateNoReleases => "No release has been published yet.",
        Key::UpdateAvailable => "Peeper {version} is available.",
        Key::UpdateNotes => "What's new",
        Key::UpdateDownload => "Download and install",
        Key::UpdateDownloading => "Downloading Peeper {version}...",
        Key::UpdateInstalling => "Installing the update. Peeper restarts by itself.",
        Key::UpdateReleasePage => "Release page",
        Key::UpdateBanner => {
            "Peeper {version} is available. Open Settings > About Peeper to install it."
        }
        Key::UpdateFailed => "Update failed: {reason}",
        Key::UpdateErrOffline => "Cannot reach GitHub. Check the network connection.",
        Key::UpdateErrTls => "The secure connection to GitHub failed.",
        Key::UpdateErrRateLimited => "GitHub is limiting requests. Try again later.",
        Key::UpdateErrHttp => "GitHub answered with HTTP {code}.",
        Key::UpdateErrMalformed => "GitHub sent data Peeper does not understand.",
        Key::UpdateErrMissingAssets => "The release has no installer yet.",
        Key::UpdateErrUntrusted => "The release points outside the Peeper repository.",
        Key::UpdateErrSize => "The downloaded installer has the wrong size.",
        Key::UpdateErrHash => {
            "The downloaded installer does not match its checksum and was deleted."
        }
        Key::UpdateErrIo => {
            "Could not save or start the installer. Free some disk space and try again."
        }
        Key::UpdateErrWrongPackage => {
            "The downloaded file is not a Peeper installer and was deleted."
        }
        Key::UpdateErrMissingSignature => {
            "This release has no signature, so it was not installed. Download it from the release page instead."
        }
        Key::UpdateErrBadSignature => {
            "The installer's signature is not valid, so it was deleted and not installed."
        }
        Key::UpdateErrNoReleaseKey => {
            "This build cannot check release signatures, so it does not install updates. Download the update from the release page."
        }
        Key::UpdateOpenReleasePage => "Open the release page",
        Key::UpdateTitle => "Update Peeper",
        Key::UpdateReady => "Peeper {version} is ready to install",
        Key::UpdateVerified => "The installer's signature and SHA-256 are checked before it runs.",
        Key::UpdateInstallRestart => "Install and restart",
        Key::UpdateLater => "Later",
        Key::UpdateSkip => "Skip this version",
        Key::UpdateSubtitle => "You are on {current}. Installer {size} MB.",
        Key::UpdateDevBuild => {
            "This is a developer build, so it does not update itself. Download the installer instead."
        }
        Key::UpdateDownloadPage => "Download",
        Key::UpdateView => "View update",
        Key::UpdateProgress => "{done} of {total} MB",
        Key::UpdateInstalled => "Updated to Peeper {version}.",
        Key::UpdateInstallFailed => {
            "The update could not be installed, so Peeper kept the old version. Try again later. Log: {log}"
        }
        Key::UpdateInstallNotStarted => "The update installer did not start. Log: {log}",
        Key::UpdateInstallStillRunning => {
            "Peeper took too long to close, so the update was not installed. Try again."
        }
        Key::UpdateInstalledRestart => {
            "Updated to Peeper {version}. Restart Windows to finish the update."
        }
        Key::UpdateInstallFolderBusy => {
            "A Peeper helper program did not close, so the update was not installed. Try again."
        }
        Key::UpdateInstallUnverified => {
            "The update file changed after the download, so it was not installed. Log: {log}"
        }

        // Detection area
        Key::AreaGroup => "Detection area",
        Key::AreaShow => "Show detection area",
        Key::AreaShowTip => "Draw the cells the camera watches over the picture.",
        Key::AreaEdit => "Edit detection area…",
        Key::AreaReadOnlyHint => "This camera only lets Peeper read its area.",
        Key::AreaHelp => {
            "Drag over the picture to mark or unmark cells. Alerts come only from marked cells."
        }
        Key::AreaHumanZone => "This area is used for human detection.",
        Key::AreaCells => "{on} of {total} cells marked",
        Key::AreaGridName => "Detection area grid",
        Key::AreaGridCell => "Row {row}, column {col}",
        Key::AreaHelpKeys => {
            "With the keyboard: Tab to the picture, arrow keys move between cells, Space marks or unmarks a cell, A marks all."
        }
        Key::AreaSelectAll => "Select all",
        Key::AreaClear => "Clear",
        Key::AreaLoading => "Reading the area from the camera…",
        Key::AreaSaving => "Saving to the camera…",
        Key::AreaSaved => "Saved to the camera.",
        Key::AreaReadFailed => "Couldn't read the detection area. {error}",
        Key::AreaSaveFailed => {
            "Couldn't save the detection area. {error} The camera keeps its previous area."
        }
        Key::AreaIssueNoGrid => "The cloud reply has no area grid.",
        Key::AreaIssueGridSize => "The cloud reported an invalid grid size.",
        Key::AreaIssueNotMasks => "The area data is in a format Peeper doesn't understand.",
        Key::AreaIssueMaskCount => "The number of area rows doesn't match the grid height.",
        Key::AreaIssueMaskTooWide => "An area row is wider than the grid.",
        Key::AreaEmptyWarn => "No cells marked: the camera won't alert on motion.",
        Key::AreaNoPicture => "No picture yet: the grid is shown on a blank frame.",
        Key::AreaTarget => "Area for",
        Key::AreaTargetCamera => "Camera (all views)",
        Key::AreaPresetHelp => {
            "Kept in Peeper: local detection only looks at these cells while the camera is at this preset."
        }
        Key::AreaMoveToPreset => "Move to preset",
        Key::AreaMoveToPresetTip => {
            "Turns the camera to this preset so the grid matches the picture."
        }
        Key::AreaTrackingNote => {
            "Auto-tracking is on: the camera moves by itself, so per-preset areas are off and the camera area is used."
        }
        Key::AreaPresetSaved => "Saved for this preset.",
        Key::AreaPresetEmptyWarn => "No cells marked: local detection ignores this preset.",
        Key::AreaPresetSync => "Also set the camera's own area",
        Key::AreaPresetSyncTip => {
            "After each move to a preset, Peeper writes that preset's area into the camera, so the camera's own alerts follow it too. It is written as soon as the camera is there; the same area is not written again within 30 seconds."
        }
        Key::AreaPresetSyncTitle => "Preset area",
        Key::AreaPresetSyncFailed => "Could not set the camera's area for this position. {error}",

        // Preset schedules
        Key::PresetScheduleTitle => "Preset schedule",
        Key::PresetScheduleEnable => "Schedule on for this camera",
        Key::PresetScheduleHint => "Runs while Peeper is open, using your computer's local time.",
        Key::PresetScheduleEmpty => "No scheduled positions yet.",
        Key::PresetScheduleAdd => "Add schedule",
        Key::PresetScheduleTime => "Time",
        Key::PresetSchedulePreset => "Preset",
        Key::PresetScheduleDays => "Days",
        Key::PresetScheduleRemove => "Remove schedule",
        Key::PresetScheduleInvalidTime => "Use 24-hour HH:MM (e.g. 07:00).",
        Key::PresetScheduleNoDays => "Pick at least one day.",
        Key::PresetScheduleInvalidPreset => "Pick a preset from the list.",
        Key::PresetScheduleMissingPreset => "Missing preset",
        Key::PresetScheduleMissingPresetHint => {
            "This preset is no longer on the camera. Pick another one."
        }
        Key::PresetScheduleRowEnabled => "Run this schedule",
        Key::PresetScheduleFailed => "Scheduled position #{preset} at {time} did not run. {error}",
        Key::PresetScheduleCameras => "Cameras",
        Key::PresetScheduleCountNone => "No schedule",
        Key::PresetScheduleCountOne => "1 schedule",
        Key::PresetScheduleCountMany => "{n} schedules",
        Key::PresetScheduleNextRun => "Next run: {when}, goes to {preset}",
        Key::PresetScheduleNextNone => "No run is planned",
        Key::PresetScheduleToday => "{time} today",
        Key::PresetScheduleTomorrow => "{time} tomorrow",
        Key::PresetScheduleOnDay => "{time} on {day}",
        Key::PresetScheduleHoldHint => {
            "If you move the camera by hand, it stays there until the schedule's next change."
        }
        Key::PresetScheduleRunNow => "Run now",
        Key::PresetScheduleShadowed => {
            "Overlaps a later schedule on {days}. The later one runs instead."
        }
        Key::PresetScheduleSaveBlocked => "Can't save yet. {reason}",
        Key::PresetScheduleEveryDay => "every day",
        Key::PresetScheduleDayRange => "{from} to {to}",
        Key::PresetScheduleStripLabel => "Positions over the day",
        Key::PresetScheduleUnsavedKept => "Fix the highlighted rows before switching camera.",
        Key::WeekdayMon => "Mo",
        Key::WeekdayTue => "Tu",
        Key::WeekdayWed => "We",
        Key::WeekdayThu => "Th",
        Key::WeekdayFri => "Fr",
        Key::WeekdaySat => "Sa",
        Key::WeekdaySun => "Su",
        Key::WeekdayMonFull => "Monday",
        Key::WeekdayTueFull => "Tuesday",
        Key::WeekdayWedFull => "Wednesday",
        Key::WeekdayThuFull => "Thursday",
        Key::WeekdayFriFull => "Friday",
        Key::WeekdaySatFull => "Saturday",
        Key::WeekdaySunFull => "Sunday",
        Key::RailGrid => "Camera grid",
        Key::RailSchedule => "Preset schedule of the camera",
        Key::ListSearchHint => "Search cameras",
        Key::ListNoMatch => "No camera matches",
        Key::ListWatching => "{live} of {total} live",
        Key::StateLive => "Live",
        Key::StateWaking => "Waking",
        Key::StateAlarm => "Alarm",
        Key::StateFailed => "Failed",
        Key::ContentTitle => "All cameras",
        Key::ListTitle => "Your home",
        Key::HeaderEcoOn => "Eco mode is on. Click to turn it off (Ctrl+E)",
        Key::HeaderEcoOff => "Eco mode is off. Click to turn it on (Ctrl+E)",
        Key::HeaderRefresh => "Reconnect the cameras on this page that are not live",
        Key::HeaderRefreshNone => "Every camera on this page is live",
        Key::HeaderFullscreen => "Show the selected camera full screen",
        Key::GroupDialogTitle => "Camera group",
        Key::GroupHint => "For example: Indoors",
        Key::GroupPick => "Pick an existing group",
        Key::GroupNote => "Leave it empty to remove the group.",
        Key::ListSetGroup => "Set group…",
        Key::ListMoveToArea => "Move to area",
        Key::ListRemoveFromArea => "Remove from area",
        Key::ListGroupA11y => "Group {name}, {n} cameras, {state}",
        Key::ListGroupA11yOne => "Group {name}, 1 camera, {state}",
        Key::ListGroupOpen => "expanded",
        Key::ListGroupClosed => "collapsed",
        Key::SideLinkConnected => "Connected",
        Key::SideLinkConnecting => "Connecting",
        Key::SideLinkError => "Error",
        Key::SideLinkSignedOut => "Signed out",
        Key::SideLinkDisabled => "Disabled after repeated errors",
        Key::SideLinkNotInstalled => "Not installed",
        Key::SideLinkIdle => "Not playing",
        Key::SideLanName => "Home network (LAN)",
        Key::SideBridgeCameras => "{n} cameras",
        Key::SideBridgeCamerasOne => "1 camera",
        Key::SideBridgeReconnect => "Reconnect",
        Key::SideBridgeOpenSettings => "Open settings",
        Key::SideBridgesA11y => "{name}, {status}, {cameras}",
        Key::SideBridgesMore => "+{n}",
        Key::SideBridgesMoreA11y => "{n} more bridges",
        Key::SideBridgeAlerts => "{n} unread alerts",
        Key::SideBridgeAlertsOne => "1 unread alert",
        Key::SideBridgeSignOutConfirm => "Yes, sign out of {name}",
        Key::SideAllCameras => "All cameras",
        Key::SideFilterShowing => "Showing {name}",
        Key::SideFilterClear => "Show all",
        Key::ListViewList => "List view",
        Key::ListViewCards => "Card view",
        Key::FsBack => "Back to grid",
        Key::FsExit => "Exit full screen (Esc)",
        Key::FsTalk => "Hold to talk",
        Key::FsSchedule => "Preset schedule",
        Key::FsOthers => "Other cameras",
        Key::StateAttempt => "Attempt {n}",
        Key::ContentGridSummary => "{n}×{n} grid",
        Key::PbHeaderTitle => "Playback · {name}",
        Key::PbHeaderClose => "Close (Esc)",
        Key::PbSourceGroup => "Recording source",
        Key::PbSourceSd => "SD card",
        Key::PbSourceCloud => "Cloud",
        Key::PbSourceMissing => "No recordings from this source",
        Key::PbSourceNoCard => "No SD card",
        Key::SourceLan => "LAN",
        Key::SourceCloud => "Cloud",
        Key::RecBadge => "REC",
        // Hearth panels & dialogs
        Key::NotifFilterAll => "All",
        Key::NotifFilterPeople => "People",
        Key::NotifFilterMotion => "Motion",
        Key::NotifFilterSystem => "System",
        Key::NotifDayToday => "Today",
        Key::NotifDayYesterday => "Yesterday",
        Key::NotifSavePicture => "Save picture",
        Key::NotifOpenSchedule => "Open schedule",
        Key::NotifReconnect => "Reconnect",
        Key::NotifCloseLightbox => "Close (Esc)",
        Key::SettingsAccentPreviewSelected => "Selected",
        Key::SettingsAccentPreviewNote => "Preview: primary button, selected tile, switch",
        Key::SettingsAccentShortBlue => "Peeper blue",
        Key::SettingsAccentShortWindows => "Windows",
        Key::SettingsDetectPrivacy => "Frames are processed on this computer and never leave it.",
        Key::SettingsStartupRunHint => "Starts automatically when you sign in.",
        Key::SettingsStartupGroup => "Start-up",
        Key::SettingsUpdatesGroup => "Updates",
        Key::SettingsCurrentVersion => "Current version {version}.",
        Key::SettingsNotificationsEnabledHint => "Shown with a snapshot when an event happens.",
        Key::SettingsNotificationsDndHint => "Events are recorded, no notification is shown.",
        Key::NotifyStartupSummary => "{n} events while Peeper was closed",
        Key::SettingsNotificationsGeneral => "General",
        Key::SettingsNotificationsAtStartup => "At startup",
        Key::SettingsNotificationsAtStartupHint => {
            "For events that happened while Peeper was closed."
        }
        Key::SettingsNotificationsAtStartupSummary => "Summary",
        Key::SettingsNotificationsAtStartupNothing => "Nothing",
        Key::SettingsNotificationsKindsHint => {
            "Choose which events notify you. These apply to every camera."
        }
        Key::SettingsNotificationsGroupPeople => "People and movement",
        Key::SettingsNotificationsGroupSound => "Sound and doors",
        Key::SettingsNotificationsGroupSafety => "Safety",
        Key::SettingsNotificationsGroupSystem => "Camera and system",
        Key::SettingsNotificationsCamerasHint => {
            "Turn a camera off to silence it. The event kinds above apply to the cameras left on."
        }
        Key::EventDescMotion => "Something moved in view.",
        Key::EventDescPerson => "A person was seen.",
        Key::EventDescVehicle => "A car, bike or other vehicle was seen.",
        Key::EventDescPet => "A pet was seen.",
        Key::EventDescFace => "A face was seen.",
        Key::EventDescLineCrossing => "Something crossed a line you drew.",
        Key::EventDescIntrusion => "Something entered a guarded area.",
        Key::EventDescPir => "The body heat sensor fired.",
        Key::EventDescSound => "A loud sound was heard.",
        Key::EventDescBabyCry => "A baby was heard crying.",
        Key::EventDescDoorbell => "Someone pressed the doorbell.",
        Key::EventDescDoorContact => "A door or window sensor opened.",
        Key::EventDescEmergency => "Someone pressed an emergency button.",
        Key::EventDescSmoke => "A smoke alarm fired.",
        Key::EventDescGas => "A gas leak was sensed.",
        Key::EventDescWaterLeak => "A water leak was sensed.",
        Key::EventDescTamper => "The lens was covered or moved.",
        Key::EventDescSceneChange => "The view changed suddenly.",
        Key::EventDescVideoLoss => "The camera stopped sending video.",
        Key::EventDescLowBattery => "The camera battery is low.",
        Key::EventDescStorage => "The memory card has a problem.",
        Key::EventDescOffline => "The camera went offline.",
        Key::EventDescOnline => "The camera came back online.",
        Key::EventDescPrivacy => "Privacy mode was turned on or off.",
        Key::EventDescDefence => "Arming was turned on or off.",
        Key::EventDescOther => "Any other alert from the camera.",
        Key::SettingsGamepadConnected => "Connected",
        Key::SettingsGamepadMapLeftStick => "Left stick",
        Key::SettingsGamepadMapPanTilt => "Pan and tilt",
        Key::SettingsGamepadMapTriggers => "LT / RT",
        Key::SettingsGamepadMapZoom => "Zoom out / in",
        Key::SettingsGamepadMapDpad => "D-pad",
        Key::SettingsGamepadMapSelectCam => "Select camera",
        Key::SettingsAdvancedBridges => "Bridges",
        Key::SettingsAdvancedBridgesHint => "Manage EZVIZ, Imou cloud accounts and vendor bridges.",
        Key::SettingsAdvancedManage => "Manage",
        Key::AddCamStepChoose => "Choose method",
        Key::AddCamStepConnect => "Connect",
        Key::AddCamStepFinish => "Finish",
        Key::AddCamStepOf => "Step {step} of 3",
        Key::AddCamLead => "LAN cameras need no account. Vendor bridges use the vendor's cloud.",
        Key::AddCamMethodScan => "Scan my network",
        Key::AddCamMethodScanDesc => "Finds cameras on the same Wi-Fi.",
        Key::AddCamMethodManual => "Enter manually",
        Key::AddCamMethodManualDesc => "Type the camera's IP address or video link (RTSP).",
        Key::AddCamMethodBridge => "Through a vendor bridge",
        Key::AddCamMethodBridgeDesc => "EZVIZ, Imou and cloud-only cameras.",
        Key::AddCamMethodImport => "Import from EZVIZ Studio",
        Key::AddCamMethodImportDesc => "From an EZVIZ Studio profile on this computer.",
        Key::AddCamRecommended => "Recommended",
        Key::AddCamFoundCount => "Found {n} cameras",
        Key::AddCamFoundPickHint => "Pick the camera you want to add",
        Key::AddCamContinue => "Continue",
        Key::AddCamBack => "Back",
        Key::AddCamFinishAdd => "Add camera",
        Key::AddCamConnectedTitle => "Connected successfully",
        Key::AddCamReadyTitle => "Ready to add camera",
        Key::AddCamReadyDesc => {
            "Give this camera a name, then click Add camera to place it on your grid."
        }
        Key::AddCamManageExisting => "Manage saved LAN cameras ({n})",
        Key::AddCamShowPassword => "Show password",
        Key::AboutTagline => {
            "Watch the cameras in your home. Light, private, runs on your computer."
        }
        Key::AboutUpToDateChip => "Up to date",
        Key::AboutBuiltWith => "Built with",
        Key::AboutFooterPrivacy => "© 2026 Peeper. Every picture stays on your computer.",
        Key::AboutLicenseShort => "Licence",
        Key::AboutCopyVersionInfo => "Copy version info",
        Key::AboutSectionProject => "Project",
        Key::AboutSectionLegal => "Policies and licences",
        Key::AboutRepository => "Repository",
        Key::AboutDocumentation => "Documentation",
        Key::AboutReleaseNotes => "Release notes",
        Key::AboutReportBug => "Report a bug",
        Key::AboutRequestFeature => "Request a feature",
        Key::AboutSecurityPolicy => "Security policy",
        Key::AboutPrivacy => "Privacy",
        Key::SettingsAreas => "Areas",
        Key::AreasIntro => {
            "Group cameras by place, such as Garden or Front yard. Each camera belongs to at most one area, and linked LAN and cloud cameras count as one."
        }
        Key::AreasNewLabel => "New area",
        Key::AreasNewPlaceholder => "e.g. Garden, Front yard",
        Key::AreasCreate => "Create",
        Key::AreasCreateEmptyTip => "Enter an area name first",
        Key::AreasNameDuplicate => "An area with this name already exists.",
        Key::AreasNameEmpty => "Enter an area name.",
        Key::AreasSuggestionsTitle => "Suggested areas",
        Key::AreasSuggestionsHint => {
            "Suggested from camera names, saved groups, local network, or account. Nothing is applied until you accept."
        }
        Key::AreasAccept => "Accept",
        Key::AreasIgnore => "Ignore",
        Key::AreasAcceptA11y => "Accept suggestion: {name}",
        Key::AreasIgnoreA11y => "Ignore suggestion: {name}",
        Key::AreasListTitle => "Your areas",
        Key::AreasEmpty => {
            "No areas yet. Create one above or accept a suggestion to group your cameras."
        }
        Key::AreasNoCamerasYet => "Add cameras first, then group them into areas here.",
        Key::AreasAreaEmpty => "No cameras in this area yet.",
        Key::AreasCameraCountZero => "0 cameras",
        Key::AreasCameraCountOne => "1 camera",
        Key::AreasCameraCountMany => "{n} cameras",
        Key::AreasAssignA11y => "Assign cameras: {name}",
        Key::AreasRenameA11y => "Rename area: {name}",
        Key::AreasDeleteA11y => "Delete area: {name}",
        Key::AreasDeleteAsk => "Delete \"{name}\"? Its cameras will stay in Peeper as unassigned.",
        Key::AreasDeleteConfirm => "Delete",
        Key::AreasAssignTitle => "Add cameras to {name}",
        Key::AreasAssignDone => "Done",
        Key::AreasAssignAllIn => "All cameras are already in this area.",
        Key::AreasAssignAdd => "Add",
        Key::AreasAssignMoveHere => "Move",
        Key::AreasAssignAddA11y => "Add {camera} to {area}",
        Key::AreasAssignMoveA11y => "Move {camera} to {area}",
        Key::AreasInOther => "In {area}",
        Key::AreasUnassignedLabel => "Unassigned",
        Key::AreasUnassignedTitle => "Unassigned cameras",
        Key::AreasMoveUpA11y => "Move {camera} up in {area}",
        Key::AreasMoveDownA11y => "Move {camera} down in {area}",
        Key::AreasRemoveCamA11y => "Remove {camera} from {area}",
        Key::AreasSuggestReasonGroup => "From saved group",
        Key::AreasSuggestReasonName => "From camera names",
        Key::AreasSuggestReasonNetwork => "Same local network",
        Key::AreasSuggestReasonAccount => "Same account",
        Key::AreasOpenMap => "Open 2D map",
        Key::AreasOpenMapHint => {
            "Arrange areas and cameras on a 2D sketch map. Click a camera to open it."
        }
        Key::MapTitle => "Area map",
        Key::MapSummary => "{areas} · {cameras}",
        Key::MapAreaCountOne => "1 area",
        Key::MapAreaCountMany => "{n} areas",
        Key::MapBackToGrid => "Back to grid",
        Key::MapManageAreas => "Manage areas",
        Key::MapAutoArrange => "Auto-arrange",
        Key::MapAutoArrangeTip => "Reset saved positions to the automatic layout",
        Key::MapNewArea => "New area",
        Key::MapUnassignedBand => "Unassigned",
        Key::MapEmptyCameras => "Add cameras to place them on the 2D sketch map.",
        Key::MapEmptyAreasTitle => "No areas yet",
        Key::MapEmptyAreasDesc => {
            "Areas group cameras by place — like Garden or Front door — so you can arrange them on this 2D sketch map and open any camera in one click."
        }
        Key::MapEmptyAreasSuggestHint => {
            "Create an area below or accept a suggested area above. Nothing is applied until you choose."
        }
        Key::MapEmptyCreateArea => "Create area",
        Key::MapAreaA11y => "Area: {name}, {count}",
        Key::MapAreaDesc => "Enter or F2 renames, arrow keys move, Shift plus arrows resize.",
        Key::MapResizeA11y => "Resize area: {name}",
        Key::MapResizeDesc => "Arrow keys or drag to resize; Enter or Space expands.",
        Key::MapCameraInAreaA11y => "{camera}, {state}, in {area}",
        Key::MapCameraUnassignedA11y => "{camera}, {state}, unassigned",
        Key::MapCameraDesc => "Press Enter to open, arrow keys to move.",
        Key::MapDropInArea => "Drop in {area}",
        Key::MapDropUnassigned => "Drop outside areas (unassigned)",
        Key::MapStatusMovedCamIn => "Moved {camera} to {area}",
        Key::MapStatusMovedCamOut => "Moved {camera} to unassigned",
        Key::MapStatusMovedArea => "Moved area {area}",
        Key::MapStatusResizedArea => "Resized area {area}",
        Key::MapStatusRenamedArea => "Renamed area to {area}",
        Key::SidebarAreaMap => "Area map",
        Key::SyncAccount => "Peeper account",
        Key::SyncAccountHint => {
            "Optional. Sign in with Google to connect this PC to your Peeper account."
        }
        Key::SyncLocalMode => "Local mode",
        Key::SyncLocalModeHint => "Your data stays on this device. No account is needed.",
        Key::SyncSignOutAsk => {
            "Sign out of your Peeper account on this PC? Your cameras, layouts and settings stay here."
        }
        Key::SyncForgetData => "Also forget sync data on this device",
        Key::SyncForgetDataHint => {
            "Disconnects this PC from sync and removes its sync keys. To connect it again you need approval from another device or your recovery code."
        }
        Key::SyncForgetLocal => "Forget sync data on this device",
        Key::SyncForgetLocalAsk => {
            "Disconnect this PC from sync? Its sync keys and device id are removed. Your cameras and settings stay. Nothing is sent."
        }
        Key::SyncForgetLocalButton => "Forget",
        Key::SyncSignInGoogle => "Sign in with Google",
        Key::SyncSignInBrowserHint => "Opens your browser. Peeper never sees your Google password.",
        Key::SyncWaitingForBrowser => "Finish signing in in your browser, then come back here.",
        Key::SyncCancelSignIn => "Cancel sign-in",
        Key::SyncSignOut => "Sign out",
        Key::SyncNow => "Sync now",
        Key::SyncRetry => "Try again",
        Key::SyncStatusUnavailable => "Sign-in not available",
        Key::SyncStatusSignedOut => "Local mode",
        Key::SyncStatusSigningIn => "Signing in…",
        Key::SyncStatusSyncing => "Syncing…",
        Key::SyncStatusUpToDate => "Up to date",
        Key::SyncStatusOffline => "Offline. Peeper will try again by itself.",
        Key::SyncStatusFailed => "Sync failed",
        Key::SyncSignedInAs => "Signed in as {email}",
        Key::SyncErrorBadCredentials => "The sign-in was refused or has ended. Sign in again.",
        Key::SyncErrorCancelled => "Sign-in was cancelled.",
        Key::SyncErrorNetwork => {
            "Peeper could not reach the sync service. Check your connection and try again."
        }
        Key::SyncErrorKey => "The synced data could not be unlocked on this PC.",
        Key::SyncErrorUnavailable => "Sign-in is not available in this version.",
        Key::SyncPreviewTitle => "Stored in your account",
        Key::SyncPreviewCounts => {
            "Cameras: {cameras} · Cloud accounts: {accounts} · Settings: {preferences}"
        }
        Key::SyncIndicatorTip => "Sync: {status}",
        Key::SyncStatusNeedsKey => "Needs your attention",
        Key::SyncErrorBadRecoveryCode => {
            "That recovery code does not match. Check it and try again."
        }
        Key::SyncErrorLastDevice => {
            "This is the only device on your account, so it cannot be removed. Sign out instead."
        }
        Key::SyncErrorStorageFull => {
            "Your sync storage is full. Remove cameras you no longer use, then try again."
        }
        Key::SyncErrorRefused => {
            "The sync service refused this change. Update Peeper, then try again."
        }
        Key::SyncErrorClock => {
            "This PC's clock looks wrong. Set the date and time, then try again."
        }
        Key::SyncErrorDisk => {
            "Peeper could not save its sync state on this PC. Check free disk space, then try again."
        }
        Key::SyncLastSynced => "Last synced {time}",
        Key::SyncConflictNotice => {
            "{n} edits were made on two devices at once; Peeper kept the newest."
        }
        Key::SyncSkippedNotice => {
            "{n} synced items could not be used on this PC. Update Peeper on all your devices."
        }
        Key::SyncRecoveryTitle => "Your recovery code",
        Key::SyncRecoveryHint => {
            "Write it down or keep it in a password manager. It is shown only this once. You need it to sync again if you lose all your devices."
        }
        Key::SyncRecoveryCopy => "Copy",
        Key::SyncRecoveryCopyFailed => "Could not copy the code safely. Write it down instead.",
        Key::SyncRecoverySaved => "I saved it",
        Key::SyncRecoveryReplaced => {
            "Your old recovery code no longer works. Destroy the paper copy and delete any saved copy of it."
        }
        Key::SyncApprovalTitle => "Approve this PC on another device",
        Key::SyncApprovalHint => {
            "On a device that is already signed in, open Settings > Accounts & bridges and approve the request that shows this code."
        }
        Key::SyncApprovalCode => "Code: {code}",
        Key::SyncApprovalCheck => "Check again",
        Key::SyncApprovalWaiting => {
            "Waiting for your other device to see this request. Open Settings > Accounts & bridges there, then press Check again here to get the code."
        }
        Key::SyncCodesMatch => "Codes match",
        Key::SyncCodesMatchHint => {
            "Check that your other device shows exactly this code, then press Codes match. If your other device shows no code or a different one, do not press this."
        }
        Key::SyncCodesConfirmed => {
            "Codes confirmed. Approve this PC on your other device, then press Check again."
        }
        Key::SyncDevicesRemoved => {
            "Devices changed: {names} removed. If you did not do this, check your other devices."
        }
        Key::SyncDevicesAdded => "Devices changed: {names} added.",
        Key::SyncNoticeSeen => "Got it",
        Key::SyncRecoverTitle => "No other device? Use your recovery code",
        Key::SyncRecoverField => "Recovery code",
        Key::SyncRecoverButton => "Unlock",
        Key::SyncPendingTitle => "{name} wants to sync",
        Key::SyncPendingHint => "Approve only if that device shows the code {code}.",
        Key::SyncPendingWaiting => {
            "Waiting for that device to show its code. Press Check again there, then Check again here."
        }
        Key::SyncApprove => "Approve",
        Key::SyncDeny => "Deny",
        Key::SyncDevicesTitle => "Devices that sync",
        Key::SyncDevicesHint => {
            "Camera passwords and verification codes are not synced. Enter them again on each device."
        }
        Key::SyncThisDevice => "{name} (this PC)",
        Key::SyncRemoveDevice => "Remove",
        Key::SyncRemoveAsk => {
            "Remove {name}? It stops syncing and has to be approved again to come back. You get a new recovery code and the old one stops working."
        }
        Key::SyncRegenerate => "New recovery code",
        Key::SyncRegenerateHint => {
            "Lost your recovery code? Make a new one. The old code stops working."
        }
        Key::SyncRegenerateAsk => "Make a new recovery code? The old one stops working.",
        Key::SyncRegenerateConfirm => "Make a new code",
        // --- lane 2: ptz ---
        Key::PtzPresetDeleteAsk => {
            "Delete {preset}? The preset schedule moves the camera there at:"
        }
        Key::PtzPresetDeleteYes => "Delete position",
        Key::PresetScheduleSave => "Save schedule",
        Key::PresetScheduleDiscard => "Discard changes",
        Key::PtzSavePositionConfirm => "Save position",
        Key::PtzSavePositionCancel => "Don't save",
        Key::PtzRenameConfirm => "Save name",
        Key::PtzFailedUnreachable => {
            "{camera} did not get the move. Check that the camera is on and on your network, then try again."
        }
        Key::PtzFailedAuth => {
            "{camera} did not accept the move. Check the camera's password in its settings."
        }
        Key::PtzFailedRefused => {
            "{camera} refused the move. It may not support this one. Try another move."
        }
        Key::PtzFailedOther => "The move on {camera} failed. Try again in a moment.",
        Key::PtzNotResponding => "Not responding. Retry",
        Key::PtzNotRespondingHint => {
            "The camera did not take the last move. Click to send it again."
        }
        Key::PtzPresetDeletedUndoable => {
            "Deleted {preset}. Undo brings it back until this message goes."
        }
        Key::PtzPresetUndo => "Undo",
        // --- lane 2: add camera and import ---
        Key::ImportSkipNoSerial => {
            "No serial number in the Studio list, so it cannot be matched to a camera on your network."
        }
        Key::ImportSkipNoAddress => "No address: not found on your network and none typed.",
        Key::ImportSkipDuplicate => "Same serial number as another camera in the list.",
        Key::ImportSummaryAdded => "{added} added",
        Key::ImportSummaryAddedSkipped => "{added} added, {skipped} skipped",
        Key::ImportSummarySkippedHeading => "Skipped cameras",
        Key::ImportSummaryNeedPassword => {
            "Imported cameras still need their password. Open a camera's settings to enter it once; you can reuse it for the other imported cameras."
        }
        Key::AddCamDeleteAsk => {
            "Delete {name}? It is removed from the grid, its areas and its schedules. This cannot be undone."
        }
        Key::AddCamDeleteYes => "Delete camera",
        Key::AddCamClearAsk => {
            "Clear the saved password? It is deleted from this PC and cannot be restored, so the camera will ask for a password again."
        }
        Key::AddCamTestFailedTitle => "Connection test failed",
        Key::AddCamTestFailedHint => "You can still add the camera and fix the details later.",
        Key::AddCamBrandEzviz => "EZVIZ",
        Key::AddCamBrandImou => "Imou / Dahua",
        Key::AddCamBrandGeneric => "Other, with your own video path (RTSP)",
        Key::AddCamScanTipsHeading => "If your camera does not appear:",
        Key::AddCamScanTipNetwork => "Your PC and the camera must be on the same Wi-Fi or network.",
        Key::AddCamScanTipPower => "Check that the camera is powered on and has finished starting.",
        Key::AddCamScanTipOnvif => {
            "Some cameras do not answer scans. Turn on LAN access (ONVIF) in the camera app, or add the camera by its IP address."
        }
        Key::AddCamScanTipVpn => {
            "A VPN or firewall on this PC can block the scan. Pause it and scan again."
        }
        Key::AddCamUseForAll => {
            "Also use this password for the other cameras that need one ({count})"
        }
        Key::AddCamPasswordSavedFor => "Password saved for {count} cameras.",
        // --- lane 2: playback ---
        Key::PlaybackZoomReset => "Whole day",
        Key::PlaybackZoomHint => "Scroll to zoom",
        Key::PlaybackPickDay => "Pick a day",
        Key::PlaybackMonthPrev => "Previous month",
        Key::PlaybackMonthNext => "Next month",
        Key::PlaybackDayHasRecordings => "Has recordings",
        Key::PlaybackCalendarNote => "Dots mark days you opened here that had recordings.",
        // --- lane 2: detection, talk and map ---
        Key::TalkToggleIdle => "Talk. Click to start, or hold to talk",
        Key::TalkToggleHeld => "Talking. Release to stop",
        Key::TalkToggleOn => "Talking. Click to stop",
        Key::AreaDiscardAsk => "Discard changes? Your edits to the detection area are not saved.",
        Key::AreaDiscard => "Discard",
        Key::AreaKeepEditing => "Keep editing",
        Key::MapHelpLine => {
            "A sketch of where your cameras are. Click a camera to open it, drag to place it."
        }
        Key::MapHelpKeys => {
            "With a camera or area selected: arrow keys move it, Shift+arrows resize an area, F2 renames an area."
        }

        // --- lane 3 ---
        Key::SettingsDirOnSystemDrive => {
            "This folder is on drive C:. Recordings can fill the system drive and slow Windows down."
        }
        Key::UpdateDownloadingButton => "Downloading...",
        Key::UpdateRestartingButton => "Restarting...",
        Key::PadResetConfirm => {
            "Reset the deadzone, speed, Y axis, background input and buttons to their defaults?"
        }
        Key::PadResetYes => "Reset",
        Key::PadSwapNote => "{a} and {b} traded buttons, so no button has two actions.",
        Key::BridgesSignOutQuestion => {
            "Sign out of this account? You will need to sign in again to use its cameras."
        }
        Key::SettingsThemeHintSystem => "Matches Windows when set to System.",
        Key::SettingsStatusError => "Error",
        Key::SettingsStatusWarning => "Warning",
        Key::SettingsStartMinimizedNeedsRun => "Turn on the switch above first.",
        Key::SyncCloudSwitchTitle => "Cloud sync",
        Key::SyncCloudSwitchHint => {
            "Turn off to hide sign-in and never contact the sync service. Everything stays on this PC."
        }
        Key::SyncNeedsKeyRecovery => {
            "Nothing syncs yet. Save your new recovery code below, then press I saved it."
        }
        Key::SyncNeedsKeyApproval => {
            "Nothing syncs yet because this PC is not approved. Approve it on a device that is already signed in, or use your recovery code below."
        }
        Key::SyncNeedsKeyCheck => "Check for approval",
        Key::SyncDenyAsk => {
            "Deny this device? It cannot sync your data unless it asks again and you approve it."
        }
        Key::SyncDevicesRemoveNote => {
            "Removing a device makes a new recovery code. The old one stops working."
        }
        Key::SyncRecoverySaveFile => "Save to file",
        Key::SyncRecoverySaveFileHint => {
            "The file is plain text. Keep it somewhere private, such as a password manager or a USB stick."
        }
        Key::SyncRecoveryFileSaved => "Saved to the folder you chose.",
        Key::SyncRecoveryFileFailed => {
            "Could not save the file. Copy the code or write it down instead."
        }
        Key::McpHttpErrorWord => "Error",
        Key::McpHttpRestart => "Restart",
        Key::McpHttpRestartHint => "Restarts the server on another port.",
        Key::SettingsNotificationsDndStart => "Quiet hours start",
        Key::SettingsNotificationsDndEnd => "Quiet hours end",
        Key::SettingsNotificationsHour => "hour",
        Key::SettingsNotificationsMinute => "minute",
        Key::SettingsNotificationsOffReason => "Turn on notifications above to change these.",
        Key::McpAssistantsTitle => "AI assistants",
        Key::McpAssistantsIntro => {
            "Let an AI assistant such as Claude or VS Code see and control your cameras. Copy a ready-made setup below and paste it into the assistant."
        }
        Key::McpCopySetupClaudeDesktop => "Copy setup for Claude Desktop",
        Key::McpCopySetupVsCode => "Copy setup for VS Code",
        Key::McpSetupCopied => {
            "Setup copied. It contains your token, so paste it only into your assistant."
        }
        Key::BridgesInstall => "Install a bridge",
        Key::SettingsVideo => "Video and sound",
        Key::SettingsVideoPerformance => "Performance",
        Key::SettingsVideoSound => "Sound",
        Key::SettingsMcpControlAsk => {
            "Let AI agents control Peeper? They can open cameras, change the layout, record and move PTZ cameras."
        }
        Key::SettingsMcpControlAskYes => "Turn on",
        Key::NotificationsEmptyHint => "Alarms from your cameras show up here when they happen.",
        Key::NotificationsEmptyFiltered => "No notifications match this filter.",
        Key::SettingsSearchHint => "Search settings",
        Key::SettingsSearchResults => "Search results",
        Key::SettingsSearchNone => "No setting matches your search.",
        // --- lane mapp0a ---
        Key::StoryTitle => "Tracking story",
        Key::StoryEmpty => "No one is being followed right now.",
        Key::StoryRamNote => "Kept in memory only and cleared after 10 minutes.",
        Key::StoryPerson => "Person",
        Key::StoryVehicle => "Vehicle",
        Key::StoryAnimal => "Animal",
        Key::StoryLeft => "{what} left {camera}",
        Key::StoryLearning => "Learning ({k} of {n} walk-throughs)",
        Key::StoryExpectedAt => "Expected at {camera} in {lo}–{hi} s",
        Key::StoryExpected => "Expected in {lo}–{hi} s",
        Key::StoryOverdueAt => "Not seen at {camera} in the usual time",
        Key::StoryOverdue => "Not seen again in the usual time",
        Key::StoryArrivedAt => "Seen again at {camera}",
        Key::StoryArrived => "Seen again",
        Key::StoryMoved => "{camera} moved, waiting to re-locate",
        Key::StorySlow => "{camera} sends too few frames to follow people",
        Key::StoryAtCamera => "At {camera}",
        Key::StoryBlindSpot => "In a blind spot",
        Key::StoryBetween => "Between {a} and {b}",
        Key::StoryLeftSite => "May have left the site",
        Key::StoryIndoors => "May have gone indoors",
        Key::StoryStill => "May be standing still out of view",
        Key::StoryLikely => "likely",
        Key::StoryPossible => "possible",
        Key::StoryCameras => "Cameras",
        Key::StoryNotLinked => "not linked yet",
        Key::StoryLinked => "linked",
        Key::StoryLinkA11y => "{a} and {b}: {state}",
        // --- lane 1 ---
        // lane 1: shell
        Key::ShellSearchClear => "Clear search",
        Key::ShellAlertsOn => "Alerts: On",
        Key::ShellAlertsOff => "Alerts: Off",
        Key::ShellAlertsTip => "Alerts for {camera}. Mode: {mode}. Click to switch to {next}.",
        Key::ShellRowRename => "Rename",
        Key::ShellRowEdit => "Edit camera…",
        Key::ShellRowRemove => "Remove camera…",
        Key::ShellRenameLabel => "New name for {camera}",
        Key::ShellRemoveAsk => "Remove \"{name}\" from Peeper?",
        Key::ShellRemoveConfirm => "Remove",
        Key::ShellHeaderMore => "More actions",
        // lane 1: grid
        Key::GridSlotEmpty => "Empty slot",
        Key::GridCameraRemoved => "Camera removed",
        Key::GridUndo => "Undo",
        Key::EmptyTip1Title => "Add a camera",
        Key::EmptyTip1Detail => "Scan the network or type its address.",
        Key::EmptyTip2Title => "Arrange the grid",
        Key::EmptyTip2Detail => "Pick 1, 4, 9 or 16 tiles and assign cameras to them.",
        Key::EmptyTip3Title => "Go fullscreen",
        Key::EmptyTip3Detail => "Double-click a tile to fill the window.",
        // lane 1: tile
        Key::TileMoreActions => "More actions",
        Key::TileHowToFix => "How to fix",
        // lane 1: keys
        Key::ActShowShortcuts => "Show keyboard shortcuts",
        Key::ShortcutSheetTitle => "Keyboard shortcuts",
        Key::ShortcutSheetClose => "Close",
        Key::ShortcutSheetHint => "Press ? to open this list and Esc to close it.",
        Key::ShortcutSheetSingleOff => {
            "Single-key shortcuts are off, so the keys listed without Ctrl or Alt do nothing. Turn them on in Settings, Shortcuts."
        }
        Key::ShortcutSingleKeys => "Single-key shortcuts",
        Key::ShortcutSingleKeysHint => {
            "Letters, digits and punctuation that act without Ctrl or Alt. Off, only shortcuts with Ctrl or Alt, the arrows, Space and the ? help sheet work. They never act while you type."
        }
        Key::TrayAlertsOn => "Alerts: On",
        Key::TrayAlertsOff => "Alerts: Off",
        Key::TraySnapshotAll => "Snapshot all cameras",
        Key::TraySnapshotsSaved => "{saved} of {total} snapshots saved",
        Key::TrayOpenSettings => "Open settings",
        Key::TrayStatusNone => "No cameras",
        Key::TrayStatusOne => "1 camera, {live} live",
        Key::TrayStatusMany => "{n} cameras, {live} live",
        // lane 1: motion
        Key::FsPtz => "PTZ controls",
        Key::SettingsReduceMotion => "Reduce motion",
        Key::SettingsReduceMotionHint => {
            "No fades or spinners. Peeper also calms motion while Windows animations are off."
        }
        // --- lane mapp0b ---
        Key::SettingsStoryTrackingHint => {
            "Follows people across cameras. Tracks stay in memory only and are wiped after 10 minutes."
        }
        Key::SmTitle => "Site map",
        Key::SmTabsA11y => "Map view",
        Key::SmEmptyTitle => "No site map yet.",
        Key::SmEmptyBody => {
            "Peeper can draw one from your cameras. Nothing moves and nothing leaves this PC."
        }
        Key::SmEmptyHint => "Works best after a few people have walked between cameras.",
        Key::SmNoCameras => "Add at least one camera to build a map.",
        Key::SmBuild => "Build map",
        Key::SmRebuild => "Build again",
        Key::SmBuildingTitle => "Building site map",
        Key::SmCapturing => "Taking pictures from your cameras...",
        Key::SmFinding => "Finding the ground... {done} of {n} done",
        Key::SmPlacing => "Placing the cameras and drawing the map...",
        Key::SmFailed => "The map could not be built. Try again in a moment.",
        Key::SmConfidence => "Confidence: {word}",
        Key::SmRough => "Rough",
        Key::SmFair => "Fair",
        Key::SmGood => "Good",
        Key::SmRange => "{word}, ~{value}{unit}, ±{spread}{unit}",
        Key::SmSetByYou => "Set by you, {value}{unit}",
        Key::SmHeightLine => "Height: {range}",
        Key::SmHeadingLine => "Heading: {range}",
        Key::SmScaleLine => "Scale: {word}",
        Key::SmCanvasA11y => "Site map. Cameras: {cams}. Blind spots: {spots}.",
        Key::SmCameraLabel => "Camera {camera}",
        Key::SmBlindSpot => "Blind spot \"{name}\"",
        Key::SmBlindSpotN => "Blind spot {n}",
        Key::SmBlindDesc => "Not covered by any camera, about {area} m²",
        Key::SmBlindSpots => "Blind spots",
        Key::SmNoBlindSpots => "No blind spots found.",
        Key::SmBlindNameHint => "Name this spot",
        Key::SmBlindNameA11y => "Name for blind spot {n}",
        Key::SmQuestionHeight => "One question: is {camera} about {guess} m above the ground?",
        Key::SmQuestionDistance => "One question: are {a} and {b} about {guess} m apart?",
        Key::SmQuestionHeading => {
            "One question: which way does {camera} look? Turn the arrow on the map to match its picture."
        }
        Key::SmYes => "Yes",
        Key::SmItsValue => "It's ___ m",
        Key::SmValueA11y => "Value in metres",
        Key::SmSetValue => "Set",
        Key::SmEdit => "Edit {camera}",
        Key::SmEditHint => "Drag a camera to move it, or select it and use the arrow keys.",
        Key::SmHeightField => "Height (m)",
        Key::SmHeadingField => "Heading (degrees)",
        Key::SmLooksRight => "Looks right",
        Key::SmHeadingStillAlt => "Latest picture from {camera}",
        Key::SmHeadingNoStill => "No picture from this camera yet.",
        Key::SmHeadingArrowA11y => "Heading of {camera}: {deg} degrees, {compass}",
        Key::SmHeadingArrowHint => {
            "Drag to turn, or use the Left and Right arrow keys. Shift turns faster."
        }
        Key::SmCompassN => "north",
        Key::SmCompassNE => "north-east",
        Key::SmCompassE => "east",
        Key::SmCompassSE => "south-east",
        Key::SmCompassS => "south",
        Key::SmCompassSW => "south-west",
        Key::SmCompassW => "west",
        Key::SmCompassNW => "north-west",
        Key::SmDistanceTo => "Known distance to",
        Key::SmDistanceField => "Distance (m)",
        Key::SmReadOnly => {
            "This map was made by a newer Peeper. You can look at it, but changes are not saved."
        }
        Key::SmUnlinked => {
            "{n} not linked to the others yet, so placed in a row. Place it by walking from one camera to the next, or set a distance."
        }
        Key::SmUnreadable => {
            "The saved site map could not be read, so it is left as it is and no new map is built."
        }
        Key::SmStoriesTitle => "Live stories",
        Key::SmResultPlaced => "Placed {n} of {total} cameras.",
        Key::SmResultPlacedOne => "Placed {n} of 1 camera.",
        Key::SmResultNight => "{n} had night pictures",
        Key::SmResultOfflineOne => "{n} was offline and was skipped",
        Key::SmResultOffline => "{n} were offline and were skipped",
        Key::SmResultNoPicture => "{n} gave no picture",
        Key::SmResultNoGround => "{n} did not show enough ground",
        Key::SmOpenOnce => {
            "A camera that gave no picture may need to be opened once in Peeper first. Open it, then build again."
        }
        Key::SmRetryDaylight => "Try again in daylight",
        Key::SmRetryWaiting => "The map will build again at {hour}:00.",
    }
}
