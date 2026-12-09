//! Typed compile-time i18n catalogue (ADR-0014).
//!
//! Adding a new language requires one new table module (`i18n/<lang>.rs`), adding its
//! variant to [`Lang`] / `LanguagePref`, and wiring one match arm in [`tr`]. Every key is
//! checked exhaustively at compile time.

mod en;
mod vi;

use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};

use eframe::egui;

use camdeck_bridge::proto::codes::AreaReadIssue;
use camdeck_config::model::LanguagePref;
use camdeck_core::error::Error;
use camdeck_media::path::TileView;
use camdeck_media::session::{Hint, Reason, StateKind};

/// Active display language.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Lang {
    Vi = 0,
    En = 1,
}

impl Lang {
    pub const ALL: &'static [Lang] = &[Lang::Vi, Lang::En];

    fn from_u8(v: u8) -> Lang {
        match v {
            1 => Lang::En,
            _ => Lang::Vi,
        }
    }
}

ui_global! {
    /// Active process language. Defaults to `Vi` so unit tests that do not configure a
    /// language remain deterministic; startup calls [`sync_lang`] before showing any UI. Per
    /// test thread under `cfg(test)` (see `crate::global`).
    static CURRENT_LANG: AtomicU8 = AtomicU8::new(Lang::Vi as u8);
}

pub fn current() -> Lang {
    Lang::from_u8(CURRENT_LANG.with(|l| l.load(Ordering::Relaxed)))
}

pub fn set_lang(lang: Lang) {
    CURRENT_LANG.with(|l| l.store(lang as u8, Ordering::Relaxed));
}

/// Resolves a user preference against whether the OS UI language is Vietnamese.
pub fn resolve(pref: LanguagePref, system_is_vi: bool) -> Lang {
    match pref {
        LanguagePref::Vi => Lang::Vi,
        LanguagePref::En => Lang::En,
        LanguagePref::System => {
            if system_is_vi {
                Lang::Vi
            } else {
                Lang::En
            }
        }
    }
}

/// Detects the Windows UI language (`vi` → Vietnamese, everything else → English).
pub fn detect_system() -> Lang {
    resolve(
        LanguagePref::System,
        crate::single_instance::system_ui_language_is_vietnamese(),
    )
}

/// Resolves `pref` and applies it immediately for all subsequent string lookups.
pub fn sync_lang(pref: LanguagePref) -> Lang {
    let lang = resolve(
        pref,
        crate::single_instance::system_ui_language_is_vietnamese(),
    );
    set_lang(lang);
    lang
}

macro_rules! define_keys {
    ($($variant:ident),* $(,)?) => {
        /// Every user-visible string key in CamDeck.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Key {
            $($variant,)*
        }

        impl Key {
            pub const ALL: &'static [Key] = &[$(Key::$variant,)*];
        }
    };
}

