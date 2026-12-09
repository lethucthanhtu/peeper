//! Plain-language error texts. Every failure the user can see says what went wrong in plain
//! words and gives one thing to do. The raw error text (an OS message, a vendor reply) never
//! sits in these sentences: the UI puts it behind a "Details" section when it is worth showing.

use camdeck_bridge::proto::codes::AreaReadIssue;
use camdeck_core::error::Error;

use super::{Key, Lang, current, fmt1, fmt2, t, tr};

/// A short name of an error kind; carries no error details, so no secrets. Used in logs and
/// for the agent (MCP) tools, not as the text a person reads.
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

/// The cause of an error kind in plain words, followed by one action. No error details.
pub fn error_why_in(lang: Lang, e: &Error) -> &'static str {
    let key = match e {
        Error::NotSupported { .. } => Key::ErrWhyNotSupported,
        Error::Auth { .. } => Key::ErrWhyAuth,
        Error::Offline { .. } => Key::ErrWhyOffline,
        Error::Timeout => Key::ErrWhyTimeout,
        Error::RateLimited { .. } => Key::ErrWhyRateLimited,
        Error::Vendor { .. } => Key::ErrWhyVendor,
        Error::Incompatible { .. } => Key::ErrWhyIncompatible,
        Error::Protocol(_) => Key::ErrWhyProtocol,
        Error::SecretStoreUnavailable(_) => Key::ErrWhySecretStore,
        Error::Media(_) => Key::ErrWhyMedia,
        Error::Io(_) => Key::ErrWhyIo,
        Error::Internal(_) => Key::ErrWhyInternal,
    };
    tr(lang, key)
}

/// [`error_why_in`] in the active language.
pub fn error_why(e: &Error) -> &'static str {
    error_why_in(current(), e)
}

/// What went wrong with a detection area call: the reason the bridge could not read the
/// camera's area (an `area:<issue>` vendor code, bridge protocol §8.1) or else the plain
/// cause of the error kind; never the error details.
pub(super) fn area_error_in(lang: Lang, e: &Error) -> &'static str {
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
        None => error_why_in(lang, e),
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

pub fn snapshot_failed(e: &Error) -> String {
    fmt1(current(), Key::SnapshotFailed, "{error}", error_why(e))
}

pub fn recording_failed(e: camdeck_media::recorder::RecordError) -> String {
    match e {
        camdeck_media::recorder::RecordError::DiskFull => t(Key::RecordingDiskFull).to_owned(),
        camdeck_media::recorder::RecordError::Io => t(Key::RecordingIoFailed).to_owned(),
    }
}

pub fn login_failed(id: &str, e: &Error) -> String {
    fmt2(
        current(),
        Key::LoginFailed,
        "{id}",
        id,
        "{error}",
        error_why(e),
    )
}

pub fn login_retry(id: &str, e: &Error) -> String {
    fmt2(
        current(),
        Key::LoginRetry,
        "{id}",
        id,
        "{error}",
        error_why(e),
    )
}

pub fn account_action_failed(e: &Error) -> String {
    fmt1(current(), Key::AccountActionFailed, "{error}", error_why(e))
}

pub fn playback_list_failed(e: &Error) -> String {
    fmt1(current(), Key::PlaybackListFailed, "{error}", error_why(e))
}

pub fn ptz_preset_save_failed(e: &Error) -> String {
    fmt1(current(), Key::PtzPresetSaveFailed, "{error}", error_why(e))
}

pub fn ptz_preset_rename_failed(e: &Error) -> String {
    fmt1(
        current(),
        Key::PtzPresetRenameFailed,
        "{error}",
        error_why(e),
    )
}

pub fn ptz_preset_delete_failed(e: &Error) -> String {
    fmt1(
        current(),
        Key::PtzPresetDeleteFailed,
        "{error}",
        error_why(e),
    )
}

pub fn preset_schedule_failed(
    preset: u16,
    time: camdeck_config::model::ScheduleTime,
    e: &Error,
) -> String {
    tr(current(), Key::PresetScheduleFailed)
        .replace("{preset}", &preset.to_string())
        .replace("{time}", &time.to_string())
        .replace("{error}", error_why(e))
}

/// The notification detail of a failed preset-area push to a camera.
pub fn preset_area_sync_failed(e: &Error) -> String {
    fmt1(
        current(),
        Key::AreaPresetSyncFailed,
        "{error}",
        error_why(e),
    )
}

/// The native start-up dialog: the plain words first, the raw error after "Details".
pub fn startup_failed(err: &impl std::fmt::Display) -> String {
    fmt1(current(), Key::StartupFailed, "{error}", &err.to_string())
}

/// The scan of the add-camera dialog failed. The raw text goes behind "Details".
pub fn add_cam_scan_failed() -> &'static str {
    t(Key::AddCamScanFailed)
}

/// The connection test of the add-camera dialog failed. The raw text goes behind "Details".
pub fn add_cam_test_failed() -> &'static str {
    t(Key::AddCamTestFailed)
}

/// The EZVIZ Studio data could not be read. The raw text goes behind "Details".
pub fn import_load_failed() -> &'static str {
    t(Key::ImportLoadFailed)
}

/// The network scan of the import dialog failed. The raw text goes behind "Details".
pub fn import_scan_failed() -> &'static str {
    t(Key::ImportScanFailed)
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
        R::Installed | R::Failed(_) => (
            BannerKind::Error,
            fmt1(current(), Key::UpdateInstallFailed, "{log}", &log),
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
        E::Io(_) => t(Key::UpdateErrIo).to_owned(),
    };
    fmt1(current(), Key::UpdateFailed, "{reason}", &reason)
}

/// The raw text of an update failure, for the "Details" section; `None` when the plain
/// words already say everything.
pub fn update_failed_details(e: &crate::update::UpdateError) -> Option<&str> {
    match e {
        crate::update::UpdateError::Io(detail) if !detail.is_empty() => Some(detail),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
