//! English UI string table.

use super::Key;

pub fn lookup(key: Key) -> &'static str {
    match key {
        // Tile status & hints
        Key::TileHintEncryptionKey => "Missing or wrong verification code",
        Key::TileHintImageEncryption => {
            "Video is encrypted — enter verification code or check RTSP settings"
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
        Key::ImageEncryptionDetail => {
            "Check the camera verification code or LAN RTSP encryption settings, then retry."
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
        Key::FfmpegMissingDetail => "Reinstall CamDeck to restore FFmpeg.",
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

        // Banners & toasts
        Key::SnapshotSaved => "Snapshot saved: {path}",
        Key::SnapshotFailed => "Snapshot failed: {error}.",
        Key::RecordingSaved => "Video saved: {path}",
        Key::RecordingDiskFull => {
            "Recording stopped: disk full. Free space or pick another folder in Settings."
        }
        Key::RecordingIoFailed => {
            "Recording failed: I/O error. Check the recording folder in Settings."
        }
        Key::SettingsSaveFailed => "Could not save settings.",
        Key::LayoutSaveFailed => "Could not save layout.",
        Key::BridgeNotRunning => "Bridge {id} is not running.",
        Key::BridgeNotInstalled => "Bridge {id} is not installed.",
        Key::LoginExpired => "Sign-in session expired. Please start again.",
        Key::LoginCheckFields => "Sign-in failed. Check your details and try again.",
        Key::LoginDone => "Signed in to {id}.",
        Key::LoginFailed => "Sign-in to {id} failed: {error}.",
        Key::LoginRetry => "Could not send sign-in to {id}: {error}. Click Submit to retry.",
        Key::AccountActionFailed => "Account action failed: {error}.",
        Key::VerifyCodeSaved => "Verification code saved; reconnecting.",
        Key::VerifyCodeEphemeral => {
            "Using verification code for this session only (credential store unavailable)."
        }
        Key::PlaybackListFailed => "Could not load recordings: {error}.",

        // Startup errors
        Key::DataDirError => "Cannot write to data folder:",
        Key::StartupFailed => "CamDeck could not start: {error}",

        // Common actions & shell chrome
        Key::AddCamera => "Add camera",
        Key::ImportCameras => "Import",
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
        Key::TalkFailed => "Can't talk to the camera",
        Key::TileMore => "More",
        Key::AudioVolume => "Volume",
        Key::Dismiss => "Dismiss",
        Key::CloseDialog => "Close (Esc)",
        Key::Cancel => "Cancel",
        Key::Retry => "Retry",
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
        Key::PtzPreset => "Presets",
        Key::PtzPresetNumbered => "Position {n}",
        Key::PtzNoPresets => "No presets",
        Key::PtzPresetSave => "Save position",
        Key::PtzPresetSaveTitle => "Save position",
        Key::PtzPresetRename => "Rename",
        Key::PtzPresetRenameTitle => "Rename position",
        Key::PtzPresetDelete => "Delete position",
        Key::PtzPresetNameHint => "Position name (optional)",
        Key::PtzPresetSaveFailed => "Could not save position: {error}.",
        Key::PtzPresetDeleteFailed => "Could not delete position: {error}.",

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
        Key::PlaybackFailedTitle => "Could not load recordings",
        Key::PlaybackPickSegment => "Select a segment on the timeline below to play",
        Key::PlaybackPlayLatest => "Play latest",
        Key::PlaybackSegmentsCount => "{count} segments",

        // Verify code dialog
        Key::VerifyCodeTitle => "Verification code",
        Key::VerifyCodeDetail => "Enter the 6-character code on the camera label.",
        Key::VerifyCodeTooltip => "Or the custom code set in the EZVIZ app.",
        Key::VerifyCodeHint => "Verification code",

        // Settings dialog
        Key::SettingsAppearance => "Appearance",
        Key::SettingsLanguage => "Language",
        Key::SettingsTheme => "Theme",
        Key::SettingsSystemTitleBar => "Use system title bar",
        Key::SettingsStorage => "Storage",
        Key::SettingsAdvanced => "Advanced",
        Key::LangSystem => "System",
        Key::LangVi => "Tiếng Việt",
        Key::LangEn => "English",
        Key::ThemeSystem => "System",
        Key::ThemeLight => "Light",
        Key::ThemeDark => "Dark",
        Key::SettingsSnapshotsDir => "Snapshots",
        Key::SettingsDirTooltip => "Enter a full path outside drive C:, then click Apply.",
        Key::SettingsDecode => "Decoding",
        Key::SettingsDecodeAuto => "Auto",
        Key::SettingsDecodeCpu => "CPU",
        Key::SettingsDecodeTooltip => "Auto prefers GPU; switch to CPU if video glitches.",
        Key::SettingsLogLevel => "Log level",
        Key::SettingsLogDefault => "Default",
        Key::SettingsLogRestartTip => "Applies after restart.",
        Key::SettingsDataDir => "Data folder",
        Key::DirRejectedSystemDrive => "Pick a folder outside drive C:.",
        Key::DirRejectedNotAbsolute => "Enter a full path (e.g. E:\\CamDeck).",

        // Notification settings
        Key::SettingsNotifications => "Notifications",
        Key::SettingsNotificationsEnabled => "Enable system notifications",
        Key::SettingsNotificationsDnd => "Do Not Disturb",
        Key::SettingsNotificationsDndRange => "Time range:",
        Key::SettingsNotificationsCameras => "Notify for cameras",
        Key::SettingsNotificationsKinds => "Event kinds",

        // Notification centre & events
        Key::NotificationsTitle => "Notification Center",
        Key::NotificationsBellTooltip => "Notifications",
        Key::NotificationsEmpty => "No notifications.",
        Key::NotificationsMarkAllRead => "Mark all as read",
        Key::NotificationsFilterAllCameras => "All cameras",
        Key::NotificationsFilterAllKinds => "All kinds",
        Key::NotificationsFilterCamera => "Camera",
        Key::NotificationsFilterKind => "Kind",
        Key::NotificationsViewPicture => "View picture",
        Key::NotificationsViewPlayback => "Playback",
        Key::NotificationsPictureError => "Could not display image.",
        Key::NotificationsPictureLoading => "Loading image…",
        Key::EventKindMotion => "Motion",
        Key::EventKindPerson => "Person",
        Key::EventKindVehicle => "Vehicle",
        Key::EventKindSound => "Sound",
        Key::EventKindDoorbell => "Doorbell",
        Key::EventKindOther => "Other",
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
        Key::AddCamScanFailed => "Scan failed: {error}",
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
        Key::AddCamRtspPort => "RTSP port",
        Key::AddCamOnvifPort => "ONVIF port",
        Key::AddCamMainPath => "Main path",
        Key::AddCamSubPath => "Sub path",
        Key::AddCamPresetHintEzviz => {
            "Enable RTSP in the EZVIZ app (LAN). Password is the 6-character code on the camera label."
        }
        Key::AddCamPresetHintImou => {
            "Password is the Safety Code on the camera label, or your custom device password."
        }
        Key::AddCamPresetHintGeneric => "Enter the RTSP path from your camera manual.",
        Key::AddCamTest => "Test",
        Key::AddCamTesting => "Testing connection…",
        Key::AddCamTestOk => "Connected. {summary}",
        Key::AddCamTestFailed => "Connection failed: {error}",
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
        Key::ImportLoadFailed => "Could not read EZVIZ Studio data: {error}",
        Key::ImportNotFound => "EZVIZ Studio data not found.",
        Key::ImportEmpty => "No cameras found in EZVIZ Studio.",
        Key::ImportColName => "Name",
        Key::ImportColSerial => "Serial",
        Key::ImportColIp => "IP",
        Key::ImportIpFoundTip => "Found on network",
        Key::ImportIpInvalid => "Invalid IP",
        Key::ImportScanning => "Scanning…",
        Key::ImportScanFailed => "Scan failed: {error}. Enter IPs manually.",
        Key::ImportFoundDevices => "Found {count} devices",
        Key::ImportDetails => "Details",
        Key::ImportSource => "Source: {path}",
        Key::ImportPrevious => "Previously imported at {at}. Importing again adds new cameras.",
        Key::ImportLayout => "Studio layout: {cells} tiles, {assigned} cameras",
        Key::ImportPhotoAccepted => "Snapshot folder: {path}",
        Key::ImportPhotoSkipped => "Skipped snapshot folder {path} ({reason}).",
        Key::ImportSkipReasonCDrive => "system drive C:",
        Key::ImportSkipReasonRelative => "not a full path",
        Key::ImportActionCount => "Import ({count})",
        Key::ImportNeedIpTip => "Enter at least one IP address.",
    }
}