define_keys! {
    // Tile status & hints
    TileHintEncryptionKey,
    TileHintImageEncryption,
    TileHintFfmpegMissing,
    TileHintEnterPassword,
    TileHintSecretStoreUnavailable,
    TileHintProviderUnavailable,
    TileHintLiveNotSupported,
    TileStateOpening,
    TileStateReconnecting,
    TileStatePaused,
    TileStateClosed,
    TileReasonOffline,
    TileWaking,
    TileWakingDetail,
    TileDeviceOfflineDetail,
    TileReasonCloud,
    TileReasonStream,
    TileReasonKicked,
    TileCantConnect,
    ImageEncryptionDetail,
    EncryptionKeyDetail,
    AuthFailedDetail,
    SecretStoreDetail,
    ProviderDetail,
    LiveNotSupportedDetail,
    FfmpegMissingDetail,
    OfflineDetail,
    WaitingForPicture,
    EnterVerificationCode,
    OpenBridges,
    AddLanCamera,
    AssignCamera,
    NotInGrid,
    TilePasswordHint,
    TileSubmit,
    PtzProbeFailed,
    PtzViaCloud,

    // Error kinds (never carry raw error details or secrets)
    ErrNotSupported,
    ErrAuth,
    ErrOffline,
    ErrTimeout,
    ErrRateLimited,
    ErrVendor,
    ErrIncompatible,
    ErrProtocol,
    ErrSecretStoreUnavailable,
    ErrMedia,
    ErrIo,
    ErrInternal,

    // Banners & toasts
    SnapshotSaved,
    SnapshotFailed,
    RecordingSaved,
    RecordingDiskFull,
    RecordingIoFailed,
    SettingsSaveFailed,
    LayoutSaveFailed,
    BridgeNotRunning,
    BridgeNotInstalled,
    LoginExpired,
    LoginCheckFields,
    LoginDone,
    LoginFailed,
    LoginRetry,
    AccountActionFailed,
    VerifyCodeSaved,
    VerifyCodeEphemeral,
    PlaybackListFailed,

    // Startup errors
    DataDirError,
    StartupFailed,

    // Common actions & shell chrome
    AddCamera,
    AccountsAndBridges,
    Settings,
    Cameras,
    Snapshot,
    SnapshotNeedsLive,
    SnapshotSelectTile,
    Record,
    RecordStop,
    RecordNeedsLive,
    RecordSelectTile,
    RecordDir,
    Playback,
    PlaybackSoon,
    PlaybackSelectTile,
    PlaybackBackToLive,
    ToggleSidebar,
    GridLayout,
    PageOf,
    PrevPage,
    NextPage,
    Fullscreen,
    ExitFullscreen,
    RemoveFromGrid,
    AudioUnmute,
    AudioMute,
    AudioFailed,
    TalkHold,
    Talking,
    TalkMicMissing,
    TalkMicDenied,
    TalkUnsupported,
    TalkAuth,
    TalkProtocol,
    TalkReset,
    TalkFailed,
    TileMore,
    QuickPrivacy,
    QuickPrivacyTip,
    QuickTracking,
    QuickTrackingTip,
    QuickAlarmLight,
    QuickAlarmLightTip,
    QuickFlip,
    QuickFlipTip,
    QuickSiren,
    QuickSirenTip,
    QuickStatusLed,
    QuickStatusLedTip,
    DeviceSheet,
    DeviceModel,
    DeviceFirmware,
    DeviceSerial,
    DeviceWifi,
    DeviceUnknown,
    StorageTitle,
    StorageLoading,
    StorageReadFailed,
    StorageNoCard,
    StorageCardN,
    StorageNormal,
    StorageUnformatted,
    StorageFormatting,
    StorageError,
    StorageFree,
    RebootButton,
    RebootConfirm,
    TileRestarting,
    SirenConfirm,
    SirenStart,
    SirenOn,
    SirenStop,
    PrivacyOn,
    QuickFailed,
    DetectionGroup,
    DetectionSensitivity,
    DetectionSensitivityUp,
    DetectionSensitivityDown,
    DetectionHuman,
    DetectionVehicle,
    NightVisionGroup,
    NightVisionSmart,
    NightVisionColor,
    NightVisionIr,
    NightVisionOff,
    // Defence mode
    DefenceModeHome,
    DefenceModeAway,
    DefenceModeSleep,
    DefenceModeOff,
    DefenceModeCurrent,
    DefenceScheduleTitle,
    LiveQualityTitle,
    LiveQualityAuto,
    LiveQualitySmooth,
    LiveQualityHigh,
    DefenceScheduleReadOnly,
    AudioVolume,
    Dismiss,
    CloseDialog,
    Cancel,
    Retry,
    RetryNow,
    TileRetryingIn,
    Save,
    Close,
    Apply,
    ResetDefault,
    Delete,
    Confirm,
    Edit,
    Refresh,
    Skip,
    Submit,
    EmptyTitle,
    EmptyDetail,
    SignInTo,
    SignInCloud,

    // PTZ
    PtzZoomIn,
    PtzZoomOut,
    PtzPad,
    PtzSpeed,
    PtzSpeedSlow,
    PtzSpeedMedium,
    PtzSpeedFast,
    PtzPointMode,
    PtzPointTip,
    ZoomResetTip,
    ZoomMenuReset,
    SharpChipOn,
    SharpChipOnTip,
    SharpChipDecodeOnly,
    SharpChipDecodeOnlyTip,
    SharpChipUnavailable,
    SharpChipUnavailableTip,
    PtzPreset,
    PtzPresetNumbered,
    PtzNoPresets,
    PtzPresetSave,
    PtzPresetSaveTitle,
    PtzPresetRename,
    PtzPresetRenameTitle,
    PtzPresetDelete,
    PtzPresetNameHint,
    PtzPresetSaveFailed,
    PtzPresetDeleteFailed,
    PtzPresetRenameFailed,
    PtzPresetRenameLocalOnly,
    PtzPresetNoPreview,
    PtzPresetViewCards,
    PtzPresetViewList,
    PtzPresetViewTable,
    PtzPresetGo,
    PtzPresetSelect,
    PtzPresetColIndex,
    PtzPresetColName,
    PtzPresetColSource,
    PtzPresetColSchedule,
    PtzPresetColActions,
    PtzPresetSourceCamera,
    PtzPresetSourceCloud,
    PtzPresetSourceLocal,
    PtzPresetSourceNone,
    PtzPresetSourceCameraTip,
    PtzPresetSourceCloudTip,
    PtzPresetSourceLocalTip,
    PtzPresetSourceNoneTip,
    PtzPresetSchedulePaused,
    PtzPresetScheduleNone,

    // Window chrome
    WindowMinimize,
    WindowMaximize,
    WindowRestore,
    WindowClose,

    // Playback
    PlaybackSdBadge,
    PlaybackViaCloudBadge,
    PlaybackPrevDay,
    PlaybackNextDay,
    PlaybackToday,
    PlaybackRefresh,
    PlaybackLoading,
    PlaybackUnsupportedTitle,
    PlaybackUnsupportedDetail,
    PlaybackEmptyTitle,
    PlaybackEmptyDetail,
    PlaybackNoCardTitle,
    PlaybackFailedTitle,
    PlaybackPickSegment,
    PlaybackPlayLatest,
    PlaybackSegmentsCount,
    PlaybackCloudLegend,
    PlaybackCloudNotPlayable,
    PlaybackJumpToEvent,
    PlaybackEventsLoading,
    PlaybackLegendRecorded,
    PlaybackLegendPerson,
    PlaybackLegendOther,
    PlaybackSnapshot,
    ClipExport,
    PlaybackPause,
    PlaybackResume,
    PlaybackBack10,
    PlaybackForward10,
    PlaybackSpeedUnsupported,
    PlaybackPlaySelection,
    PlaybackClearSelection,
    PlaybackSelectHint,
    PlaybackPaused,
    PlaybackSpeedHalf,
    PlaybackSpeedGroup,
    ClipFrom,
    ClipTo,
    ClipFolder,
    ClipHint,
    ClipSave,
    ClipBadTime,
    ClipOrder,
    ClipTooLong,
    ClipSaving,
    ClipSaved,
    ClipOpenFolder,
    ClipNoVideo,
    ClipDiskFull,
    ClipIoFailed,

    // Verify code dialog
    VerifyCodeTitle,
    VerifyCodeDetail,
    VerifyCodeTooltip,
    VerifyCodeHint,

    // Settings dialog
    SettingsAppearance,
    SettingsLanguage,
    SettingsTheme,
    SettingsAccent,
    SettingsAccentHint,
    SettingsSystemTitleBar,
    SettingsPopupsOnTop,
    SettingsPopupsOnTopHint,
    SettingsStorage,
    SettingsAdvanced,
    SettingsAccounts,
    SettingsBrowse,
    CameraLabelChannel,
    SettingsGamepad,
    PadEnable,
    DetectTitle,
    DetectModeOff,
    DetectModeMotion,
    DetectModeObjects,
    DetectPerson,
    DetectVehicle,
    DetectAnimal,
    DetectMotion,
    SettingsDetection,
    DetectEnable,
    DetectDevice,
    DetectDeviceNote,
    DetectDeviceAuto,
    DetectDeviceGpu,
    DetectDeviceCpu,
    DetectSpeed,
    DetectSpeedNote,
    DetectSpeedSaver,
    DetectSpeedBalanced,
    DetectSpeedRealtime,
    DetectBackendGpu,
    DetectBackendCpu,
    DetectBackendCpuFallback,
    DetectBackendCpuEco,
    DetectStatusDevice,
    DetectMaxCameras,
    DetectSensitivity,
    DetectBorder,
    DetectNotify,
    DetectStatusOff,
    DetectStatusNoCameraAdded,
    DetectStatusNoCamera,
    DetectStatusWorkerFailed,
    DetectStatusStarting,
    DetectStatusRunning,
    DetectStatusNoFrames,
    DetectModelMissing,
    DetectModelFailed,
    DetectPerCameraHint,
    DetectAllCameras,
    DetectTileModel,
    DetectTileWorkerFailed,
    DetectTileLimit,
    DetectLimitNote,
    PadNone,
    PadKindXbox,
    PadKindPlayStation,
    PadKindGeneric,
    PadDeadzone,
    PadSpeed,
    PadInvertY,
    PadBackground,
    PadButtons,
    PadPressButton,
    PadBindTip,
    PadTest,
    PadReset,
    PadSticks,
    PadPresetHint,
    PadConnected,
    PadDisconnected,
    PadNoPtz,
    PadNoPreset,
    PadActFullscreen,
    PadActBack,
    PadActSnapshot,
    PadActAudio,
    PadActMore,
    PadActLayout,
    PadActPrev,
    PadActNext,
    PadActUp,
    PadActDown,
    PadActLeft,
    PadActRight,
    SettingsShortcuts,
    ShortcutsIntro,
    ShortcutCatView,
    ShortcutCatLayout,
    ShortcutCatCamera,
    ShortcutCatPtz,
    ShortcutCatApp,
    ShortcutChange,
    ShortcutResetAll,
    ShortcutPress,
    ShortcutUnbound,
    ShortcutReserved,
    ShortcutUsedBy,
    ShortcutHoldHint,
    ShortcutPressKey,
    ShortcutUseHere,
    ShortcutConflictUnset,
    ShortcutConflictLose,
    ShortcutResetAllAsk,
    ShortcutKeyCtrl,
    ShortcutKeyShift,
    ShortcutKeyAlt,
    ShortcutKeyJoin,
    ShortcutKeyUp,
    ShortcutKeyDown,
    ShortcutKeyLeft,
    ShortcutKeyRight,
    ShortcutKeyComma,
    ShortcutKeyPeriod,
    ShortcutKeyMinus,
    ShortcutKeyPlus,
    ShortcutKeyEquals,
    ShortcutKeySpace,
    ActFullscreen,
    ActFocusNext,
    ActFocusPrev,
    ActSearch,
    ActLayout1,
    ActLayout4,
    ActLayout9,
    ActLayout16,
    ActSnapshot,
    ActRecord,
    ActMute,
    ActTalk,
    ActPtzUp,
    ActPtzDown,
    ActPtzLeft,
    ActPtzRight,
    ActPtzZoomIn,
    ActPtzZoomOut,
    ActEco,
    ActSettings,
    ActNotifications,
    ActQuickPrivacy,
    ActQuickTracking,
    ActQuickAlarmLight,
    ActQuickImageFlip,
    ActQuickStatusLed,
    ActQuickSiren,
    ActPresetSchedule,
    ActDeviceSheet,
    PinSection,
    PinSound,
    PinAction,
    UnpinFromBar,
    AudioVolumeAt,
    LangSystem,
    LangVi,
    LangEn,
    ThemeSystem,
    ThemeLight,
    ThemeDark,
    AccentBlue,
    AccentTeal,
    AccentGreen,
    AccentAmber,
    AccentRose,
    AccentViolet,
    AccentGraphite,
    AccentWindows,
    SettingsSnapshotsDir,
    SettingsDirTooltip,
    SettingsEco,
    SettingsEcoHint,
    SettingsMcpAllow,
    SettingsMcpAllowHint,
    SettingsMcpControl,
    SettingsMcpControlHint,
    McpConfirmation,
    McpConfirmationHint,
    McpConfirmNever,
    McpConfirmControl,
    McpConfirmAll,
    McpPromptTitle,
    McpPromptWants,
    McpAllowOnce,
    McpAllowSession,
    McpAllowSessionHint,
    McpDeny,
    McpActHello,
    McpActAppStatus,
    McpActListCameras,
    McpActSnapshot,
    McpActAlarms,
    McpActAlarmsPictures,
    McpActGetEco,
    McpActUpdateStatus,
    McpActFocus,
    McpActLayoutNone,
    McpActLayoutGrid,
    McpActLayoutPage,
    McpActLayoutGridPage,
    McpActRecordOn,
    McpActRecordOff,
    McpActEcoOn,
    McpActEcoOff,
    McpActDetectOn,
    McpActDetectOff,
    McpActPtzMove,
    McpActPtzGoto,
    McpCameraFallback,
    McpDirLeft,
    McpDirRight,
    McpDirUp,
    McpDirDown,
    McpDirZoomIn,
    McpDirZoomOut,
    SettingsMcpConnected,
    SettingsMcpConnectTitle,
    SettingsMcpConnectHint,
    SettingsMcpCopy,
    SettingsMcpCopyWhat,
    SettingsMcpCopied,
    McpHttpTitle,
    McpHttpStatusRunning,
    McpHttpStatusPortBusy,
    McpHttpStatusFailed,
    McpHttpStatusNoToken,
    McpHttpStatusBroken,
    McpHttpUrl,
    McpHttpPort,
    McpHttpNewPort,
    McpHttpToken,
    McpHttpReveal,
    McpHttpHide,
    McpHttpCopyToken,
    McpHttpRegenerate,
    McpHttpRegenerateAsk,
    McpHttpRegenerated,
    McpHttpRegenerateFailed,
    McpAccessMigratedOff,
    McpHttpClaudeCode,
    McpHttpClaudeCodeJson,
    McpHttpVsCode,
    McpHttpCursor,
    McpCodex,
    McpGemini,
    McpOrca,
    McpDesktopTitle,
    McpDesktopInstall,
    McpDesktopStep1,
    McpDesktopStep2,
    McpDesktopMissing,
    McpDesktopOpenFailed,
    McpHttpCopyHint,
    McpHttpCopyFailed,
    McpEcoStopped,
    SettingsDecode,
    SettingsDecodeAuto,
    SettingsDecodeCpu,
    SettingsDecodeTooltip,
    SettingsDecodeGpu,
    SettingsDecodeAdapter,
    SettingsDecodeAdapterDefault,
    SettingsDecodeAdapterMissing,
    DecodeNowGpuAll,
    DecodeNowGpuOne,
    DecodeNowMixed,
    DecodeNowCpu,
    DecodeNowNone,
    DecodeReasonModeCpu,
    DecodeReasonEnvOverride,
    DecodeReasonNoHardwareGpu,
    DecodeReasonSoftwareAdapter,
    DecodeReasonUnsupported,
    DecodeReasonOpenFailed,
    DecodeReasonNoFirstFrame,
    DecodeReasonDeviceLost,
    SettingsSharperZoom,
    SettingsSharperZoomAuto,
    SettingsSharperZoomOff,
    SettingsSharperZoomTooltip,
    SettingsMuteWhileTalking,
    SettingsMuteWhileTalkingHint,
    SettingsLogLevel,
    SettingsLogDefault,
    SettingsLogRestartTip,
    SettingsDataDir,
    DirRejectedNotAbsolute,

    // Notification settings
    SettingsNotifications,
    SettingsNotificationsEnabled,
    SettingsNotificationsDnd,
    SettingsNotificationsCameras,
    SettingsNotificationsKinds,

    // Notification centre & events
    NotificationsTitle,
    NotificationsBellTooltip,
    NotificationsMarkAllRead,
    NotificationsFilterAllCameras,
    NotificationsFilterAllKinds,
    NotificationsFilterCamera,
    NotificationsFilterKind,
    NotificationsViewPicture,
    NotificationsViewPlayback,
    NotificationsPictureError,
    NotificationsPictureLoading,
    NotificationsPrevPicture,
    NotificationsNextPicture,
    NotificationsPlaybackAt,
    NotificationsEnlargePicture,
    NotificationsPreviewUnavailable,
    ErrorEventsNotSupported,
    ErrorDeviceNotFound,
    EventKindMotion,
    EventKindPerson,
    EventKindVehicle,
    EventKindPet,
    EventKindFace,
    EventKindLineCrossing,
    EventKindIntrusion,
    EventKindPir,
    EventKindSound,
    EventKindBabyCry,
    EventKindDoorbell,
    EventKindTamper,
    EventKindSceneChange,
    EventKindVideoLoss,
    EventKindDoorContact,
    EventKindEmergency,
    EventKindSmoke,
    EventKindGas,
    EventKindWaterLeak,
    EventKindLowBattery,
    EventKindStorage,
    EventKindOffline,
    EventKindOnline,
    EventKindPrivacy,
    EventKindDefence,
    EventKindOther,
    EventKindRawCode,
    CameraGeneric,
    TimeJustNow,
    TimeMinutesAgo,
    TimeHoursAgo,
    TimeYesterday,
    TimeDaysAgo,

    // Add / Edit camera dialog
    AddCamSavedHeading,
    AddCamScanHeading,
    AddCamRescan,
    AddCamScanning,
    AddCamScanFailed,
    AddCamScanEmpty,
    AddCamUse,
    AddCamDetailsHeading,
    AddCamEditHeading,
    AddCamName,
    AddCamIp,
    AddCamBrand,
    AddCamPassword,
    AddCamPasswordOptional,
    AddCamAdvanced,
    AddCamUsername,
    AddCamRtspPort,
    AddCamOnvifPort,
    AddCamMainPath,
    AddCamSubPath,
    AddCamPresetHintEzviz,
    AddCamPresetHintImou,
    AddCamPresetHintGeneric,
    AddCamTest,
    AddCamTesting,
    AddCamTestOk,
    AddCamTestFailed,
    AddCamAdd,
    AddCamPasswordSection,
    AddCamNewPasswordHint,
    AddCamClearPassword,
    AddCamPasswordSaved,
    AddCamPasswordCleared,
    AddCamErrMissingName,
    AddCamErrMissingHost,
    AddCamErrBadHost,
    AddCamErrBadPort,
    AddCamErrEmptySecret,
    AddCamErrStore,
    CapLive,
    CapLiveStreams,
    CapSnapshot,
    CapAudio,
    CapNone,

    // Bridges dialog
    BridgesHelper,
    BridgesNone,
    BridgeStateNotRunning,
    BridgeStateStarting,
    BridgeStateRunning,
    BridgeStateIncompatible,
    BridgeStateCrashed,
    BridgeStateBackoff,
    BridgeStateDisabled,
    BridgeDisabledHint,
    BridgeLogTooltip,
    BridgeConnect,
    BridgeDisconnect,
    BridgeSignOut,
    BridgeSignIn,
    BridgeAddAccount,
    CloudOnline,
    CloudOffline,
    CloudHasPtz,
    CloudAdd,
    CloudAddTooltip,
    CloudInGrid,
    CloudMatchesLan,
    CloudMatchesLanTooltip,
    CaptchaRefresh,
    CaptchaUnreadable,
    CaptchaAlt,

    // Import dialog
    ImportDialogTitle,
    ImportHelper,
    ImportNoScanner,
    ImportLoadFailed,
    ImportNotFound,
    ImportStudioDirHint,
    ImportEmpty,
    ImportColName,
    ImportColSerial,
    ImportColIp,
    ImportIpLabel,
    ImportIpFoundTip,
    ImportIpInvalid,
    ImportScanning,
    ImportScanFailed,
    ImportFoundDevices,
    ImportDetails,
    ImportCamerasHeading,
    BridgesAccountsHeading,
    BridgesCloudHeading,
    ImportSource,
    ImportPrevious,
    ImportLayout,
    ImportPhotoAccepted,
    ImportPhotoSkipped,
    ImportSkipReasonRelative,
    ImportActionCount,
    ImportNeedIpTip,

    // Start-up and updates (settings), About
    SettingsStartup,
    SettingsRunOnStartup,
    SettingsRunOnStartupFailed,
    SettingsStartMinimized,
    SettingsStartMinimizedHint,
    SettingsCloseToTray,
    SettingsCloseToTrayHint,
    TrayOpen,
    TrayQuit,
    SettingsAutoUpdates,
    SettingsAutoDownload,
    SettingsAbout,
    AboutTitle,
    AboutVersion,
    AboutMadeBy,
    AboutLicense,
    AboutNotices,
    AboutNoticesFailed,
    UpdateCheck,
    UpdateChecking,
    UpdateUpToDate,
    UpdateNoReleases,
    UpdateAvailable,
    UpdateNotes,
    UpdateDownload,
    UpdateDownloading,
    UpdateInstalling,
    UpdateReleasePage,
    UpdateBanner,
    UpdateFailed,
    UpdateErrOffline,
    UpdateErrTls,
    UpdateErrRateLimited,
    UpdateErrHttp,
    UpdateErrMalformed,
    UpdateErrMissingAssets,
    UpdateErrUntrusted,
    UpdateErrSize,
    UpdateErrHash,
    UpdateErrIo,
    UpdateErrWrongPackage,
    UpdateErrMissingSignature,
    UpdateErrBadSignature,
    UpdateErrNoReleaseKey,
    UpdateOpenReleasePage,
    UpdateTitle,
    UpdateReady,
    UpdateVerified,
    UpdateInstallRestart,
    UpdateLater,
    UpdateSkip,
    UpdateSubtitle,
    UpdateDevBuild,
    UpdateDownloadPage,
    UpdateView,
    UpdateProgress,
    UpdateInstalled,
    UpdateInstallFailed,
    UpdateInstallNotStarted,
    UpdateInstallStillRunning,
    UpdateInstalledRestart,
    UpdateInstallFolderBusy,
    UpdateInstallUnverified,

    // Detection area
    AreaGroup,
    AreaShow,
    AreaShowTip,
    AreaEdit,
    AreaReadOnlyHint,
    AreaHelp,
    AreaHumanZone,
    AreaCells,
    AreaGridName,
    AreaGridCell,
    AreaHelpKeys,
    AreaSelectAll,
    AreaClear,
    AreaLoading,
    AreaSaving,
    AreaSaved,
    AreaReadFailed,
    AreaSaveFailed,
    AreaIssueNoGrid,
    AreaIssueGridSize,
    AreaIssueNotMasks,
    AreaIssueMaskCount,
    AreaIssueMaskTooWide,
    AreaEmptyWarn,
    AreaNoPicture,
    AreaTarget,
    AreaTargetCamera,
    AreaPresetHelp,
    AreaMoveToPreset,
    AreaMoveToPresetTip,
    AreaTrackingNote,
    AreaPresetSaved,
    AreaPresetEmptyWarn,
    AreaPresetSync,
    AreaPresetSyncTip,
    AreaPresetSyncTitle,
    AreaPresetSyncFailed,

    // Preset schedules
    PresetScheduleTitle,
    PresetScheduleEnable,
    PresetScheduleHint,
    PresetScheduleEmpty,
    PresetScheduleAdd,
    PresetScheduleTime,
    PresetSchedulePreset,
    PresetScheduleDays,
    PresetScheduleRemove,
    PresetScheduleInvalidTime,
    PresetScheduleNoDays,
    PresetScheduleInvalidPreset,
    PresetScheduleMissingPreset,
    PresetScheduleMissingPresetHint,
    PresetScheduleRowEnabled,
    PresetScheduleFailed,
    PresetScheduleCameras,
    PresetScheduleCountNone,
    PresetScheduleCountOne,
    PresetScheduleCountMany,
    PresetScheduleNextRun,
    PresetScheduleNextNone,
    PresetScheduleToday,
    PresetScheduleTomorrow,
    PresetScheduleOnDay,
    PresetScheduleHoldHint,
    PresetScheduleRunNow,
    PresetScheduleShadowed,
    PresetScheduleSaveBlocked,
    PresetScheduleEveryDay,
    PresetScheduleDayRange,
    PresetScheduleStripLabel,
    PresetScheduleUnsavedKept,
    WeekdayMon,
    WeekdayTue,
    WeekdayWed,
    WeekdayThu,
    WeekdayFri,
    WeekdaySat,
    WeekdaySun,
    WeekdayMonFull,
    WeekdayTueFull,
    WeekdayWedFull,
    WeekdayThuFull,
    WeekdayFriFull,
    WeekdaySatFull,
    WeekdaySunFull,
    // Hearth shell: rail, camera list, content header, tile state words
    RailGrid,
    RailSchedule,
    ListSearchHint,
    ListNoMatch,
    ListWatching,
    StateLive,
    StateWaking,
    StateAlarm,
    StateFailed,
    ContentTitle,
    ContentGridSummary,
    // Hearth shell, wave 4: list title, search shortcut, header actions, Eco toggle
    ListTitle,
    HeaderEcoOn,
    HeaderEcoOff,
    HeaderRefresh,
    HeaderRefreshNone,
    HeaderFullscreen,
    GroupDialogTitle,
    GroupHint,
    GroupPick,
    GroupNote,
    ListSetGroup,
    ListMoveToArea,
    ListRemoveFromArea,
    ListGroupA11y,
    ListGroupA11yOne,
    ListGroupOpen,
    ListGroupClosed,
    SideLinkConnected,
    SideLinkConnecting,
    SideLinkError,
    SideLinkSignedOut,
    SideLinkDisabled,
    SideLinkNotInstalled,
    SideLinkIdle,
    SideLanName,
    SideBridgeCameras,
    SideBridgeCamerasOne,
    SideBridgeReconnect,
    SideBridgeOpenSettings,
    SideBridgesA11y,
    SideBridgesMore,
    SideBridgesMoreA11y,
    SideBridgeAlerts,
    SideBridgeAlertsOne,
    SideBridgeSignOutConfirm,
    SideAllCameras,
    SideFilterShowing,
    SideFilterClear,
    ListViewList,
    ListViewCards,
    FsBack,
    FsExit,
    FsTalk,
    FsSchedule,
    FsOthers,
    StateAttempt,
    PbHeaderTitle,
    PbHeaderClose,
    PbSourceGroup,
    PbSourceSd,
    PbSourceCloud,
    PbSourceMissing,
    PbSourceNoCard,
    // Hearth panels & dialogs (notifications, lightbox, settings, add camera, about)
    NotifFilterAll,
    NotifFilterPeople,
    NotifFilterMotion,
    NotifFilterSystem,
    NotifDayToday,
    NotifDayYesterday,
    NotifSavePicture,
    NotifOpenSchedule,
    NotifReconnect,
    NotifCloseLightbox,
    SettingsAccentPreviewSelected,
    SettingsAccentPreviewNote,
    SettingsAccentShortBlue,
    SettingsAccentShortWindows,
    SettingsDetectPrivacy,
    SettingsStartupRunHint,
    SettingsStartupGroup,
    SettingsUpdatesGroup,
    SettingsCurrentVersion,
    SettingsNotificationsEnabledHint,
    SettingsNotificationsDndHint,
    NotifyStartupSummary,
    SettingsNotificationsGeneral,
    SettingsNotificationsAtStartup,
    SettingsNotificationsAtStartupHint,
    SettingsNotificationsAtStartupSummary,
    SettingsNotificationsAtStartupNothing,
    SettingsNotificationsKindsHint,
    SettingsNotificationsGroupPeople,
    SettingsNotificationsGroupSound,
    SettingsNotificationsGroupSafety,
    SettingsNotificationsGroupSystem,
    SettingsNotificationsCamerasHint,
    EventDescMotion,
    EventDescPerson,
    EventDescVehicle,
    EventDescPet,
    EventDescFace,
    EventDescLineCrossing,
    EventDescIntrusion,
    EventDescPir,
    EventDescSound,
    EventDescBabyCry,
    EventDescDoorbell,
    EventDescDoorContact,
    EventDescEmergency,
    EventDescSmoke,
    EventDescGas,
    EventDescWaterLeak,
    EventDescTamper,
    EventDescSceneChange,
    EventDescVideoLoss,
    EventDescLowBattery,
    EventDescStorage,
    EventDescOffline,
    EventDescOnline,
    EventDescPrivacy,
    EventDescDefence,
    EventDescOther,
    SettingsGamepadConnected,
    SettingsGamepadMapLeftStick,
    SettingsGamepadMapPanTilt,
    SettingsGamepadMapTriggers,
    SettingsGamepadMapZoom,
    SettingsGamepadMapDpad,
    SettingsGamepadMapSelectCam,
    SettingsAdvancedBridges,
    SettingsAdvancedBridgesHint,
    SettingsAdvancedManage,
    AddCamStepChoose,
    AddCamStepConnect,
    AddCamStepFinish,
    AddCamStepOf,
    AddCamLead,
    AddCamMethodScan,
    AddCamMethodScanDesc,
    AddCamMethodManual,
    AddCamMethodManualDesc,
    AddCamMethodBridge,
    AddCamMethodBridgeDesc,
    AddCamMethodImport,
    AddCamMethodImportDesc,
    AddCamRecommended,
    AddCamFoundCount,
    AddCamFoundPickHint,
    AddCamContinue,
    AddCamBack,
    AddCamFinishAdd,
    AddCamConnectedTitle,
    AddCamReadyTitle,
    AddCamReadyDesc,
    AddCamManageExisting,
    AddCamShowPassword,
    AboutTagline,
    AboutUpToDateChip,
    AboutBuiltWith,
    AboutFooterPrivacy,
    AboutLicenseShort,
    AboutCopyVersionInfo,
    AboutSectionProject,
    AboutSectionLegal,
    AboutRepository,
    AboutDocumentation,
    AboutReleaseNotes,
    AboutReportBug,
    AboutRequestFeature,
    AboutSecurityPolicy,
    AboutPrivacy,
    // Settings > Areas (ADR-0060)
    SettingsAreas,
    AreasIntro,
    AreasNewLabel,
    AreasNewPlaceholder,
    AreasCreate,
    AreasCreateEmptyTip,
    AreasNameDuplicate,
    AreasNameEmpty,
    AreasSuggestionsTitle,
    AreasSuggestionsHint,
    AreasAccept,
    AreasIgnore,
    AreasAcceptA11y,
    AreasIgnoreA11y,
    AreasListTitle,
    AreasEmpty,
    AreasNoCamerasYet,
    AreasAreaEmpty,
    AreasCameraCountZero,
    AreasCameraCountOne,
    AreasCameraCountMany,
    AreasAssignA11y,
    AreasRenameA11y,
    AreasDeleteA11y,
    AreasDeleteAsk,
    AreasDeleteConfirm,
    AreasAssignTitle,
    AreasAssignDone,
    AreasAssignAllIn,
    AreasAssignAdd,
    AreasAssignMoveHere,
    AreasAssignAddA11y,
    AreasAssignMoveA11y,
    AreasInOther,
    AreasUnassignedLabel,
    AreasUnassignedTitle,
    AreasMoveUpA11y,
    AreasMoveDownA11y,
    AreasRemoveCamA11y,
    AreasSuggestReasonGroup,
    AreasSuggestReasonName,
    AreasSuggestReasonNetwork,
    AreasSuggestReasonAccount,
    AreasOpenMap,
    AreasOpenMapHint,
    MapTitle,
    MapSummary,
    MapAreaCountOne,
    MapAreaCountMany,
    MapBackToGrid,
    MapManageAreas,
    MapAutoArrange,
    MapAutoArrangeTip,
    MapNewArea,
    MapUnassignedBand,
    MapEmptyCameras,
    MapEmptyAreasTitle,
    MapEmptyAreasDesc,
    MapEmptyAreasSuggestHint,
    MapEmptyCreateArea,
    MapAreaA11y,
    MapAreaDesc,
    MapResizeA11y,
    MapResizeDesc,
    MapCameraInAreaA11y,
    MapCameraUnassignedA11y,
    MapCameraDesc,
    MapDropInArea,
    MapDropUnassigned,
    MapStatusMovedCamIn,
    MapStatusMovedCamOut,
    MapStatusMovedArea,
    MapStatusResizedArea,
    MapStatusRenamedArea,
    SidebarAreaMap,
    SyncAccount,
    SyncAccountHint,
    SyncLocalMode,
    SyncLocalModeHint,
    SyncSignOutAsk,
    SyncForgetData,
    SyncForgetDataHint,
    SyncForgetLocal,
    SyncForgetLocalAsk,
    SyncForgetLocalButton,
    SyncSignInGoogle,
    SyncSignInBrowserHint,
    SyncWaitingForBrowser,
    SyncCancelSignIn,
    SyncSignOut,
    SyncNow,
    SyncRetry,
    SyncStatusUnavailable,
    SyncStatusSignedOut,
    SyncStatusSigningIn,
    SyncStatusSyncing,
    SyncStatusUpToDate,
    SyncStatusOffline,
    SyncStatusFailed,
    SyncSignedInAs,
    SyncErrorBadCredentials,
    SyncErrorCancelled,
    SyncErrorNetwork,
    SyncErrorKey,
    SyncErrorUnavailable,
    SyncPreviewTitle,
    SyncPreviewCounts,
    SyncIndicatorTip,
    SyncStatusNeedsKey,
    SyncErrorBadRecoveryCode,
    SyncErrorLastDevice,
    SyncErrorStorageFull,
    SyncErrorRefused,
    SyncErrorClock,
    SyncErrorDisk,
    SyncLastSynced,
    SyncConflictNotice,
    SyncSkippedNotice,
    SyncRecoveryTitle,
    SyncRecoveryHint,
    SyncRecoveryCopy,
    SyncRecoveryCopyFailed,
    SyncRecoverySaved,
    SyncRecoveryReplaced,
    SyncApprovalTitle,
    SyncApprovalHint,
    SyncApprovalCode,
    SyncApprovalCheck,
    SyncApprovalWaiting,
    SyncCodesMatch,
    SyncCodesMatchHint,
    SyncCodesConfirmed,
    SyncDevicesRemoved,
    SyncDevicesAdded,
    SyncNoticeSeen,
    SyncRecoverTitle,
    SyncRecoverField,
    SyncRecoverButton,
    SyncPendingTitle,
    SyncPendingHint,
    SyncPendingWaiting,
    SyncApprove,
    SyncDeny,
    SyncDevicesTitle,
    SyncDevicesHint,
    SyncThisDevice,
    SyncRemoveDevice,
    SyncRemoveAsk,
    SyncRegenerate,
    SyncRegenerateHint,
    SyncRegenerateAsk,
    SyncRegenerateConfirm,
    // --- lane 2: ptz ---
    PtzPresetDeleteAsk,
    PtzPresetDeleteYes,
    PresetScheduleSave,
    PresetScheduleDiscard,
    PtzSavePositionConfirm,
    PtzSavePositionCancel,
    PtzRenameConfirm,
    PtzFailedUnreachable,
    PtzFailedAuth,
    PtzFailedRefused,
    PtzFailedOther,
    PtzNotResponding,
    PtzNotRespondingHint,
    PtzPresetDeletedUndoable,
    PtzPresetUndo,
    // --- lane 2: add camera and import ---
    ImportSkipNoSerial,
    ImportSkipNoAddress,
    ImportSkipDuplicate,
    ImportSummaryAdded,
    ImportSummaryAddedSkipped,
    ImportSummarySkippedHeading,
    ImportSummaryNeedPassword,
    AddCamDeleteAsk,
    AddCamDeleteYes,
    AddCamClearAsk,
    AddCamTestFailedTitle,
    AddCamTestFailedHint,
    AddCamBrandEzviz,
    AddCamBrandImou,
    AddCamBrandGeneric,
    AddCamScanTipsHeading,
    AddCamScanTipNetwork,
    AddCamScanTipPower,
    AddCamScanTipOnvif,
    AddCamScanTipVpn,
    AddCamUseForAll,
    AddCamPasswordSavedFor,
    // --- lane 2: playback ---
    PlaybackZoomReset,
    PlaybackZoomHint,
    PlaybackPickDay,
    PlaybackMonthPrev,
    PlaybackMonthNext,
    PlaybackDayHasRecordings,
    PlaybackCalendarNote,
    // --- lane 2: detection, talk and map ---
    TalkToggleIdle,
    TalkToggleHeld,
    TalkToggleOn,
    AreaDiscardAsk,
    AreaDiscard,
    AreaKeepEditing,
    MapHelpLine,
    MapHelpKeys,

    // --- lane 3 ---
    SettingsDirOnSystemDrive,
    UpdateDownloadingButton,
    UpdateRestartingButton,
    PadResetConfirm,
    PadResetYes,
    PadSwapNote,
    BridgesSignOutQuestion,
    SettingsThemeHintSystem,
    SettingsStatusError,
    SettingsStatusWarning,
    SettingsStartMinimizedNeedsRun,
    SyncCloudSwitchTitle,
    SyncCloudSwitchHint,
    SyncNeedsKeyRecovery,
    SyncNeedsKeyApproval,
    SyncNeedsKeyCheck,
    SyncDenyAsk,
    SyncDevicesRemoveNote,
    SyncRecoverySaveFile,
    SyncRecoverySaveFileHint,
    SyncRecoveryFileSaved,
    SyncRecoveryFileFailed,
    McpHttpErrorWord,
    McpHttpRestart,
    McpHttpRestartHint,
    SettingsNotificationsDndStart,
    SettingsNotificationsDndEnd,
    SettingsNotificationsHour,
    SettingsNotificationsMinute,
    SettingsNotificationsOffReason,
    McpAssistantsTitle,
    McpAssistantsIntro,
    McpCopySetupClaudeDesktop,
    McpCopySetupVsCode,
    McpSetupCopied,
    BridgesInstall,
    SettingsVideo,
    SettingsVideoPerformance,
    SettingsVideoSound,
    SettingsMcpControlAsk,
    SettingsMcpControlAskYes,
    NotificationsEmptyHint,
    NotificationsEmptyFiltered,
    SettingsSearchHint,
    SettingsSearchResults,
    SettingsSearchNone,
    // --- lane mapp0a ---
    StoryTitle,
    StoryEmpty,
    StoryRamNote,
    StoryPerson,
    StoryVehicle,
    StoryAnimal,
    StoryLeft,
    StoryLearning,
    StoryExpectedAt,
    StoryExpected,
    StoryOverdueAt,
    StoryOverdue,
    StoryArrivedAt,
    StoryArrived,
    StoryMoved,
    StorySlow,
    StoryAtCamera,
    StoryBlindSpot,
    StoryBetween,
    StoryLeftSite,
    StoryIndoors,
    StoryStill,
    StoryLikely,
    StoryPossible,
    StoryCameras,
    StoryNotLinked,
    StoryLinked,
    StoryLinkA11y,
    // --- lane 1 ---
    // lane 1: shell
    ShellSearchClear,
    ShellAlertsOn,
    ShellAlertsOff,
    ShellAlertsTip,
    ShellRowRename,
    ShellRowEdit,
    ShellRowRemove,
    ShellRenameLabel,
    ShellRemoveAsk,
    ShellRemoveConfirm,
    ShellHeaderMore,
    // lane 1: grid
    GridSlotEmpty,
    GridCameraRemoved,
    GridUndo,
    EmptyTip1Title,
    EmptyTip1Detail,
    EmptyTip2Title,
    EmptyTip2Detail,
    EmptyTip3Title,
    EmptyTip3Detail,
    // lane 1: tile
    TileMoreActions,
    TileHowToFix,
    // lane 1: keys
    ActShowShortcuts,
    ShortcutSheetTitle,
    ShortcutSheetClose,
    ShortcutSheetHint,
    ShortcutSheetSingleOff,
    ShortcutSingleKeys,
    ShortcutSingleKeysHint,
    TrayAlertsOn,
    TrayAlertsOff,
    TraySnapshotAll,
    TraySnapshotsSaved,
    TrayOpenSettings,
    TrayStatusNone,
    TrayStatusOne,
    TrayStatusMany,
    // lane 1: motion
    FsPtz,
    SettingsReduceMotion,
    SettingsReduceMotionHint,
    // --- lane mapp0b ---
    SettingsStoryTrackingHint,
    SmTitle,
    SmTabsA11y,
    SmEmptyTitle,
    SmEmptyBody,
    SmEmptyHint,
    SmNoCameras,
    SmBuild,
    SmRebuild,
    SmBuildingTitle,
    SmCapturing,
    SmFinding,
    SmPlacing,
    SmFailed,
    SmConfidence,
    SmRough,
    SmFair,
    SmGood,
    SmRange,
    SmSetByYou,
    SmHeightLine,
    SmHeadingLine,
    SmScaleLine,
    SmCanvasA11y,
    SmCameraLabel,
    SmBlindSpot,
    SmBlindSpotN,
    SmBlindDesc,
    SmBlindSpots,
    SmNoBlindSpots,
    SmBlindNameHint,
    SmBlindNameA11y,
    SmQuestionHeight,
    SmQuestionDistance,
    SmQuestionHeading,
    SmYes,
    SmItsValue,
    SmValueA11y,
    SmSetValue,
    SmEdit,
    SmEditHint,
    SmHeightField,
    SmHeadingField,
    SmLooksRight,
    SmHeadingStillAlt,
    SmHeadingNoStill,
    SmHeadingArrowA11y,
    SmHeadingArrowHint,
    SmCompassN,
    SmCompassNE,
    SmCompassE,
    SmCompassSE,
    SmCompassS,
    SmCompassSW,
    SmCompassW,
    SmCompassNW,
    SmDistanceTo,
    SmDistanceField,
    SmReadOnly,
    SmUnlinked,
    SmUnreadable,
    SmStoriesTitle,
    SmResultPlaced,
    SmResultPlacedOne,
    SmResultNight,
    SmResultNoPicture,
    SmResultNoGround,
    SmOpenOnce,
    SmRetryDaylight,
    SmRetryWaiting,
}

/// Looks up `key` in a specific language.
pub fn tr(lang: Lang, key: Key) -> &'static str {
    match lang {
        Lang::Vi => vi::lookup(key),
        Lang::En => en::lookup(key),
    }
}

/// Looks up `key` in the active language.
pub fn t(key: Key) -> &'static str {
    tr(current(), key)
}

fn fmt1(lang: Lang, key: Key, k1: &str, v1: &str) -> String {
    tr(lang, key).replace(k1, v1)
}

fn fmt2(lang: Lang, key: Key, k1: &str, v1: &str, k2: &str, v2: &str) -> String {
    tr(lang, key).replace(k1, v1).replace(k2, v2)
}

pub fn areas_camera_count(n: usize) -> String {
    match n {
        0 => t(Key::AreasCameraCountZero).to_owned(),
        1 => t(Key::AreasCameraCountOne).to_owned(),
        _ => fmt1(current(), Key::AreasCameraCountMany, "{n}", &n.to_string()),
    }
}

pub fn areas_accept_a11y(name: &str) -> String {
    fmt1(current(), Key::AreasAcceptA11y, "{name}", name)
}

pub fn areas_ignore_a11y(name: &str) -> String {
    fmt1(current(), Key::AreasIgnoreA11y, "{name}", name)
}

pub fn areas_assign_a11y(name: &str) -> String {
    fmt1(current(), Key::AreasAssignA11y, "{name}", name)
}

pub fn areas_rename_a11y(name: &str) -> String {
    fmt1(current(), Key::AreasRenameA11y, "{name}", name)
}

pub fn areas_delete_a11y(name: &str) -> String {
    fmt1(current(), Key::AreasDeleteA11y, "{name}", name)
}

pub fn areas_delete_ask(name: &str) -> String {
    fmt1(current(), Key::AreasDeleteAsk, "{name}", name)
}

pub fn areas_assign_title(name: &str) -> String {
    fmt1(current(), Key::AreasAssignTitle, "{name}", name)
}

pub fn areas_assign_add_a11y(camera: &str, area: &str) -> String {
    fmt2(
        current(),
        Key::AreasAssignAddA11y,
        "{camera}",
        camera,
        "{area}",
        area,
    )
}

pub fn areas_assign_move_a11y(camera: &str, area: &str) -> String {
    fmt2(
        current(),
        Key::AreasAssignMoveA11y,
        "{camera}",
        camera,
        "{area}",
        area,
    )
}

pub fn areas_in_other(area: &str) -> String {
    fmt1(current(), Key::AreasInOther, "{area}", area)
}

pub fn areas_move_up_a11y(camera: &str, area: &str) -> String {
    fmt2(
        current(),
        Key::AreasMoveUpA11y,
        "{camera}",
        camera,
        "{area}",
        area,
    )
}

pub fn areas_move_down_a11y(camera: &str, area: &str) -> String {
    fmt2(
        current(),
        Key::AreasMoveDownA11y,
        "{camera}",
        camera,
        "{area}",
        area,
    )
}

pub fn areas_remove_cam_a11y(camera: &str, area: &str) -> String {
    fmt2(
        current(),
        Key::AreasRemoveCamA11y,
        "{camera}",
        camera,
        "{area}",
        area,
    )
}

pub fn areas_suggestion_reason(reason: camdeck_config::areas::SuggestionReason) -> &'static str {
    use camdeck_config::areas::SuggestionReason;
    t(match reason {
        SuggestionReason::LegacyGroup => Key::AreasSuggestReasonGroup,
        SuggestionReason::CameraName => Key::AreasSuggestReasonName,
        SuggestionReason::LocalNetwork => Key::AreasSuggestReasonNetwork,
        SuggestionReason::SharedAccount => Key::AreasSuggestReasonAccount,
    })
}

pub fn map_area_count(n: usize) -> String {
    if n == 1 {
        t(Key::MapAreaCountOne).to_owned()
    } else {
        fmt1(current(), Key::MapAreaCountMany, "{n}", &n.to_string())
    }
}

pub fn map_summary(areas: usize, cameras: usize) -> String {
    fmt2(
        current(),
        Key::MapSummary,
        "{areas}",
        &map_area_count(areas),
        "{cameras}",
        &areas_camera_count(cameras),
    )
}

pub fn map_area_a11y(name: &str, count: usize) -> String {
    fmt2(
        current(),
        Key::MapAreaA11y,
        "{name}",
        name,
        "{count}",
        &areas_camera_count(count),
    )
}

pub fn map_resize_a11y(name: &str) -> String {
    fmt1(current(), Key::MapResizeA11y, "{name}", name)
}

pub fn map_camera_a11y(camera: &str, state: &str, area: Option<&str>) -> String {
    match area {
        Some(a) => tr(current(), Key::MapCameraInAreaA11y)
            .replace("{camera}", camera)
            .replace("{state}", state)
            .replace("{area}", a),
        None => fmt2(
            current(),
            Key::MapCameraUnassignedA11y,
            "{camera}",
            camera,
            "{state}",
            state,
        ),
    }
}

pub fn map_drop_in_area(area: &str) -> String {
    fmt1(current(), Key::MapDropInArea, "{area}", area)
}

pub fn map_status_moved_cam(camera: &str, area: Option<&str>) -> String {
    match area {
        Some(a) => fmt2(
            current(),
            Key::MapStatusMovedCamIn,
            "{camera}",
            camera,
            "{area}",
            a,
        ),
        None => fmt1(current(), Key::MapStatusMovedCamOut, "{camera}", camera),
    }
}

pub fn map_status_moved_area(area: &str) -> String {
    fmt1(current(), Key::MapStatusMovedArea, "{area}", area)
}

pub fn map_status_resized_area(area: &str) -> String {
    fmt1(current(), Key::MapStatusResizedArea, "{area}", area)
}

pub fn map_status_renamed_area(area: &str) -> String {
    fmt1(current(), Key::MapStatusRenamedArea, "{area}", area)
}

/// The text shown over a tile. Empty while the video plays.
pub fn tile_text_in(lang: Lang, view: &TileView) -> &'static str {
    match view.hint {
        Some(Hint::EncryptionKey) => return tr(lang, Key::TileHintEncryptionKey),
        Some(Hint::ImageEncryption) => return tr(lang, Key::TileHintImageEncryption),
        Some(Hint::FfmpegMissing) => return tr(lang, Key::TileHintFfmpegMissing),
        Some(Hint::EnterPassword) => return tr(lang, Key::TileHintEnterPassword),
        Some(Hint::SecretStoreUnavailable) => return tr(lang, Key::TileHintSecretStoreUnavailable),
        Some(Hint::ProviderUnavailable) => return tr(lang, Key::TileHintProviderUnavailable),
        Some(Hint::LiveNotSupported) => return tr(lang, Key::TileHintLiveNotSupported),
        Some(Hint::DeviceOffline) => return tr(lang, Key::TileReasonOffline),
        // A failure reason only speaks while the tile is still trying to connect.
        Some(Hint::Retrying(r)) if trying(view.state) => return reason_in(lang, r),
        Some(Hint::Unreachable(_)) if view.state == StateKind::Reconnecting => {
            return tr(lang, Key::TileCantConnect);
        }
        Some(Hint::Unreachable(r)) if trying(view.state) => return reason_in(lang, r),
        // A camera that is still waking up is shown as connecting, not as a failure.
        Some(Hint::Waking) if trying(view.state) => return tr(lang, Key::TileWaking),
        Some(Hint::Retrying(_) | Hint::Unreachable(_) | Hint::Waking) | None => {}
    }
    match view.state {
        StateKind::Opening => tr(lang, Key::TileStateOpening),
        StateKind::Live | StateKind::Refreshing => "",
        StateKind::Reconnecting | StateKind::DeviceLost => tr(lang, Key::TileStateReconnecting),
        StateKind::AuthFailed => tr(lang, Key::TileHintEnterPassword),
        StateKind::SecretStoreUnavailable => tr(lang, Key::TileHintSecretStoreUnavailable),
        StateKind::ProviderUnavailable => tr(lang, Key::TileHintProviderUnavailable),
        StateKind::Paused => tr(lang, Key::TileStatePaused),
        StateKind::DeviceOffline => tr(lang, Key::TileReasonOffline),
        StateKind::Closed => tr(lang, Key::TileStateClosed),
    }
}

fn trying(state: StateKind) -> bool {
    matches!(state, StateKind::Opening | StateKind::Reconnecting)
}

/// Why the last connection attempt failed, in a few words.
pub fn reason_in(lang: Lang, r: Reason) -> &'static str {
    match r {
        Reason::Offline => tr(lang, Key::TileReasonOffline),
        Reason::Cloud => tr(lang, Key::TileReasonCloud),
        Reason::Stream => tr(lang, Key::TileReasonStream),
        Reason::Kicked => tr(lang, Key::TileReasonKicked),
    }
}

pub fn reason(r: Reason) -> &'static str {
    reason_in(current(), r)
}

pub fn tile_text(view: &TileView) -> &'static str {
    tile_text_in(current(), view)
}

/// A short name of an error kind; carries no error details, so no secrets.
pub fn error_kind_in(lang: Lang, e: &Error) -> &'static str {
    let key = match e {
        Error::NotSupported { .. } => Key::ErrNotSupported,
        Error::Auth { .. } => Key::ErrAuth,
        Error::Offline { .. } => Key::ErrOffline,
        Error::Timeout => Key::ErrTimeout,
        Error::RateLimited { .. } => Key::ErrRateLimited,
        Error::Vendor { .. } => Key::ErrVendor,
        Error::Incompatible { .. } => Key::ErrIncompatible,
        Error::Protocol(_) => Key::ErrProtocol,
        Error::SecretStoreUnavailable(_) => Key::ErrSecretStoreUnavailable,
        Error::Media(_) => Key::ErrMedia,
        Error::Io(_) => Key::ErrIo,
        Error::Internal(_) => Key::ErrInternal,
    };
    tr(lang, key)
}

pub fn error_kind(e: &Error) -> &'static str {
    error_kind_in(current(), e)
}

/// "3 of 396 cells marked" in the detection area editor.
pub fn area_cells_in(lang: Lang, on: usize, total: usize) -> String {
    fmt2(
        lang,
        Key::AreaCells,
        "{on}",
        &on.to_string(),
        "{total}",
        &total.to_string(),
    )
}

pub fn area_cells(on: usize, total: usize) -> String {
    area_cells_in(current(), on, total)
}

/// What a screen reader says for the detection area picture: its name, how many cells are marked
/// and which cell the keyboard cursor is on (`row` and `col` count from 1).
pub fn area_grid_label_in(lang: Lang, row: u8, col: u8, on: usize, total: usize) -> String {
    let cell = fmt2(
        lang,
        Key::AreaGridCell,
        "{row}",
        &row.to_string(),
        "{col}",
        &col.to_string(),
    );
    format!(
        "{}. {}. {}",
        tr(lang, Key::AreaGridName),
        area_cells_in(lang, on, total),
        cell
    )
}

pub fn area_grid_label(row: u8, col: u8, on: usize, total: usize) -> String {
    area_grid_label_in(current(), row, col, on, total)
}

/// The tile badge for a camera the `Cameras at once` limit left out.
pub fn detect_tile_limit_in(lang: Lang, limit: usize) -> String {
    fmt1(lang, Key::DetectTileLimit, "{n}", &limit.to_string())
}

pub fn detect_tile_limit(limit: usize) -> String {
    detect_tile_limit_in(current(), limit)
}

/// The Settings note when more cameras use detection than the limit allows.
pub fn detect_limit_note_in(lang: Lang, on: usize, limit: usize) -> String {
    fmt2(
        lang,
        Key::DetectLimitNote,
        "{on}",
        &on.to_string(),
        "{n}",
        &limit.to_string(),
    )
}

pub fn detect_limit_note(on: usize, limit: usize) -> String {
    detect_limit_note_in(current(), on, limit)
}

/// What went wrong with a detection area call: the reason the bridge could not read the
/// camera's area (an `area:<issue>` vendor code, bridge protocol §8.1) or else the error
/// kind; never the error details.
fn area_error_in(lang: Lang, e: &Error) -> &'static str {
    let issue = match e {
        Error::Vendor { code, .. } => AreaReadIssue::from_vendor_code(code),
        _ => None,
    };
    match issue {
        Some(AreaReadIssue::NoGrid) => tr(lang, Key::AreaIssueNoGrid),
        Some(AreaReadIssue::GridSize) => tr(lang, Key::AreaIssueGridSize),
        Some(AreaReadIssue::NotMasks) => tr(lang, Key::AreaIssueNotMasks),
        Some(AreaReadIssue::MaskCount) => tr(lang, Key::AreaIssueMaskCount),
        Some(AreaReadIssue::MaskTooWide) => tr(lang, Key::AreaIssueMaskTooWide),
        None => error_kind_in(lang, e),
    }
}

/// Why the detection area could not be read.
pub fn area_read_failed_in(lang: Lang, e: &Error) -> String {
    fmt1(lang, Key::AreaReadFailed, "{error}", area_error_in(lang, e))
}

pub fn area_read_failed(e: &Error) -> String {
    area_read_failed_in(current(), e)
}

/// Why the detection area could not be saved (a save reads the area first).
pub fn area_save_failed_in(lang: Lang, e: &Error) -> String {
    fmt1(lang, Key::AreaSaveFailed, "{error}", area_error_in(lang, e))
}

pub fn area_save_failed(e: &Error) -> String {
    area_save_failed_in(current(), e)
}

pub fn snapshot_saved(path: &Path) -> String {
    fmt1(
        current(),
        Key::SnapshotSaved,
        "{path}",
        &path.display().to_string(),
    )
}

pub fn snapshot_failed(e: &Error) -> String {
    let lang = current();
    fmt1(lang, Key::SnapshotFailed, "{error}", error_kind_in(lang, e))
}

pub fn recording_saved(path: &Path) -> String {
    fmt1(
        current(),
        Key::RecordingSaved,
        "{path}",
        &path.display().to_string(),
    )
}

pub fn recording_failed(e: camdeck_media::recorder::RecordError) -> String {
    match e {
        camdeck_media::recorder::RecordError::DiskFull => t(Key::RecordingDiskFull).to_owned(),
        camdeck_media::recorder::RecordError::Io => t(Key::RecordingIoFailed).to_owned(),
    }
}

pub fn settings_save_failed() -> &'static str {
    t(Key::SettingsSaveFailed)
}

pub fn layout_save_failed() -> &'static str {
    t(Key::LayoutSaveFailed)
}

pub fn bridge_not_running(id: &str) -> String {
    fmt1(current(), Key::BridgeNotRunning, "{id}", id)
}

pub fn bridge_not_installed(id: &str) -> String {
    fmt1(current(), Key::BridgeNotInstalled, "{id}", id)
}

pub fn login_expired() -> &'static str {
    t(Key::LoginExpired)
}

pub fn login_check_fields() -> &'static str {
    t(Key::LoginCheckFields)
}

pub fn login_done(id: &str) -> String {
    fmt1(current(), Key::LoginDone, "{id}", id)
}

pub fn login_failed(id: &str, e: &Error) -> String {
    let lang = current();
    fmt2(
        lang,
        Key::LoginFailed,
        "{id}",
        id,
        "{error}",
        error_kind_in(lang, e),
    )
}

pub fn login_retry(id: &str, e: &Error) -> String {
    let lang = current();
    fmt2(
        lang,
        Key::LoginRetry,
        "{id}",
        id,
        "{error}",
        error_kind_in(lang, e),
    )
}

pub fn captcha_refresh() -> &'static str {
    t(Key::CaptchaRefresh)
}

pub fn captcha_unreadable() -> &'static str {
    t(Key::CaptchaUnreadable)
}

pub fn event_kind_label(kind: &camdeck_core::caps::EventKind) -> &'static str {
    use camdeck_core::caps::EventKind as K;
    match kind {
        K::Motion => t(Key::EventKindMotion),
        K::Person => t(Key::EventKindPerson),
        K::Vehicle => t(Key::EventKindVehicle),
        K::Pet => t(Key::EventKindPet),
        K::Face => t(Key::EventKindFace),
        K::LineCrossing => t(Key::EventKindLineCrossing),
        K::Intrusion => t(Key::EventKindIntrusion),
        K::Pir => t(Key::EventKindPir),
        K::Sound => t(Key::EventKindSound),
        K::BabyCry => t(Key::EventKindBabyCry),
        K::Doorbell => t(Key::EventKindDoorbell),
        K::Tamper => t(Key::EventKindTamper),
        K::SceneChange => t(Key::EventKindSceneChange),
        K::VideoLoss => t(Key::EventKindVideoLoss),
        K::DoorContact => t(Key::EventKindDoorContact),
        K::Emergency => t(Key::EventKindEmergency),
        K::Smoke => t(Key::EventKindSmoke),
        K::Gas => t(Key::EventKindGas),
        K::WaterLeak => t(Key::EventKindWaterLeak),
        K::LowBattery => t(Key::EventKindLowBattery),
        K::Storage => t(Key::EventKindStorage),
        K::Offline => t(Key::EventKindOffline),
        K::Online => t(Key::EventKindOnline),
        K::Privacy => t(Key::EventKindPrivacy),
        K::Defence => t(Key::EventKindDefence),
        K::Other(s) if s.as_ref() == crate::preset_schedule::EVENT_KIND => {
            t(Key::PresetScheduleTitle)
        }
        K::Other(s) if s.as_ref() == crate::area_sync::EVENT_KIND => t(Key::AreaPresetSyncTitle),
        K::Other(_) => t(Key::EventKindOther),
    }
}

/// One line that says when an event kind fires, for the notification settings.
pub fn event_kind_desc(kind: &camdeck_core::caps::EventKind) -> &'static str {
    use camdeck_core::caps::EventKind as K;
    t(match kind {
        K::Motion => Key::EventDescMotion,
        K::Person => Key::EventDescPerson,
        K::Vehicle => Key::EventDescVehicle,
        K::Pet => Key::EventDescPet,
        K::Face => Key::EventDescFace,
        K::LineCrossing => Key::EventDescLineCrossing,
        K::Intrusion => Key::EventDescIntrusion,
        K::Pir => Key::EventDescPir,
        K::Sound => Key::EventDescSound,
        K::BabyCry => Key::EventDescBabyCry,
        K::Doorbell => Key::EventDescDoorbell,
        K::Tamper => Key::EventDescTamper,
        K::SceneChange => Key::EventDescSceneChange,
        K::VideoLoss => Key::EventDescVideoLoss,
        K::DoorContact => Key::EventDescDoorContact,
        K::Emergency => Key::EventDescEmergency,
        K::Smoke => Key::EventDescSmoke,
        K::Gas => Key::EventDescGas,
        K::WaterLeak => Key::EventDescWaterLeak,
        K::LowBattery => Key::EventDescLowBattery,
        K::Storage => Key::EventDescStorage,
        K::Offline => Key::EventDescOffline,
        K::Online => Key::EventDescOnline,
        K::Privacy => Key::EventDescPrivacy,
        K::Defence => Key::EventDescDefence,
        K::Other(_) => Key::EventDescOther,
    })
}

/// The tooltip for an alarm kind the app does not know: the vendor's raw code.
pub fn event_kind_raw_code(code: &str) -> String {
    fmt1(current(), Key::EventKindRawCode, "{code}", code)
}

pub fn format_relative_time(then: std::time::SystemTime) -> String {
    let now = std::time::SystemTime::now();
    let elapsed = match now.duration_since(then) {
        Ok(d) => d.as_secs(),
        Err(_) => 0,
    };
    if elapsed < 60 {
        t(Key::TimeJustNow).to_owned()
    } else if elapsed < 3600 {
        let mins = elapsed / 60;
        fmt1(current(), Key::TimeMinutesAgo, "{n}", &mins.to_string())
    } else if elapsed < 86400 {
        let hours = elapsed / 3600;
        fmt1(current(), Key::TimeHoursAgo, "{n}", &hours.to_string())
    } else if elapsed < 172800 {
        t(Key::TimeYesterday).to_owned()
    } else {
        let days = elapsed / 86400;
        fmt1(current(), Key::TimeDaysAgo, "{n}", &days.to_string())
    }
}

pub fn captcha_alt() -> &'static str {
    t(Key::CaptchaAlt)
}

pub fn account_action_failed(e: &Error) -> String {
    let lang = current();
    fmt1(
        lang,
        Key::AccountActionFailed,
        "{error}",
        error_kind_in(lang, e),
    )
}

pub fn cloud_online(online: bool) -> &'static str {
    if online {
        t(Key::CloudOnline)
    } else {
        t(Key::CloudOffline)
    }
}

pub fn cloud_has_ptz() -> &'static str {
    t(Key::CloudHasPtz)
}

pub fn cloud_add() -> &'static str {
    t(Key::CloudAdd)
}

pub fn cloud_add_tooltip() -> &'static str {
    t(Key::CloudAddTooltip)
}

pub fn cloud_in_grid() -> &'static str {
    t(Key::CloudInGrid)
}

pub fn cloud_matches_lan(lan_name: &str) -> String {
    fmt1(current(), Key::CloudMatchesLan, "{name}", lan_name)
}

pub fn cloud_matches_lan_tooltip() -> &'static str {
    t(Key::CloudMatchesLanTooltip)
}

/// The tile hint when PTZ goes to the cloud twin; `brand` is the bridge's display name.
pub fn ptz_via_cloud(brand: &str) -> String {
    fmt1(current(), Key::PtzViaCloud, "{brand}", brand)
}

pub fn ptz_probe_failed() -> &'static str {
    t(Key::PtzProbeFailed)
}

pub fn tile_password_hint() -> &'static str {
    t(Key::TilePasswordHint)
}

pub fn tile_submit() -> &'static str {
    t(Key::TileSubmit)
}

pub fn image_encryption_detail() -> &'static str {
    t(Key::ImageEncryptionDetail)
}

pub fn encryption_key_detail() -> &'static str {
    t(Key::EncryptionKeyDetail)
}

pub fn enter_verification_code() -> &'static str {
    t(Key::EnterVerificationCode)
}

pub fn verify_code_title() -> &'static str {
    t(Key::VerifyCodeTitle)
}

pub fn verify_code_detail() -> &'static str {
    t(Key::VerifyCodeDetail)
}

pub fn verify_code_tooltip() -> &'static str {
    t(Key::VerifyCodeTooltip)
}

pub fn verify_code_hint() -> &'static str {
    t(Key::VerifyCodeHint)
}

pub fn verify_code_submit() -> &'static str {
    t(Key::Save)
}

pub fn cancel() -> &'static str {
    t(Key::Cancel)
}

pub fn retry() -> &'static str {
    t(Key::Retry)
}

pub fn retry_now() -> &'static str {
    t(Key::RetryNow)
}

/// The countdown on a failed tile before it tries again by itself (ADR-0035).
pub fn tile_retrying_in(secs: u64) -> String {
    fmt1(current(), Key::TileRetryingIn, "{secs}", &secs.to_string())
}

pub fn verify_code_saved() -> &'static str {
    t(Key::VerifyCodeSaved)
}

pub fn verify_code_ephemeral() -> &'static str {
    t(Key::VerifyCodeEphemeral)
}

pub fn auth_failed_detail() -> &'static str {
    t(Key::AuthFailedDetail)
}

pub fn secret_store_detail() -> &'static str {
    t(Key::SecretStoreDetail)
}

pub fn provider_detail() -> &'static str {
    t(Key::ProviderDetail)
}

pub fn live_not_supported_detail() -> &'static str {
    t(Key::LiveNotSupportedDetail)
}

pub fn ffmpeg_missing_detail() -> &'static str {
    t(Key::FfmpegMissingDetail)
}

pub fn offline_detail() -> &'static str {
    t(Key::OfflineDetail)
}

pub fn waiting_for_picture() -> &'static str {
    t(Key::WaitingForPicture)
}

pub fn open_bridges() -> &'static str {
    t(Key::OpenBridges)
}

pub fn add_lan_camera() -> &'static str {
    t(Key::AddLanCamera)
}

pub fn assign_camera() -> &'static str {
    t(Key::AssignCamera)
}

pub fn add_camera() -> &'static str {
    t(Key::AddCamera)
}

pub fn import_dialog_title() -> &'static str {
    t(Key::ImportDialogTitle)
}

pub fn accounts_and_bridges() -> &'static str {
    t(Key::AccountsAndBridges)
}

pub fn settings() -> &'static str {
    t(Key::Settings)
}

pub fn about_version(version: &str) -> String {
    fmt1(current(), Key::AboutVersion, "{version}", version)
}

pub fn update_available(version: &str) -> String {
    fmt1(current(), Key::UpdateAvailable, "{version}", version)
}

pub fn update_downloading(version: &str) -> String {
    fmt1(current(), Key::UpdateDownloading, "{version}", version)
}

pub fn update_banner(version: &str) -> String {
    fmt1(current(), Key::UpdateBanner, "{version}", version)
}

/// "Peeper <version> is ready to install" (the banner and the toast).
pub fn update_ready(version: &str) -> String {
    fmt1(current(), Key::UpdateReady, "{version}", version)
}

/// "You are on <current>. Installer <size> MB." under the update dialog's title.
pub fn update_subtitle(running: &str, size: u64) -> String {
    fmt2(
        current(),
        Key::UpdateSubtitle,
        "{current}",
        running,
        "{size}",
        &megabytes(size),
    )
}

/// Whole megabytes, with one decimal below 10 MB so a small file does not read "0".
fn megabytes(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb < 10.0 {
        format!("{mb:.1}")
    } else {
        format!("{mb:.0}")
    }
}

/// "<done> of <total> MB" for the download progress.
pub fn update_progress(done: u64, total: u64) -> String {
    let mb = |b: u64| format!("{:.1}", b as f64 / (1024.0 * 1024.0));
    fmt2(
        current(),
        Key::UpdateProgress,
        "{done}",
        &mb(done),
        "{total}",
        &mb(total),
    )
}

/// The banner for what the update helper reported from the last install. `running` is the
/// running version: a report of an install to it means the update worked.
pub fn update_installed(
    report: &crate::update::InstallReport,
    running: crate::update::Version,
) -> (crate::state::BannerKind, String) {
    use crate::state::BannerKind;
    use crate::update::InstallResult as R;
    let log = report.log.display().to_string();
    let version = report.version.to_string();
    match report.result {
        R::Installed if report.version == running => (
            BannerKind::Success,
            fmt1(current(), Key::UpdateInstalled, "{version}", &version),
        ),
        // msiexec said yes but the old version still runs: treat it as a failure.
        R::Installed => (
            BannerKind::Error,
            fmt2(
                current(),
                Key::UpdateInstallFailed,
                "{code}",
                "0",
                "{log}",
                &log,
            ),
        ),
        R::Failed(code) => (
            BannerKind::Error,
            fmt2(
                current(),
                Key::UpdateInstallFailed,
                "{code}",
                &code.to_string(),
                "{log}",
                &log,
            ),
        ),
        R::NotStarted => (
            BannerKind::Error,
            fmt1(current(), Key::UpdateInstallNotStarted, "{log}", &log),
        ),
        R::StillRunning => (
            BannerKind::Warning,
            t(Key::UpdateInstallStillRunning).to_owned(),
        ),
        // Files in use may be replaced only at the restart, so the old version may still run.
        R::RestartNeeded => (
            BannerKind::Warning,
            fmt1(
                current(),
                Key::UpdateInstalledRestart,
                "{version}",
                &version,
            ),
        ),
        R::FolderBusy => (
            BannerKind::Warning,
            t(Key::UpdateInstallFolderBusy).to_owned(),
        ),
        R::Unverified => (
            BannerKind::Error,
            fmt1(current(), Key::UpdateInstallUnverified, "{log}", &log),
        ),
    }
}

/// Why an update check or download failed, in the active language.
pub fn update_failed(e: &crate::update::UpdateError) -> String {
    use crate::update::UpdateError as E;
    let reason = match e {
        E::Offline => t(Key::UpdateErrOffline).to_owned(),
        E::Tls => t(Key::UpdateErrTls).to_owned(),
        E::RateLimited => t(Key::UpdateErrRateLimited).to_owned(),
        E::Http(code) => fmt1(current(), Key::UpdateErrHttp, "{code}", &code.to_string()),
        E::Malformed => t(Key::UpdateErrMalformed).to_owned(),
        E::MissingAssets => t(Key::UpdateErrMissingAssets).to_owned(),
        E::Untrusted => t(Key::UpdateErrUntrusted).to_owned(),
        E::SizeMismatch => t(Key::UpdateErrSize).to_owned(),
        E::HashMismatch => t(Key::UpdateErrHash).to_owned(),
        E::WrongPackage => t(Key::UpdateErrWrongPackage).to_owned(),
        E::MissingSignature => t(Key::UpdateErrMissingSignature).to_owned(),
        E::BadSignature => t(Key::UpdateErrBadSignature).to_owned(),
        E::NoReleaseKey => t(Key::UpdateErrNoReleaseKey).to_owned(),
        E::Io(detail) => fmt1(current(), Key::UpdateErrIo, "{detail}", detail),
    };
    fmt1(current(), Key::UpdateFailed, "{reason}", &reason)
}

pub fn snapshot() -> &'static str {
    t(Key::Snapshot)
}

pub fn snapshot_needs_live() -> &'static str {
    t(Key::SnapshotNeedsLive)
}

pub fn page_of(page: usize, pages: usize) -> String {
    fmt2(
        current(),
        Key::PageOf,
        "{page}",
        &page.to_string(),
        "{pages}",
        &pages.to_string(),
    )
}

pub fn not_in_grid() -> &'static str {
    t(Key::NotInGrid)
}

pub fn snapshot_select_tile() -> &'static str {
    t(Key::SnapshotSelectTile)
}

pub fn record() -> &'static str {
    t(Key::Record)
}

pub fn record_stop() -> &'static str {
    t(Key::RecordStop)
}

pub fn record_needs_live() -> &'static str {
    t(Key::RecordNeedsLive)
}

pub fn record_select_tile() -> &'static str {
    t(Key::RecordSelectTile)
}

/// The screen reader name of a camera group header in the list: its name, how many cameras it
/// holds and whether it is open.
pub fn list_group_a11y(name: &str, count: usize, open: bool) -> String {
    list_group_a11y_in(current(), name, count, open)
}

/// [`list_group_a11y`] in a specific language; one camera reads in the singular.
pub fn list_group_a11y_in(lang: Lang, name: &str, count: usize, open: bool) -> String {
    let state = tr(
        lang,
        if open {
            Key::ListGroupOpen
        } else {
            Key::ListGroupClosed
        },
    );
    let key = if count == 1 {
        Key::ListGroupA11yOne
    } else {
        Key::ListGroupA11y
    };
    tr(lang, key)
        .replace("{name}", name)
        .replace("{n}", &count.to_string())
        .replace("{state}", state)
}

/// "{n} cameras" under a bridge in the sidebar; one camera reads in the singular.
pub fn side_bridge_cameras(n: usize) -> String {
    side_bridge_cameras_in(current(), n)
}

/// [`side_bridge_cameras`] in a specific language.
pub fn side_bridge_cameras_in(lang: Lang, n: usize) -> String {
    if n == 1 {
        tr(lang, Key::SideBridgeCamerasOne).to_owned()
    } else {
        fmt1(lang, Key::SideBridgeCameras, "{n}", &n.to_string())
    }
}

/// The folded rail's overflow button: "+3", and its screen reader name and tooltip.
pub fn side_bridges_more(n: usize) -> (String, String) {
    let lang = current();
    let n = n.to_string();
    (
        fmt1(lang, Key::SideBridgesMore, "{n}", &n),
        fmt1(lang, Key::SideBridgesMoreA11y, "{n}", &n),
    )
}

/// The screen reader name and tooltip of a provider in the rail: name, status, cameras, and the
/// unread alerts when there are any.
pub fn side_bridge_a11y(name: &str, status: &str, n: usize, alerts: usize) -> String {
    let lang = current();
    let base = tr(lang, Key::SideBridgesA11y)
        .replace("{name}", name)
        .replace("{status}", status)
        .replace("{cameras}", &side_bridge_cameras_in(lang, n));
    match alerts {
        0 => base,
        1 => format!("{base}, {}", tr(lang, Key::SideBridgeAlertsOne)),
        n => format!(
            "{base}, {}",
            fmt1(lang, Key::SideBridgeAlerts, "{n}", &n.to_string())
        ),
    }
}

/// The confirm row of a provider's Sign out: "Yes, sign out of EZVIZ".
pub fn side_bridge_sign_out_confirm(name: &str) -> String {
    fmt1(current(), Key::SideBridgeSignOutConfirm, "{name}", name)
}

/// The line over a filtered camera list: "Showing EZVIZ".
pub fn side_filter_showing(name: &str) -> String {
    fmt1(current(), Key::SideFilterShowing, "{name}", name)
}

/// "Attempt {n}", the reconnect attempt shown under a connecting or failed tile.
pub fn state_attempt(n: u32) -> String {
    fmt1(current(), Key::StateAttempt, "{n}", &n.to_string())
}

/// Title of the playback header: "Playback · {name}".
pub fn pb_header_title(name: &str) -> String {
    fmt1(current(), Key::PbHeaderTitle, "{name}", name)
}

/// Close button of the playback header, with its shortcut.
pub fn pb_header_close() -> &'static str {
    t(Key::PbHeaderClose)
}

/// Accessible name of the playback source chips.
pub fn pb_source_group() -> &'static str {
    t(Key::PbSourceGroup)
}

/// Source chip: the camera's SD card.
pub fn pb_source_sd() -> &'static str {
    t(Key::PbSourceSd)
}

/// Source chip: cloud recordings.
pub fn pb_source_cloud() -> &'static str {
    t(Key::PbSourceCloud)
}

/// Tooltip on a source chip that has nothing to play.
pub fn pb_source_missing() -> &'static str {
    t(Key::PbSourceMissing)
}

/// Elapsed recording time on a tile: `mm:ss`, or `h:mm:ss` from one hour.
pub fn record_elapsed(d: std::time::Duration) -> String {
    let s = d.as_secs();
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// The name of a copy button that copies the block captioned `what`: "Copy: <what>".
pub fn copy_what(what: &str) -> String {
    fmt1(current(), Key::SettingsMcpCopyWhat, "{what}", what)
}

pub fn record_dir() -> &'static str {
    t(Key::RecordDir)
}

pub fn playback_soon() -> &'static str {
    t(Key::PlaybackSoon)
}

pub fn playback() -> &'static str {
    t(Key::Playback)
}

pub fn playback_select_tile() -> &'static str {
    t(Key::PlaybackSelectTile)
}

pub fn playback_back_to_live() -> &'static str {
    t(Key::PlaybackBackToLive)
}

pub fn playback_sd_badge() -> &'static str {
    t(Key::PlaybackSdBadge)
}

pub fn playback_via_cloud_badge() -> &'static str {
    t(Key::PlaybackViaCloudBadge)
}

pub fn playback_prev_day() -> &'static str {
    t(Key::PlaybackPrevDay)
}

pub fn playback_next_day() -> &'static str {
    t(Key::PlaybackNextDay)
}

pub fn playback_today() -> &'static str {
    t(Key::PlaybackToday)
}

pub fn playback_refresh() -> &'static str {
    t(Key::PlaybackRefresh)
}

pub fn playback_loading() -> &'static str {
    t(Key::PlaybackLoading)
}

pub fn playback_unsupported_title() -> &'static str {
    t(Key::PlaybackUnsupportedTitle)
}

pub fn playback_unsupported_detail() -> &'static str {
    t(Key::PlaybackUnsupportedDetail)
}

/// Tooltip on the disabled SD chip when the camera has no card.
pub fn pb_source_no_card() -> &'static str {
    t(Key::PbSourceNoCard)
}

/// Empty-state title when the camera is known to have no SD card.
pub fn playback_no_card_title() -> &'static str {
    t(Key::PlaybackNoCardTitle)
}

pub fn playback_empty_title() -> &'static str {
    t(Key::PlaybackEmptyTitle)
}

pub fn playback_empty_detail() -> &'static str {
    t(Key::PlaybackEmptyDetail)
}

pub fn playback_failed_title() -> &'static str {
    t(Key::PlaybackFailedTitle)
}

pub fn playback_pick_segment() -> &'static str {
    t(Key::PlaybackPickSegment)
}

pub fn playback_play_latest() -> &'static str {
    t(Key::PlaybackPlayLatest)
}

pub fn playback_snapshot() -> &'static str {
    t(Key::PlaybackSnapshot)
}

pub fn playback_cloud_legend() -> &'static str {
    t(Key::PlaybackCloudLegend)
}

pub fn playback_cloud_not_playable() -> &'static str {
    t(Key::PlaybackCloudNotPlayable)
}

pub fn playback_jump_to_event() -> &'static str {
    t(Key::PlaybackJumpToEvent)
}

pub fn playback_events_loading() -> &'static str {
    t(Key::PlaybackEventsLoading)
}

pub fn playback_legend_recorded() -> &'static str {
    t(Key::PlaybackLegendRecorded)
}

pub fn playback_legend_person() -> &'static str {
    t(Key::PlaybackLegendPerson)
}

pub fn playback_legend_other() -> &'static str {
    t(Key::PlaybackLegendOther)
}

pub fn clip_export() -> &'static str {
    t(Key::ClipExport)
}

pub fn clip_from() -> &'static str {
    t(Key::ClipFrom)
}

pub fn clip_to() -> &'static str {
    t(Key::ClipTo)
}

pub fn clip_folder() -> &'static str {
    t(Key::ClipFolder)
}

pub fn clip_hint() -> &'static str {
    t(Key::ClipHint)
}

pub fn clip_save() -> &'static str {
    t(Key::ClipSave)
}

pub fn clip_open_folder() -> &'static str {
    t(Key::ClipOpenFolder)
}

pub fn clip_failed(f: crate::clip::ClipFailure) -> &'static str {
    use crate::clip::ClipFailure;
    t(match f {
        ClipFailure::NoVideo => Key::ClipNoVideo,
        ClipFailure::DiskFull => Key::ClipDiskFull,
        ClipFailure::Io => Key::ClipIoFailed,
    })
}

pub fn clip_input_error(e: crate::clip::ClipInputError) -> &'static str {
    use crate::clip::ClipInputError;
    use crate::ui::settings::DirRejected;
    t(match e {
        ClipInputError::BadTime => Key::ClipBadTime,
        ClipInputError::Order => Key::ClipOrder,
        ClipInputError::TooLong => Key::ClipTooLong,
        ClipInputError::Folder(DirRejected::NotAbsolute) => Key::DirRejectedNotAbsolute,
    })
}

pub fn clip_saving(fraction: f32) -> String {
    let pct = (fraction.clamp(0.0, 1.0) * 100.0).round() as u32;
    fmt1(current(), Key::ClipSaving, "{percent}", &pct.to_string())
}

pub fn clip_saved(path: &Path) -> String {
    fmt1(
        current(),
        Key::ClipSaved,
        "{path}",
        &path.display().to_string(),
    )
}

pub fn playback_pause() -> &'static str {
    t(Key::PlaybackPause)
}

pub fn playback_resume() -> &'static str {
    t(Key::PlaybackResume)
}

pub fn playback_back_10() -> &'static str {
    t(Key::PlaybackBack10)
}

pub fn playback_forward_10() -> &'static str {
    t(Key::PlaybackForward10)
}

pub fn playback_speed_unsupported() -> &'static str {
    t(Key::PlaybackSpeedUnsupported)
}

pub fn playback_play_selection() -> &'static str {
    t(Key::PlaybackPlaySelection)
}

pub fn playback_clear_selection() -> &'static str {
    t(Key::PlaybackClearSelection)
}

pub fn playback_select_hint() -> &'static str {
    t(Key::PlaybackSelectHint)
}

pub fn playback_paused() -> &'static str {
    t(Key::PlaybackPaused)
}

/// The half-speed chip, with the language's decimal separator.
pub fn playback_speed_half() -> &'static str {
    t(Key::PlaybackSpeedHalf)
}

pub fn playback_speed_group() -> &'static str {
    t(Key::PlaybackSpeedGroup)
}

pub fn playback_segments_count(n: usize) -> String {
    fmt1(
        current(),
        Key::PlaybackSegmentsCount,
        "{count}",
        &n.to_string(),
    )
}

pub fn playback_list_failed(e: &Error) -> String {
    let lang = current();
    fmt1(
        lang,
        Key::PlaybackListFailed,
        "{error}",
        error_kind_in(lang, e),
    )
}

pub fn toggle_sidebar() -> &'static str {
    t(Key::ToggleSidebar)
}

pub fn grid_layout(cells: u8) -> String {
    fmt1(current(), Key::GridLayout, "{cells}", &cells.to_string())
}

pub fn prev_page() -> &'static str {
    t(Key::PrevPage)
}

pub fn next_page() -> &'static str {
    t(Key::NextPage)
}

pub fn fullscreen() -> &'static str {
    t(Key::Fullscreen)
}

pub fn exit_fullscreen() -> &'static str {
    t(Key::ExitFullscreen)
}

/// Empties a grid slot; the camera stays configured.
pub fn remove_from_grid() -> &'static str {
    t(Key::RemoveFromGrid)
}

/// Speaker button of a muted tile.
pub fn audio_unmute() -> &'static str {
    t(Key::AudioUnmute)
}

/// Speaker button of the tile that plays.
pub fn audio_mute() -> &'static str {
    t(Key::AudioMute)
}

/// Speaker button when the sound output could not start.
pub fn audio_failed() -> &'static str {
    t(Key::AudioFailed)
}

/// Push-to-talk button tooltip.
pub fn talk_hold() -> &'static str {
    t(Key::TalkHold)
}

/// Tile pill while the microphone is sent to the camera.
pub fn talking() -> &'static str {
    t(Key::Talking)
}

/// Error toast when push-to-talk fails.
pub fn talk_failed(why: crate::talk::TalkFailure) -> &'static str {
    use crate::talk::TalkFailure as F;
    t(match why {
        F::MicMissing => Key::TalkMicMissing,
        F::MicDenied => Key::TalkMicDenied,
        F::Unsupported => Key::TalkUnsupported,
        F::Auth => Key::TalkAuth,
        F::Protocol => Key::TalkProtocol,
        F::Reset => Key::TalkReset,
        F::Failed => Key::TalkFailed,
    })
}

/// The accessible name of a "Pin to the hover bar" row for `name`. It stays the same when the
/// row is checked, so a screen reader hears the state change, not a new name.
pub fn pin_toggle(name: &str) -> String {
    fmt1(current(), Key::PinAction, "{name}", name)
}

/// The speaker button's tooltip line with the volume, `pct` from 0 to 100.
pub fn audio_volume_at(pct: u32) -> String {
    fmt1(current(), Key::AudioVolumeAt, "{pct}", &pct.to_string())
}

/// Tile overflow menu button.
pub fn tile_more() -> &'static str {
    t(Key::TileMore)
}

/// Short label and tooltip of a quick control.
pub fn quick_control(c: camdeck_core::caps::QuickControl) -> (&'static str, &'static str) {
    use camdeck_core::caps::QuickControl as Q;
    let (label, tip) = match c {
        Q::Privacy => (Key::QuickPrivacy, Key::QuickPrivacyTip),
        Q::Tracking => (Key::QuickTracking, Key::QuickTrackingTip),
        Q::AlarmLight => (Key::QuickAlarmLight, Key::QuickAlarmLightTip),
        Q::ImageFlip => (Key::QuickFlip, Key::QuickFlipTip),
        Q::Siren => (Key::QuickSiren, Key::QuickSirenTip),
        Q::StatusLed => (Key::QuickStatusLed, Key::QuickStatusLedTip),
    };
    (t(label), t(tip))
}

pub fn quick_failed() -> &'static str {
    t(Key::QuickFailed)
}

pub fn detection_group() -> &'static str {
    t(Key::DetectionGroup)
}

pub fn detection_sensitivity() -> &'static str {
    t(Key::DetectionSensitivity)
}

pub fn detection_sensitivity_up() -> &'static str {
    t(Key::DetectionSensitivityUp)
}

pub fn detection_sensitivity_down() -> &'static str {
    t(Key::DetectionSensitivityDown)
}

pub fn detection_human() -> &'static str {
    t(Key::DetectionHuman)
}

pub fn detection_vehicle() -> &'static str {
    t(Key::DetectionVehicle)
}

pub fn night_vision_group() -> &'static str {
    t(Key::NightVisionGroup)
}

pub fn night_vision_mode(mode: camdeck_core::caps::NightVisionMode) -> &'static str {
    use camdeck_core::caps::NightVisionMode as M;
    t(match mode {
        M::Smart => Key::NightVisionSmart,
        M::Color => Key::NightVisionColor,
        M::Ir => Key::NightVisionIr,
        M::Off => Key::NightVisionOff,
    })
}

pub fn defence_mode_label(mode: camdeck_core::caps::DefenceMode) -> &'static str {
    use camdeck_core::caps::DefenceMode as DM;
    t(match mode {
        DM::Home => Key::DefenceModeHome,
        DM::Away => Key::DefenceModeAway,
        DM::Sleep => Key::DefenceModeSleep,
        DM::Off => Key::DefenceModeOff,
    })
}

pub fn defence_mode_current(mode: camdeck_core::caps::DefenceMode) -> String {
    fmt1(
        current(),
        Key::DefenceModeCurrent,
        "{mode}",
        defence_mode_label(mode),
    )
}

pub fn live_quality_title() -> &'static str {
    t(Key::LiveQualityTitle)
}

pub fn live_quality_label(q: camdeck_core::caps::LiveQuality) -> &'static str {
    use camdeck_core::caps::LiveQuality as Q;
    t(match q {
        Q::Auto => Key::LiveQualityAuto,
        Q::Smooth => Key::LiveQualitySmooth,
        Q::High => Key::LiveQualityHigh,
    })
}

pub fn defence_schedule_title() -> &'static str {
    t(Key::DefenceScheduleTitle)
}

pub fn defence_schedule_readonly() -> &'static str {
    t(Key::DefenceScheduleReadOnly)
}

/// "Card {n}", for a storage card without a name.
pub fn storage_card_n(n: u32) -> String {
    fmt1(current(), Key::StorageCardN, "{n}", &n.to_string())
}

/// "{free} free of {total}" with already formatted sizes.
pub fn storage_free(free: &str, total: &str) -> String {
    fmt2(
        current(),
        Key::StorageFree,
        "{free}",
        free,
        "{total}",
        total,
    )
}

pub fn privacy_on() -> &'static str {
    t(Key::PrivacyOn)
}

pub fn siren_confirm() -> &'static str {
    t(Key::SirenConfirm)
}

pub fn siren_start() -> &'static str {
    t(Key::SirenStart)
}

pub fn siren_on() -> &'static str {
    t(Key::SirenOn)
}

pub fn siren_stop() -> &'static str {
    t(Key::SirenStop)
}

pub fn audio_volume() -> &'static str {
    t(Key::AudioVolume)
}

pub fn rail_grid() -> &'static str {
    t(Key::RailGrid)
}

pub fn rail_schedule() -> &'static str {
    t(Key::RailSchedule)
}

pub fn list_search_hint() -> &'static str {
    t(Key::ListSearchHint)
}

pub fn list_no_match() -> &'static str {
    t(Key::ListNoMatch)
}

pub fn list_watching(live: usize, total: usize) -> String {
    fmt2(
        current(),
        Key::ListWatching,
        "{live}",
        &live.to_string(),
        "{total}",
        &total.to_string(),
    )
}

pub fn content_title() -> &'static str {
    t(Key::ContentTitle)
}

pub fn content_grid_summary(n: u8) -> String {
    fmt1(current(), Key::ContentGridSummary, "{n}", &n.to_string())
}

pub fn add_cam_step_of(step: usize) -> String {
    fmt1(current(), Key::AddCamStepOf, "{step}", &step.to_string())
}

pub fn add_cam_found_count(n: usize) -> String {
    fmt1(current(), Key::AddCamFoundCount, "{n}", &n.to_string())
}

pub fn add_cam_manage_existing(n: usize) -> String {
    fmt1(current(), Key::AddCamManageExisting, "{n}", &n.to_string())
}

pub fn settings_current_version(version: &str) -> String {
    fmt1(current(), Key::SettingsCurrentVersion, "{version}", version)
}

pub fn sync_signed_in_as(email: &str) -> String {
    fmt1(current(), Key::SyncSignedInAs, "{email}", email)
}

pub fn sync_preview_counts(cameras: usize, accounts: usize, preferences: usize) -> String {
    tr(current(), Key::SyncPreviewCounts)
        .replace("{cameras}", &cameras.to_string())
        .replace("{accounts}", &accounts.to_string())
        .replace("{preferences}", &preferences.to_string())
}

/// "Last synced {time}", with `time` already relative ("5 minutes ago").
pub fn sync_last_synced(time: &str) -> String {
    fmt1(current(), Key::SyncLastSynced, "{time}", time)
}

/// How many edits made on two devices at once were settled by keeping the newest.
pub fn sync_conflict_notice(n: usize) -> String {
    fmt1(current(), Key::SyncConflictNotice, "{n}", &n.to_string())
}

/// How many synced items this PC could not read or send.
pub fn sync_skipped_notice(n: usize) -> String {
    fmt1(current(), Key::SyncSkippedNotice, "{n}", &n.to_string())
}

pub fn sync_indicator_tip(status: &str) -> String {
    fmt1(current(), Key::SyncIndicatorTip, "{status}", status)
}

pub fn sync_approval_code(code: &str) -> String {
    fmt1(current(), Key::SyncApprovalCode, "{code}", code)
}

pub fn sync_pending_title(name: &str) -> String {
    fmt1(current(), Key::SyncPendingTitle, "{name}", name)
}

pub fn sync_pending_hint(code: &str) -> String {
    fmt1(current(), Key::SyncPendingHint, "{code}", code)
}

pub fn sync_this_device(name: &str) -> String {
    fmt1(current(), Key::SyncThisDevice, "{name}", name)
}

pub fn sync_remove_ask(name: &str) -> String {
    fmt1(current(), Key::SyncRemoveAsk, "{name}", name)
}

pub fn sync_devices_removed(names: &str) -> String {
    fmt1(current(), Key::SyncDevicesRemoved, "{names}", names)
}

pub fn sync_devices_added(names: &str) -> String {
    fmt1(current(), Key::SyncDevicesAdded, "{names}", names)
}

/// Short label displayed directly beneath each round accent swatch in Settings > Appearance.
pub fn accent_short_label(pref: camdeck_config::model::AccentPref) -> &'static str {
    use camdeck_config::model::AccentPref as A;
    t(match pref {
        A::Blue => Key::SettingsAccentShortBlue,
        A::Teal => Key::AccentTeal,
        A::Green => Key::AccentGreen,
        A::Amber => Key::AccentAmber,
        A::Rose => Key::AccentRose,
        A::Violet => Key::AccentViolet,
        A::Graphite => Key::AccentGraphite,
        A::Windows => Key::SettingsAccentShortWindows,
    })
}

/// Formats a `SystemTime` as local 24-hour `HH:MM` for picture timestamps and lightbox captions.
pub fn format_clock_hhmm(at: std::time::SystemTime) -> String {
    let offset = time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
    let dt = time::OffsetDateTime::from(at).to_offset(offset);
    format!("{:02}:{:02}", dt.hour(), dt.minute())
}

/// An RFC 3339 timestamp as local `DD/MM/YYYY HH:MM`, the way the rest of the app writes dates.
/// Text that is not a timestamp comes back unchanged, so nothing is lost.
pub fn format_local_datetime(rfc3339: &str) -> String {
    let offset = time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
    format_datetime_at(rfc3339, offset)
}

/// [`format_local_datetime`] for a given UTC offset.
pub fn format_datetime_at(rfc3339: &str, offset: time::UtcOffset) -> String {
    let parsed = time::OffsetDateTime::parse(
        rfc3339.trim(),
        &time::format_description::well_known::Rfc3339,
    );
    match parsed {
        Ok(at) => {
            let at = at.to_offset(offset);
            format!(
                "{:02}/{:02}/{} {:02}:{:02}",
                at.day(),
                at.month() as u8,
                at.year(),
                at.hour(),
                at.minute()
            )
        }
        Err(_) => rfc3339.to_owned(),
    }
}

/// Formats the day group heading for an alarm: `TODAY` / `HÔM NAY`, `YESTERDAY` / `HÔM QUA`,
/// or `DD/MM/YYYY` for older dates.
pub fn alarm_day_heading(at: std::time::SystemTime, now: std::time::SystemTime) -> String {
    let offset = time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
    let dt = time::OffsetDateTime::from(at).to_offset(offset).date();
    let today = time::OffsetDateTime::from(now).to_offset(offset).date();
    if dt == today {
        t(Key::NotifDayToday).to_uppercase()
    } else if Some(dt) == today.previous_day() {
        t(Key::NotifDayYesterday).to_uppercase()
    } else {
        format!("{:02}/{:02}/{}", dt.day(), dt.month() as u8, dt.year())
    }
}

pub fn cameras() -> &'static str {
    t(Key::Cameras)
}

pub fn dismiss() -> &'static str {
    t(Key::Dismiss)
}

pub fn close_dialog() -> &'static str {
    t(Key::CloseDialog)
}

pub fn empty_title() -> &'static str {
    t(Key::EmptyTitle)
}

pub fn empty_detail() -> &'static str {
    t(Key::EmptyDetail)
}

/// The sign-in entry of one bridge; `brand` is its display name.
pub fn sign_in_to(brand: &str) -> String {
    fmt1(current(), Key::SignInTo, "{brand}", brand)
}

/// The sign-in entry when several bridges are installed (or none).
pub fn sign_in_cloud() -> &'static str {
    t(Key::SignInCloud)
}

pub fn ptz_zoom_in() -> &'static str {
    t(Key::PtzZoomIn)
}

pub fn ptz_zoom_out() -> &'static str {
    t(Key::PtzZoomOut)
}

pub fn ptz_pad() -> &'static str {
    t(Key::PtzPad)
}

pub fn ptz_speed(label: &str) -> String {
    fmt1(current(), Key::PtzSpeed, "{label}", label)
}

pub fn ptz_point_mode() -> &'static str {
    t(Key::PtzPointMode)
}

pub fn ptz_point_tip() -> &'static str {
    t(Key::PtzPointTip)
}

pub fn zoom_reset_tip() -> &'static str {
    t(Key::ZoomResetTip)
}

pub fn ptz_preset() -> &'static str {
    t(Key::PtzPreset)
}

/// A preset the camera gave no name, by its 1-based position.
pub fn ptz_preset_numbered(n: usize) -> String {
    fmt1(current(), Key::PtzPresetNumbered, "{n}", &n.to_string())
}

pub fn ptz_no_presets() -> &'static str {
    t(Key::PtzNoPresets)
}

pub fn ptz_preset_no_preview() -> &'static str {
    t(Key::PtzPresetNoPreview)
}

/// Unique accessible label pairing a preset action ("Rename", "Delete position") with its name.
pub fn ptz_preset_action_for(action: &str, name: &str) -> String {
    format!("{action}: {name}")
}

pub fn ptz_preset_save_failed(e: &Error) -> String {
    let lang = current();
    fmt1(
        lang,
        Key::PtzPresetSaveFailed,
        "{error}",
        error_kind_in(lang, e),
    )
}

pub fn ptz_preset_rename_failed(e: &Error) -> String {
    let lang = current();
    fmt1(
        lang,
        Key::PtzPresetRenameFailed,
        "{error}",
        error_kind_in(lang, e),
    )
}

pub fn ptz_preset_rename_local_only() -> &'static str {
    t(Key::PtzPresetRenameLocalOnly)
}

pub fn ptz_preset_delete_failed(e: &Error) -> String {
    let lang = current();
    fmt1(
        lang,
        Key::PtzPresetDeleteFailed,
        "{error}",
        error_kind_in(lang, e),
    )
}

pub fn weekday_short(day: camdeck_config::model::Weekday) -> &'static str {
    use camdeck_config::model::Weekday;
    t(match day {
        Weekday::Mon => Key::WeekdayMon,
        Weekday::Tue => Key::WeekdayTue,
        Weekday::Wed => Key::WeekdayWed,
        Weekday::Thu => Key::WeekdayThu,
        Weekday::Fri => Key::WeekdayFri,
        Weekday::Sat => Key::WeekdaySat,
        Weekday::Sun => Key::WeekdaySun,
    })
}

pub fn weekday_full(day: camdeck_config::model::Weekday) -> &'static str {
    use camdeck_config::model::Weekday;
    t(match day {
        Weekday::Mon => Key::WeekdayMonFull,
        Weekday::Tue => Key::WeekdayTueFull,
        Weekday::Wed => Key::WeekdayWedFull,
        Weekday::Thu => Key::WeekdayThuFull,
        Weekday::Fri => Key::WeekdayFriFull,
        Weekday::Sat => Key::WeekdaySatFull,
        Weekday::Sun => Key::WeekdaySunFull,
    })
}

pub fn preset_schedule_failed(
    preset: u16,
    time: camdeck_config::model::ScheduleTime,
    e: &Error,
) -> String {
    let lang = current();
    tr(lang, Key::PresetScheduleFailed)
        .replace("{preset}", &preset.to_string())
        .replace("{time}", &time.to_string())
        .replace("{error}", error_kind_in(lang, e))
}

/// The notification detail of a failed preset-area push to a camera.
pub fn preset_area_sync_failed(e: &Error) -> String {
    let lang = current();
    tr(lang, Key::AreaPresetSyncFailed).replace("{error}", error_kind_in(lang, e))
}

/// "3 schedules", "1 schedule" or "No schedule" under a camera of the schedule dialog.
pub fn preset_schedule_count(n: usize) -> String {
    let lang = current();
    match n {
        0 => tr(lang, Key::PresetScheduleCountNone).to_owned(),
        1 => tr(lang, Key::PresetScheduleCountOne).to_owned(),
        n => fmt1(lang, Key::PresetScheduleCountMany, "{n}", &n.to_string()),
    }
}

/// When the next run is: "17:00 today", "17:00 tomorrow" or "17:00 on Friday".
pub fn preset_schedule_when(
    time: &str,
    days_ahead: u8,
    day: camdeck_config::model::Weekday,
) -> String {
    let lang = current();
    match days_ahead {
        0 => fmt1(lang, Key::PresetScheduleToday, "{time}", time),
        1 => fmt1(lang, Key::PresetScheduleTomorrow, "{time}", time),
        _ => fmt2(
            lang,
            Key::PresetScheduleOnDay,
            "{time}",
            time,
            "{day}",
            weekday_full(day),
        ),
    }
}

/// The "Next run: ..., goes to ..." line above the day strip.
pub fn preset_schedule_next_run(when: &str, preset: &str) -> String {
    fmt2(
        current(),
        Key::PresetScheduleNextRun,
        "{when}",
        when,
        "{preset}",
        preset,
    )
}

/// "Monday to Friday", "every day" or a comma list: the days a row overlaps another one.
pub fn preset_schedule_days(span: &crate::preset_schedule::DaySpan) -> String {
    use crate::preset_schedule::DaySpan;
    let lang = current();
    match span {
        DaySpan::Every => tr(lang, Key::PresetScheduleEveryDay).to_owned(),
        DaySpan::Range(a, b) => fmt2(
            lang,
            Key::PresetScheduleDayRange,
            "{from}",
            weekday_full(*a),
            "{to}",
            weekday_full(*b),
        ),
        DaySpan::List(days) => days
            .iter()
            .map(|d| weekday_full(*d))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// The conflict line of a row that a later row overrides.
pub fn preset_schedule_shadowed(span: &crate::preset_schedule::DaySpan) -> String {
    fmt1(
        current(),
        Key::PresetScheduleShadowed,
        "{days}",
        &preset_schedule_days(span),
    )
}

/// The alert announced when Enter cannot save the schedule; `{reason}` says what to fix.
pub fn preset_schedule_save_blocked(reason: &str) -> String {
    fmt1(
        current(),
        Key::PresetScheduleSaveBlocked,
        "{reason}",
        reason,
    )
}

pub fn data_dir_error() -> &'static str {
    t(Key::DataDirError)
}

pub fn startup_failed(err: &impl std::fmt::Display) -> String {
    fmt1(current(), Key::StartupFailed, "{error}", &err.to_string())
}

pub fn language_pref_label(pref: LanguagePref) -> &'static str {
    match pref {
        LanguagePref::System => t(Key::LangSystem),
        LanguagePref::Vi => t(Key::LangVi),
        LanguagePref::En => t(Key::LangEn),
    }
}

pub fn theme_pref_label(pref: camdeck_config::model::ThemePref) -> &'static str {
    use camdeck_config::model::ThemePref;
    match pref {
        ThemePref::System => t(Key::ThemeSystem),
        ThemePref::Light => t(Key::ThemeLight),
        ThemePref::Dark => t(Key::ThemeDark),
    }
}

pub fn accent_pref_label(pref: camdeck_config::model::AccentPref) -> &'static str {
    use camdeck_config::model::AccentPref;
    match pref {
        AccentPref::Blue => t(Key::AccentBlue),
        AccentPref::Teal => t(Key::AccentTeal),
        AccentPref::Green => t(Key::AccentGreen),
        AccentPref::Amber => t(Key::AccentAmber),
        AccentPref::Rose => t(Key::AccentRose),
        AccentPref::Violet => t(Key::AccentViolet),
        AccentPref::Graphite => t(Key::AccentGraphite),
        AccentPref::Windows => t(Key::AccentWindows),
    }
}

pub fn bridge_backoff(secs: u64) -> String {
    fmt1(
        current(),
        Key::BridgeStateBackoff,
        "{secs}",
        &secs.to_string(),
    )
}

pub fn bridge_log_tooltip(path: &Path) -> String {
    fmt1(
        current(),
        Key::BridgeLogTooltip,
        "{path}",
        &path.display().to_string(),
    )
}

pub fn add_cam_scan_failed(err: &str) -> String {
    fmt1(current(), Key::AddCamScanFailed, "{error}", err)
}

pub fn add_cam_test_ok(summary: &str) -> String {
    fmt1(current(), Key::AddCamTestOk, "{summary}", summary)
}

pub fn add_cam_test_failed(err: &str) -> String {
    fmt1(current(), Key::AddCamTestFailed, "{error}", err)
}

pub fn cap_live_streams(streams: &str) -> String {
    fmt1(current(), Key::CapLiveStreams, "{streams}", streams)
}

pub fn preset_hint(preset_key: &str) -> Option<&'static str> {
    match preset_key {
        "ezviz-h8c" => Some(t(Key::AddCamPresetHintEzviz)),
        "dahua-imou" => Some(t(Key::AddCamPresetHintImou)),
        "generic" => Some(t(Key::AddCamPresetHintGeneric)),
        _ => None,
    }
}

pub fn mcp_http_port(port: u16) -> String {
    fmt1(current(), Key::McpHttpPort, "{port}", &port.to_string())
}

/// The second step of the Claude Desktop setup: enter this port and paste the token.
pub fn mcp_desktop_step2(port: u16) -> String {
    fmt1(current(), Key::McpDesktopStep2, "{port}", &port.to_string())
}

pub fn import_load_failed(err: &str) -> String {
    fmt1(current(), Key::ImportLoadFailed, "{error}", err)
}

pub fn import_scan_failed(err: &str) -> String {
    fmt1(current(), Key::ImportScanFailed, "{error}", err)
}

pub fn import_found_devices(count: usize) -> String {
    fmt1(
        current(),
        Key::ImportFoundDevices,
        "{count}",
        &count.to_string(),
    )
}

pub fn import_source(path: &Path) -> String {
    fmt1(
        current(),
        Key::ImportSource,
        "{path}",
        &path.display().to_string(),
    )
}

pub fn import_previous(at: &str) -> String {
    fmt1(current(), Key::ImportPrevious, "{at}", at)
}

pub fn import_layout(cells: usize, assigned: usize) -> String {
    fmt2(
        current(),
        Key::ImportLayout,
        "{cells}",
        &cells.to_string(),
        "{assigned}",
        &assigned.to_string(),
    )
}

pub fn import_photo_accepted(path: &Path) -> String {
    fmt1(
        current(),
        Key::ImportPhotoAccepted,
        "{path}",
        &path.display().to_string(),
    )
}

pub fn import_photo_skipped(path: &Path, reason: &str) -> String {
    fmt2(
        current(),
        Key::ImportPhotoSkipped,
        "{path}",
        &path.display().to_string(),
        "{reason}",
        reason,
    )
}

/// "{added} added" or "{added} added, {skipped} skipped" for the end of an import.
pub fn import_summary_title(added: usize, skipped: usize) -> String {
    let key = if skipped == 0 {
        Key::ImportSummaryAdded
    } else {
        Key::ImportSummaryAddedSkipped
    };
    tr(current(), key)
        .replace("{added}", &added.to_string())
        .replace("{skipped}", &skipped.to_string())
}

/// The question before a saved LAN camera is deleted.
pub fn add_cam_delete_ask(name: &str) -> String {
    fmt1(current(), Key::AddCamDeleteAsk, "{name}", name)
}

/// The "use it for the others too" checkbox; `count` is how many cameras still wait for a password.
pub fn add_cam_use_for_all(count: usize) -> String {
    fmt1(
        current(),
        Key::AddCamUseForAll,
        "{count}",
        &count.to_string(),
    )
}

pub fn add_cam_password_saved_for(count: usize) -> String {
    fmt1(
        current(),
        Key::AddCamPasswordSavedFor,
        "{count}",
        &count.to_string(),
    )
}

pub fn import_action_count(count: usize) -> String {
    fmt1(
        current(),
        Key::ImportActionCount,
        "{count}",
        &count.to_string(),
    )
}

/// Name of the egui font family that carries the 600 weight (Segoe UI Semibold).
pub const SEMIBOLD_FAMILY: &str = "semibold";

/// The `%WINDIR%\Fonts` folder.
fn windows_fonts_dir() -> std::path::PathBuf {
    let windir = std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into());
    std::path::Path::new(&windir).join("Fonts")
}

/// Builds the font set from the Segoe UI files in `dir`. The Semibold family is always
/// registered, because egui panics on a named family it does not know: without `seguisb.ttf`
/// it is an alias of the regular chain, so the 600 weight silently renders as regular.
/// Returns `None` when `segoeui.ttf` cannot be read (egui's default fonts stay).
fn fonts_from_dir(dir: &Path) -> Option<egui::FontDefinitions> {
    let regular_path = dir.join("segoeui.ttf");
    let regular = match std::fs::read(&regular_path) {
        Ok(b) => b,
        Err(e) => {
            tracing::warn!(path = %regular_path.display(), error = %e, "Segoe UI not found; using default fonts");
            return None;
        }
    };
    // Loaded at runtime from the user's own Windows install; the file is never bundled.
    let semibold = std::fs::read(dir.join("seguisb.ttf")).ok();
    Some(build_fonts(regular, semibold))
}

/// True when egui can parse `bytes` as a font. egui parses with skrifa and panics on bytes
/// it cannot read, so a corrupt or empty file must be rejected before it is handed over.
fn font_parses(bytes: &[u8]) -> bool {
    skrifa::FontRef::from_index(bytes, 0).is_ok()
}

/// egui's default fonts, with the Semibold family as an alias of the regular chain so the
/// named family stays valid.
fn default_fonts() -> egui::FontDefinitions {
    let mut d = egui::FontDefinitions::default();
    let chain = d
        .families
        .get(&egui::FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    d.families
        .insert(egui::FontFamily::Name(SEMIBOLD_FAMILY.into()), chain);
    d
}

/// A regular file that does not parse leaves egui's default fonts; a Semibold file that does
/// not parse is skipped, so the 600 weight falls back to the regular chain.
fn build_fonts(regular: Vec<u8>, semibold: Option<Vec<u8>>) -> egui::FontDefinitions {
    if !font_parses(&regular) {
        tracing::warn!(
            file = "segoeui.ttf",
            "Segoe UI could not be read as a font; using default fonts"
        );
        return default_fonts();
    }
    let semibold = semibold.filter(|bytes| {
        let ok = font_parses(bytes);
        if !ok {
            tracing::warn!(
                file = "seguisb.ttf",
                "Segoe UI Semibold could not be read as a font; using the regular weight"
            );
        }
        ok
    });
    let mut defs = egui::FontDefinitions::default();
    defs.font_data.insert(
        "segoeui".to_owned(),
        std::sync::Arc::new(egui::FontData::from_owned(regular)),
    );
    defs.families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "segoeui".to_owned());
    // Monospace keeps its own font first and falls back to Segoe UI for diacritics.
    defs.families
        .entry(egui::FontFamily::Monospace)
        .or_default()
        .push("segoeui".to_owned());
    let mut chain = defs
        .families
        .get(&egui::FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    if let Some(bytes) = semibold {
        defs.font_data.insert(
            "seguisb".to_owned(),
            std::sync::Arc::new(egui::FontData::from_owned(bytes)),
        );
        chain.insert(0, "seguisb".to_owned());
    }
    defs.families
        .insert(egui::FontFamily::Name(SEMIBOLD_FAMILY.into()), chain);
    defs
}

/// Uses Segoe UI from `%WINDIR%\Fonts` so Vietnamese diacritics render, plus Segoe UI
/// Semibold for the 600 weight (buttons, field labels). If Segoe UI cannot be read or parsed,
/// logs one warning and keeps egui's default fonts; a missing or broken Semibold file is not
/// an error.
pub fn install_fonts(ctx: &egui::Context) {
    let defs = fonts_from_dir(&windows_fonts_dir()).unwrap_or_else(default_fonts);
    ctx.set_fonts(defs);
}
/// "Hold {button} + D-pad: preset 1–4", with the mute button's glyph.
pub fn pad_preset_hint(button: &str) -> String {
    fmt1(current(), Key::PadPresetHint, "{button}", button)
}

/// "{a} and {b} traded buttons, so no button has two actions." (a remap that swapped two actions).
pub fn pad_swap_note(a: &str, b: &str) -> String {
    fmt2(current(), Key::PadSwapNote, "{a}", a, "{b}", b)
}

pub fn pad_connected(name: &str) -> String {
    fmt1(current(), Key::PadConnected, "{name}", name)
}

pub fn pad_disconnected(name: &str) -> String {
    fmt1(current(), Key::PadDisconnected, "{name}", name)
}

pub fn pad_no_preset(n: u8) -> String {
    fmt1(current(), Key::PadNoPreset, "{n}", &n.to_string())
}

pub fn shortcut_press(action: &str) -> String {
    fmt1(current(), Key::ShortcutPress, "{action}", action)
}

pub fn shortcut_reserved(key: &str) -> String {
    fmt1(current(), Key::ShortcutReserved, "{key}", key)
}

pub fn shortcut_used_by(key: &str, action: &str) -> String {
    fmt2(
        current(),
        Key::ShortcutUsedBy,
        "{key}",
        key,
        "{action}",
        action,
    )
}

/// "Use {key} here": the button that takes a chord from another action.
pub fn shortcut_use_here(key: &str) -> String {
    fmt1(current(), Key::ShortcutUseHere, "{key}", key)
}

/// What the other action loses when its chord is taken: "will become Not set" when that was its
/// only key, else "will lose {key}".
pub fn shortcut_conflict_hint(action: &str, key: &str, last_key: bool) -> String {
    if last_key {
        fmt1(current(), Key::ShortcutConflictUnset, "{action}", action)
    } else {
        fmt2(
            current(),
            Key::ShortcutConflictLose,
            "{action}",
            action,
            "{key}",
            key,
        )
    }
}

// --- lane 1 ---
// lane 1: shell (helpers)
pub fn shell_search_clear() -> &'static str {
    t(Key::ShellSearchClear)
}

pub fn shell_alerts_label(on: bool) -> &'static str {
    t(if on {
        Key::ShellAlertsOn
    } else {
        Key::ShellAlertsOff
    })
}

pub fn shell_alerts_tip(camera: &str, mode: &str, next: &str) -> String {
    fmt2(
        current(),
        Key::ShellAlertsTip,
        "{camera}",
        camera,
        "{mode}",
        mode,
    )
    .replace("{next}", next)
}

pub fn shell_rename_label(camera: &str) -> String {
    fmt1(current(), Key::ShellRenameLabel, "{camera}", camera)
}

pub fn shell_remove_ask(name: &str) -> String {
    fmt1(current(), Key::ShellRemoveAsk, "{name}", name)
}

// lane 1: grid (helpers)
pub fn grid_slot_empty() -> &'static str {
    t(Key::GridSlotEmpty)
}

/// "Empty slot 3": the accessible name of the empty tile in position `slot` (0-based).
pub fn grid_slot_empty_n(slot: usize) -> String {
    format!("{} {}", t(Key::GridSlotEmpty), slot + 1)
}

pub fn grid_camera_removed() -> &'static str {
    t(Key::GridCameraRemoved)
}

pub fn grid_undo() -> &'static str {
    t(Key::GridUndo)
}

pub fn empty_tip1_title() -> &'static str {
    t(Key::EmptyTip1Title)
}

pub fn empty_tip1_detail() -> &'static str {
    t(Key::EmptyTip1Detail)
}

pub fn empty_tip2_title() -> &'static str {
    t(Key::EmptyTip2Title)
}

pub fn empty_tip2_detail() -> &'static str {
    t(Key::EmptyTip2Detail)
}

pub fn empty_tip3_title() -> &'static str {
    t(Key::EmptyTip3Title)
}

pub fn empty_tip3_detail() -> &'static str {
    t(Key::EmptyTip3Detail)
}

// lane 1: tile (helpers)
// lane 1: keys (helpers)
/// "{saved} of {total} snapshots saved": the Windows toast after a tray "Snapshot all".
pub fn tray_snapshots_saved(saved: usize, total: usize) -> String {
    fmt2(
        current(),
        Key::TraySnapshotsSaved,
        "{saved}",
        &saved.to_string(),
        "{total}",
        &total.to_string(),
    )
}

pub fn tray_status(total: usize, live: usize) -> String {
    let live = live.to_string();
    match total {
        0 => t(Key::TrayStatusNone).to_owned(),
        1 => fmt1(current(), Key::TrayStatusOne, "{live}", &live),
        n => fmt2(
            current(),
            Key::TrayStatusMany,
            "{n}",
            &n.to_string(),
            "{live}",
            &live,
        ),
    }
}
// lane 1: motion (helpers)

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn a_stored_timestamp_reads_as_local_date_and_time() {
        let plus7 = time::UtcOffset::from_hms(7, 0, 0).unwrap();
        // The raw form the import writes, 7 fraction digits and a Z.
        assert_eq!(
            format_datetime_at("2026-11-22T10:05:41.1234567Z", plus7),
            "22/11/2026 17:05"
        );
        // The local day can differ from the UTC day.
        assert_eq!(
            format_datetime_at("2026-11-22T20:30:00Z", plus7),
            "23/11/2026 03:30"
        );
        assert_eq!(
            format_datetime_at("2026-11-22T10:00:00+02:00", time::UtcOffset::UTC),
            "22/11/2026 08:00"
        );
        // Not a timestamp: shown as stored.
        assert_eq!(format_datetime_at("last Tuesday", plus7), "last Tuesday");
        assert_eq!(format_datetime_at("", plus7), "");
    }

    #[test]
    fn the_found_count_names_the_network() {
        set_lang(Lang::En);
        assert_eq!(import_found_devices(0), "Found 0 on the network");
        set_lang(Lang::Vi);
        assert_eq!(import_found_devices(3), "Tìm thấy 3 trên mạng");
        set_lang(Lang::En);
    }

    fn placeholders(s: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut rest = s;
        while let Some(start) = rest.find('{') {
            rest = &rest[start + 1..];
            if let Some(end) = rest.find('}') {
                out.insert(rest[..end].to_owned());
                rest = &rest[end + 1..];
            } else {
                break;
            }
        }
        out
    }

    #[test]
    fn short_weekday_labels_are_unique_in_every_language() {
        use camdeck_config::model::Weekday;
        for &lang in Lang::ALL {
            let labels: Vec<&str> = Weekday::ALL
                .iter()
                .map(|&d| {
                    tr(
                        lang,
                        match d {
                            Weekday::Mon => Key::WeekdayMon,
                            Weekday::Tue => Key::WeekdayTue,
                            Weekday::Wed => Key::WeekdayWed,
                            Weekday::Thu => Key::WeekdayThu,
                            Weekday::Fri => Key::WeekdayFri,
                            Weekday::Sat => Key::WeekdaySat,
                            Weekday::Sun => Key::WeekdaySun,
                        },
                    )
                })
                .collect();
            let unique: BTreeSet<_> = labels.iter().collect();
            assert_eq!(
                unique.len(),
                7,
                "{lang:?} weekday labels collide: {labels:?}"
            );
        }
    }

    #[test]
    fn a_group_of_one_camera_reads_in_the_singular() {
        assert_eq!(
            list_group_a11y_in(Lang::En, "Yard", 1, true),
            "Group Yard, 1 camera, expanded"
        );
        assert_eq!(
            list_group_a11y_in(Lang::En, "Yard", 2, true),
            "Group Yard, 2 cameras, expanded"
        );
        assert!(list_group_a11y_in(Lang::Vi, "Yard", 1, false).contains("1 camera"));
    }

    #[test]
    fn the_update_subtitle_shows_the_package_size_in_megabytes() {
        assert_eq!(megabytes(69_206_016), "66");
        assert_eq!(megabytes(2 * 1024 * 1024 + 512 * 1024), "2.5");
        let text = |lang| {
            tr(lang, Key::UpdateSubtitle)
                .replace("{current}", "0.3.0")
                .replace("{size}", &megabytes(69_206_016))
        };
        assert_eq!(text(Lang::Vi), "Bạn đang dùng 0.3.0. Gói cài đặt 66 MB.");
        assert_eq!(text(Lang::En), "You are on 0.3.0. Installer 66 MB.");
    }

    #[test]
    fn every_key_has_non_empty_translation_and_matching_placeholders_in_all_languages() {
        assert!(!Key::ALL.is_empty());
        for &key in Key::ALL {
            let vi_str = tr(Lang::Vi, key);
            let en_str = tr(Lang::En, key);
            assert!(!vi_str.trim().is_empty(), "missing VI for {key:?}");
            assert!(!en_str.trim().is_empty(), "missing EN for {key:?}");
            assert_eq!(
                placeholders(vi_str),
                placeholders(en_str),
                "placeholder mismatch for {key:?}: VI={vi_str:?}, EN={en_str:?}"
            );
            for &lang in Lang::ALL {
                assert!(
                    !tr(lang, key).trim().is_empty(),
                    "missing {lang:?} for {key:?}"
                );
            }
        }
    }

    #[test]
    fn every_talk_failure_has_its_own_banner_in_every_language() {
        use crate::talk::TalkFailure as F;
        let all = [
            F::MicMissing,
            F::MicDenied,
            F::Unsupported,
            F::Auth,
            F::Protocol,
            F::Reset,
            F::Failed,
        ];
        for &lang in Lang::ALL {
            set_lang(lang);
            let texts: BTreeSet<&str> = all.iter().map(|&f| talk_failed(f)).collect();
            assert_eq!(
                texts.len(),
                all.len(),
                "{lang:?} banners collide: {texts:?}"
            );
            for t in texts {
                assert!(!t.contains("://") && !t.contains('{'), "{t:?}");
            }
        }
        set_lang(Lang::En);
    }

    #[test]
    fn system_language_resolution_maps_vi_to_vi_and_others_to_en() {
        assert_eq!(resolve(LanguagePref::System, true), Lang::Vi);
        assert_eq!(resolve(LanguagePref::System, false), Lang::En);
        assert_eq!(resolve(LanguagePref::Vi, false), Lang::Vi);
        assert_eq!(resolve(LanguagePref::En, true), Lang::En);
    }

    #[test]
    fn vietnamese_catalogue_preserves_diacritics() {
        let with_diacritics = Key::ALL
            .iter()
            .filter(|&&k| !tr(Lang::Vi, k).is_ascii())
            .count();
        assert!(
            with_diacritics > Key::ALL.len() / 2,
            "expected most Vietnamese strings to carry diacritics, got {with_diacritics}/{}",
            Key::ALL.len()
        );
    }

    #[test]
    fn detection_area_texts_fill_their_placeholders() {
        assert_eq!(area_cells_in(Lang::En, 3, 396), "3 of 396 cells marked");
        assert_eq!(area_cells_in(Lang::Vi, 3, 396), "Đã đánh dấu 3 / 396 ô");
        for lang in [Lang::En, Lang::Vi] {
            let tile = detect_tile_limit_in(lang, 4);
            assert!(tile.contains('4') && !tile.contains('{'), "{tile}");
            let note = detect_limit_note_in(lang, 9, 4);
            assert!(
                note.contains('9') && note.contains('4') && !note.contains('{'),
                "{note}"
            );
        }
        assert_eq!(
            area_save_failed_in(Lang::En, &Error::Timeout),
            "Couldn't save: timed out. The camera keeps its previous area."
        );
        assert_eq!(
            area_save_failed_in(Lang::Vi, &Error::Timeout),
            "Không lưu được: hết thời gian chờ. Camera giữ vùng cũ."
        );
    }

    #[test]
    fn area_errors_name_the_reason_the_bridge_reports() {
        let vendor = |code: &str| Error::Vendor {
            code: code.into(),
            message: "SENTINEL-DETAIL".into(),
        };
        assert_eq!(
            area_read_failed_in(Lang::En, &vendor("area:maskTooWide")),
            "Couldn't read the detection area: an area row is wider than the grid"
        );
        assert_eq!(
            area_read_failed_in(Lang::Vi, &vendor("area:maskCount")),
            "Không đọc được vùng phát hiện: số hàng của vùng không khớp với chiều cao lưới"
        );
        for lang in [Lang::En, Lang::Vi] {
            let mut seen = std::collections::HashSet::new();
            for issue in AreaReadIssue::ALL {
                let text = area_read_failed_in(lang, &vendor(issue.vendor_code()));
                assert!(
                    !text.contains("SENTINEL") && !text.contains(issue.vendor_code()),
                    "{text}"
                );
                assert!(seen.insert(text), "{issue:?} shares its text");
                let saved = area_save_failed_in(lang, &vendor(issue.vendor_code()));
                assert!(saved.contains(area_error_in(lang, &vendor(issue.vendor_code()))));
            }
            // Any other vendor code stays the plain error kind.
            assert_eq!(
                area_read_failed_in(lang, &vendor("2003")),
                fmt1(
                    lang,
                    Key::AreaReadFailed,
                    "{error}",
                    tr(lang, Key::ErrVendor)
                )
            );
        }
    }

    #[test]
    fn snapshot_banners_work_in_both_languages() {
        let path = Path::new("E:/snaps/cam.jpg");
        set_lang(Lang::Vi);
        assert_eq!(
            snapshot_saved(path),
            format!("Đã lưu ảnh: {}", path.display())
        );
        assert_eq!(
            snapshot_failed(&Error::Timeout),
            "Chụp ảnh thất bại: hết thời gian chờ."
        );
        set_lang(Lang::En);
        assert_eq!(
            snapshot_saved(path),
            format!("Snapshot saved: {}", path.display())
        );
        assert_eq!(
            snapshot_failed(&Error::Timeout),
            "Snapshot failed: timed out."
        );
        set_lang(Lang::Vi);
    }

    #[test]
    fn recording_strings_are_localized() {
        use camdeck_media::recorder::RecordError;
        use std::time::Duration;
        let path = Path::new("E:/rec/cam.mp4");
        set_lang(Lang::Vi);
        assert_eq!(
            recording_saved(path),
            format!("Đã lưu video: {}", path.display())
        );
        assert!(recording_failed(RecordError::DiskFull).contains("ổ đĩa đầy"));
        assert!(recording_failed(RecordError::Io).starts_with("Ghi hình thất bại"));
        assert_eq!(record_elapsed(Duration::from_secs(0)), "00:00");
        assert_eq!(record_elapsed(Duration::from_millis(83_900)), "01:23");
        assert_eq!(record_elapsed(Duration::from_secs(3_725)), "1:02:05");
        assert_eq!(record_dir(), "Ghi hình");

        set_lang(Lang::En);
        assert!(recording_saved(path).starts_with("Video saved:"));
        assert!(recording_failed(RecordError::DiskFull).contains("disk full"));
        assert_eq!(record_dir(), "Recordings");
        set_lang(Lang::Vi);
    }

    #[test]
    fn error_kind_hides_details() {
        let e = Error::Vendor {
            code: "1".into(),
            message: "FAKE-PASSWORD".into(),
        };
        assert_eq!(error_kind_in(Lang::Vi, &e), "lỗi nhà sản xuất");
        assert_eq!(error_kind_in(Lang::En, &e), "vendor error");
        set_lang(Lang::Vi);
        assert!(!snapshot_failed(&e).contains("FAKE-PASSWORD"));
        set_lang(Lang::En);
        assert!(!snapshot_failed(&e).contains("FAKE-PASSWORD"));
        set_lang(Lang::Vi);
    }

    #[test]
    fn cloud_labels_are_localized() {
        set_lang(Lang::Vi);
        assert_eq!(cloud_online(true), "Trực tuyến");
        assert_eq!(cloud_online(false), "Ngoại tuyến");
        assert_eq!(cloud_has_ptz(), "PTZ");
        assert_eq!(cloud_add(), "Thêm");
        assert_eq!(cloud_in_grid(), "Trên lưới");
        assert!(cloud_matches_lan("Sân sau").contains("Sân sau"));
        assert_eq!(ptz_via_cloud("Fake"), "PTZ qua đám mây Fake");
        assert_eq!(sign_in_to("Fake"), "Đăng nhập Fake");

        set_lang(Lang::En);
        assert_eq!(cloud_online(true), "Online");
        assert_eq!(cloud_online(false), "Offline");
        assert_eq!(cloud_add(), "Add");
        assert_eq!(cloud_in_grid(), "In grid");
        assert!(cloud_matches_lan("Backyard").contains("Backyard"));
        assert_eq!(ptz_via_cloud("Fake"), "PTZ via Fake cloud");
        assert_eq!(sign_in_to("Fake"), "Sign in to Fake");
        set_lang(Lang::Vi);
    }

    /// Every banner the wiring shows never leaks error details or secrets in either language.
    #[test]
    fn wiring_banners_are_secret_free_in_all_languages() {
        let e = Error::Vendor {
            code: "FAKE-CODE-123".into(),
            message: "SENTINEL-7f3a9c-DO-NOT-LEAK".into(),
        };
        for &lang in Lang::ALL {
            set_lang(lang);
            let banners = [
                settings_save_failed().to_owned(),
                layout_save_failed().to_owned(),
                bridge_not_running("fake"),
                bridge_not_installed("fake"),
                login_expired().to_owned(),
                login_check_fields().to_owned(),
                login_done("fake"),
                login_failed("fake", &e),
                login_retry("fake", &e),
                account_action_failed(&e),
                playback_list_failed(&e),
            ];
            for b in &banners {
                assert!(
                    !b.contains("FAKE-CODE-123") && !b.contains("SENTINEL"),
                    "{lang:?}: {b:?}"
                );
            }
        }
        set_lang(Lang::Vi);
        assert_eq!(
            login_failed("fake", &e),
            "Đăng nhập fake thất bại: lỗi nhà sản xuất."
        );
    }

    #[test]
    fn encryption_key_and_live_not_supported_hints_are_clear() {
        let make = |state, hint| TileView {
            state,
            path: None,
            decoder: None,
            hint: Some(hint),
            stream: camdeck_core::caps::StreamId::Main,
            retry: None,
        };
        assert_eq!(
            tile_text_in(Lang::Vi, &make(StateKind::AuthFailed, Hint::EncryptionKey)),
            "Sai hoặc thiếu mã xác minh camera"
        );
        assert_eq!(
            tile_text_in(Lang::En, &make(StateKind::AuthFailed, Hint::EncryptionKey)),
            "Missing or wrong verification code"
        );
        let live_vi = tile_text_in(
            Lang::Vi,
            &make(StateKind::ProviderUnavailable, Hint::LiveNotSupported),
        );
        assert_eq!(live_vi, "Cầu nối này không hỗ trợ xem video trực tiếp");
        assert!(!live_vi.contains("đang phát triển"), "{live_vi}");
    }

    #[test]
    fn failure_reasons_show_while_connecting_and_give_up_says_cant_connect() {
        let make = |state, hint| TileView {
            state,
            path: None,
            decoder: None,
            hint: Some(hint),
            stream: camdeck_core::caps::StreamId::Main,
            retry: None,
        };
        let retrying = Hint::Retrying(Reason::Offline);
        assert_eq!(
            tile_text_in(Lang::Vi, &make(StateKind::Reconnecting, retrying)),
            "Camera ngoại tuyến"
        );
        assert_eq!(
            tile_text_in(
                Lang::En,
                &make(StateKind::Opening, Hint::Retrying(Reason::Cloud))
            ),
            "Cloud error"
        );
        let gave_up = Hint::Unreachable(Reason::Stream);
        assert_eq!(
            tile_text_in(Lang::Vi, &make(StateKind::Reconnecting, gave_up)),
            "Không kết nối được"
        );
        // The slow retry is opening: say why it failed last time.
        assert_eq!(
            tile_text_in(Lang::En, &make(StateKind::Opening, gave_up)),
            "Stream error"
        );
        // A bridge's stream.ended reason shows as it is.
        assert_eq!(
            tile_text_in(
                Lang::Vi,
                &make(StateKind::Reconnecting, Hint::Retrying(Reason::Kicked))
            ),
            "Đang mở ở nơi khác"
        );
        assert_eq!(
            tile_text_in(
                Lang::En,
                &make(StateKind::Opening, Hint::Retrying(Reason::Kicked))
            ),
            "Opened elsewhere"
        );
        // Outside the connecting states the reason is stale and the state speaks.
        assert_eq!(tile_text_in(Lang::En, &make(StateKind::Live, retrying)), "");
        assert_eq!(
            tile_text_in(Lang::En, &make(StateKind::Paused, gave_up)),
            "Paused"
        );
    }

    /// A real TTF without shipping Segoe: egui's own bundled default font.
    fn fixture_font() -> Vec<u8> {
        let defs = egui::FontDefinitions::default();
        let data = defs.font_data.values().next().unwrap();
        data.bytes().to_vec()
    }

    fn semibold_chain(defs: &egui::FontDefinitions) -> Vec<String> {
        defs.families[&egui::FontFamily::Name(SEMIBOLD_FAMILY.into())].clone()
    }

    #[test]
    fn fonts_without_segoe_are_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        assert!(fonts_from_dir(dir.path()).is_none());
    }

    #[test]
    fn a_missing_semibold_file_falls_back_to_the_regular_chain() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("segoeui.ttf"), fixture_font()).unwrap();
        let defs = fonts_from_dir(dir.path()).unwrap();
        let chain = semibold_chain(&defs);
        assert_eq!(chain.first().map(String::as_str), Some("segoeui"));
        assert!(!defs.font_data.contains_key("seguisb"));
    }

    #[test]
    fn the_semibold_family_is_registered_when_the_file_is_present() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("segoeui.ttf"), fixture_font()).unwrap();
        std::fs::write(dir.path().join("seguisb.ttf"), fixture_font()).unwrap();
        let defs = fonts_from_dir(dir.path()).unwrap();
        let chain = semibold_chain(&defs);
        assert_eq!(chain[..2], ["seguisb", "segoeui"]);
        assert!(defs.font_data.contains_key("seguisb"));
        // The regular family does not pick up the heavier face.
        assert!(!defs.families[&egui::FontFamily::Proportional].contains(&"seguisb".to_owned()));
    }

    /// Sets the fonts and lays out text in every family; egui panics here on a bad font.
    fn lay_out_every_family(defs: egui::FontDefinitions) {
        let ctx = egui::Context::default();
        ctx.set_fonts(defs);
        let families = [
            egui::FontFamily::Proportional,
            egui::FontFamily::Monospace,
            egui::FontFamily::Name(SEMIBOLD_FAMILY.into()),
        ];
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            for family in &families {
                let g = ui.painter().layout_no_wrap(
                    "Lưu".to_owned(),
                    egui::FontId::new(14.0, family.clone()),
                    egui::Color32::WHITE,
                );
                assert!(g.size().x > 0.0);
            }
        });
        out.textures_delta.clear();
    }

    #[test]
    fn a_corrupt_or_empty_regular_file_keeps_the_default_fonts() {
        for bad in [Vec::new(), b"not a font at all, just bytes".to_vec()] {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("segoeui.ttf"), &bad).unwrap();
            std::fs::write(dir.path().join("seguisb.ttf"), fixture_font()).unwrap();
            let defs = fonts_from_dir(dir.path()).unwrap();
            assert!(!defs.font_data.contains_key("segoeui"));
            assert!(!defs.font_data.contains_key("seguisb"));
            assert_eq!(
                semibold_chain(&defs),
                defs.families[&egui::FontFamily::Proportional]
            );
            lay_out_every_family(defs);
        }
    }

    #[test]
    fn a_corrupt_or_empty_semibold_file_is_skipped_for_the_regular_chain() {
        for bad in [Vec::new(), vec![0xFF; 64]] {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("segoeui.ttf"), fixture_font()).unwrap();
            std::fs::write(dir.path().join("seguisb.ttf"), &bad).unwrap();
            let defs = fonts_from_dir(dir.path()).unwrap();
            assert!(!defs.font_data.contains_key("seguisb"));
            assert_eq!(
                semibold_chain(&defs).first().map(String::as_str),
                Some("segoeui")
            );
            lay_out_every_family(defs);
        }
    }

    #[test]
    fn text_in_the_semibold_family_lays_out_with_or_without_the_file() {
        for with_file in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("segoeui.ttf"), fixture_font()).unwrap();
            if with_file {
                std::fs::write(dir.path().join("seguisb.ttf"), fixture_font()).unwrap();
            }
            let ctx = egui::Context::default();
            ctx.set_fonts(fonts_from_dir(dir.path()).unwrap());
            let font = egui::FontId::new(14.0, egui::FontFamily::Name(SEMIBOLD_FAMILY.into()));
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let g = ui.painter().layout_no_wrap(
                    "Save".to_owned(),
                    font.clone(),
                    egui::Color32::WHITE,
                );
                assert!(g.size().x > 0.0);
            });
            out.textures_delta.clear();
        }
    }
}
